//! Incoming hostile effects use the same eligibility, gear, control clocks and
//! periodic state as the bot's other actions. Never manufacture a connection.
use super::*;
use crate::game_server::bots::living_world::BotState;
use crate::game_server::bots::{bot_visibility, buffs, hot_bot_combat};
use crate::game_server::{arena, olympiad, pvp};
use l2_hot_combat_core::{EffectImpairments, can_take_damage};

fn live(state: &WorldState, target: u32) -> Option<&BotState> {
    let id = i64::from(target);
    let l = &state.sim.living;
    let b = l.bots.get(*l.by_id.get(&id)?)?;
    (!b.dead
        && !state.char_to_conn.contains_key(&id)
        && l.bot_visibility.is_tracked(id)
        && state
            .hot_world
            .get_entity(target)
            .is_some_and(|s| s.flags & FLAG_ALIVE != 0))
    .then_some(b)
}

pub(in crate::game_server) fn defense(
    state: &WorldState,
    target: u32,
) -> Option<(EffectImpairments, f64, f64)> {
    let b = live(state, target)?;
    let flags = b.buffs.control(state.epoch_now_ms().max(0) as u64);
    if !can_take_damage(&flags) {
        return None;
    }
    let c = state.sim.living.bot_visibility.view_combat(b.id)?;
    Some((flags, c.m_def, c.p_def))
}

pub(in crate::game_server) struct Resistance {
    pub level: i32,
    pub m_def: f64,
    pub base: [i32; 3],
    pub physical: [i32; 3],
    pub abnormal_rate_limit: bool,
    pub factor: f64,
    pub vulnerability: f64,
}

pub(in crate::game_server) fn resistance(
    world: &LoadedWorldData,
    state: &WorldState,
    target: u32,
    family: &str,
) -> Option<Resistance> {
    let b = live(state, target)?;
    let c = state.sim.living.bot_visibility.view_combat(b.id)?;
    let (base, factor) = if let Some(p) = &b.profile {
        (p.resistance_stats, p.resist.factor(family))
    } else {
        // Immediately after registration the character can have a view
        // before the first living-world job installs its prepared kit.
        let t = world.static_world.get_class_template(b.class_id)?;
        let mods = effects::compute_modifiers(&b.buffs.active, state.epoch_now_ms().max(0) as u64);
        (
            [t.base_con as i32, t.base_men as i32, t.base_wit as i32],
            crate::game_server::bots::profile::resist::Resistance::new(&mods).factor(family),
        )
    };
    let t = world.static_world.get_class_template(b.class_id)?;
    let mods = effects::compute_modifiers(&b.buffs.active, state.epoch_now_ms().max(0) as u64);
    Some(Resistance {
        physical: [t.base_str as i32, t.base_dex as i32, t.base_int as i32],
        abnormal_rate_limit: mods.abnormal_rate_limit,
        level: b.level.max(1),
        m_def: c.m_def,
        base,
        factor,
        vulnerability: c.debuff_vuln_mul.max(0.),
    })
}

#[derive(Clone, Copy)]
enum Source {
    Monster,
    Player(u32),
}

fn source_of(
    world: &LoadedWorldData,
    state: &mut WorldState,
    source: u32,
    target: u32,
) -> Option<Source> {
    if source == target || source == 0 {
        return None;
    }
    let from = state.hot_world.get_entity(source)?;
    let to = state.hot_world.get_entity(target)?;
    if from.flags & FLAG_ALIVE == 0 || to.flags & FLAG_ALIVE == 0 {
        return None;
    }
    // NPC spells have already checked range and line of sight in the hot
    // combat loop. Only accept a hit on the monster's actual opponent.
    if let Some(npc) = state.npc_world.npcs.get(&source)
        && !state.npc_world.summons.contains_key(&source)
    {
        return (!npc.dead
            && npc.template.is_attackable()
            && npc.combat.is_some_and(|c| c.target_id == target))
        .then_some(Source::Monster);
    }
    let player = if let Some(summon) = state.npc_world.summons.get(&source) {
        u32::try_from(summon.owner_char_id).ok()?
    } else {
        source
    };
    let pid = i64::from(player);
    let tid = i64::from(target);
    let session = state.sessions.get(state.char_to_conn.get(&pid)?)?;
    let caster = session.actor.as_ref()?;
    let b = live(state, target)?;
    if caster.char_id != pid
        || !session.known_bots.contains(&tid)
        || state
            .sim
            .parties
            .group_for_char(pid)
            .is_some_and(|(_, g)| g.roster.contains(tid))
        || (caster.clan_id != 0 && caster.clan_id == b.clan_id)
        || !arena::check_arena_interaction(state, player, target).0
        || olympiad::check_olympiad_interaction(state, player, target).is_some_and(|(ok, _)| !ok)
        || pvp::is_peace_zone_blocked(
            world,
            (from.x.into(), from.y.into(), from.z.into()),
            (to.x.into(), to.y.into(), to.z.into()),
        )
        || !reaches(state, source, target, f64::INFINITY)
    {
        return None;
    }
    Some(Source::Player(player))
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
    let now = state.epoch_now_ms().max(0) as u64;
    if !translate(&mut incoming, now, wall) {
        return false;
    }
    let Some(b) = live(state, target) else {
        return false;
    };
    if !can_take_damage(&b.buffs.control(now)) {
        return false;
    }
    let Some(origin) = source_of(world, state, source, target) else {
        return false;
    };
    let id = i64::from(target);
    let l = &mut state.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    incoming.source_id = source;
    let Some(stats) = b
        .buffs
        .apply_harm(incoming, matches!(origin, Source::Monster), now)
    else {
        return false;
    };
    let controls = b.buffs.control(now);
    match origin {
        Source::Monster => l.work.hot_npc_debuffs += 1,
        Source::Player(_) => l.work.hot_player_debuffs += 1,
    }
    if stats {
        buffs::recompute_visible(b, world, &mut l.bot_visibility);
        let (hp, mp) = (b.hp, b.mp);
        let cp = state
            .hot_world
            .get_entity(target)
            .map_or(0., |s| f64::from(s.cp));
        write_vitals(state, target, hp, mp, cp, out);
    }
    if controls != EffectImpairments::default() {
        hot_bot_combat::interrupt(state, id, controls, now, out);
    }
    match origin {
        Source::Player(player) => bot_visibility::notify_bot_attacked(state, target, player),
        Source::Monster => {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&id) {
                pve.last_attacker = Some(source);
                pve.wake_for_defence();
            }
        }
    }
    true
}

/// Session-independent defences use the same cached combat stats as hits.
/// The slice is borrowed only from LivingWorld so dispel can draw land rolls
/// without copying every active effect.
pub(in crate::game_server) fn dispel_view(
    l: &crate::game_server::bots::living_world::LivingWorld,
    target: u32,
) -> Option<(&[ActiveEffect], f64, f64, f64)> {
    let id = i64::from(target);
    let b = l.bots.get(*l.by_id.get(&id)?)?;
    if b.dead || !l.bot_visibility.is_tracked(id) {
        return None;
    }
    let c = l.bot_visibility.view_combat(id)?;
    Some((
        &b.buffs.active,
        c.cancel_vuln_mul,
        c.gear_reflect_skill_magic,
        c.gear_reflect_skill_physic,
    ))
}

pub(in crate::game_server) fn dispel(
    world: &LoadedWorldData,
    state: &mut WorldState,
    source: u32,
    target: u32,
    keys: &[String],
    out: &mut Vec<OutboundCmd>,
) -> usize {
    if live(state, target).is_none() {
        return 0;
    }
    // A reflected Cancel returns to its caster. All other dispels must
    // still be hostile and visible at release.
    let origin = source_of(world, state, source, target);
    if source != target && origin.is_none() {
        return 0;
    }
    let id = i64::from(target);
    let now = state.epoch_now_ms().max(0) as u64;
    let l = &mut state.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    let removed = b.buffs.dispel(keys, now);
    if removed == 0 {
        return 0;
    }
    buffs::recompute_visible(b, world, &mut l.bot_visibility);
    let (hp, mp) = (b.hp, b.mp);
    let cp = state
        .hot_world
        .get_entity(target)
        .map_or(0., |v| v.cp as f64);
    write_vitals(state, target, hp, mp, cp, out);
    if let Some(Source::Player(p)) = origin {
        bot_visibility::notify_bot_attacked(state, target, p);
    }
    removed
}
