//! Pure clan founding eligibility, drive thresholds, clan suitability, and member reservation.

use std::collections::HashMap;

use crate::rules::member_limit;
use crate::{clamp01, finite_or, js_clamp};

pub const ROSTER_ROLES: [&str; 7] = [
    "tank", "healer", "buffer", "dps", "mage", "crafter", "spoiler",
];

#[inline]
pub fn default_role_weight(role: &str) -> f64 {
    match role {
        "tank" => 1.00,
        "healer" => 1.00,
        "buffer" => 0.95,
        "dps" => 0.75,
        "mage" => 0.80,
        "crafter" => 0.70,
        "spoiler" => 0.70,
        _ => 0.50,
    }
}

#[inline]
pub fn is_roster_role(role: &str) -> bool {
    ROSTER_ROLES.contains(&role)
}

/// Counts occurrences of each role string.
pub fn role_counts(roles: &[String]) -> Vec<(String, u32)> {
    let mut map: HashMap<&str, u32> = HashMap::new();
    let mut order: Vec<&str> = Vec::new();
    for r in roles {
        let key = r.as_str();
        if !map.contains_key(key) {
            order.push(key);
        }
        *map.entry(key).or_insert(0) += 1;
    }
    order
        .into_iter()
        .map(|k| (k.to_string(), map[k]))
        .collect()
}

/// Computes missing-role need (`0` or `1`) for each valid role in `desired`.
pub fn roster_needs(member_roles: &[String], desired: &[String]) -> Vec<(String, u32)> {
    let mut counts: HashMap<&str, u32> = HashMap::new();
    for r in member_roles {
        *counts.entry(r.as_str()).or_insert(0) += 1;
    }
    let mut out: Vec<(String, u32)> = Vec::new();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for role in desired {
        let key = role.as_str();
        if !is_roster_role(key) {
            continue;
        }
        let need = 1u32.saturating_sub(counts.get(key).copied().unwrap_or(0));
        if let Some(&idx) = seen.get(key) {
            out[idx].1 = need;
        } else {
            seen.insert(key, out.len());
            out.push((key.to_string(), need));
        }
    }
    out
}

/// Leader score: `clamp01(assertiveness) * 0.6 + clamp01(sociability) * 0.4`.
#[inline]
pub fn leader_score(assertiveness: f64, sociability: f64) -> f64 {
    clamp01(assertiveness) * 0.6 + clamp01(sociability) * 0.4
}

/// Lowest `leader_score` among the top `share` of personas within each `primaryDrive`.
/// Returns `None` when the computed index is out of bounds or `share` is `NaN` (matching JS `undefined`).
pub fn founder_thresholds(
    personas: &[(String, f64, f64)],
    share: f64,
) -> Vec<(String, Option<f64>)> {
    let mut by_drive: HashMap<&str, Vec<f64>> = HashMap::new();
    let mut order: Vec<&str> = Vec::new();
    for (drive, assertiveness, sociability) in personas {
        let k = drive.as_str();
        if !by_drive.contains_key(k) {
            order.push(k);
        }
        by_drive
            .entry(k)
            .or_default()
            .push(leader_score(*assertiveness, *sociability));
    }
    let mut out = Vec::with_capacity(order.len());
    for drive in order {
        let scores = by_drive.get_mut(drive).unwrap();
        scores.sort_by(|a, b| crate::f64_cmp_desc(*a, *b));
        let raw_idx = (scores.len() as f64 * share).ceil() - 1.0;
        let val = if raw_idx.is_nan() {
            None
        } else {
            let clamped = if raw_idx < 0.0 { 0.0 } else { raw_idx };
            if clamped.is_infinite() {
                None
            } else {
                scores.get(clamped as usize).copied()
            }
        };
        out.push((drive.to_string(), val));
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct FounderEligibilityResult {
    pub ok: bool,
    pub reasons: Vec<&'static str>,
    pub score: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn founder_eligibility(
    is_static_service: bool,
    level: f64,
    clan_id: f64,
    has_first_profession: bool,
    assertiveness: f64,
    sociability: f64,
    threshold_minimum: Option<f64>,
    party_history_runs: f64,
    quorum_count: f64,
    founder_min_level: f64,
    founder_min_party_history: f64,
    founder_quorum: f64,
) -> FounderEligibilityResult {
    let mut reasons = Vec::new();
    let score = leader_score(assertiveness, sociability);
    if is_static_service {
        reasons.push("join_static_service_conflict");
    }
    if finite_or(level, 0.0) < founder_min_level {
        reasons.push("founder_low_level");
    }
    if finite_or(clan_id, 0.0) != 0.0 {
        reasons.push("founder_already_in_clan");
    }
    if !has_first_profession {
        reasons.push("founder_no_first_profession");
    }
    let meets_threshold = match threshold_minimum {
        Some(min) => score >= min,
        None => false,
    };
    if !meets_threshold {
        reasons.push("founder_traits");
    }
    if party_history_runs < finite_or(founder_min_party_history, 0.0) {
        reasons.push("founder_party_history");
    }
    if finite_or(quorum_count, 0.0) < finite_or(founder_quorum, 5.0) {
        reasons.push("founder_no_quorum");
    }
    FounderEligibilityResult {
        ok: reasons.is_empty(),
        reasons,
        score,
    }
}

/// Computes normalized social affinity in `[0.0, 1.0]`.
pub fn social_affinity(
    explicit_affinity: Option<f64>,
    relation_triples: &[(f64, f64, f64)],
) -> f64 {
    if let Some(exp) = explicit_affinity {
        if exp.is_finite() {
            return js_clamp(exp, 0.0, 100.0) / 100.0;
        }
    }
    if relation_triples.is_empty() {
        return 0.0;
    }
    let sum: f64 = relation_triples
        .iter()
        .map(|&(aff, tr, fam)| {
            finite_or(aff, 0.0) / 100.0 + finite_or(tr, 0.0) / 100.0 + finite_or(fam, 0.0) / 16.0
        })
        .sum();
    clamp01(sum / ((relation_triples.len() as f64) * 3.0))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClanSuitabilityResult {
    pub ok: bool,
    pub score: f64,
    pub role_need: bool,
    pub growth_need: bool,
    pub target_member_count: f64,
    pub member_gap: f64,
    pub reason_codes: Vec<&'static str>,
}

#[allow(clippy::too_many_arguments)]
pub fn clan_suitability(
    clan_level: f64,
    member_count: f64,
    role_need_from_roster: bool,
    role_need_override: Option<bool>,
    target_member_count_override: Option<f64>,
    growth_need_override: Option<bool>,
    party_history_runs: f64,
    affinity_score: f64,
    commitment: f64,
    role_weight: f64,
    contextual_allowed: bool,
    threshold: f64,
) -> ClanSuitabilityResult {
    let norm_level = finite_or(clan_level, 0.0).floor().max(0.0);
    let raw_limit = member_limit(clan_level) as f64;
    let norm_limit = member_limit(finite_or(clan_level, 0.0)) as f64;
    let desired_count = member_limit(norm_level) as f64;

    let role_need_bool = role_need_override.unwrap_or(role_need_from_roster);
    let role_need = if role_need_bool { 1.0 } else { 0.0 };

    let target_member_count = match target_member_count_override {
        None => desired_count,
        Some(raw) => {
            let parsed = if raw.is_finite() && raw != 0.0 {
                raw
            } else {
                member_count
            };
            raw_limit.min(member_count.max(parsed))
        }
    };
    let member_gap = (target_member_count - member_count).max(0.0);
    let growth_need = growth_need_override.unwrap_or(member_gap > 0.0);
    let history_score = clamp01(party_history_runs / 4.0);
    let fullness = if norm_limit > 0.0 {
        1.0 - member_count / norm_limit
    } else {
        0.0
    };
    let score = clamp01(
        role_need * 0.34 * role_weight
            + history_score * 0.22
            + affinity_score * 0.20
            + clamp01(fullness) * 0.14
            + clamp01(commitment) * 0.10
            + if growth_need { 0.24 } else { 0.0 },
    );
    let mut reason_codes = Vec::new();
    if !role_need_bool && !growth_need {
        reason_codes.push("join_unsuitable");
    }
    ClanSuitabilityResult {
        ok: contextual_allowed && score >= finite_or(threshold, 0.0),
        score,
        role_need: role_need_bool,
        growth_need,
        target_member_count,
        member_gap,
        reason_codes,
    }
}

#[inline]
pub fn max_bot_members(population: f64, share: f64) -> f64 {
    let pop = finite_or(population, 0.0).max(0.0);
    (pop * clamp01(share)).floor().max(0.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanReserveResult {
    pub ok: bool,
    pub limit: f64,
    pub current_members: f64,
    pub requested: f64,
    pub next_members: f64,
    pub reason: Option<&'static str>,
}

pub fn can_reserve(
    population: f64,
    current_members: f64,
    requested: f64,
    share: f64,
) -> CanReserveResult {
    let limit = max_bot_members(population, share);
    let cur = finite_or(current_members, 0.0).max(0.0);
    let req = finite_or(requested, 0.0).max(0.0);
    let next = cur + req;
    let ok = next <= limit;
    CanReserveResult {
        ok,
        limit,
        current_members: cur,
        requested: req,
        next_members: next,
        reason: if ok {
            None
        } else {
            Some("join_population_limit")
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn founder_thresholds_and_suitability() {
        let mut personas = Vec::new();
        for i in 0..100 {
            let step = (i as f64) / 100.0;
            personas.push(("progression".to_string(), 0.55 + step * 0.4, 0.5));
            personas.push(("wealth".to_string(), 0.3 + step * 0.3, 0.3 + step * 0.2));
        }
        let table = founder_thresholds(&personas, 0.05);
        assert_eq!(table.len(), 2);
        let prog_min = table
            .iter()
            .find(|(d, _)| d == "progression")
            .unwrap()
            .1
            .unwrap();
        let top = founder_eligibility(
            false,
            25.0,
            0.0,
            true,
            0.946,
            0.5,
            Some(prog_min),
            1.0,
            5.0,
            20.0,
            1.0,
            5.0,
        );
        assert!(top.ok);
        let no_table = founder_eligibility(
            false, 25.0, 0.0, true, 0.99, 0.99, None, 2.0, 5.0, 20.0, 1.0, 5.0,
        );
        assert!(!no_table.ok);
        assert!(no_table.reasons.contains(&"founder_traits"));

        let res = can_reserve(10.0, 7.0, 1.0, 0.70);
        assert!(!res.ok);
        assert_eq!(res.limit, 7.0);
        assert_eq!(res.reason, Some("join_population_limit"));
    }
}
