//! Skill secondary effects use the same land roll, stacking, interruption,
//! periodic ticker and broadcasts as a player. Never ask for a client
//! session to reconstruct a bot's shots after the paid release.
use super::BotCombatSkill;
use crate::{
    data_loader::LoadedWorldData,
    game_server::{
        OutboundCmd, WorldState,
        effects::{self, EffectCaster},
    },
    persistence::WorldStore,
};
use l2_hot_combat_core::shots::LoadedShots;
use l2_hot_world_core::FLAG_ALIVE;
use std::sync::{Arc, Mutex};

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots) fn on_hit(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    source: u32,
    target: u32,
    level: i32,
    skill: BotCombatSkill,
    shots: LoadedShots,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let standalone = world.attack_effects.control(skill.skill_id, skill.level);
    let Some(rule) = standalone.or_else(|| world.attack_effects.get(skill.skill_id, skill.level))
    else {
        return;
    };
    if !state
        .hot_world
        .get_entity(target)
        .is_some_and(|t| t.hp > 0. && t.flags & FLAG_ALIVE != 0)
    {
        return;
    }
    let Some(def) = world.skill_def(skill.skill_id) else {
        return;
    };
    let Some(stats) = state
        .sim
        .living
        .bot_visibility
        .view_combat(i64::from(source))
    else {
        return;
    };
    let caster = EffectCaster {
        level: level.into(),
        m_atk: stats.m_atk,
        shots,
    };
    let magic_level = def
        .resolve_level_def(skill.level)
        .and_then(|lv| lv.magic_level);
    // Reflection keeps the original land stats and shots. The reflector
    // becomes the hostile source for interruption and effect ownership.
    let reflected = crate::game_server::skills::reflects_hostile(state, target, skill.magic, wall);
    let (origin, recipient) = if reflected {
        (target, source)
    } else {
        (source, target)
    };
    state.sim.living.work.hot_debuff_rolls += 1;
    if effects::roll_effect_land_from(
        world,
        state,
        source,
        recipient,
        skill.skill_id as i32,
        skill.level,
        skill.magic,
        rule,
        magic_level,
        false,
        Some(caster),
        wall,
        out,
    ) && effects::apply_landed_semantic_effect_to_target(
        world,
        store,
        state,
        origin,
        recipient,
        skill.skill_id,
        skill.level,
        &def.name,
        def.buff.into(),
        rule,
        false,
        wall,
        state.npc_world.show_monster_level,
        out,
    ) {
        state.sim.living.work.hot_debuffs += 1;
    }
}
