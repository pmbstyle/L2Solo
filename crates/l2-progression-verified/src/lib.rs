#![forbid(unsafe_code)]
//! Pure safe integer Chronicle 4 experience-progression primitives for L2Solo
//! (`ProgressionCap.js`: effective level cap, total-EXP clamping, award
//! accounting, and level resolution from the 0-indexed experience table).
//!
//! Written in the Aeneas-supported Rust subset and translated directly via
//! Charon + Aeneas to Lean 4 (`crates/l2-progression-lean`). The runtime EXP
//! award paths (kill rewards, quest rewards, cold-bot progression) call these
//! functions so the verified core is the single source of truth; see
//! `verification/README.md` for extraction, proof, and parity commands.
//!
//! All arithmetic is checked or explicitly saturating: every function is total
//! (never panics) for any `u64`/`u32`/`&[u64]` input.

/// Chronicle 4 maximum level (`ProgressionCap.C4_MAX_LEVEL`).
pub const C4_MAX_LEVEL: u32 = 78;

/// Result of `ProgressionCap.applyAward`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpAward {
    pub requested: u64,
    pub accepted: u64,
    pub discarded: u64,
    pub total_exp: u64,
}

/// Result of one full EXP grant: award accounting plus the resolved level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpProgression {
    pub requested: u64,
    pub accepted: u64,
    pub discarded: u64,
    pub total_exp: u64,
    pub level: u32,
}

/// `ProgressionCap.effectiveLevelCap`: `min(max_level, content_cap)`.
///
/// Callers validate `1 <= content_cap <= max_level <= C4_MAX_LEVEL` (and pass
/// `content_cap = max_level` when `Progression.contentCap` is unset); the
/// function itself is total for every `u32` input.
pub fn effective_level_cap(max_level: u32, content_cap: u32) -> u32 {
    if content_cap < max_level {
        content_cap
    } else {
        max_level
    }
}

/// `ProgressionCap.clampLevel`: `max(1, min(level, cap))`.
pub fn clamp_level(level: u32, cap: u32) -> u32 {
    let capped = if level < cap { level } else { cap };
    if capped < 1 {
        1
    } else {
        capped
    }
}

/// `ProgressionCap.maximumAllowedExperience`: `max(0, thresholds[cap] - 1)`.
///
/// `thresholds` is the 0-indexed `experience.json` table where
/// `thresholds[0] = 0` and `thresholds[cap]` is the total EXP required for
/// level `cap + 1` (the first level above the cap). Returns `None` when the
/// table has no upper-bound entry for `cap` (`cap >= thresholds.len()`),
/// mirroring the JavaScript `throw` for that invalid configuration.
pub fn maximum_allowed_experience(cap_level: u32, thresholds: &[u64]) -> Option<u64> {
    let idx = cap_level as usize;
    if idx < thresholds.len() {
        let upper = thresholds[idx];
        let allowed = if upper == 0 { 0 } else { upper - 1 };
        Some(allowed)
    } else {
        None
    }
}

/// `ProgressionCap.clampTotalExperience` with an explicit upper bound.
pub fn clamp_total_experience(total_exp: u64, max_allowed_exp: u64) -> u64 {
    if total_exp > max_allowed_exp {
        max_allowed_exp
    } else {
        total_exp
    }
}

/// `ProgressionCap.applyAward`: clamps `current_exp + requested_exp` to
/// `max_allowed_exp` without overflow, returning the grant accounting.
///
/// Matches the JavaScript implementation for all C4 ranges (total EXP stays
/// far below `2^53`); the saturating add only affects inputs outside that
/// range, where it keeps the function total and still clamps to the cap.
pub fn apply_exp_award(
    current_exp: u64,
    requested_exp: u64,
    max_allowed_exp: u64,
) -> ExpAward {
    let sum = if requested_exp > (u64::MAX - current_exp) {
        u64::MAX
    } else {
        current_exp + requested_exp
    };
    let total_exp = clamp_total_experience(sum, max_allowed_exp);
    let accepted = if total_exp > current_exp {
        total_exp - current_exp
    } else {
        0
    };
    let discarded = if requested_exp > accepted {
        requested_exp - accepted
    } else {
        0
    };
    ExpAward {
        requested: requested_exp,
        accepted,
        discarded,
        total_exp,
    }
}

/// `ProgressionCap.levelForExperience`: resolves the level for a total EXP
/// value against the 0-indexed experience table.
///
/// The total is clamped to `maximumAllowedExperience(cap_level, thresholds)`
/// first (like the JavaScript function). The scan matches the latest level
/// whose threshold is `<= value`; a table index past the end is treated as a
/// `0` threshold (matching the JavaScript `experience[level - 1] || 0`), and
/// `fallback` is clamped into `[1, cap_level]`. With a valid C4 table
/// (`1 <= cap_level < thresholds.len()`, `thresholds[0] = 0`) the result is
/// the highest level `l <= cap_level` with `thresholds[l - 1] <= total`.
pub fn level_for_experience(
    total_exp: u64,
    fallback: u32,
    cap_level: u32,
    thresholds: &[u64],
) -> u32 {
    let max_allowed = match maximum_allowed_experience(cap_level, thresholds) {
        Some(v) => v,
        None => 0,
    };
    let value = clamp_total_experience(total_exp, max_allowed);
    let mut result = clamp_level(fallback, cap_level);
    let mut i: usize = 0;
    let cap = cap_level as usize;
    while i < cap {
        let matched = if i < thresholds.len() {
            value >= thresholds[i]
        } else {
            true
        };
        if matched {
            result = (i as u32) + 1;
        }
        i += 1;
    }
    result
}

/// One-call EXP grant for runtime award paths: reads the cap bound from the
/// table, computes the award accounting, and resolves the resulting level.
///
/// Equivalent to `apply_exp_award` followed by `level_for_experience` with
/// the awarded total and `current_level` as fallback; `None` table bounds
/// (invalid `cap_level`) degrade to a zero EXP cap instead of panicking.
pub fn resolve_exp_progression(
    current_exp: u64,
    requested_exp: u64,
    current_level: u32,
    cap_level: u32,
    thresholds: &[u64],
) -> ExpProgression {
    let max_allowed = match maximum_allowed_experience(cap_level, thresholds) {
        Some(v) => v,
        None => 0,
    };
    let award = apply_exp_award(current_exp, requested_exp, max_allowed);
    let level = level_for_experience(award.total_exp, current_level, cap_level, thresholds);
    ExpProgression {
        requested: award.requested,
        accepted: award.accepted,
        discarded: award.discarded,
        total_exp: award.total_exp,
        level,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_TABLE: [u64; 5] = [0, 68, 363, 1168, 3000];

    #[test]
    fn effective_cap_and_clamp_boundaries() {
        assert_eq!(effective_level_cap(78, 78), 78);
        assert_eq!(effective_level_cap(78, 40), 40);
        assert_eq!(effective_level_cap(40, 78), 40);
        assert_eq!(effective_level_cap(1, 1), 1);
        assert_eq!(effective_level_cap(78, 0), 0);
        assert_eq!(effective_level_cap(0, 78), 0);

        assert_eq!(clamp_level(0, 78), 1);
        assert_eq!(clamp_level(1, 78), 1);
        assert_eq!(clamp_level(50, 78), 50);
        assert_eq!(clamp_level(78, 78), 78);
        assert_eq!(clamp_level(79, 78), 78);
        assert_eq!(clamp_level(0, 0), 1);
        assert_eq!(clamp_level(5, 1), 1);
        assert_eq!(clamp_level(u32::MAX, 78), 78);
    }

    #[test]
    fn maximum_allowed_experience_matches_table() {
        assert_eq!(maximum_allowed_experience(0, &SAMPLE_TABLE), Some(0));
        assert_eq!(maximum_allowed_experience(1, &SAMPLE_TABLE), Some(67));
        assert_eq!(maximum_allowed_experience(2, &SAMPLE_TABLE), Some(362));
        assert_eq!(maximum_allowed_experience(3, &SAMPLE_TABLE), Some(1167));
        assert_eq!(maximum_allowed_experience(4, &SAMPLE_TABLE), Some(2999));
        assert_eq!(maximum_allowed_experience(5, &SAMPLE_TABLE), None);
        assert_eq!(maximum_allowed_experience(0, &[]), None);
        assert_eq!(maximum_allowed_experience(0, &[0]), Some(0));
        assert_eq!(maximum_allowed_experience(0, &[5]), Some(4));
        assert_eq!(maximum_allowed_experience(0, &[u64::MAX]), Some(u64::MAX - 1));
    }

    #[test]
    fn award_accounting_and_saturation() {
        let a = apply_exp_award(0, 30, 100);
        assert_eq!(a, ExpAward { requested: 30, accepted: 30, discarded: 0, total_exp: 30 });

        let a = apply_exp_award(90, 30, 100);
        assert_eq!(a, ExpAward { requested: 30, accepted: 10, discarded: 20, total_exp: 100 });

        let a = apply_exp_award(100, 30, 100);
        assert_eq!(a, ExpAward { requested: 30, accepted: 0, discarded: 30, total_exp: 100 });

        let a = apply_exp_award(150, 30, 100);
        assert_eq!(a, ExpAward { requested: 30, accepted: 0, discarded: 30, total_exp: 100 });

        let a = apply_exp_award(50, 0, 100);
        assert_eq!(a, ExpAward { requested: 0, accepted: 0, discarded: 0, total_exp: 50 });

        // u64 saturation must never panic and must still clamp to the cap.
        let a = apply_exp_award(u64::MAX - 5, 1000, 100);
        assert_eq!(a, ExpAward { requested: 1000, accepted: 0, discarded: 1000, total_exp: 100 });
        let a = apply_exp_award(u64::MAX, u64::MAX, u64::MAX);
        assert_eq!(a, ExpAward { requested: u64::MAX, accepted: 0, discarded: u64::MAX, total_exp: u64::MAX });
        let a = apply_exp_award(0, u64::MAX, u64::MAX);
        assert_eq!(a, ExpAward { requested: u64::MAX, accepted: u64::MAX, discarded: 0, total_exp: u64::MAX });
        let a = apply_exp_award(u64::MAX - 10, 20, u64::MAX);
        assert_eq!(a, ExpAward { requested: 20, accepted: 10, discarded: 10, total_exp: u64::MAX });
    }

    #[test]
    fn level_resolution_edge_cases() {
        // SAMPLE_TABLE: level 1 at 0, level 2 at 68, level 3 at 363, level 4 at 1168,
        // level 5 at 3000. Cap 4 clamps total to thresholds[4]-1 = 2999.
        assert_eq!(level_for_experience(0, 1, 4, &SAMPLE_TABLE), 1);
        assert_eq!(level_for_experience(67, 1, 4, &SAMPLE_TABLE), 1);
        assert_eq!(level_for_experience(68, 1, 4, &SAMPLE_TABLE), 2);
        assert_eq!(level_for_experience(362, 1, 4, &SAMPLE_TABLE), 2);
        assert_eq!(level_for_experience(363, 1, 4, &SAMPLE_TABLE), 3);
        assert_eq!(level_for_experience(1167, 1, 4, &SAMPLE_TABLE), 3);
        assert_eq!(level_for_experience(1168, 1, 4, &SAMPLE_TABLE), 4);
        assert_eq!(level_for_experience(5000, 1, 4, &SAMPLE_TABLE), 4);
        // Cap 3 clamps total to thresholds[3]-1 = 1167 and never returns level 4.
        assert_eq!(level_for_experience(5000, 1, 3, &SAMPLE_TABLE), 3);
        assert_eq!(level_for_experience(u64::MAX, 1, 3, &SAMPLE_TABLE), 3);

        // Cap 2 clamps to thresholds[2]-1 = 362, so level 3 is unreachable.
        assert_eq!(level_for_experience(5000, 1, 2, &SAMPLE_TABLE), 2);
        // Cap 1 clamps to thresholds[1]-1 = 67, always level 1.
        assert_eq!(level_for_experience(5000, 1, 1, &SAMPLE_TABLE), 1);

        // Missing table index behaves like a 0 threshold (JS '|| 0').
        let sparse = [0u64, 100];
        assert_eq!(level_for_experience(0, 1, 3, &sparse), 3);
        // No matching threshold: fallback wins, clamped to [1, cap].
        let high = [100u64, 200];
        assert_eq!(level_for_experience(0, 1, 2, &high), 1);
        assert_eq!(level_for_experience(0, 0, 2, &high), 1);
        assert_eq!(level_for_experience(0, 99, 2, &high), 2);
        // Empty table: no upper bound; every index is "missing" and therefore
        // matches like JS 'experience[level - 1] || 0', so the result is the cap.
        assert_eq!(level_for_experience(123, 5, 10, &[]), 10);
        assert_eq!(level_for_experience(123, 99, 10, &[]), 10);
        // cap 0 is an invalid config (validate() rejects it) but must not panic.
        assert_eq!(level_for_experience(123, 5, 0, &SAMPLE_TABLE), 1);
    }

    #[test]
    fn combined_progression_examples() {
        let p = resolve_exp_progression(0, 30, 1, 4, &SAMPLE_TABLE);
        assert_eq!(p, ExpProgression { requested: 30, accepted: 30, discarded: 0, total_exp: 30, level: 1 });

        // Award pushes total to the cap: capped, discarded, level = cap.
        let p = resolve_exp_progression(1100, 500, 3, 3, &SAMPLE_TABLE);
        assert_eq!(p, ExpProgression { requested: 500, accepted: 67, discarded: 433, total_exp: 1167, level: 3 });

        // Current EXP already beyond the cap: nothing accepted, level clamps to cap.
        let p = resolve_exp_progression(99999, 10, 1, 3, &SAMPLE_TABLE);
        assert_eq!(p, ExpProgression { requested: 10, accepted: 0, discarded: 10, total_exp: 1167, level: 3 });

        // Multi-level jump across thresholds in one award.
        let p = resolve_exp_progression(0, 1167, 1, 3, &SAMPLE_TABLE);
        assert_eq!(p.level, 3);
        assert_eq!(p.total_exp, 1167);
    }
}
