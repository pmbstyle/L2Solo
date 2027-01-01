//! A bot may move supplies and crafting blades between its bag and personal warehouse
//! during a town visit. Both sides, the deposit fee and any subsequent sales
//! are part of the existing world checkpoint.
use super::*;
#[cfg(feature = "bots")]
pub(crate) mod abilities;
#[cfg(feature = "bots")]
pub(crate) mod henna;
pub(crate) mod soul;
mod swords;
pub(crate) mod trade_in;

pub(crate) struct Inventory<'a> {
    pub owner: i64,
    pub souls: &'a [soul::Action],
    pub unseals: &'a [giran_mammon::Exchange],
    pub upgrade: Option<&'a trade_in::Upgrade>,
    pub recipes: &'a [i32],
    pub items: &'a [AddItemSpec],
    pub objects: &'a [Debit],
    pub blades: &'a [Debit],
    pub storage: &'a [Transfer],
}

/// An individual bag object, never a template-wide or equipped debit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Debit {
    pub object: i64,
    pub id: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct Transfer {
    pub id: u32,
    pub amount: i64,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Personal {
    // Occupied includes non-stackable equipment and protected/pet items.
    pub occupied: usize,
    pub stacks: HashMap<u32, i64>,
    pub split: HashSet<u32>,
    pub blades: Vec<Debit>,
}

impl WorldStore {
    pub(crate) fn bot_tallies(&self) -> io::Result<Vec<(i64, i32, i32, i32)>> {
        let mut q=self.conn.prepare("SELECT c.id,c.pvp,c.pk,c.karma FROM characters c JOIN bot_life_state b ON b.characterId=c.id WHERE c.pvp<>0 OR c.pk<>0 OR c.karma<>0").map_err(sql_err)?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_err)
    }

    pub(crate) fn bot_soul_quests(&self) -> io::Result<HashSet<i64>> {
        self.conn
            .prepare(
                "SELECT q.characterId FROM character_quests q
               JOIN bot_life_state b ON q.characterId=b.characterId
               WHERE q.questId=350 AND q.state='started'",
            )
            .map_err(sql_err)?
            .query_map([], |r| r.get(0))
            .map_err(sql_err)?
            .collect::<Result<_, _>>()
            .map_err(sql_err)
    }

    pub(crate) fn bot_recipe_books(&self) -> io::Result<HashMap<i64, HashSet<i32>>> {
        let mut books = HashMap::<i64, HashSet<i32>>::new();
        let mut query = self
            .conn
            .prepare(
                "SELECT r.characterId,r.recipeId FROM character_recipes r
             JOIN bot_life_state b ON b.characterId=r.characterId WHERE r.type='dwarven'",
            )
            .map_err(sql_err)?;
        let mut rows = query.query([]).map_err(sql_err)?;
        while let Some(r) = rows.next().map_err(sql_err)? {
            books
                .entry(r.get(0).map_err(sql_err)?)
                .or_default()
                .insert(r.get(1).map_err(sql_err)?);
        }
        Ok(books)
    }

    /// A single scan on startup. The player warehouse is never cached here.
    pub(crate) fn bot_storage(&self) -> io::Result<HashMap<i64, Box<Personal>>> {
        let mut query = self
            .conn
            .prepare(
                "SELECT w.characterId,w.selfId,w.amount,w.enchant,w.petData IS NULL,w.id
             FROM warehouse_items w JOIN bot_life_state b ON b.characterId=w.characterId
             WHERE w.amount>0 ORDER BY w.characterId,w.id",
            )
            .map_err(sql_err)?;
        let mut stores = HashMap::<i64, Box<Personal>>::new();
        let mut rows = query.query([]).map_err(sql_err)?;
        while let Some(row) = rows.next().map_err(sql_err)? {
            let owner: i64 = row.get(0).map_err(sql_err)?;
            let stock = stores.entry(owner).or_default();
            stock.occupied += 1;
            let item: u32 = row.get(1).map_err(sql_err)?;
            let plain = row.get::<_, i64>(3).map_err(sql_err)? == 0
                && row.get::<_, bool>(4).map_err(sql_err)?;
            if plain
                && row.get::<_, i64>(2).map_err(sql_err)? == 1
                && swords::eligible(self.world_data.as_deref(), item)
            {
                stock.blades.push(Debit {
                    id: item,
                    object: row.get(5).map_err(sql_err)?,
                });
            } else if plain
                && self
                    .world_data
                    .as_ref()
                    .and_then(|w| w.item_wire.get(&item))
                    .is_some_and(|w| w.stackable)
            {
                let count = row.get::<_, i64>(2).map_err(sql_err)?;
                // Count every owned unit for consignment settlement, including
                // split legacy stacks that require row-specific withdrawal.
                if let Some(previous) = stock.stacks.get_mut(&item) {
                    stock.split.insert(item);
                    *previous = previous.saturating_add(count);
                } else {
                    stock.stacks.insert(item, count);
                }
            }
        }
        Ok(stores)
    }
}

pub(super) fn settle(
    tx: &Transaction<'_>,
    world: Option<&LoadedWorldData>,
    batch: &Inventory<'_>,
) -> io::Result<()> {
    if let Some(upgrade) = batch.upgrade {
        upgrade.apply(tx, batch.owner)?;
    }
    for change in batch.unseals {
        change.apply(tx, batch.owner)?;
    }
    if !batch.souls.is_empty() {
        soul::settle(
            tx,
            world.ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "missing soul catalog")
            })?,
            batch,
        )?;
    }
    // The seller's exact scroll and the learner's fee are in the same
    // transaction. Reject a duplicate instead of burning a second scroll.
    for &id in batch.recipes {
        let r = world
            .and_then(|w| w.recipe_by_id(id))
            .filter(|r| r.recipe_type == "dwarven")
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid bot recipe"))?;
        if tx.execute(
            "INSERT INTO character_recipes (characterId,recipeId,type) VALUES (?1,?2,?3) ON CONFLICT DO NOTHING",
            params![batch.owner,id,r.recipe_type]).map_err(sql_err)? != 1 {
            return Err(io::Error::new(io::ErrorKind::InvalidData,"recipe already learned"));
        }
    }
    if !batch.objects.is_empty() {
        let mut debit = tx
            .prepare_cached(
                "DELETE FROM items WHERE characterId=?1 AND id=?2 AND selfId=?3
              AND equipped=0 AND amount=1 AND enchant=0 AND petData IS NULL",
            )
            .map_err(sql_err)?;
        for row in batch.objects {
            if matches!(row.id, 0 | 57 | 5789 | 5790)
                || row.object <= 0
                || !world
                    .and_then(|w| w.item_wire.get(&row.id))
                    .is_some_and(|w| !w.stackable)
                || debit
                    .execute(params![batch.owner, row.object, row.id])
                    .map_err(sql_err)?
                    != 1
            {
                let current = tx
                    .query_row(
                        "SELECT characterId,selfId,amount,equipped,enchant,petData IS NOT NULL
                     FROM items WHERE id=?1",
                        [row.object],
                        |r| {
                            Ok((
                                r.get::<_, i64>(0)?,
                                r.get::<_, i64>(1)?,
                                r.get::<_, i64>(2)?,
                                r.get::<_, bool>(3)?,
                                r.get::<_, i64>(4)?,
                                r.get::<_, bool>(5)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(sql_err)?;
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "reserved bot object unavailable: owner={} object={} item={} current={current:?}",
                        batch.owner, row.object, row.id
                    ),
                ));
            }
        }
    }
    if !batch.blades.is_empty() {
        swords::settle(tx, world, batch)?;
    }
    if batch.storage.is_empty() {
        return Ok(());
    }
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "invalid bot warehouse move");
    let owner = batch.owner;
    let (race, level, mut slots):(i32,i32,i64) = tx.query_row(
        "SELECT race,COALESCE((SELECT MAX(level) FROM skills WHERE characterId=?1 AND selfId=1371),0),
         (SELECT COUNT(*) FROM warehouse_items WHERE characterId=?1 AND amount>0) FROM characters WHERE id=?1",
        [owner],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).map_err(sql_err)?;
    let capacity = crate::warehouse_limits::personal_warehouse_capacity(race, level);
    // Free slots before checking deposits even when several visits
    // coalesced in one checkpoint.
    for change in batch
        .storage
        .iter()
        .filter(|c| c.amount < 0)
        .chain(batch.storage.iter().filter(|c| c.amount > 0))
    {
        if matches!(change.id, 0 | 57 | 5789 | 5790)
            || !world
                .and_then(|w| w.item_wire.get(&change.id))
                .is_some_and(|w| w.stackable)
        {
            return Err(invalid());
        }
        let row: Option<(i64,i64)> = tx.query_row(
            "SELECT id,amount FROM warehouse_items WHERE characterId=?1 AND selfId=?2 AND enchant=0
             AND petData IS NULL AND amount>0 ORDER BY id LIMIT 1", params![owner,change.id],
            |r|Ok((r.get(0)?,r.get(1)?))
        ).optional().map_err(sql_err)?;
        let amount = row
            .map_or(0, |v| v.1)
            .checked_add(change.amount)
            .filter(|n| (0..=i64::from(i32::MAX)).contains(n))
            .ok_or_else(invalid)?;
        if let Some((id, _)) = row {
            if amount == 0 {
                tx.execute(
                    "DELETE FROM warehouse_items WHERE id=?1 AND characterId=?2",
                    params![id, owner],
                )
                .map_err(sql_err)?;
                slots -= 1;
            } else {
                tx.execute(
                    "UPDATE warehouse_items SET amount=?1 WHERE id=?2 AND characterId=?3",
                    params![amount, id, owner],
                )
                .map_err(sql_err)?;
            }
        } else {
            if amount < 1 || slots as usize >= capacity {
                return Err(invalid());
            }
            tx.execute(
                "INSERT INTO warehouse_items(characterId,selfId,name,amount,enchant,petData)
                VALUES(?1,?2,?3,?4,0,NULL)",
                params![owner, change.id, change.name, amount],
            )
            .map_err(sql_err)?;
            slots += 1;
        }
    }
    Ok(())
}
