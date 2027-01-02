//! Fixed city shops are NPC-style sources and sinks. They have finite
//! counters, no private Adena account and no access to the supplier reserve.
//! Commit the owner's revision and the visitor's inventory together.
use super::*;
use serde_json::{Value, json};

pub(crate) struct CityTrade<'a> {
    pub player: i64,
    pub merchant: i64,
    pub name: &'a str,
    pub revision: u64,
    pub lines: &'a [AfkTradeLineRow],
    pub debits: &'a [(i64, i64)],
    pub total: i64,
    pub now: i64,
}

pub(crate) enum Basket<'a> {
    Buy,
    Sell(&'a [(i64, u32, i16, i64, bool)]),
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "stale or inconsistent city merchant order",
    )
}

impl WorldStore {
    pub(crate) fn settle_city_trade(
        &mut self,
        trade: CityTrade<'_>,
        basket: Basket<'_>,
    ) -> io::Result<Value> {
        let CityTrade {
            player,
            merchant,
            name,
            revision,
            lines,
            debits,
            total,
            now,
        } = trade;
        if player == merchant || debits.is_empty() || !(1..=i64::from(i32::MAX)).contains(&total) {
            return Err(invalid());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[player])?;
        let source: String = tx
            .query_row(
                "SELECT json_extract(statsJson,'$.nativeCityStore') FROM bot_life_state
             WHERE characterId=?1 AND activity='merchant'
             AND NOT EXISTS (SELECT 1 FROM bot_life_state WHERE characterId=?2)",
                params![merchant, player],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        let mut state: Value = serde_json::from_str(&source).map_err(|_| invalid())?;
        let side = match basket {
            Basket::Buy => 1,
            Basket::Sell(_) => 3,
        };
        if state["name"].as_str() != Some(name)
            || state["revision"].as_u64() != Some(revision)
            || state["side"].as_u64() != Some(side)
            || !state["remaining"].is_object()
        {
            return Err(invalid());
        }
        let mut sum = 0i64;
        let mut seen = HashSet::new();
        let world = self.world_data.as_deref();
        let race: i32 = tx
            .query_row(
                "SELECT race FROM characters WHERE id=?1",
                params![player],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        let slots = tx_inventory_slot_limit(&tx, player, race)?;
        match basket {
            Basket::Buy => {
                tx_consume_item_across_stacks(&tx, player, l2_world_data::ADENA_ITEM_ID, total)?;
            }
            Basket::Sell(items) if items.len() != debits.len() => return Err(invalid()),
            _ => {}
        }
        for (i, &(id, n)) in debits.iter().enumerate() {
            let line = lines.iter().find(|l| l.id == id).ok_or_else(invalid)?;
            if n < 1
                || n > line.count
                || line.enchant != 0
                || line.price < 1
                || matches!(line.self_id, 0 | 57 | 5789 | 5790)
            {
                return Err(invalid());
            }
            let key = line.self_id.to_string();
            let held = state["remaining"]
                .get(&key)
                .map_or(Some(line.initial_count), Value::as_i64)
                .ok_or_else(invalid)?;
            if held < n || held > line.initial_count {
                return Err(invalid());
            }
            state["remaining"][key] = json!(held - n);
            sum = sum
                .checked_add(n.checked_mul(line.price).ok_or_else(invalid)?)
                .ok_or_else(invalid)?;
            match basket {
                Basket::Buy => {
                    if !seen.insert(id) || held != line.count {
                        return Err(invalid());
                    }
                    tx_add_item(
                        &tx,
                        world,
                        player,
                        AddItemSpec {
                            self_id: line.self_id,
                            name: line.name.clone(),
                            amount: n,
                            enchant: 0,
                            slot: line.slot,
                            stackable: line.stackable,
                        },
                    )?;
                }
                Basket::Sell(items) => {
                    let (object, item, enchant, units, stackable) = items[i];
                    if !seen.insert(object)
                        || item != line.self_id
                        || n != units
                        || enchant != 0
                        || stackable != line.stackable
                    {
                        return Err(invalid());
                    }
                    let valid:bool=tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM items WHERE id=?1 AND characterId=?2 AND selfId=?3
                          AND enchant=0 AND equipped=0 AND petData IS NULL AND amount>=?4)",
                        params![object,player,item,n],|r|r.get(0)).map_err(sql_err)?;
                    if !valid {
                        return Err(invalid());
                    }
                    tx_consume_item(&tx, world, player, object, n, stackable)?;
                }
            }
        }
        if total != sum {
            return Err(invalid());
        }
        if matches!(basket, Basket::Sell(_)) {
            tx_add_item(
                &tx,
                world,
                player,
                AddItemSpec {
                    self_id: l2_world_data::ADENA_ITEM_ID,
                    name: "Adena".into(),
                    amount: sum,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )?;
        }
        let used: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM items WHERE characterId=?1",
                params![player],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if used as usize > slots {
            return Err(io::Error::other("visitor inventory is full"));
        }
        state["revision"] = json!(revision.checked_add(1).ok_or_else(invalid)?);
        tx.execute("UPDATE bot_life_state SET statsJson=json_set(statsJson,'$.nativeCityStore',json(?1)),updatedAt=?2 WHERE characterId=?3",
            params![state.to_string(),now,merchant]).map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&player);
        Ok(state)
    }
}
