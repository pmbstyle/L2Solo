//! Pure-safe, zero-dependency combat, rest, danger, positioning, and memory
//! policy kernels for L2Solo bot AI (`l2-bot-ai-core`).

// ============================================================================
// Helpers (JS-faithful float min/max & ASCII word boundary)
// ============================================================================

#[inline]
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

#[inline]
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

// ============================================================================
// 1. RestPolicy
// ============================================================================

pub const REST_SOLO_HP: f64 = 0.35;
pub const REST_SOLO_MP: f64 = 0.20;
pub const REST_PARTY_HP: f64 = 0.30;
pub const REST_PARTY_MP: f64 = 0.18;
pub const REST_LOCKED_HP: f64 = 0.95;
pub const REST_LOCKED_MP: f64 = 0.95;
pub const REST_RESTED_HP: f64 = 0.95;
pub const REST_RESTED_MP: f64 = 0.95;
pub const RESTED_CAUTION_SPREAD: f64 = 0.03;
pub const PARTY_HUNT_HP: f64 = REST_LOCKED_HP;
pub const PARTY_HUNT_MP: f64 = 0.75;
pub const PARTY_HEALER_MP: f64 = 0.85;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RestLine {
    pub hp: f64,
    pub mp: f64,
}

#[inline]
pub fn rest_pet_needs_rest(has_pet: bool, pet_healable: bool, pet_ratio: f64, line: f64) -> bool {
    has_pet && !pet_healable && pet_ratio < line
}

#[inline]
pub fn rest_pet_rested(has_pet: bool, pet_healable: bool, pet_ratio: f64) -> bool {
    !rest_pet_needs_rest(has_pet, pet_healable, pet_ratio, REST_LOCKED_HP)
}

#[inline]
pub fn rest_limits(locked: bool, party: bool) -> RestLine {
    if locked {
        RestLine {
            hp: REST_LOCKED_HP,
            mp: REST_LOCKED_MP,
        }
    } else if party {
        RestLine {
            hp: REST_PARTY_HP,
            mp: REST_PARTY_MP,
        }
    } else {
        RestLine {
            hp: REST_SOLO_HP,
            mp: REST_SOLO_MP,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn rest_below_lines(
    hp_ratio: f64,
    mp_ratio: f64,
    locked: bool,
    party: bool,
    mana_applies: bool,
    has_pet: bool,
    pet_healable: bool,
    pet_ratio: f64,
) -> bool {
    let limits = rest_limits(locked, party);
    hp_ratio < limits.hp
        || (mp_ratio < limits.mp && mana_applies)
        || rest_pet_needs_rest(has_pet, pet_healable, pet_ratio, limits.hp)
}

pub fn rest_rested_line(caution: f64) -> RestLine {
    let shift = if caution.is_finite() {
        (caution.clamp(0.0, 1.0) - 0.5) * 2.0 * RESTED_CAUTION_SPREAD
    } else {
        0.0
    };
    RestLine {
        hp: REST_RESTED_HP + shift,
        mp: REST_RESTED_MP + shift,
    }
}

#[inline]
pub fn rest_party_hunt_line(is_healer: bool) -> RestLine {
    RestLine {
        hp: PARTY_HUNT_HP,
        mp: if is_healer {
            PARTY_HEALER_MP
        } else {
            PARTY_HUNT_MP
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub fn rest_over(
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
    if !rest_pet_rested(has_pet, pet_healable, pet_ratio) {
        return false;
    }
    let hp_val = if hp.is_nan() { 0.0 } else { hp };
    let mp_val = if mp.is_nan() { 0.0 } else { mp };
    let max_hp_eff = if max_hp.is_nan() { 1.0 } else { max_hp.max(1.0) };
    let max_mp_eff = if max_mp.is_nan() { 1.0 } else { max_mp.max(1.0) };
    if whole {
        return hp_val >= max_hp_eff && mp_val >= max_mp_eff;
    }
    let line = if has_line {
        RestLine {
            hp: line_hp,
            mp: line_mp,
        }
    } else if party {
        RestLine {
            hp: REST_LOCKED_HP,
            mp: REST_LOCKED_MP,
        }
    } else {
        rest_rested_line(caution)
    };
    hp_val / max_hp_eff >= line.hp && (!mana || mp_val / max_mp_eff >= line.mp)
}

pub fn rest_raid_ready(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    paid_hp: f64,
    paid_mp: f64,
    rests_for_mana: bool,
) -> bool {
    let paid_hp_eff = if paid_hp.is_finite() && paid_hp > 0.0 {
        paid_hp
    } else {
        0.0
    };
    let paid_mp_eff = if paid_mp.is_finite() && paid_mp > 0.0 {
        paid_mp
    } else {
        0.0
    };
    let total_hp = hp + paid_hp_eff;
    let total_mp = mp + paid_mp_eff;
    if !total_hp.is_finite() || !max_hp.is_finite() || max_hp <= 0.0 {
        return false;
    }
    if rests_for_mana && (!total_mp.is_finite() || !max_mp.is_finite() || max_mp <= 0.0) {
        return false;
    }
    !rest_below_lines(
        total_hp / max_hp,
        total_mp / max_mp,
        true,
        true,
        rests_for_mana,
        false,
        false,
        0.0,
    )
}

pub fn rest_sits_to_rest(
    seated_hp: f64,
    seated_mp: f64,
    standing_hp: f64,
    standing_mp: f64,
    missing_hp: f64,
    missing_mp: f64,
    mana: bool,
) -> bool {
    let ticks = |regen_hp: f64, regen_mp: f64| -> f64 {
        let hp_rate = if regen_hp.is_finite() && regen_hp > 0.0 {
            regen_hp.max(0.01)
        } else {
            0.01
        };
        let mp_rate = if regen_mp.is_finite() && regen_mp > 0.0 {
            regen_mp.max(0.01)
        } else {
            0.01
        };
        let hp_ticks = js_max(0.0, missing_hp) / hp_rate;
        let mp_ticks = if mana {
            js_max(0.0, missing_mp) / mp_rate
        } else {
            0.0
        };
        js_max(hp_ticks, mp_ticks)
    };
    ticks(seated_hp, seated_mp) <= ticks(standing_hp, standing_mp)
}

// ============================================================================
// 2. DangerRule & DangerMoment
// ============================================================================

pub const DANGER_LOSE_SLOPE: f64 = 16.0;
pub const DANGER_ADMITTED_LOSE: f64 = 0.0015;
pub const DANGER_FLEE_EXPOSURE: f64 = 0.5;
pub const DANGER_ROLL_SPREAD: f64 = 0.5;
pub const DANGER_CHASE_BREAK_DISTANCE: f64 = 1500.0;
pub const DANGER_EMERGENCY_RETREAT_DISTANCE: f64 = 850.0;
pub const DANGER_RETREAT_PROGRESS_MS: f64 = 8000.0;
pub const DANGER_MIN_RETREAT_DISTANCE_GAIN: f64 = 64.0;
pub const DANGER_FINISH_DAMAGE_MARGIN: f64 = 0.70;
pub const DANGER_FINISH_HITS: f64 = 2.0;
pub const DANGER_FINISH_MS: f64 = 4000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct DangerDecision {
    pub action: &'static str,
    pub lose_chance: f64,
    pub fight_hours: f64,
    pub drink_hours: Option<f64>,
    pub flee_hours: Option<f64>,
    pub sit_hours: Option<f64>,
}

pub fn danger_lose_chance(survival_ratio: f64, solo_gate_margin: f64) -> f64 {
    let scale = (1.0 / DANGER_ADMITTED_LOSE - 1.0).powf(1.0 / DANGER_LOSE_SLOPE) / solo_gate_margin;
    if survival_ratio > 0.0 {
        1.0 / (1.0 + (survival_ratio * scale).powf(DANGER_LOSE_SLOPE))
    } else {
        1.0
    }
}

#[allow(clippy::too_many_arguments)]
pub fn danger_decide(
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
) -> Option<DangerDecision> {
    if !survival_ratio.is_finite()
        || !(max_hp > 0.0)
        || !(hp > 0.0)
        || !(death_hours >= 0.0)
        || !money_price.is_finite()
        || money_price < 0.0
        || !(risk_weight >= 0.0)
    {
        return None;
    }
    let risk = death_hours * risk_weight * (1.0 + DANGER_ROLL_SPREAD * (2.0 * roll - 1.0));
    let lose = danger_lose_chance(survival_ratio, solo_gate_margin);
    let fight_h = lose * risk;

    let drink_h = if has_potion {
        let raw_heal = if potion_heal.is_finite() && potion_heal > 0.0 {
            potion_heal
        } else {
            0.0
        };
        let heal = js_min(raw_heal, max_hp - hp);
        if heal > 0.0 {
            let price = if potion_price.is_finite() && potion_price > 0.0 {
                potion_price
            } else {
                0.0
            };
            Some(
                price * money_price
                    + danger_lose_chance(survival_ratio * (hp + heal) / hp, solo_gate_margin) * risk,
            )
        } else {
            None
        }
    } else {
        None
    };

    let leave = js_max(0.0, rest_hours) + js_max(0.0, fight_hours);
    let flee_h = if attacked && can_escape {
        Some(lose * DANGER_FLEE_EXPOSURE * risk + leave)
    } else {
        None
    };
    let sit_h = if !attacked { Some(leave) } else { None };

    let mut action = "fight";
    let mut best = fight_h;
    if let Some(d) = drink_h {
        if d < best {
            action = "drink";
            best = d;
        }
    }
    if let Some(f) = flee_h {
        if f < best {
            action = "flee";
            best = f;
        }
    }
    if let Some(s) = sit_h {
        if s < best {
            action = "sit";
        }
    }

    Some(DangerDecision {
        action,
        lose_chance: lose,
        fight_hours: fight_h,
        drink_hours: drink_h,
        flee_hours: flee_h,
        sit_hours: sit_h,
    })
}

#[inline]
pub fn danger_outruns(bot_speed: f64, threat_speed: f64) -> bool {
    bot_speed > threat_speed
}

pub fn danger_chase_ms(bot_speed: f64, threat_speed: f64) -> Option<f64> {
    let gain = bot_speed - threat_speed;
    if !danger_outruns(bot_speed, threat_speed)
        || gain * DANGER_RETREAT_PROGRESS_MS / 1000.0 < DANGER_MIN_RETREAT_DISTANCE_GAIN
    {
        return None;
    }
    Some(DANGER_CHASE_BREAK_DISTANCE / gain * 1000.0)
}

#[inline]
pub fn danger_reach_ms(reach: f64, bot_speed: f64, threat_speed: f64) -> f64 {
    reach / (bot_speed - threat_speed) * 1000.0
}

pub fn danger_finishes(target_hp: f64, hit: f64, action_ms: f64) -> bool {
    if !(hit > 0.0) {
        return false;
    }
    let hits = (target_hp / (hit * DANGER_FINISH_DAMAGE_MARGIN)).ceil();
    hits <= DANGER_FINISH_HITS && (hits + 1.0) * action_ms <= DANGER_FINISH_MS
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnemyAggregate {
    pub max_hp: f64,
    pub p_atk: f64,
    pub atk_spd: f64,
    pub pull: u32,
}

pub fn danger_aggregate_enemy(
    view_atk_spd: f64,
    hps: &[f64],
    weighted_patks: &[f64],
) -> EnemyAggregate {
    let base_spd = if view_atk_spd.is_finite() && view_atk_spd != 0.0 {
        view_atk_spd
    } else {
        253.0
    };
    let atk_spd = 1.0_f64.max(base_spd);
    let max_hp: f64 = hps.iter().copied().sum();
    let sum_weighted: f64 = weighted_patks.iter().copied().sum();
    EnemyAggregate {
        max_hp,
        p_atk: sum_weighted / atk_spd,
        atk_spd,
        pull: hps.len() as u32,
    }
}

// ============================================================================
// 3. PartyHealPolicy & RaidHealQueue
// ============================================================================

pub const HEAL_BELOW: f64 = 0.7;
pub const RAID_TANK_HEAL_BELOW: f64 = 0.85;
pub const RAID_TANK_RESCUE_AT: f64 = 0.5;
pub const EMERGENCY_MISSING: f64 = 0.65;

#[inline]
pub fn party_heal_emergency(missing_hp: f64, max_hp: f64) -> bool {
    missing_hp / js_max(1.0, max_hp) >= EMERGENCY_MISSING
}

pub fn party_heal_raid_priority(hp_ratio: f64, is_raid_tank: bool) -> f64 {
    if is_raid_tank && hp_ratio <= RAID_TANK_RESCUE_AT {
        0.0
    } else if !is_raid_tank && party_heal_emergency(1.0 - hp_ratio, 1.0) {
        1.0
    } else if is_raid_tank && hp_ratio < RAID_TANK_HEAL_BELOW {
        2.0
    } else if hp_ratio < HEAL_BELOW {
        3.0
    } else {
        f64::INFINITY
    }
}

#[allow(clippy::too_many_arguments)]
pub fn party_heal_score(
    missing_hp: f64,
    max_hp: f64,
    power: f64,
    cost: f64,
    cast_ms: f64,
    periodic: bool,
    ticks: f64,
    recipients: f64,
) -> f64 {
    let urgent = party_heal_emergency(missing_hp, max_hp);
    let eff_ticks = if periodic && !urgent { ticks } else { 1.0 };
    let useful = js_min(missing_hp, js_max(0.0, power) * eff_ticks);
    if urgent {
        useful / js_max(250.0, cast_ms) * if periodic { 0.1 } else { 1.0 }
    } else {
        useful * js_max(1.0, recipients)
            / js_max(1.0, cost)
            / (1.0 + js_max(0.0, cast_ms) / 10000.0)
    }
}

pub fn raid_heal_target_order(hp_ratios: &[f64], is_raid_tanks: &[bool]) -> Vec<u32> {
    let len = hp_ratios.len().min(is_raid_tanks.len());
    let mut ranked: Vec<(u32, f64, f64)> = (0..len)
        .filter_map(|i| {
            let hp_ratio = hp_ratios[i];
            let prio = party_heal_raid_priority(hp_ratio, is_raid_tanks[i]);
            if prio.is_finite() {
                Some((i as u32, prio, hp_ratio))
            } else {
                None
            }
        })
        .collect();
    ranked.sort_by(|a, b| {
        a.1.total_cmp(&b.1)
            .then_with(|| a.2.total_cmp(&b.2))
            .then_with(|| a.0.cmp(&b.0))
    });
    ranked.into_iter().map(|x| x.0).collect()
}

pub fn raid_heal_may_queue(
    cast_count: u32,
    first_direct: bool,
    first_lands_at: f64,
    rescue: bool,
    skill_direct: bool,
    lands_at: f64,
) -> bool {
    cast_count == 0
        || (rescue
            && cast_count == 1
            && skill_direct
            && (!first_direct || lands_at < first_lands_at))
}

pub fn raid_heal_wake_crossed(hp_before: f64, hp_after: f64, max_hp: f64) -> bool {
    let eff_max = js_max(1.0, max_hp);
    let before = hp_before / eff_max;
    let after = hp_after / eff_max;
    (before >= RAID_TANK_HEAL_BELOW && after < RAID_TANK_HEAL_BELOW)
        || (before > RAID_TANK_RESCUE_AT && after <= RAID_TANK_RESCUE_AT)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaidBeginCheck {
    pub allowed: bool,
    pub rescue: bool,
}

pub fn raid_heal_begin_check(
    target_alive: bool,
    hp: f64,
    max_hp: f64,
    is_raid_tank: bool,
) -> RaidBeginCheck {
    if !target_alive {
        return RaidBeginCheck {
            allowed: false,
            rescue: false,
        };
    }
    let hp_ratio = hp / js_max(1.0, max_hp);
    if !party_heal_raid_priority(hp_ratio, is_raid_tank).is_finite() {
        return RaidBeginCheck {
            allowed: false,
            rescue: false,
        };
    }
    RaidBeginCheck {
        allowed: true,
        rescue: is_raid_tank && hp_ratio <= RAID_TANK_RESCUE_AT,
    }
}

// ============================================================================
// 4. RestPotion
// ============================================================================

pub const HOUR_SECONDS: f64 = 3600.0;

#[derive(Debug, Clone, Copy)]
pub struct RestPotionDrinkIn {
    pub heal: f64,
    pub price: f64,
    pub held: f64,
}

#[inline]
fn cold_rest_seconds(
    missing_hp: f64,
    missing_mp: f64,
    regen_hp: f64,
    regen_mp: f64,
    require_mana: bool,
) -> f64 {
    let hp_sec = js_max(0.0, missing_hp) / js_max(0.01, regen_hp / 3.0);
    let mp_sec = if require_mana {
        js_max(0.0, missing_mp) / js_max(0.01, regen_mp / 3.0)
    } else {
        0.0
    };
    js_max(hp_sec, mp_sec)
}

#[allow(clippy::too_many_arguments)]
pub fn rest_potion_between_fights(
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
    drinks: &[RestPotionDrinkIn],
) -> Option<u32> {
    let missing = REST_RESTED_HP * max_hp - hp;
    if !(hour > 0.0) || !(missing > 0.0) || !(seated_hp_per_ms > 0.0) {
        return None;
    }
    let regen_hp = seated_hp_per_ms * regen_tick_ms;
    let regen_mp = seated_mp_per_ms * regen_tick_ms;
    let missing_mp = REST_RESTED_MP * max_mp - mp;
    let rest = cold_rest_seconds(missing, missing_mp, regen_hp, regen_mp, sits_for_mana);

    let mut best_idx: Option<u32> = None;
    let mut best_gain = 0.0;
    let mut total_held = 0.0;
    for (idx, d) in drinks.iter().enumerate() {
        total_held += d.held;
        if d.heal > missing {
            continue;
        }
        let after = cold_rest_seconds(
            missing - d.heal,
            missing_mp,
            regen_hp,
            regen_mp,
            sits_for_mana,
        );
        let gain = ((rest - after) / HOUR_SECONDS) * hour - d.price;
        if gain > best_gain && d.held > 0.0 {
            best_idx = Some(idx as u32);
            best_gain = gain;
        }
    }
    let spare = total_held - potion_line.max(0.0);
    if best_idx.is_some() && spare > 0.0 {
        best_idx
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
pub fn rest_potion_stock_use(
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
) -> (f64, f64) {
    if !(row_rest > 0.0) || !(row_kph > 0.0) || !(potion_heal > 0.0) {
        return (0.0, 0.0);
    }
    if !(potion_heal <= (REST_RESTED_HP - REST_SOLO_HP) * max_hp) {
        return (0.0, 0.0);
    }
    let hp_per_sec = regen_hp / (regen_tick_ms / 1000.0);
    if !(hp_per_sec > 0.0) {
        return (0.0, 0.0);
    }
    let saved = potion_heal / hp_per_sec;
    if !((saved / HOUR_SECONDS) * hour > potion_price) {
        return (0.0, 0.0);
    }
    let full = cold_rest_seconds(row_hp_lost, row_mp_lost, regen_hp, regen_mp, sits_for_mana);
    let zero = cold_rest_seconds(0.0, row_mp_lost, regen_hp, regen_mp, sits_for_mana);
    let held_by_hp = js_min(row_rest, full - zero);
    let use_rate = js_min(held_by_hp * row_kph / saved, HOUR_SECONDS * 1000.0 / hot_ms);
    if use_rate > 0.0 {
        (use_rate, (use_rate * saved) / HOUR_SECONDS)
    } else {
        (0.0, 0.0)
    }
}

// ============================================================================
// 5. BotSkillCapabilities & BotSkillIntent
// ============================================================================

#[inline]
pub fn skill_is_heal(skill_type: &str, target_kind: &str) -> bool {
    let is_heal_type = matches!(
        skill_type,
        "heal" | "healPercent" | "healStatic" | "healHot" | "hot" | "healCleanse"
    );
    let is_friendly_target = matches!(target_kind, "friendly" | "party" | "ally");
    is_heal_type && is_friendly_target
}

#[derive(Debug, Clone)]
pub struct HealSkillCandidate {
    pub target_kind: String,
    pub is_battle_heal: bool,
    pub power: f64,
    pub consumed_mp: f64,
}

pub fn skill_select_heal_index(
    candidates: &[HealSkillCandidate],
    group: bool,
    fallback_group: bool,
    emergency: bool,
) -> Option<u32> {
    let mut pool: Vec<(u32, &HealSkillCandidate)> = Vec::new();
    if group {
        for (i, c) in candidates.iter().enumerate() {
            if c.target_kind == "party" || c.target_kind == "ally" {
                pool.push((i as u32, c));
            }
        }
    } else {
        for (i, c) in candidates.iter().enumerate() {
            if c.target_kind == "friendly" {
                pool.push((i as u32, c));
            }
        }
        if pool.is_empty() && fallback_group {
            for (i, c) in candidates.iter().enumerate() {
                if c.target_kind == "party" || c.target_kind == "ally" {
                    pool.push((i as u32, c));
                }
            }
        }
    }
    if pool.is_empty() {
        return None;
    }
    pool.sort_by(|a, b| {
        let a_battle = if a.1.is_battle_heal { 1_i32 } else { 0_i32 };
        let b_battle = if b.1.is_battle_heal { 1_i32 } else { 0_i32 };
        let urgency = if emergency {
            b_battle.cmp(&a_battle)
        } else {
            a_battle.cmp(&b_battle)
        };
        urgency
            .then_with(|| b.1.power.total_cmp(&a.1.power))
            .then_with(|| a.1.consumed_mp.total_cmp(&b.1.consumed_mp))
            .then_with(|| a.0.cmp(&b.0))
    });
    pool.first().map(|entry| entry.0)
}

#[derive(Debug, Clone)]
pub struct ManaRechargeCandidate {
    pub skill_type: String,
    pub target_kind: String,
    pub can_use: bool,
    pub consumed_mp: f64,
    pub power: f64,
}

pub fn skill_select_mana_recharge_index(
    candidates: &[ManaRechargeCandidate],
    actor_mp: f64,
) -> Option<u32> {
    let mut best_idx: Option<u32> = None;
    let mut best_power = f64::NEG_INFINITY;
    for (i, c) in candidates.iter().enumerate() {
        let is_mana = matches!(c.skill_type.as_str(), "manaRecharge" | "manaHeal");
        let is_target = matches!(c.target_kind.as_str(), "friendly" | "party");
        if !is_mana || !is_target || !c.can_use || actor_mp < c.consumed_mp {
            continue;
        }
        if best_idx.is_none() || c.power > best_power {
            best_idx = Some(i as u32);
            best_power = c.power;
        }
    }
    best_idx
}

pub fn skill_normalize_buff_key(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let mut out = String::with_capacity(trimmed.len());
    let mut in_space = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !in_space {
                out.push('_');
                in_space = true;
            }
        } else {
            in_space = false;
            out.push(ch);
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct SupportBuffCandidate {
    pub effect_type: String,
    pub target_kind: String,
    pub effect: String,
    pub name: String,
    pub self_id: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupportBuffEntry {
    pub index: u32,
    pub buff_type: String,
    pub name: String,
}

pub fn skill_support_buffs(candidates: &[SupportBuffCandidate]) -> Vec<SupportBuffEntry> {
    let mut out = Vec::new();
    for (idx, c) in candidates.iter().enumerate() {
        if c.effect_type != "buff"
            || !matches!(c.target_kind.as_str(), "friendly" | "ally" | "party")
        {
            continue;
        }
        let buff_type = c.effect.to_lowercase();
        if buff_type.is_empty() {
            continue;
        }
        let name = if !c.name.is_empty() {
            c.name.clone()
        } else if !c.effect.is_empty() {
            c.effect.clone()
        } else {
            format!("Skill {}", c.self_id)
        };
        out.push(SupportBuffEntry {
            index: idx as u32,
            buff_type,
            name,
        });
    }
    out
}

pub fn intent_in_range(range: f64, has_locs: bool, ax: f64, ay: f64, tx: f64, ty: f64) -> bool {
    if !range.is_finite() || range < 0.0 || !has_locs {
        return true;
    }
    (ax - tx).hypot(ay - ty) <= range
}

#[derive(Debug, Clone)]
pub struct ActiveEffectEntry {
    pub id: f64,
    pub key: String,
    pub level: f64,
    pub stack_family: String,
    pub stack_order: f64,
    pub effect_type: String,
    pub dispellable: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn intent_equivalent_in(
    effects: &[ActiveEffectEntry],
    sem_id: f64,
    sem_effect: &str,
    sem_level: f64,
    sem_hot: bool,
    sem_stack_family: &str,
    sem_stack_order: f64,
    emergency: bool,
) -> bool {
    let keep = sem_hot && !emergency;
    effects.iter().any(|effect| {
        let id_match = effect.id == sem_id;
        let key_match = !sem_effect.is_empty() && effect.key == sem_effect;
        if id_match || key_match {
            return keep || effect.level >= sem_level;
        }
        !sem_stack_family.is_empty()
            && effect.stack_family == sem_stack_family
            && (keep || effect.stack_order >= sem_stack_order)
    })
}

#[allow(clippy::too_many_arguments)]
pub fn intent_usable_check(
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
    let max_mp_eff = if max_mp.is_finite() && max_mp != 0.0 {
        max_mp.max(1.0)
    } else if mp.is_finite() && mp != 0.0 {
        mp.max(1.0)
    } else {
        1.0
    };
    let cost_mp_eff = js_max(0.0, cost_mp);
    if cost_mp_eff > mp || (mp - cost_mp_eff) / max_mp_eff < reserve {
        return false;
    }
    if cost_hp > 0.0 && cost_hp >= hp {
        return false;
    }
    if has_hp_limit {
        let max_hp_eff = js_max(1.0, max_hp);
        if (hp / max_hp_eff) * 100.0 > hp_limit_pct {
            return false;
        }
    }
    required_weapons_mask == 0 || (required_weapons_mask & actor_weapon_mask) != 0
}

pub fn intent_debuff_cancel_useful(
    effects: &[ActiveEffectEntry],
    has_bane_families: bool,
    bane_families: &[String],
) -> bool {
    effects.iter().any(|e| {
        e.effect_type != "debuff"
            && e.dispellable
            && (!has_bane_families || bane_families.iter().any(|f| f == &e.stack_family))
    })
}

pub fn intent_debuff_compat(
    effect: &str,
    primary: bool,
    fleeing: bool,
    has_class: bool,
    target_role: &str,
) -> bool {
    if primary && !fleeing && (effect.contains("sleep") || effect.contains("fear")) {
        return false;
    }
    if has_class {
        let caster = matches!(target_role, "mage" | "healer" | "buffer");
        if effect == "silence" && !caster {
            return false;
        }
        if effect == "physical_mute" && matches!(target_role, "mage" | "healer") {
            return false;
        }
    }
    if fleeing
        && !(effect.contains("sleep")
            || effect.contains("fear")
            || effect.contains("root")
            || effect.contains("stun")
            || effect.contains("slow"))
    {
        return false;
    }
    true
}

// ============================================================================
// 6. BotRangedCombatPositioning
// ============================================================================

pub const ARCHER_KITE_TRIGGER_DISTANCE: f64 = 450.0;
pub const ARCHER_KITE_RETREAT_DISTANCE: f64 = 500.0;
pub const ARCHER_KITE_COOLDOWN_MS: f64 = 3500.0;
pub const ARCHER_KITE_FAILURE_RETRY_MS: f64 = 3500.0;

#[inline]
pub fn archer_distance_2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    ((dx * dx) + (dy * dy)).sqrt()
}

#[inline]
pub fn archer_is_autonomous(
    role: &str,
    weapon_kind: &str,
    party_companion: bool,
    has_follow_player: bool,
    target_attackable: bool,
    target_dead: bool,
) -> bool {
    role == "archer"
        && weapon_kind == "Weapon.Bow"
        && !party_companion
        && !has_follow_player
        && target_attackable
        && !target_dead
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcherStepDecision {
    /// 0 = return false, 1 = hold_range (in progress), 2 = kite_failed (retry window),
    /// 3 = hold_range (cooldown), 4 = attempt retreat
    pub kind: u32,
    pub distance: f64,
    pub retry_at: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn archer_reposition_step(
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
) -> ArcherStepDecision {
    if !is_autonomous {
        return ArcherStepDecision {
            kind: 0,
            distance: 0.0,
            retry_at: 0.0,
        };
    }
    let distance = archer_distance_2d(bot_x, bot_y, target_x, target_y);
    if distance > ARCHER_KITE_TRIGGER_DISTANCE {
        return ArcherStepDecision {
            kind: 0,
            distance,
            retry_at: 0.0,
        };
    }
    if towards || casts {
        return ArcherStepDecision {
            kind: 1,
            distance,
            retry_at: 0.0,
        };
    }
    if failed_target_id == target_id && now - failed_at < ARCHER_KITE_FAILURE_RETRY_MS {
        return ArcherStepDecision {
            kind: 2,
            distance,
            retry_at: failed_at + ARCHER_KITE_FAILURE_RETRY_MS,
        };
    }
    if now < next_kite_at {
        return ArcherStepDecision {
            kind: 3,
            distance,
            retry_at: next_kite_at,
        };
    }
    ArcherStepDecision {
        kind: 4,
        distance,
        retry_at: 0.0,
    }
}

// ============================================================================
// 7. PetHealRule & PetTankRule
// ============================================================================

pub const PET_HEAL_BELOW: f64 = HEAL_BELOW;

#[inline]
pub fn pet_heal_wants(hp: f64, max_hp: f64) -> bool {
    max_hp > 0.0 && hp > 0.0 && hp / max_hp < PET_HEAL_BELOW
}

#[inline]
pub fn pet_heal_is_skill(passive: bool, skill_type: &str, target: &str) -> bool {
    !passive && skill_type == "heal" && target == "pet"
}

pub fn pet_heal_choose_index(
    is_pet_heals: &[bool],
    levels: &[f64],
    consumed_mps: &[f64],
    can_uses: &[bool],
    any_reuse: bool,
    actor_mp: f64,
) -> Option<u32> {
    let len = is_pet_heals
        .len()
        .min(levels.len())
        .min(consumed_mps.len())
        .min(can_uses.len());
    let mut best_idx: Option<u32> = None;
    let mut best_level = 0.0;
    for i in 0..len {
        if !is_pet_heals[i] || (!any_reuse && !can_uses[i]) || consumed_mps[i] > actor_mp {
            continue;
        }
        if best_idx.is_none() || levels[i] > best_level {
            best_idx = Some(i as u32);
            best_level = levels[i];
        }
    }
    best_idx
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetRestView {
    pub ratio: f64,
    pub healable: bool,
}

pub fn pet_heal_rest_view(
    cast_blocked: bool,
    has_heal: bool,
    hp: f64,
    max_hp: f64,
) -> Option<PetRestView> {
    if !(max_hp > 0.0) || !(hp > 0.0) {
        return None;
    }
    Some(PetRestView {
        ratio: hp / max_hp,
        healable: !cast_blocked && has_heal,
    })
}

pub fn pet_heal_best_record_index(is_pet_heals: &[bool], levels: &[f64]) -> Option<u32> {
    let len = is_pet_heals.len().min(levels.len());
    let mut best_idx: Option<u32> = None;
    let mut best_level = 0.0;
    for i in 0..len {
        if !is_pet_heals[i] {
            continue;
        }
        if best_idx.is_none() || levels[i] > best_level {
            best_idx = Some(i as u32);
            best_level = levels[i];
        }
    }
    best_idx
}

#[allow(clippy::too_many_arguments)]
pub fn pet_heal_lifetime(
    hp: f64,
    incoming: f64,
    has_sustain: bool,
    amount: f64,
    mp: f64,
    cast_ms: f64,
    reuse_ms: f64,
    owner_mp: f64,
) -> f64 {
    if !(incoming > 0.0) {
        return f64::INFINITY;
    }
    if !has_sustain {
        return hp / incoming;
    }
    let cycle_ms = js_max(reuse_ms, cast_ms);
    let rate = amount / (cycle_ms / 1000.0);
    let paid = if mp > 0.0 {
        let clamped_mp = if owner_mp.is_finite() && owner_mp > 0.0 {
            owner_mp
        } else {
            0.0
        };
        (clamped_mp / mp).floor()
    } else {
        f64::INFINITY
    };
    let by_rate = if rate < incoming {
        hp / (incoming - rate)
    } else {
        f64::INFINITY
    };
    js_min(by_rate, (hp + paid * amount) / incoming)
}

#[inline]
pub fn pet_tank_owner_waits(
    pet_can_take: bool,
    on_owner: bool,
    owner_hate: f64,
    pet_hate: f64,
    next_hit: f64,
    pet_hit: f64,
) -> bool {
    if !pet_can_take {
        return false;
    }
    if on_owner {
        owner_hate - pet_hate < pet_hit
    } else {
        owner_hate + next_hit >= pet_hate
    }
}

#[inline]
pub fn pet_tank_owner_cap(pet_damage: f64, owner_hit: f64) -> f64 {
    if owner_hit > 0.0 {
        (pet_damage / owner_hit).floor() * owner_hit
    } else {
        pet_damage
    }
}

// ============================================================================
// 8. BotEnemyMemory
// ============================================================================

pub const ENEMY_MEMORY_LIMIT: usize = 3;
pub const ENEMY_ATTACK_WINDOW_MS: f64 = 60_000.0;
pub const ENEMY_KILL_WEIGHT: i64 = 10;
const MAX_SAFE_INTEGER_F64: f64 = 9_007_199_254_740_991.0;

#[derive(Debug, Clone, PartialEq)]
pub struct EnemyMemoryRawIn {
    pub id: f64,
    pub name: String,
    pub kills: f64,
    pub attacks: f64,
    pub last_attack_at: f64,
    pub last_seen_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnemyMemoryEntry {
    pub id: i64,
    pub name: String,
    pub kills: i64,
    pub attacks: i64,
    pub last_attack_at: f64,
    pub last_seen_at: f64,
}

#[inline]
pub fn enemy_memory_score(kills: i64, attacks: i64) -> i64 {
    kills * ENEMY_KILL_WEIGHT + attacks.min(3)
}

fn sanitize_enemy_name(raw: &str) -> String {
    raw.chars()
        .filter(|&c| (c as u32) >= 0x20)
        .take(24)
        .collect()
}

pub fn enemy_memory_normalize(entries: &[EnemyMemoryRawIn]) -> Vec<EnemyMemoryEntry> {
    let mut unique: Vec<EnemyMemoryEntry> = Vec::new();
    for raw in entries {
        if !raw.id.is_finite()
            || raw.id.fract() != 0.0
            || raw.id <= 0.0
            || raw.id > MAX_SAFE_INTEGER_F64
        {
            continue;
        }
        let id = raw.id as i64;
        let kills = if raw.kills.is_finite() {
            (raw.kills.floor() as i64).clamp(0, 1000)
        } else {
            0
        };
        let attacks = if raw.attacks.is_finite() {
            (raw.attacks.floor() as i64).clamp(0, 3)
        } else {
            0
        };
        let last_attack_at = if raw.last_attack_at.is_finite() && raw.last_attack_at > 0.0 {
            raw.last_attack_at
        } else {
            0.0
        };
        let last_seen_at = if raw.last_seen_at.is_finite() && raw.last_seen_at > 0.0 {
            raw.last_seen_at
        } else {
            0.0
        };
        if kills == 0 && attacks == 0 {
            continue;
        }
        let entry = EnemyMemoryEntry {
            id,
            name: sanitize_enemy_name(&raw.name),
            kills,
            attacks,
            last_attack_at,
            last_seen_at,
        };
        if let Some(pos) = unique.iter().position(|e| e.id == id) {
            unique.remove(pos);
        }
        unique.push(entry);
    }
    unique.sort_by(|a, b| {
        enemy_memory_score(b.kills, b.attacks)
            .cmp(&enemy_memory_score(a.kills, a.attacks))
            .then_with(|| b.last_seen_at.total_cmp(&a.last_seen_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    unique.truncate(ENEMY_MEMORY_LIMIT);
    unique
}

pub fn enemy_memory_record(
    known: &[EnemyMemoryRawIn],
    attacker_id: f64,
    attacker_name: &str,
    killed: bool,
    now: f64,
) -> Option<Vec<EnemyMemoryEntry>> {
    if !attacker_id.is_finite()
        || attacker_id.fract() != 0.0
        || attacker_id <= 0.0
        || attacker_id > MAX_SAFE_INTEGER_F64
    {
        return None;
    }
    let known_norm = enemy_memory_normalize(known);
    let target_id = attacker_id as i64;
    let existing = known_norm.iter().find(|e| e.id == target_id);
    if !killed {
        if let Some(e) = existing {
            if e.attacks > 0 && now - e.last_attack_at < ENEMY_ATTACK_WINDOW_MS {
                return None;
            }
        }
    }
    let mut updated = EnemyMemoryRawIn {
        id: attacker_id,
        name: if !attacker_name.is_empty() {
            attacker_name.to_string()
        } else {
            existing.map(|e| e.name.clone()).unwrap_or_default()
        },
        kills: existing.map(|e| e.kills as f64).unwrap_or(0.0),
        attacks: existing.map(|e| e.attacks as f64).unwrap_or(0.0),
        last_attack_at: existing.map(|e| e.last_attack_at).unwrap_or(0.0),
        last_seen_at: now,
    };
    if killed {
        updated.kills += 1.0;
    } else {
        updated.attacks += 1.0;
        updated.last_attack_at = now;
    }

    let mut combined: Vec<EnemyMemoryRawIn> = known_norm
        .iter()
        .filter(|e| e.id != target_id)
        .map(|e| EnemyMemoryRawIn {
            id: e.id as f64,
            name: e.name.clone(),
            kills: e.kills as f64,
            attacks: e.attacks as f64,
            last_attack_at: e.last_attack_at,
            last_seen_at: e.last_seen_at,
        })
        .collect();
    combined.push(updated.clone());
    let mut next = enemy_memory_normalize(&combined);

    if killed && !next.iter().any(|e| e.id == target_id) {
        let mut fallback: Vec<EnemyMemoryRawIn> = known_norm
            .iter()
            .take(ENEMY_MEMORY_LIMIT - 1)
            .map(|e| EnemyMemoryRawIn {
                id: e.id as f64,
                name: e.name.clone(),
                kills: e.kills as f64,
                attacks: e.attacks as f64,
                last_attack_at: e.last_attack_at,
                last_seen_at: e.last_seen_at,
            })
            .collect();
        fallback.push(updated);
        next = enemy_memory_normalize(&fallback);
    }

    if next == known_norm {
        None
    } else {
        Some(next)
    }
}

// ============================================================================
// 9. BotEscapePolicy
// ============================================================================

#[inline]
pub fn escape_movement_speed(raw_speed: Option<f64>) -> Option<f64> {
    raw_speed.filter(|s| s.is_finite() && *s >= 0.0)
}

#[derive(Debug, Clone)]
pub struct EscapeThreatIn {
    pub dead: bool,
    pub id: f64,
    pub speed: Option<f64>,
    pub dest_id: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EscapeAssessment {
    pub possible: bool,
    pub reason: Option<String>,
    pub threat_index: Option<u32>,
    pub bot_speed: Option<f64>,
    pub threat_speed: Option<f64>,
    pub clear_failure: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn escape_assess(
    bot_id: f64,
    bot_speed: Option<f64>,
    has_failure: bool,
    failed_threat_id: f64,
    failed_reason: &str,
    failed_bot_speed: Option<f64>,
    failed_threat_speed: Option<f64>,
    threats: &[EscapeThreatIn],
) -> EscapeAssessment {
    let mut clear_failure = false;
    for (idx, threat) in threats.iter().enumerate() {
        if threat.dead {
            continue;
        }
        let threat_speed = escape_movement_speed(threat.speed);
        if let (Some(bs), Some(ts)) = (bot_speed, threat_speed) {
            if !danger_outruns(bs, ts) {
                return EscapeAssessment {
                    possible: false,
                    reason: Some("pursuer_too_fast".to_string()),
                    threat_index: Some(idx as u32),
                    bot_speed,
                    threat_speed,
                    clear_failure,
                };
            }
        }
        if !has_failure || failed_threat_id != threat.id {
            continue;
        }
        let still_chasing = threat.dest_id == bot_id;
        let improved = matches!((bot_speed, failed_bot_speed), (Some(bs), Some(fbs)) if bs > fbs)
            || matches!((threat_speed, failed_threat_speed), (Some(ts), Some(fts)) if ts < fts);
        if still_chasing && !improved {
            return EscapeAssessment {
                possible: false,
                reason: Some(failed_reason.to_string()),
                threat_index: Some(idx as u32),
                bot_speed,
                threat_speed,
                clear_failure,
            };
        }
        clear_failure = true;
    }
    EscapeAssessment {
        possible: true,
        reason: None,
        threat_index: None,
        bot_speed: None,
        threat_speed: None,
        clear_failure,
    }
}

// ============================================================================
// 10. BotHuntingTargetPolicy
// ============================================================================

pub fn hunting_is_siege_guard(clan_name: &str) -> bool {
    let bytes = clan_name.as_bytes();
    const NEEDLE: &[u8; 5] = b"siege";
    if bytes.len() < NEEDLE.len() {
        return false;
    }
    for start in 0..=(bytes.len() - NEEDLE.len()) {
        if bytes[start..start + NEEDLE.len()].eq_ignore_ascii_case(NEEDLE) {
            let left_ok = start == 0 || !is_word_byte(bytes[start - 1]);
            let right_ok =
                start + NEEDLE.len() == bytes.len() || !is_word_byte(bytes[start + NEEDLE.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
    }
    false
}

pub fn hunting_is_castle_utility(npc_name: &str) -> bool {
    npc_name.eq_ignore_ascii_case("Gludio Royal Gatekeeper")
        || npc_name.eq_ignore_ascii_case("Dion Royal Gatekeeper")
        || npc_name.eq_ignore_ascii_case("Giran Royal Gatekeeper")
        || npc_name.eq_ignore_ascii_case("Oren Royal Gatekeeper")
        || npc_name.eq_ignore_ascii_case("Aden Royal Gatekeeper")
}

#[inline]
pub fn hunting_is_quest_monster(title: &str) -> bool {
    title.trim().eq_ignore_ascii_case("quest monster")
}

#[inline]
pub fn hunting_can_hunt(
    protected_raid: bool,
    npc_name: &str,
    clan_name: &str,
    title: &str,
) -> bool {
    !protected_raid
        && !hunting_is_quest_monster(title)
        && !hunting_is_siege_guard(clan_name)
        && !hunting_is_castle_utility(npc_name)
}

// ============================================================================
// 11. Rebuff
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct RebuffDecision {
    pub via: &'static str,
    pub provider_id: Option<f64>,
}

pub fn rebuff_decide(
    grouped: bool,
    guide: bool,
    hall: bool,
    has_provider: bool,
    provider_is_num: bool,
    provider_id: f64,
) -> RebuffDecision {
    let via = if grouped {
        "none"
    } else if guide {
        "guide"
    } else if hall {
        "hall"
    } else if has_provider {
        "buffer"
    } else {
        "none"
    };
    let out_provider = if via == "buffer" && provider_is_num {
        Some(provider_id)
    } else {
        None
    };
    RebuffDecision {
        via,
        provider_id: out_provider,
    }
}

// ============================================================================
// 12. BotConflictParticipation & BotPvpPositioning
// ============================================================================

#[derive(Debug, Clone)]
pub struct ConflictSideSnapshot {
    pub valid: bool,
    pub principal_id: f64,
    pub party_id: Option<String>,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
}

pub fn conflict_sides_match(
    before: &[ConflictSideSnapshot],
    current: &[ConflictSideSnapshot],
) -> bool {
    if before.len() != current.len() {
        return false;
    }
    for (b, c) in before.iter().zip(current.iter()) {
        if !c.valid
            || b.principal_id != c.principal_id
            || b.party_id != c.party_id
            || b.leader_id != c.leader_id
        {
            return false;
        }
        let mut cm = c.member_ids.clone();
        cm.sort_by(|x, y| x.total_cmp(y));
        if b.member_ids != cm {
            return false;
        }
    }
    true
}

pub fn conflict_supports(
    blocked: bool,
    deescalated: bool,
    side0_members: &[f64],
    participant_ids: &[f64],
    participant_roles: &[String],
    member_id: f64,
) -> bool {
    if blocked || deescalated || !side0_members.contains(&member_id) {
        return false;
    }
    participant_ids
        .iter()
        .zip(participant_roles.iter())
        .any(|(&id, role)| id == member_id && (role == "initiator" || role == "support"))
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_policy_thresholds_and_lines() {
        assert!(!rest_below_lines(0.5, 0.5, false, false, true, false, false, 0.0));
        assert!(rest_below_lines(0.34, 0.5, false, false, true, false, false, 0.0));
        assert!(rest_below_lines(0.5, 0.19, false, false, true, false, false, 0.0));
        assert!(!rest_below_lines(0.5, 0.19, false, false, false, false, false, 0.0));
        assert!(!rest_below_lines(0.31, 0.19, false, true, true, false, false, 0.0));
        assert!(rest_below_lines(0.29, 0.5, false, true, false, false, false, 0.0));
        assert!(rest_below_lines(0.94, 1.0, true, false, false, false, false, 0.0));
        assert!(rest_below_lines(1.0, 1.0, false, false, false, true, false, 0.2));
        assert!(!rest_below_lines(1.0, 1.0, false, false, false, true, true, 0.2));

        let cautious = rest_rested_line(1.0);
        assert!((cautious.hp - 0.98).abs() < 1e-12);
        let reckless = rest_rested_line(0.0);
        assert!((reckless.hp - 0.92).abs() < 1e-12);
        let default_line = rest_rested_line(f64::NAN);
        assert!((default_line.hp - 0.95).abs() < 1e-12);

        assert_eq!(rest_party_hunt_line(true).mp, 0.85);
        assert_eq!(rest_party_hunt_line(false).mp, 0.75);

        assert!(rest_raid_ready(95.0, 100.0, 95.0, 100.0, 0.0, 0.0, true));
        assert!(!rest_raid_ready(94.0, 100.0, 95.0, 100.0, 0.0, 0.0, true));
        assert!(rest_raid_ready(90.0, 100.0, 95.0, 100.0, 5.0, 0.0, true));
        assert!(!rest_raid_ready(f64::NAN, 100.0, 100.0, 100.0, 0.0, 0.0, false));

        assert!(!rest_sits_to_rest(1.0, 1.0, 2.0, 2.0, f64::NAN, 10.0, false));
        assert!(rest_sits_to_rest(5.0, 5.0, 2.0, 2.0, 10.0, 10.0, true));
        assert!(!rest_sits_to_rest(5.0, 1.0, 2.0, 4.0, 0.0, 10.0, true));
    }

    #[test]
    fn danger_rule_decisions_and_speed() {
        let base = danger_decide(
            30.0, 100.0, 0.6, true, true, true, 112.0, 50.0, 0.02, 0.0, 0.5, 1e-4, 1.5, 0.5, 1.0,
        )
        .unwrap();
        assert_eq!(base.action, "drink");
        assert!(base.drink_hours.is_some());
        assert!(base.flee_hours.is_some());
        assert!(base.sit_hours.is_none());

        let no_pot = danger_decide(
            30.0, 100.0, 0.6, true, true, false, 0.0, 0.0, 0.02, 0.0, 0.5, 1e-4, 1.5, 0.5, 1.0,
        )
        .unwrap();
        assert_eq!(no_pot.action, "flee");

        let no_esc = danger_decide(
            30.0, 100.0, 0.6, true, false, false, 0.0, 0.0, 0.02, 0.0, 0.5, 1e-4, 1.5, 0.5, 1.0,
        )
        .unwrap();
        assert_eq!(no_esc.action, "fight");

        let sit = danger_decide(
            30.0, 100.0, 0.6, false, true, false, 0.0, 0.0, 0.02, 0.0, 0.5, 1e-4, 1.5, 0.5, 1.0,
        )
        .unwrap();
        assert_eq!(sit.action, "sit");

        assert!(danger_decide(
            30.0, 100.0, f64::NAN, true, true, false, 0.0, 0.0, 0.0, 0.0, 0.5, 1e-4, 1.5, 0.5, 1.0,
        ).is_none());

        assert_eq!(danger_chase_ms(100.0, 95.0), None);
        assert!(danger_chase_ms(150.0, 100.0).is_some());
        assert!(danger_finishes(100.0, 100.0, 1000.0));
        assert!(!danger_finishes(100.0, 0.0, 1000.0));
    }

    #[test]
    fn party_and_raid_heal_ordering() {
        assert_eq!(party_heal_raid_priority(0.5, true), 0.0);
        assert_eq!(party_heal_raid_priority(0.3, false), 1.0);
        assert_eq!(party_heal_raid_priority(0.84, true), 2.0);
        assert_eq!(party_heal_raid_priority(0.69, false), 3.0);
        assert!(party_heal_raid_priority(0.9, true).is_infinite());

        let order = raid_heal_target_order(&[0.6, 0.4, 0.8, 0.9], &[false, true, true, false]);
        assert_eq!(order, vec![1, 2, 0]);

        assert!(raid_heal_may_queue(0, true, 1000.0, false, true, 500.0));
        assert!(raid_heal_may_queue(1, false, 2000.0, true, true, 3000.0));
        assert!(raid_heal_may_queue(1, true, 2000.0, true, true, 1500.0));
        assert!(!raid_heal_may_queue(1, true, 2000.0, true, true, 2500.0));

        assert!(raid_heal_wake_crossed(90.0, 84.0, 100.0));
        assert!(raid_heal_wake_crossed(51.0, 50.0, 100.0));
        assert!(!raid_heal_wake_crossed(80.0, 75.0, 100.0));

        assert_eq!(
            raid_heal_begin_check(true, 40.0, 100.0, true),
            RaidBeginCheck { allowed: true, rescue: true }
        );
        assert_eq!(
            raid_heal_begin_check(true, 95.0, 100.0, true),
            RaidBeginCheck { allowed: false, rescue: false }
        );
    }

    #[test]
    fn rest_potion_economy() {
        let drinks = [
            RestPotionDrinkIn { heal: 112.0, price: 200.0, held: 0.0 },
            RestPotionDrinkIn { heal: 336.0, price: 660.0, held: 5.0 },
        ];
        let picked = rest_potion_between_fights(
            500.0, 1000.0, 200.0, 200.0, 0.01, 0.005, 3000.0, false, 600000.0, 2.0, &drinks,
        );
        assert_eq!(picked, Some(1));
        let blocked_by_keep = rest_potion_between_fights(
            500.0, 1000.0, 200.0, 200.0, 0.01, 0.005, 3000.0, false, 600000.0, 5.0, &drinks,
        );
        assert_eq!(blocked_by_keep, None);

        let (use_rate, hours) = rest_potion_stock_use(
            30.0, 60.0, 400.0, 0.0, 336.0, 660.0, 600000.0, 1000.0, 30.0, 10.0, 3000.0, false, 14000.0,
        );
        assert!(use_rate > 0.0 && hours > 0.0);
    }

    #[test]
    fn enemy_memory_normalization_and_recording() {
        let mut raw = vec![
            EnemyMemoryRawIn {
                id: 10.0,
                name: "Bad\x07Name".to_string(),
                kills: 1.0,
                attacks: 2.0,
                last_attack_at: 100.0,
                last_seen_at: 200.0,
            },
            EnemyMemoryRawIn {
                id: -1.0,
                name: "Invalid".to_string(),
                kills: 5.0,
                attacks: 0.0,
                last_attack_at: 0.0,
                last_seen_at: 0.0,
            },
        ];
        let norm = enemy_memory_normalize(&raw);
        assert_eq!(norm.len(), 1);
        assert_eq!(norm[0].name, "BadName");

        assert!(enemy_memory_record(&raw, 10.0, "BadName", false, 100.0 + 1000.0).is_none());
        let killed = enemy_memory_record(&raw, 10.0, "BadName", true, 5000.0).unwrap();
        assert_eq!(killed[0].kills, 2);

        // Top 2 preserved when a 4th newcomer kills the bot.
        raw.push(EnemyMemoryRawIn {
            id: 20.0,
            name: "Two".to_string(),
            kills: 5.0,
            attacks: 0.0,
            last_attack_at: 0.0,
            last_seen_at: 200.0,
        });
        raw.push(EnemyMemoryRawIn {
            id: 30.0,
            name: "Three".to_string(),
            kills: 3.0,
            attacks: 0.0,
            last_attack_at: 0.0,
            last_seen_at: 200.0,
        });
        let adm = enemy_memory_record(&raw, 40.0, "NewKiller", true, 9000.0).unwrap();
        assert_eq!(adm.len(), 3);
        assert!(adm.iter().any(|e| e.id == 40));
        assert!(adm.iter().any(|e| e.id == 20));
        assert!(adm.iter().any(|e| e.id == 30));
    }

    #[test]
    fn hunting_and_rebuff_and_pet_rules() {
        assert!(hunting_is_siege_guard("Aden Siege Clan"));
        assert!(!hunting_is_siege_guard("Besieged"));
        assert!(hunting_is_castle_utility("giran royal gatekeeper"));
        assert!(hunting_is_quest_monster("  Quest Monster "));
        assert!(!hunting_can_hunt(false, "Mob", "Siege", ""));
        assert!(hunting_can_hunt(false, "Wolf", "None", ""));

        assert_eq!(rebuff_decide(true, true, true, true, true, 7.0).via, "none");
        assert_eq!(rebuff_decide(false, true, true, true, true, 7.0).via, "guide");
        assert_eq!(rebuff_decide(false, false, false, true, true, 7.0), RebuffDecision {
            via: "buffer",
            provider_id: Some(7.0),
        });

        assert!(pet_tank_owner_waits(true, false, 10.0, 20.0, 10.0, 5.0));
        assert!(!pet_tank_owner_waits(true, false, 10.0, 25.0, 10.0, 5.0));
        assert_eq!(pet_tank_owner_cap(105.0, 40.0), 80.0);
        assert_eq!(pet_heal_lifetime(100.0, 10.0, true, 50.0, 10.0, 1000.0, 5000.0, 20.0), 20.0);
    }

    #[test]
    fn skill_capabilities_intent_escape_and_archer() {
        assert!(skill_is_heal("heal", "friendly"));
        assert!(!skill_is_heal("damage", "friendly"));
        assert_eq!(skill_normalize_buff_key("  Wind   Walk "), "wind_walk");

        let cands = vec![
            HealSkillCandidate {
                target_kind: "friendly".into(),
                is_battle_heal: false,
                power: 500.0,
                consumed_mp: 50.0,
            },
            HealSkillCandidate {
                target_kind: "friendly".into(),
                is_battle_heal: true,
                power: 300.0,
                consumed_mp: 40.0,
            },
        ];
        assert_eq!(skill_select_heal_index(&cands, false, false, false), Some(0));
        assert_eq!(skill_select_heal_index(&cands, false, false, true), Some(1));

        let step = archer_reposition_step(
            true, 0.0, 0.0, 200.0, 0.0, false, false, 5.0, 5.0, 1000.0, 0.0, 2000.0,
        );
        assert_eq!(step.kind, 2);

        let assess = escape_assess(
            1.0,
            Some(124.0),
            false,
            f64::NAN,
            "",
            None,
            None,
            &[EscapeThreatIn {
                dead: false,
                id: 2.0,
                speed: Some(176.0),
                dest_id: 1.0,
            }],
        );
        assert!(!assess.possible);
        assert_eq!(assess.reason.as_deref(), Some("pursuer_too_fast"));

        assert!(intent_debuff_compat("root", false, true, true, "mage"));
        assert!(!intent_debuff_compat("silence", false, false, true, "dps"));

        let buffs = skill_support_buffs(&[
            SupportBuffCandidate {
                effect_type: "buff".into(),
                target_kind: "friendly".into(),
                effect: "Might".into(),
                name: "Might".into(),
                self_id: 1068.0,
            },
            SupportBuffCandidate {
                effect_type: "debuff".into(),
                target_kind: "enemy".into(),
                effect: "root".into(),
                name: "Dryad Root".into(),
                self_id: 1201.0,
            },
        ]);
        assert_eq!(buffs.len(), 1);
        assert_eq!(buffs[0].buff_type, "might");

        let s = ConflictSideSnapshot {
            valid: true,
            principal_id: 1.0,
            party_id: Some("p1".into()),
            leader_id: 1.0,
            member_ids: vec![1.0, 2.0],
        };
        let mut s_unsorted = s.clone();
        s_unsorted.member_ids = vec![2.0, 1.0];
        assert!(conflict_sides_match(&[s], &[s_unsorted]));
        assert!(conflict_supports(
            false,
            false,
            &[1.0, 2.0],
            &[1.0, 2.0],
            &["initiator".into(), "observer".into()],
            1.0
        ));
        assert!(!conflict_supports(
            false,
            false,
            &[1.0, 2.0],
            &[1.0, 2.0],
            &["initiator".into(), "observer".into()],
            2.0
        ));
    }
}
