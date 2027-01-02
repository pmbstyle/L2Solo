//! Both kinds of Lesser Giant drop both parts. For a solo clan leader
//! a small detour to an isolated soldier beats landing in a group of scouts.
use super::*;
use crate::game_server::{bots::assistance, geodata::NativeGeodata};

const OPTIONS: usize = 6;
const SURVEY: f64 = 1200.;

fn exposure(state: &WorldState, g: Goal, nearby: &mut Vec<u32>) -> f64 {
    let npc = &state.npc_world.npcs[&g.id];
    let (x, y, z) = g.point;
    let mut power = npc.template.p_atk.max(1.);
    nearby.clear();
    state
        .aoi_grid
        .query_radius_into(x.into(), y.into(), SURVEY, nearby);
    for &id in nearby.iter() {
        if id == g.id {
            continue;
        }
        let Some(other) = state.npc_world.npcs.get(&id) else {
            continue;
        };
        if other.dead || other.combat.is_some() || !other.template.is_attackable() {
            continue;
        }
        let Some((ox, oy, oz)) = position(state, id) else {
            continue;
        };
        let xy = f64::from(ox.abs_diff(x)).hypot(oy.abs_diff(y).into());
        let dz = f64::from(oz.abs_diff(z));
        let aggro = other
            .blueprint
            .as_ref()
            .map_or(npc_world::DEFAULT_HOSTILE_AGGRO_RANGE, |bp| bp.aggro_radius);
        if assistance::may_help(npc, other, xy, dz)
            || (other.template.hostile && dz <= 200. && xy <= f64::from(aggro) + REACH)
        {
            power += other.template.p_atk.max(1.);
        }
    }
    power
}

pub(super) fn choose(
    state: &WorldState,
    b: &BotState,
    q: &Journal,
    templates: &[u32],
    now: i64,
) -> Option<Goal> {
    // A live engagement is O(1). Never switch to a softer target mid-fight.
    if let Some(id) = q.target
        && state
            .npc_world
            .npcs
            .get(&id)
            .is_some_and(|n| templates.contains(&n.template.self_id))
        && let Some(g) = goal(state, b, id, true, now)
        && g.distance <= PULL
    {
        return Some(g);
    }
    let mut candidates = Vec::<Goal>::with_capacity(OPTIONS);
    let mut nearby = Vec::new();
    let mut best = None;
    for t in templates {
        candidates.clear();
        for &id in state
            .npc_world
            .clan_quest_sources
            .get(t)
            .into_iter()
            .flatten()
        {
            let Some(g) = goal(state, b, id, true, now) else {
                continue;
            };
            let at = candidates.partition_point(|c| (c.distance, c.id) < (g.distance, g.id));
            if at < OPTIONS {
                if candidates.len() == OPTIONS {
                    candidates.pop();
                }
                candidates.insert(at, g);
            }
        }
        for &g in &candidates {
            // Allow a few pull radii of extra travel for a much safer fight.
            // Use the distance beyond reach so two nearby pulls compare on risk first.
            let risk = exposure(state, g, &mut nearby);
            let cost = risk * (3. * PULL + (g.distance - PULL).max(0.));
            let key = (cost, g.distance, g.id);
            if best.is_none_or(|(old, _)| key < old) {
                best = Some((key, g));
            }
        }
    }
    best.map(|(_, g)| g)
}

/// Stop the itinerary on the near side. The visible actor performs the
/// actual approach, including its usual LOS, path, ranged and casting rules.
pub(super) fn approach(geo: &mut NativeGeodata, b: &BotState, target: Point) -> Point {
    let (x, y, z) = target;
    let dx = f64::from(b.loc_x) - f64::from(x);
    let dy = f64::from(b.loc_y) - f64::from(y);
    let length = dx.hypot(dy);
    if length < PULL {
        return target;
    }
    let to = (
        x.saturating_add((dx / length * 720.).round() as i32),
        y.saturating_add((dy / length * 720.).round() as i32),
        z,
    );
    let (_, (ax, ay, az)) = geo.walk_straight_end(target, to);
    let az = geo.floor_z(ax, ay, az).unwrap_or(az);
    let at = (ax, ay, az);
    if az.abs_diff(z) <= 180
        && geo.is_walkable_stand_point(ax, ay, az)
        && geo.can_walk_straight(at, target)
    {
        at
    } else {
        target
    }
}
