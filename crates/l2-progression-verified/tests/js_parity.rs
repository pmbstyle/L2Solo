//! JS parity and C4-table invariant tests for the verified progression core.
//!
//! Vectors in `testdata/js_progression_vectors.tsv` are generated from the pinned
//! pre-cutover `ProgressionCap.js` (commit b7df731ac) by
//! `verification/aeneas/gen-js-vectors.mjs`, using the real C4 experience table.

use l2_progression_verified::{
    apply_exp_award, clamp_level, clamp_total_experience, effective_level_cap,
    level_for_experience, maximum_allowed_experience, resolve_exp_progression,
    C4_MAX_LEVEL,
};

const VECTORS: &str = include_str!("../testdata/js_progression_vectors.tsv");

fn load_table() -> Vec<u64> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/Templates/Experience/experience.json"
    );
    let raw = std::fs::read_to_string(path).expect("experience.json must be readable");
    let body = raw.trim().trim_start_matches('[').trim_end_matches(']');
    body.split(',')
        .map(|s| s.trim().parse::<u64>().expect("experience threshold must be u64"))
        .collect()
}

#[test]
fn c4_experience_table_invariants() {
    let table = load_table();
    assert_eq!(table.len(), 80, "C4 experience table covers levels 1..=80");
    assert_eq!(table[0], 0, "level 1 starts at 0 EXP");
    assert!(table.windows(2).all(|w| w[0] < w[1]), "thresholds strictly increase");
    assert_eq!(table[78], 2_099_275_834);
    assert_eq!(table[79], 4_200_000_000);

    // Cap 78 upper bound: threshold for level 79 minus 1.
    assert_eq!(maximum_allowed_experience(78, &table), Some(2_099_275_833));
    assert_eq!(maximum_allowed_experience(79, &table), Some(4_199_999_999));
    assert_eq!(maximum_allowed_experience(80, &table), None);

    // Every level is reached exactly at its threshold and not one EXP earlier.
    for lv in 1..=78u32 {
        assert_eq!(level_for_experience(table[(lv - 1) as usize], 1, 78, &table), lv, "threshold for level {lv}");
        if lv >= 2 {
            let below = table[(lv - 1) as usize] - 1;
            assert_eq!(level_for_experience(below, 1, 78, &table), lv - 1, "just below level {lv}");
        }
    }
    // Level 78 is the cap: max allowed EXP stays at 78 even above the cap threshold.
    let max_allowed = maximum_allowed_experience(78, &table).unwrap();
    assert_eq!(level_for_experience(max_allowed, 1, 78, &table), 78);
    assert_eq!(level_for_experience(u64::MAX, 1, 78, &table), 78);
    assert_eq!(level_for_experience(0, 1, 78, &table), 1);
}

#[test]
fn js_parity_vectors_match_core() {
    let table = load_table();
    let mut rows = 0usize;
    let mut kinds = std::collections::BTreeMap::new();
    for line in VECTORS.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let num = |i: usize| -> u64 { cols[i].parse::<u64>().expect("numeric vector field") };
        match cols[0] {
            "effective_level_cap" => {
                let got = effective_level_cap(num(1) as u32, num(2) as u32) as u64;
                assert_eq!(got, num(3), "effective_level_cap row: {line}");
            }
            "clamp_level" => {
                let got = clamp_level(num(1) as u32, num(2) as u32) as u64;
                assert_eq!(got, num(3), "clamp_level row: {line}");
            }
            "maximum_allowed_experience" => {
                let cap = num(1) as u32;
                let got = maximum_allowed_experience(cap, &table).expect("valid cap");
                assert_eq!(got, num(2), "maximum_allowed_experience row: {line}");
            }
            "apply_exp_award" => {
                let cap = num(1) as u32;
                let max_allowed = maximum_allowed_experience(cap, &table).expect("valid cap");
                let a = apply_exp_award(num(2), num(3), max_allowed);
                assert_eq!(a.total_exp, num(4), "apply_exp_award total row: {line}");
                assert_eq!(a.accepted, num(5), "apply_exp_award accepted row: {line}");
                assert_eq!(a.discarded, num(6), "apply_exp_award discarded row: {line}");
                assert_eq!(a.requested, num(3), "apply_exp_award requested row: {line}");
            }
            "level_for_experience" => {
                let cap = num(1) as u32;
                let got = level_for_experience(num(2), num(3) as u32, cap, &table) as u64;
                assert_eq!(got, num(4), "level_for_experience row: {line}");
            }
            "resolve_exp_progression" => {
                let cap = num(1) as u32;
                let current_level = num(4) as u32;
                let p = resolve_exp_progression(num(2), num(3), current_level, cap, &table);
                assert_eq!(p.total_exp, num(5), "resolve total row: {line}");
                assert_eq!(p.accepted, num(6), "resolve accepted row: {line}");
                assert_eq!(p.discarded, num(7), "resolve discarded row: {line}");
                assert_eq!(p.level as u64, num(8), "resolve level row: {line}");
                assert_eq!(p.requested, num(3), "resolve requested row: {line}");
            }
            other => panic!("unknown vector kind {other} in line: {line}"),
        }
        *kinds.entry(cols[0].to_string()).or_insert(0usize) += 1;
        rows += 1;
    }
    assert!(rows > 10_000, "expected a broad vector matrix, got {rows}");
    for expected in [
        "effective_level_cap",
        "clamp_level",
        "maximum_allowed_experience",
        "apply_exp_award",
        "level_for_experience",
        "resolve_exp_progression",
    ] {
        assert!(kinds.contains_key(expected), "missing vector kind {expected}");
    }
}

#[test]
fn award_and_level_invariants_hold_on_c4_table() {
    let table = load_table();
    let mut sweep = Vec::new();
    for cap in 1..=C4_MAX_LEVEL {
        let max_allowed = maximum_allowed_experience(cap, &table).expect("cap within table");
        let mut totals = vec![0u64, 1, max_allowed.saturating_sub(1), max_allowed, max_allowed.saturating_add(1), u64::MAX];
        for lv in 1..=cap as usize {
            totals.push(table[lv - 1]);
            if table[lv - 1] > 0 {
                totals.push(table[lv - 1] - 1);
            }
        }
        totals.sort_unstable();
        totals.dedup();

        // Monotonic level resolution in total EXP.
        let mut prev_level = 0u32;
        for &total in &totals {
            let level = level_for_experience(total, 1, cap, &table);
            assert!((1..=cap).contains(&level), "level {level} out of 1..={cap}");
            assert!(level >= prev_level, "level must not decrease as EXP grows (cap {cap})");
            prev_level = level;
            let value = total.min(max_allowed);
            assert!(value >= table[(level - 1) as usize], "level threshold lower bound");
            if level < cap {
                assert!(value < table[level as usize], "no skipped level below cap");
            }
        }

        for &current in &totals {
            for &requested in &[0u64, 1, 30, 68, 363, 1000, 1_000_000] {
                if current == u64::MAX && requested > 0 {
                    // Saturating inputs still must not panic and must clamp.
                }
                let a = apply_exp_award(current, requested, max_allowed);
                assert!(a.accepted <= requested, "accepted cannot exceed requested");
                assert_eq!(a.accepted + a.discarded, requested, "requested conservation");
                assert!(a.total_exp <= max_allowed, "total stays under cap bound");
                assert!(a.total_exp >= current.min(max_allowed), "total never drops below min(current, cap)");
                if current <= max_allowed {
                    assert!(a.total_exp >= current, "no EXP loss below the cap");
                    assert_eq!(a.total_exp, current + a.accepted, "total = current + accepted");
                    assert_eq!(a.accepted, requested.min(max_allowed - current), "accepted = min(requested, room)");
                }
                if current.checked_add(requested).is_some_and(|s| s <= max_allowed) {
                    assert_eq!(a.total_exp, current + requested, "non-overflowing award is exact");
                    assert_eq!(a.accepted, requested);
                    assert_eq!(a.discarded, 0);
                }
                if current.checked_add(requested).is_none_or(|s| s > max_allowed) {
                    assert_eq!(a.total_exp, max_allowed, "over-cap award clamps to cap");
                }

                let p = resolve_exp_progression(current, requested, 1, cap, &table);
                assert_eq!(p.accepted, a.accepted);
                assert_eq!(p.discarded, a.discarded);
                assert_eq!(p.total_exp, a.total_exp);
                assert_eq!(p.requested, requested);
                assert_eq!(p.level, level_for_experience(a.total_exp, 1, cap, &table));
                assert!((1..=cap).contains(&p.level));
                assert_eq!(p.level, level_for_experience(p.total_exp, 1, cap, &table));
            }
        }
        sweep.push(cap);
        // Clamp and cap helpers.
        for level in [0u32, 1, 2, cap.saturating_sub(1), cap, cap.saturating_add(1), 78, 100, u32::MAX] {
            assert_eq!(clamp_level(level, cap), level.max(1).min(cap));
            assert_eq!(clamp_level(level, cap).min(cap), clamp_level(level, cap));
        }
        assert_eq!(effective_level_cap(cap, cap), cap);
        assert_eq!(effective_level_cap(cap, 1), 1);
        assert_eq!(clamp_total_experience(123, 100), 100);
    }
    assert_eq!(sweep.len(), 78);
}
