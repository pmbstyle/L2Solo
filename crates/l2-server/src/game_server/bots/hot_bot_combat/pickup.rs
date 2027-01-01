//! Real drops from visible autonomous hunts. A plan holds ground IDs only.
//! Whoever actually picks the item up first owns it. Despawn, eviction, a
//! player's pickup or a full bag cannot mint a second copy from a stale plan.
use super::motion::{Goal, Outcome, Point, Walk};
use super::*;
use crate::game_server::{
    bots::loot::KillLoot,
    ground_items::{self, GroundItem},
    kill_rewards,
};
use l2_c4_protocol::game_responses::encode_pickup_item;
use l2_cold_world_core::rng::FastRng;
use std::collections::VecDeque;

#[derive(Clone, Copy)]
struct Pile {
    id: u32,
    preferred: i64,
    attempted: u16,
}
pub(in crate::game_server::bots) struct Collection {
    queue: VecDeque<Pile>,
    owners: Box<[i64]>,
    walk: Walk,
    pub(super) expires: u64,
    next: u64,
}

fn standing(state: &WorldState, id: i64, at: Point) -> Option<f64> {
    let l = &state.sim.living;
    let b = &l.bots[*l.by_id.get(&id)?];
    if b.dead
        || b.hp <= 0.
        || b.activity != "hunting"
        || state.char_to_conn.contains_key(&id)
        || !l.bot_visibility.is_tracked(id)
    {
        return None;
    }
    let s = state.hot_world.get_entity(id as u32)?;
    let dist = (s.x as f64 - at.0 as f64)
        .hypot(s.y as f64 - at.1 as f64)
        .hypot(s.z as f64 - at.2 as f64);
    (s.flags & FLAG_ALIVE != 0 && dist <= PARTY_REWARD_RADIUS).then_some(dist)
}

/// Spawn on a reachable surface. The same ground world and eviction policy
/// serve players and bots. Sweep rewards stay with the spoiler.
#[allow(clippy::too_many_arguments)]
pub(super) fn drop_at(
    world: &LoadedWorldData,
    state: &mut WorldState,
    at: Point,
    members: &[i64],
    loot: KillLoot,
    rng: &mut FastRng,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    // Spawn data can place a whole NPC group at one approximate height.
    // Anchor the scatter and its fallback on the corpse's actual terrain layer.
    let floor = state.geodata.floor_z(at.0, at.1, at.2).unwrap_or(at.2);
    let at = (at.0, at.1, floor);
    let mut queue = VecDeque::new();
    let preferred = members[loot.owner];
    let entries = std::iter::once((57, loot.adena.max(0) as u64))
        .chain(loot.items.into_iter().map(|r| (r.self_id, r.amount)));
    for (id, amount) in entries {
        if amount == 0 || id == 0 {
            continue;
        }
        let (name, stackable, mass) = kill_rewards::dropped_item_meta(world, id);
        for n in kill_rewards::drop_instances(amount, stackable) {
            let (x, y) = kill_rewards::scatter_point(at.0, at.1, rng);
            let z = state.geodata.floor_z(x, y, at.2).unwrap_or(at.2);
            let (x, y, z) =
                if z.abs_diff(at.2) <= 96 && state.geodata.can_walk_straight(at, (x, y, z)) {
                    (x, y, z)
                } else {
                    at
                };
            let ground = ground_items::spawn_ground_item_and_notify(
                state,
                None,
                state.npc_world.aoi_radius,
                id,
                name.clone(),
                n,
                0,
                stackable,
                mass,
                x,
                y,
                z,
                out,
            );
            queue.push_back(Pile {
                id: ground,
                preferred,
                attempted: 0,
            });
            state.sim.living.work.ground_drops += 1;
        }
    }
    if queue.is_empty() {
        return;
    }
    let Some((_, id)) = members
        .iter()
        .filter_map(|&id| {
            let d = standing(state, id, at)?;
            (!state.sim.living.bot_visibility.is_retaliating(id)).then_some((d, id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
    else {
        return;
    };
    let visibility = &mut state.sim.living.bot_visibility;
    let task = visibility
        .collections
        .entry(id)
        .or_insert_with(|| Collection {
            queue: VecDeque::new(),
            owners: members.into(),
            walk: Walk::default(),
            expires: now.saturating_add(30000),
            next: now.saturating_add(PVE_POST_KILL_DELAY_MS),
        });
    if task.owners.as_ref() == members {
        task.queue.append(&mut queue);
    }
}

/// Keep the same ground object, expiry and party roll while another hunter
/// tries a different approach. At most one attempt per member per drop.
fn substitute(state: &WorldState, task: &mut Collection, blocked: i64, at: Point) -> Option<i64> {
    let pile = task.queue.front_mut()?;
    let slot = task.owners.iter().position(|&id| id == blocked)?;
    pile.attempted |= 1u16.checked_shl(slot as u32)?;
    let vis = &state.sim.living.bot_visibility;
    task.owners
        .iter()
        .enumerate()
        .filter_map(|(i, &id)| {
            if pile.attempted & 1u16.checked_shl(i as u32)? != 0
                || !may_assist(state, blocked, id)
                || vis.collections.contains_key(&id)
                || vis.is_retaliating(id)
                || vis.pve.get(&id).is_some_and(|p| {
                    p.casting()
                        || p.resting
                        || p.target_npc_id
                            .is_some_and(|t| state.npc_world.npcs.get(&t).is_some_and(|m| !m.dead))
                })
            {
                return None;
            }
            Some((standing(state, id, at)?, id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, id)| id)
}

fn settle(
    world: &LoadedWorldData,
    state: &mut WorldState,
    collector: i64,
    owners: &[i64],
    item: &GroundItem,
    preferred: i64,
) -> bool {
    if item.amount <= 0
        || item.amount > i32::MAX as i64
        || item.enchant != 0
        || item.pet_data.is_some()
    {
        return false;
    }
    let mut slots = [0usize; 9];
    let mut n = 0;
    for &id in owners {
        if n == slots.len()
            || !may_assist(state, collector, id)
            || standing(state, id, (item.x, item.y, item.z)).is_none()
        {
            continue;
        }
        slots[n] = state.sim.living.by_id[&id];
        n += 1;
    }
    let l = &mut state.sim.living;
    let slots = &slots[..n];
    if !slots.iter().any(|&i| l.bots[i].id == collector) {
        return false;
    }
    if item.self_id == 57 {
        let share = item.amount / n as i64;
        let left = item.amount % n as i64;
        let amount = |k: usize| share + i64::from(k < (left as usize));
        if slots
            .iter()
            .enumerate()
            .any(|(k, &i)| l.bots[i].adena > i64::from(i32::MAX) - amount(k))
        {
            return false;
        }
        for (k, &i) in slots.iter().enumerate() {
            if amount(k) > 0 {
                l.bots[i].adena += amount(k);
                if n > 1 {
                    l.link_snapshot(l.bots[i].id);
                }
            }
        }
        l.work.ground_adena += item.amount as u64;
    } else {
        if let Some(taken) = l.agreed_pickup(
            world,
            slots,
            item.self_id,
            &item.name,
            item.amount,
            item.stackable,
            preferred,
            false,
        ) {
            return taken;
        }
        if l.material_pickup(
            world,
            slots,
            item.self_id,
            &item.name,
            item.amount,
            item.stackable,
            None,
        ) || l.gear_pickup(
            world,
            slots,
            item.self_id,
            &item.name,
            item.amount,
            preferred,
        ) {
            return true;
        }
        // Prefer the original party roll. Recheck both membership and capacity
        // after walking and allow another eligible member to take a full bag's roll.
        let start = slots
            .iter()
            .position(|&i| l.bots[i].id == preferred)
            .unwrap_or(0);
        let Some(&idx) =
            slots.iter().cycle().skip(start).take(n).find(|&&i| {
                l.bots[i].can_receive(world, item.self_id, item.amount, item.stackable)
            })
        else {
            return false;
        };
        l.bots[idx].bag.push(crate::persistence::AddItemSpec {
            self_id: item.self_id,
            name: item.name.clone(),
            amount: item.amount,
            enchant: 0,
            slot: world
                .item_wire
                .get(&item.self_id)
                .map_or(0, |w| w.slot as i32),
            stackable: item.stackable,
        });
        l.work.loot_stacks += 1;
        l.bots[idx].gear_progress(&mut l.work, l.last_tick_ms, 0, 0, false);
    }
    true
}

fn claim(
    world: &LoadedWorldData,
    state: &mut WorldState,
    id: i64,
    owners: &[i64],
    p: Pile,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(item) = state.ground_items.get(p.id).cloned() else {
        return;
    };
    if !settle(world, state, id, owners, &item, p.preferred) {
        state.sim.living.work.ground_declines += 1;
        return;
    }
    // The simulation is single-owner here, with no yielding between validation
    // and removal. Visuals follow the successful transfer.
    state.ground_items.take(item.id);
    let pkt = encode_pickup_item(id as i32, item.id as i32, item.x, item.y, item.z);
    broadcast_bot_packet_in_state(state, id, &pkt, out);
    ground_items::delete_ground_item_for_viewers(state, item.id, out);
    state.sim.living.work.ground_pickups += 1;
}

pub(super) fn tick(
    world: &LoadedWorldData,
    state: &mut WorldState,
    id: i64,
    actor: &BotPveActorSnap,
    now: u64,
    budget: &mut BotPveBudget,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let l = &mut state.sim.living;
    if l.bot_visibility.collections.is_empty() {
        return false;
    }
    let Some(mut task) = l.bot_visibility.collections.remove(&id) else {
        return l.hunting_party(id).is_some_and(|peers| {
            peers.iter().any(|p| {
                l.bot_visibility
                    .collections
                    .get(p)
                    .is_some_and(|t| now < t.expires && t.owners.contains(&id))
            })
        });
    };
    if now >= task.expires {
        l.work.ground_timeouts += 1;
        return false;
    }
    if now < task.next {
        l.bot_visibility.collections.insert(id, task);
        return true;
    }
    // Drain vanished references before choosing a leg. Never follow a stale
    // coordinate or fall back to the original drop contents.
    while let Some(pile) = task.queue.front().copied() {
        let Some(item) = state.ground_items.get(pile.id) else {
            task.queue.pop_front();
            state.sim.living.work.ground_missing += 1;
            continue;
        };
        let goal = (item.x, item.y, item.z);
        let reach = ground_items::PICKUP_BASE_REACH + actor.radius.max(0.);
        match task.walk.approach(
            state,
            id,
            actor,
            goal,
            Goal::Interaction(reach),
            now,
            budget,
            out,
        ) {
            Outcome::Moving => {}
            Outcome::Blocked(reason) => {
                reason.trace(
                    state,
                    id,
                    now,
                    goal,
                    "pickup",
                    state.sim.living.work.ground_blocked,
                );
                state.sim.living.work.ground_blocked += 1;
                task.walk = Walk::default();
                if let Some(other) = substitute(state, &mut task, id, goal) {
                    task.next = now.saturating_add(PVE_MOVE_STEP_INTERVAL_MS);
                    state.sim.living.work.ground_reassignments += 1;
                    state
                        .sim
                        .living
                        .bot_visibility
                        .collections
                        .insert(other, task);
                    return true;
                }
                task.queue.pop_front();
            }
            Outcome::Arrived => {
                task.queue.pop_front();
                claim(world, state, id, &task.owners, pile, out);
                task.next = now.saturating_add(300);
            }
        }
        if !task.queue.is_empty() {
            state.sim.living.bot_visibility.collections.insert(id, task);
        }
        return true;
    }
    false
}

#[cfg(test)]
mod tests;
