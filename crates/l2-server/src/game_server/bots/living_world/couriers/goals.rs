use super::*;
use crate::game_server::{bots::hot_bot_combat::is_huntable_mob, geodata::NativeGeodata};
use l2_bot_ai_planning_core::clan_quest_buffs::{
    alliance_landing_candidates, ambition_eval_recovery,
};
use l2_hot_world_core::FLAG_ALIVE;
use notice::Message;
const REACH: f64 = 180.;
const APPROACH: f64 = 1500.;

pub(super) fn position(s: &WorldState, id: u32) -> Option<Point> {
    let p = s.hot_world.get_entity(id)?;
    Some((p.x.round() as i32, p.y.round() as i32, p.z.round() as i32))
}
pub(super) fn distance(b: &BotState, p: Point) -> f64 {
    f64::from(b.loc_x.abs_diff(p.0))
        .hypot(f64::from(b.loc_y.abs_diff(p.1)))
        .hypot(f64::from(b.loc_z.abs_diff(p.2)))
}
fn landing(geo: &mut NativeGeodata, id: i64, p: Point) -> Option<Point> {
    alliance_landing_candidates(p.0.into(), p.1.into(), id as f64)
        .into_iter()
        .find_map(|(x, y)| {
            let (x, y) = (x as i32, y as i32);
            let z = geo.floor_z(x, y, p.2).unwrap_or(p.2);
            let point = (x, y, z);
            (z.abs_diff(p.2) <= 128
                && geo.is_walkable_stand_point(x, y, z)
                && geo.can_walk_straight(point, p))
            .then_some(point)
        })
}

#[derive(Clone, Copy)]
struct Goal {
    id: u32,
    point: Point,
    distance: f64,
    fight: bool,
}
fn goal(
    w: &LoadedWorldData,
    s: &WorldState,
    b: &BotState,
    id: u32,
    fight: bool,
    now: i64,
) -> Option<Goal> {
    if fight
        && (!is_huntable_mob(w, s, b.id as u32, id, now as u64)
            || s.sim
                .living
                .bot_visibility
                .pve
                .get(&b.id)
                .is_some_and(|p| p.is_blacklisted(id, now as u64)))
    {
        return None;
    }
    let snap = s.hot_world.get_entity(id)?;
    if snap.flags & FLAG_ALIVE == 0 || snap.hp <= 0. {
        return None;
    }
    let point = (
        snap.x.round() as i32,
        snap.y.round() as i32,
        snap.z.round() as i32,
    );
    Some(Goal {
        id,
        point,
        distance: distance(b, point),
        fight,
    })
}
fn closest(
    w: &LoadedWorldData,
    s: &WorldState,
    b: &BotState,
    duty: Duty,
    leader: i64,
    now: i64,
) -> Option<Goal> {
    let (template, fight) = match duty {
        Duty::WaitForRitual | Duty::GuardLeader => return None,
        Duty::Return => return goal(w, s, b, leader as u32, false, now),
        Duty::Altar => (ALLIANCE_NPC_ALTAR, false),
        Duty::StartChests | Duty::ClaimBlood => (ALLIANCE_NPC_ATHREA, false),
        Duty::Herb(npc) => (npc, true),
        Duty::HuntChests => {
            return s
                .sim
                .alliance
                .chests
                .iter()
                .filter(|(_, v)| v.owner == b.id)
                .filter_map(|(&id, _)| goal(w, s, b, id, true, now))
                .min_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.cmp(&b.id)));
        }
    };
    let ids = s.npc_world.clan_quest_sources.get(&template)?;
    ids.iter()
        .filter(|id| !s.npc_world.quest_spawns.contains_key(id))
        .filter_map(|&id| goal(w, s, b, id, fight, now))
        .min_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.cmp(&b.id)))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn step(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    i: usize,
    leader: i64,
    duty: Duty,
    now: i64,
    out: &mut Out,
) {
    let l = &s.sim.living;
    let b = &l.bots[i];
    let id = b.id;
    let pve = l.bot_visibility.pve.get(&id);
    if pve.is_some_and(|v| v.casting()) || l.bot_visibility.is_retaliating(id) {
        return;
    }
    let threat = pve
        .and_then(|p| p.last_attacker)
        .filter(|&object| {
            s.npc_world
                .npcs
                .get(&object)
                .is_some_and(|n| n.combat.is_some_and(|c| c.target_id == id as u32))
        })
        .and_then(|object| goal(w, s, b, object, true, now))
        .filter(|g| g.distance <= 2000.);
    if threat.is_none()
        && (b.errand.is_some()
            || b.courier
                .as_ref()
                .expect("bot has an active delivery")
                .retry
                > now)
    {
        return;
    }
    let b = &mut s.sim.living.bots[i];
    if threat.is_some() && b.errand.take().is_some() {
        b.enter_courier(now)
    }
    let m = b.courier.as_mut().expect("bot has an active delivery");
    m.target = None;
    let mana =
        matches!(duty, Duty::Herb(_)) && b.profile.as_ref().is_some_and(|p| p.tactics.rest_mana);
    m.recovering = ambition_eval_recovery(
        threat.is_some(),
        b.hp / b.max_hp.max(1.),
        b.mp / b.max_mp.max(1.),
        mana,
        m.recovering,
    );
    if m.recovering {
        notice::report(s, i, leader, Message::Recover, out);
        return;
    }
    if let Some(t) = threat {
        m.target = Some(t.id);
        return;
    }
    let q = &s.sim.alliance.trials[&b.clan_id];
    let msg = match duty {
        Duty::HuntChests => {
            Message::Bingo(q.chest_attempts, q.chests.as_ref().map_or(0, |c| c.bingo))
        }
        Duty::Return => Message::Return(q.stage),
        _ => Message::Task(duty),
    };
    notice::report(s, i, leader, msg, out);
    let b = &s.sim.living.bots[i];
    let Some(g) = closest(w, s, b, duty, leader, now) else {
        return;
    };
    if g.distance > if g.fight { APPROACH } else { REACH } {
        let dest = if duty == Duty::Return && g.distance > APPROACH {
            let Some(p) = landing(&mut s.geodata, id, g.point) else {
                s.sim.living.bots[i]
                    .courier
                    .as_mut()
                    .expect("bot has an active delivery")
                    .retry = now.saturating_add(10_000);
                notice::report(s, i, leader, Message::Landing, out);
                return;
            };
            p
        } else {
            g.point
        };
        economy::march(&mut s.sim.living.bots[i], dest, now);
        return;
    }
    if g.fight {
        s.sim.living.bots[i]
            .courier
            .as_mut()
            .expect("bot has an active delivery")
            .target = Some(g.id);
        return;
    }
    let op = match duty {
        Duty::Altar => Action::Pledge,
        Duty::Return => Action::Deliver,
        Duty::ClaimBlood => Action::Blood,
        Duty::StartChests => Action::Chests {
            rolls: std::array::from_fn(|_| s.npc_world.rng.next_f64()),
        },
        _ => return,
    };
    action::submit(w, db, s, i, op, now, now, out);
}
