//! Positional attacks share the player's visible hit rules. A cold fight
//! carries no heading, so it can never establish a rear-only requirement.
use super::{Attack, BotCombatSkill, BotState};
use crate::{
    data_loader::LoadedWorldData,
    game_server::{
        WorldState,
        blow_skills::{self, Blow, BlowResult},
        effects,
    },
};
use l2_cold_world_core::{
    hit_rules::{self as hit, CombatView, HitResult},
    rng::ColdRng,
};
use l2_hot_combat_core::position_context;

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots) fn hot(
    world: Option<&LoadedWorldData>,
    state: &mut WorldState,
    id: i64,
    entity: u32,
    target: u32,
    spec: Blow,
    skill: BotCombatSkill,
    base_crit: f64,
    soulshot: bool,
    now: u64,
    wall: u64,
) -> BlowResult {
    let Some(victim) = blow_skills::resolve_blow_target(world, state, target, wall) else {
        return BlowResult::Miss;
    };
    let l = &mut state.sim.living;
    let (Some(&slot), Some(stats), Some(a), Some(t)) = (
        l.by_id.get(&id),
        l.bot_visibility.view_combat(id),
        state.hot_world.get_entity(entity),
        state.hot_world.get_entity(target),
    ) else {
        return BlowResult::Miss;
    };
    l.work.blow_attacks += 1;
    // Rotation between selection and impact must invalidate a rear stab.
    if spec.requires_rear()
        && !position_context(
            a.x.into(),
            a.y.into(),
            t.x.into(),
            t.y.into(),
            victim.head,
            false,
        )
        .behind
    {
        return BlowResult::Miss;
    }
    let result = blow_skills::roll_blow(
        world,
        stats,
        &l.bots[slot].buffs.active,
        &a,
        &t,
        &victim,
        spec,
        skill.trait_kind,
        skill.power,
        base_crit,
        soulshot,
        now,
        &mut state.npc_world.rng,
    );
    l.work.blows_landed += u64::from(result != BlowResult::Miss);
    result
}

fn rate(bot: &BotState, now: u64) -> f64 {
    if bot.buffs.active.is_empty() {
        1.
    } else {
        effects::compute_modifiers(&bot.buffs.active, now).blow_rate_mul
    }
}

pub(in crate::game_server::bots) fn forecast(spec: Blow, bot: &BotState, dex: f64) -> f64 {
    if spec.requires_rear() {
        return 0.;
    }
    hit::blow_land_chance(
        spec.condition,
        dex,
        rate(bot, bot.last_resolved_ms.max(0) as u64),
        false,
        false,
    ) / 100.
}

pub(in crate::game_server::bots) fn critical(a: &Attack, dex: f64) -> f64 {
    if a.conditions.blow.is_none() {
        return a.crit_rate;
    }
    let dex_factor =
        l2_c4_rules_core::base_stat_mod(l2_c4_rules_core::STAT_DEX, (dex as i32).clamp(1, 99));
    let param = if a.base_crit_rate > 0. {
        a.base_crit_rate
    } else {
        blow_skills::DEFAULT_BLOW_CRIT_PARAM
    };
    // The shared physical_skill and matchup APIs use permille, not percent.
    10. * l2_hot_combat_core::c4_blow_crit_chance_pct(dex_factor, param)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots) fn cold_physical<R: ColdRng>(
    a: &Attack,
    bot: &BotState,
    attacker: &CombatView,
    defender: &CombatView,
    power: f64,
    soulshot: bool,
    bow: bool,
    modifier: f64,
    at: i64,
    rng: &mut R,
) -> Option<HitResult> {
    if let Some(spec) = a.conditions.blow
        && (spec.requires_rear()
            || !hit::blow_lands(
                spec.condition,
                attacker.dex,
                rate(bot, at.max(0) as u64),
                false,
                false,
                rng,
            ))
    {
        return None;
    }
    Some(hit::physical_skill(
        attacker,
        defender,
        power,
        a.conditions.blow.is_some(),
        soulshot,
        true,
        bow,
        critical(a, attacker.dex),
        modifier,
        rng,
    ))
}
