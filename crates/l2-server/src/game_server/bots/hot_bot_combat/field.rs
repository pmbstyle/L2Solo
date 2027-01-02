//! One pull decision per autonomous party. A field order lives for one pass,
//! so leaving the roster, dying or switching to a real player takes effect
//! before anyone can be sent after a stale target.
use super::*;
use motion::{Goal, Outcome, Point, Walk};
pub(super) mod safety;
pub(in crate::game_server::bots) use safety::wins_alone;
mod search;

const FOLLOW: f64 = 700.;
const WAIT: f64 = 1000.;
pub(super) const PULL_RADIUS: f64 = 1800.;

#[derive(Clone, Copy)]
pub(in crate::game_server::bots) struct Orders {
    pub(super) leader: i64,
    pub(super) at: Point,
    pub(super) slot: u8,
    pub(super) incoming: Option<u32>,
    pub(super) recovering: bool,
    wait: bool,
    target: Option<u32>,
}

#[derive(Default, Clone)]
pub(super) struct Journey {
    walk: Walk,
    approach: Option<Point>,
    next_walk: u64,
    search: search::Sweep,
}

pub(super) enum Next {
    Pull,
    Hold,
    Assist(u32),
}

pub(super) fn mana(b: &super::super::living_world::BotState) -> bool {
    l2_bot_ops_core::bot_roles::needs_party_mana_recovery(&ActorRoleInput {
        class_id: Some(i64::from(b.class_id)),
        level: Some(f64::from(b.level)),
        bot_character_id: Some(b.id),
    })
}

pub(super) fn contact(state: &WorldState, target: u32, id: i64) -> bool {
    state
        .npc_world
        .npcs
        .get(&target)
        .is_some_and(|n| !n.dead && n.combat.is_some_and(|c| c.target_id == id as u32))
}

// Solitary hunters get the same field search as a party leader without
// reserving a party slot, interfering with a companion, or counting as busy
// while idle. A new hit also wakes a sitting hunter without waiting for a scan.
pub(super) fn autonomous(b: &super::super::living_world::BotState) -> bool {
    b.activity == "hunting"
        && b.observing_raid.is_none()
        && b.errand.is_none()
        && b.profile.is_some()
        && (b.mob_id != 0 || !b.spot_id.is_empty())
}

pub(super) fn solo(
    world: &LoadedWorldData,
    state: &WorldState,
    slot: usize,
    at: Point,
    now: u64,
) -> Option<Orders> {
    let b = &state.sim.living.bots[slot];
    if !autonomous(b) {
        return None;
    }
    let id = b.id;
    let p = state.sim.living.bot_visibility.pve.get(&id)?;
    let incoming = p.last_attacker.filter(|&npc| {
        contact(state, npc, id)
            && !p.is_blacklisted(npc, now)
            && is_huntable_mob(world, state, id as u32, npc, now)
    });
    Some(Orders {
        leader: id,
        at,
        slot: 0,
        incoming,
        recovering: false,
        wait: false,
        target: None,
    })
}

impl Journey {
    pub(super) fn moving(&self) -> bool {
        self.approach.is_some()
    }
    pub(super) fn stop(&mut self) {
        self.approach = None;
        self.walk = Walk::default();
    }
}

fn orders(
    world: &LoadedWorldData,
    state: &WorldState,
    team: &[i64],
    now: u64,
) -> Option<(Orders, [i64; 9], usize)> {
    let l = &state.sim.living;
    let vis = &l.bot_visibility;
    let mut members = [0; 9];
    let mut n = 0;
    let mut at = (0, 0, 0);
    let mut wait = false;
    let mut low = false;
    let mut resting = false;
    let mut not_ready = false;
    let mut target = None;
    let mut incoming = None;
    for &id in team.iter().take(9) {
        let Some(&i) = l.by_id.get(&id) else { continue };
        let b = &l.bots[i];
        if b.dead
            || b.hp <= 0.
            || b.activity != "hunting"
            || b.observing_raid.is_some()
            || b.errand.is_some()
            || state.char_to_conn.contains_key(&id)
            || !vis.is_tracked(id)
            || vis.is_retaliating(id)
            || (n > 0 && !l.same_hunt(members[0], id))
        {
            continue;
        }
        let Some(actor) = state.hot_world.get_entity(id as u32) else {
            continue;
        };
        if actor.flags & FLAG_ALIVE == 0 {
            continue;
        }
        let pve = vis.pve.get(&id);
        let pos = support::point(&actor);
        if n == 0 {
            at = pos;
            target = pve.and_then(|p| p.target_npc_id);
        } else {
            wait |= distance(at, pos) > WAIT;
        }
        members[n] = id;
        n += 1;
        let (hp, mp) = (b.hp / b.max_hp.max(1.), b.mp / b.max_mp.max(1.));
        let mana = mana(b);
        low |= rest_below_lines(hp, mp, false, true, mana, false, false, 1.);
        resting |= pve.is_some_and(|p| p.resting);
        not_ready |= rest_below_lines(hp, mp, true, true, mana, false, false, 1.);
        if incoming.is_none()
            && let Some(pve) = pve
        {
            incoming = [pve.last_attacker, pve.target_npc_id]
                .into_iter()
                .flatten()
                .find(|&npc| {
                    contact(state, npc, id)
                        && !pve.is_blacklisted(npc, now)
                        && is_huntable_mob(world, state, id as u32, npc, now)
                });
        }
    }
    if n < 2 {
        return None;
    }
    let leader = members[0];
    target = target.filter(|&npc| {
        state.hot_world.get_entity(npc).is_some_and(|s| {
            distance(at, support::point(&s)) <= 2000.
                && is_huntable_mob(world, state, leader as u32, npc, now)
        })
    });
    let recovering = incoming.is_none() && target.is_none() && (low || resting && not_ready);
    Some((
        Orders {
            leader,
            at,
            slot: 0,
            incoming,
            recovering,
            wait,
            target,
        },
        members,
        n,
    ))
}

pub(super) fn prepare(world: &LoadedWorldData, state: &mut WorldState, tracked: &[i64], now: u64) {
    let mut index = std::mem::take(&mut state.sim.living.bot_visibility.field_orders);
    index.clear();
    let l = &state.sim.living;
    for &id in tracked {
        if index.contains_key(&id) {
            continue;
        }
        let Some(team) = l.hunting_party(id) else {
            continue;
        };
        if let Some((order, members, n)) = orders(world, state, team, now) {
            for (slot, &member) in members[..n].iter().enumerate() {
                index.insert(member, Orders { slot: slot as u8, ..order });
            }
        }
    }
    state.sim.living.bot_visibility.field_orders = index;
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 as f64 - b.0 as f64)
        .hypot(a.1 as f64 - b.1 as f64)
        .hypot(a.2 as f64 - b.2 as f64)
}

fn stop(state: &mut WorldState, id: i64, now: u64, out: &mut Vec<OutboundCmd>) {
    if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&id) {
        if pve.target_npc_id.is_some() {
            pve.clear_target();
        }
        if let Some(path) = &mut pve.journey {
            path.approach = None;
        }
    }
    if let Some(s) = state.hot_world.get_entity(id as u32) {
        let (x, y, z) = support::point(&s);
        emit_stop_move_if_moving(state, id, x, y, z, 0, now, out);
    }
}

#[derive(Clone, Copy)]
pub(super) enum Intent {
    Follow,
    Trail,
    Hunt,
    Defense,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn walk(
    state: &mut WorldState,
    id: i64,
    actor: &BotPveActorSnap,
    goal: Point,
    intent: Intent,
    now: u64,
    budget: &mut BotPveBudget,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(p) = state.sim.living.bot_visibility.pve.get_mut(&id) else {
        return;
    };
    if p.target_npc_id.is_some() {
        p.clear_target();
    }
    let mut route = p.journey.take().unwrap_or_default();
    // A leader moving by a few units should not invalidate the follower's
    // entire native route on every simulation frame.
    let goal = route
        .approach
        .filter(|&old| match intent {
            Intent::Follow => distance(old, goal) < 128.,
            Intent::Trail => distance(old, goal) < 90.,
            Intent::Defense => distance(old, goal) < 24.,
            Intent::Hunt => false,
        })
        .unwrap_or(goal);
    route.approach = Some(goal);
    if now >= route.next_walk {
        let outcome = route.walk.approach(
            state,
            id,
            actor,
            goal,
            match intent {
                Intent::Follow => Goal::Formation,
                Intent::Trail => Goal::Interaction(32.),
                Intent::Hunt => Goal::Interaction(90.),
                Intent::Defense => Goal::Interaction(8.),
            },
            now,
            budget,
            out,
        );
        match outcome {
            Outcome::Arrived => {
                route.approach = None;
            }
            Outcome::Moving => {
                route.next_walk = now.saturating_add(PVE_MOVE_STEP_INTERVAL_MS);
            }
            Outcome::Blocked(obstacle) => {
                obstacle.trace(
                    state,
                    id,
                    now,
                    goal,
                    match intent { Intent::Follow | Intent::Trail => "regroup", Intent::Hunt => "hunt", Intent::Defense => "defend" },
                    state.sim.living.work.hunt_route_failures,
                );
                route.approach = None;
                route.walk = Walk::default();
                route.next_walk = now.saturating_add(1000);
                state.sim.living.work.hunt_route_failures += 1;
                stop(state, id, now, out);
            }
        }
    }
    if let Some(p) = state.sim.living.bot_visibility.pve.get_mut(&id) {
        p.journey = Some(route);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn guide(
    world: &LoadedWorldData,
    state: &mut WorldState,
    id: i64,
    actor: &BotPveActorSnap,
    order: Orders,
    now: u64,
    budget: &mut BotPveBudget,
    out: &mut Vec<OutboundCmd>,
) -> Next {
    let Some(entity) = state.hot_world.get_entity(id as u32) else {
        return Next::Hold;
    };
    let here = support::point(&entity);
    let p = state.sim.living.bot_visibility.pve.get(&id);
    let following = p
        .and_then(|p| p.journey.as_ref())
        .is_some_and(|j| j.approach.is_some());
    let gap = distance(order.at, here);
    if order.incoming.is_none() && id != order.leader {
        let leader_move = state.sim.living.bot_visibility.pve.get(&order.leader)
            .and_then(|p| p.last_move_target);
        let trailing = order.target.is_none() && leader_move.is_some();
        let threshold = match (following, trailing) {
            (true, true) => 210.,
            (false, true) => 350. + 17. * f64::from(order.slot),
            (true, false) => 460.,
            (false, false) => FOLLOW,
        };
        if gap > threshold {
            if !following {
                state.sim.living.work.regroups += 1;
            }
            if p.and_then(|p| p.journey.as_ref()).is_some_and(|r| now < r.next_walk) {
                return Next::Hold;
            }
            let trail = formation::trail(state, id, here, order, leader_move);
            if let Some(goal) = trail {
                walk(state, id, actor, goal, Intent::Trail, now, budget, out);
            } else if gap > 460. {
                walk(state, id, actor, order.at, Intent::Follow, now, budget, out);
            } else {
                stop(state, id, now, out);
            }
            return Next::Hold;
        }
    }
    let target = order.incoming.or(order.target);
    if let Some(tid) = target.filter(|&tid| {
        !p.is_some_and(|p| p.is_blacklisted(tid, now))
            && state
                .hot_world
                .get_entity(tid)
                .is_some_and(|s| distance(here, support::point(&s)) <= PVE_MAX_TARGET_DIST)
            && is_huntable_mob(world, state, id as u32, tid, now)
    }) {
        if let Some(p) = state.sim.living.bot_visibility.pve.get_mut(&id) {
            if let Some(route) = &mut p.journey {
                route.approach = None;
            }
            p.resting = false;
            if p.target_npc_id != Some(tid) && id != order.leader {
                state.sim.living.work.party_assists += 1;
            }
        }
        return Next::Assist(tid);
    }
    if id != order.leader || order.wait {
        stop(state, id, now, out);
        return Next::Hold;
    }
    if let Some(goal) = p.and_then(|p| p.journey.as_ref()?.approach)
        && p.is_some_and(|p| p.next_scan_ms > now)
    {
        walk(state, id, actor, goal, Intent::Hunt, now, budget, out);
        return Next::Hold;
    }
    Next::Pull
}

pub(in crate::game_server::bots) use search::RADIUS;
pub(super) use search::{due, explore, searched, survey};

#[cfg(test)]
mod tests;
