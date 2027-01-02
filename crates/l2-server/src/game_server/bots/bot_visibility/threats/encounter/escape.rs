//! Evaluate the same nine headings as BotRetreatPlanner. Check hostile
//! sight radii along the entire leg, not just at the destination. Walk the
//! exact route that was checked; never warp to the winning endpoint.
use super::*;
use l2_bot_party_core::raid_safety_retreat::{
    Point3D, RetreatCandidateEvalIn, RetreatCandidateEvalOut, RetreatHazardIn, RetreatPrepareIn,
    compare_retreat_candidates, evaluate_retreat_candidate, prepare_retreat,
};
use std::collections::VecDeque;

type Point = (i32, i32, i32);
const MAX_AGGRO: f64 = 1050.; // largest C4 aggro-ranges.json entry
const LEASH: f64 = 900.;

fn grid(s: &EntitySnapshot) -> Point {
    (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
}
fn point((x, y, z): Point) -> Point3D {
    Point3D {
        loc_x: x.into(),
        loc_y: y.into(),
        loc_z: z.into(),
    }
}
fn inside(a: Point, b: Point) -> bool {
    (f64::from(a.0) - f64::from(b.0)).hypot(f64::from(a.1) - f64::from(b.1)) <= LEASH
}

fn anchor(s: &WorldState, id: i64, kite: bool) -> Option<Point> {
    if bot(s, id)?.activity == "party_companion" {
        return defense::anchor(s, id);
    }
    if !kite {
        return None;
    }
    let (owner, _) = roster(s, id);
    if owner == id {
        return None;
    }
    position(s, owner).map(|v| grid(&v))
}

fn hazards(
    s: &mut WorldState,
    id: i64,
    enemy: i64,
    from: Point3D,
    search: f64,
    now: u64,
) -> Vec<RetreatHazardIn> {
    let mut result = Vec::new();
    let nearby = &mut s.sim.living.bot_visibility.scratch_npcs;
    s.hot_world
        .query_npcs_in_radius_into(from.loc_x, from.loc_y, search, nearby);
    for &key in nearby.iter() {
        if let Some(v) = s.hot_world.get_entity(key)
            && alive(&v)
            && v.aggro_radius > 0.
        {
            result.push(RetreatHazardIn {
                loc_x: v.x.into(),
                loc_y: v.y.into(),
                aggro_radius: v.aggro_radius.into(),
            });
        }
    }
    if let Some(h) = s.sim.living.bot_visibility.defense.members.get(&id) {
        for e in h.active(now) {
            if e.attacker != enemy
                && let Some(a) = position(s, e.attacker)
            {
                result.push(RetreatHazardIn {
                    loc_x: a.x.into(),
                    loc_y: a.y.into(),
                    aggro_radius: 500.,
                });
            }
        }
    }
    result
}

#[derive(Default, Clone)]
pub(in crate::game_server::bots) struct Route {
    duration_ms: u64,
    path: VecDeque<Point>,
    started: u64,
    pub(super) kite: bool,
}
impl Route {
    pub(in crate::game_server::bots) fn step(
        &mut self,
        s: &mut WorldState,
        id: i64,
        now: u64,
        out: &mut Vec<OutboundCmd>,
    ) -> bool {
        let Some(a) = position(s, id) else {
            return false;
        };
        let here = grid(&a);
        if now.saturating_sub(self.started) >= self.duration_ms {
            return false;
        }
        while self
            .path
            .front()
            .is_some_and(|v| v.0.abs_diff(here.0) <= 3 && v.1.abs_diff(here.1) <= 3)
        {
            self.path.pop_front();
        }
        let Some(&next) = self.path.front() else {
            return false;
        };
        if let Some(anchor) = anchor(s, id, self.kite)
            && !inside(anchor, next)
        {
            return false;
        }
        defense::retreat_step(s, id, next, now, out)
    }
}

pub(super) fn plan(
    s: &mut WorldState,
    id: i64,
    enemy: i64,
    now: u64,
    kite: bool,
    budget: &mut defense::Budget,
) -> Option<Route> {
    route(
        s,
        id,
        enemy,
        now,
        if kite { Purpose::Kite } else { Purpose::Flee },
        budget,
    )
}

pub(in crate::game_server::bots) fn withdraw(
    s: &mut WorldState,
    id: i64,
    enemy: i64,
    now: u64,
    budget: &mut defense::Budget,
) -> Option<Route> {
    route(s, id, enemy, now, Purpose::Withdraw, budget)
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Kite,
    Flee,
    Withdraw,
}

fn route(
    s: &mut WorldState,
    id: i64,
    enemy: i64,
    now: u64,
    purpose: Purpose,
    budget: &mut defense::Budget,
) -> Option<Route> {
    let kite = purpose == Purpose::Kite;
    let here = grid(&position(s, id)?);
    let from = point(here);
    let threat = point(grid(&position(s, enemy)?));
    let anchor = anchor(s, id, kite);
    let prep = prepare_retreat(&RetreatPrepareIn {
        from,
        threat,
        raw_distance: match purpose {
            Purpose::Kite => 500.,
            Purpose::Flee => 900.,
            Purpose::Withdraw => 1400.,
        },
        raw_party_radius: 0.,
        raw_aggro_radius: 0.,
        max_aggro_radius: MAX_AGGRO,
        preferred_point: None,
        party_anchor: None,
    });
    let obstacles = hazards(s, id, enemy, from, prep.search_radius, now);
    let mut best: Option<(RetreatCandidateEvalOut, Vec<Point>)> = None;
    let mut detour = None;
    // Prefer direct legs. Only the highest-ranked blocked heading
    // may request A* after all direct alternatives have been tried.
    let mut direct = prep.candidates.iter();
    while let Some((c, indirect)) = direct
        .next()
        .map(|c| (c, false))
        .or_else(|| detour.take().map(|c| (c, true)))
    {
        let x = c.loc_x.round() as i32;
        let y = c.loc_y.round() as i32;
        let goal = (x, y, s.geodata.floor_z(x, y, here.2).unwrap_or(here.2));
        if anchor.is_some_and(|a| !inside(a, goal)) {
            continue;
        }
        let route = if indirect {
            let Some(path) = budget.path(s, here, goal) else {
                break;
            };
            if path.is_empty() || anchor.is_some_and(|a| path.iter().any(|&p| !inside(a, p))) {
                break;
            }
            path
        } else if s.geodata.can_walk_straight(here, goal) {
            vec![goal]
        } else {
            detour.get_or_insert(c);
            continue;
        };
        let evaluation = evaluate_retreat_candidate(
            &RetreatCandidateEvalIn {
                angle: c.angle,
                angle_rank: c.angle_rank,
                from,
                threat,
                requested_to: point(goal),
                to: point(*route.last()?),
                route: route.iter().copied().map(point).collect(),
                route_usable: true,
                low_lod_warp: false,
                route_strategy: None,
                party_anchor: None,
                party_radius: 0.,
            },
            &obstacles,
        );
        if !evaluation.moves_away || (purpose != Purpose::Flee && !evaluation.safe) {
            continue;
        }
        let safe = evaluation.safe;
        if safe
            || best.as_ref().is_none_or(|(prev, _)| {
                compare_retreat_candidates(&evaluation, prev, false).is_lt()
            })
        {
            best = Some((evaluation, route));
        }
        if safe {
            break;
        }
    }
    best.map(|(_, path)| Route {
        path: path.into(),
        started: now,
        duration_ms: if purpose == Purpose::Withdraw {
            15_000
        } else {
            4_000
        },
        kite,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::{
        bots::bot_visibility::threats::tests::fixture, clan::tests::setup_clan_runtime,
    };
    use l2_hot_world_core::{EntitySpec, FLAG_NPC};

    fn danger(s: &mut WorldState, key: u32, x: f32, y: f32, radius: f32) {
        s.hot_world
            .upsert_entity(EntitySpec {
                entity_id: key,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: 100.,
                max_hp: 100.,
                mp: 20.,
                max_mp: 20.,
                cp: 0.,
                max_cp: 0.,
                hp_regen: 0.,
                mp_regen: 0.,
                cp_regen: 0.,
                x,
                y,
                z: -2100.,
                move_speed: 100.,
                aggro_radius: radius,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
    }

    #[test]
    fn archer_checks_every_leg_and_does_not_run_through_a_pack_or_into_a_corner() {
        let (_dir, rt) = setup_clan_runtime("ranged-escape");
        let mut s = rt.state.lock().unwrap();
        let (id, _, a, _) = fixture(&rt, &mut s);
        let mut budget = defense::Budget::default();
        let straight = plan(&mut s, id, a, 1000, true, &mut budget).expect("empty field");
        assert_eq!(straight.path.back().unwrap().0, 43512);
        assert_eq!(straight.path.back().unwrap().1, 99800);
        // Both endpoints are outside aggro, but the unbent leg clips it.
        danger(&mut s, 62001, 43762., 99800., 100.);
        let around = plan(&mut s, id, a, 1000, true, &mut budget).expect("turn away from the pack");
        assert_ne!(around.path.back().unwrap().1, 99800);
        danger(&mut s, 62002, 44012., 99800., 800.);
        assert!(plan(&mut s, id, a, 1000, true, &mut budget).is_none());
        assert_eq!(
            position(&s, id).unwrap().x,
            44012.,
            "planning must never move the actor"
        );
    }

    #[test]
    fn critical_flight_is_sticky_but_a_disconnected_target_ends_it() {
        let (_dir, rt) = setup_clan_runtime("critical-flight");
        let mut s = rt.state.lock().unwrap();
        let (id, _, a, _) = fixture(&rt, &mut s);
        let i = s.sim.living.by_id[&id];
        assert!(hit(None, &mut s, id, a, 1000));
        let mut out = vec![];
        let mut budget = defense::Budget::default();
        defense::busy(&mut s, i, 1000);
        assert!(!decide(&rt.world_data, &mut s, id, 1010));
        let plan = s
            .sim
            .living
            .bot_visibility
            .defense
            .plans
            .get_mut(&id)
            .unwrap();
        plan.choice.critical_chance = 1.;
        assert!(
            s.hot_world
                .set_vitals(id as u32, 5., 100., 20., 100., 0., 0.)
        );
        assert!(decide(&rt.world_data, &mut s, id, 1020));
        assert!(move_away(&mut s, i, 1020, true, &mut budget, &mut out));
        assert!(position(&s, id).unwrap().x < 44012.);
        assert!(decide(&rt.world_data, &mut s, id, 1120));
        assert_eq!(s.sim.living.work.pvp_decisions, 1);
        assert_eq!(s.sim.living.work.pvp_critical_flights, 1);
        assert_eq!(s.sim.living.work.pvp_retreats, 1);
        s.sessions.get_mut(&2).unwrap().known_bots.clear();
        assert!(select(None, &mut s, id, 1260, 1260, a).is_none());
        assert!(!s.sim.living.bot_visibility.defense.plans.contains_key(&id));
    }
}
