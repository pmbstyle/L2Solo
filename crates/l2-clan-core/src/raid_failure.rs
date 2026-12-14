//! Pure clan raid failure decision, retry threshold, and failure memory resolution.

use crate::{finite_or, js_clamp};

pub const MAX_REMAINING_HP_RATIO: f64 = 0.30;
pub const MAX_CONSECUTIVE_FAILURES: f64 = 2.0;

#[derive(Clone, Debug, PartialEq)]
pub struct RaidFailureDecision {
    pub boss_template_id: f64,
    pub consecutive_failures: f64,
    pub remaining_hp_ratio: f64,
    pub retry_allowed: bool,
    pub reason_code: &'static str,
}

/// Computes remaining boss HP ratio clamped into `[0.0, 1.0]`.
pub fn remaining_hp_ratio(explicit: Option<f64>, hp: f64, max_hp: f64) -> f64 {
    if let Some(exp) = explicit {
        if exp.is_finite() {
            return js_clamp(exp, 0.0, 1.0);
        }
    }
    let clean_hp = finite_or(hp, 0.0).max(0.0);
    let fallback_max = if clean_hp != 0.0 { clean_hp } else { 1.0 };
    let clean_max = finite_or(max_hp, fallback_max).max(1.0);
    js_clamp(clean_hp / clean_max, 0.0, 1.0)
}

/// Evaluates whether a failed raid encounter permits a retry or blocks the boss.
pub fn decision(
    prev_boss_id: f64,
    prev_consecutive: f64,
    boss_id: f64,
    explicit_ratio: Option<f64>,
    hp: f64,
    max_hp: f64,
) -> RaidFailureDecision {
    let boss = finite_or(boss_id, 0.0);
    let prev_boss = finite_or(prev_boss_id, 0.0);
    let same_boss = boss > 0.0 && boss == prev_boss;
    let consecutive_failures = if same_boss {
        finite_or(prev_consecutive, 0.0) + 1.0
    } else {
        1.0
    };
    let hp_ratio = remaining_hp_ratio(explicit_ratio, hp, max_hp);
    let retry_allowed =
        hp_ratio <= MAX_REMAINING_HP_RATIO && consecutive_failures < MAX_CONSECUTIVE_FAILURES;
    let reason_code = if hp_ratio > MAX_REMAINING_HP_RATIO {
        "raid_failure_high_hp"
    } else if consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
        "raid_failure_limit"
    } else {
        "raid_failure_retry"
    };
    RaidFailureDecision {
        boss_template_id: boss,
        consecutive_failures,
        remaining_hp_ratio: hp_ratio,
        retry_allowed,
        reason_code,
    }
}

/// Given an ordered list of `(boss_id, failed_at)` entries (goals first, then authoritative
/// clan `state.raidFailures`), returns indices of the winning entry per positive `boss_id`.
///
/// Mirrors `ClanRaidFailurePolicy.memory` (`>=` overwrites so later entries with equal or
/// newer `failedAt` win).
pub fn latest_failure_indices(entries: &[(f64, f64)]) -> Vec<(f64, usize)> {
    let mut winners: Vec<(f64, f64, usize)> = Vec::new();
    for (idx, &(raw_id, raw_failed_at)) in entries.iter().enumerate() {
        let id = finite_or(raw_id, 0.0);
        if !(id > 0.0) {
            continue;
        }
        let failed_at = finite_or(raw_failed_at, 0.0);
        if let Some(slot) = winners.iter_mut().find(|w| w.0 == id) {
            if failed_at >= slot.1 {
                slot.1 = failed_at;
                slot.2 = idx;
            }
        } else {
            winners.push((id, failed_at, idx));
        }
    }
    winners.into_iter().map(|(id, _, idx)| (id, idx)).collect()
}

/// Returns the `raid:<bossId>` spot IDs blocked by `retry_allowed == false` in resolved memory.
pub fn blocked_spot_ids(entries: &[(f64, f64, bool)]) -> Vec<String> {
    let pairs: Vec<(f64, f64)> = entries.iter().map(|&(id, at, _)| (id, at)).collect();
    let winners = latest_failure_indices(&pairs);
    let mut out = Vec::new();
    for (id, idx) in winners {
        if !entries[idx].2 {
            out.push(format!("raid:{}", format_js_number(id)));
        }
    }
    out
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

    #[test]
    fn raid_failure_decisions_and_memory() {
        let first = decision(0.0, 0.0, 10131.0, None, 25_000.0, 100_000.0);
        assert_eq!(first.consecutive_failures, 1.0);
        assert!(first.retry_allowed);
        assert_eq!(first.reason_code, "raid_failure_retry");

        let second = decision(
            first.boss_template_id,
            first.consecutive_failures,
            10131.0,
            None,
            10_000.0,
            100_000.0,
        );
        assert_eq!(second.consecutive_failures, 2.0);
        assert!(!second.retry_allowed);
        assert_eq!(second.reason_code, "raid_failure_limit");

        let high_hp = decision(0.0, 0.0, 10280.0, None, 30_001.0, 100_000.0);
        assert!(!high_hp.retry_allowed);
        assert_eq!(high_hp.reason_code, "raid_failure_high_hp");

        let diff_boss = decision(
            second.boss_template_id,
            second.consecutive_failures,
            10496.0,
            None,
            20_000.0,
            100_000.0,
        );
        assert_eq!(diff_boss.consecutive_failures, 1.0);
        assert!(diff_boss.retry_allowed);

        // Older goal cannot overwrite newer clan failure
        let blocked = blocked_spot_ids(&[
            (10131.0, 50.0, true),
            (10131.0, 100.0, false),
            (10280.0, 200.0, false),
            (10496.0, 300.0, true),
        ]);
        assert_eq!(blocked, vec!["raid:10131", "raid:10280"]);
    }
}
