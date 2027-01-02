//! Ordered operations for autonomous clans. The bot wallet lives in
//! bot_life_state. The treasury is ordinary C4 clan warehouse stock.
//! A stale officer, membership, or version rolls back the entire batch.
use super::*;
use l2_clan_core::contribution::{self, Earnings};
use l2_clan_core::lifecycle::{check_clan_level_up, clan_level_requirement};
use rusqlite::{OptionalExtension, Transaction, params};

#[cfg(feature = "bots")]
pub(crate) mod diplomacy;
#[cfg(feature = "bots")]
pub(crate) mod strategy;
#[cfg(feature = "bots")]
pub(crate) mod titles;
#[cfg(feature = "bots")]
pub(crate) mod warehouse;
#[cfg(feature = "bots")]
mod deployment;
#[cfg(feature = "bots")]
mod siege;
#[cfg(feature = "bots")]
pub(crate) mod orders;
#[cfg(feature = "bots")]
pub(crate) mod tasks;
#[cfg(feature = "bots")]
pub(crate) mod castle;
#[cfg(feature = "bots")]
pub(crate) mod battle;
#[cfg(feature = "bots")]
mod trial;
mod dues;
#[cfg(feature = "bots")]
mod enrollment;
mod residence;
#[cfg(feature = "bots")]
pub(crate) mod social;
#[cfg(feature = "bots")]
pub(crate) use dues::{Dues, Transfer};
#[cfg(feature = "bots")]
pub(crate) use enrollment::Intake;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Owner {
    pub clan: i64,
    pub leader: i64,
    pub level: i32,
}

impl Owner {
    fn valid(self, tx: &Connection) -> io::Result<bool> {
        tx
            .query_row(
                "SELECT EXISTS(
            SELECT 1 FROM clans c JOIN characters m ON m.id=c.leaderId AND m.clanId=c.id
            JOIN bot_life_state b ON b.characterId=m.id
            LEFT JOIN clan_simulation_clans s ON s.clanId=c.id
            WHERE c.id=? AND c.leaderId=? AND c.level=? AND c.dissolvingExpiryTime=0
            AND COALESCE(s.mode,'autonomous')='autonomous')",
                params![self.clan, self.leader, self.level],
                |r| r.get(0),
            )
            .map_err(sql_err)
    }

    #[cfg(feature = "bots")]
    pub(crate) fn autonomous(self, db:&WorldStore)->io::Result<bool>{
        self.valid(&db.conn)
    }

    fn authorize(self, tx: &Connection, now: i64) -> io::Result<()> {
        if !self.valid(tx)? {
            return Err(stale());
        }
        tx.prepare_cached(
            "INSERT INTO clan_simulation_clans(clanId,createdAt,updatedAt)
            VALUES(?1,?2,?2) ON CONFLICT(clanId) DO NOTHING",
        )
        .map_err(sql_err)?
        .execute(params![self.clan, now])
        .map_err(sql_err)?;
        Ok(())
    }
}

fn stale() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "clan state no longer eligible")
}

pub(super) fn available(db: &Connection, clan: i64, id: u32) -> io::Result<i64> {
    db.prepare_cached(
        "SELECT COALESCE(SUM(MAX(amount-reservedAmount,0)),0)
        FROM clan_warehouse_items WHERE clanId=? AND selfId=? AND enchant=0 AND petData IS NULL",
    )
    .map_err(sql_err)?
    .query_row(params![clan, id], |r| r.get(0))
    .map_err(sql_err)
}

fn credit(
    tx: &Transaction<'_>,
    world: Option<&LoadedWorldData>,
    clan: i64,
    amount: i64,
    now: i64,
) -> io::Result<()> {
    if !tx_deposit_clan_warehouse_stack(tx, world, clan, 57, amount, now)? {
        return Err(stale());
    }
    Ok(())
}

/// Pay only from actual free quantities. The same clan may own several
/// stacks and partial reservations for unrelated crafting operations.
pub(super) fn take(
    tx: &Transaction<'_>,
    clan: i64,
    id: u32,
    mut count: i64,
    now: i64,
) -> io::Result<()> {
    if count <= 0 {
        return Err(stale());
    }
    let mut read = tx
        .prepare_cached(
            "SELECT id,amount,amount-reservedAmount
        FROM clan_warehouse_items WHERE clanId=? AND selfId=? AND amount>reservedAmount
        AND enchant=0 AND petData IS NULL ORDER BY id",
        )
        .map_err(sql_err)?;
    let stacks = read
        .query_map(params![clan, id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(sql_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sql_err)?;
    for (object, held, free) in stacks {
        let qty = count.min(free);
        if qty == held {
            tx.execute("DELETE FROM clan_warehouse_items WHERE id=?", [object])
                .map_err(sql_err)?;
        } else {
            tx.execute(
                "UPDATE clan_warehouse_items SET amount=amount-?,updatedAt=? WHERE id=?",
                params![qty, now, object],
            )
            .map_err(sql_err)?;
        }
        count -= qty;
        if count == 0 {
            return Ok(());
        }
    }
    Err(stale())
}

fn paid(db: &Connection, owner: Owner) -> io::Result<i64> {
    db.prepare_cached(
        "SELECT COALESCE(SUM(amount),0) FROM clan_contributions WHERE clanId=? AND targetLevel=?",
    )
    .map_err(sql_err)?
    .query_row(params![owner.clan, owner.level], |r| r.get(0))
    .map_err(sql_err)
}

pub(super) fn ledger(
    tx: &Transaction<'_>,
    clan: i64,
    member: i64,
    id: u32,
    amount: i64,
    kind: &str,
    key: &str,
    now: i64,
) -> io::Result<()> {
    tx.prepare_cached("INSERT INTO clan_warehouse_ledger(clanId,characterId,selfId,amount,operation,resolveKey,createdAt)
        VALUES(?,?,?,?,?,?,?)").map_err(sql_err)?
        .execute(params![clan,member,id,amount,kind,key,now]).map_err(sql_err)?;
    Ok(())
}

#[derive(Debug)]
pub(crate) struct Promotion {
    pub level: i32,
    pub sp: i64,
    pub proof: Option<u32>,
    pub items: Vec<(i64, ItemRecord)>,
}

#[cfg(feature = "bots")]
impl WorldStore {
    pub(crate) fn bot_clan_has_proof(&self, clan: i64, id: u32) -> io::Result<bool> {
        Ok(available(&self.conn, clan, id)? > 0)
    }

    /// Only an inexpensive preflight. The ordered writer rechecks the
    /// underlying resources and mandate when it settles a promotion.
    pub(crate) fn may_advance_bot_clan(
        &self,
        owner: Owner,
        trial_size: Option<usize>,
    ) -> io::Result<bool> {
        let Some(req) = clan_level_requirement(owner.level) else {
            return Ok(false);
        };
        if req.adena > 0
            && (paid(&self.conn, owner)? < req.adena
                || available(&self.conn, owner.clan, 57)? < req.adena)
        {
            return Ok(false);
        }
        if trial_size.is_some_and(|n| n < 4)
            && let Some(proof) = req.item_id
            && !self.bot_clan_has_proof(owner.clan, proof)?
        {
            // A running trial still needs its reset when a member leaves.
            return self.conn.prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM clan_alliance_quests WHERE clanId=?1
                  AND json_extract(stateJson,'$.kind')='bot' AND json_extract(stateJson,'$.stage')='running')"
            ).map_err(sql_err)?.query_row([owner.clan],|r|r.get(0)).map_err(sql_err);
        }
        Ok(true)
    }

    /// Only the tradable Blood Mark can come from another member. The two
    /// quest proofs are tied to the clan leader's quest state.
    pub(crate) fn bank_blood_mark(
        &mut self,
        owner: Owner,
        row: &BotLifeRow,
        bag: &bot_storage::Inventory<'_>,
        now: i64,
    ) -> io::Result<Option<Vec<(i64, ItemRecord)>>> {
        const MARK: u32 = 1419;
        let id = row.character_id;
        if owner.level != 2
            || id == owner.leader
            || row.phase != "cold"
            || bag.owner != id
            || available(&self.conn, owner.clan, MARK)? > 0
        {
            return Ok(None);
        }
        let (items, ()) = self.with_bot_batch(
            std::slice::from_ref(row),
            &[],
            std::slice::from_ref(bag),
            |tx, world| {
                owner.authorize(tx, now)?;
                let member: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM characters
                WHERE id=? AND clanId=?)",
                        params![id, owner.clan],
                        |r| r.get(0),
                    )
                    .map_err(sql_err)?;
                if !member || available(tx, owner.clan, MARK)? > 0 {
                    return Err(stale());
                }
                tx_consume_item_across_stacks(tx, id, MARK, 1)?;
                if !tx_deposit_clan_warehouse_stack(tx, world, owner.clan, MARK, 1, now)? {
                    return Err(stale());
                }
                let key = format!("clan:{}:mark:{id}:{now}", owner.clan);
                ledger(tx, owner.clan, id, MARK, 1, "clan_proof", &key, now)?;
                Ok(())
            },
        )?;
        Ok(Some(items))
    }
}

impl WorldStore {
    /// No substitute such as leader level can satisfy a quest proof.
    /// Check both the contribution goal and unreserved stock under the
    /// same writer. The caller applies the receipt only after COMMIT.
    pub(crate) fn promote_bot_clan(
        &mut self,
        owner: Owner,
        row: &BotLifeRow,
        changes: &[bot_storage::Inventory<'_>],
        carried: Option<u32>,
        now: i64,
    ) -> io::Result<Option<Promotion>> {
        let Some(req) = clan_level_requirement(owner.level) else {
            return Ok(None);
        };
        if owner.leader != row.character_id || row.sp < req.sp {
            return Ok(None);
        }
        if req.adena > 0
            && (paid(&self.conn, owner)? < req.adena
                || available(&self.conn, owner.clan, 57)? < req.adena)
        {
            return Ok(None);
        }
        let proof = if let Some(id) = req.item_id {
            if available(&self.conn, owner.clan, id)? > 0 {
                None
            } else if carried == Some(id) {
                Some(id)
            } else {
                return Ok(None);
            }
        } else {
            None
        };
        let outcome = check_clan_level_up(owner.level, true, false, row.sp, req.adena, req.item_id)
            .map_err(|_| stale())?;
        let (items, ()) =
            self.with_bot_batch(std::slice::from_ref(row), &[], changes, |tx, _| {
                owner.authorize(tx, now)?;
                let key = format!("clan:{}:level:{}", owner.clan, owner.level);
                if req.adena > 0 {
                    if paid(tx, owner)? < req.adena {
                        return Err(stale());
                    }
                    take(tx, owner.clan, 57, req.adena, now)?;
                    ledger(
                        tx,
                        owner.clan,
                        owner.leader,
                        57,
                        req.adena,
                        "clan_level",
                        &key,
                        now,
                    )?;
                }
                if let Some(id) = req.item_id {
                    if proof.is_some() {
                        tx_consume_item_across_stacks(tx, owner.leader, id, 1)?;
                    } else {
                        take(tx, owner.clan, id, 1, now)?;
                        ledger(tx, owner.clan, owner.leader, id, 1, "clan_level", &key, now)?;
                    }
                }
                if tx
                    .execute(
                        "UPDATE clans SET level=? WHERE id=? AND level=? AND leaderId=?",
                        params![outcome.next_level, owner.clan, owner.level, owner.leader],
                    )
                    .map_err(sql_err)?
                    != 1
                {
                    return Err(stale());
                }
                tx.execute(
                    "UPDATE bot_life_state SET sp=? WHERE characterId=?",
                    params![outcome.sp_after, owner.leader],
                )
                .map_err(sql_err)?;
                tx.execute(
                    "UPDATE characters SET sp=? WHERE id=?",
                    params![outcome.sp_after, owner.leader],
                )
                .map_err(sql_err)?;
                Ok(())
            })?;
        Ok(Some(Promotion {
            level: outcome.next_level,
            sp: outcome.sp_after,
            proof,
            items,
        }))
    }
}
