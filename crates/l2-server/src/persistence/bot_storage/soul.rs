//! Quest 350. Changing a crystal preserves its database object. Recheck the
//! complete chain, including quest and encounter eligibility, in the wallet
//! transaction so a stale fight cannot mutate another copy of the same color.
use super::*;
use l2_items_core::soul_crystals::{Outcome, QUEST};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Evidence {
    Drain { hp: f64, max_hp: f64 },
    Raid,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Begin {
        starter: u32,
        held: Option<Debit>,
    },
    Change {
        item: Debit,
        to: u32,
        npc: u32,
        evidence: Evidence,
        roll: f64,
        name: String,
    },
}

impl Action {
    pub(crate) fn project(&self, items: &mut Vec<ItemRecord>) {
        match self {
            Self::Begin { held: Some(d), .. } if broken(d.id) => items.retain(|r| r.id != d.object),
            Self::Change { item, to, name, .. } => {
                if let Some(r) = items
                    .iter_mut()
                    .find(|r| r.id == item.object && r.self_id == item.id)
                {
                    r.self_id = *to;
                    r.name.clone_from(name);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn broken(id: u32) -> bool {
    matches!(id, 4662..=4664)
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid bot soul crystal transition",
    )
}

pub(super) fn held_crystal(
    tx: &Transaction<'_>,
    world: &LoadedWorldData,
    owner: i64,
) -> io::Result<Option<Debit>> {
    let mut stmt = tx
        .prepare_cached(
            "SELECT id,selfId,amount,equipped,petData IS NOT NULL
        FROM items WHERE characterId=?1 AND amount>0",
        )
        .map_err(sql_err)?;
    let mut rows = stmt.query([owner]).map_err(sql_err)?;
    let mut found = None;
    while let Some(r) = rows.next().map_err(sql_err)? {
        let id: u32 = r.get(1).map_err(sql_err)?;
        if !broken(id) && !world.souls.crystals.contains_key(&id) {
            continue;
        }
        if found.is_some()
            || r.get::<_, i64>(2).map_err(sql_err)? != 1
            || r.get::<_, bool>(3).map_err(sql_err)?
            || r.get::<_, bool>(4).map_err(sql_err)?
        {
            return Err(invalid());
        }
        found = Some(Debit {
            object: r.get(0).map_err(sql_err)?,
            id,
        });
    }
    Ok(found)
}

pub(super) fn active(tx: &Transaction<'_>, owner: i64) -> io::Result<bool> {
    tx.query_row("SELECT EXISTS(SELECT 1 FROM character_quests WHERE characterId=?1 AND questId=?2 AND state='started')",
        params![owner,QUEST],|r|r.get(0)).map_err(sql_err)
}

pub(super) fn settle(
    tx: &Transaction<'_>,
    world: &LoadedWorldData,
    batch: &Inventory<'_>,
) -> io::Result<()> {
    let owner = batch.owner;
    let mut held = held_crystal(tx, world, owner)?;
    let mut started = active(tx, owner)?;
    let changes = batch
        .items
        .iter()
        .filter(|op| broken(op.self_id) || world.souls.crystals.contains_key(&op.self_id));
    let mut issued = None;
    for (i, action) in batch.souls.iter().enumerate() {
        match *action {
            Action::Begin {
                starter,
                held: expected,
            } => {
                let seed = world
                    .souls
                    .crystals
                    .get(&starter)
                    .filter(|v| v.stage == 0)
                    .ok_or_else(invalid)?;
                let level: i32 = tx
                    .query_row("SELECT level FROM characters WHERE id=?1", [owner], |r| {
                        r.get(0)
                    })
                    .map_err(sql_err)?;
                if i != 0
                    || level < 40
                    || held != expected
                    || !world.item_wire.contains_key(&starter)
                {
                    return Err(invalid());
                }
                if let Some(d) = held {
                    if broken(d.id) {
                        if tx.execute("DELETE FROM items WHERE id=?1 AND characterId=?2 AND selfId=?3 AND amount=1 AND equipped=0 AND petData IS NULL",
                            params![d.object,owner,d.id]).map_err(sql_err)?!=1{return Err(invalid());}
                        held = None;
                    } else if !world
                        .souls
                        .crystals
                        .get(&d.id)
                        .is_some_and(|c| c.color == seed.color)
                    {
                        return Err(invalid());
                    }
                }
                if held.is_none() {
                    issued = Some(starter);
                }
                tx.execute(
                    "INSERT INTO character_quests(characterId,questId,state,variables)
                    VALUES(?1,?2,'started','{\"cond\":\"1\"}') ON CONFLICT(characterId,questId)
                    DO UPDATE SET state='started',variables=excluded.variables",
                    params![owner, QUEST],
                )
                .map_err(sql_err)?;
                started = true;
            }
            Action::Change {
                item,
                to,
                npc,
                evidence,
                roll,
                ..
            } => {
                let source = world.souls.sources.get(&npc).ok_or_else(invalid)?;
                let crystal = *world.souls.crystals.get(&item.id).ok_or_else(invalid)?;
                let next = world.item_wire.get(&to).ok_or_else(invalid)?;
                let valid = match evidence {
                    Evidence::Drain { hp, max_hp } => source.can_mark(crystal.stage, hp, max_hp),
                    Evidence::Raid => source.boss() && source.admits(crystal.stage),
                };
                if !started
                    || held != Some(item)
                    || !valid
                    || !matches!(source.outcome(crystal,roll),Outcome::Advanced(id)|Outcome::Broken(id) if id==to)
                    || tx
                        .execute(
                            "UPDATE items SET selfId=?1,name=?2 WHERE id=?3 AND characterId=?4
                        AND selfId=?5 AND amount=1 AND equipped=0 AND petData IS NULL",
                            params![to, next.name, item.object, owner, item.id],
                        )
                        .map_err(sql_err)?
                        != 1
                {
                    return Err(invalid());
                }
                held = Some(Debit {
                    object: item.object,
                    id: to,
                });
            }
        }
    }
    if !changes
        .map(|op| (op.self_id, op.amount))
        .eq(issued.map(|id| (id, 1)))
    {
        return Err(invalid());
    }
    Ok(())
}
