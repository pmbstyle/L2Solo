//! A gear loan is one transfer of real objects. The giver, wearer, treasury,
//! reservation checks and all displaced slots share the same write transaction.
//! Never pay on the strength of a quote or an uncommitted hunt receipt.
use super::*;
pub(crate) mod deposits;
pub(crate) mod supplies;
use crate::warehouse_limits::CLAN_WAREHOUSE_SHARED_CAPACITY;
use l2_clan_core::clan_rules_ext::warehouse_equip_conflict_slots;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Lot {
    pub object: i64,
    pub id: u32,
    pub enchant: i16,
    pub amount: i64,
    pub reserved: i64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Offer {
    pub giver: i64,
    pub asking: i64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Release {
    Autonomous,
    Deposit(i64),
    Order { id: i64, revision: i64, copy: i64 },
}

pub(crate) struct Exchange<'a> {
    pub clan: Owner,
    pub wearer: i64,
    pub expected: &'a [ItemRecord],
    pub stock: Lot,
    pub offer: Option<Offer>,
    pub release: Release,
    pub slot: i32,
    pub now: i64,
}

pub(crate) struct Settlement {
    pub items: Vec<(i64, ItemRecord)>,
    pub paid: i64,
    pub returns: usize,
}

pub(super) fn revision(tx: &Transaction<'_>, owner: i64, now: i64) -> io::Result<i64> {
    tx.prepare_cached(
        "UPDATE clan_simulation_clans SET stateJson=json_set(stateJson,
        '$.warehouseRevision',1+MAX(COALESCE(json_extract(stateJson,'$.warehouseRevision'),0),
         COALESCE((SELECT MAX(warehouseRevision) FROM clan_warehouse_ledger WHERE clanId=?1),0)),
        '$.updatedAt',?2),updatedAt=?2 WHERE clanId=?1 AND mode='autonomous'
        RETURNING json_extract(stateJson,'$.warehouseRevision')",
    )
    .map_err(sql_err)?
    .query_row(params![owner, now], |r| r.get(0))
    .map_err(sql_err)
}

/// All entries in the exchange share one revision. The source table is
/// disambiguated by the operation, even if both object sequences match.
pub(super) struct Entry<'a> {
    pub(super) clan: i64,
    pub(super) key: &'a str,
    pub(super) revision: i64,
    pub(super) now: i64,
}
impl Entry<'_> {
    pub(super) fn post(
        &self,
        tx: &Transaction<'_>,
        member: i64,
        item: u32,
        amount: i64,
        kind: &str,
    ) -> io::Result<()> {
        tx.prepare_cached("INSERT INTO clan_warehouse_ledger(clanId,characterId,selfId,amount,operation,resolveKey,warehouseRevision,createdAt)
                VALUES(?,?,?,?,?,?,?,?)").map_err(sql_err)?
            .execute(params![self.clan,member,item,amount,kind,self.key,self.revision,self.now]).map_err(sql_err)?;
        Ok(())
    }
}

fn member(tx: &Transaction<'_>, clan: i64, id: i64) -> io::Result<i32> {
    tx.prepare_cached(
        "SELECT c.race FROM characters c JOIN bot_life_state b ON b.characterId=c.id
        WHERE c.id=? AND c.clanId=? AND b.phase IN ('hot','cold')
        AND b.activity IN ('hunting','grouped','resting') AND b.hp>0
        AND b.accountName GLOB 'bot_*' AND b.accountName NOT GLOB 'bot_craft_*'
        AND b.accountName NOT GLOB 'bot_merchant_*'",
    )
    .map_err(sql_err)?
    .query_row(params![id, clan], |r| r.get(0))
    .optional()
    .map_err(sql_err)?
    .ok_or_else(stale)
}

fn required(count: usize) -> io::Result<()> {
    if count == 1 { Ok(()) } else { Err(stale()) }
}

fn withdraw(tx: &Transaction<'_>, x: &Exchange<'_>) -> io::Result<()> {
    let s = x.stock;
    let stmt = if s.amount == 1 {
        "DELETE FROM clan_warehouse_items WHERE id=?1 AND clanId=?2 AND selfId=?3 AND enchant=?4
           AND amount=?5 AND reservedAmount=?6 AND amount>reservedAmount AND petData IS NULL"
    } else {
        "UPDATE clan_warehouse_items SET amount=amount-1,updatedAt=?7
           WHERE id=?1 AND clanId=?2 AND selfId=?3 AND enchant=?4 AND amount=?5
           AND reservedAmount=?6 AND amount>reservedAmount AND petData IS NULL"
    };
    let args = [
        s.object,
        x.clan.clan,
        i64::from(s.id),
        i64::from(s.enchant),
        s.amount,
        s.reserved,
        x.now,
    ];
    let count = if s.amount == 1 { 6 } else { 7 };
    required(
        tx.prepare_cached(stmt)
            .map_err(sql_err)?
            .execute(rusqlite::params_from_iter(&args[..count]))
            .map_err(sql_err)?,
    )
}

fn accept_offer(
    tx: &Transaction<'_>,
    x: &Exchange<'_>,
    offer: Offer,
    entry: &Entry<'_>,
) -> io::Result<i64> {
    let id = offer.giver;
    let s = x.stock;
    if id == x.wearer || s.amount != 1 || s.reserved != 0 || s.enchant != 0 {
        return Err(stale());
    }
    member(tx, x.clan.clan, id)?;
    required(tx.prepare_cached("DELETE FROM items WHERE characterId=? AND id=? AND selfId=?
         AND amount=1 AND equipped=0 AND enchant=0 AND petData IS NULL
         AND EXISTS(SELECT 1 FROM bot_life_state WHERE characterId=? AND phase='cold' AND COALESCE(partyId,'')='')")
         .map_err(sql_err)?.execute(params![id,s.object,s.id,id]).map_err(sql_err)?)?;
    entry.post(tx, id, s.id, 1, "deposit")?;
    let price = offer.asking;
    if price <= 0 || price > i64::from(i32::MAX) || price > residence::spendable(tx, x.clan)? {
        return Ok(0);
    }
    take(tx, x.clan.clan, 57, price, x.now)?;
    required(tx.prepare_cached("UPDATE bot_life_state SET adena=adena+?1 WHERE characterId=?2 AND adena BETWEEN 0 AND 2147483647-?1")
        .map_err(sql_err)?.execute(params![price,id]).map_err(sql_err)?)?;
    entry.post(tx, id, 57, price, "clan_gear_compensation")?;
    Ok(price)
}

fn settle(
    tx: &Transaction<'_>,
    world: &LoadedWorldData,
    x: &Exchange<'_>,
) -> io::Result<(i64, usize)> {
    let s = x.stock;
    let clan = x.clan.clan;
    let target = x.wearer;
    if x.clan.level < 1 || s.amount <= s.reserved || s.enchant < 0 || s.object <= 0 {
        return Err(stale());
    }
    match x.release {
        Release::Deposit(action) => deposits::claim(tx, x, action)?,
        Release::Order { id, revision, copy } => {
            super::tasks::delivery::claim(tx, x, id, revision, copy)?
        }
        Release::Autonomous => {
            x.clan.authorize(tx, x.now)?;
            // A queued page is a hint, never an authority. A player may
            // have opened a deposit for this physical lot in the meantime.
            if x.offer.is_none() && tx.prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM clan_actions WHERE actionKey='gear-deposit:' || ? AND status='pending')"
            ).map_err(sql_err)?.query_row([s.object], |r|r.get::<_,bool>(0)).map_err(sql_err)?{
                return Err(stale());
            }
        }
    }
    let race = member(tx, clan, target)?;
    let ordered: bool = tx
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM clan_orders
        WHERE clanId=? AND itemId=? AND status IN ('active','paused','blocked'))",
        )
        .map_err(sql_err)?
        .query_row(params![clan, s.id], |r| r.get(0))
        .map_err(sql_err)?;
    if ordered != matches!(x.release, Release::Order { .. }) {
        return Err(stale());
    }
    // Validate after the pending bag, including any combat rewards, was
    // materialized. A competing equip or enchant invalidates the plan.
    let actual = WorldStore::items_in(tx, Some(world), target)?;
    let signature = |rows: &[ItemRecord]| {
        let mut keys = rows
            .iter()
            .filter(|r| r.equipped)
            .map(|r| (r.id, r.self_id, r.amount, r.enchant, r.slot))
            .collect::<Vec<_>>();
        keys.sort_unstable();
        keys
    };
    if signature(&actual) != signature(x.expected) {
        return Err(stale());
    }
    let conflicts = warehouse_equip_conflict_slots(x.slot);
    let returns = actual
        .iter()
        .filter(|r| r.equipped && conflicts.contains(&r.slot))
        .collect::<Vec<_>>();
    let slots = actual
        .iter()
        .filter(|r| r.self_id != 57 && r.amount > 0)
        .count();
    if slots.saturating_sub(returns.len()) >= tx_inventory_slot_limit(tx, target, race)? {
        return Err(stale());
    }
    let rev = if !matches!(x.release, Release::Autonomous) {
        deposits::next_revision(tx, clan, x.now)?
    } else {
        revision(tx, clan, x.now)?
    };
    let key = match x.release {
        Release::Order { id, copy, .. } => format!("player-order:{id}:delivery:{copy}:{target}"),
        _ => format!("gear-exchange:{}:{target}:{rev}", s.object),
    };
    let entry = Entry {
        clan,
        key: &key,
        revision: rev,
        now: x.now,
    };
    let paid = if let Some(offer) = x.offer {
        accept_offer(tx, x, offer, &entry)?
    } else {
        withdraw(tx, x)?;
        0
    };
    if !returns.is_empty() {
        let used: usize = tx
            .prepare_cached("SELECT COUNT(*) FROM clan_warehouse_items WHERE clanId=?")
            .map_err(sql_err)?
            .query_row([clan], |r| r.get(0))
            .map_err(sql_err)?;
        if used + returns.len() > CLAN_WAREHOUSE_SHARED_CAPACITY {
            return Err(stale());
        }
    }
    for old in &returns {
        let meta = world
            .static_world
            .get_item_meta(old.self_id)
            .ok_or_else(stale)?;
        required(
            tx.prepare_cached(
                "DELETE FROM items WHERE characterId=? AND id=? AND selfId=?
             AND amount=1 AND equipped=1 AND enchant=? AND slot=? AND petData IS NULL",
            )
            .map_err(sql_err)?
            .execute(params![target, old.id, old.self_id, old.enchant, old.slot])
            .map_err(sql_err)?,
        )?;
        tx.prepare_cached("INSERT INTO clan_warehouse_items(clanId,selfId,name,kind,amount,enchant,createdAt,updatedAt)
            VALUES(?1,?2,?3,?4,1,?5,?6,?6)").map_err(sql_err)?
            .execute(params![clan,old.self_id,old.name,meta.kind,old.enchant,x.now]).map_err(sql_err)?;
        entry.post(tx, target, old.self_id, 1, "deposit")?;
    }
    let wire = world.item_wire.get(&s.id).ok_or_else(stale)?;
    let received = tx_add_item(
        tx,
        Some(world),
        target,
        AddItemSpec {
            self_id: s.id,
            name: wire.name.clone(),
            amount: 1,
            enchant: s.enchant,
            slot: x.slot,
            stackable: false,
        },
    )?;
    let [item] = received.as_slice() else {
        return Err(stale());
    };
    required(
        tx.prepare_cached(
            "UPDATE items SET equipped=1,slot=? WHERE id=? AND characterId=? AND equipped=0",
        )
        .map_err(sql_err)?
        .execute(params![x.slot, item.id, target])
        .map_err(sql_err)?,
    )?;
    entry.post(tx, target, s.id, 1, "withdraw")?;
    Ok((paid, returns.len()))
}

impl WorldStore {
    /// Short ordered pages. A full clan warehouse should never require a
    /// per-member inventory read or an unbounded list on the world thread.
    pub(crate) fn clan_stock_page(&self, clan: i64, after: i64) -> io::Result<Vec<Lot>> {
        self.conn
            .prepare_cached(
                "SELECT id,selfId,enchant,amount,reservedAmount FROM clan_warehouse_items AS w
            WHERE clanId=?1 AND id>?2 AND selfId<>57 AND amount>reservedAmount AND petData IS NULL
            AND NOT EXISTS(SELECT 1 FROM clan_actions a WHERE a.actionKey='gear-deposit:' || w.id AND a.status='pending')
            AND NOT EXISTS(SELECT 1 FROM clan_orders o WHERE o.clanId=?1 AND o.itemId=w.selfId
                AND o.status IN ('active','paused','blocked')) ORDER BY id LIMIT 16",
            )
            .map_err(sql_err)?
            .query_map(params![clan, after], |r| {
                Ok(Lot {
                    object: r.get(0)?,
                    id: r.get(1)?,
                    enchant: r.get(2)?,
                    amount: r.get(3)?,
                    reserved: r.get(4)?,
                })
            })
            .map_err(sql_err)?
            .collect::<rusqlite::Result<_>>()
            .map_err(sql_err)
    }

    pub(crate) fn exchange_clan_gear(
        &mut self,
        rows: &[BotLifeRow],
        bags: &[bot_storage::Inventory<'_>],
        x: Exchange<'_>,
    ) -> io::Result<Settlement> {
        if rows.len() != 1 + usize::from(x.offer.is_some())
            || rows[0].character_id != x.wearer
            || x.offer.is_some_and(|o| o.giver != rows[1].character_id)
            || rows
                .iter()
                .any(|r| self.changed_combat_kits.contains(&r.character_id))
        {
            return Err(stale());
        }
        let (items, (paid, returns)) = self.with_bot_batch(rows, &[], bags, |tx, world| {
            settle(tx, world.ok_or_else(stale)?, &x)
        })?;
        self.changed_combat_kits
            .extend(rows.iter().map(|r| r.character_id));
        Ok(Settlement {
            items,
            paid,
            returns,
        })
    }
}
