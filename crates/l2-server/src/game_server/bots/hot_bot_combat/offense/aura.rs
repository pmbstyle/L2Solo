//! PartyClassTactics.tankMassAggroAction. Decide from current threats, then
//! query the actual area again on release. Idle monsters and other groups'
//! fights never count toward the threshold.
use super::*;
use crate::game_server::{combat, siege};
use l2_skills_core::lifecycle::aggro_hate_for_skill;

pub(super) fn ready(
    world: &LoadedWorldData,
    s: &mut WorldState,
    idx: usize,
    source: &EntitySnapshot,
    now: u64,
) -> Option<Attack> {
    let b = &s.sim.living.bots[idx];
    if b.role != "tank"
        || (b.activity != "siege"
            && b.party_id.is_none()
            && b.activity != "party_companion"
            && b.observing_raid.is_none())
    {
        return None;
    }
    let attack = *b.profile.as_ref()?.tactics.hate_aura.as_deref()?;
    if !b.buffs.available(attack.skill.skill_id, now)
        || attack.skill.mp_cost + b.max_mp * 0.08 > f64::from(source.mp)
        || attack.hp >= f64::from(source.hp)
    {
        return None;
    }
    let mut n = 0;
    for_each(world, s, source, attack.skill.range, now, |_, _| {
        n += 1;
        n < 2
    });
    (n >= 2).then_some(attack)
}

fn for_each(
    w: &LoadedWorldData,
    s: &mut WorldState,
    from: &EntitySnapshot,
    radius: f64,
    now: u64,
    mut visit: impl FnMut(u32, i64) -> bool,
) {
    let id = i64::from(from.entity_id);
    let Some(&idx) = s.sim.living.by_id.get(&id) else {
        return;
    };
    s.aoi_scratch_ids.clear();
    s.aoi_grid.query_radius_into(
        f64::from(from.x),
        f64::from(from.y),
        radius,
        &mut s.aoi_scratch_ids,
    );
    for i in 0..s.aoi_scratch_ids.len() {
        let target = s.aoi_scratch_ids[i];
        let Some(npc) = s.npc_world.npcs.get(&target).filter(|n| !n.dead) else {
            continue;
        };
        let Some(c) = npc.combat else { continue };
        let victim = i64::from(c.target_id);
        if victim == id || !may_assist(s, id, victim) {
            continue;
        }
        let b = &s.sim.living.bots[idx];
        let legal = if b.activity == "siege" {
            s.npc_world
                .siege_runtime
                .guard_by_object_id
                .contains_key(&target)
                && siege::targets::can_harm(s, from.entity_id, target)
        } else {
            !s.npc_world
                .siege_runtime
                .guard_by_object_id
                .contains_key(&target)
                && is_huntable_mob(w, s, from.entity_id, target, now)
                && !mob_has_human_player_engagement(s, target, from.entity_id)
        };
        if !legal {
            continue;
        }
        let Some(to) = s.hot_world.get_entity(target) else {
            continue;
        };
        let d = f64::from(from.x - to.x).hypot(f64::from(from.y - to.y));
        if to.flags & FLAG_ALIVE == 0
            || d > radius
            || (from.z - to.z).abs() > radius as f32
            || !s
                .geodata
                .has_line_of_sight(support::point(from), support::point(&to))
        {
            continue;
        }
        if !visit(target, npc.template.level.max(1) as i64) {
            break;
        }
    }
}

pub(super) fn land(
    w: &LoadedWorldData,
    s: &mut WorldState,
    id: i64,
    a: Attack,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let actor = id as u32;
    let Some(source) = s
        .hot_world
        .get_entity(actor)
        .filter(|p| p.flags & FLAG_ALIVE != 0)
    else {
        return;
    };
    let mut victims = Vec::new();
    let power = a.skill.power.round() as i64;
    for_each(w, s, &source, a.skill.range, now, |target, level| {
        let hate = aggro_hate_for_skill(power, level);
        if hate > 0 {
            victims.push((target, hate));
        }
        true
    });
    victims.sort_unstable();
    let hits: Vec<_> = victims.iter().map(|(id, _)| *id as i32).collect();
    crate::game_server::combat::grand::skill_seen(w, s, actor, a.skill.skill_id, a.skill.level);
    let pkt =
        encode_magic_skill_launched(actor as i32, a.skill.skill_id as i32, a.skill.level, &hits);
    broadcast_bot_packet_in_state(s, id, &pkt, out);
    for (target, hate) in victims {
        s.npc_world.record_npc_hate(target, actor, hate as f64);
        combat::retarget_npc_after_aggro_change(s, target, wall, out);
        s.sim.living.work.hot_taunts += 1;
    }
    s.sim.living.work.hot_spells += 1;
}
