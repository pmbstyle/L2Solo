//! One death entitlement for a character regardless of visibility. EXP is
//! debited before the corpse can be targeted. Only a live corpse can spend it.
use super::{
    LoadedWorldData, OutboundCmd, WorldState, bot_visibility, buffs,
    living_world::{BotState, reset_bot_resolve_window},
};
use crate::game_server::death;
use l2_cold_world_core::{
    death::{DeathPenaltyContext, c4_death_penalty, derive_death_penalty_context},
    karma::death_karma_wash,
    resurrect::{death_restoration, respawn_hp},
};
use l2_progression_verified::level_for_experience;
use serde_json::{Value, json};

const DEFAULT_DELAY_MS: i64 = 8_000;

/// Auto-offers are scoped to one death. Reject a cast which straddles a
/// restart/death, and do not pester a player after a declined or expired offer.
#[derive(Clone, Copy, Default)]
pub(in crate::game_server) struct OfferWindow {
    pub sequence: u64,
    pub offered: bool,
}
impl OfferWindow {
    pub fn new_death(&mut self) {
        self.sequence = self.sequence.wrapping_add(1);
        self.offered = false;
    }
}

pub(super) fn mark_dead(bot: &mut BotState, now: i64) {
    bot.dead = true;
    bot.servitor = None;
    bot.extra_stats.remove("nativeCp");
    bot.extra_stats.remove("nativeCpAt");
    bot.risk.forget("died");
    bot.deaths = bot.deaths.saturating_add(1);
    let delay = if bot.activity == "siege" {
        12_000
    } else if bot.activity == "party_companion" || bot.party_id.is_some() {
        l2_bot_party_core::support_revival::PARTY_REVIVE_TIMEOUT_MS as i64
    } else {
        DEFAULT_DELAY_MS
    };
    bot.respawn_at_ms = now.saturating_add(delay);
    bot.hp = 0.;
    bot.route.clear();
    bot.move_started_ms = now;
    bot.move_ends_ms = now;
    bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
    reset_bot_resolve_window(bot, now);
}

pub(super) fn record_death(
    bot: &mut BotState,
    world: &LoadedWorldData,
    before_level: i32,
    lost: i64,
    ctx: DeathPenaltyContext,
    now: i64,
) {
    mark_dead(bot, now);
    let lost = lost.max(0);
    let wash = death_karma_wash(bot.karma, lost, before_level, ctx.pvp_zone);
    if bot.apply_wash(wash)>0 && bot.karma==0 {
        bot.lost_karma();
    }
    if bot.level < before_level {
        let trained = bot
            .extra_stats
            .get("trainedThroughLevel")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .max(i64::from(before_level));
        bot.extra_stats
            .insert("trainedThroughLevel".into(), json!(trained));
    }
    if lost > 0 {
        bot.extra_stats.insert(
            "deathExperience".into(),
            json!({
                "deathSequence": bot.deaths,
                "expBeforeDeath": bot.exp.saturating_add(lost), "expLost": lost,
                "expAfterDeath": bot.exp, "deathContext": death::penalty_json(ctx, before_level),
                "penaltyAppliedAt": now, "pendingRestoration": true,
            }),
        );
    } else {
        resolve(bot, now, "no-penalty", 0.);
    }
    if bot.buffs.on_death(now.max(0) as u64) || before_level != bot.level {
        buffs::recompute(bot, world);
    }
}

pub(super) fn penalty_context(
    world: &LoadedWorldData,
    state: &WorldState,
    slot: usize,
    attacker: u32,
) -> DeathPenaltyContext {
    let bot = &state.sim.living.bots[slot];
    let id = bot.id as u32;
    let position = state
        .hot_world
        .get_entity(id)
        .map(|s| (s.x as f64, s.y as f64, s.z as f64))
        .unwrap_or((bot.loc_x as f64, bot.loc_y as f64, bot.loc_z as f64));
    let inputs = death::combat_death_inputs(
        world,
        state,
        id,
        attacker,
        bot.clan_id,
        position,
        bot.profile.as_ref().is_some_and(|p| p.tactics.lucky),
    );
    derive_death_penalty_context(inputs).context
}

pub(super) fn lethal(
    state: &mut WorldState,
    world: &LoadedWorldData,
    slot: usize,
    attacker: u32,
    now: i64,
) {
    let ctx = penalty_context(world, state, slot, attacker);
    let living = &mut state.sim.living;
    living.record_economy_round(world, slot, now, 0, true);
    let bot = &mut living.bots[slot];
    bot.death_event(&mut living.trace, now, bot.level, || {
        if ctx.killer_playable { format!("actor:{attacker}") }
        else if let Some(npc)=state.npc_world.npcs.get(&attacker) { format!("npc:{}",npc.template.self_id) }
        else { "unknown".into() }
    });
    apply_penalty(bot, world, &state.sim.config, ctx, now);
    living.bot_visibility.invalidate_stats(bot.id);
}

/// All native bot deaths debit EXP and open the same restoration entitlement.
pub(super) fn apply_penalty(
    bot: &mut BotState,
    world: &LoadedWorldData,
    config: &crate::game_server::SimulationConfig,
    ctx: DeathPenaltyContext,
    now: i64,
) {
    let levels = &world.static_world.experience().levels;
    let old = bot.level;
    let outcome = c4_death_penalty(bot.exp, old, config.general.max_level, levels, ctx);
    let cap = config.effective_max_level().max(1);
    bot.exp = outcome.exp_after;
    if outcome.exp_lost > 0 && old <= cap as i32 {
        bot.level =
            level_for_experience(bot.exp.max(0) as u64, old.max(1) as u32, cap, levels) as i32;
    }
    record_death(bot, world, old, outcome.exp_lost, ctx, now);
}

fn resolve(bot: &mut BotState, now: i64, reason: &str, pct: f64) {
    let Some(row) = bot
        .extra_stats
        .get_mut("deathExperience")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    if row.get("pendingRestoration").and_then(Value::as_bool) != Some(true) {
        return;
    }
    if matches!(reason, "resurrection" | "clan_hall") {
        let result = death_restoration(
            row.get("expLost").and_then(Value::as_i64).unwrap_or(0),
            row.get("expBeforeDeath")
                .and_then(Value::as_i64)
                .unwrap_or(bot.exp),
            bot.exp,
            pct,
        );
        bot.exp = bot.exp.max(result.total_exp);
        row.insert("restoredExp".into(), json!(result.restored_exp));
        row.insert("restorePercent".into(), json!(result.restore_percent));
    }
    row.insert("pendingRestoration".into(), json!(false));
    row.insert("resolvedAt".into(), json!(now));
    row.insert("resolutionReason".into(), json!(reason));
}

fn stand(bot: &mut BotState, now: i64) {
    bot.dead = false;
    bot.respawn_at_ms = 0;
    if bot.activity == "dead" {
        "hunting".clone_into(&mut bot.activity);
        bot.activity_started_ms = now;
    }
    bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
    bot.move_started_ms = now;
    bot.move_ends_ms = now;
    bot.route.clear();
    reset_bot_resolve_window(bot, now);
}

pub(super) fn restart_in_siege(bot: &mut BotState, now: i64) {
    resolve(bot, now, "siege_restart", 0.);
    stand(bot, now);
    bot.hp = respawn_hp(bot.max_hp).min(bot.max_hp);
}

pub(super) fn restart(bot: &mut BotState, now: i64) {
    resolve(bot, now, "restart", 0.);
    stand(bot, now);
    bot.leave_failed_quest(now);
    bot.hp = bot.max_hp;
    bot.mp = bot.max_mp;
}

fn restore_experience(
    bot: &mut BotState,
    world: &LoadedWorldData,
    now: i64,
    cap: u32,
    reason: &str,
    pct: f64,
) {
    let old_exp = bot.exp;
    resolve(bot, now, reason, pct);
    if bot.exp > old_exp && bot.level <= cap as i32 {
        let level = level_for_experience(
            bot.exp as u64,
            bot.level.max(1) as u32,
            cap,
            &world.static_world.experience().levels,
        ) as i32;
        if level != bot.level {
            bot.level = level;
            buffs::recompute(bot, world);
        }
    }
}

pub(super) fn restart_in_hall(
    bot: &mut BotState,
    world: &LoadedWorldData,
    now: i64,
    cap: u32,
    pct: f64,
) {
    restore_experience(bot, world, now, cap, "clan_hall", pct);
    stand(bot, now);
    bot.hp = bot.max_hp;
    bot.mp = bot.max_mp;
}

pub(super) fn restore(
    bot: &mut BotState,
    world: &LoadedWorldData,
    now: i64,
    cap: u32,
    pct: f64,
) -> bool {
    if !bot.can_revive(now) {
        return false;
    }
    restore_experience(bot, world, now, cap, "resurrection", pct);
    stand(bot, now);
    bot.leave_failed_quest(now);
    bot.set_cp(0., now);
    bot.hp = respawn_hp(bot.max_hp).min(bot.max_hp);
    true
}

pub(in crate::game_server) fn revive(
    world: &LoadedWorldData,
    state: &mut WorldState,
    caster: u32,
    target: u32,
    percent: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let now = state.epoch_now_ms();
    let cap = state.sim.config.effective_max_level().max(1);
    let living = &mut state.sim.living;
    let Some(&slot) = living.by_id.get(&i64::from(target)) else {
        return false;
    };
    let bot = &mut living.bots[slot];
    if state.char_to_conn.contains_key(&bot.id) || !restore(bot, world, now, cap, percent) {
        return false;
    }
    living.bot_visibility.invalidate_stats(bot.id);
    living.work.resurrections += 1;
    living.chatter.local(bot.id, super::chatter::Event::Revived);
    living.link_snapshot(target.into());
    if living.by_id.contains_key(&caster.into()) {
        living.link_snapshot(caster.into());
    }
    super::aid::memory::record(
        state,
        caster,
        target,
        super::living_world::Interaction::Resurrected,
        now,
    );
    bot_visibility::publish_revive(state, target, outbound);
    use super::companions::dialogue::{Notice, announce};
    announce(
        state,
        caster.into(),
        target.into(),
        Notice::Revived,
        outbound,
    );
    true
}
