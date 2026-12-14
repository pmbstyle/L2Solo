//! Thin, worker-safe Node-API bindings for `l2_bot_ai_core::combat_policy`.

use l2_bot_ai_core::combat_policy::{
    self, ActiveEffectEntry, ConflictSideSnapshot, EnemyMemoryEntry, EnemyMemoryRawIn,
    EscapeThreatIn, HealSkillCandidate, ManaRechargeCandidate, RestPotionDrinkIn,
    SupportBuffCandidate,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ============================================================================
// 1. RestPolicy
// ============================================================================

#[napi(object)]
pub struct JsCombatRestLine {
    pub hp: f64,
    pub mp: f64,
}

#[napi(object)]
pub struct JsCombatRestThresholds {
    pub solo: JsCombatRestLine,
    pub party: JsCombatRestLine,
    pub locked: JsCombatRestLine,
    pub rested: JsCombatRestLine,
}

#[napi]
pub fn bot_ai_combat_rest_thresholds() -> JsCombatRestThresholds {
    JsCombatRestThresholds {
        solo: JsCombatRestLine {
            hp: combat_policy::REST_SOLO_HP,
            mp: combat_policy::REST_SOLO_MP,
        },
        party: JsCombatRestLine {
            hp: combat_policy::REST_PARTY_HP,
            mp: combat_policy::REST_PARTY_MP,
        },
        locked: JsCombatRestLine {
            hp: combat_policy::REST_LOCKED_HP,
            mp: combat_policy::REST_LOCKED_MP,
        },
        rested: JsCombatRestLine {
            hp: combat_policy::REST_RESTED_HP,
            mp: combat_policy::REST_RESTED_MP,
        },
    }
}

#[napi]
pub fn bot_ai_combat_rest_pet_rested(has_pet: bool, pet_healable: bool, pet_ratio: f64) -> bool {
    combat_policy::rest_pet_rested(has_pet, pet_healable, pet_ratio)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_rest_below_lines(
    hp_ratio: f64,
    mp_ratio: f64,
    locked: bool,
    party: bool,
    mana_applies: bool,
    has_pet: bool,
    pet_healable: bool,
    pet_ratio: f64,
) -> bool {
    combat_policy::rest_below_lines(
        hp_ratio,
        mp_ratio,
        locked,
        party,
        mana_applies,
        has_pet,
        pet_healable,
        pet_ratio,
    )
}

#[napi]
pub fn bot_ai_combat_rest_rested_line(caution: f64) -> JsCombatRestLine {
    let line = combat_policy::rest_rested_line(caution);
    JsCombatRestLine {
        hp: line.hp,
        mp: line.mp,
    }
}

#[napi]
pub fn bot_ai_combat_rest_party_hunt_line(is_healer: bool) -> JsCombatRestLine {
    let line = combat_policy::rest_party_hunt_line(is_healer);
    JsCombatRestLine {
        hp: line.hp,
        mp: line.mp,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_rest_over(
    hp: f64,
    mp: f64,
    max_hp: f64,
    max_mp: f64,
    mana: bool,
    has_pet: bool,
    pet_healable: bool,
    pet_ratio: f64,
    party: bool,
    caution: f64,
    whole: bool,
    has_line: bool,
    line_hp: f64,
    line_mp: f64,
) -> bool {
    combat_policy::rest_over(
        hp,
        mp,
        max_hp,
        max_mp,
        mana,
        has_pet,
        pet_healable,
        pet_ratio,
        party,
        caution,
        whole,
        has_line,
        line_hp,
        line_mp,
    )
}

#[napi]
pub fn bot_ai_combat_rest_raid_ready(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    paid_hp: f64,
    paid_mp: f64,
    rests_for_mana: bool,
) -> bool {
    combat_policy::rest_raid_ready(hp, max_hp, mp, max_mp, paid_hp, paid_mp, rests_for_mana)
}

#[napi]
pub fn bot_ai_combat_rest_sits_to_rest(
    seated_hp: f64,
    seated_mp: f64,
    standing_hp: f64,
    standing_mp: f64,
    missing_hp: f64,
    missing_mp: f64,
    mana: bool,
) -> bool {
    combat_policy::rest_sits_to_rest(
        seated_hp,
        seated_mp,
        standing_hp,
        standing_mp,
        missing_hp,
        missing_mp,
        mana,
    )
}

// ============================================================================
// 2. DangerRule & DangerMoment
// ============================================================================

#[napi(object)]
pub struct JsCombatDangerConstants {
    pub lose_slope: f64,
    pub flee_exposure: f64,
    pub roll_spread: f64,
    pub chase_break_distance: f64,
    pub emergency_retreat_distance: f64,
    pub retreat_progress_ms: f64,
    pub min_retreat_distance_gain: f64,
    pub finish_damage_margin: f64,
    pub finish_hits: f64,
    pub finish_ms: f64,
}

#[napi(object)]
pub struct JsCombatDangerDecision {
    pub action: String,
    pub lose_chance: f64,
    pub fight_hours: f64,
    pub drink_hours: Option<f64>,
    pub flee_hours: Option<f64>,
    pub sit_hours: Option<f64>,
}

#[napi(object)]
pub struct JsCombatEnemyAggregate {
    pub max_hp: f64,
    pub p_atk: f64,
    pub atk_spd: f64,
    pub pull: u32,
}

#[napi]
pub fn bot_ai_combat_danger_constants() -> JsCombatDangerConstants {
    JsCombatDangerConstants {
        lose_slope: combat_policy::DANGER_LOSE_SLOPE,
        flee_exposure: combat_policy::DANGER_FLEE_EXPOSURE,
        roll_spread: combat_policy::DANGER_ROLL_SPREAD,
        chase_break_distance: combat_policy::DANGER_CHASE_BREAK_DISTANCE,
        emergency_retreat_distance: combat_policy::DANGER_EMERGENCY_RETREAT_DISTANCE,
        retreat_progress_ms: combat_policy::DANGER_RETREAT_PROGRESS_MS,
        min_retreat_distance_gain: combat_policy::DANGER_MIN_RETREAT_DISTANCE_GAIN,
        finish_damage_margin: combat_policy::DANGER_FINISH_DAMAGE_MARGIN,
        finish_hits: combat_policy::DANGER_FINISH_HITS,
        finish_ms: combat_policy::DANGER_FINISH_MS,
    }
}

#[napi]
pub fn bot_ai_combat_danger_lose_chance(survival_ratio: f64, solo_gate_margin: f64) -> f64 {
    combat_policy::danger_lose_chance(survival_ratio, solo_gate_margin)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_danger_decide(
    hp: f64,
    max_hp: f64,
    survival_ratio: f64,
    attacked: bool,
    can_escape: bool,
    has_potion: bool,
    potion_heal: f64,
    potion_price: f64,
    rest_hours: f64,
    fight_hours: f64,
    death_hours: f64,
    money_price: f64,
    risk_weight: f64,
    roll: f64,
    solo_gate_margin: f64,
) -> Option<JsCombatDangerDecision> {
    combat_policy::danger_decide(
        hp,
        max_hp,
        survival_ratio,
        attacked,
        can_escape,
        has_potion,
        potion_heal,
        potion_price,
        rest_hours,
        fight_hours,
        death_hours,
        money_price,
        risk_weight,
        roll,
        solo_gate_margin,
    )
    .map(|d| JsCombatDangerDecision {
        action: d.action.to_string(),
        lose_chance: d.lose_chance,
        fight_hours: d.fight_hours,
        drink_hours: d.drink_hours,
        flee_hours: d.flee_hours,
        sit_hours: d.sit_hours,
    })
}

#[napi]
pub fn bot_ai_combat_danger_outruns(bot_speed: f64, threat_speed: f64) -> bool {
    combat_policy::danger_outruns(bot_speed, threat_speed)
}

#[napi]
pub fn bot_ai_combat_danger_chase_ms(bot_speed: f64, threat_speed: f64) -> Option<f64> {
    combat_policy::danger_chase_ms(bot_speed, threat_speed)
}

#[napi]
pub fn bot_ai_combat_danger_reach_ms(reach: f64, bot_speed: f64, threat_speed: f64) -> f64 {
    combat_policy::danger_reach_ms(reach, bot_speed, threat_speed)
}

#[napi]
pub fn bot_ai_combat_danger_finishes(target_hp: f64, hit: f64, action_ms: f64) -> bool {
    combat_policy::danger_finishes(target_hp, hit, action_ms)
}

#[napi]
pub fn bot_ai_combat_danger_aggregate_enemy(
    view_atk_spd: f64,
    hps: Float64Array,
    weighted_patks: Float64Array,
) -> JsCombatEnemyAggregate {
    let agg = combat_policy::danger_aggregate_enemy(
        view_atk_spd,
        hps.as_ref(),
        weighted_patks.as_ref(),
    );
    JsCombatEnemyAggregate {
        max_hp: agg.max_hp,
        p_atk: agg.p_atk,
        atk_spd: agg.atk_spd,
        pull: agg.pull,
    }
}

// ============================================================================
// 3. PartyHealPolicy & RaidHealQueue
// ============================================================================

#[napi(object)]
pub struct JsCombatPartyHealConstants {
    pub heal_below: f64,
    pub raid_tank_heal_below: f64,
    pub raid_tank_rescue_at: f64,
}

#[napi]
pub fn bot_ai_combat_party_heal_constants() -> JsCombatPartyHealConstants {
    JsCombatPartyHealConstants {
        heal_below: combat_policy::HEAL_BELOW,
        raid_tank_heal_below: combat_policy::RAID_TANK_HEAL_BELOW,
        raid_tank_rescue_at: combat_policy::RAID_TANK_RESCUE_AT,
    }
}

#[napi]
pub fn bot_ai_combat_party_heal_emergency(missing_hp: f64, max_hp: f64) -> bool {
    combat_policy::party_heal_emergency(missing_hp, max_hp)
}

#[napi]
pub fn bot_ai_combat_party_heal_raid_priority(hp_ratio: f64, is_raid_tank: bool) -> f64 {
    combat_policy::party_heal_raid_priority(hp_ratio, is_raid_tank)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_party_heal_score(
    missing_hp: f64,
    max_hp: f64,
    power: f64,
    cost: f64,
    cast_ms: f64,
    periodic: bool,
    ticks: f64,
    recipients: f64,
) -> f64 {
    combat_policy::party_heal_score(
        missing_hp,
        max_hp,
        power,
        cost,
        cast_ms,
        periodic,
        ticks,
        recipients,
    )
}

#[napi]
pub fn bot_ai_combat_raid_heal_target_order(
    hp_ratios: Float64Array,
    is_raid_tanks: Vec<bool>,
) -> Vec<u32> {
    combat_policy::raid_heal_target_order(hp_ratios.as_ref(), &is_raid_tanks)
}

#[napi]
pub fn bot_ai_combat_raid_heal_may_queue(
    cast_count: u32,
    first_direct: bool,
    first_lands_at: f64,
    rescue: bool,
    skill_direct: bool,
    lands_at: f64,
) -> bool {
    combat_policy::raid_heal_may_queue(
        cast_count,
        first_direct,
        first_lands_at,
        rescue,
        skill_direct,
        lands_at,
    )
}

#[napi]
pub fn bot_ai_combat_raid_heal_wake_crossed(
    hp_before: f64,
    hp_after: f64,
    max_hp: f64,
) -> bool {
    combat_policy::raid_heal_wake_crossed(hp_before, hp_after, max_hp)
}

#[napi(object)]
pub struct JsCombatRaidBeginCheck {
    pub allowed: bool,
    pub rescue: bool,
}

#[napi]
pub fn bot_ai_combat_raid_heal_begin_check(
    target_alive: bool,
    hp: f64,
    max_hp: f64,
    is_raid_tank: bool,
) -> JsCombatRaidBeginCheck {
    let res = combat_policy::raid_heal_begin_check(target_alive, hp, max_hp, is_raid_tank);
    JsCombatRaidBeginCheck {
        allowed: res.allowed,
        rescue: res.rescue,
    }
}

// ============================================================================
// 4. RestPotion
// ============================================================================

#[napi(object)]
pub struct JsCombatRestPotionDrinkIn {
    pub heal: f64,
    pub price: f64,
    pub held: f64,
}

#[napi(object)]
pub struct JsCombatRestPotionStockOut {
    pub r#use: f64,
    pub hours: f64,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_rest_potion_between_fights(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    seated_hp_per_ms: f64,
    seated_mp_per_ms: f64,
    regen_tick_ms: f64,
    sits_for_mana: bool,
    hour: f64,
    potion_line: f64,
    drinks: Vec<JsCombatRestPotionDrinkIn>,
) -> Option<u32> {
    let parsed: Vec<RestPotionDrinkIn> = drinks
        .into_iter()
        .map(|d| RestPotionDrinkIn {
            heal: d.heal,
            price: d.price,
            held: d.held,
        })
        .collect();
    combat_policy::rest_potion_between_fights(
        hp,
        max_hp,
        mp,
        max_mp,
        seated_hp_per_ms,
        seated_mp_per_ms,
        regen_tick_ms,
        sits_for_mana,
        hour,
        potion_line,
        &parsed,
    )
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_rest_potion_stock_use(
    row_rest: f64,
    row_kph: f64,
    row_hp_lost: f64,
    row_mp_lost: f64,
    potion_heal: f64,
    potion_price: f64,
    hour: f64,
    max_hp: f64,
    regen_hp: f64,
    regen_mp: f64,
    regen_tick_ms: f64,
    sits_for_mana: bool,
    hot_ms: f64,
) -> JsCombatRestPotionStockOut {
    let (use_rate, hours) = combat_policy::rest_potion_stock_use(
        row_rest,
        row_kph,
        row_hp_lost,
        row_mp_lost,
        potion_heal,
        potion_price,
        hour,
        max_hp,
        regen_hp,
        regen_mp,
        regen_tick_ms,
        sits_for_mana,
        hot_ms,
    );
    JsCombatRestPotionStockOut {
        r#use: use_rate,
        hours,
    }
}

// ============================================================================
// 5. BotSkillCapabilities & BotSkillIntent
// ============================================================================

#[napi(object)]
pub struct JsCombatHealSkillCandidate {
    pub target_kind: String,
    pub is_battle_heal: bool,
    pub power: f64,
    pub consumed_mp: f64,
}

#[napi(object)]
pub struct JsCombatManaRechargeCandidate {
    pub skill_type: String,
    pub target_kind: String,
    pub can_use: bool,
    pub consumed_mp: f64,
    pub power: f64,
}

#[napi(object)]
pub struct JsCombatActiveEffectEntry {
    pub id: f64,
    pub key: String,
    pub level: f64,
    pub stack_family: String,
    pub stack_order: f64,
    pub effect_type: String,
    pub dispellable: bool,
}

#[napi]
pub fn bot_ai_combat_skill_is_heal(skill_type: String, target_kind: String) -> bool {
    combat_policy::skill_is_heal(&skill_type, &target_kind)
}

#[napi]
pub fn bot_ai_combat_skill_select_heal_index(
    candidates: Vec<JsCombatHealSkillCandidate>,
    group: bool,
    fallback_group: bool,
    emergency: bool,
) -> Option<u32> {
    let parsed: Vec<HealSkillCandidate> = candidates
        .into_iter()
        .map(|c| HealSkillCandidate {
            target_kind: c.target_kind,
            is_battle_heal: c.is_battle_heal,
            power: c.power,
            consumed_mp: c.consumed_mp,
        })
        .collect();
    combat_policy::skill_select_heal_index(&parsed, group, fallback_group, emergency)
}

#[napi]
pub fn bot_ai_combat_skill_select_mana_recharge_index(
    candidates: Vec<JsCombatManaRechargeCandidate>,
    actor_mp: f64,
) -> Option<u32> {
    let parsed: Vec<ManaRechargeCandidate> = candidates
        .into_iter()
        .map(|c| ManaRechargeCandidate {
            skill_type: c.skill_type,
            target_kind: c.target_kind,
            can_use: c.can_use,
            consumed_mp: c.consumed_mp,
            power: c.power,
        })
        .collect();
    combat_policy::skill_select_mana_recharge_index(&parsed, actor_mp)
}

#[napi]
pub fn bot_ai_combat_skill_normalize_buff_key(raw: String) -> String {
    combat_policy::skill_normalize_buff_key(&raw)
}

#[napi(object)]
pub struct JsCombatSupportBuffCandidate {
    pub effect_type: String,
    pub target_kind: String,
    pub effect: String,
    pub name: String,
    pub self_id: f64,
}

#[napi(object)]
pub struct JsCombatSupportBuffEntry {
    pub index: u32,
    pub buff_type: String,
    pub name: String,
}

#[napi]
pub fn bot_ai_combat_skill_support_buffs(
    candidates: Vec<JsCombatSupportBuffCandidate>,
) -> Vec<JsCombatSupportBuffEntry> {
    let parsed: Vec<SupportBuffCandidate> = candidates
        .into_iter()
        .map(|c| SupportBuffCandidate {
            effect_type: c.effect_type,
            target_kind: c.target_kind,
            effect: c.effect,
            name: c.name,
            self_id: c.self_id,
        })
        .collect();
    combat_policy::skill_support_buffs(&parsed)
        .into_iter()
        .map(|e| JsCombatSupportBuffEntry {
            index: e.index,
            buff_type: e.buff_type,
            name: e.name,
        })
        .collect()
}

#[napi]
pub fn bot_ai_combat_intent_in_range(
    range: f64,
    has_locs: bool,
    ax: f64,
    ay: f64,
    tx: f64,
    ty: f64,
) -> bool {
    combat_policy::intent_in_range(range, has_locs, ax, ay, tx, ty)
}

fn to_core_effects(entries: Vec<JsCombatActiveEffectEntry>) -> Vec<ActiveEffectEntry> {
    entries
        .into_iter()
        .map(|e| ActiveEffectEntry {
            id: e.id,
            key: e.key,
            level: e.level,
            stack_family: e.stack_family,
            stack_order: e.stack_order,
            effect_type: e.effect_type,
            dispellable: e.dispellable,
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_intent_equivalent_in(
    effects: Vec<JsCombatActiveEffectEntry>,
    sem_id: f64,
    sem_effect: String,
    sem_level: f64,
    sem_hot: bool,
    sem_stack_family: String,
    sem_stack_order: f64,
    emergency: bool,
) -> bool {
    let parsed = to_core_effects(effects);
    combat_policy::intent_equivalent_in(
        &parsed,
        sem_id,
        &sem_effect,
        sem_level,
        sem_hot,
        &sem_stack_family,
        sem_stack_order,
        emergency,
    )
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_intent_usable_check(
    mp: f64,
    max_mp: f64,
    hp: f64,
    max_hp: f64,
    cost_mp: f64,
    cost_hp: f64,
    reserve: f64,
    has_hp_limit: bool,
    hp_limit_pct: f64,
    required_weapons_mask: u32,
    actor_weapon_mask: u32,
) -> bool {
    combat_policy::intent_usable_check(
        mp,
        max_mp,
        hp,
        max_hp,
        cost_mp,
        cost_hp,
        reserve,
        has_hp_limit,
        hp_limit_pct,
        required_weapons_mask,
        actor_weapon_mask,
    )
}

#[napi]
pub fn bot_ai_combat_intent_debuff_cancel_useful(
    effects: Vec<JsCombatActiveEffectEntry>,
    has_bane_families: bool,
    bane_families: Vec<String>,
) -> bool {
    let parsed = to_core_effects(effects);
    combat_policy::intent_debuff_cancel_useful(&parsed, has_bane_families, &bane_families)
}

#[napi]
pub fn bot_ai_combat_intent_debuff_compat(
    effect: String,
    primary: bool,
    fleeing: bool,
    has_class: bool,
    target_role: String,
) -> bool {
    combat_policy::intent_debuff_compat(&effect, primary, fleeing, has_class, &target_role)
}

// ============================================================================
// 6. BotRangedCombatPositioning
// ============================================================================

#[napi(object)]
pub struct JsCombatArcherConstants {
    pub trigger_distance: f64,
    pub retreat_distance: f64,
    pub cooldown_ms: f64,
    pub failure_retry_ms: f64,
}

#[napi(object)]
pub struct JsCombatArcherStepDecision {
    pub kind: u32,
    pub distance: f64,
    pub retry_at: f64,
}

#[napi]
pub fn bot_ai_combat_archer_constants() -> JsCombatArcherConstants {
    JsCombatArcherConstants {
        trigger_distance: combat_policy::ARCHER_KITE_TRIGGER_DISTANCE,
        retreat_distance: combat_policy::ARCHER_KITE_RETREAT_DISTANCE,
        cooldown_ms: combat_policy::ARCHER_KITE_COOLDOWN_MS,
        failure_retry_ms: combat_policy::ARCHER_KITE_FAILURE_RETRY_MS,
    }
}

#[napi]
pub fn bot_ai_combat_archer_distance(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    combat_policy::archer_distance_2d(ax, ay, bx, by)
}

#[napi]
pub fn bot_ai_combat_archer_is_autonomous(
    role: String,
    weapon_kind: String,
    party_companion: bool,
    has_follow_player: bool,
    target_attackable: bool,
    target_dead: bool,
) -> bool {
    combat_policy::archer_is_autonomous(
        &role,
        &weapon_kind,
        party_companion,
        has_follow_player,
        target_attackable,
        target_dead,
    )
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_archer_reposition_step(
    is_autonomous: bool,
    bot_x: f64,
    bot_y: f64,
    target_x: f64,
    target_y: f64,
    towards: bool,
    casts: bool,
    target_id: f64,
    failed_target_id: f64,
    failed_at: f64,
    next_kite_at: f64,
    now: f64,
) -> JsCombatArcherStepDecision {
    let step = combat_policy::archer_reposition_step(
        is_autonomous,
        bot_x,
        bot_y,
        target_x,
        target_y,
        towards,
        casts,
        target_id,
        failed_target_id,
        failed_at,
        next_kite_at,
        now,
    );
    JsCombatArcherStepDecision {
        kind: step.kind,
        distance: step.distance,
        retry_at: step.retry_at,
    }
}

// ============================================================================
// 7. PetHealRule & PetTankRule
// ============================================================================

#[napi(object)]
pub struct JsCombatPetRestView {
    pub ratio: f64,
    pub healable: bool,
}

#[napi]
pub fn bot_ai_combat_pet_heal_wants(hp: f64, max_hp: f64) -> bool {
    combat_policy::pet_heal_wants(hp, max_hp)
}

#[napi]
pub fn bot_ai_combat_pet_heal_is_skill(passive: bool, skill_type: String, target: String) -> bool {
    combat_policy::pet_heal_is_skill(passive, &skill_type, &target)
}

#[napi]
pub fn bot_ai_combat_pet_heal_choose_index(
    is_pet_heals: Vec<bool>,
    levels: Float64Array,
    consumed_mps: Float64Array,
    can_uses: Vec<bool>,
    any_reuse: bool,
    actor_mp: f64,
) -> Option<u32> {
    combat_policy::pet_heal_choose_index(
        &is_pet_heals,
        levels.as_ref(),
        consumed_mps.as_ref(),
        &can_uses,
        any_reuse,
        actor_mp,
    )
}

#[napi]
pub fn bot_ai_combat_pet_heal_rest_view(
    cast_blocked: bool,
    has_heal: bool,
    hp: f64,
    max_hp: f64,
) -> Option<JsCombatPetRestView> {
    combat_policy::pet_heal_rest_view(cast_blocked, has_heal, hp, max_hp).map(|v| {
        JsCombatPetRestView {
            ratio: v.ratio,
            healable: v.healable,
        }
    })
}

#[napi]
pub fn bot_ai_combat_pet_heal_best_record_index(
    is_pet_heals: Vec<bool>,
    levels: Float64Array,
) -> Option<u32> {
    combat_policy::pet_heal_best_record_index(&is_pet_heals, levels.as_ref())
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_pet_heal_lifetime(
    hp: f64,
    incoming: f64,
    has_sustain: bool,
    amount: f64,
    mp: f64,
    cast_ms: f64,
    reuse_ms: f64,
    owner_mp: f64,
) -> f64 {
    combat_policy::pet_heal_lifetime(
        hp, incoming, has_sustain, amount, mp, cast_ms, reuse_ms, owner_mp,
    )
}

#[napi]
pub fn bot_ai_combat_pet_tank_owner_waits(
    pet_can_take: bool,
    on_owner: bool,
    owner_hate: f64,
    pet_hate: f64,
    next_hit: f64,
    pet_hit: f64,
) -> bool {
    combat_policy::pet_tank_owner_waits(
        pet_can_take,
        on_owner,
        owner_hate,
        pet_hate,
        next_hit,
        pet_hit,
    )
}

#[napi]
pub fn bot_ai_combat_pet_tank_owner_cap(pet_damage: f64, owner_hit: f64) -> f64 {
    combat_policy::pet_tank_owner_cap(pet_damage, owner_hit)
}

// ============================================================================
// 8. BotEnemyMemory
// ============================================================================

#[napi(object)]
pub struct JsCombatEnemyMemoryRawIn {
    pub id: f64,
    pub name: String,
    pub kills: f64,
    pub attacks: f64,
    pub last_attack_at: f64,
    pub last_seen_at: f64,
}

#[napi(object)]
pub struct JsCombatEnemyMemoryEntry {
    pub id: i64,
    pub name: String,
    pub kills: i64,
    pub attacks: i64,
    pub last_attack_at: f64,
    pub last_seen_at: f64,
}

fn to_core_enemy_in(entries: Vec<JsCombatEnemyMemoryRawIn>) -> Vec<EnemyMemoryRawIn> {
    entries
        .into_iter()
        .map(|e| EnemyMemoryRawIn {
            id: e.id,
            name: e.name,
            kills: e.kills,
            attacks: e.attacks,
            last_attack_at: e.last_attack_at,
            last_seen_at: e.last_seen_at,
        })
        .collect()
}

fn to_js_enemy_out(entries: Vec<EnemyMemoryEntry>) -> Vec<JsCombatEnemyMemoryEntry> {
    entries
        .into_iter()
        .map(|e| JsCombatEnemyMemoryEntry {
            id: e.id,
            name: e.name,
            kills: e.kills,
            attacks: e.attacks,
            last_attack_at: e.last_attack_at,
            last_seen_at: e.last_seen_at,
        })
        .collect()
}

#[napi]
pub fn bot_ai_combat_enemy_memory_score(kills: f64, attacks: f64) -> f64 {
    let k = if kills.is_finite() { kills as i64 } else { 0 };
    let a = if attacks.is_finite() { attacks as i64 } else { 0 };
    combat_policy::enemy_memory_score(k, a) as f64
}

#[napi]
pub fn bot_ai_combat_enemy_memory_normalize(
    entries: Vec<JsCombatEnemyMemoryRawIn>,
) -> Vec<JsCombatEnemyMemoryEntry> {
    let parsed = to_core_enemy_in(entries);
    to_js_enemy_out(combat_policy::enemy_memory_normalize(&parsed))
}

#[napi]
pub fn bot_ai_combat_enemy_memory_record(
    known: Vec<JsCombatEnemyMemoryRawIn>,
    attacker_id: f64,
    attacker_name: String,
    killed: bool,
    now: f64,
) -> Option<Vec<JsCombatEnemyMemoryEntry>> {
    let parsed = to_core_enemy_in(known);
    combat_policy::enemy_memory_record(&parsed, attacker_id, &attacker_name, killed, now)
        .map(to_js_enemy_out)
}

// ============================================================================
// 9. BotEscapePolicy
// ============================================================================

#[napi(object)]
pub struct JsCombatEscapeThreatIn {
    pub dead: bool,
    pub id: f64,
    pub speed: Option<f64>,
    pub dest_id: f64,
}

#[napi(object)]
pub struct JsCombatEscapeAssessment {
    pub possible: bool,
    pub reason: Option<String>,
    pub threat_index: Option<u32>,
    pub bot_speed: Option<f64>,
    pub threat_speed: Option<f64>,
    pub clear_failure: bool,
}

#[napi]
pub fn bot_ai_combat_escape_movement_speed(raw_speed: Option<f64>) -> Option<f64> {
    combat_policy::escape_movement_speed(raw_speed)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_combat_escape_assess(
    bot_id: f64,
    bot_speed: Option<f64>,
    has_failure: bool,
    failed_threat_id: f64,
    failed_reason: String,
    failed_bot_speed: Option<f64>,
    failed_threat_speed: Option<f64>,
    threats: Vec<JsCombatEscapeThreatIn>,
) -> JsCombatEscapeAssessment {
    let parsed: Vec<EscapeThreatIn> = threats
        .into_iter()
        .map(|t| EscapeThreatIn {
            dead: t.dead,
            id: t.id,
            speed: t.speed,
            dest_id: t.dest_id,
        })
        .collect();
    let res = combat_policy::escape_assess(
        bot_id,
        bot_speed,
        has_failure,
        failed_threat_id,
        &failed_reason,
        failed_bot_speed,
        failed_threat_speed,
        &parsed,
    );
    JsCombatEscapeAssessment {
        possible: res.possible,
        reason: res.reason,
        threat_index: res.threat_index,
        bot_speed: res.bot_speed,
        threat_speed: res.threat_speed,
        clear_failure: res.clear_failure,
    }
}

// ============================================================================
// 10. BotHuntingTargetPolicy
// ============================================================================

#[napi]
pub fn bot_ai_combat_hunting_is_siege_guard(clan_name: String) -> bool {
    combat_policy::hunting_is_siege_guard(&clan_name)
}

#[napi]
pub fn bot_ai_combat_hunting_is_castle_utility(npc_name: String) -> bool {
    combat_policy::hunting_is_castle_utility(&npc_name)
}

#[napi]
pub fn bot_ai_combat_hunting_is_quest_monster(title: String) -> bool {
    combat_policy::hunting_is_quest_monster(&title)
}

#[napi]
pub fn bot_ai_combat_hunting_can_hunt(
    protected_raid: bool,
    npc_name: String,
    clan_name: String,
    title: String,
) -> bool {
    combat_policy::hunting_can_hunt(protected_raid, &npc_name, &clan_name, &title)
}

// ============================================================================
// 11. Rebuff
// ============================================================================

#[napi(object)]
pub struct JsCombatRebuffDecision {
    pub via: String,
    pub provider_id: Option<f64>,
}

#[napi]
pub fn bot_ai_combat_rebuff_decide(
    grouped: bool,
    guide: bool,
    hall: bool,
    has_provider: bool,
    provider_is_num: bool,
    provider_id: f64,
) -> JsCombatRebuffDecision {
    let d = combat_policy::rebuff_decide(
        grouped,
        guide,
        hall,
        has_provider,
        provider_is_num,
        provider_id,
    );
    JsCombatRebuffDecision {
        via: d.via.to_string(),
        provider_id: d.provider_id,
    }
}

// ============================================================================
// 12. BotConflictParticipation & BotPvpPositioning
// ============================================================================

#[napi(object)]
pub struct JsCombatConflictSideSnapshot {
    pub valid: bool,
    pub principal_id: f64,
    pub party_id: Option<String>,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
}

fn to_core_sides(sides: Vec<JsCombatConflictSideSnapshot>) -> Vec<ConflictSideSnapshot> {
    sides
        .into_iter()
        .map(|s| ConflictSideSnapshot {
            valid: s.valid,
            principal_id: s.principal_id,
            party_id: s.party_id,
            leader_id: s.leader_id,
            member_ids: s.member_ids,
        })
        .collect()
}

#[napi]
pub fn bot_ai_combat_conflict_sides_match(
    before: Vec<JsCombatConflictSideSnapshot>,
    current: Vec<JsCombatConflictSideSnapshot>,
) -> bool {
    combat_policy::conflict_sides_match(&to_core_sides(before), &to_core_sides(current))
}

#[napi]
pub fn bot_ai_combat_conflict_supports(
    blocked: bool,
    deescalated: bool,
    side0_members: Float64Array,
    participant_ids: Float64Array,
    participant_roles: Vec<String>,
    member_id: f64,
) -> bool {
    combat_policy::conflict_supports(
        blocked,
        deescalated,
        side0_members.as_ref(),
        participant_ids.as_ref(),
        &participant_roles,
        member_id,
    )
}
