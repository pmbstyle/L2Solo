//! Wide scans are for idle leaders only. Keep the eight best distinct
//! destinations in the same 6000-unit field, then check real floors and routes.
use super::safety::Gate;
use super::*;
use crate::game_server::bots::hunting_spots::HuntingSpots;
use std::collections::VecDeque;

const LIMIT: usize = 8;
const INTERVAL: u64 = 5000;
const FORGET: u64 = 30000;
pub(in crate::game_server::bots) const RADIUS: f64 = 4500.;

type Cell = (i32, i32);
fn cell(p: Point) -> Cell {
    (
        (p.0 as f64 / 128.).round() as i32,
        (p.1 as f64 / 128.).round() as i32,
    )
}

#[derive(Clone, Default)]
pub(super) struct Sweep {
    next: u64,
    recent: VecDeque<(Cell, u64)>,
}

#[derive(Clone, Copy, Default)]
struct Candidate {
    point: Point,
    entity: Option<u32>,
    key: (u8, u32, u32, Point),
}

#[derive(Default)]
struct Destinations {
    items: [Candidate; LIMIT],
    n: usize,
}
impl Destinations {
    fn consider(&mut self, item: Candidate) {
        if let Some(i) = self.items[..self.n]
            .iter()
            .position(|x| cell(x.point) == cell(item.point))
        {
            if self.items[i].key <= item.key {
                return;
            }
            self.items.copy_within(i + 1..self.n, i);
            self.n -= 1;
        }
        let i = self.items[..self.n].partition_point(|x| x.key < item.key);
        if i == LIMIT {
            return;
        }
        self.n = (self.n + 1).min(LIMIT);
        self.items.copy_within(i..self.n - 1, i + 1);
        self.items[i] = item;
    }
}

pub(in crate::game_server::bots::hot_bot_combat) fn due(p: &BotPveState, now: u64) -> bool {
    p.journey
        .as_ref()
        .is_none_or(|r| r.approach.is_none() && now >= r.search.next)
}

pub(in crate::game_server::bots::hot_bot_combat) fn searched(p: &mut BotPveState, now: u64) {
    p.journey.get_or_insert_with(Default::default).search.next = now.saturating_add(INTERVAL);
}

// The cheap near search and the rare field search share a single spatial
// query, a matchup cache and a tick budget. A distant mob is a destination,
// never an immediately actionable target.
pub(in crate::game_server::bots::hot_bot_combat) fn survey(
    world: &LoadedWorldData,
    state: &mut WorldState,
    id: i64,
    order: Orders,
    now: u64,
    nearby: &[u32],
    gate: Option<Gate>,
) {
    let Some(p) = state.sim.living.bot_visibility.pve.get_mut(&id) else {
        return;
    };
    let mut route = p.journey.take().unwrap_or_default();
    route.search.next = now.saturating_add(INTERVAL);
    route
        .search
        .recent
        .retain(|&(_, time)| now.saturating_sub(time) < FORGET);
    state.sim.living.work.field_searches += 1;
    route.approach = destination(
        world,
        state,
        id,
        order,
        now,
        &mut route.search,
        nearby,
        gate,
    );
    if let Some(p) = state.sim.living.bot_visibility.pve.get_mut(&id) {
        p.journey = Some(route);
    }
}

#[allow(clippy::too_many_arguments)]
fn destination(
    world: &LoadedWorldData,
    state: &mut WorldState,
    id: i64,
    order: Orders,
    now: u64,
    sweep: &mut Sweep,
    ids: &[u32],
    gate: Option<Gate>,
) -> Option<Point> {
    let l = &state.sim.living;
    let b = &l.bots[l.by_id[&id]];
    let objective = l.preferred_prey(world, b);
    let excluded = b.waiting_prey();
    let anchor = (b.spot_x, b.spot_y, b.spot_z);
    let mut best = Destinations::default();
    let mut consider = |point: Point, entity: Option<u32>, rank: u8| {
        let d = distance(order.at, point);
        if d > 600.
            && d <= RADIUS
            && point.2.abs_diff(order.at.2) < 500
            && HuntingSpots::same_cell(anchor, point)
            && !sweep.recent.iter().any(|&(k, _)| k == cell(point))
        {
            best.consider(Candidate {
                point,
                entity,
                key: (rank, d.round() as u32, entity.unwrap_or(0), point),
            });
        }
    };
    for &npc in ids {
        let Some(n) = state.npc_world.npcs.get(&npc) else {
            continue;
        };
        if n.dead || Some(n.template.self_id) == excluded
            || !(-12..=8).contains(&(n.template.level - b.level))
            || l.bot_visibility
                .pve
                .get(&id)
                .is_some_and(|p| p.is_blacklisted(npc, now))
            || !is_huntable_mob(world, state, id as u32, npc, now)
        {
            continue;
        }
        if let Some(s) = state.hot_world.get_entity(npc) {
            consider(
                support::point(&s),
                Some(npc),
                u8::from(n.template.self_id != objective),
            );
        }
    }
    for spot in l.hunt_index.arrivals(&l.spots, &b.spot_id) {
        if (-12.0..=8.).contains(&(spot.npc_level - b.level as f64)) {
            consider((spot.x, spot.y, spot.z), None, 2);
        }
    }
    let mut gate = gate.or_else(|| (best.n > 0).then(|| Gate::new(world, state, id)).flatten());
    let mut blocked = [(0, 0, 0); LIMIT];
    let mut unsafe_count = 0;
    let mut result = None;
    for candidate in &best.items[..best.n] {
        let pos = candidate.point;
        if let Some(npc) = candidate.entity {
            if gate
                .as_mut()
                .is_some_and(|g| !g.accepts(world, state, npc, ids))
            {
                state.sim.living.work.refused_pulls += 1;
                blocked[unsafe_count] = pos;
                unsafe_count += 1;
                continue;
            }
        } else if blocked[..unsafe_count]
            .iter()
            .any(|&p| distance(p, pos) < 700.)
        {
            continue;
        }
        if sweep.recent.len() == LIMIT {
            sweep.recent.pop_front();
        }
        sweep.recent.push_back((cell(pos), now));
        state.sim.living.work.field_surfaces += 1;
        let Some(z) = state.geodata.floor_z(pos.0, pos.1, pos.2) else {
            continue;
        };
        let point = (pos.0, pos.1, z);
        if z.abs_diff(order.at.2) >= 500
            || !state.geodata.is_walkable_stand_point(point.0, point.1, z)
            || !state.geodata.can_walk_straight(order.at, point)
        {
            continue;
        }
        state.sim.living.work.field_destinations += 1;
        result = Some(point);
        break;
    }
    result
}

pub(in crate::game_server::bots::hot_bot_combat) fn explore(
    state: &mut WorldState,
    id: i64,
    actor: &BotPveActorSnap,
    now: u64,
    budget: &mut BotPveBudget,
    out: &mut Vec<OutboundCmd>,
) {
    let goal = state
        .sim
        .living
        .bot_visibility
        .pve
        .get(&id)
        .and_then(|p| p.journey.as_ref()?.approach);
    if let Some(goal) = goal {
        walk(state, id, actor, goal, Intent::Hunt, now, budget, out);
    } else {
        stop(state, id, now, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_most_eight_cells_prefer_live_objectives_over_relative_distance() {
        let mut list = Destinations::default();
        for i in 1..=100 {
            let p = (i * 180, 1000, 0);
            list.consider(Candidate {
                point: p,
                entity: None,
                key: (2, i as u32, 0, p),
            });
        }
        let p = (179, 1000, 0);
        list.consider(Candidate {
            point: p,
            entity: Some(50),
            key: (1, 1, 50, p),
        });
        let p = (-2048, 1000, 0);
        list.consider(Candidate {
            point: p,
            entity: Some(99),
            key: (0, 2000, 99, p),
        });
        assert_eq!(list.n, 8);
        assert_eq!(list.items[0].entity, Some(99));
        assert_eq!(list.items[1].entity, Some(50));
        assert_eq!(list.items[2].point.0, 360);
        assert!(!HuntingSpots::same_cell((1, 5, 0), (-1, 5, 0)));
        assert!(!HuntingSpots::same_cell((-1, -1, 0), (-1, -1, -500)));
    }
}
