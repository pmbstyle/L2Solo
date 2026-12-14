//! Pure clan war grievance, declaration acceptance, ceasefire gating,
//! casualty loss response, operation outcome, and war roster selection.

use std::collections::{HashMap, HashSet};

use crate::social::{decay_scalars, EvidenceEntry, DAY};
use crate::{f64_cmp_desc, js_clamp, js_max, js_min};

#[inline]
fn clamp_war(v: f64) -> f64 {
    let n = if v.is_nan() { 0.0 } else { v };
    js_clamp(n, 0.0, 1.0)
}

#[inline]
fn trait_default(v: Option<f64>) -> f64 {
    match v {
        Some(raw) => clamp_war(raw),
        None => 0.5,
    }
}

/// Hostility threshold for autonomous war declaration, adjusted by leader traits.
pub fn threshold(caution: Option<f64>, assertiveness: Option<f64>, base: f64) -> f64 {
    js_clamp(
        base + 5.0 * (trait_default(caution) - trait_default(assertiveness)),
        20.0,
        95.0,
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct WarGrievance {
    pub hostility: f64,
    pub trust: f64,
    pub episodes: u32,
    pub last_harm_at: f64,
    pub threshold: f64,
    pub ready: bool,
}

/// Evaluates whether a clan relation carries sufficient hostility and distinct
/// 3-day harm episodes to justify war declaration.
#[allow(clippy::too_many_arguments)]
pub fn grievance(
    has_row: bool,
    row_at: f64,
    row_half_life: f64,
    row_trust: f64,
    row_hostility: f64,
    row_fear: f64,
    row_familiarity: f64,
    evidence: &[EvidenceEntry],
    caution: Option<f64>,
    assertiveness: Option<f64>,
    at: f64,
    hostility_threshold: f64,
    min_harm_episodes: f64,
) -> WarGrievance {
    let (trust, hostility) = if has_row {
        let (t, h, _, _) = decay_scalars(
            row_at,
            row_half_life,
            row_trust,
            row_hostility,
            row_fear,
            row_familiarity,
            at,
        );
        (t, h)
    } else {
        (0.0, 0.0)
    };
    let mut episodes: HashSet<&str> = HashSet::new();
    let mut last_harm_at = 0.0_f64;
    for e in evidence {
        if e.category == "harm" && e.weight > 0.0 && e.at <= at && at - e.at < 3.0 * DAY {
            episodes.insert(e.episode.as_str());
            last_harm_at = js_max(last_harm_at, e.at);
        }
    }
    let thresh = threshold(caution, assertiveness, hostility_threshold);
    let ep_count = episodes.len() as u32;
    let ready = has_row && hostility >= thresh && (ep_count as f64) >= min_harm_episodes;
    WarGrievance {
        hostility: if hostility.is_nan() { 0.0 } else { hostility },
        trust: if trust.is_nan() { 0.0 } else { trust },
        episodes: ep_count,
        last_harm_at,
        threshold: thresh,
        ready,
    }
}

/// Evaluates whether an autonomous clan accepts a war given traits, headcount, and hostility.
#[allow(clippy::too_many_arguments)]
pub fn accepts(
    assertiveness: Option<f64>,
    commitment: Option<f64>,
    ambition: Option<f64>,
    caution: Option<f64>,
    own_members: f64,
    enemy_members: f64,
    hostility: f64,
) -> bool {
    if own_members < 3.0 || enemy_members > own_members * 1.75 {
        return false;
    }
    let will = trait_default(assertiveness) * 0.45
        + trait_default(commitment) * 0.3
        + trait_default(ambition) * 0.25
        - trait_default(caution) * 0.4
        + js_min(0.4, hostility / 100.0);
    will >= 0.35
}

#[derive(Clone, Debug, PartialEq)]
pub struct CeasefireEntry {
    pub clan_id: String,
    pub until: f64,
    pub withdrawn_at: Option<f64>,
    pub incoming_revision: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct LegacyWithdrawDecision {
    pub accepted: bool,
    pub action: String,
    pub target_clan_id: String,
    pub at: f64,
}

/// Filters active opponent ceasefires and migrates a legacy global `ceasefireUntil` pause.
pub fn active_ceasefires(
    entries: &[CeasefireEntry],
    legacy_ceasefire_until: Option<f64>,
    last_decision: Option<&LegacyWithdrawDecision>,
    at: f64,
) -> Vec<CeasefireEntry> {
    let mut map: HashMap<String, CeasefireEntry> = HashMap::with_capacity(entries.len() + 1);
    let mut order: Vec<String> = Vec::with_capacity(entries.len() + 1);
    for e in entries {
        if !map.contains_key(&e.clan_id) {
            order.push(e.clan_id.clone());
        }
        map.insert(e.clan_id.clone(), e.clone());
    }
    if let (Some(until), Some(last)) = (legacy_ceasefire_until, last_decision) {
        if until > at
            && last.accepted
            && last.action == "withdraw"
            && !map.contains_key(&last.target_clan_id)
        {
            order.push(last.target_clan_id.clone());
            map.insert(
                last.target_clan_id.clone(),
                CeasefireEntry {
                    clan_id: last.target_clan_id.clone(),
                    until,
                    withdrawn_at: Some(last.at),
                    incoming_revision: None,
                },
            );
        }
    }
    order
        .into_iter()
        .filter_map(|k| map.remove(&k))
        .filter(|e| e.until > at)
        .collect()
}

/// Checks whether a clan can declare war on `enemy_clan_id` given active ceasefires
/// and an optional incoming declaration.
pub fn can_declare(
    active: &[CeasefireEntry],
    enemy_clan_id: &str,
    incoming_declared_at: Option<f64>,
    incoming_revision: Option<f64>,
) -> bool {
    let Some(pause) = active.iter().find(|e| e.clan_id == enemy_clan_id) else {
        return true;
    };
    let Some(decl_at) = incoming_declared_at else {
        return false;
    };
    let withdrawn = pause.withdrawn_at.unwrap_or(f64::NAN);
    if decl_at > withdrawn {
        return true;
    }
    if let (Some(pause_rev), Some(inc_rev)) = (pause.incoming_revision, incoming_revision) {
        if inc_rev > pause_rev {
            return true;
        }
    }
    false
}

/// Evaluates whether casualty pressure triggers `'withdraw'`, `'counterattack'`, or `None`.
#[allow(clippy::too_many_arguments)]
pub fn loss_response(
    losses: f64,
    kills: f64,
    victims: f64,
    assertiveness: Option<f64>,
    commitment: Option<f64>,
    ambition: Option<f64>,
    caution: Option<f64>,
    members: f64,
    ready_members: f64,
    mutual: bool,
) -> Option<&'static str> {
    if losses < 3.0 || victims < 3.0 {
        return None;
    }
    let share = victims / js_max(1.0, members);
    let overwhelmed = (victims >= js_max(6.0, (members / 2.0).ceil())
        || losses >= js_max(12.0, members))
        && losses >= js_max(1.0, kills) * 3.0;
    let denom = js_max(js_max(losses, kills), 1.0);
    let resolve = trait_default(assertiveness) * 0.45
        + trait_default(commitment) * 0.3
        + trait_default(ambition) * 0.25
        - trait_default(caution) * 0.4
        - share * 0.5
        + (kills - losses) / denom * 0.3;
    if !mutual || overwhelmed || ready_members < 3.0 || resolve < 0.3 {
        Some("withdraw")
    } else {
        Some("counterattack")
    }
}

/// Evaluates termination outcome of an active clan war operation.
pub fn operation_outcome(
    mutual: bool,
    clan_id: f64,
    member_present: &[bool],
    member_clan_ids: &[f64],
    member_hps: &[f64],
    expires_at: f64,
    at: f64,
) -> Option<&'static str> {
    if !mutual {
        return Some("war_ended");
    }
    let len = member_present.len();
    for i in 0..len {
        if !member_present[i] || member_clan_ids[i] != clan_id {
            return Some("roster_changed");
        }
    }
    let losses = member_hps.iter().filter(|&&hp| hp <= 0.0).count() as f64;
    if losses >= js_max(1.0, ((len as f64) / 3.0).ceil()) {
        return Some("losses");
    }
    if at >= expires_at {
        return Some("time_limit");
    }
    None
}

/// Role codes for `select_roster`:
/// `0` = healer, `1` = buffer, `2` = tank, `3` = other/damage.
pub fn select_roster(roles: &[u8], levels: &[f64], min: usize, max: usize) -> Vec<u32> {
    let n = roles.len().min(levels.len());
    let mut healers: Vec<usize> = (0..n).filter(|&i| roles[i] == 0).collect();
    healers.sort_by(|&a, &b| f64_cmp_desc(levels[a], levels[b]));

    for healer_idx in healers {
        let h_level = levels[healer_idx];
        let mut cohort: Vec<usize> = (0..n)
            .filter(|&i| (levels[i] - h_level).abs() <= 8.0)
            .collect();
        cohort.sort_by(|&a, &b| {
            let a_h = if a == healer_idx { 0u8 } else { 1u8 };
            let b_h = if b == healer_idx { 0u8 } else { 1u8 };
            a_h.cmp(&b_h)
                .then_with(|| {
                    let ra = match roles[a] {
                        1 => 0u8,
                        2 => 1u8,
                        _ => 2u8,
                    };
                    let rb = match roles[b] {
                        1 => 0u8,
                        2 => 1u8,
                        _ => 2u8,
                    };
                    ra.cmp(&rb)
                })
                .then_with(|| f64_cmp_desc(levels[a], levels[b]))
        });
        cohort.truncate(max);
        let non_support = cohort
            .iter()
            .filter(|&&i| roles[i] != 0 && roles[i] != 1)
            .count();
        if cohort.len() >= min && non_support >= 2 {
            return cohort.into_iter().map(|i| i as u32).collect();
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn war_loss_response_and_roster() {
        assert_eq!(
            loss_response(
                30.0,
                0.0,
                1.0,
                Some(0.0),
                Some(0.2),
                Some(0.0),
                Some(1.0),
                40.0,
                8.0,
                true
            ),
            None
        );
        assert_eq!(
            loss_response(
                3.0,
                0.0,
                3.0,
                Some(0.0),
                Some(0.2),
                Some(0.0),
                Some(1.0),
                40.0,
                8.0,
                true
            ),
            Some("withdraw")
        );
        assert_eq!(
            loss_response(
                3.0,
                0.0,
                3.0,
                Some(1.0),
                Some(1.0),
                Some(1.0),
                Some(0.0),
                40.0,
                8.0,
                true
            ),
            Some("counterattack")
        );
        assert_eq!(
            select_roster(&[3, 3, 0], &[40.0, 42.0, 40.0], 3, 9),
            vec![2, 1, 0]
        );
        // NaN levels must never panic in sort_by.
        assert_eq!(
            select_roster(&[0, 0, 3, 3], &[f64::NAN, 40.0, 41.0, 42.0], 3, 9),
            vec![1, 3, 2]
        );
        // Infinity caution clamps to 1.0 like JS `Number(Infinity) || 0`.
        assert_eq!(threshold(Some(f64::INFINITY), Some(0.5), 25.0), 27.5);
    }
}
