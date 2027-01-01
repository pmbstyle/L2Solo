//! A single receipt for players and companions. Lobby UI, cursor, movement
//! and item deletion follow the durable transaction in that order of ownership.
use super::*;
use crate::game_server::ground_items::{GroundItem, actor_pickup_capacity_refusal};
use crate::persistence::AddItemSpec;
use l2_c4_protocol::game_responses::{encode_action_failed, encode_pickup_item};

#[derive(Debug, PartialEq)]
pub(super) enum Result {
    Done,
    Retry,
    Decline,
}

fn receives(
    world: &LoadedWorldData,
    state: &WorldState,
    db: &WorldStore,
    id: i64,
    item: &GroundItem,
    amount: i64,
) -> bool {
    if let Some(&idx) = state.sim.living.by_id.get(&id) {
        let b = &state.sim.living.bots[idx];
        return if item.self_id == 57 {
            b.adena >= 0 && b.adena <= i32::MAX as i64 - amount
        } else {
            b.can_receive(world, item.self_id, amount, item.stackable)
        };
    }
    let Some(actor) = state
        .char_to_conn
        .get(&id)
        .and_then(|c| state.sessions.get(c))
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.actor.as_ref())
    else {
        return false;
    };
    actor_pickup_capacity_refusal(
        world,
        db,
        id,
        actor.race,
        actor.expand_inventory_level,
        actor.max_load,
        item.self_id,
        item.enchant,
        item.stackable,
        item.mass,
        amount,
        false,
        &[],
    )
    .is_none()
}

fn nearby(state: &WorldState, id: i64, item: &GroundItem) -> bool {
    let Some(s) = state.hot_world.get_entity(id as u32) else {
        return false;
    };
    if let Some(&idx) = state.sim.living.by_id.get(&id) {
        let bot = &state.sim.living.bots[idx];
        if bot.dead || bot.activity != "party_companion" {
            return false;
        }
    } else if !state.char_to_conn.contains_key(&id) {
        return false;
    }
    s.hp > 0.
        && s.flags & FLAG_ALIVE != 0
        && (s.x as f64 - item.x as f64)
            .hypot(s.y as f64 - item.y as f64)
            .hypot(s.z as f64 - item.z as f64)
            <= js::PARTY_LOOT_RADIUS
}

fn cash(
    mut ids: Vec<i64>,
    amount: i64,
    mut accepts: impl FnMut(i64, i64) -> bool,
) -> Vec<(i64, i64)> {
    // Capacities must be checked against the *new* share after exclusions.
    while !ids.is_empty() {
        let shares = js::adena_allocations(amount as f64, ids.len());
        if let Some(i) = shares
            .iter()
            .enumerate()
            .position(|(i, &n)| !accepts(ids[i], n as i64))
        {
            ids.remove(i);
        } else {
            return ids
                .into_iter()
                .zip(shares.into_iter().map(|v| v as i64))
                .collect();
        }
    }
    vec![]
}

#[allow(clippy::too_many_arguments)]
pub(super) fn claim(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    pid: u64,
    picker: i64,
    ground: u32,
    auto: bool,
    out: &mut Vec<OutboundCmd>,
) -> Result {
    let Some(item) = state.ground_items.get(ground).cloned() else {
        return Result::Decline;
    };
    if !(1..=i32::MAX as i64).contains(&item.amount) || item.pet_data.is_some() || item.enchant != 0
    {
        return Result::Decline;
    }
    let Some((active, group)) = state.sim.parties.group_for_char(picker) else {
        return Result::Decline;
    };
    if active != pid {
        return Result::Decline;
    }
    let distribution = group.roster.distribution();
    let leader = group.roster.leader();
    let ids: Vec<_> = std::iter::once(leader)
        .chain(
            group
                .roster
                .members()
                .iter()
                .copied()
                .filter(|&i| i != leader),
        )
        .filter(|&id| nearby(state, id, &item))
        .collect();
    if !ids.contains(&picker) {
        return Result::Decline;
    }
    let mut db = if auto {
        let Ok(db) = store.try_lock() else {
            return Result::Retry;
        };
        db
    } else {
        let Ok(db) = store.lock() else {
            return Result::Decline;
        };
        db
    };
    if !state.sim.living.inventory_ready() {
        return Result::Retry;
    }
    let mut cursor = None;
    let grants = if item.self_id == 57 {
        cash(ids, item.amount, |id, amount| {
            receives(world, state, &db, id, &item, amount)
        })
    } else {
        let members: Vec<_> = ids
            .iter()
            .map(|&id| js::LootMemberInput {
                actor_id: id as f64,
                can_receive: receives(world, state, &db, id, &item, item.amount),
                usefulness: 0.,
            })
            .collect();
        let current = state.sim.parties.party_loot_cursor(pid);
        let query = js::ResolveLootInput {
            self_id: item.self_id as f64,
            spoil: false,
            looter_in_members: true,
            distribution: distribution as f64,
            item_last_loot_index: current as f64 - 1.,
            rand_unit: state.npc_world.rng.next_f64(),
            has_agreement: false,
            agreement_mode: None,
            agreement_spoil: None,
            help_funded: false,
            help_item_id: None,
            help_payer_id: None,
            members,
        };
        let plan = js::resolve_loot(&query);
        let sel = match plan.target.as_str() {
            "looter" => ids.iter().position(|&id| id == picker),
            "leader" => ids.iter().position(|&id| id == leader),
            "member" => plan.member_index.map(|n| n as usize),
            _ => None,
        };
        let Some(index) = sel.filter(|&i| query.members.get(i).is_some_and(|m| m.can_receive))
        else {
            return Result::Decline;
        };
        cursor = plan.next_last_loot_index.map(|i| i as usize + 1);
        vec![(ids[index], item.amount)]
    };
    if grants.is_empty() || grants.iter().map(|r| r.1).sum::<i64>() != item.amount {
        return Result::Decline;
    }
    let mut wallets = Vec::new();
    let mut inventory = Vec::new();
    for &(id, amount) in &grants {
        if item.self_id == 57 && state.sim.living.by_id.contains_key(&id) {
            wallets.push((id, amount));
        } else {
            let slot = if items::item_is_wearable(world, item.self_id) {
                world
                    .item_wire
                    .get(&item.self_id)
                    .map_or(0, |w| w.slot as i32)
            } else {
                0
            };
            inventory.push((
                id,
                AddItemSpec {
                    self_id: item.self_id,
                    name: item.name.clone(),
                    amount,
                    enchant: item.enchant,
                    slot,
                    stackable: item.stackable,
                },
            ));
        }
    }
    let Ok(rows) = db.settle_party_drops(&inventory, &wallets) else {
        return Result::Decline;
    };
    drop(db);
    let l = &mut state.sim.living;
    for (id, amount) in wallets {
        l.bots[l.by_id[&id]].adena += amount;
        l.work.ground_adena += amount as u64;
        l.link_snapshot(id);
    }
    for (id, row) in rows {
        if let Some(&i) = l.by_id.get(&id) {
            l.bots[i].apply_receipt(row);
            l.work.loot_stacks += 1;
        }
    }
    l.work.ground_pickups += 1;
    if let Some(next) = cursor {
        state.sim.parties.commit_party_loot_cursor(pid, next);
    }
    state.ground_items.take(ground);
    let pickup = encode_pickup_item(picker as i32, ground as i32, item.x, item.y, item.z);
    if let Some(&cid) = state.char_to_conn.get(&picker) {
        queue_send(&mut state.sessions, cid, &encode_action_failed(), out);
        if let Some(s) = state.hot_world.get_entity(picker as u32) {
            let head = state
                .sessions
                .get(&cid)
                .and_then(|s| s.actor.as_ref())
                .map_or(0, |a| a.head);
            let stop = encode_stop_move(
                picker as i32,
                s.x.round() as i32,
                s.y.round() as i32,
                s.z.round() as i32,
                head,
            );
            aoi::broadcast_to_player_and_viewers(state, cid, &stop, out);
        }
        aoi::broadcast_to_player_and_viewers(state, cid, &pickup, out);
    } else {
        broadcast_bot_packet_in_state(state, picker, &pickup, out);
    }
    ground_items::delete_ground_item_for_viewers(state, ground, out);
    for (id, amount) in grants {
        if let Some(&cid) = state.char_to_conn.get(&id) {
            items::refresh_actor_equipment_and_stats(
                world, store, state, cid, true, false, true, out,
            );
            ground_items::transmit_pickup_console_text(state, cid, item.self_id, amount, out);
        }
    }
    Result::Done
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn whole_adena_and_rechecked_capacity() {
        assert_eq!(cash(vec![1, 2, 3], 2, |_, _| true), [(1, 1), (2, 1)]);
        assert_eq!(
            cash(vec![1, 2, 3], 10, |_, _| true),
            [(1, 4), (2, 3), (3, 3)]
        );
        assert_eq!(
            cash(vec![1, 2, 3], 10, |id, n| id == 3 || id == 1 && n <= 4),
            [(3, 10)]
        );
        assert!(cash(vec![1, 2], 11, |_, _| false).is_empty());
    }
}
