//! Player-managed orders reuse the JS tables. SQLite owns the revision,
//! physical stock and expenditure. No order carries a second bot wallet.
use super::*;
use l2_clan_core::player_orders::{Settings, Strategy};
use serde_json::{Value, json};
use warehouse::Lot;
mod changes;
pub(crate) mod operation;
pub(crate) mod market;
pub(crate) mod craft;
mod supplies;
pub(super) mod delivery;
mod detail;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Order {
    pub id: i64,
    pub clan_id: i64,
    pub revision: i64,
    pub kind: &'static str,
    pub status: String,
    pub item_name: String,
    #[serde(flatten)]
    pub settings: Settings,
    pub spent: i64,
    pub plan: Value,
    pub reason_code: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub resolved_at: Option<i64>,
}
impl Order {
    pub fn paused(&self) -> bool {
        self.status == "paused"
    }
    pub fn active(&self) -> bool {
        matches!(self.status.as_str(), "active" | "blocked" | "paused")
    }
    pub fn remaining(&self) -> i64 {
        let d = &self.plan["delivery"];
        let issued = d["deliveredAmount"].as_i64().unwrap_or(0).max(0);
        let stock = if d["kind"] == "best_upgrade" {
            d["warehouseAmount"].as_i64().unwrap_or(0).max(0)
        } else {
            0
        };
        self.settings
            .amount
            .saturating_sub(issued)
            .saturating_sub(stock)
            .max(0)
    }
}

#[derive(Default)]
pub(crate) struct Holdings {
    pub amount: i64,
    pub free: i64,
    pub lot: Option<Lot>,
    pub delivered: i64,
    pub recipients: Vec<Value>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    Create,
    Edit,
    Pause,
    Resume,
    Replan,
    Cancel,
    Refresh,
}
impl Change {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Create => "player_order_created",
            Self::Edit => "player_order_edit",
            Self::Pause => "player_order_pause",
            Self::Resume => "player_order_resume",
            Self::Replan => "player_order_replan",
            Self::Cancel => "player_order_cancel",
            Self::Refresh => "player_order_progress",
        }
    }
}

const SELECT: &str = "SELECT id,clanId,revision,status,itemName,itemId,amount,strategy,maxUnitPrice,budget,memberIdsJson,spent,planJson,reasonCode,createdAt,updatedAt,resolvedAt FROM clan_orders";
fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Order> {
    // Never interpret corrupt assignments as the whole clan.
    let mut members: Vec<i64> = serde_json::from_str(&row.get::<_, String>(10)?)
        .map_err(|_| rusqlite::Error::InvalidQuery)?;
    members.sort_unstable();
    members.dedup();
    Ok(Order {
        id: row.get(0)?,
        clan_id: row.get(1)?,
        revision: row.get(2)?,
        kind: "gather_item",
        status: row.get(3)?,
        item_name: row.get(4)?,
        settings: Settings {
            item_id: row.get(5)?,
            amount: row.get(6)?,
            strategy: Strategy::parse(&row.get::<_, String>(7)?)
                .map_err(|_| rusqlite::Error::InvalidQuery)?,
            max_unit_price: row.get(8)?,
            budget: row.get(9)?,
            member_ids: members,
        },
        spent: row.get(11)?,
        plan: serde_json::from_str(&row.get::<_, String>(12)?)
            .map_err(|_| rusqlite::Error::InvalidQuery)?,
        reason_code: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        resolved_at: row.get(16)?,
    })
}

pub(super) fn managed(c: &Connection, clan: i64) -> io::Result<Option<Owner>> {
    c.prepare_cached("SELECT c.id,c.leaderId,c.level FROM clans c JOIN characters leader
            ON leader.id=c.leaderId AND leader.clanId=c.id
        LEFT JOIN clan_simulation_clans s ON s.clanId=c.id
        WHERE c.id=? AND c.dissolvingExpiryTime=0 AND COALESCE(s.mode,'player_managed')='player_managed'
        AND lower(leader.username) NOT GLOB 'bot_*'
        AND NOT EXISTS(SELECT 1 FROM bot_life_state WHERE characterId=leader.id)")
        .map_err(sql_err)?.query_row([clan], |r|Ok(Owner{clan:r.get(0)?,leader:r.get(1)?,level:r.get(2)?}))
        .optional().map_err(sql_err)
}

fn current(c: &Connection, clan: i64) -> io::Result<Option<Order>> {
    c.prepare_cached(&format!(
        "{SELECT} WHERE clanId=? AND status IN ('active','paused','blocked')"
    ))
    .map_err(sql_err)?
    .query_row([clan], read)
    .optional()
    .map_err(sql_err)
}

impl WorldStore {
    pub(crate) fn order_owner(&self, clan: i64) -> io::Result<Option<Owner>> {
        managed(&self.conn, clan)
    }
    pub(crate) fn current_order(&self, clan: i64) -> io::Result<Option<Order>> {
        current(&self.conn, clan)
    }
    pub(crate) fn order_clans(&self) -> io::Result<Vec<i64>> {
        self.conn.prepare_cached("SELECT clanId FROM clan_orders WHERE status IN ('active','paused','blocked') AND status!='paused' ORDER BY clanId")
            .map_err(sql_err)?.query_map([],|r|r.get(0)).map_err(sql_err)?.collect::<Result<Vec<_>,_>>().map_err(sql_err)
    }

    pub(crate) fn order_holdings(&self, order: &Order, gear: bool) -> io::Result<Holdings> {
        let mut result = Holdings::default();
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id,selfId,enchant,amount,reservedAmount FROM clan_warehouse_items
            WHERE clanId=? AND selfId=? AND amount>0 AND petData IS NULL ORDER BY enchant DESC, id",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![order.clan_id, order.settings.item_id], |r| {
                Ok(Lot {
                    object: r.get(0)?,
                    id: r.get(1)?,
                    enchant: r.get(2)?,
                    amount: r.get(3)?,
                    reserved: r.get(4)?,
                })
            })
            .map_err(sql_err)?;
        for row in rows {
            let lot = row.map_err(sql_err)?;
            result.amount = result.amount.saturating_add(lot.amount);
            result.free = result
                .free
                .saturating_add((lot.amount - lot.reserved).max(0));
            if result.lot.is_none() && lot.amount > lot.reserved {
                result.lot = Some(lot);
            }
        }
        if gear && order.id > 0 {
            let mut stmt = self
                .conn
                .prepare_cached(
                    "SELECT l.characterId,c.name,c.level,l.amount,l.createdAt
                FROM clan_warehouse_ledger l LEFT JOIN characters c ON c.id=l.characterId
                WHERE l.clanId=? AND l.selfId=? AND l.operation='withdraw' AND l.resolveKey GLOB ?
                ORDER BY l.id",
                )
                .map_err(sql_err)?;
            let rows=stmt.query_map(params![order.clan_id,order.settings.item_id,format!("player-order:{}:delivery:*",order.id)],|r|{
                let amount:i64=r.get(3)?;
                Ok((amount,json!({"memberId":r.get::<_,Option<i64>>(0)?,"memberName":r.get::<_,Option<String>>(1)?.unwrap_or_else(||"Clan member".into()),
                    "level":r.get::<_,Option<i64>>(2)?,"role":"member","amount":amount,"deliveredAt":r.get::<_,i64>(4)?})))
            }).map_err(sql_err)?;
            for row in rows {
                let (n, who) = row.map_err(sql_err)?;
                result.delivered = result.delivered.saturating_add(n);
                result.recipients.push(who);
            }
        }
        Ok(result)
    }
}

pub(crate) fn order_recipe(r: &l2_items_core::recipe_items::RecipeEntry) -> bool {
    r.recipe_type == "dwarven"
        && r.recipe_item_id > 0
        && r.product_id > 0
        && r.product_count > 0
        && r.level > 0
        && !r.materials.is_empty()
}
