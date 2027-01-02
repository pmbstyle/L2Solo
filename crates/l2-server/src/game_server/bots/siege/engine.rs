//! Siege engineers use their real inventory for casting and lifetime costs.
use super::super::loot::Bag;
use super::*;

use crate::{
    data_loader::{SkillDef, SkillLevelDef},
    game_server::{OutboundCmd, aoi::broadcast_to_npc_viewers, effects, summon},
};
use castle::weapons;
use fight::distance;
use l2_c4_protocol::game_responses::encode_move_to_location;
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};
mod tactics;
pub(super) use tactics::{Breach, Crew};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Station {
    pub strike: Point,
    pub bridge: Option<Point>,
}

fn blueprint<'a>(
    w: &'a LoadedWorldData,
    b: &BotState,
    id: u32,
) -> Option<(&'a SkillDef, &'a SkillLevelDef)> {
    let rank = roster::skill(b, id as i32)?;
    let def = w.skill_def(id)?;
    let level = def.resolve_level_def(rank)?;
    if !weapons::is_engine(id)
        || level.item_id <= 0
        || level.item_count <= 0
        || b.spare(level.item_id as u32) < i64::from(level.item_count)
        || !w.npc_templates.contains_key(&level.npc_id)
    {
        return None;
    }
    Some((def, level))
}

fn available(
    w: &LoadedWorldData,
    s: &WorldState,
    b: &BotState,
    ready: Option<u64>,
) -> Option<(u32, u64, f64)> {
    if s.npc_world.active_summon_for_owner(b.id).is_some() {
        return None;
    }
    rules::SIEGE_SUMMONS.iter().find_map(|&skill| {
        let skill = skill as u32;
        let (def, level) = blueprint(w, b, skill)?;
        if ready.is_some_and(|t| !b.buffs.available(skill, t) || b.mp < level.mp) {
            return None;
        }
        Some((skill, def.hit_time.max(1) as u64, level.mp))
    })
}

pub(super) fn land(
    w: &LoadedWorldData,
    s: &mut WorldState,
    idx: usize,
    skill: u32,
    target: u32,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let b = &s.sim.living.bots[idx];
    let id = b.id;
    if s.char_to_conn.contains_key(&id)
        || !weapons::may_target(s, id as u32, target)
        || !s.sim.living.siege.member(id).is_some_and(|m| {
            m.engineer && matches!(m.action,fight::Action::Engine(d,_) if d==target)
        })
    {
        return false;
    }
    let Some((def, level)) = blueprint(w, b, skill) else {
        return false;
    };
    let mut cost = Bag::default();
    if !cost.spend(b, level.item_id as u32, i64::from(level.item_count)) {
        return false;
    }
    let info = (
        b.name.clone(),
        0,
        super::super::visible_servitors::radius(s, id),
    );
    let Some(npc) = summon::place_servitor(
        w,
        s,
        None,
        id,
        info,
        def,
        level,
        level.npc_id,
        s.now_ms(),
        s.npc_world.aoi_radius,
        None,
        out,
    ) else {
        return false;
    };
    s.sim.living.bots[idx].spend_bag(cost);
    summon::stop_summon(s, npc, out);
    s.npc_world
        .summons
        .get_mut(&npc)
        .expect("summon was resolved for this action")
        .weapon
        .as_mut()
        .expect("summon was resolved for this action")
        .assign(target);
    true
}

fn march(
    s: &mut WorldState,
    id: u32,
    here: Point,
    post: Station,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    if !l2_hot_combat_core::can_move(&effects::npc_impairments(s, id, now)) {
        return;
    }
    let goal = post
        .bridge
        .filter(|&p| {
            distance(here, p) > 32.
                && (f64::from(here.0 - p.0) * f64::from(post.strike.0 - p.0)
                    + f64::from(here.1 - p.1) * f64::from(post.strike.1 - p.1))
                    < 0.
        })
        .unwrap_or(post.strike);
    let step = if s.geodata.can_walk_straight(here, goal) {
        goal
    } else {
        let Some(to) = s
            .geodata
            .find_path_with_options(here, goal, 18000, 32., 128.)
            .and_then(|path| path.into_iter().find(|&p| distance(here, p) > 8.))
        else {
            return;
        };
        if !s.geodata.can_walk_straight(here, to) {
            return;
        }
        to
    };
    let speed = s.npc_world.npcs[&id].template.run_spd;
    let eff = effects::compute_modifiers(
        s.npc_world
            .npc_effects
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default(),
        now,
    );
    let speed = l2_hot_combat_core::npc_effect_adjusted(
        f64::from(speed),
        eff.run_spd_add,
        eff.run_spd_mul,
        true,
    )
    .max(1.);
    if s.hot_world.set_destination(
        id,
        step.0 as f32,
        step.1 as f32,
        step.2 as f32,
        speed as f32,
    ) {
        let msg =
            encode_move_to_location(id as i32, step.0, step.1, step.2, here.0, here.1, here.2);
        broadcast_to_npc_viewers(s, id, None, &msg, out);
    }
}

/// Return a cast for the engineer, or issue a single command to an existing
/// machine. The machine has its own lifetime, movement and impact clock.
pub(super) fn operate(
    w: &LoadedWorldData,
    s: &mut WorldState,
    idx: usize,
    target: u32,
    post: Station,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> Option<(u32, u64, f64)> {
    let b = &s.sim.living.bots[idx];
    if !weapons::may_target(s, b.id as u32, target) {
        return None;
    }
    let Some(id) = s.npc_world.active_summon_for_owner(b.id) else {
        return available(w, s, b, Some(now));
    };
    let pet = s.npc_world.summons.get(&id)?;
    let arm = pet.weapon.as_ref()?;
    if !arm.bot() || arm.casting() {
        return None;
    }
    let action = if pet.summon_skill_id == 13 {
        1000
    } else {
        0x29
    };
    let e = s.hot_world.get_entity(id)?;
    if e.flags & (FLAG_MOVING | FLAG_ALIVE) != FLAG_ALIVE {
        return None;
    }
    let here = (e.x as i32, e.y as i32, e.z as i32);
    let wall = s.now_ms();
    if distance(here, post.strike) > 60. {
        march(s, id, here, post, wall, out);
    } else {
        weapons::fire(w, s, id, action, target, wall, out);
    }
    None
}

pub(in crate::game_server) fn pay_upkeep(
    s: &mut WorldState,
    id: i64,
    item: u32,
    count: i64,
) -> bool {
    let l = &mut s.sim.living;
    let Some(&idx) = l.by_id.get(&id) else {
        return false;
    };
    let b = &mut l.bots[idx];
    let mut cost = Bag::default();
    if !cost.spend(b, item, count) {
        return false;
    }
    b.spend_bag(cost);
    true
}

#[cfg(test)]
mod tests;
