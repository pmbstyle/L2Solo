//! Pure-safe Rust domain logic for Clan Raid estimation, mage/raid offense
//! forecasting, and raid roster marker/admission verification.

use std::collections::HashSet;

use crate::{f64_cmp_asc, f64_key, finite_or, is_safe_integer, js_max, js_min, js_round};

pub const PARTY_MEMBERS: usize = 9;
pub const MAX_MEMBERS: usize = 40;

pub const SUPPLY_FAILURE_REASONS: [&str; 3] = [
    "raid_shot_reserve",
    "raid_supplies_unavailable",
    "raid_consumables_funds",
];

pub const CANCEL_REASONS: [&str; 4] = [
    "raid_roster_owner_changed",
    "raid_roster_source_changed",
    "raid_roster_not_opened",
    "raid_failure_blocked",
];

// Exact JS `Math.round` is imported from `crate::js_round`.

// ---------------------------------------------------------------------------
// Raid Offense (`ClanRaidOffense`)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct OffensePlanInput {
    pub melee_damage_avg: f64,
    pub normal_attack_ms: f64,
    pub mp: f64,
    pub melee_uses_shots: bool,
    pub has_selected_spell: bool,
    pub skill_id: f64,
    pub hit_damage_avg: f64,
    pub raw_cast_ms: f64,
    pub raw_reuse: f64,
    pub static_reuse: bool,
    pub m_reuse_mul: f64,
    pub m_reuse_div: f64,
    pub cast_spd: f64,
    pub skill_reuse: f64,
    pub skill_mp: f64,
    pub item_casts: f64,
    pub spell_uses_shots: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OffensePlan {
    pub melee_dps: f64,
    pub mp: f64,
    pub has_selected: bool,
    pub uses_shots: bool,
    pub skill_id: f64,
    pub cast_ms: f64,
    pub cycle_ms: f64,
    pub cold_cycle_ms: f64,
    pub item_casts: f64,
    pub cost: f64,
    pub hit: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OffenseAttackResult {
    pub dps: f64,
    pub rate: f64,
    pub reserve_rate: Option<f64>,
    pub uses_shots: bool,
    pub magic: bool,
    pub skill_id: Option<f64>,
    pub casts: Option<f64>,
    pub cast_ms: Option<f64>,
    pub cost: Option<f64>,
}

/// Computes how many spell casts are affordable from inventory consumables (`Infinity` when none required).
pub fn offense_item_casts(
    item_id: f64,
    item_count: f64,
    self_ids: &[f64],
    amounts: &[f64],
) -> f64 {
    if !(item_id > 0.0 && item_count > 0.0) {
        return f64::INFINITY;
    }
    let id_key = f64_key(item_id);
    let mut total = 0.0;
    for (&sid, &amt) in self_ids.iter().zip(amounts.iter()) {
        if f64_key(sid) == id_key {
            let clean = finite_or(amt, 0.0);
            total += js_max(0.0, clean);
        }
    }
    (total / item_count).floor()
}

pub fn build_offense_plan(input: &OffensePlanInput) -> OffensePlan {
    let melee_dps = input.melee_damage_avg * 1000.0 / input.normal_attack_ms;
    let mp = js_max(0.0, finite_or(input.mp, 0.0));
    if !input.has_selected_spell {
        return OffensePlan {
            melee_dps,
            mp,
            has_selected: false,
            uses_shots: input.melee_uses_shots,
            skill_id: 0.0,
            cast_ms: 0.0,
            cycle_ms: 0.0,
            cold_cycle_ms: 0.0,
            item_casts: f64::INFINITY,
            cost: 0.0,
            hit: 0.0,
        };
    }
    let cast_ms = js_max(1.0, input.raw_cast_ms);
    let mut reuse = js_max(0.0, finite_or(input.raw_reuse, 0.0));
    if !input.static_reuse {
        let spd_base = if input.cast_spd.is_finite() && input.cast_spd != 0.0 {
            input.cast_spd
        } else {
            333.0
        };
        let spd = js_max(1.0, spd_base);
        reuse *= input.m_reuse_mul / input.m_reuse_div * 333.0 / spd;
    }
    let rounded_reuse = js_round(reuse);
    let cycle_ms = js_max(cast_ms, rounded_reuse);
    let raw_skill_reuse = finite_or(input.skill_reuse, 0.0);
    let cold_cycle_ms = js_max(cycle_ms, raw_skill_reuse);
    let cost = js_max(0.0, finite_or(input.skill_mp, 0.0));
    OffensePlan {
        melee_dps,
        mp,
        has_selected: true,
        uses_shots: input.spell_uses_shots,
        skill_id: input.skill_id,
        cast_ms,
        cycle_ms,
        cold_cycle_ms,
        item_casts: input.item_casts,
        cost,
        hit: input.hit_damage_avg,
    }
}

pub fn compute_offense_attack(
    plan: &OffensePlan,
    seconds: f64,
    normal_attack_ms: f64,
    cold_reuse: bool,
) -> OffenseAttackResult {
    let horizon = js_max(0.001, seconds);
    let ms = horizon * 1000.0;
    if !plan.has_selected {
        return OffenseAttackResult {
            dps: plan.melee_dps,
            rate: if plan.uses_shots {
                1000.0 / normal_attack_ms
            } else {
                0.0
            },
            reserve_rate: None,
            uses_shots: plan.uses_shots,
            magic: true,
            skill_id: None,
            casts: None,
            cast_ms: None,
            cost: None,
        };
    }
    let mp_casts = if plan.cost > 0.0 {
        (plan.mp / plan.cost).floor()
    } else {
        f64::INFINITY
    };
    let affordable = js_min(plan.item_casts, mp_casts);
    let count = |cycle: f64| -> f64 {
        if ms < plan.cast_ms {
            0.0
        } else {
            js_min(affordable, 1.0 + ((ms - plan.cast_ms) / cycle).floor())
        }
    };
    let casts = count(if cold_reuse {
        plan.cold_cycle_ms
    } else {
        plan.cycle_ms
    });
    let melee_ms = js_max(0.0, ms - casts * plan.cast_ms);
    let dps = (casts * plan.hit + melee_ms * plan.melee_dps / 1000.0) / horizon;
    let rate = if plan.uses_shots { casts / horizon } else { 0.0 };
    let reserve_rate = if plan.uses_shots {
        js_max(casts, count(plan.cycle_ms)) / horizon
    } else {
        0.0
    };
    OffenseAttackResult {
        dps,
        rate,
        reserve_rate: Some(reserve_rate),
        uses_shots: plan.uses_shots,
        magic: true,
        skill_id: Some(plan.skill_id),
        casts: Some(casts),
        cast_ms: Some(plan.cast_ms),
        cost: Some(plan.cost),
    }
}

// ---------------------------------------------------------------------------
// Raid Estimate (`ClanRaidEstimate`)
// ---------------------------------------------------------------------------

#[inline]
pub fn is_supply_failure_reason(reason: &str) -> bool {
    SUPPLY_FAILURE_REASONS.contains(&reason)
}

#[inline]
pub fn combat_role(is_music_fighter: bool, inferred_role: &str) -> &'static str {
    if is_music_fighter {
        "damage"
    } else if inferred_role == "tank" {
        "tank"
    } else if inferred_role == "healer" || inferred_role == "buffer" {
        "healer"
    } else {
        "damage"
    }
}

pub fn preparation_cache_key(
    clan_id: f64,
    member_ids: &[String],
    core_ids: Option<&[String]>,
    prune_helpers: bool,
) -> String {
    let cid = if clan_id.is_finite() && clan_id != 0.0 {
        format_js_number(clan_id)
    } else {
        "0".to_string()
    };
    let members_joined = member_ids.join(",");
    let core_joined = core_ids.map(|c| c.join(",")).unwrap_or_default();
    let prune_flag = if prune_helpers { 1 } else { 0 };
    format!("raid_preparation:{cid}:{members_joined}:{core_joined}:{prune_flag}")
}

pub fn helper_supply_cache_key(
    prep_key: &str,
    supply_horizon: f64,
    boss_self_id: Option<&str>,
) -> String {
    let horizon = format_js_number(supply_horizon);
    let boss = boss_self_id.unwrap_or("");
    format!("raid_helper_supply:{prep_key}:{horizon}:{boss}")
}

#[inline]
pub fn supply_horizon(max_fight_seconds: Option<f64>) -> f64 {
    let raw = max_fight_seconds.unwrap_or(720.0);
    let fallback = if raw.is_finite() && raw != 0.0 {
        raw
    } else {
        720.0
    };
    js_max(1.0, fallback)
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupPreparationSummary {
    pub ready: bool,
    pub at: f64,
    pub member_ids: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupPruningOutcome {
    pub kept_indices: Vec<usize>,
    pub dropped_helper_ids: Vec<f64>,
    pub max_at: f64,
    pub ready: bool,
}

pub fn plan_group_pruning(
    groups: &[GroupPreparationSummary],
    prune_helpers: bool,
    timestamp: f64,
) -> GroupPruningOutcome {
    let core_ready = groups.first().is_some_and(|g| g.ready);
    let prune = core_ready && prune_helpers;
    let mut kept_indices = Vec::new();
    let mut dropped_helper_ids = Vec::new();
    for (idx, g) in groups.iter().enumerate() {
        if !prune || idx == 0 || g.ready {
            kept_indices.push(idx);
        } else {
            dropped_helper_ids.extend_from_slice(&g.member_ids);
        }
    }
    let max_at = if kept_indices.is_empty() {
        timestamp
    } else {
        let mut acc = groups[kept_indices[0]].at;
        for &idx in &kept_indices[1..] {
            acc = js_max(acc, groups[idx].at);
        }
        acc
    };
    let ready = core_ready && (prune_helpers || groups.iter().all(|g| g.ready));
    GroupPruningOutcome {
        kept_indices,
        dropped_helper_ids,
        max_at,
        ready,
    }
}

#[inline]
pub fn helper_required_shots(max_action_rate: f64, supply_horizon: f64, per_action: f64) -> f64 {
    (max_action_rate * supply_horizon * per_action * 1.3).ceil()
}

#[derive(Clone, Debug, PartialEq)]
pub struct HelperSupplyTerm {
    pub per_action: f64,
    pub available: f64,
    pub missing: f64,
    pub cash: f64,
    pub reserve_cost: f64,
}

pub fn resolve_initial_helper_charged(
    terms: &[HelperSupplyTerm],
    allow_helper_discharge: bool,
) -> Vec<bool> {
    let has_contention = allow_helper_discharge && terms.iter().any(|s| s.available < s.missing);
    terms
        .iter()
        .map(|s| {
            if !(s.per_action > 0.0) {
                return false;
            }
            let no_missing = s.missing == 0.0 || s.missing.is_nan();
            if has_contention {
                no_missing
                    || (s.cash > 0.0
                        && !(s.available >= s.missing && s.cash < s.reserve_cost))
            } else {
                no_missing || (s.available >= s.missing && s.cash >= s.reserve_cost)
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct OffenseScreenResult {
    pub early: bool,
    pub reason: Option<&'static str>,
    pub gross_dps: f64,
    pub regen: f64,
    pub seconds: Option<f64>,
}

pub fn screen_offense(
    complete: bool,
    gross_dps: f64,
    regen: f64,
    seconds: f64,
    max_fight_seconds: f64,
) -> OffenseScreenResult {
    if complete && gross_dps.is_finite() && regen.is_finite() {
        let reason = if gross_dps <= regen * 1.5 {
            Some("raid_damage_below_regeneration")
        } else if !seconds.is_finite() || seconds > max_fight_seconds {
            Some("raid_fight_too_long")
        } else {
            None
        };
        if let Some(r) = reason {
            return OffenseScreenResult {
                early: true,
                reason: Some(r),
                gross_dps,
                regen,
                seconds: if seconds.is_finite() {
                    Some(seconds)
                } else {
                    None
                },
            };
        }
    }
    OffenseScreenResult {
        early: false,
        reason: None,
        gross_dps,
        regen,
        seconds: None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShotPlanRow {
    pub id: f64,
    pub per_action: f64,
    pub stock: f64,
    pub required: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SupplyRow {
    pub id: f64,
    pub self_id: f64,
    pub available: f64,
    pub missing: f64,
    pub cash: f64,
    pub reserve_or_cost: f64,
}

pub fn resolve_helper_discharge(
    reasons: &[String],
    core_ids: &[f64],
    shot_plans: &[ShotPlanRow],
    supplies: &[SupplyRow],
    helper_ids: &[f64],
    helper_charged: &[bool],
    fund_supplies: bool,
) -> Option<Vec<bool>> {
    if reasons.is_empty() || reasons.iter().any(|r| !is_supply_failure_reason(r)) {
        return None;
    }
    let core_set: HashSet<u64> = core_ids.iter().copied().map(f64_key).collect();
    let shot_fails = |p: &ShotPlanRow| -> bool {
        !p.per_action.is_finite() || p.per_action == 0.0 || (!fund_supplies && p.stock < p.required)
    };
    let supply_insufficient = |s: &SupplyRow| -> bool { s.available < s.missing };
    let supply_unfunded = |s: &SupplyRow| -> bool {
        s.missing > 0.0 && s.available >= s.missing && s.cash < s.reserve_or_cost
    };

    if shot_plans
        .iter()
        .any(|p| core_set.contains(&f64_key(p.id)) && shot_fails(p))
    {
        return None;
    }
    if supplies.iter().any(|s| {
        core_set.contains(&f64_key(s.id)) && (supply_insufficient(s) || supply_unfunded(s))
    }) {
        return None;
    }

    let mut failing_helper_ids: HashSet<u64> = HashSet::new();
    for p in shot_plans {
        if !core_set.contains(&f64_key(p.id)) && shot_fails(p) {
            failing_helper_ids.insert(f64_key(p.id));
        }
    }
    let mut contended_shot_ids: HashSet<u64> = HashSet::new();
    for s in supplies {
        let id_k = f64_key(s.id);
        if core_set.contains(&id_k) {
            continue;
        }
        let sid_k = f64_key(s.self_id);
        if supply_unfunded(s) {
            failing_helper_ids.insert(id_k);
            if s.available > 0.0 {
                contended_shot_ids.insert(sid_k);
            }
        } else if supply_insufficient(s)
            && !failing_helper_ids.contains(&id_k)
            && !contended_shot_ids.contains(&sid_k)
        {
            contended_shot_ids.insert(sid_k);
            failing_helper_ids.insert(id_k);
        }
    }

    let mut next = helper_charged.to_vec();
    let mut downgraded = false;
    for (idx, &hid) in helper_ids.iter().enumerate() {
        if idx < next.len() && next[idx] && failing_helper_ids.contains(&f64_key(hid)) {
            next[idx] = false;
            downgraded = true;
        }
    }
    if downgraded {
        Some(next)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FinalEstimate {
    pub fight_seconds: f64,
    pub preparation_seconds: f64,
    pub recovery_seconds: f64,
    pub success_chance: f64,
    pub damage_per_second: f64,
    pub regeneration_per_second: f64,
    pub healing_budget: f64,
    pub healing_per_second: f64,
    pub tank_survival_seconds: f64,
    pub supply_cost: f64,
    pub supply_reserve_cost: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn build_final_estimate(
    seconds: f64,
    prep_at: f64,
    timestamp: f64,
    gross_dps: f64,
    regen: f64,
    healing: f64,
    max_hp: f64,
    boss_dps: f64,
    guard_dps: f64,
    supply_costs: &[f64],
    supply_reserve_costs: &[f64],
) -> FinalEstimate {
    let supply_cost: f64 = supply_costs.iter().copied().sum();
    let supply_reserve_cost: f64 = supply_reserve_costs.iter().copied().sum();
    FinalEstimate {
        fight_seconds: seconds,
        preparation_seconds: js_max(90.0, (prep_at - timestamp) / 1000.0),
        recovery_seconds: 60.0,
        success_chance: 0.95,
        damage_per_second: gross_dps,
        regeneration_per_second: regen,
        healing_budget: healing,
        healing_per_second: healing / seconds,
        tank_survival_seconds: max_hp / js_max(1.0, boss_dps + guard_dps),
        supply_cost,
        supply_reserve_cost,
    }
}

// ---------------------------------------------------------------------------
// Raid Roster (`ClanRaidRoster`)
// ---------------------------------------------------------------------------

#[inline]
pub fn is_cancel_reason(reason: &str) -> bool {
    CANCEL_REASONS.contains(&reason)
}

pub fn exact_ids(left: &[f64], right: &[f64]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut seen: HashSet<u64> = HashSet::with_capacity(left.len());
    for &v in left {
        if !seen.insert(f64_key(v)) {
            return false;
        }
    }
    let mut l_sorted = left.to_vec();
    let mut r_sorted = right.to_vec();
    l_sorted.sort_by(|&a, &b| f64_cmp_asc(a, b));
    r_sorted.sort_by(|&a, &b| f64_cmp_asc(a, b));
    l_sorted
        .iter()
        .zip(r_sorted.iter())
        .all(|(&a, &b)| f64_key(a) == f64_key(b))
}

#[derive(Clone, Debug, Default)]
pub struct MarkerData {
    pub clan_id: Option<f64>,
    pub owner_section: Option<String>,
    pub goal_key: Option<String>,
    pub goal_key_truthy: bool,
    pub generation: Option<String>,
    pub generation_truthy: bool,
    pub source_id: Option<String>,
    pub source_id_truthy: bool,
    pub npc_id: Option<f64>,
    pub raid_instance_id: Option<String>,
    pub raid_instance_id_truthy: bool,
    pub min_party_size: Option<f64>,
    pub max_party_size: Option<f64>,
    pub member_ids_is_array: bool,
    pub member_ids: Vec<f64>,
    pub has_core_member_ids: bool,
    pub core_member_ids_is_array: bool,
    pub core_member_ids: Vec<f64>,
    pub uncharged_is_undefined: bool,
    pub uncharged_is_array: bool,
    pub uncharged_helper_ids: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarkerIdentityLists {
    pub member_ids: Vec<f64>,
    pub core_ids: Vec<f64>,
    pub uncharged_helper_ids: Vec<f64>,
    pub groups: Vec<Vec<f64>>,
}

#[inline]
pub fn expedition_core_ids(m: &MarkerData) -> &[f64] {
    if m.has_core_member_ids {
        if m.core_member_ids_is_array {
            &m.core_member_ids
        } else {
            &[]
        }
    } else if m.member_ids_is_array {
        &m.member_ids
    } else {
        &[]
    }
}

pub fn expedition_valid_groups(m: &MarkerData) -> bool {
    if !m.member_ids_is_array {
        return false;
    }
    if m.has_core_member_ids && !m.core_member_ids_is_array {
        return false;
    }
    let all = &m.member_ids;
    let core = expedition_core_ids(m);
    if core.len() != PARTY_MEMBERS || all.len() < PARTY_MEMBERS || all.len() > MAX_MEMBERS {
        return false;
    }
    let all_set: HashSet<u64> = all.iter().copied().map(f64_key).collect();
    if all_set.len() != all.len() {
        return false;
    }
    let core_set: HashSet<u64> = core.iter().copied().map(f64_key).collect();
    if core_set.len() != PARTY_MEMBERS {
        return false;
    }
    if !core_set.iter().all(|k| all_set.contains(k)) {
        return false;
    }
    if all.len() == PARTY_MEMBERS {
        !m.has_core_member_ids
    } else {
        m.has_core_member_ids && m.core_member_ids_is_array
    }
}

pub fn expedition_helper(m: &MarkerData, member_id: f64) -> bool {
    if !m.has_core_member_ids || !m.member_ids_is_array || !m.core_member_ids_is_array {
        return false;
    }
    let k = f64_key(member_id);
    m.member_ids.iter().any(|&v| f64_key(v) == k)
        && !m.core_member_ids.iter().any(|&v| f64_key(v) == k)
}

pub fn expedition_groups(m: &MarkerData) -> Vec<Vec<f64>> {
    let core = expedition_core_ids(m);
    if !m.has_core_member_ids {
        return vec![core.to_vec()];
    }
    let core_keys: HashSet<u64> = core.iter().copied().map(f64_key).collect();
    let helpers: Vec<f64> = m
        .member_ids
        .iter()
        .copied()
        .filter(|&v| !core_keys.contains(&f64_key(v)))
        .collect();
    let mut result = vec![core.to_vec()];
    for chunk in helpers.chunks(PARTY_MEMBERS) {
        result.push(chunk.to_vec());
    }
    result
}

fn sorted_ids(values: &[f64]) -> Vec<f64> {
    let mut out = values.to_vec();
    out.sort_by(|&a, &b| f64_cmp_asc(a, b));
    out
}

pub fn marker_identity_lists(m: &MarkerData) -> MarkerIdentityLists {
    let member_ids = if m.member_ids_is_array {
        sorted_ids(&m.member_ids)
    } else {
        Vec::new()
    };
    let core_ids = sorted_ids(expedition_core_ids(m));
    let uncharged_helper_ids = if m.uncharged_is_array {
        sorted_ids(&m.uncharged_helper_ids)
    } else {
        Vec::new()
    };
    let groups = if expedition_valid_groups(m) {
        expedition_groups(m)
            .into_iter()
            .map(|g| sorted_ids(&g))
            .collect()
    } else {
        Vec::new()
    };
    MarkerIdentityLists {
        member_ids,
        core_ids,
        uncharged_helper_ids,
        groups,
    }
}

#[inline]
fn json_opt_f64_eq(a: Option<f64>, b: Option<f64>) -> bool {
    let norm = |opt: Option<f64>| opt.filter(|v| v.is_finite()).map(f64_key);
    norm(a) == norm(b)
}

#[inline]
fn f64_slice_eq(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(&x, &y)| f64_key(x) == f64_key(y))
}

pub fn marker_same(left: &MarkerData, right: &MarkerData) -> bool {
    if !json_opt_f64_eq(left.clan_id, right.clan_id)
        || left.owner_section != right.owner_section
        || left.goal_key != right.goal_key
        || left.generation != right.generation
        || left.source_id != right.source_id
        || !json_opt_f64_eq(left.npc_id, right.npc_id)
        || left.raid_instance_id != right.raid_instance_id
        || !json_opt_f64_eq(left.min_party_size, right.min_party_size)
        || !json_opt_f64_eq(left.max_party_size, right.max_party_size)
    {
        return false;
    }
    let li = marker_identity_lists(left);
    let ri = marker_identity_lists(right);
    f64_slice_eq(&li.member_ids, &ri.member_ids)
        && f64_slice_eq(&li.core_ids, &ri.core_ids)
        && f64_slice_eq(&li.uncharged_helper_ids, &ri.uncharged_helper_ids)
        && li.groups.len() == ri.groups.len()
        && li
            .groups
            .iter()
            .zip(ri.groups.iter())
            .all(|(lg, rg)| f64_slice_eq(lg, rg))
}

pub fn marker_valid(m: &MarkerData) -> bool {
    if !m.clan_id.is_some_and(|v| v > 0.0) {
        return false;
    }
    if !matches!(m.owner_section.as_deref(), Some("goal" | "productionGoal")) {
        return false;
    }
    if !m.goal_key_truthy
        || !m.generation_truthy
        || !m.source_id_truthy
        || !m.raid_instance_id_truthy
        || !m.npc_id.is_some_and(|v| v > 0.0)
    {
        return false;
    }
    if !expedition_valid_groups(m) {
        return false;
    }
    let n = m.member_ids.len() as f64;
    if m.min_party_size != Some(n) || m.max_party_size != Some(n) {
        return false;
    }
    if !m.uncharged_is_undefined {
        if !m.uncharged_is_array
            || m.uncharged_helper_ids.len() > MAX_MEMBERS - PARTY_MEMBERS
        {
            return false;
        }
        let mut seen = HashSet::with_capacity(m.uncharged_helper_ids.len());
        for &v in &m.uncharged_helper_ids {
            if !seen.insert(f64_key(v))
                || !is_safe_integer(v)
                || !expedition_helper(m, v)
            {
                return false;
            }
        }
    }
    m.member_ids.iter().all(|&v| is_safe_integer(v) && v > 0.0)
}

#[derive(Clone, Debug)]
pub struct SpotCheck {
    pub id: Option<String>,
    pub raid_boss_template_id: f64,
    pub raid_instance_id: Option<String>,
    pub raid_world_available: bool,
}

#[derive(Clone, Debug)]
pub struct AdmissionProof {
    pub party_id: Option<String>,
    pub opened_at: f64,
    pub started_at: Option<f64>,
    pub marker: Option<MarkerData>,
    pub member_rows_valid: bool,
    pub member_row_ids: Vec<f64>,
    pub exec_at: Option<f64>,
    pub exec_attacker_id: Option<f64>,
    pub exec_target_id: Option<f64>,
    pub exec_boss_id: Option<f64>,
    pub exec_raid_instance_id: Option<String>,
}

pub fn party_admitted(
    marker: Option<&MarkerData>,
    party_id: Option<&str>,
    proof: Option<&AdmissionProof>,
    spot: Option<&SpotCheck>,
) -> bool {
    let Some(m) = marker else {
        return false;
    };
    if !marker_valid(m) {
        return false;
    }
    let Some(p) = proof else {
        return false;
    };
    if p.party_id.as_deref() != party_id || !(p.opened_at > 0.0) {
        return false;
    }
    let Some(pm) = p.marker.as_ref() else {
        return false;
    };
    if !marker_same(m, pm) || !p.member_rows_valid || !exact_ids(&p.member_row_ids, &m.member_ids)
    {
        return false;
    }
    if let Some(s) = spot {
        if m.source_id.as_deref() != s.id.as_deref()
            || m.npc_id != Some(s.raid_boss_template_id)
            || m.raid_instance_id.as_deref() != s.raid_instance_id.as_deref()
        {
            return false;
        }
    }
    true
}

pub fn party_held(
    marker: Option<&MarkerData>,
    party_id: Option<&str>,
    party_member_ids_is_array: bool,
    party_member_ids: &[f64],
    proof: Option<&AdmissionProof>,
    spot: Option<&SpotCheck>,
) -> bool {
    let Some(m) = marker else {
        return false;
    };
    if !party_admitted(Some(m), party_id, proof, spot) {
        return false;
    }
    if !party_member_ids_is_array || !exact_ids(party_member_ids, &m.member_ids) {
        return false;
    }
    proof.and_then(|p| p.started_at).is_some_and(|st| st > 0.0)
}

pub fn native_hot_started(
    marker: Option<&MarkerData>,
    party_id: Option<&str>,
    party_member_ids_is_array: bool,
    party_member_ids: &[f64],
    proof: Option<&AdmissionProof>,
) -> bool {
    let Some(m) = marker else {
        return false;
    };
    if !party_held(
        Some(m),
        party_id,
        party_member_ids_is_array,
        party_member_ids,
        proof,
        None,
    ) {
        return false;
    }
    let Some(p) = proof else {
        return false;
    };
    let Some(started_at) = p.started_at else {
        return false;
    };
    let Some(exec_at) = p.exec_at else {
        return false;
    };
    if f64_key(exec_at) != f64_key(started_at) {
        return false;
    }
    let Some(attacker_id) = p.exec_attacker_id else {
        return false;
    };
    let attacker_key = f64_key(attacker_id);
    if !m.member_ids.iter().any(|&v| f64_key(v) == attacker_key) {
        return false;
    }
    if !p.exec_target_id.is_some_and(|v| v > 0.0) || !p.exec_boss_id.is_some_and(|v| v > 0.0) {
        return false;
    }
    p.exec_raid_instance_id.as_deref() == m.raid_instance_id.as_deref()
}

#[derive(Clone, Debug)]
pub struct SelectMemberInput {
    pub id: f64,
    pub character_id: Option<f64>,
    pub clan_id: f64,
    pub objective_marker: Option<MarkerData>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelectMembersOutcome {
    pub valid: bool,
    pub selected_indices: Vec<usize>,
    pub core_indices: Vec<usize>,
    pub ordered_indices: Vec<Option<usize>>,
}

pub fn select_member_indices(
    marker: &MarkerData,
    members: &[SelectMemberInput],
) -> SelectMembersOutcome {
    if !marker_valid(marker) {
        return SelectMembersOutcome {
            valid: false,
            selected_indices: Vec::new(),
            core_indices: Vec::new(),
            ordered_indices: Vec::new(),
        };
    }
    let marker_id_keys: HashSet<u64> = marker.member_ids.iter().copied().map(f64_key).collect();
    let core_id_keys: HashSet<u64> = expedition_core_ids(marker)
        .iter()
        .copied()
        .map(f64_key)
        .collect();
    let marker_clan = marker.clan_id;
    let mut selected_indices = Vec::new();
    let mut selected_ids = Vec::new();
    let mut core_indices = Vec::new();

    for (idx, m) in members.iter().enumerate() {
        let mk = f64_key(m.id);
        if !marker_id_keys.contains(&mk) {
            continue;
        }
        if !json_opt_f64_eq(Some(m.clan_id), marker_clan) {
            continue;
        }
        let Some(obj_marker) = m.objective_marker.as_ref() else {
            continue;
        };
        if !marker_same(obj_marker, marker) {
            continue;
        }
        selected_indices.push(idx);
        selected_ids.push(m.id);
        if core_id_keys.contains(&mk) {
            core_indices.push(idx);
        }
    }

    if !exact_ids(&selected_ids, &marker.member_ids) {
        return SelectMembersOutcome {
            valid: false,
            selected_indices: Vec::new(),
            core_indices: Vec::new(),
            ordered_indices: Vec::new(),
        };
    }

    let ordered_indices = marker
        .member_ids
        .iter()
        .map(|&target_id| {
            let tk = f64_key(target_id);
            selected_indices
                .iter()
                .copied()
                .find(|&idx| members[idx].character_id.is_some_and(|cid| f64_key(cid) == tk))
        })
        .collect();

    SelectMembersOutcome {
        valid: true,
        selected_indices,
        core_indices,
        ordered_indices,
    }
}

#[derive(Clone, Debug)]
pub struct OwnerMemberRow {
    pub id: f64,
    pub class_id: f64,
    pub clan_id: f64,
    pub level: f64,
    pub reserved: bool,
}

#[derive(Clone, Debug)]
pub struct AdmissionOwnerInput {
    pub mode: Option<String>,
    pub marker: Option<MarkerData>,
    pub raid_blocked: bool,
    pub members: Vec<OwnerMemberRow>,
}

#[derive(Clone, Debug)]
pub struct AdmissionMemberInput {
    pub id: f64,
    pub clan_id: f64,
    pub class_id: f64,
    pub level: f64,
    pub party_id: String,
    pub phase: Option<String>,
    pub hp: f64,
    pub travel: bool,
    pub trade_meeting: bool,
    pub player_party_takeover: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AdmissionPrecheckStatus {
    Legacy,
    Held,
    Fail(&'static str),
    NeedsHotAndPolicy,
}

#[allow(clippy::too_many_arguments)]
pub fn admission_precheck(
    marker: Option<&MarkerData>,
    party_id: Option<&str>,
    party_spot_id: Option<&str>,
    party_member_ids_is_array: bool,
    party_member_ids: &[f64],
    proof: Option<&AdmissionProof>,
    spot: Option<&SpotCheck>,
    owner: Option<&AdmissionOwnerInput>,
    members: &[AdmissionMemberInput],
    phase: Option<&str>,
    arrived: bool,
) -> AdmissionPrecheckStatus {
    let Some(m) = marker else {
        return AdmissionPrecheckStatus::Legacy;
    };
    if party_held(
        Some(m),
        party_id,
        party_member_ids_is_array,
        party_member_ids,
        proof,
        spot,
    ) {
        return AdmissionPrecheckStatus::Held;
    }
    let member_ids: Vec<f64> = members.iter().map(|mem| mem.id).collect();
    if !marker_valid(m)
        || !party_member_ids_is_array
        || !exact_ids(party_member_ids, &m.member_ids)
        || !exact_ids(&member_ids, &m.member_ids)
    {
        return AdmissionPrecheckStatus::Fail("raid_roster_incomplete");
    }
    let Some(s) = spot else {
        return AdmissionPrecheckStatus::Fail("raid_roster_source_changed");
    };
    if party_spot_id != m.source_id.as_deref()
        || s.id.as_deref() != m.source_id.as_deref()
        || m.npc_id != Some(s.raid_boss_template_id)
        || s.raid_instance_id.as_deref() != m.raid_instance_id.as_deref()
        || !s.raid_world_available
    {
        return AdmissionPrecheckStatus::Fail("raid_roster_source_changed");
    }
    let Some(own) = owner else {
        return AdmissionPrecheckStatus::Fail("raid_roster_owner_changed");
    };
    let owner_marker_same = own
        .marker
        .as_ref()
        .is_some_and(|om| marker_same(om, m));
    if own.mode.as_deref() != Some("autonomous") || !owner_marker_same {
        return AdmissionPrecheckStatus::Fail("raid_roster_owner_changed");
    }
    if own.raid_blocked {
        return AdmissionPrecheckStatus::Fail("raid_failure_blocked");
    }
    let marker_clan = m.clan_id;
    for mem in members {
        let mk = f64_key(mem.id);
        let current = own.members.iter().find(|row| f64_key(row.id) == mk);
        let Some(row) = current else {
            return AdmissionPrecheckStatus::Fail("raid_roster_owner_changed");
        };
        if !json_opt_f64_eq(Some(row.clan_id), marker_clan)
            || !json_opt_f64_eq(Some(mem.clan_id), marker_clan)
        {
            return AdmissionPrecheckStatus::Fail("raid_roster_owner_changed");
        }
    }
    let expected_phase = phase.filter(|p| !p.is_empty()).unwrap_or("cold");
    let party_id_str = party_id.unwrap_or("undefined");
    for mem in members {
        let mk = f64_key(mem.id);
        let Some(row) = own.members.iter().find(|row| f64_key(row.id) == mk) else {
            return AdmissionPrecheckStatus::Fail("raid_roster_member_changed");
        };
        if f64_key(row.class_id) != f64_key(mem.class_id)
            || !row.class_id.is_finite()
            || !mem.class_id.is_finite()
            || f64_key(row.level) != f64_key(mem.level)
            || !row.level.is_finite()
            || !mem.level.is_finite()
            || row.reserved
            || mem.party_id != party_id_str
            || mem.phase.as_deref() != Some(expected_phase)
            || !(mem.hp > 0.0)
            || mem.travel
            || mem.trade_meeting
            || mem.player_party_takeover
        {
            return AdmissionPrecheckStatus::Fail("raid_roster_member_changed");
        }
    }
    if phase == Some("hot") {
        // Hot readiness is checked by caller via RestPolicy.raidReady; caller enforces arrival after.
        return AdmissionPrecheckStatus::NeedsHotAndPolicy;
    }
    if !arrived {
        return AdmissionPrecheckStatus::Fail("party_assembling");
    }
    AdmissionPrecheckStatus::NeedsHotAndPolicy
}

pub fn admission_postcheck<'a>(
    marker: &MarkerData,
    assessment_ready: bool,
    assessment_reason: Option<&'a str>,
    eligible_ids_is_array: bool,
    eligible_ids: &[f64],
) -> Option<&'a str> {
    if !assessment_ready || !eligible_ids_is_array || !exact_ids(eligible_ids, &marker.member_ids) {
        Some(
            assessment_reason
                .filter(|r| !r.is_empty())
                .unwrap_or("raid_roster_composition"),
        )
    } else {
        None
    }
}

#[inline]
pub(crate) fn format_js_number(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_string()
    } else if v == f64::INFINITY {
        "Infinity".to_string()
    } else if v == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else if v == 0.0 {
        "0".to_string()
    } else if v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_marker(ids: Vec<f64>, core: Option<Vec<f64>>) -> MarkerData {
        let len = ids.len() as f64;
        let has_core = core.is_some();
        let core_ids = core.unwrap_or_default();
        MarkerData {
            clan_id: Some(77.0),
            owner_section: Some("goal".to_string()),
            goal_key: Some("raid:test".to_string()),
            goal_key_truthy: true,
            generation: Some("gen1".to_string()),
            generation_truthy: true,
            source_id: Some("raid:10137".to_string()),
            source_id_truthy: true,
            npc_id: Some(10137.0),
            raid_instance_id: Some("inst-1".to_string()),
            raid_instance_id_truthy: true,
            min_party_size: Some(len),
            max_party_size: Some(len),
            member_ids_is_array: true,
            member_ids: ids,
            has_core_member_ids: has_core,
            core_member_ids_is_array: has_core,
            core_member_ids: core_ids,
            uncharged_is_undefined: true,
            uncharged_is_array: false,
            uncharged_helper_ids: Vec::new(),
        }
    }

    #[test]
    fn offense_plan_and_attack_math() {
        let casts = offense_item_casts(2508.0, 2.0, &[2508.0, 1464.0, 2508.0], &[3.0, 100.0, 2.0]);
        assert_eq!(casts, 2.0);
        assert_eq!(offense_item_casts(0.0, 0.0, &[], &[]), f64::INFINITY);

        let plan = build_offense_plan(&OffensePlanInput {
            melee_damage_avg: 50.0,
            normal_attack_ms: 1000.0,
            mp: 500.0,
            melee_uses_shots: false,
            has_selected_spell: true,
            skill_id: 1230.0,
            hit_damage_avg: 400.0,
            raw_cast_ms: 1500.0,
            raw_reuse: 4000.0,
            static_reuse: false,
            m_reuse_mul: 1.0,
            m_reuse_div: 1.0,
            cast_spd: 666.0,
            skill_reuse: 4000.0,
            skill_mp: 60.0,
            item_casts: f64::INFINITY,
            spell_uses_shots: true,
        });
        assert_eq!(plan.cycle_ms, 2000.0);
        assert_eq!(plan.cold_cycle_ms, 4000.0);

        let hot = compute_offense_attack(&plan, 10.0, 1000.0, false);
        assert_eq!(hot.casts, Some(5.0));
        assert_eq!(hot.skill_id, Some(1230.0));
        assert!(hot.dps > 200.0);

        let cold = compute_offense_attack(&plan, 10.0, 1000.0, true);
        assert_eq!(cold.casts, Some(3.0));
        assert_eq!(cold.reserve_rate, hot.reserve_rate);
        assert!(cold.dps < hot.dps);

        let no_spell = build_offense_plan(&OffensePlanInput {
            melee_damage_avg: 50.0,
            normal_attack_ms: 1000.0,
            mp: 0.0,
            melee_uses_shots: false,
            has_selected_spell: false,
            skill_id: 0.0,
            hit_damage_avg: 0.0,
            raw_cast_ms: 0.0,
            raw_reuse: 0.0,
            static_reuse: false,
            m_reuse_mul: 1.0,
            m_reuse_div: 1.0,
            cast_spd: 333.0,
            skill_reuse: 0.0,
            skill_mp: 0.0,
            item_casts: f64::INFINITY,
            spell_uses_shots: false,
        });
        let melee_only = compute_offense_attack(&no_spell, 10.0, 1000.0, false);
        assert_eq!(melee_only.dps, 50.0);
        assert_eq!(melee_only.rate, 0.0);
        assert_eq!(melee_only.skill_id, None);
    }

    #[test]
    fn estimate_pruning_discharge_and_screening() {
        assert_eq!(combat_role(true, "buffer"), "damage");
        assert_eq!(combat_role(false, "buffer"), "healer");
        assert_eq!(combat_role(false, "tank"), "tank");
        assert_eq!(combat_role(false, "mage"), "damage");

        let groups = vec![
            GroupPreparationSummary {
                ready: true,
                at: 1000.0,
                member_ids: vec![1.0, 2.0],
            },
            GroupPreparationSummary {
                ready: false,
                at: 9999.0,
                member_ids: vec![10.0, 11.0],
            },
            GroupPreparationSummary {
                ready: true,
                at: 2500.0,
                member_ids: vec![20.0],
            },
        ];
        let pruned = plan_group_pruning(&groups, true, 500.0);
        assert_eq!(pruned.kept_indices, vec![0, 2]);
        assert_eq!(pruned.dropped_helper_ids, vec![10.0, 11.0]);
        assert_eq!(pruned.max_at, 2500.0);
        assert!(pruned.ready);

        let strict = plan_group_pruning(&groups, false, 500.0);
        assert_eq!(strict.kept_indices, vec![0, 1, 2]);
        assert!(strict.dropped_helper_ids.is_empty());
        assert!(!strict.ready);

        let screen = screen_offense(true, 10.0, 10.0, 100.0, 720.0);
        assert!(screen.early);
        assert_eq!(screen.reason, Some("raid_damage_below_regeneration"));

        let discharged = resolve_helper_discharge(
            &["raid_consumables_funds".to_string()],
            &[1.0],
            &[],
            &[SupplyRow {
                id: 10.0,
                self_id: 1463.0,
                available: 100.0,
                missing: 100.0,
                cash: 0.0,
                reserve_or_cost: 500.0,
            }],
            &[10.0, 11.0],
            &[true, true],
            true,
        )
        .unwrap();
        assert_eq!(discharged, vec![false, true]);
    }

    #[test]
    fn marker_validation_grouping_and_admission() {
        let core: Vec<f64> = (1..=9).map(|i| i as f64).collect();
        let all: Vec<f64> = (1..=20).map(|i| i as f64).collect();
        let m = sample_marker(all.clone(), Some(core.clone()));
        assert!(marker_valid(&m));
        assert_eq!(
            expedition_groups(&m).iter().map(|g| g.len()).collect::<Vec<_>>(),
            vec![9, 9, 2]
        );

        let mut regrouped = m.clone();
        regrouped.member_ids.swap(9, 18);
        assert!(!marker_same(&m, &regrouped));

        let mut invalid_uncharged = m.clone();
        invalid_uncharged.uncharged_is_undefined = false;
        invalid_uncharged.uncharged_is_array = true;
        invalid_uncharged.uncharged_helper_ids = vec![1.0]; // core member cannot be uncharged helper
        assert!(!marker_valid(&invalid_uncharged));

        // 9-member marker must not carry coreMemberIds
        let m9_bad = sample_marker(core.clone(), Some(core.clone()));
        assert!(!marker_valid(&m9_bad));
        let m9 = sample_marker(core.clone(), None);
        assert!(marker_valid(&m9));

        // exact_ids with NaN safety (must not panic)
        assert!(exact_ids(&[3.0, 1.0, 2.0], &[2.0, 3.0, 1.0]));
        assert!(!exact_ids(&[1.0, 1.0, 2.0], &[1.0, 2.0, 3.0]));
        assert!(exact_ids(&[f64::NAN, 1.0], &[1.0, f64::NAN]));

        // Admission precheck: owner change vs member change vs assembling
        let spot = SpotCheck {
            id: Some("raid:10137".to_string()),
            raid_boss_template_id: 10137.0,
            raid_instance_id: Some("inst-1".to_string()),
            raid_world_available: true,
        };
        let owner_rows: Vec<OwnerMemberRow> = core
            .iter()
            .map(|&id| OwnerMemberRow {
                id,
                class_id: 1.0,
                clan_id: 77.0,
                level: 50.0,
                reserved: false,
            })
            .collect();
        let owner = AdmissionOwnerInput {
            mode: Some("autonomous".to_string()),
            marker: Some(m9.clone()),
            raid_blocked: false,
            members: owner_rows,
        };
        let members: Vec<AdmissionMemberInput> = core
            .iter()
            .map(|&id| AdmissionMemberInput {
                id,
                clan_id: 77.0,
                class_id: 1.0,
                level: 50.0,
                party_id: "p1".to_string(),
                phase: Some("hot".to_string()),
                hp: 100.0,
                travel: false,
                trade_meeting: false,
                player_party_takeover: false,
            })
            .collect();
        assert_eq!(
            admission_precheck(
                Some(&m9),
                Some("p1"),
                Some("raid:10137"),
                true,
                &core,
                None,
                Some(&spot),
                Some(&owner),
                &members,
                Some("cold"),
                false
            ),
            AdmissionPrecheckStatus::Fail("raid_roster_member_changed")
        );
        assert_eq!(
            admission_precheck(
                Some(&m9),
                Some("p1"),
                Some("raid:10137"),
                true,
                &core,
                None,
                Some(&spot),
                Some(&owner),
                &members,
                Some("hot"),
                false
            ),
            AdmissionPrecheckStatus::NeedsHotAndPolicy
        );
    }
}
