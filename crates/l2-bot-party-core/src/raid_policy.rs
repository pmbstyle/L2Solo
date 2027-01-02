//! Pure-safe Rust domain kernels for L2Solo opportunistic raid policy,
//! raid combat assessment, and raid supply policy.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_min};

pub const BASE_CLASSES: [i32; 8] = [0, 10, 18, 25, 31, 38, 44, 53];

const PARTY_EXP_SP_BONUS: [f64; 9] = [1.0, 1.30, 1.39, 1.50, 1.54, 1.58, 1.63, 1.67, 1.71];

// ---------------------------------------------------------------------------
// Raid Supply Policy
// ---------------------------------------------------------------------------

#[inline]
pub fn finite_non_negative(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[inline]
pub fn non_negative_cost(value: f64) -> f64 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else {
        value
    }
}

#[inline]
pub fn active_expiry(has_id: bool, expires_at: f64, now: f64) -> bool {
    has_id && now.is_finite() && expires_at.is_finite() && expires_at > now
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn held_active(
    has_id: bool,
    is_clan_owner: bool,
    value_clan_id: f64,
    state_clan_id: f64,
    goal_key_matches: bool,
    generation_matches: bool,
    member_in_roster: bool,
    expires_at: f64,
    now: f64,
) -> bool {
    if !has_id {
        return false;
    }
    if is_clan_owner {
        // NaN != NaN must fail closed just like JS `Number(a) !== Number(b)`.
        if value_clan_id != state_clan_id
            || !goal_key_matches
            || !generation_matches
            || !member_in_roster
        {
            return false;
        }
    }
    active_expiry(true, expires_at, now)
}

#[inline]
pub fn wait_for_siege_next_resolve(expires_at: f64, activity: &str, hp: f64) -> Option<f64> {
    if activity == "traveling" || activity == "dead" || !(hp > 0.0) {
        return None;
    }
    Some(expires_at)
}

pub fn top_price(npc: f64, npc_price: f64, line_prices: &[f64]) -> f64 {
    let mut top = if npc > 0.0 && npc_price.is_finite() && npc_price > 0.0 {
        npc_price
    } else {
        0.0
    };
    for &price in line_prices {
        if price.is_finite() && price > top {
            top = price;
        }
    }
    top
}

#[derive(Debug, Clone)]
pub struct QuoteBudgetIn<'a> {
    pub has_purchase: bool,
    pub npc: f64,
    pub npc_price: f64,
    pub line_prices: &'a [f64],
    pub cost: f64,
    pub has_cost: bool,
    pub landed: f64,
    pub has_landed: bool,
    pub trip_field: f64,
    pub has_trip_field: bool,
    pub amount: f64,
    pub arg_trip: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuoteBudgetOut {
    pub price_cap: f64,
    pub cash_needed: f64,
}

pub fn quote_budget(input: &QuoteBudgetIn<'_>) -> QuoteBudgetOut {
    let reserve_price = if input.has_purchase {
        finite_non_negative(input.npc_price)
    } else {
        0.0
    };
    let units = non_negative_cost(input.amount);
    let base_cost = if input.has_purchase {
        non_negative_cost(input.cost)
    } else {
        0.0
    };
    let raw_trip = if let Some(arg) = input.arg_trip {
        arg
    } else if input.has_purchase {
        if input.has_trip_field && !input.trip_field.is_nan() {
            input.trip_field
        } else if input.has_landed && input.landed == f64::INFINITY {
            f64::INFINITY
        } else if input.has_landed && input.has_cost {
            if input.landed.is_finite() && input.cost.is_finite() {
                input.landed - input.cost.max(0.0)
            } else {
                0.0
            }
        } else {
            0.0
        }
    } else {
        0.0
    };
    let trip_cost = non_negative_cost(raw_trip);
    let reserve_cost = if units > 0.0 && reserve_price > 0.0 {
        units * reserve_price
    } else {
        0.0
    };
    let top = if input.has_purchase {
        top_price(input.npc, input.npc_price, input.line_prices)
    } else {
        0.0
    };
    QuoteBudgetOut {
        price_cap: js_max(top, reserve_price),
        cash_needed: base_cost.max(reserve_cost) + trip_cost,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupplyPlanRowOut {
    pub target: f64,
    pub missing: f64,
    pub needs_quote: bool,
}

#[inline]
pub fn supply_plan_row(required: f64, stock: f64, beginner_amount: f64) -> SupplyPlanRowOut {
    let req = non_negative_cost(required);
    let stk = finite_non_negative(stock);
    let beg = finite_non_negative(beginner_amount);
    let target = (req - beg).max(0.0);
    let missing = (req - stk).max(0.0);
    SupplyPlanRowOut {
        target,
        missing,
        needs_quote: missing > 0.0 && missing.is_finite(),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn supply_finalize_row(
    has_purchase: bool,
    units: f64,
    npc: f64,
    npc_price: f64,
    line_prices: &[f64],
    cost: f64,
    has_cost: bool,
    landed: f64,
    has_landed: bool,
    trip_field: f64,
    has_trip_field: bool,
    missing: f64,
    cash: f64,
) -> (f64, f64, f64, f64, f64) {
    let available = if has_purchase {
        finite_non_negative(units)
    } else {
        0.0
    };
    let price = if has_purchase {
        top_price(npc, npc_price, line_prices)
    } else {
        0.0
    };
    let landed_cost = if has_purchase {
        non_negative_cost(landed)
    } else {
        0.0
    };
    let reserve_cost = if has_purchase {
        quote_budget(&QuoteBudgetIn {
            has_purchase: true,
            npc,
            npc_price,
            line_prices,
            cost,
            has_cost,
            landed,
            has_landed,
            trip_field,
            has_trip_field,
            amount: missing,
            arg_trip: None,
        })
        .cash_needed
    } else {
        0.0
    };
    let safe_cash = finite_non_negative(cash);
    (available, price, landed_cost, reserve_cost, safe_cash)
}

#[allow(clippy::too_many_arguments)]
pub fn purchase_budget(
    prep_matches: bool,
    item_matches: bool,
    target: f64,
    held_amount: f64,
    price_cap: f64,
    budget: f64,
    clan_credit: f64,
    operating_reserve: f64,
) -> f64 {
    if !prep_matches || !item_matches {
        return 0.0;
    }
    let missing = (finite_non_negative(target) - non_negative_cost(held_amount)).max(0.0);
    let cap = finite_non_negative(price_cap);
    let spendable = (finite_non_negative(budget)
        - non_negative_cost(clan_credit)
        - non_negative_cost(operating_reserve))
    .max(0.0);
    spendable.min(missing * cap)
}

// ---------------------------------------------------------------------------
// Raid Combat Assessment
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct LocIn {
    pub has_xy: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub has_z: bool,
    pub loc_z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocOut {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

pub fn staging_location(locs: &[LocIn]) -> LocOut {
    for loc in locs {
        if loc.has_xy && loc.loc_x.is_finite() && loc.loc_y.is_finite() {
            let z = if loc.has_z && loc.loc_z.is_finite() {
                loc.loc_z
            } else {
                0.0
            };
            return LocOut {
                loc_x: loc.loc_x,
                loc_y: loc.loc_y,
                loc_z: z,
            };
        }
    }
    LocOut {
        loc_x: 0.0,
        loc_y: 0.0,
        loc_z: 0.0,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AttackIn {
    pub cycle: f64,
    pub p_accur: f64,
    pub target_evasion: f64,
    pub modifier: f64,
    pub p_critical: f64,
    pub crit_damage_mul: f64,
    pub crit_damage_add: f64,
    pub p_atk: f64,
    pub target_p_def: f64,
    pub charged: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackOut {
    pub rate: f64,
    pub dps: f64,
}

#[inline]
fn js_num_or_zero(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

pub fn attack(input: &AttackIn) -> AttackOut {
    let acc = js_num_or_zero(input.p_accur);
    let eva = js_num_or_zero(input.target_evasion);
    let raw_chance = (80.0 + 2.0 * (acc - eva)) * 10.0;
    let hit_chance = js_max(js_min(raw_chance, 980.0), 200.0) / 1000.0;
    let mut landed = 0u32;
    for i in 0..20 {
        if ((i as f64) + 0.5) / 20.0 < hit_chance {
            landed += 1;
        }
    }
    let crit_raw = js_num_or_zero(input.p_critical);
    let crit_rate = js_min(js_max(crit_raw / 1000.0, 0.0), 1.0);
    let crit_mul = if input.crit_damage_mul.is_nan() || input.crit_damage_mul == 0.0 {
        1.0
    } else {
        js_max(input.crit_damage_mul, 0.0)
    };
    let crit_add = js_num_or_zero(input.crit_damage_add);
    let dmg = input.p_atk * if input.charged { 2.0 } else { 1.0 };
    let base_hit = 70.0 * dmg / input.target_p_def;
    let crit_hit =
        2.0 * crit_mul * (70.0 * dmg / input.target_p_def) + (crit_add * 70.0) / input.target_p_def;
    let hit_damage = (1.0 - crit_rate) * base_hit + crit_rate * crit_hit;
    let rate = 1000.0 / input.cycle;
    let dps = hit_damage * (f64::from(landed) / 20.0) * input.modifier * 1000.0 / input.cycle;
    AttackOut { rate, dps }
}

#[derive(Debug, Clone, Copy)]
pub struct ArmorSlotIn {
    pub slot: i32,
    pub is_shield: bool,
    pub is_chain: bool,
}

pub fn tank_armor_missing(slots: &[ArmorSlotIn]) -> Vec<&'static str> {
    let mut has_8 = false;
    let mut has_10 = false;
    let mut has_11 = false;
    let mut has_15 = false;
    for s in slots {
        if s.slot == 8 && s.is_shield {
            has_8 = true;
        }
        if s.is_chain {
            match s.slot {
                10 => has_10 = true,
                11 => has_11 = true,
                15 => has_15 = true,
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if !has_8 {
        out.push("raid_tank_shield");
    }
    if !(has_15 || (has_10 && has_11)) {
        out.push("raid_tank_body");
    }
    out
}

#[derive(Debug, Clone)]
pub struct EquipCheckIn {
    pub has_weapon: bool,
    pub armor_count: f64,
    pub is_tank: bool,
    pub tank_armor_slots: Vec<ArmorSlotIn>,
}

pub fn equipment_failures(entries: &[EquipCheckIn]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let mut push_unique = |reason: &'static str| {
        if !out.contains(&reason) {
            out.push(reason);
        }
    };
    for e in entries {
        if !e.has_weapon || e.armor_count < 2.0 {
            push_unique("raid_equipment");
        }
        if e.is_tank {
            for reason in tank_armor_missing(&e.tank_armor_slots) {
                push_unique(reason);
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct GuardOffenseIn {
    pub max_hp: f64,
    pub count: f64,
    pub respawn_seconds: f64,
    pub has_profile: bool,
    pub total_weighted_dps: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageEstimateOut {
    pub gross_dps: f64,
    pub regen: f64,
    pub add_seconds: f64,
    pub seconds: f64,
    pub complete: bool,
}

pub fn damage_estimate_eval(
    boss_max_hp: f64,
    regen: f64,
    is_grand_boss: bool,
    total_boss_weighted_dps: f64,
    guards: &[GuardOffenseIn],
) -> DamageEstimateOut {
    let gross_dps = total_boss_weighted_dps * 0.85;
    let complete = guards.iter().all(|g| g.has_profile);
    let mut add_seconds = 0.0;
    let mut seconds = f64::INFINITY;
    if gross_dps > regen {
        let mut durations = Vec::with_capacity(guards.len());
        for g in guards {
            let d = if !g.has_profile {
                0.0
            } else {
                let dps = g.total_weighted_dps * 0.65;
                g.max_hp * g.count / js_max(dps, 1.0)
            };
            add_seconds += d;
            durations.push(d);
        }
        let boss_seconds = boss_max_hp / (gross_dps - regen);
        // RaidCombatAssessment.damageEstimate: start with a single wave,
        // then price all respawns within the previous estimate four times.
        // Continuous averages miss whole waves near a respawn boundary.
        seconds = boss_seconds + add_seconds;
        for _ in 0..4 {
            let wave_seconds = if is_grand_boss {
                durations.iter().zip(guards).map(|(&duration, guard)| {
                    let interval = if guard.respawn_seconds > 0.0 {
                        guard.respawn_seconds
                    } else {
                        300.0
                    };
                    duration * js_max(1.0, (seconds / interval).ceil())
                }).sum()
            } else {
                add_seconds * js_max((seconds / 300.0).ceil(), 1.0)
            };
            seconds = boss_seconds + wave_seconds;
        }
    }
    DamageEstimateOut {
        gross_dps,
        regen,
        add_seconds,
        seconds,
        complete,
    }
}

#[inline]
pub fn horizon_fits(gross_dps: f64, regen: f64, seconds: f64, horizon: f64) -> bool {
    gross_dps > regen * 1.5 && seconds <= horizon
}

#[derive(Debug, Clone, Copy)]
pub struct BossSkillIn {
    pub is_spell: bool,
    pub power: f64,
    pub reuse_ms: f64,
    pub hit_time_ms: f64,
    pub is_area: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct FighterDefenseIn {
    pub p_def: f64,
    pub m_def: f64,
    pub max_hp: f64,
    pub is_core: bool,
    pub is_tank: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ShotPlanIn {
    pub id: f64,
    pub self_id: Option<f64>,
    pub stock: f64,
    pub per_action: f64,
    pub reserve_rate: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShotPlanOut {
    pub id: f64,
    pub self_id: Option<f64>,
    pub stock: f64,
    pub required: f64,
    pub per_action: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreSupplyOut {
    pub early_return: bool,
    pub reasons: Vec<&'static str>,
    pub unchecked: Vec<&'static str>,
    pub include_seconds: bool,
    pub seconds: f64,
    pub gross_dps: f64,
    pub regen: f64,
    pub tank_required_hp: f64,
    pub skill_pressure: f64,
    pub healing_required: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn assess_pre_supply(
    gross_dps: f64,
    regen: f64,
    seconds: f64,
    add_seconds: f64,
    max_fight_seconds: f64,
    boss_p_atk: f64,
    boss_m_atk: f64,
    boss_incoming: f64,
    add_incoming: f64,
    fighters: &[FighterDefenseIn],
    skills: &[BossSkillIn],
) -> PreSupplyOut {
    let mut reasons: Vec<&'static str> = Vec::new();
    let mut unchecked: Vec<&'static str> = Vec::new();
    let push_reason = |list: &mut Vec<&'static str>, r: &'static str| {
        if !list.contains(&r) {
            list.push(r);
        }
    };

    if !gross_dps.is_finite()
        || !regen.is_finite()
        || fighters
            .iter()
            .any(|f| !f.p_def.is_finite() || !(f.p_def > 0.0) || !f.max_hp.is_finite() || !(f.max_hp > 0.0))
    {
        push_reason(&mut reasons, "raid_profile_invalid");
        unchecked.push("combat");
        return PreSupplyOut {
            early_return: true,
            reasons,
            unchecked,
            include_seconds: false,
            seconds: 0.0,
            gross_dps,
            regen,
            tank_required_hp: 0.0,
            skill_pressure: 0.0,
            healing_required: 0.0,
        };
    }

    if gross_dps <= regen * 1.5 {
        push_reason(&mut reasons, "raid_damage_below_regeneration");
    }

    let tank_required_hp = (boss_incoming + add_incoming) * 12.0;
    let Some(tank) = fighters.iter().find(|f| f.is_core && f.is_tank) else {
        push_reason(&mut reasons, "raid_profile_invalid");
        unchecked.push("combat");
        return PreSupplyOut {
            early_return: true,
            reasons,
            unchecked,
            include_seconds: false,
            seconds: 0.0,
            gross_dps,
            regen,
            tank_required_hp: 0.0,
            skill_pressure: 0.0,
            healing_required: 0.0,
        };
    };
    if tank.max_hp < tank_required_hp {
        push_reason(&mut reasons, "raid_tank_survival");
    }

    let mut skill_pressure = 0.0;
    let boosted_m_atk = if boss_m_atk.is_nan() { 0.0 } else { boss_m_atk };
    let m_sqrt = {
        let s = boosted_m_atk.sqrt();
        if s.is_nan() {
            0.0
        } else {
            s
        }
    };
    for sk in skills {
        let mut total = 0.0;
        let power = if sk.power.is_nan() { 0.0 } else { sk.power };
        let eval_target = |target: &FighterDefenseIn| -> f64 {
            if sk.is_spell {
                (91.0 * m_sqrt * power) / target.m_def
            } else {
                70.0 * (boss_p_atk + power) / target.p_def
            }
        };
        if sk.is_area {
            for target in fighters.iter().filter(|f| f.is_core) {
                let burst = eval_target(target);
                if burst * 1.3 > target.max_hp {
                    push_reason(&mut reasons, "raid_skill_burst_survival");
                }
                total += burst;
            }
        } else {
            let burst = eval_target(tank);
            if burst * 1.3 > tank.max_hp {
                push_reason(&mut reasons, "raid_skill_burst_survival");
            }
            total += burst;
        }
        let denom = js_max(
            js_max(3.0, sk.reuse_ms / 1000.0),
            sk.hit_time_ms / 1000.0 + 1.0,
        );
        skill_pressure += total / denom;
    }

    if !(gross_dps > regen) {
        unchecked.extend_from_slice(&["duration", "healing", "supplies"]);
        return PreSupplyOut {
            early_return: true,
            reasons,
            unchecked,
            include_seconds: false,
            seconds,
            gross_dps,
            regen,
            tank_required_hp,
            skill_pressure,
            healing_required: 0.0,
        };
    }

    if !seconds.is_finite() {
        push_reason(&mut reasons, "raid_fight_too_long");
        unchecked.extend_from_slice(&["healing", "supplies"]);
        return PreSupplyOut {
            early_return: true,
            reasons,
            unchecked,
            include_seconds: false,
            seconds,
            gross_dps,
            regen,
            tank_required_hp,
            skill_pressure,
            healing_required: 0.0,
        };
    }

    if seconds > max_fight_seconds {
        push_reason(&mut reasons, "raid_fight_too_long");
        unchecked.extend_from_slice(&["healing", "supplies"]);
        return PreSupplyOut {
            early_return: true,
            reasons,
            unchecked,
            include_seconds: true,
            seconds,
            gross_dps,
            regen,
            tank_required_hp,
            skill_pressure,
            healing_required: 0.0,
        };
    }

    let healing_required = (js_max(boss_incoming, skill_pressure) * seconds
        + add_incoming * add_seconds * js_max((seconds / 300.0).ceil(), 1.0))
        * 1.25;

    PreSupplyOut {
        early_return: false,
        reasons,
        unchecked,
        include_seconds: true,
        seconds,
        gross_dps,
        regen,
        tank_required_hp,
        skill_pressure,
        healing_required,
    }
}

pub fn assess_shot_plans(
    seconds: f64,
    reserve: f64,
    fund_supplies: bool,
    shot_plans_in: &[ShotPlanIn],
) -> (Vec<ShotPlanOut>, bool) {
    let mut shot_plans = Vec::with_capacity(shot_plans_in.len());
    for sp in shot_plans_in {
        let required = (sp.reserve_rate * seconds * sp.per_action * reserve).ceil();
        shot_plans.push(ShotPlanOut {
            id: sp.id,
            self_id: sp.self_id,
            stock: sp.stock,
            required,
            per_action: sp.per_action,
        });
    }
    let shot_reserve_failed = shot_plans
        .iter()
        .any(|s| s.per_action == 0.0 || s.per_action.is_nan() || (!fund_supplies && s.stock < s.required));
    (shot_plans, shot_reserve_failed)
}

#[derive(Debug, Clone, Copy)]
pub struct SupplyVerdictIn {
    pub available: f64,
    pub missing: f64,
    pub cash: f64,
    pub reserve_cost_or_cost: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssessFinalizeOut {
    pub ready: bool,
    pub reason: String,
    pub reasons: Vec<String>,
}

pub fn assess_finalize(
    prior_reasons: &[String],
    healing: f64,
    healing_required: f64,
    supplies: Option<&[SupplyVerdictIn]>,
) -> AssessFinalizeOut {
    let mut reasons: Vec<String> = Vec::new();
    let mut push = |r: &str| {
        if !reasons.iter().any(|x| x == r) {
            reasons.push(r.to_string());
        }
    };
    for r in prior_reasons {
        push(r);
    }
    if healing < healing_required {
        push("raid_healing_mana");
    }
    if let Some(rows) = supplies {
        if rows.iter().any(|s| s.available < s.missing) {
            push("raid_supplies_unavailable");
        }
        if rows.iter().any(|s| {
            s.missing > 0.0 && s.available >= s.missing && s.cash < s.reserve_cost_or_cost
        }) {
            push("raid_consumables_funds");
        }
    }
    let ready = reasons.is_empty();
    let reason = reasons
        .first()
        .cloned()
        .unwrap_or_else(|| "raid_ready".to_string());
    AssessFinalizeOut {
        ready,
        reason,
        reasons,
    }
}

// ---------------------------------------------------------------------------
// Opportunistic Raid Policy
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaidRole {
    Tank,
    Healer,
    Damage,
}

impl RaidRole {
    pub fn as_str(self) -> &'static str {
        match self {
            RaidRole::Tank => "tank",
            RaidRole::Healer => "healer",
            RaidRole::Damage => "damage",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "tank" => Some(RaidRole::Tank),
            "healer" => Some(RaidRole::Healer),
            "damage" => Some(RaidRole::Damage),
            _ => None,
        }
    }
}

/// Ordinary recruitment leaves one level for incidental XP during the
/// trip. The C4 grand boss encounters have no raid curse caster flag.
#[inline]
pub fn level_ceiling(boss_level: i32, grand: bool, recruiting: bool) -> i32 {
    if grand {
        78
    } else {
        boss_level.saturating_add(if recruiting { 7 } else { 8 })
    }
}

#[inline]
pub fn level_allowed(level: f64, boss_level: f64, max_allowed_level: f64) -> bool {
    let min_level = js_max(20.0, boss_level - 2.0);
    level >= min_level && level <= max_allowed_level
}

#[inline]
pub fn is_criminal(has_pk_profile: bool, strategy: &str, karma: f64, pk: f64) -> bool {
    has_pk_profile || strategy == "pk" || strategy == "pk_hunting" || karma > 0.0 || pk > 0.0
}

#[inline]
pub fn raid_role(
    is_music_fighter: bool,
    inferred_role: &str,
    has_healing_skill: bool,
) -> Option<RaidRole> {
    if is_music_fighter {
        Some(RaidRole::Damage)
    } else if inferred_role == "tank" {
        Some(RaidRole::Tank)
    } else if (inferred_role == "healer" || inferred_role == "buffer") && has_healing_skill {
        Some(RaidRole::Healer)
    } else if matches!(
        inferred_role,
        "dps" | "spoiler" | "crafter" | "archer" | "dagger"
    ) {
        Some(RaidRole::Damage)
    } else {
        None
    }
}

#[inline]
pub fn candidate_power(
    is_damage: bool,
    effective_level: f64,
    state_level: f64,
    p_atk: f64,
    cycle: f64,
) -> f64 {
    if !is_damage {
        if !effective_level.is_nan() && effective_level != 0.0 {
            effective_level
        } else {
            state_level
        }
    } else {
        let atk = if p_atk.is_nan() { 0.0 } else { p_atk };
        atk * (1000.0 / cycle) * (1.0 + state_level / 100.0)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AvailableIn<'a> {
    pub has_account_name: bool,
    pub phase: &'a str,
    pub level: f64,
    pub class_id: i32,
    pub activity: &'a str,
    pub has_party: bool,
    pub hp: f64,
    pub has_siege: bool,
    pub has_held: bool,
    pub held_matches_prep: bool,
    pub criminal: bool,
    pub has_blocker: bool,
    pub strategy: &'a str,
    pub party_request_priority: &'a str,
    pub wait_until: f64,
    pub timestamp: f64,
}

pub fn is_available(input: &AvailableIn<'_>) -> bool {
    input.has_account_name
        && input.phase == "cold"
        && input.level >= 20.0
        && !BASE_CLASSES.contains(&input.class_id)
        && matches!(input.activity, "hunting" | "resting" | "party_wait")
        && !input.has_party
        && input.hp > 0.0
        && !input.has_siege
        && (!input.has_held || input.held_matches_prep)
        && !input.criminal
        && !input.has_blocker
        && input.strategy != "market"
        && input.party_request_priority != "required"
        && !(input.wait_until > input.timestamp)
}

#[inline]
pub fn compat_ok(
    ready: bool,
    disposition: &str,
    diplomatic_enemy: bool,
    clan_diplomatic_enemy: bool,
    hostility: f64,
) -> bool {
    let host = if hostility.is_nan() { 0.0 } else { hostility };
    ready && disposition != "hostile" && !diplomatic_enemy && !clan_diplomatic_enemy && host < 10.0
}

#[derive(Debug, Clone, Copy)]
pub struct RaidMemberMeta {
    pub id: f64,
    pub level: f64,
    pub role: Option<RaidRole>,
    pub has_aggression: bool,
    pub clan_id: f64,
    /// 4-bit buff mask:
    /// - bit 0 (1): party might
    /// - bit 1 (2): party shield
    /// - bit 2 (4): clan/ally might
    /// - bit 3 (8): clan/ally shield
    pub buff_mask4: u8,
}

#[inline]
fn party_mask(mask4: u8) -> u8 {
    mask4 & 3
}

#[inline]
fn any_mask(mask4: u8) -> u8 {
    (mask4 & 3) | ((mask4 >> 2) & 3)
}

pub fn has_raid_buffs(members: &[RaidMemberMeta]) -> bool {
    let n = members.len();
    if n == 0 {
        return true;
    }
    if n <= 64 {
        let all: u64 = if n == 64 { u64::MAX } else { (1u64 << n) - 1 };
        let mut might = 0u64;
        let mut shield = 0u64;
        for (i, source) in members.iter().enumerate() {
            let m4 = source.buff_mask4;
            if m4 == 0 {
                continue;
            }
            if (m4 & 1) != 0 {
                might |= all;
            }
            if (m4 & 2) != 0 {
                shield |= all;
            }
            if (m4 & 12) != 0 {
                let mut clan_recipients = 1u64 << i;
                if source.clan_id > 0.0 {
                    for (j, other) in members.iter().enumerate() {
                        if source.clan_id == other.clan_id {
                            clan_recipients |= 1u64 << j;
                        }
                    }
                }
                if (m4 & 4) != 0 {
                    might |= clan_recipients;
                }
                if (m4 & 8) != 0 {
                    shield |= clan_recipients;
                }
            }
            if might == all && shield == all {
                return true;
            }
        }
        return false;
    }
    // Fallback for >64 members.
    let mut might = vec![false; n];
    let mut shield = vec![false; n];
    for (i, source) in members.iter().enumerate() {
        let m4 = source.buff_mask4;
        if (m4 & 1) != 0 {
            might.fill(true);
        }
        if (m4 & 2) != 0 {
            shield.fill(true);
        }
        if (m4 & 12) != 0 {
            for j in 0..n {
                if j == i || (source.clan_id > 0.0 && source.clan_id == members[j].clan_id) {
                    if (m4 & 4) != 0 {
                        might[j] = true;
                    }
                    if (m4 & 8) != 0 {
                        shield[j] = true;
                    }
                }
            }
        }
        if might.iter().all(|&b| b) && shield.iter().all(|&b| b) {
            return true;
        }
    }
    false
}

pub fn has_universal_raid_buffs(members: &[RaidMemberMeta]) -> bool {
    let mut mask = 0u8;
    for m in members {
        mask |= party_mask(m.buff_mask4);
        if mask == 3 {
            return true;
        }
    }
    false
}

#[inline]
fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

pub fn shortlist_healers(
    pool: &[RaidMemberMeta],
    kept: &[RaidMemberMeta],
    limit: usize,
) -> Vec<usize> {
    if limit == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(limit.min(pool.len()));
    let mut seen_ids = HashSet::new();
    let push = |idx: usize, id_val: f64, out: &mut Vec<usize>, seen: &mut HashSet<u64>| {
        if seen.insert(f64_key(id_val)) {
            out.push(idx);
        }
    };
    if !has_universal_raid_buffs(kept) {
        for party_only in [true, false] {
            let mut both_count = 0usize;
            let mut might_count = 0usize;
            let mut shield_count = 0usize;
            for (idx, h) in pool.iter().enumerate() {
                let mask = if party_only {
                    party_mask(h.buff_mask4)
                } else {
                    any_mask(h.buff_mask4)
                };
                if mask == 3 && both_count < 4 {
                    push(idx, h.id, &mut out, &mut seen_ids);
                    both_count += 1;
                } else if (mask & 1) != 0 && might_count < 3 {
                    push(idx, h.id, &mut out, &mut seen_ids);
                    might_count += 1;
                } else if (mask & 2) != 0 && shield_count < 3 {
                    push(idx, h.id, &mut out, &mut seen_ids);
                    shield_count += 1;
                }
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    for (idx, h) in pool.iter().enumerate() {
        if out.len() >= limit {
            break;
        }
        push(idx, h.id, &mut out, &mut seen_ids);
    }
    out
}

pub fn valid_reward_member_indexes(levels: &[f64]) -> Vec<usize> {
    if levels.len() < 2 {
        return (0..levels.len()).collect();
    }
    let norm = |lvl: f64| -> f64 {
        let v = if lvl.is_nan() || lvl == 0.0 { 1.0 } else { lvl };
        v.max(1.0)
    };
    let squared_sum: f64 = levels.iter().map(|&l| norm(l).powi(2)).sum();
    let party_bonus = |count: usize| -> f64 {
        let idx = count.saturating_sub(1).min(PARTY_EXP_SP_BONUS.len() - 1);
        PARTY_EXP_SP_BONUS[idx]
    };
    let prev_bonus = party_bonus(levels.len() - 1);
    let curr_bonus = party_bonus(levels.len());
    let cutoff = squared_sum * (1.0 - (1.0 / (1.0 + curr_bonus - prev_bonus)));
    levels
        .iter()
        .enumerate()
        .filter(|&(_, &lvl)| norm(lvl).powi(2) >= cutoff)
        .map(|(idx, _)| idx)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompositionOut {
    pub ready: bool,
    pub tanks: u32,
    pub healers: u32,
    pub damage: u32,
    pub reason: &'static str,
}

pub fn composition(members: &[RaidMemberMeta]) -> CompositionOut {
    let mut tanks = 0u32;
    let mut healers = 0u32;
    let mut damage = 0u32;
    let mut aggression = false;
    let mut unique_ids = HashSet::with_capacity(members.len());
    let mut levels = Vec::with_capacity(members.len());
    for m in members {
        unique_ids.insert(f64_key(m.id));
        levels.push(m.level);
        match m.role {
            Some(RaidRole::Tank) => {
                tanks += 1;
                if m.has_aggression {
                    aggression = true;
                }
            }
            Some(RaidRole::Healer) => healers += 1,
            Some(RaidRole::Damage) => damage += 1,
            None => {}
        }
    }
    let ready = members.len() == 9
        && unique_ids.len() == 9
        && tanks == 1
        && healers == 2
        && damage == 6
        && aggression
        && valid_reward_member_indexes(&levels).len() == 9
        && has_raid_buffs(members);
    CompositionOut {
        ready,
        tanks,
        healers,
        damage,
        reason: if ready {
            "raid_ready"
        } else {
            "raid_roles_or_learned_skills_missing"
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolSource {
    Kept,
    Tank,
    Healer,
    Damage,
}

#[derive(Debug, Clone, Copy)]
struct IndexedMember {
    source: PoolSource,
    orig_idx: usize,
    meta: RaidMemberMeta,
}

fn dedupe_candidates(
    list: &[RaidMemberMeta],
    source: PoolSource,
    exclude_ids: &HashSet<u64>,
    limit: usize,
) -> Vec<IndexedMember> {
    let mut out = Vec::new();
    let mut seen = exclude_ids.clone();
    for (idx, &m) in list.iter().enumerate() {
        if out.len() >= limit {
            break;
        }
        if seen.insert(f64_key(m.id)) {
            out.push(IndexedMember {
                source,
                orig_idx: idx,
                meta: m,
            });
        }
    }
    out
}

fn format_id_for_key(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        format!("{}", v as i64)
    } else if v.is_nan() {
        "NaN".to_string()
    } else {
        format!("{v}")
    }
}

pub fn sorted_id_key(members: &[RaidMemberMeta]) -> String {
    let mut ids: Vec<f64> = members.iter().map(|m| m.id).collect();
    ids.sort_by(|&a, &b| f64_cmp_asc(a, b));
    let mut out = String::new();
    for (i, id) in ids.into_iter().enumerate() {
        if i > 0 {
            out.push(':');
        }
        out.push_str(&format_id_for_key(id));
    }
    out
}

fn slice_metas(items: &[IndexedMember]) -> Vec<RaidMemberMeta> {
    items.iter().map(|x| x.meta).collect()
}

pub fn select_replacements(
    kept: &[RaidMemberMeta],
    tanks: &[RaidMemberMeta],
    healers: &[RaidMemberMeta],
    damage: &[RaidMemberMeta],
    exclude_keys: &[String],
) -> Option<Vec<(PoolSource, usize)>> {
    let exclude_set: HashSet<&str> = exclude_keys.iter().map(String::as_str).collect();
    let mut base_tanks = Vec::new();
    let mut base_healers = Vec::new();
    let mut base_damage = Vec::new();
    let mut base_ids = HashSet::new();
    let mut base_min = f64::INFINITY;
    let mut base_max = f64::NEG_INFINITY;

    for (idx, &m) in kept.iter().enumerate() {
        let key = f64_key(m.id);
        if base_ids.contains(&key) {
            continue;
        }
        let item = IndexedMember {
            source: PoolSource::Kept,
            orig_idx: idx,
            meta: m,
        };
        match m.role {
            Some(RaidRole::Tank) if base_tanks.is_empty() && m.has_aggression => {
                base_tanks.push(item);
            }
            Some(RaidRole::Healer) if base_healers.len() < 2 => {
                base_healers.push(item);
            }
            Some(RaidRole::Damage) if base_damage.len() < 6 => {
                base_damage.push(item);
            }
            _ => continue,
        }
        base_ids.insert(key);
        base_min = if base_min.is_infinite() { m.level } else { js_min(base_min, m.level) };
        base_max = if base_max.is_infinite() { m.level } else { js_max(base_max, m.level) };
    }

    if !base_ids.is_empty() && !(base_max - base_min <= 7.0) {
        return None;
    }
    let need_tank = 1usize.saturating_sub(base_tanks.len());
    let need_healers = 2usize.saturating_sub(base_healers.len());
    let need_damage = 6usize.saturating_sub(base_damage.len());
    if need_tank + need_healers + need_damage == 0 {
        return None;
    }

    let mut base_members_meta = Vec::with_capacity(base_tanks.len() + base_healers.len() + base_damage.len());
    for x in base_tanks.iter().chain(base_healers.iter()).chain(base_damage.iter()) {
        base_members_meta.push(x.meta);
    }

    let tank_choices: Vec<Option<IndexedMember>> = if need_tank > 0 {
        dedupe_candidates(tanks, PoolSource::Tank, &base_ids, 6)
            .into_iter()
            .map(Some)
            .collect()
    } else {
        vec![None]
    };

    let healer_pool: Vec<IndexedMember> = if need_healers > 0 {
        let filtered: Vec<(usize, RaidMemberMeta)> = healers
            .iter()
            .enumerate()
            .filter(|(_, m)| !base_ids.contains(&f64_key(m.id)))
            .map(|(i, &m)| (i, m))
            .collect();
        let metas: Vec<RaidMemberMeta> = filtered.iter().map(|(_, m)| *m).collect();
        shortlist_healers(&metas, &base_members_meta, need_healers + 8)
            .into_iter()
            .map(|pos| {
                let (orig_idx, meta) = filtered[pos];
                IndexedMember {
                    source: PoolSource::Healer,
                    orig_idx,
                    meta,
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    let damage_pool: Vec<IndexedMember> = if need_damage > 0 {
        dedupe_candidates(damage, PoolSource::Damage, &base_ids, need_damage + 12)
    } else {
        Vec::new()
    };

    let pick_damage_from = |list: &[IndexedMember], h_min: f64, h_max: f64| -> Option<Vec<IndexedMember>> {
        if need_damage == 0 {
            return Some(Vec::new());
        }
        if list.len() < need_damage {
            return None;
        }
        for start_idx in 0..=(list.len() - need_damage) {
            let mut picked = Vec::with_capacity(need_damage);
            let mut d_min = h_min;
            let mut d_max = h_max;
            for &d in &list[start_idx..] {
                if picked.len() >= need_damage {
                    break;
                }
                let lo = js_min(d_min, d.meta.level);
                let hi = js_max(d_max, d.meta.level);
                if !(hi - lo <= 7.0) {
                    continue;
                }
                picked.push(d);
                d_min = lo;
                d_max = hi;
            }
            if picked.len() == need_damage {
                return Some(picked);
            }
        }
        None
    };

    for picked_tank in &tank_choices {
        let tank = match picked_tank {
            Some(t) => *t,
            None => match base_tanks.first() {
                Some(&t) => t,
                None => continue,
            },
        };
        if !tank.meta.has_aggression {
            continue;
        }
        let tank_key = f64_key(tank.meta.id);
        if picked_tank.is_some() && base_ids.contains(&tank_key) {
            continue;
        }
        let t_min = if base_ids.is_empty() {
            tank.meta.level
        } else {
            js_min(base_min, tank.meta.level)
        };
        let t_max = if base_ids.is_empty() {
            tank.meta.level
        } else {
            js_max(base_max, tank.meta.level)
        };
        if !(t_max - t_min <= 7.0) {
            continue;
        }

        let mut healer_combos: Vec<Vec<IndexedMember>> = Vec::new();
        if need_healers == 0 {
            healer_combos.push(Vec::new());
        } else if need_healers == 1 {
            for &h in &healer_pool {
                let hk = f64_key(h.meta.id);
                if base_ids.contains(&hk) || hk == tank_key {
                    continue;
                }
                if js_max(t_max, h.meta.level) - js_min(t_min, h.meta.level) <= 7.0 {
                    healer_combos.push(vec![h]);
                }
            }
        } else {
            for i in 0..healer_pool.len() {
                let a = healer_pool[i];
                let ak = f64_key(a.meta.id);
                if base_ids.contains(&ak) || ak == tank_key {
                    continue;
                }
                for &b in &healer_pool[(i + 1)..] {
                    let bk = f64_key(b.meta.id);
                    if base_ids.contains(&bk) || bk == tank_key || ak == bk {
                        continue;
                    }
                    let lo = js_min(js_min(t_min, a.meta.level), b.meta.level);
                    let hi = js_max(js_max(t_max, a.meta.level), b.meta.level);
                    if hi - lo <= 7.0 {
                        healer_combos.push(vec![a, b]);
                    }
                }
            }
        }

        for add_healers in healer_combos {
            let mut chosen_healers = Vec::with_capacity(2);
            chosen_healers.extend_from_slice(&base_healers);
            chosen_healers.extend_from_slice(&add_healers);
            if chosen_healers.len() != 2 {
                continue;
            }
            let mut h_min = t_min;
            let mut h_max = t_max;
            for h in &add_healers {
                h_min = js_min(h_min, h.meta.level);
                h_max = js_max(h_max, h.meta.level);
            }
            let mut used = base_ids.clone();
            used.insert(tank_key);
            for h in &add_healers {
                used.insert(f64_key(h.meta.id));
            }
            let eligible_damage: Vec<IndexedMember> = damage_pool
                .iter()
                .copied()
                .filter(|d| {
                    !used.contains(&f64_key(d.meta.id))
                        && js_max(h_max, d.meta.level) - js_min(h_min, d.meta.level) <= 7.0
                })
                .collect();
            if eligible_damage.len() < need_damage {
                continue;
            }
            let Some(mut first_damage) = pick_damage_from(&eligible_damage, h_min, h_max) else {
                continue;
            };
            let assemble = |fd: &[IndexedMember]| -> Vec<IndexedMember> {
                let mut v = Vec::with_capacity(9);
                v.push(tank);
                v.extend_from_slice(&chosen_healers);
                v.extend_from_slice(&base_damage);
                v.extend_from_slice(fd);
                v
            };
            let mut assembled = assemble(&first_damage);
            if !composition(&slice_metas(&assembled)).ready && need_damage > 0 {
                let mut clan_ids: Vec<f64> = Vec::new();
                for m in std::iter::once(&tank).chain(chosen_healers.iter()) {
                    let cid = m.meta.clan_id;
                    if cid > 0.0 && !clan_ids.contains(&cid) {
                        clan_ids.push(cid);
                    }
                }
                for cid in clan_ids {
                    let same_clan: Vec<IndexedMember> = eligible_damage
                        .iter()
                        .copied()
                        .filter(|d| d.meta.clan_id == cid)
                        .collect();
                    if same_clan.len() < need_damage {
                        continue;
                    }
                    let Some(clan_picked) = pick_damage_from(&same_clan, h_min, h_max) else {
                        continue;
                    };
                    let candidate = assemble(&clan_picked);
                    if composition(&slice_metas(&candidate)).ready {
                        first_damage = clan_picked;
                        assembled = candidate;
                        break;
                    }
                }
            }
            if !composition(&slice_metas(&assembled)).ready {
                continue;
            }
            let assembled_key = sorted_id_key(&slice_metas(&assembled));
            if exclude_set.contains(assembled_key.as_str()) {
                let mut swapped: Option<Vec<IndexedMember>> = None;
                if need_damage > 0 && eligible_damage.len() > need_damage {
                    let prefix = &first_damage[..(first_damage.len() - 1)];
                    let prefix_keys: HashSet<u64> = prefix.iter().map(|d| f64_key(d.meta.id)).collect();
                    let last_key = f64_key(first_damage[first_damage.len() - 1].meta.id);
                    let mut p_min = h_min;
                    let mut p_max = h_max;
                    for d in prefix {
                        p_min = js_min(p_min, d.meta.level);
                        p_max = js_max(p_max, d.meta.level);
                    }
                    for &alt in &eligible_damage {
                        let ak = f64_key(alt.meta.id);
                        if prefix_keys.contains(&ak) || ak == last_key {
                            continue;
                        }
                        if !(js_max(p_max, alt.meta.level) - js_min(p_min, alt.meta.level) <= 7.0) {
                            continue;
                        }
                        let mut fd_swap = Vec::with_capacity(prefix.len() + 1);
                        fd_swap.extend_from_slice(prefix);
                        fd_swap.push(alt);
                        let candidate = assemble(&fd_swap);
                        let metas = slice_metas(&candidate);
                        if composition(&metas).ready
                            && !exclude_set.contains(sorted_id_key(&metas).as_str())
                        {
                            swapped = Some(candidate);
                            break;
                        }
                    }
                }
                match swapped {
                    Some(s) => assembled = s,
                    None => continue,
                }
            }
            return Some(assembled.into_iter().map(|x| (x.source, x.orig_idx)).collect());
        }
    }
    None
}

pub fn repair_deferred_roster(
    members: &[Option<RaidMemberMeta>],
    healers: &[RaidMemberMeta],
    damage: &[RaidMemberMeta],
    exclude_keys: &[String],
) -> Option<Vec<(PoolSource, usize)>> {
    let first = match members.first().and_then(|o| *o) {
        Some(m) if m.role == Some(RaidRole::Tank) && m.has_aggression => m,
        _ => return None,
    };
    let mut kept = vec![first];
    let mut kept_orig_indices = vec![0usize];
    let mut kept_ids = HashSet::new();
    kept_ids.insert(f64_key(first.id));
    let mut kept_healers = 0usize;
    let mut kept_damage = 0usize;
    let mut min_lvl = first.level;
    let mut max_lvl = first.level;

    for (orig_idx, opt) in members.iter().enumerate().skip(1) {
        let Some(s) = opt else { continue };
        let sk = f64_key(s.id);
        if kept_ids.contains(&sk) {
            continue;
        }
        match s.role {
            Some(RaidRole::Healer) => {
                if kept_healers >= 2 {
                    continue;
                }
            }
            Some(RaidRole::Damage) => {
                if kept_damage >= 6 {
                    continue;
                }
            }
            _ => continue,
        }
        let lo = js_min(min_lvl, s.level);
        let hi = js_max(max_lvl, s.level);
        if !(hi - lo <= 7.0) {
            continue;
        }
        kept.push(*s);
        kept_orig_indices.push(orig_idx);
        kept_ids.insert(sk);
        min_lvl = lo;
        max_lvl = hi;
        if s.role == Some(RaidRole::Healer) {
            kept_healers += 1;
        } else {
            kept_damage += 1;
        }
    }

    let needs_buffs = !has_universal_raid_buffs(&kept);
    let mut nearby_healers = Vec::new();
    let mut nearby_healer_indices = Vec::new();
    let mut both_count = 0usize;
    let mut might_count = 0usize;
    let mut shield_count = 0usize;
    for (idx, &h) in healers.iter().enumerate() {
        if !kept_ids.contains(&f64_key(h.id))
            && js_max(max_lvl, h.level) - js_min(min_lvl, h.level) <= 7.0
        {
            let mask = if needs_buffs {
                party_mask(h.buff_mask4)
            } else {
                0
            };
            let want_buff = needs_buffs
                && ((mask == 3 && both_count < 4)
                    || ((mask & 1) != 0 && might_count < 3)
                    || ((mask & 2) != 0 && shield_count < 3));
            if nearby_healers.len() < 10 || want_buff {
                nearby_healers.push(h);
                nearby_healer_indices.push(idx);
                if mask == 3 {
                    both_count += 1;
                    might_count += 1;
                    shield_count += 1;
                } else {
                    if (mask & 1) != 0 {
                        might_count += 1;
                    }
                    if (mask & 2) != 0 {
                        shield_count += 1;
                    }
                }
            }
        }
        if nearby_healers.len() >= 10
            && (!needs_buffs || (both_count >= 4 && might_count >= 3 && shield_count >= 3))
        {
            break;
        }
    }

    let mut nearby_damage = Vec::new();
    let mut nearby_damage_indices = Vec::new();
    for (idx, &d) in damage.iter().enumerate() {
        if !kept_ids.contains(&f64_key(d.id))
            && js_max(max_lvl, d.level) - js_min(min_lvl, d.level) <= 7.0
        {
            nearby_damage.push(d);
            nearby_damage_indices.push(idx);
        }
        if nearby_damage.len() >= 18 {
            break;
        }
    }

    let picked = select_replacements(&kept, &[], &nearby_healers, &nearby_damage, exclude_keys)?;
    Some(
        picked
            .into_iter()
            .map(|(src, pos)| match src {
                PoolSource::Kept => (PoolSource::Kept, kept_orig_indices[pos]),
                PoolSource::Tank => (PoolSource::Tank, pos),
                PoolSource::Healer => (PoolSource::Healer, nearby_healer_indices[pos]),
                PoolSource::Damage => (PoolSource::Damage, nearby_damage_indices[pos]),
            })
            .collect(),
    )
}

pub fn level_shortlist(levels: &[f64], limit: usize) -> Vec<usize> {
    if limit == 0 || levels.is_empty() {
        return Vec::new();
    }
    let mut cohort_idx: HashMap<Option<i64>, usize> = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (idx, &lvl) in levels.iter().enumerate() {
        let key = if lvl.is_finite() {
            Some((lvl / 3.0).floor() as i64)
        } else {
            None
        };
        if let Some(&g) = cohort_idx.get(&key) {
            groups[g].push(idx);
        } else {
            let g = groups.len();
            cohort_idx.insert(key, g);
            groups.push(vec![idx]);
        }
    }
    let mut selected = Vec::with_capacity(limit.min(levels.len()));
    let mut rank = 0usize;
    while selected.len() < limit {
        let mut added = false;
        for group in &groups {
            if let Some(&idx) = group.get(rank) {
                selected.push(idx);
                added = true;
                if selected.len() == limit {
                    break;
                }
            }
        }
        if !added {
            break;
        }
        rank += 1;
    }
    selected
}

pub fn rank_indices_desc_score_asc_id(ids: &[f64], scores: &[f64]) -> Vec<usize> {
    let n = ids.len().min(scores.len());
    let mut indices: Vec<usize> = (0..n).collect();
    indices.sort_by(|&a, &b| {
        f64_cmp_desc(scores[a], scores[b]).then_with(|| f64_cmp_asc(ids[a], ids[b]))
    });
    indices
}

#[derive(Debug, Clone, Copy)]
pub struct PullAdmissionMemberIn {
    pub meta: RaidMemberMeta,
    pub is_criminal: bool,
    pub level_allowed: bool,
    pub kit_matches: bool,
    pub shot_matches_and_stocked: bool,
}

pub fn pull_admission(members: &[PullAdmissionMemberIn]) -> Option<&'static str> {
    let metas: Vec<RaidMemberMeta> = members.iter().map(|m| m.meta).collect();
    if !composition(&metas).ready || members.iter().any(|m| m.is_criminal) {
        return Some("raid_composition_or_pk");
    }
    if members.iter().any(|m| !m.level_allowed) {
        return Some("raid_level");
    }
    if members.iter().any(|m| !m.kit_matches) {
        return Some("raid_equipment_changed");
    }
    if members
        .iter()
        .any(|m| m.meta.role != Some(RaidRole::Healer) && !m.shot_matches_and_stocked)
    {
        return Some("raid_shot_reserve");
    }
    None
}

// ---------------------------------------------------------------------------
// Comprehensive Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: f64, level: f64, role: RaidRole, clan_id: f64, buff_mask4: u8) -> RaidMemberMeta {
        RaidMemberMeta {
            id,
            level,
            role: Some(role),
            has_aggression: role == RaidRole::Tank,
            clan_id,
            buff_mask4,
        }
    }

    #[test]
    fn supply_expiry_and_siege_wait() {
        assert!(!active_expiry(false, 200.0, 100.0));
        assert!(!active_expiry(true, f64::NAN, 100.0));
        assert!(!active_expiry(true, f64::INFINITY, 100.0));
        assert!(!active_expiry(true, 100.0, 100.0));
        assert!(!active_expiry(true, 200.0, f64::NAN));
        assert!(active_expiry(true, 200.0, 100.0));

        // Clan-owned held requires matching clan (not NaN==NaN), goal, gen, member.
        assert!(!held_active(true, true, f64::NAN, f64::NAN, true, true, true, 200.0, 100.0));
        assert!(!held_active(true, true, 7.0, 8.0, true, true, true, 200.0, 100.0));
        assert!(held_active(true, true, 7.0, 7.0, true, true, true, 200.0, 100.0));

        assert_eq!(wait_for_siege_next_resolve(500.0, "traveling", 100.0), None);
        assert_eq!(wait_for_siege_next_resolve(500.0, "dead", 100.0), None);
        assert_eq!(wait_for_siege_next_resolve(500.0, "hunting", f64::NAN), None);
        assert_eq!(wait_for_siege_next_resolve(500.0, "hunting", 0.0), None);
        assert_eq!(wait_for_siege_next_resolve(500.0, "hunting", 10.0), Some(500.0));
    }

    #[test]
    fn supply_quote_budget_adversarial_matrix() {
        let edges = [
            f64::NAN,
            0.0,
            -1.0,
            10.0,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        for &cost in &edges {
            for &npc_price in &edges {
                for &trip in &edges {
                    for &amount in &edges {
                        let out = quote_budget(&QuoteBudgetIn {
                            has_purchase: true,
                            npc: 1.0,
                            npc_price,
                            line_prices: &[npc_price],
                            cost,
                            has_cost: !cost.is_nan(),
                            landed: f64::NAN,
                            has_landed: false,
                            trip_field: trip,
                            has_trip_field: true,
                            amount,
                            arg_trip: Some(trip),
                        });
                        assert!(out.price_cap.is_finite() && out.price_cap >= 0.0);
                        assert!(!out.cash_needed.is_nan() && out.cash_needed >= 0.0);
                    }
                }
            }
        }
        // Unreachable town via landed = Infinity when trip is NaN
        let out = quote_budget(&QuoteBudgetIn {
            has_purchase: true,
            npc: 0.0,
            npc_price: 10.0,
            line_prices: &[10.0],
            cost: 1000.0,
            has_cost: true,
            landed: f64::INFINITY,
            has_landed: true,
            trip_field: f64::NAN,
            has_trip_field: true,
            amount: 50.0,
            arg_trip: None,
        });
        assert_eq!(out.price_cap, 10.0);
        assert_eq!(out.cash_needed, f64::INFINITY);
    }

    #[test]
    fn supply_plan_and_purchase_budget() {
        let inf_row = supply_plan_row(f64::INFINITY, 25.0, 0.0);
        assert_eq!(inf_row.target, f64::INFINITY);
        assert_eq!(inf_row.missing, f64::INFINITY);
        assert!(!inf_row.needs_quote);

        let nan_row = supply_plan_row(f64::NAN, f64::NAN, 0.0);
        assert_eq!(nan_row.target, 0.0);
        assert_eq!(nan_row.missing, 0.0);
        assert!(!nan_row.needs_quote);

        assert_eq!(
            purchase_budget(true, true, 100.0, 20.0, 15.0, 5000.0, 0.0, 1000.0),
            1200.0
        );
        assert_eq!(
            purchase_budget(true, true, 100.0, f64::INFINITY, 15.0, 5000.0, 0.0, 0.0),
            0.0
        );
        assert_eq!(
            purchase_budget(true, true, f64::INFINITY, 20.0, 15.0, 5000.0, 0.0, 0.0),
            0.0
        );
    }

    #[test]
    fn assess_attack_and_damage_estimate() {
        let atk = attack(&AttackIn {
            cycle: 500.0,
            p_accur: 100.0,
            target_evasion: 90.0,
            modifier: 1.0,
            p_critical: 100.0,
            crit_damage_mul: 1.5,
            crit_damage_add: 50.0,
            p_atk: 500.0,
            target_p_def: 200.0,
            charged: true,
        });
        assert!((atk.rate - 2.0).abs() < 1e-12);
        assert!(atk.dps > 0.0 && atk.dps.is_finite());

        // Ordinary boss vs Grand boss wave math
        let guards = [GuardOffenseIn {
            max_hp: 1000.0,
            count: 2.0,
            respawn_seconds: 120.0,
            has_profile: true,
            total_weighted_dps: 100.0,
        }];
        let ord = damage_estimate_eval(10_000.0, 10.0, false, 200.0, &guards);
        let gb = damage_estimate_eval(10_000.0, 10.0, true, 200.0, &guards);
        assert!(ord.complete && ord.seconds > 0.0 && ord.seconds.is_finite());
        assert!(gb.complete && gb.seconds > 0.0 && gb.seconds.is_finite());
        assert!((ord.gross_dps - 170.0).abs() < 1e-12);

        // Nonpositive net DPS -> Infinity
        let stuck = damage_estimate_eval(10_000.0, 200.0, false, 100.0, &guards);
        assert_eq!(stuck.seconds, f64::INFINITY);
        assert!(!horizon_fits(stuck.gross_dps, stuck.regen, stuck.seconds, 720.0));
        assert!(!horizon_fits(f64::NAN, 10.0, 50.0, 720.0));
    }

    #[test]
    fn assess_tank_armor_and_pre_supply() {
        assert_eq!(
            tank_armor_missing(&[ArmorSlotIn {
                slot: 10,
                is_shield: false,
                is_chain: true
            }]),
            vec!["raid_tank_shield", "raid_tank_body"]
        );
        assert!(tank_armor_missing(&[
            ArmorSlotIn {
                slot: 8,
                is_shield: true,
                is_chain: false
            },
            ArmorSlotIn {
                slot: 15,
                is_shield: false,
                is_chain: true
            },
        ])
        .is_empty());

        let fighters = [
            FighterDefenseIn {
                p_def: 300.0,
                m_def: 200.0,
                max_hp: 2000.0,
                is_core: true,
                is_tank: true,
            },
            FighterDefenseIn {
                p_def: 150.0,
                m_def: 150.0,
                max_hp: 1000.0,
                is_core: true,
                is_tank: false,
            },
        ];
        let pre = assess_pre_supply(
            200.0,
            10.0,
            120.0,
            20.0,
            720.0,
            500.0,
            400.0,
            100.0,
            20.0,
            &fighters,
            &[BossSkillIn {
                is_spell: true,
                power: 100.0,
                reuse_ms: 5000.0,
                hit_time_ms: 1500.0,
                is_area: true,
            }],
        );
        assert!(!pre.early_return);
        let (shot_plans, shot_reserve_failed) = assess_shot_plans(
            pre.seconds,
            1.3,
            false,
            &[
                ShotPlanIn {
                    id: 1.0,
                    self_id: Some(1463.0),
                    stock: 10.0,
                    per_action: 2.0,
                    reserve_rate: 1.0,
                },
                ShotPlanIn {
                    id: 2.0,
                    self_id: None,
                    stock: 0.0,
                    per_action: 0.0,
                    reserve_rate: 1.0,
                },
            ],
        );
        assert!(shot_reserve_failed);
        assert!(shot_plans[0].required > 10.0);
        assert_eq!(shot_plans[1].self_id, None);

        // NaN parity: js_max propagates NaN on skill reuse/hit_time and boss_incoming
        let nan_pre = assess_pre_supply(
            200.0,
            10.0,
            120.0,
            20.0,
            720.0,
            500.0,
            400.0,
            f64::NAN,
            0.0,
            &fighters,
            &[BossSkillIn {
                is_spell: false,
                power: 50.0,
                reuse_ms: f64::NAN,
                hit_time_ms: 1000.0,
                is_area: false,
            }],
        );
        assert!(!nan_pre.early_return);
        assert!(nan_pre.skill_pressure.is_nan());
        assert!(nan_pre.healing_required.is_nan());
    }

    #[test]
    fn policy_composition_buffs_and_replacements() {
        // Party with 1 tank, 2 healers (one provides party might+shield), 6 DDs
        let mut party = vec![
            m(1.0, 28.0, RaidRole::Tank, 0.0, 0),
            m(2.0, 28.0, RaidRole::Healer, 0.0, 3),
            m(3.0, 28.0, RaidRole::Healer, 0.0, 0),
        ];
        for i in 4..=9 {
            party.push(m(f64::from(i), 28.0, RaidRole::Damage, 0.0, 0));
        }
        assert!(composition(&party).ready);

        // Clan-only aura without matching clan DDs fails
        party[1].buff_mask4 = 12; // clan might + clan shield
        assert!(!composition(&party).ready);

        // Two clanless bots cannot supply clan-only buffs to each other; same clan succeeds
        for member in &mut party {
            member.clan_id = 77.0;
        }
        assert!(composition(&party).ready);

        // select_replacements prefers same-clan DDs when clan-only aura is active
        let kept = vec![party[0], party[1], party[2]];
        let mut mixed_dd = Vec::new();
        for i in 10..=15 {
            mixed_dd.push(m(f64::from(i), 28.0, RaidRole::Damage, 0.0, 0));
        }
        for i in 20..=25 {
            mixed_dd.push(m(f64::from(i), 28.0, RaidRole::Damage, 77.0, 0));
        }
        let replaced = select_replacements(&kept, &[], &[], &mixed_dd, &[]).expect("same clan should succeed");
        assert_eq!(replaced.len(), 9);
        assert!(replaced[3..].iter().all(|(src, idx)| *src == PoolSource::Damage && *idx >= 6));
    }

    #[test]
    fn policy_shortlist_and_ranking_nan_safe() {
        // 21 & 22 share cohort 7, 30 & 31 share cohort 10, 40 is cohort 13 -> round-robin yields [0, 2, 4, 1].
        let selected = level_shortlist(&[21.0, 22.0, 30.0, 31.0, 40.0], 4);
        assert_eq!(selected, vec![0, 2, 4, 1]);
        assert_eq!(level_shortlist(&[21.0, 22.0, 30.0], usize::MAX), vec![0, 2, 1]);
        assert_eq!(level_shortlist(&[21.0, 22.0], 0), Vec::<usize>::new());

        let ranked = rank_indices_desc_score_asc_id(&[3.0, 1.0, 2.0, 4.0], &[10.0, f64::NAN, 10.0, 20.0]);
        // 20.0 (idx 3), then 10.0 tie broken by id asc (idx 2 id=2 before idx 0 id=3), then NaN last (idx 1)
        assert_eq!(ranked, vec![3, 2, 0, 1]);

        // Missing core tank in assess_pre_supply fails closed instead of panicking
        let no_tank = assess_pre_supply(
            200.0, 10.0, 120.0, 20.0, 720.0, 500.0, 400.0, 100.0, 20.0,
            &[], &[],
        );
        assert!(no_tank.early_return);
        assert_eq!(no_tank.reasons, vec!["raid_profile_invalid"]);
    }
}
