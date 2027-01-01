//! Hot-world cast-damage branches that execute outside the generic physical /
//! magic skill formulas: C4 dagger blow skills (`HitRules.blowLandChance` /
//! `Formulas.calcBlowDamage`) and sonic/force charge skills (`ChargeLifecycle`).

use l2_c4_protocol::game_responses::{encode_action_failed, encode_console_text, ConsoleParam};
use l2_c4_rules_core::{base_stat_mod, STAT_DEX};
use l2_hot_combat_core::{
    c4_blow_crit_rolls, c4_blow_land_chance_with_mode, c4_blow_raw_damage, c4_blow_roll_shield,
    c4_blow_shield_chances, c4_calc_melee_damage, is_facing, js_round,
    physical_skill_crit_rate, position_context, PvpDamageKind, BLOW_COND_BEHIND,
    DEFAULT_SHIELD_DEFENCE_ANGLE, SHIELD_DEFENSE_PERFECT_BLOCK, SHIELD_DEFENSE_SUCCEED,
};
use l2_skills_core::skill_rules::{resolve_rule, SkillSemantic};

use super::*;

const CONSOLE_ACTOR_HIT: i32 = 35;
const CONSOLE_MISSED_HIT: i32 = 43;
/// Canonical C4 blow DEX-crit parameter (`damage.blow_formula`: `(dex_factor * 45) / 100`%).
/// Kept separate from `SkillSemantic::base_crit_rate` so `crit.physical_skill` data audits
/// continue reporting `blowSkillCountWithBaseCritRate == 0`.
pub(super) const DEFAULT_BLOW_CRIT_PARAM: f64 = 45.0;

/// Result of the cast-damage dispatch hook (`try_handle_cast_damage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CastDamageResult {
    /// This landing is not one of the blow/charge branches; run the generic formula.
    NotHandled,
    /// The landing was fully resolved here.
    Handled,
    /// Landing was rejected before damage/effects (missing required charges);
    /// the cast ends without clearing a loaded shot or running finish steps.
    Rejected,
}

/// Defender terms for a blow: P.Def, shield block and the facing heading used by
/// `isBehindTarget` / `isFacing`.
pub(super) struct BlowTarget {
    p_def: f64,
    shield_p_def: f64,
    shield_rate: f64,
    shield_dex: i32,
    shield_def_angle: f64,
    pub head: i32,
    npc_attackable: bool,
    /// Target weakness/race/undead/PvP terms from the shared resolver.
    terms: super::damage_modifiers::TargetHitTerms,
}

pub(super) fn resolve_blow_target(world: Option<&LoadedWorldData>, state: &WorldState, target_id: u32, now_ms: u64) -> Option<BlowTarget> {
    let terms = super::damage_modifiers::target_hit_terms(state, target_id, now_ms)?;
    if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        if npc.dead {
            return None;
        }
        let defense = super::damage_modifiers::npc_defense(
            world?, state, target_id, &npc.template, npc.template.effective_max_hp(), now_ms,
        ).melee;
        return Some(BlowTarget {
            p_def: defense.p_def,
            shield_p_def: defense.shield_p_def,
            shield_rate: defense.shield_rate,
            shield_dex: defense.dex,
            shield_def_angle: DEFAULT_SHIELD_DEFENCE_ANGLE,
            head: npc.head,
            npc_attackable: npc.template.is_attackable(),
            terms,
        });
    }
    if let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) {
        let target = state.sessions.get(&target_conn).and_then(|s| s.actor.as_ref())?;
        return Some(BlowTarget {
            p_def: target.combat.p_def,
            shield_p_def: target.combat.shield_p_def,
            shield_rate: target.combat.shield_rate,
            shield_dex: target.combat.dex,
            shield_def_angle: target.combat.shield_def_angle,
            head: target.head,
            npc_attackable: false,
            terms,
        });
    }
    if let Some((dead, head, p_def, _, dex)) = super::arena::opponent_melee_target(state, target_id) {
        if dead {
            return None;
        }
        return Some(BlowTarget {
            p_def,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            shield_dex: dex as i32,
            shield_def_angle: DEFAULT_SHIELD_DEFENCE_ANGLE,
            head,
            npc_attackable: false,
            terms,
        });
    }
    let bot = super::bots::bot_melee_target(state, target_id)?;
    if bot.dead {
        return None;
    }
    Some(BlowTarget {
        p_def: bot.p_def,
        shield_p_def: bot.shield_p_def,
        shield_rate: bot.shield_rate,
        shield_dex: bot.dex,
        shield_def_angle: DEFAULT_SHIELD_DEFENCE_ANGLE,
        head: bot.head,
        npc_attackable: false,
        terms,
    })
}

/// Applies a resolved cast hit and its aggression, mirroring the tail of
/// `skills::apply_skill_damage`.
#[allow(clippy::too_many_arguments)]
fn apply_cast_hit(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    damage: i32,
    npc_attackable: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if damage > 0 {
        let hit_msg = encode_console_text(
            CONSOLE_ACTOR_HIT,
            &[ConsoleParam::Int {
                kind: 1,
                value: damage,
            }],
        );
        queue_send(&mut state.sessions, conn_id, &hit_msg, outbound);
        let before = state
            .hot_world
            .get_entity(cast.target_id)
            .map(|e| (e.hp, e.cp));
        let applied = super::combat::apply_damage_with_stats_overhit_flags(
            world_data,
            store,
            state,
            player_id,
            cast.target_id,
            damage,
            now_ms,
            cast.over_hit,
            false,
            false,
            outbound,
        );
        super::skills::damage_hit_landed(state, cast.target_id, before, applied)
    } else if cast.is_enemy_target && npc_attackable {
        super::combat::enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
        false
    } else if cast.is_enemy_target {
        if super::bots::is_bot_id(state, cast.target_id) {
            super::bots::notify_bot_attacked(state, cast.target_id, player_id);
        } else if npc_attackable {
            super::combat::enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
        }
        false
    } else {
        false
    }
}

/// Entry hook from the top of `skills::apply_skill_damage`.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_handle_cast_damage(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> CastDamageResult {
    let Some(def) = world_data.skill_def(cast.skill_id) else {
        return CastDamageResult::NotHandled;
    };
    let Some(level_def) = def.resolve_level_def(cast.skill_level) else {
        return CastDamageResult::NotHandled;
    };
    let semantic = resolve_rule(
        cast.skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    let required_charges = semantic
        .requires
        .as_ref()
        .and_then(|r| r.charges)
        .unwrap_or(0)
        .max(0);
    match semantic.skill_type.as_str() {
        "blow" => {
            if !super::siege::is_npc_attackable_by_actor(state, cast.target_id, player_id, true) {
                return CastDamageResult::Rejected;
            }
            apply_blow_damage(
                world_data, store, state, conn_id, player_id, cast, &semantic, now_ms, outbound,
            );
            CastDamageResult::Handled
        }
        "charge" => {
            let max_charges = semantic
                .max_charges
                .unwrap_or(cast.power)
                .max(0.0)
                .round() as i32;
            super::skill_requirements::grant_charges(
                state,
                conn_id,
                1,
                max_charges,
                now_ms,
                outbound,
            );
            CastDamageResult::Handled
        }
        _ if required_charges > 0 && !cast.magic_skill => {
            if !super::siege::is_npc_attackable_by_actor(state, cast.target_id, player_id, true) {
                return CastDamageResult::Rejected;
            }
            if apply_charge_spender_damage(
                world_data, store, state, conn_id, player_id, cast, required_charges, now_ms,
                outbound,
            ) {
                CastDamageResult::Handled
            } else {
                CastDamageResult::Rejected
            }
        }
        _ => {
            let charge_on_use = semantic.charge_on_use.unwrap_or(0.0);
            if charge_on_use > 0.0 {
                let max_charges = semantic.max_charges.unwrap_or(0.0).max(0.0).round() as i32;
                super::skill_requirements::grant_charges(
                    state,
                    conn_id,
                    charge_on_use.round() as i32,
                    max_charges,
                    now_ms,
                    outbound,
                );
            }
            CastDamageResult::NotHandled
        }
    }
}

/// `C4SkillEffects` BLOW branch: roll the C4 blow land chance, then resolve the
/// blow hit (`HitRules.physicalSkill` with `Formulas.calcBlowDamage`).
#[allow(clippy::too_many_arguments)]
fn apply_blow_damage(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    semantic: &SkillSemantic,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let (Some(psnap), Some(tsnap), Some(target)) = (
        state.hot_world.get_entity(player_id),
        state.hot_world.get_entity(cast.target_id),
        resolve_blow_target(Some(world_data), state, cast.target_id, now_ms),
    ) else {
        return;
    };
    let Some(session) = state.sessions.get(&conn_id) else {
        return;
    };
    let Some(actor) = &session.actor else {
        return;
    };
    let blow = Blow::compile(semantic);
    let mut charge = session.soulshot_state;
    let soulshot = l2_hot_combat_core::shots::apply_blow_soulshot_transition(
        &mut charge, session.soulshot_loaded, blow.requires_rear(),
    );
    let result = roll_blow(
        Some(world_data),
        &actor.combat,
        &session.effects,
        &psnap,
        &tsnap,
        &target,
        blow,
        cast.trait_kind,
        cast.power,
        cast.base_crit_rate,
        soulshot,
        now_ms,
        &mut state.npc_world.rng,
    );
    if matches!(result, BlowResult::Landed(_)) {
        super::shots::apply_blow_soulshot_transition(state, conn_id, blow.requires_rear());
    } else {
        super::shots::clear_loaded_shot_for_cast(state, conn_id, false);
    }
    let damage = match result {
        BlowResult::Landed(value) => value,
        BlowResult::Perfect => 1,
        BlowResult::Miss => {
            let miss_msg = encode_console_text(CONSOLE_MISSED_HIT, &[]);
            queue_send(&mut state.sessions, conn_id, &miss_msg, outbound);
            // Attack.recordPlayerAggression: a missed hostile blow still draws aggro.
            if cast.is_enemy_target && target.npc_attackable {
                super::combat::enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
            } else if cast.is_enemy_target && super::bots::is_bot_id(state, cast.target_id) {
                super::bots::notify_bot_attacked(state, cast.target_id, player_id);
            }
            return;
        }
    };
    let landed = apply_cast_hit(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        cast,
        damage,
        target.npc_attackable,
        now_ms,
        outbound,
    );
    if landed && matches!(result, BlowResult::Landed(_)) {
        super::skills::try_apply_lethal_strike(world_data, store, state, player_id, cast, outbound);
    }
}

/// The two source parameters unique to dagger blows. Resolved once per
/// learned rank for server-controlled actors.
#[derive(Clone, Copy, Debug)]
pub(super) struct Blow {
    pub condition: u32,
    pub chance: f64,
}
impl Blow {
    pub fn compile(rule: &SkillSemantic) -> Self {
        Self {
            condition: rule.requires.and_then(|r| r.condition).unwrap_or(0).max(0) as u32,
            chance: rule.blow_chance.unwrap_or(50.),
        }
    }
    pub fn requires_rear(self) -> bool {
        self.condition & BLOW_COND_BEHIND != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BlowResult {
    Miss,
    Perfect,
    Landed(i32),
}

/// Resolve the same frontal/side/rear roll, shield and DEX critical for
/// players and bots. The caller owns the victim, hate, payment and packets.
#[allow(clippy::too_many_arguments)]
pub(super) fn roll_blow(
    world_data: Option<&LoadedWorldData>,
    combat_stats: &l2_hot_combat_core::PlayerCombatStats,
    effects: &[super::effects::ActiveEffect],
    psnap: &l2_hot_world_core::EntitySnapshot,
    tsnap: &l2_hot_world_core::EntitySnapshot,
    target: &BlowTarget,
    spec: Blow,
    trait_kind: l2_hot_combat_core::DamageTrait,
    power: f64,
    base_crit_rate: f64,
    soulshot: bool,
    now_ms: u64,
    rng: &mut l2_hot_combat_core::CombatRng,
) -> BlowResult {
    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let tx = f64::from(tsnap.x);
    let ty = f64::from(tsnap.y);
    let pos = position_context(px, py, tx, ty, target.head, false);
    let (behind, front) = (pos.behind, pos.front);
    let sit_pos = if behind {
        "behind"
    } else if front {
        "front"
    } else {
        "side"
    };
    let mods = super::effects::compute_modifiers(effects, now_ms);
    let sit_mods = world_data
        .map(|w| {
            super::effects::compute_situational_modifiers(
                w,
                effects,
                now_ms,
                sit_pos,
                combat_stats.weapon_kind,
            )
        })
        .unwrap_or_default();
    let condition = spec.condition;
    let attacker_dex_factor = base_stat_mod(STAT_DEX, combat_stats.dex.clamp(1, 99));
    let land_roll = rng.next_f64();
    let landed = if condition == 0 {
        true
    } else {
        let require_behind = spec.requires_rear();
        let base_blow_chance = spec.chance;
        let z_diff = f64::from(psnap.z) - f64::from(tsnap.z);
        // On flat ground (`z_diff == 0`) `height_bonus` is `1.1`, so dividing the
        // skill's base blow chance by `1.1` keeps flat-ground rates anchored to the
        // skill data while preserving full C4 elevation, positional, DEX, buff and
        // cap (`80%` general / `100%` Backstab rear / `3%` Backstab front+side) scaling.
        let land_chance = c4_blow_land_chance_with_mode(
            attacker_dex_factor,
            base_blow_chance / 1.1,
            0.0,
            mods.blow_rate_mul * sit_mods.blow_rate_mul,
            z_diff,
            behind,
            front,
            require_behind,
        );
        land_chance > 0.0 && land_roll.is_finite() && land_roll * 100.0 < land_chance
    };
    if !landed {
        return BlowResult::Miss;
    }
    let bow = combat_stats.weapon_kind.is_bow();
    let facing = is_facing(tx, ty, target.head, px, py, target.shield_def_angle);
    let dex_factor = base_stat_mod(STAT_DEX, target.shield_dex.clamp(1, 99));
    let (perfect_chance, succeed_chance) =
        c4_blow_shield_chances(target.shield_rate, dex_factor, facing, bow);
    let (roll_block, roll_perfect) = if perfect_chance + succeed_chance > 0.0 {
        (rng.next_f64(), rng.next_f64())
    } else {
        (0.0, 0.0)
    };
    let shield = c4_blow_roll_shield(
        target.shield_rate,
        dex_factor,
        facing,
        bow,
        roll_block,
        roll_perfect,
    );
    if shield == SHIELD_DEFENSE_PERFECT_BLOCK {
        return BlowResult::Perfect;
    }
    let guarded_p_def = target.p_def
        + if shield == SHIELD_DEFENSE_SUCCEED {
            target.shield_p_def
        } else {
            0.0
        };
    // `Attack.prepareSkillDamage`: a loaded soulshot doubles the P.Atk term of
    // the blow; the loaded flag is cleared at landing by the cast dispatcher.
    let spread_roll = rng.next_f64();
    // HitRules.physicalSkill multiplies the blow formula by
    // hitModifier(attacker, target) * C4WeaponSA.pvpMultiplier(attacker,
    // target, 'skill') before Math.round.
    let modifier = super::damage_modifiers::combined_damage_modifier(
        false,
        true,
        trait_kind,
        combat_stats.weapon_kind,
        true,
        PvpDamageKind::PhysicalSkill,
        &combat_stats.damage_modifiers,
        &target.terms,
    );
    let eff_modifier = if modifier.is_finite() && modifier >= 0.0 {
        modifier
    } else {
        1.0
    };
    let rnd = combat_stats.p_atk_rnd.max(0.0);
    let spread = 1.0 + (2.0 * spread_roll.clamp(0.0, 1.0) - 1.0) * (rnd / 100.0);
    let raw = c4_blow_raw_damage(
        combat_stats.p_atk,
        power,
        if soulshot { 2.0 } else { 1.0 },
        spread,
        combat_stats.crit_damage_mul * sit_mods.p_crit_damage_mul,
        1.0,
        0.0,
        combat_stats.crit_damage_add + sit_mods.p_crit_damage_add,
        1.0,
        1.0,
        1.0,
        0.0,
        guarded_p_def,
        false,
        false,
    );
    let crit_param = if base_crit_rate > 0.0 {
        base_crit_rate
    } else {
        DEFAULT_BLOW_CRIT_PARAM
    };
    let critical = c4_blow_crit_rolls(attacker_dex_factor, crit_param, rng.next_f64());
    let damage = f64_to_i32((raw * eff_modifier * if critical { 2.0 } else { 1.0 }).trunc()).max(0);
    BlowResult::Landed(damage)
}

/// Charge-spender physical skill: consume the required charges and scale damage
/// by `0.8 + 0.201 * charges` (`C4SkillEffects` DAMAGE branch).
#[allow(clippy::too_many_arguments)]
fn apply_charge_spender_damage(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    required_charges: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((combat_stats, target_p_def, npc_attackable)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let (target_p_def, npc_attackable) = if let Some(npc) = state.npc_world.npcs.get(&cast.target_id) {
                (npc.template.p_def, npc.template.is_attackable())
            } else if let Some(&target_conn) = state.char_to_conn.get(&i64::from(cast.target_id)) {
                let target = state.sessions.get(&target_conn).and_then(|ts| ts.actor.as_ref())?;
                (target.combat.p_def, false)
            } else if let Some((_, _, p_def)) =
                super::bots::bot_skill_defender(state, cast.target_id)
            {
                (p_def, false)
            } else {
                return None;
            };
            Some((actor.combat, target_p_def, npc_attackable))
        })
    else {
        return true;
    };
    let Some(target_terms) = super::damage_modifiers::target_hit_terms(state, cast.target_id, now_ms)
    else {
        return true;
    };
    let modifier = super::damage_modifiers::combined_damage_modifier(
        false,
        true,
        cast.trait_kind,
        combat_stats.weapon_kind,
        true,
        PvpDamageKind::PhysicalSkill,
        &combat_stats.damage_modifiers,
        &target_terms,
    );
    let eff_modifier = if modifier.is_finite() && modifier >= 0.0 {
        modifier
    } else {
        1.0
    };
    // ChargeLifecycle.consume: the damage multiplier reads the count before the
    // required charges are spent (C4SkillEffects uses activeSkillChargeCount).
    let (ok, previous) =
        super::skill_requirements::consume_charges(state, conn_id, required_charges, outbound);
    if !ok {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }
    let charge_count = previous.max(required_charges);
    let soulshot = super::shots::loaded_shots(state, conn_id).soulshot;
    let spread_roll = state.npc_world.rng.next_f64();
    let raw = c4_calc_melee_damage(
        combat_stats.p_atk,
        combat_stats.p_atk_rnd,
        target_p_def,
        false,
        soulshot,
        cast.power,
        combat_stats.crit_damage_mul,
        combat_stats.crit_damage_add,
        spread_roll,
    );
    let skill_crit_rate =
        physical_skill_crit_rate(cast.base_crit_rate, f64::from(combat_stats.str));
    let critical =
        skill_crit_rate > 0.0 && state.npc_world.rng.next_f64() * 1000.0 < skill_crit_rate;
    let base = f64_to_i32((raw * eff_modifier * if critical { 2.0 } else { 1.0 }).trunc()).max(0);
    let damage = f64_to_i32(js_round(
        f64::from(base) * super::skill_requirements::charge_damage_multiplier(charge_count),
    ))
    .max(0);
    apply_cast_hit(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        cast,
        damage,
        npc_attackable,
        now_ms,
        outbound,
    );
    true
}
