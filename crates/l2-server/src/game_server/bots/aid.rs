//! Player-to-companion aid. Bots have no connection. Keep party membership,
//! the visible entity and living-world vitals in agreement at release.
use super::*;
use crate::game_server::{
    build_vitals_status_update,
    effects::{self, ActiveEffect},
};
use l2_hot_world_core::FLAG_ALIVE;
use l2_skills_core::skill_rules::SkillSemantic;

pub(in crate::game_server) mod memory;
pub(in crate::game_server) mod hostile;

pub(in crate::game_server) fn allowed(rule: &SkillSemantic) -> bool {
    if !matches!(rule.target.as_str(), "ally" | "friendly" | "party")
        || rule.mob_only
        || rule.undead_only
        || rule.confusion_mob_only
        || rule.effect_type.as_deref() == Some("debuff")
    {
        return false;
    }
    matches!(
        rule.skill_type.as_str(),
        "heal"
            | "healPercent"
            | "healStatic"
            | "healCleanse"
            | "healHot"
            | "manaHeal"
            | "manaHealPercent"
            | "manaRecharge"
            | "combatPointHeal"
            | "balanceLife"
    ) || rule.effect_type.as_deref() == Some("buff")
        && rule.operate_type.as_deref() != Some("toggle")
        && rule.dot.is_none()
        && rule.mana_dot.is_none()
}

pub(in crate::game_server) fn companion(state: &WorldState, player: u32, target: u32) -> bool {
    member(state, player, target, false)
}

pub(in crate::game_server) fn corpse(state: &WorldState, player: u32, target: u32) -> bool {
    member(state, player, target, true)
}

fn member(state: &WorldState, player: u32, target: u32, dead: bool) -> bool {
    let id = i64::from(target);
    if target == player || state.char_to_conn.contains_key(&id) {
        return false;
    }
    let Some(&slot) = state.sim.living.by_id.get(&id) else {
        return false;
    };
    let b = &state.sim.living.bots[slot];
    let party = (b.activity == "party_companion" || b.awaiting_altar_revive())
        && state.sim.parties.group_for_char(player.into())
            .is_some_and(|(_, g)| g.roster.contains(id));
    let ritual = dead && b.awaiting_altar_revive()
        && state.sim.alliance.trials.get(&b.clan_id)
            .is_some_and(|q| q.member(id).is_some_and(|m| m.pledged && !m.loyalty_delivered))
        && state.char_to_conn.get(&i64::from(player))
            .and_then(|conn| state.sessions.get(conn))
            .and_then(|session| session.actor.as_ref())
            .is_some_and(|a| a.char_id == i64::from(player) && a.clan_id == b.clan_id);
    (party || ritual)
        && b.dead == dead
        && (b.hp <= 0.) == dead
        && (!dead || b.can_revive(state.epoch_now_ms()))
        && state
            .hot_world
            .get_entity(target)
            .is_some_and(|s| ((s.flags & FLAG_ALIVE) == 0) == dead && (s.hp <= 0.) == dead)
}

pub(in crate::game_server) fn in_range(
    state: &mut WorldState,
    player: u32,
    target: u32,
    radius: f64,
) -> bool {
    companion(state, player, target) && reaches(state, player, target, radius)
}

pub(in crate::game_server) fn corpse_in_range(
    state: &mut WorldState,
    player: u32,
    target: u32,
    radius: f64,
) -> bool {
    corpse(state, player, target) && reaches(state, player, target, radius)
}

pub(super) fn reaches(state: &mut WorldState, player: u32, target: u32, radius: f64) -> bool {
    if target == player {
        return false;
    }
    let (Some(a), Some(b)) = (
        state.hot_world.get_entity(player),
        state.hot_world.get_entity(target),
    ) else {
        return false;
    };
    let point = |p: &l2_hot_world_core::EntitySnapshot| {
        (p.x.round() as i32, p.y.round() as i32, p.z.round() as i32)
    };
    (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z) as f64 <= radius.max(0.)
        && state.geodata.has_line_of_sight(point(&a), point(&b))
}

pub(in crate::game_server) fn append_group(
    state: &mut WorldState,
    player: u32,
    radius: f64,
    targets: &mut Vec<(u32, Option<u64>)>,
) {
    let Some((_, g)) = state.sim.parties.group_for_char(player.into()) else {
        return;
    };
    let mut ids = [0; 9];
    let mut count = 0;
    for &member in g.roster.members() {
        if count == ids.len() {
            break;
        }
        if !state.char_to_conn.contains_key(&member) && state.sim.living.by_id.contains_key(&member)
        {
            ids[count] = member as u32;
            count += 1;
        }
    }
    for &target in &ids[..count] {
        if in_range(state, player, target, radius) {
            targets.push((target, None));
        }
    }
}

/// Player and NPC effects use the world clock. Bot timelines are also
/// persisted across restarts, so translate every deadline by the same offset.
fn translate(incoming: &mut ActiveEffect, now: u64, wall: u64) -> bool {
    let Some(remaining) = incoming
        .expires_at_ms
        .and_then(|v| v.checked_sub(wall))
        .filter(|&v| v > 0)
    else {
        return false;
    };
    incoming.expires_at_ms = Some(now.saturating_add(remaining));
    for tick in [&mut incoming.hot, &mut incoming.mana_hot, &mut incoming.dot, &mut incoming.mana_dot]
        .into_iter()
        .flatten()
    {
        tick.next_at_ms = now.saturating_add(tick.next_at_ms.saturating_sub(wall));
    }
    true
}

pub(in crate::game_server) fn receive(
    world: &LoadedWorldData,
    state: &mut WorldState,
    source: u32,
    target: u32,
    mut incoming: ActiveEffect,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    if !companion(state, source, target)
        || incoming.kind != l2_hot_combat_core::EffectKind::Buff
        || incoming.toggle
        || incoming.dot.is_some()
        || incoming.mana_dot.is_some()
    {
        return false;
    }
    let now = state.epoch_now_ms().max(0) as u64;
    if !translate(&mut incoming, now, wall) {
        return false;
    }
    let id = i64::from(target);
    let l = &mut state.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    if !b.buffs.receive(incoming, now) {
        return false;
    }
    super::buffs::recompute_visible(b, world, &mut l.bot_visibility);
    let Some(s) = state.hot_world.get_entity(target) else {
        return false;
    };
    let hp = b.hp;
    let mp = b.mp;
    write_vitals(state, target, hp, mp, s.cp as f64, out);
    true
}

pub(in crate::game_server) fn write_vitals(
    state: &mut WorldState,
    target: u32,
    hp: f64,
    mp: f64,
    cp: f64,
    out: &mut Vec<OutboundCmd>,
) {
    let id = i64::from(target);
    let l = &mut state.sim.living;
    let Some(&slot) = l.by_id.get(&id) else {
        return;
    };
    let b = &mut l.bots[slot];
    let Some(s) = state
        .hot_world
        .get_entity(target)
        .filter(|s| s.flags & FLAG_ALIVE != 0)
    else {
        return;
    };
    if b.dead || state.char_to_conn.contains_key(&id) {
        return;
    }
    b.hp = hp.clamp(0., b.max_hp);
    b.mp = mp.clamp(0., b.max_mp);
    let max_cp = b.profile.as_ref().map_or(s.max_cp as f64, |p| p.max_cp);
    let cp = cp.clamp(0., max_cp);
    state.hot_world.set_vitals(
        target,
        b.hp as f32,
        b.max_hp as f32,
        b.mp as f32,
        b.max_mp as f32,
        cp as f32,
        max_cp as f32,
    );
    l.bot_visibility.set_tracked_cp(id, cp, max_cp);
    let pkt = build_vitals_status_update(target as i32, b.hp, b.max_hp, b.mp, b.max_mp, cp, max_cp);
    super::bot_visibility::broadcast_bot_packet_in_state(state, id, &pkt, out);
}

pub(in crate::game_server) fn mana_terms(state: &WorldState, target: u32) -> (i32, f64) {
    let l = &state.sim.living;
    let Some(&idx) = l.by_id.get(&i64::from(target)) else {
        return (1, 0.);
    };
    let b = &l.bots[idx];
    (
        b.level,
        effects::compute_modifiers(&b.buffs.active, 0).gain_mp,
    )
}

pub(in crate::game_server) fn gain_hp(state: &WorldState, target: u32) -> Option<f64> {
    let l = &state.sim.living;
    l.bots[*l.by_id.get(&i64::from(target))?].profile.as_ref().map(|p| p.gain_hp)
}

pub(in crate::game_server) fn active(state: &WorldState, target: u32) -> Option<&[ActiveEffect]> {
    let l = &state.sim.living;
    Some(&l.bots[*l.by_id.get(&i64::from(target))?].buffs.active)
}
