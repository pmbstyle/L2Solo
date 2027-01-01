//! Acceptance changes a public listing. A single transaction compares the
//! original line and revision, moves any released stock or bid reserve, and
//! makes old C4 store windows stale. Quotes alone never reserve inventory.
use super::*;
use l2_bot_economy_core::{
    negotiation::{LIMIT, MAX_QTY},
    trade_chat::{BUY, SELL},
};

pub(super) fn install(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS bot_shop_opening_prices(
        lineId INTEGER PRIMARY KEY REFERENCES afk_trade_lines(id) ON DELETE CASCADE,
        price INTEGER NOT NULL CHECK(price>0)
    )",
    )
}

pub(crate) struct Change<'a> {
    pub owner: i64,
    pub side: u8,
    pub revision: u64,
    pub line: &'a AfkTradeLineRow,
    pub opening: i64,
    pub count: i64,
    pub unit: i64,
    pub wallet: i64,
    pub escrow: i64,
}

pub(crate) struct Settlement {
    pub wallet: i64,
    pub escrow: i64,
    pub revision: u64,
    pub restored: Option<Vec<ItemRecord>>,
}

fn stale() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "merchant terms have changed")
}

fn opening_price(c: &Connection, line: &AfkTradeLineRow) -> io::Result<i64> {
    c.query_row(
        "SELECT price FROM bot_shop_opening_prices WHERE lineId=?1",
        [line.id],
        |r| r.get(0),
    )
    .optional()
    .map(|v| v.unwrap_or(line.price))
    .map_err(sql_err)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    Negotiation,
    Board { last_line: bool },
}

impl WorldStore {
    pub(crate) fn shop_opening_price(&self, line: &AfkTradeLineRow) -> io::Result<i64> {
        opening_price(&self.conn, line)
    }
    pub(crate) fn reprice_bot_line(&mut self, d: Change<'_>, now: i64) -> io::Result<Settlement> {
        self.revise_listing(d, Intent::Negotiation, now)
    }

    /// The owner reprices a whole line or withdraws its entire remainder.
    /// A new publication resets the reference price for subsequent bargaining.
    pub(crate) fn adjust_bot_listing(
        &mut self,
        d: Change<'_>,
        last_line: bool,
        now: i64,
    ) -> io::Result<Settlement> {
        self.revise_listing(d, Intent::Board { last_line }, now)
    }

    fn revise_listing(
        &mut self,
        d: Change<'_>,
        intent: Intent,
        now: i64,
    ) -> io::Result<Settlement> {
        let line = d.line;
        let valid = match intent {
            Intent::Negotiation => {
                (1..=MAX_QTY.min(line.count)).contains(&d.count)
                    && d.opening > 0
                    && (if d.side == SELL {
                        d.unit <= line.price
                    } else {
                        d.unit >= line.price
                    })
            }
            Intent::Board { .. } => {
                (d.count == 0 && d.unit == line.price)
                    || (d.count == line.count && d.unit != line.price)
            }
        };
        if !matches!(d.side, BUY | SELL)
            || d.owner <= 0
            || d.wallet < 0
            || d.escrow < 0
            || !valid
            || !(1..=LIMIT).contains(&d.unit)
            || !(1..=LIMIT).contains(&line.price)
            || !(1..=LIMIT).contains(&line.count)
            || d.unit * d.count > LIMIT
            || matches!(line.self_id, 0 | 57)
            || d.side == SELL && d.escrow != 0
        {
            return Err(stale());
        }
        let revision = d
            .revision
            .checked_add(1)
            .filter(|&v| v <= i64::MAX as u64)
            .ok_or_else(stale)?;
        let released = line.count - d.count;
        let difference = if d.side == BUY {
            d.unit * d.count - line.price * line.count
        } else {
            0
        };
        let wallet = d
            .wallet
            .checked_sub(difference)
            .filter(|v| (0..=LIMIT.max(d.wallet)).contains(v))
            .ok_or_else(stale)?;
        let escrow = d
            .escrow
            .checked_add(difference)
            .filter(|v| (0..=LIMIT).contains(v))
            .ok_or_else(stale)?;
        if d.side == BUY && d.escrow < line.price * line.count {
            return Err(stale());
        }
        let started = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[d.owner])?;
        if intent == Intent::Negotiation && opening_price(&tx, line)? != d.opening {
            return Err(stale());
        }
        // Guard both the shop and its owner. In particular, never debit a
        // new owner or a city store if the projection changed while talking.
        let n = tx
            .execute(
                "UPDATE afk_trade_shops SET revision=?1,escrowAdena=?2,updatedAt=?3
            WHERE id=?4 AND ownerId=?5 AND status='active' AND kind='shop'
            AND (expiresAt=0 OR expiresAt>?3) AND packageSale=0
            AND storeType=?6 AND revision=?7 AND escrowAdena=?8
            AND EXISTS(SELECT 1 FROM bot_life_state l JOIN characters c ON c.id=l.characterId
                       WHERE c.id=?5 AND substr(c.username,1,4)='bot_')",
                params![
                    revision,
                    escrow,
                    now,
                    line.shop_id,
                    d.owner,
                    d.side,
                    d.revision,
                    d.escrow
                ],
            )
            .map_err(sql_err)?;
        if n != 1 {
            return Err(stale());
        }
        let n = tx
            .execute(
                "UPDATE afk_trade_lines SET count=?1,price=?2,updatedAt=?3
          WHERE id=?4 AND shopId=?5 AND count=?6 AND price=?7 AND selfId=?8
          AND enchant=?9 AND stackable=?10 AND slot=?11 AND petData IS NULL",
                params![
                    d.count,
                    d.unit,
                    now,
                    line.id,
                    line.shop_id,
                    line.count,
                    line.price,
                    line.self_id,
                    line.enchant,
                    line.stackable,
                    line.slot
                ],
            )
            .map_err(sql_err)?;
        if n != 1 {
            return Err(stale());
        }
        match intent {
            Intent::Negotiation => {
                tx.execute(
                    "INSERT OR IGNORE INTO bot_shop_opening_prices(lineId,price) VALUES(?1,?2)",
                    params![line.id, d.opening],
                )
                .map_err(sql_err)?;
            }
            Intent::Board { last_line } => {
                // A partial or corrupt projection must never strand another
                // seller's goods, refund the wrong reserve or close a live shop.
                let (remaining, funds): (i64, i64) = tx
                    .query_row(
                        "SELECT count(*), COALESCE(SUM(count*price),0) FROM afk_trade_lines
                     WHERE shopId=?1 AND count>0",
                        [line.shop_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .map_err(sql_err)?;
                let closing = last_line && d.count == 0;
                if closing != (remaining == 0) || (d.side == BUY && funds != escrow) {
                    return Err(stale());
                }
                tx.execute(
                    "DELETE FROM bot_shop_opening_prices WHERE lineId=?1",
                    [line.id],
                )
                .map_err(sql_err)?;
                if closing {
                    tx.execute(
                        "UPDATE afk_trade_shops SET status='closed',closedAt=?1 WHERE id=?2",
                        params![now, line.shop_id],
                    )
                    .map_err(sql_err)?;
                }
            }
        }
        if difference != 0 {
            // The simulation wallet can include unsaved drops. The caller
            // holds the world lock and has checked the checkpoint fence.
            let n = tx
                .execute(
                    "UPDATE bot_life_state SET adena=?1,updatedAt=?2 WHERE characterId=?3",
                    params![wallet, now, d.owner],
                )
                .map_err(sql_err)?;
            if n != 1 {
                return Err(stale());
            }
        }
        let restored = if d.side == SELL && released > 0 {
            let race: i32 = tx
                .query_row("SELECT race FROM characters WHERE id=?1", [d.owner], |r| {
                    r.get(0)
                })
                .map_err(sql_err)?;
            let slots = tx_inventory_slot_limit(&tx, d.owner, race)?;
            tx_add_item(
                &tx,
                self.world_data.as_deref(),
                d.owner,
                AddItemSpec {
                    self_id: line.self_id,
                    name: line.name.clone(),
                    amount: released,
                    enchant: i16::try_from(line.enchant).map_err(|_| stale())?,
                    slot: line.slot,
                    stackable: line.stackable,
                },
            )?;
            let rows = Self::items_in(&tx, self.world_data.as_deref(), d.owner)?;
            if rows.len() > slots {
                return Err(stale());
            }
            Some(rows)
        } else {
            None
        };
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&d.owner);
        self.finish_sqlite_write(started);
        Ok(Settlement {
            wallet,
            escrow,
            revision,
            restored,
        })
    }
}
