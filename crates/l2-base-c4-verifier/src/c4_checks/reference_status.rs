#![forbid(unsafe_code)]
//! Native Rust port of `verification/c4/check-reference-status.mjs` (102 selftest cases).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::{
    contains_word, contains_word_ci, create_temp_dir, format_js_json, format_js_json_compact,
    is_issue_url, is_word_byte, read_ordered_json, split_crlf_lines, write_text, OVal,
};

const CORE_FILES: [&str; 7] = [
    "crates/l2-base-c4-verifier/src/c4_checks/crosscutting_data.rs",
    "verification/c4/reference-divergences.json",
    "verification/c4/conformance/model-corrections.json",
    "verification/c4/conformance/conformance-report.json",
    "verification/c4/conformance/blocking-rules.json",
    "verification/c4/conformance/divergence-crosswalk.json",
    "verification/c4/conformance/handoff-notes.md",
];

const EXTRA_SCAN_FILES: [&str; 16] = [
    "README.md",
    "docs/testing/c4-regression-matrix.md",
    "verification/README.md",
    "verification/COVERAGE.md",
    "verification/c4/README.md",
    "verification/c4/gap-report.md",
    "verification/c4/reference-arbitration.md",
    "verification/c4/lean-assets.md",
    "verification/c4/refinement-audit.md",
    "verification/c4/refinement-rule-updates.json",
    "verification/c4/conformance/README.md",
    "verification/c4/conformance/handoff.md",
    "verification/c4/conformance/conformance-report.md",
    "verification/c4/conformance/mapping.md",
    "verification/c4/conformance/mapping.json",
    // Keep parity count explicit (15 optional files + 7 core files).
    "",
];

const OWNED_DECISIONS: [(&str, &str); 5] = [
    ("DEC-12", "D-08"),
    ("DEC-13", "D-08"),
    ("DEC-18", "D-01"),
    ("DEC-25", "D-08"),
    ("DEC-26", "D-01"),
];
const FINAL_CORRECTION_IDS: [&str; 2] = ["D-01", "D-08"];
const FIXTURE_BLOCKING_RULE_COUNT: usize = 75;
const VALID_CROSSWALK_VERDICTS: [&str; 3] = ["explained", "new-finding", "unsupported"];
const ZERO_FIELDS: [&str; 9] = [
    "semanticUnresolved",
    "referenceLimitations",
    "dataGaps",
    "openUnresolvedDivergences",
    "referenceProofDebt",
    "explicitCeiling",
    "C4OutOfScope",
    "mediumConfidenceOpen",
    "modelSyncDebt",
];
const LEAN_CLASSIFICATIONS: [&str; 4] = [
    "lean-model-complete",
    "bridgeable-now",
    "runtime-dependent-bridge",
    "policy",
];
const RTO_GROUP_COUNT: usize = 10;
const RTO_RULE_ID_COUNT: usize = 273;

// ---------------------------------------------------------------------------
// Pattern helpers (matching JS regexes without a regex crate).
// ---------------------------------------------------------------------------

fn find_word_ci_pos(hay: &str, needle: &str, start: usize) -> Option<usize> {
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || start + nb.len() > hb.len() {
        return None;
    }
    let mut i = start;
    while i + nb.len() <= hb.len() {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            let left = i == 0 || !is_word_byte(hb[i - 1]);
            let right = i + nb.len() == hb.len() || !is_word_byte(hb[i + nb.len()]);
            if left && right {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn match_pr_single_letter_ci(s: &str, prefix_ci: &str) -> bool {
    let hb = s.as_bytes();
    let pb = prefix_ci.as_bytes();
    let mut i = 0;
    while i + pb.len() + 1 <= hb.len() {
        if hb[i..i + pb.len()].eq_ignore_ascii_case(pb)
            && hb[i + pb.len()].is_ascii_alphabetic()
        {
            let left = i == 0 || !is_word_byte(hb[i - 1]);
            let right = i + pb.len() + 1 == hb.len() || !is_word_byte(hb[i + pb.len() + 1]);
            if left && right {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn match_after_ws_prefix_ci(s: &str, prefix_ci: &str, suffixes_ci: &[&str]) -> bool {
    let mut pos = 0;
    while let Some(idx) = find_word_ci_pos(s, prefix_ci, pos) {
        let after = idx + prefix_ci.len();
        let tail = s[after..].trim_start();
        if let Some(first) = s[after..].bytes().next() {
            if first.is_ascii_whitespace() {
                for suf in suffixes_ci {
                    let tb = tail.as_bytes();
                    let sb = suf.as_bytes();
                    if tb.len() >= sb.len() && tb[..sb.len()].eq_ignore_ascii_case(sb) {
                        if *suf == "runtime" {
                            // Require word boundary after "runtime" when suffix is exact word.
                            if tb.len() == sb.len() || !is_word_byte(tb[sb.len()]) {
                                return true;
                            }
                        } else {
                            return true;
                        }
                    }
                }
            }
        }
        pos = after;
    }
    false
}

fn match_after_ws_prefix_starts_ci(s: &str, prefix_ci: &str, suffixes_ci: &[&str]) -> bool {
    let mut pos = 0;
    while let Some(idx) = find_word_ci_pos(s, prefix_ci, pos) {
        let after = idx + prefix_ci.len();
        if let Some(first) = s[after..].bytes().next() {
            if first.is_ascii_whitespace() {
                let tail = s[after..].trim_start();
                let tb = tail.as_bytes();
                for suf in suffixes_ci {
                    let sb = suf.as_bytes();
                    if tb.len() >= sb.len() && tb[..sb.len()].eq_ignore_ascii_case(sb) {
                        return true;
                    }
                }
            }
        }
        pos = after;
    }
    false
}

fn find_stale_pattern(s: &str) -> Option<&'static str> {
    let low = s.to_ascii_lowercase();
    if contains_word(s, "PR-B") || contains_word(s, "PR-C") {
        return Some("PR-B/PR-C reference");
    }
    if match_pr_single_letter_ci(s, "tracked in PR-") {
        return Some("tracked in PR");
    }
    if low.contains("pending until conformance refresh") {
        return Some("pending until conformance refresh");
    }
    if low.contains("conformance refresh tracked in pr") {
        return Some("conformance refresh tracked in PR");
    }
    for p in ["pending in PR-", "pending for PR-", "pending until PR-"] {
        if match_pr_single_letter_ci(s, p) {
            return Some("pending in/for/until PR");
        }
    }
    if low.contains("model-corrections entries remain pending") {
        return Some("model-corrections remain pending");
    }
    if contains_word(s, "readyForGoalV13") {
        return Some("stale readyForGoalV13");
    }
    if low.contains("goal v13 clean-core") {
        return Some("stale Goal v13 clean-core runtime handoff");
    }
    None
}

fn find_goal_v14_rt_stale(s: &str) -> Option<&'static str> {
    if match_after_ws_prefix_starts_ci(s, "goal v14", &["clean-core"]) {
        return Some("stale Goal v14 clean-core runtime");
    }
    if match_after_ws_prefix_starts_ci(s, "goal v14", &["runtime-equivalence"]) {
        return Some("stale Goal v14 runtime-equivalence");
    }
    if match_after_ws_prefix_starts_ci(s, "goal v14", &["runtime-handoff", "runtime handoff"]) {
        return Some("stale Goal v14 runtime handoff");
    }
    if match_after_ws_prefix_ci(s, "goal v14", &["runtime"]) {
        return Some("stale Goal v14 runtime");
    }
    if match_after_ws_prefix_starts_ci(s, "goal 14", &["clean-core", "runtime"]) {
        return Some("stale Goal 14 clean-core/runtime");
    }
    None
}

fn has_goal_v14_rt_short(s: &str) -> bool {
    match_after_ws_prefix_starts_ci(s, "goal v14", &["clean-core", "runtime"])
        || match_after_ws_prefix_starts_ci(s, "goal 14", &["clean-core", "runtime"])
}

fn has_stale_pattern(s: &str) -> bool {
    find_stale_pattern(s).is_some() || find_goal_v14_rt_stale(s).is_some()
}

fn is_historical_line(s: &str) -> bool {
    for w in [
        "historical",
        "history",
        "superseded",
        "retained historical",
        "previous",
        "previously",
        "former",
        "formerly",
        "earlier",
        "legacy baseline",
        "prior goal",
        "original goal",
        "before goal v14",
    ] {
        if contains_word_ci(s, w) {
            return true;
        }
    }
    false
}

fn is_rto_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 6
        && s.starts_with("RTO-")
        && b[4].is_ascii_digit()
        && b[5].is_ascii_digit()
}

fn has_blocking_79(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("blocking 79") || low.contains("79-rule")
}

fn has_exchange_gt_50(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("exchange >50")
        || low.contains("exchange > 50")
        || low.contains("above 50 exchange")
}

fn has_limitation(s: &str) -> bool {
    contains_word_ci(s, "limitation") || contains_word_ci(s, "limitations")
}

fn has_proof_debt(s: &str) -> bool {
    contains_word_ci(s, "proof-debt") || contains_word_ci(s, "proof debt")
}

fn has_goal_v14_lean(s: &str) -> bool {
    let mut pos = 0;
    while let Some(idx) = find_word_ci_pos(s, "goal v14", pos) {
        let after = idx + "goal v14".len();
        let slice_end = s[after..]
            .find(['.', ';'])
            .map_or(s.len(), |d| after + d);
        let window = &s[after..slice_end];
        let mut chars = window.char_indices();
        let mut end_idx = window.len();
        if let Some((b_idx, _)) = chars.nth(140) {
            end_idx = b_idx;
        }
        let sub = window[..end_idx].to_ascii_lowercase();
        if sub.contains("lean") || sub.contains("completeness") {
            return true;
        }
        pos = after;
    }
    false
}

fn has_pending_model_corr(s: &str) -> bool {
    s.to_ascii_lowercase().contains("pending model correction")
}

fn has_follow_up_status(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("follow-up") || low.contains("parity") || low.contains("verify")
}

fn has_frozen_or_clean_core(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("frozen runtime") || low.contains("clean-core")
}

fn has_d01_d08_final(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("d-01/d-08 final in conformance")
        || low.contains("d-01/d-08 are final in conformance")
}

fn has_ready_flag_true(s: &str, flag_name: &str) -> bool {
    let mut pos = 0;
    while let Some(idx) = find_word_ci_pos(s, flag_name, pos) {
        let after = idx + flag_name.len();
        if let Some(rest) = s[after..].strip_prefix(':') {
            let trimmed = rest.trim_start();
            let tb = trimmed.as_bytes();
            if tb.len() >= 4
                && tb[..4].eq_ignore_ascii_case(b"true")
                && (tb.len() == 4 || !is_word_byte(tb[4]))
            {
                return true;
            }
        }
        pos = after;
    }
    false
}

fn has_stale_dec_bad(s: &str) -> Option<&'static str> {
    let low = s.to_ascii_lowercase();
    if has_blocking_79(s) {
        return Some("blocking 79|79-rule");
    }
    if has_exchange_gt_50(s) {
        return Some("exchange >50|above 50 exchange");
    }
    if low.contains("goal v13 runtime")
        || low.contains("goal v13 data/runtime")
        || low.contains("goal v13 clean-core")
    {
        return Some("Goal v13 runtime/clean-core");
    }
    if has_goal_v14_rt_short(s) {
        return Some("Goal v14 clean-core/runtime");
    }
    if has_limitation(s) || low.contains("data-handoff") || has_proof_debt(s) {
        return Some("limitation|data-handoff|proof-debt");
    }
    None
}

fn has_reg_bad(s: &str) -> Option<&'static str> {
    let low = s.to_ascii_lowercase();
    if has_limitation(s) {
        return Some("limitation");
    }
    if contains_word_ci(s, "data-gap")
        || contains_word_ci(s, "data gap")
        || contains_word_ci(s, "data-gaps")
        || contains_word_ci(s, "data gaps")
    {
        return Some("data-gap");
    }
    if has_proof_debt(s) {
        return Some("proof-debt");
    }
    if contains_word_ci(s, "formalproofdebt") {
        return Some("formalProofDebt");
    }
    if has_blocking_79(s) {
        return Some("blocking 79|79-rule");
    }
    if has_exchange_gt_50(s) {
        return Some("above 50 exchange");
    }
    if low.contains("not asserted as a documented divergence") {
        return Some("not asserted as a documented divergence");
    }
    if contains_word_ci(s, "unconfirmed") {
        return Some("unconfirmed");
    }
    if contains_word_ci(s, "open-divergence")
        || contains_word_ci(s, "open divergence")
        || contains_word_ci(s, "open-divergences")
        || contains_word_ci(s, "open divergences")
    {
        return Some("open-divergence");
    }
    if contains_word_ci(s, "goal v12")
        || contains_word_ci(s, "goal v13")
        || contains_word_ci(s, "goal 12")
        || contains_word_ci(s, "goal 13")
    {
        return Some("Goal v12/13");
    }
    if has_goal_v14_rt_short(s) {
        return Some("Goal v14 clean-core/runtime");
    }
    if low.contains("no goal v13") {
        return Some("no Goal v13");
    }
    let mut pos = 0usize;
    while let Some(rel) = low[pos..].find("not part of") {
        let idx = pos + rel;
        let after = idx + "not part of".len();
        let dot = low[after..].find('.').map_or(low.len(), |d| after + d);
        let mut lim = (after + 70).min(dot);
        while lim > after && !low.is_char_boundary(lim) {
            lim -= 1;
        }
        if low[after..lim].contains("goal v13") {
            return Some("not part of Goal v13");
        }
        pos = after;
    }
    None
}

fn has_cov_stale(s: &str) -> Option<&'static str> {
    let low = s.to_ascii_lowercase();
    for p in [
        "547 citations",
        "91 open-gap",
        "28 data-verified",
        "51 modeled-invariant",
        "68 audits",
    ] {
        if contains_word_ci(s, p) {
            return Some(p);
        }
    }
    if s.contains("7,385") || contains_word(s, "7385") || s.contains("7,399") || contains_word(s, "7399") {
        return Some("7385/7399");
    }
    if s.contains("5,045") || low.contains("5045 audits") {
        return Some("5045 audits");
    }
    None
}

fn has_goal14_runtime_stale_file(s: &str) -> bool {
    match_after_ws_prefix_starts_ci(
        s,
        "goal v14",
        &["clean-core", "runtime-equivalence", "data-import", "runtime"],
    )
}

fn read_json_err(root: &Path, rel: &str, errors: &mut Vec<String>) -> Option<OVal> {
    let full = root.join(rel);
    if !full.exists() {
        errors.push(format!("missing required file: {rel}"));
        return None;
    }
    match read_ordered_json(&full) {
        Ok(v) => Some(v),
        Err(e) => {
            errors.push(format!("{rel} is not valid JSON: {e}"));
            None
        }
    }
}

fn classify_decisions<'a>(decisions: &'a [OVal]) -> (Vec<&'a OVal>, Vec<&'a OVal>, Vec<&'a OVal>) {
    let mut pending = Vec::new();
    let mut pending_ids: HashSet<&str> = HashSet::new();
    for d in decisions {
        let flag = d.get("doNotTreatAsFinal").and_then(OVal::as_bool) == Some(true);
        let st = d.get("status").and_then(OVal::as_str).unwrap_or("");
        if flag || has_pending_model_corr(st) {
            pending.push(d);
            if let Some(id) = d.get("id").and_then(OVal::as_str) {
                pending_ids.insert(id);
            }
        }
    }
    let mut follow_up = Vec::new();
    let mut fu_ids: HashSet<&str> = HashSet::new();
    for d in decisions {
        let id = d.get("id").and_then(OVal::as_str).unwrap_or("");
        let st = d.get("status").and_then(OVal::as_str).unwrap_or("");
        if !pending_ids.contains(id) && has_follow_up_status(st) {
            follow_up.push(d);
            fu_ids.insert(id);
        }
    }
    let mut open = Vec::new();
    for d in decisions {
        let id = d.get("id").and_then(OVal::as_str).unwrap_or("");
        let st = d.get("status").and_then(OVal::as_str).unwrap_or("");
        if !pending_ids.contains(id)
            && !fu_ids.contains(id)
            && st.to_ascii_lowercase().contains("open")
        {
            open.push(d);
        }
    }
    (pending, follow_up, open)
}

fn same_sorted_strs(a: &[String], b: &[String]) -> bool {
    let mut sa = a.to_vec();
    let mut sb = b.to_vec();
    sa.sort();
    sb.sort();
    sa == sb
}

fn scan_stale_text(rel: &str, text: &str, errors: &mut Vec<String>) {
    let lines = split_crlf_lines(text);
    let mut heading_stack: Vec<String> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed_hashes = line.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&trimmed_hashes)
            && line
                .as_bytes()
                .get(trimmed_hashes)
                .is_some_and(|b| b.is_ascii_whitespace())
        {
            heading_stack.truncate(trimmed_hashes - 1);
            while heading_stack.len() < trimmed_hashes - 1 {
                heading_stack.push(String::new());
            }
            heading_stack.push((*line).to_string());
        }
        let preview: String = line.trim().chars().take(140).collect();
        if let Some(pat) = find_stale_pattern(line) {
            errors.push(format!(
                "{rel}:{} stale wording ({pat}): {preview}",
                idx + 1
            ));
        }
        let historical =
            is_historical_line(line) || heading_stack.iter().any(|h| is_historical_line(h));
        if !historical {
            if let Some(pat) = find_goal_v14_rt_stale(line) {
                errors.push(format!(
                    "{rel}:{} stale wording ({pat}; Goal v15 is the runtime goal; Goal v14 wording allowed only in explicitly historical context): {preview}",
                    idx + 1
                ));
            }
        }
    }
}

fn collect_strings(value: &OVal, prefix: &str, out: &mut Vec<(String, String)>) {
    match value {
        OVal::Str(s) => out.push((prefix.to_string(), s.clone())),
        OVal::Arr(arr) => {
            for (i, v) in arr.iter().enumerate() {
                collect_strings(v, &format!("{prefix}[{i}]"), out);
            }
        }
        OVal::Obj(entries) => {
            for (k, v) in entries {
                let child = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                collect_strings(v, &child, out);
            }
        }
        _ => {}
    }
}

struct LeanInfo {
    counts: HashMap<&'static str, i64>,
    unbridged_bridgeable_now: i64,
}

fn lean_matrix_counts(lc: &OVal, errors: &mut Vec<String>) -> Option<LeanInfo> {
    let rows = lc
        .get("rules")
        .and_then(OVal::as_arr)
        .or_else(|| lc.get("rows").and_then(OVal::as_arr));
    let Some(rows) = rows else {
        errors.push("lean-completeness-matrix.json: rules/rows array missing".into());
        return None;
    };
    if rows.len() != 316 {
        errors.push(format!(
            "lean-completeness-matrix.json: expected 316 classified rules; found {}",
            rows.len()
        ));
    }
    let mut ids: HashSet<&str> = HashSet::new();
    let mut counts: HashMap<&'static str, i64> = LEAN_CLASSIFICATIONS
        .iter()
        .map(|&k| (k, 0))
        .collect();
    let mut unbridged = 0i64;
    for row in rows {
        let rid = row
            .get("ruleId")
            .and_then(OVal::as_str)
            .or_else(|| row.get("id").and_then(OVal::as_str));
        let w = format!("lean-completeness-matrix.json[{}]", rid.unwrap_or("?"));
        if !row.is_obj() {
            errors.push(format!("{w}: row must be an object"));
            continue;
        }
        match rid {
            Some(r) if !r.is_empty() => {
                if !ids.insert(r) {
                    errors.push(format!("{w}: duplicate ruleId"));
                }
            }
            _ => errors.push(format!("{w}: missing ruleId")),
        }
        let cls = row.get("classification").and_then(OVal::as_str).unwrap_or("");
        if let Some(slot) = counts.get_mut(cls) {
            *slot += 1;
        } else {
            errors.push(format!(
                "{w}: invalid classification {}",
                row.get("classification")
                    .map(format_js_json_compact)
                    .unwrap_or_else(|| "undefined".into())
            ));
        }
        let reason = row
            .get("reason")
            .or_else(|| row.get("rationale"))
            .or_else(|| row.get("explanation"))
            .and_then(OVal::as_str)
            .unwrap_or("");
        if reason.trim().is_empty() {
            errors.push(format!("{w}: missing reason/rationale"));
        }
        if cls == "runtime-dependent-bridge" {
            let rto_id = row
                .get("rtoId")
                .and_then(OVal::as_str)
                .or_else(|| row.get("rto").and_then(|r| r.get("id")).and_then(OVal::as_str))
                .or_else(|| {
                    row.get("rtoIds")
                        .and_then(OVal::as_arr)
                        .and_then(|a| a.first())
                        .and_then(OVal::as_str)
                });
            if !rto_id.is_some_and(is_rto_id) {
                errors.push(format!("{w}: runtime-dependent-bridge must cite an RTO group"));
            }
        }
        if cls == "bridgeable-now" {
            let ev = row.get("bridgedNow").and_then(OVal::as_bool) == Some(true)
                || row
                    .get("bridge")
                    .and_then(|b| b.get("existingBridge"))
                    .and_then(OVal::as_bool)
                    == Some(true)
                || row
                    .get("bridgeModule")
                    .and_then(OVal::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
                || matches!(
                    row.get("bridgeStatus").and_then(OVal::as_str),
                    Some("proven" | "runtime-equivalence")
                )
                || matches!(
                    row.get("refinementStatus").and_then(OVal::as_str),
                    Some("proven" | "runtime-equivalence")
                );
            if !ev {
                unbridged += 1;
                errors.push(format!(
                    "{w}: bridgeable-now has no bridge evidence (unbridged bridgeable-now)"
                ));
            }
        }
        if cls == "policy" {
            let pt = format!(
                "{reason} {} {}",
                row.get("policyRationale").map(OVal::js_to_string).unwrap_or_default(),
                row.get("policyReference").map(OVal::js_to_string).unwrap_or_default()
            )
            .to_ascii_lowercase();
            let ok = [
                "policy",
                "l2solo",
                "configurable",
                "extension",
                "non-c4",
                "product",
                "simulation",
            ]
            .iter()
            .any(|k| pt.contains(k));
            if !ok {
                errors.push(format!("{w}: policy classification must cite policy rationale"));
            }
        }
        if matches!(
            row.get("leanLayerStatus").and_then(OVal::as_str),
            Some("none" | "partial" | "unsupported")
        ) && cls == "lean-model-complete"
        {
            errors.push(format!(
                "{w}: lean-model-complete contradicts {} Lean layer",
                row.get("leanLayerStatus").and_then(OVal::as_str).unwrap_or("")
            ));
        }
    }
    if ids.len() != 316 {
        errors.push(format!(
            "lean-completeness-matrix.json: expected 316 unique rule ids; found {}",
            ids.len()
        ));
    }
    let sum: i64 = counts.values().sum();
    if sum != 316 {
        errors.push(format!(
            "lean-completeness-matrix.json: classification counts sum to {sum} (must be 316)"
        ));
    }
    let explicit = lc
        .get("counts")
        .and_then(|c| {
            c.get("classification").or_else(|| {
                if c.get("policy").and_then(OVal::as_f64).is_some() {
                    Some(c)
                } else {
                    None
                }
            })
        })
        .or_else(|| lc.get("classification"))
        .or_else(|| lc.get("summary").and_then(|s| s.get("classificationCounts")));
    if let Some(exp) = explicit.filter(|v| v.is_obj()) {
        for &k in &LEAN_CLASSIFICATIONS {
            if let Some(ev) = exp.get(k) {
                if ev.as_i64() != Some(counts[k]) {
                    errors.push(format!(
                        "lean-completeness-matrix.json: declared classification.{k}={} disagrees with derived {}",
                        format_js_json_compact(ev),
                        counts[k]
                    ));
                }
            }
        }
    }
    if lc.get("pureLeanGapsRemaining").and_then(OVal::as_i64) != Some(0) {
        errors.push(format!(
            "lean-completeness-matrix.json: pureLeanGapsRemaining must be 0; got {}",
            lc.get("pureLeanGapsRemaining")
                .map(format_js_json_compact)
                .unwrap_or_else(|| "undefined".into())
        ));
    }
    if let Some(gaps) = lc.get("pureLeanGaps").and_then(OVal::as_arr) {
        for g in gaps {
            let closed = g.get("closed").and_then(OVal::as_bool) == Some(true)
                || g.get("status").and_then(OVal::as_str) == Some("closed");
            if !closed {
                errors.push(format!(
                    "lean-completeness-matrix.json: pureLeanGap {} is not closed",
                    g.get("id")
                        .map(format_js_json_compact)
                        .unwrap_or_else(|| "undefined".into())
                ));
            }
        }
    }
    if lc.get("p3Closed").and_then(OVal::as_i64) != Some(3) {
        errors.push("lean-completeness-matrix.json: p3Closed must be 3".into());
    }
    if lc.get("fakeBridges").and_then(OVal::as_i64) != Some(0) {
        errors.push("lean-completeness-matrix.json: fakeBridges must be 0".into());
    }
    if let Some(rc) = lc.get("rtoCoverage").filter(|v| v.is_obj()) {
        let g = rc.get("rtoGroups").or_else(|| rc.get("groupCount"));
        if let Some(gv) = g {
            if gv.as_u64() != Some(RTO_GROUP_COUNT as u64) {
                errors.push("lean-completeness-matrix.json: rtoCoverage.rtoGroups must be 10".into());
            }
        }
        if let Some(rv) = rc.get("ruleIds") {
            if rv.as_u64() != Some(RTO_RULE_ID_COUNT as u64) {
                errors.push("lean-completeness-matrix.json: rtoCoverage.ruleIds must be 273".into());
            }
        }
    }
    Some(LeanInfo {
        counts,
        unbridged_bridgeable_now: unbridged,
    })
}

struct HandoffInfo {
    group_ids: HashSet<String>,
    union: HashSet<String>,
}

fn handoff_rule_sets(handoff: &OVal, errors: &mut Vec<String>) -> Option<HandoffInfo> {
    if !handoff.is_obj() {
        errors.push("lean-to-rust-handoff.json: root must be an object".into());
        return None;
    }
    if handoff.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        errors.push("lean-to-rust-handoff.json: schemaVersion must be 1".into());
    }
    if handoff.get("schema").and_then(OVal::as_str) != Some("c4-lean-to-rust-handoff/v1") {
        errors.push("lean-to-rust-handoff.json: schema must be c4-lean-to-rust-handoff/v1".into());
    }
    if handoff.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) {
        errors.push("lean-to-rust-handoff.json: readyForGoalV15 must be true".into());
    }
    if let Some(rfr) = handoff.get("readyForRuntime") {
        if rfr.as_bool() != Some(true) {
            errors.push("lean-to-rust-handoff.json: readyForRuntime must be true when present".into());
        }
    }
    let groups = handoff
        .get("rtoGroups")
        .and_then(OVal::as_arr)
        .unwrap_or(&[]);
    if groups.len() != RTO_GROUP_COUNT {
        errors.push(format!(
            "lean-to-rust-handoff.json: rtoGroups must contain 10 RTO groups; got {}",
            groups.len()
        ));
    }
    let mut group_ids = HashSet::new();
    let mut union = HashSet::new();
    for g in groups {
        if !g.is_obj() {
            errors.push("lean-to-rust-handoff.json: invalid rtoGroup entry".into());
            continue;
        }
        let gid = g.get("id").and_then(OVal::as_str).unwrap_or("");
        if !is_rto_id(gid) {
            errors.push(format!(
                "lean-to-rust-handoff.json: invalid RTO group id {}",
                g.get("id")
                    .map(format_js_json_compact)
                    .unwrap_or_else(|| "undefined".into())
            ));
        } else if !group_ids.insert(gid.to_string()) {
            errors.push(format!(
                "lean-to-rust-handoff.json: duplicate RTO group {gid}"
            ));
        }
        let Some(rids) = g.get("ruleIds").and_then(OVal::as_arr) else {
            errors.push(format!(
                "lean-to-rust-handoff.json: group {gid} ruleIds must be non-empty"
            ));
            continue;
        };
        if rids.is_empty() {
            errors.push(format!(
                "lean-to-rust-handoff.json: group {gid} ruleIds must be non-empty"
            ));
            continue;
        }
        for rid in rids {
            if let Some(s) = rid.as_str() {
                union.insert(s.to_string());
            }
        }
    }
    if union.len() != RTO_RULE_ID_COUNT {
        errors.push(format!(
            "lean-to-rust-handoff.json: rtoGroups ruleIds union must be 273 unique ids; got {}",
            union.len()
        ));
    }
    if let Some(top) = handoff.get("ruleIds").and_then(OVal::as_arr) {
        let top_set: HashSet<String> = top.iter().filter_map(|v| v.as_str().map(String::from)).collect();
        if top.len() != RTO_RULE_ID_COUNT || top_set.len() != RTO_RULE_ID_COUNT {
            errors.push(format!(
                "lean-to-rust-handoff.json: top-level ruleIds must be 273 unique ids; got {}/{}",
                top.len(),
                top_set.len()
            ));
        }
        if union.len() == RTO_RULE_ID_COUNT
            && top_set.len() == RTO_RULE_ID_COUNT
            && top_set != union
        {
            errors.push(
                "lean-to-rust-handoff.json: top-level ruleIds set differs from rtoGroups union"
                    .into(),
            );
        }
    } else {
        errors.push("lean-to-rust-handoff.json: ruleIds must be an array".into());
    }
    let rules = handoff.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    if rules.len() != RTO_RULE_ID_COUNT {
        errors.push(format!(
            "lean-to-rust-handoff.json: rules must contain 273 entries; got {}",
            rules.len()
        ));
    }
    let rule_set: HashSet<String> = rules
        .iter()
        .filter_map(|r| r.get("ruleId").and_then(OVal::as_str).filter(|s| !s.is_empty()).map(String::from))
        .collect();
    if rule_set.len() != RTO_RULE_ID_COUNT {
        errors.push(format!(
            "lean-to-rust-handoff.json: rules must contain 273 unique ruleIds; got {}",
            rule_set.len()
        ));
    }
    if rule_set.len() == RTO_RULE_ID_COUNT
        && union.len() == RTO_RULE_ID_COUNT
        && rule_set != union
    {
        errors.push("lean-to-rust-handoff.json: rules ruleId set differs from rtoGroups union".into());
    }
    if let Some(c) = handoff.get("counts").filter(|v| v.is_obj()) {
        if c.get("rtoGroups").is_some_and(|v| v.as_u64() != Some(RTO_GROUP_COUNT as u64)) {
            errors.push("lean-to-rust-handoff.json: counts.rtoGroups must be 10".into());
        }
        if c.get("ruleIds").is_some_and(|v| v.as_u64() != Some(RTO_RULE_ID_COUNT as u64)) {
            errors.push("lean-to-rust-handoff.json: counts.ruleIds must be 273".into());
        }
        if c.get("uniqueRuleIds").is_some_and(|v| v.as_u64() != Some(RTO_RULE_ID_COUNT as u64)) {
            errors.push("lean-to-rust-handoff.json: counts.uniqueRuleIds must be 273".into());
        }
    }
    Some(HandoffInfo { group_ids, union })
}

fn validate_lean_completeness_and_handoff(root: &Path, errors: &mut Vec<String>) {
    let dec_rel = "verification/c4/runtime-target-decisions.json";
    let mat_rel = "verification/c4/runtime-target-matrix.json";
    let lc_rel = "verification/c4/lean-completeness-matrix.json";
    let ho_rel = "verification/c4/lean-to-rust-handoff.json";

    let decisions = read_json_err(root, dec_rel, errors);
    let matrix = read_json_err(root, mat_rel, errors);
    let lc = if !root.join(lc_rel).exists() {
        errors.push(format!("missing required file: {lc_rel} (Goal v14 Lean completeness matrix)"));
        None
    } else {
        read_json_err(root, lc_rel, errors)
    };
    let handoff = if !root.join(ho_rel).exists() {
        errors.push(format!("missing required file: {ho_rel} (Goal v15 Lean-to-Rust handoff pack)"));
        None
    } else {
        read_json_err(root, ho_rel, errors)
    };

    let lc_info = lc.as_ref().and_then(|v| lean_matrix_counts(v, errors));
    let h_info = handoff.as_ref().and_then(|v| handoff_rule_sets(v, errors));

    let exp_rto_groups: Vec<&OVal> = decisions
        .as_ref()
        .and_then(|d| d.get("runtimeEquivalenceObligations"))
        .and_then(OVal::as_arr)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let mut exp_rto_ids: HashSet<String> = HashSet::new();
    for o in &exp_rto_groups {
        for rid in o.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(s) = rid.as_str() {
                exp_rto_ids.insert(s.to_string());
            }
        }
    }

    if let Some(d) = &decisions {
        if d.get("readyForGoalV14").and_then(OVal::as_bool) != Some(true) {
            errors.push(format!("{dec_rel}: readyForGoalV14 must be true (Lean-completeness readiness)"));
        }
        if d.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) {
            errors.push(format!("{dec_rel}: readyForGoalV15 must be true (Goal v15 runtime readiness)"));
        }
        match d.get("leanCompleteness").filter(|v| v.is_obj()) {
            None => errors.push(format!("{dec_rel}: leanCompleteness must be present")),
            Some(dlc) => {
                if !matches!(dlc.get("status").and_then(OVal::as_str), Some("lean-complete" | "lean-maximal")) {
                    errors.push(format!("{dec_rel}: leanCompleteness.status must be lean-complete or lean-maximal"));
                }
                if dlc.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) {
                    errors.push(format!("{dec_rel}: leanCompleteness.readyForGoalV15 must be true"));
                }
                if dlc.get("totalRules").and_then(OVal::as_i64) != Some(316) {
                    errors.push(format!("{dec_rel}: leanCompleteness.totalRules must be 316"));
                }
                if dlc.get("pureLeanGapsRemaining").and_then(OVal::as_i64) != Some(0) {
                    errors.push(format!("{dec_rel}: leanCompleteness.pureLeanGapsRemaining must be 0"));
                }
                if dlc.get("p3Closed").and_then(OVal::as_i64) != Some(3) {
                    errors.push(format!("{dec_rel}: leanCompleteness.p3Closed must be 3"));
                }
                if dlc.get("fakeBridges").and_then(OVal::as_i64) != Some(0) {
                    errors.push(format!("{dec_rel}: leanCompleteness.fakeBridges must be 0"));
                }
                if dlc.get("rtoGroups").and_then(OVal::as_u64) != Some(RTO_GROUP_COUNT as u64) {
                    errors.push(format!("{dec_rel}: leanCompleteness.rtoGroups must be 10"));
                }
                if dlc.get("rtoRuleIds").and_then(OVal::as_u64) != Some(RTO_RULE_ID_COUNT as u64) {
                    errors.push(format!("{dec_rel}: leanCompleteness.rtoRuleIds must be 273"));
                }
                if dlc.get("unbridgedBridgeableNow").and_then(OVal::as_i64) != Some(0) {
                    errors.push(format!("{dec_rel}: leanCompleteness.unbridgedBridgeableNow must be 0"));
                }
                if let (Some(info), Some(cls)) = (&lc_info, dlc.get("classification").filter(|v| v.is_obj())) {
                    for &k in &LEAN_CLASSIFICATIONS {
                        if cls.get(k).and_then(OVal::as_i64) != Some(info.counts[k]) {
                            errors.push(format!(
                                "{dec_rel}: leanCompleteness.classification.{k} disagrees with lean-completeness-matrix derived {}",
                                info.counts[k]
                            ));
                        }
                    }
                }
            }
        }
        if exp_rto_groups.len() != RTO_GROUP_COUNT {
            errors.push(format!(
                "{dec_rel}: runtimeEquivalenceObligations must contain 10 RTO groups; found {}",
                exp_rto_groups.len()
            ));
        }
        if exp_rto_ids.len() != RTO_RULE_ID_COUNT {
            errors.push(format!(
                "{dec_rel}: runtimeEquivalenceObligations must cover 273 unique rule ids; found {}",
                exp_rto_ids.len()
            ));
        }
        for &f in &ZERO_FIELDS {
            if d.get(f).and_then(OVal::as_f64) != Some(0.0) {
                errors.push(format!("{dec_rel}: {f} must be numeric 0"));
            }
        }
        if d.get("status").and_then(OVal::as_str) != Some("reference-perfect") {
            errors.push(format!("{dec_rel}: status must be reference-perfect"));
        }
        if d.get("readyForRuntime").and_then(OVal::as_bool) != Some(true) {
            errors.push(format!("{dec_rel}: readyForRuntime must be true"));
        }
    }

    if let Some(m) = &matrix {
        if m.get("readyForGoalV14").and_then(OVal::as_bool) != Some(true) {
            errors.push(format!("{mat_rel}: readyForGoalV14 must be true"));
        }
        if m.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) {
            errors.push(format!("{mat_rel}: readyForGoalV15 must be true"));
        }
        if m.get("status").and_then(OVal::as_str) != Some("reference-perfect") {
            errors.push(format!("{mat_rel}: status must be reference-perfect"));
        }
        for &f in &ZERO_FIELDS {
            if m.get(f).and_then(OVal::as_f64) != Some(0.0) {
                errors.push(format!("{mat_rel}: {f} must be numeric 0"));
            }
        }
        match m.get("leanCompleteness").filter(|v| v.is_obj()) {
            None => errors.push(format!("{mat_rel}: leanCompleteness must be present")),
            Some(mlc) => {
                if let Some(dlc) = decisions.as_ref().and_then(|d| d.get("leanCompleteness")) {
                    if format_js_json_compact(mlc) != format_js_json_compact(dlc) {
                        errors.push(format!("{mat_rel}: leanCompleteness differs from decisions.leanCompleteness"));
                    }
                }
            }
        }
        if let (Some(rules), Some(hi)) = (m.get("rules").and_then(OVal::as_arr), &h_info) {
            for r in rules {
                if r.get("status").and_then(OVal::as_str) == Some("runtime-handoff") {
                    if let Some(rid) = r.get("ruleId").and_then(OVal::as_str) {
                        if !hi.union.contains(rid) {
                            errors.push(format!(
                                "lean-to-rust-handoff.json: runtime-handoff rule {rid} not covered by RTO groups"
                            ));
                        }
                    }
                }
            }
        }
    }

    if let Some(hi) = &h_info {
        if exp_rto_ids.len() == RTO_RULE_ID_COUNT {
            for id in &exp_rto_ids {
                if !hi.union.contains(id) {
                    errors.push(format!("lean-to-rust-handoff.json: missing RTO rule id {id} from decisions"));
                }
            }
            for id in &hi.union {
                if !exp_rto_ids.contains(id) {
                    errors.push(format!("lean-to-rust-handoff.json: extra RTO rule id {id} not in decisions"));
                }
            }
            for o in &exp_rto_groups {
                if let Some(id) = o.get("id").and_then(OVal::as_str) {
                    if !hi.group_ids.contains(id) {
                        errors.push(format!("lean-to-rust-handoff.json: missing RTO group {id}"));
                    }
                }
            }
            for g in &hi.group_ids {
                if !exp_rto_groups.iter().any(|o| o.get("id").and_then(OVal::as_str) == Some(g.as_str())) {
                    errors.push(format!("lean-to-rust-handoff.json: extra RTO group {g}"));
                }
            }
        }
    }
    if let Some(d) = &decisions {
        if d.get("leanCompleteness")
            .and_then(|dlc| dlc.get("readyForGoalV15"))
            .and_then(OVal::as_bool)
            != Some(true)
        {
            errors.push("readyForGoalV15 gate: decisions.leanCompleteness.readyForGoalV15 must be true".into());
        }
        if d.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) {
            errors.push("readyForGoalV15 gate: not ready (decisions.readyForGoalV15 false)".into());
        }
    }
    if let Some(info) = &lc_info {
        if info.unbridged_bridgeable_now != 0 {
            errors.push(format!(
                "readyForGoalV15 gate: {} unbridged bridgeable-now rule(s) remain",
                info.unbridged_bridgeable_now
            ));
        }
        if let Some(dv) = decisions
            .as_ref()
            .and_then(|d| d.get("leanCompleteness"))
            .and_then(|dlc| dlc.get("unbridgedBridgeableNow"))
            .and_then(OVal::as_i64)
        {
            if dv != info.unbridged_bridgeable_now {
                errors.push("readyForGoalV15 gate: decisions unbridgedBridgeableNow disagrees with lean-completeness-matrix".into());
            }
        }
    }
    if let Some(m) = &matrix {
        if m.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) {
            errors.push("readyForGoalV15 gate: not ready (matrix.readyForGoalV15 false)".into());
        }
    }
    if handoff.is_none() {
        errors.push("readyForGoalV15 gate: handoff pack missing".into());
    }
    if lc.is_none() {
        errors.push("readyForGoalV15 gate: lean-completeness-matrix missing".into());
    }
}

fn walk_lean_files(root: &Path, rel_dir: &str, hits: &mut Vec<String>) {
    let full = root.join(rel_dir);
    let Ok(rd) = fs::read_dir(&full) else {
        return;
    };
    let mut ents: Vec<_> = rd.filter_map(Result::ok).collect();
    ents.sort_by_key(|e| e.file_name());
    for ent in ents {
        let name = ent.file_name().to_string_lossy().to_string();
        let rel = format!("{rel_dir}/{name}");
        let p = ent.path();
        if p.is_dir() {
            walk_lean_files(root, &rel, hits);
        } else if name.ends_with(".lean") {
            if let Ok(text) = fs::read_to_string(&p) {
                if has_goal14_runtime_stale_file(&text) {
                    hits.push(rel);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReferenceStatusResult {
    pub ok: bool,
    pub errors: Vec<String>,
    pub notes: Vec<String>,
}

pub fn run_reference_status_check(root: &Path) -> ReferenceStatusResult {
    let mut errors = Vec::new();
    let mut notes = Vec::new();

    // 1. Stale wording scan over current-truth files.
    for rel in CORE_FILES.iter().chain(EXTRA_SCAN_FILES.iter()).copied() {
        if rel.is_empty() {
            continue;
        }
        let full = root.join(rel);
        if !full.exists() {
            if CORE_FILES.contains(&rel) {
                errors.push(format!("missing required file: {rel}"));
            }
            continue;
        }
        match fs::read_to_string(&full) {
            Ok(text) => scan_stale_text(rel, &text, &mut errors),
            Err(e) => errors.push(format!("cannot read {rel}: {e}")),
        }
    }

    // 2. DEC register current statuses.
    if let Some(divergences) = read_json_err(root, "verification/c4/reference-divergences.json", &mut errors) {
        let decisions = divergences
            .get("decisionRegister")
            .and_then(OVal::as_arr)
            .unwrap_or(&[]);
        if decisions.len() != 29 {
            errors.push(format!(
                "reference-divergences.json decisionRegister must contain 29 decisions (DEC-1..DEC-29), found {}",
                decisions.len()
            ));
        }
        let mut by_id: HashMap<&str, &OVal> = HashMap::new();
        for d in decisions {
            if let Some(id) = d.get("id").and_then(OVal::as_str) {
                by_id.insert(id, d);
            }
        }
        for n in 1..=29 {
            let key = format!("DEC-{n}");
            if !by_id.contains_key(key.as_str()) {
                errors.push(format!("reference-divergences.json decisionRegister missing {key}"));
            }
        }
        for &(dec_id, model_dec) in &OWNED_DECISIONS {
            let Some(&entry) = by_id.get(dec_id) else {
                continue;
            };
            let st = entry.get("status").and_then(OVal::as_str).unwrap_or("");
            let tp = entry.get("topic").and_then(OVal::as_str).unwrap_or("");
            if has_stale_pattern(st) || has_stale_pattern(tp) {
                errors.push(format!("{dec_id} status/topic still contains stale PR/pending wording"));
            }
            if !st.to_ascii_lowercase().contains("final in conformance") {
                errors.push(format!("{dec_id} status must state final in conformance ({model_dec} final; current truth)"));
            }
            if !st.to_ascii_lowercase().contains("pending count 0") {
                errors.push(format!("{dec_id} status must state pending count 0 (model correction finalized)"));
            }
            if !has_frozen_or_clean_core(st) {
                errors.push(format!("{dec_id} status must record the frozen-runtime/clean-core handoff (current-vs-frozen consistency)"));
            }
            if !contains_word_ci(st, "goal v15") {
                errors.push(format!("{dec_id} status must name the Goal v15 one-pass clean-core runtime handoff (Goal v14 Lean-complete reference-perfect)"));
            }
        }
        for entry in decisions {
            let id = entry.get("id").and_then(OVal::as_str).unwrap_or("DEC");
            let st = entry.get("status").and_then(OVal::as_str).unwrap_or("");
            let tp = entry.get("topic").and_then(OVal::as_str).unwrap_or("");
            if !contains_word_ci(st, "goal v15") {
                errors.push(format!("{id} status must name the Goal v15 one-pass clean-core runtime handoff"));
            }
            if let Some(hit) = has_stale_dec_bad(&format!("{st} {tp}")) {
                errors.push(format!("{id} status/topic contains stale/forbidden current wording ({hit})"));
            }
        }
        if let Some(c) = divergences.get("counts") {
            if let Some(cd) = c.get("decisions").and_then(OVal::as_u64) {
                if cd != decisions.len() as u64 {
                    errors.push("reference-divergences.json counts.decisions disagrees with decisionRegister length".into());
                }
            }
            if let (Some(divs), Some(cd)) = (
                divergences.get("divergences").and_then(OVal::as_arr),
                c.get("divergences").and_then(OVal::as_u64),
            ) {
                if cd != divs.len() as u64 {
                    errors.push("reference-divergences.json counts.divergences disagrees with divergences length".into());
                }
            }
        }
        notes.push("DEC register: 29 decisions; DEC-12/13/18/25/26 final/current with Goal v15 one-pass clean-core runtime handoff".into());
    }

    // 3. model-corrections.json.
    let model_corrections = read_json_err(root, "verification/c4/conformance/model-corrections.json", &mut errors);
    let mut mc_decisions_owned: Vec<OVal> = Vec::new();
    let mut mc_pending_ids: Vec<String> = Vec::new();
    let mut mc_fu_ids: Vec<String> = Vec::new();
    let mut mc_open_ids: Vec<String> = Vec::new();
    if let Some(mc) = &model_corrections {
        let bn = mc.get("baselineNote").and_then(OVal::as_str).unwrap_or("");
        if has_stale_pattern(bn) {
            errors.push("model-corrections.json baselineNote contains stale wording".into());
        }
        if !bn.to_ascii_lowercase().contains("reference-perfect") {
            errors.push("model-corrections.json baselineNote must state reference-perfect".into());
        }
        if !has_goal_v14_lean(bn) {
            errors.push("model-corrections.json baselineNote must state the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization baseline".into());
        }
        if !contains_word_ci(bn, "goal v15") {
            errors.push("model-corrections.json baselineNote must state the Goal v15 one-pass clean-core runtime handoff".into());
        }
        let mc_decs = mc.get("decisions").and_then(OVal::as_arr).unwrap_or(&[]);
        mc_decisions_owned = mc_decs.to_vec();
        let mut by_id: HashMap<&str, &OVal> = HashMap::new();
        for d in mc_decs {
            if let Some(id) = d.get("id").and_then(OVal::as_str) {
                by_id.insert(id, d);
            }
        }
        for &id in &FINAL_CORRECTION_IDS {
            let Some(&d) = by_id.get(id) else {
                errors.push(format!("model-corrections.json missing {id}"));
                continue;
            };
            let st = d.get("status").and_then(OVal::as_str).unwrap_or("");
            let sum = d.get("summary").and_then(OVal::as_str).unwrap_or("");
            if d.get("doNotTreatAsFinal").and_then(OVal::as_bool) != Some(false) {
                errors.push(format!("{id} must have doNotTreatAsFinal=false (final in conformance)"));
            }
            if !st.to_ascii_lowercase().contains("final") {
                errors.push(format!("{id} status must state final"));
            }
            if has_pending_model_corr(st) || has_stale_pattern(st) || has_stale_pattern(sum) {
                errors.push(format!("{id} still contains stale pending/PR wording"));
            }
            if !has_frozen_or_clean_core(sum) {
                errors.push(format!("{id} summary must keep frozen-runtime/clean-core follow-up wording"));
            }
            if !contains_word_ci(sum, "goal v15") {
                errors.push(format!("{id} summary must name the Goal v15 one-pass clean-core runtime handoff"));
            }
        }
        let (pending, follow_up, open) = classify_decisions(mc_decs);
        mc_pending_ids = pending.iter().filter_map(|d| d.get("id").and_then(OVal::as_str).map(String::from)).collect();
        mc_fu_ids = follow_up.iter().filter_map(|d| d.get("id").and_then(OVal::as_str).map(String::from)).collect();
        mc_open_ids = open.iter().filter_map(|d| d.get("id").and_then(OVal::as_str).map(String::from)).collect();
        for d in mc_decs {
            let id = d.get("id").and_then(OVal::as_str).unwrap_or("model correction");
            let st = d.get("status").and_then(OVal::as_str).unwrap_or("");
            let sum = d.get("summary").and_then(OVal::as_str).unwrap_or("");
            let combined = format!("{st} {sum}");
            if has_limitation(&combined)
                || combined.to_ascii_lowercase().contains("data-handoff")
                || combined.to_ascii_lowercase().contains("formal proof debt")
                || has_proof_debt(&combined)
                || contains_word_ci(&combined, "goal v12")
            {
                errors.push(format!("{id} status/summary contains stale limitation/data-handoff/proof-debt/Goal v12 wording"));
            }
            if !contains_word_ci(&combined, "goal v15") {
                errors.push(format!("{id} status/summary must name the Goal v15 one-pass clean-core runtime handoff"));
            }
            let is_pf = d.get("doNotTreatAsFinal").and_then(OVal::as_bool) == Some(true);
            let is_ps = has_pending_model_corr(st);
            if is_pf != is_ps {
                errors.push(format!("{id} has doNotTreatAsFinal={is_pf} but pending-model-correction status={is_ps} (must agree)"));
            }
            if contains_word_ci(st, "final") && (is_pf || is_ps) {
                errors.push(format!("{id} is marked final but still carries pending-model-correction wording"));
            }
            if has_stale_pattern(st) || has_stale_pattern(sum) {
                errors.push(format!("{id} status/summary contains stale PR/pending/Goal-v12/13/Goal-v14-runtime/readyForGoalV13 wording"));
            }
        }
        if !mc_pending_ids.is_empty() {
            errors.push(format!("model-corrections.json pending model corrections must be none in reference-perfect; found {}", mc_pending_ids.join("/")));
        }
        if !mc_fu_ids.is_empty() {
            errors.push(format!("model-corrections.json follow-up decisions must be none in reference-perfect; found {}", mc_fu_ids.join("/")));
        }
        if !mc_open_ids.is_empty() {
            errors.push(format!("model-corrections.json open decisions must be none in reference-perfect; found {}", mc_open_ids.join("/")));
        }
        let rule_index = mc.get("ruleIndex").and_then(OVal::as_obj).unwrap_or(&[]);
        for d in mc_decs {
            let did = d.get("id").and_then(OVal::as_str).unwrap_or("");
            let dst = d.get("status").and_then(OVal::as_str).unwrap_or("");
            let dp = d.get("doNotTreatAsFinal").is_some_and(OVal::js_truthy);
            for rid_v in d.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
                let Some(rid) = rid_v.as_str() else { continue };
                let entries = rule_index.iter().find(|(k, _)| k == rid).and_then(|(_, v)| v.as_arr()).unwrap_or(&[]);
                match entries.iter().find(|e| e.get("id").and_then(OVal::as_str) == Some(did)) {
                    None => errors.push(format!("model-corrections.json ruleIndex missing {rid} -> {did}")),
                    Some(m) => {
                        if m.get("status").and_then(OVal::as_str).unwrap_or("") != dst
                            || m.get("doNotTreatAsFinal").is_some_and(OVal::js_truthy) != dp
                        {
                            errors.push(format!("model-corrections.json ruleIndex entry {rid} -> {did} disagrees with decision status/flags"));
                        }
                    }
                }
            }
        }
        for (rid, ev) in rule_index {
            let Some(entries) = ev.as_arr().filter(|a| !a.is_empty()) else {
                errors.push(format!("model-corrections.json ruleIndex entry {rid} must be a non-empty array"));
                continue;
            };
            for e in entries {
                let eid = e.get("id").and_then(OVal::as_str).unwrap_or("");
                let Some(&d) = by_id.get(eid) else {
                    errors.push(format!("model-corrections.json ruleIndex references unknown decision {eid} for rule {rid}"));
                    continue;
                };
                let has_rule = d
                    .get("rules")
                    .and_then(OVal::as_arr)
                    .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(rid.as_str())));
                if !has_rule {
                    errors.push(format!("model-corrections.json ruleIndex lists rule {rid} under {eid} but decision.rules does not include it"));
                }
                if e.get("status").and_then(OVal::as_str).unwrap_or("") != d.get("status").and_then(OVal::as_str).unwrap_or("")
                    || e.get("doNotTreatAsFinal").is_some_and(OVal::js_truthy)
                        != d.get("doNotTreatAsFinal").is_some_and(OVal::js_truthy)
                {
                    errors.push(format!("model-corrections.json ruleIndex entry {rid} -> {eid} disagrees with decision status/flags"));
                }
            }
        }
        let fmt_ids = |v: &[String]| if v.is_empty() { "none".to_string() } else { v.join("/") };
        notes.push(format!(
            "model corrections: pending={}, follow-up={}, open={} (all none), ruleIndex consistent",
            fmt_ids(&mc_pending_ids),
            fmt_ids(&mc_fu_ids),
            fmt_ids(&mc_open_ids)
        ));
    }

    // 4. rule-registry.json & coverage-matrix.json string scans.
    if root.join("verification/c4/rule-registry.json").exists() {
        if let Some(reg) = read_json_err(root, "verification/c4/rule-registry.json", &mut errors) {
            for rule in reg.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
                let mut strings = Vec::new();
                collect_strings(
                    rule,
                    rule.get("id").and_then(OVal::as_str).unwrap_or("rule"),
                    &mut strings,
                );
                for (w, t) in strings {
                    if let Some(hit) = has_reg_bad(&t) {
                        errors.push(format!("rule-registry.json {w} contains stale/forbidden current wording ({hit})"));
                    }
                }
            }
        }
    }
    if root.join("verification/c4/coverage-matrix.json").exists() {
        if let Some(cov) = read_json_err(root, "verification/c4/coverage-matrix.json", &mut errors) {
            for row in cov.get("rows").and_then(OVal::as_arr).unwrap_or(&[]) {
                let mut strings = Vec::new();
                let rid = row
                    .get("rowId")
                    .or_else(|| row.get("ruleId"))
                    .and_then(OVal::as_str)
                    .unwrap_or("row");
                collect_strings(row, rid, &mut strings);
                for (w, t) in strings {
                    if let Some(hit) = has_reg_bad(&t).or_else(|| has_cov_stale(&t)) {
                        errors.push(format!("coverage-matrix.json {w} contains stale/forbidden current wording ({hit})"));
                    }
                }
            }
        }
    }

    let blocking_rules = read_json_err(root, "verification/c4/conformance/blocking-rules.json", &mut errors);
    let mut blocking_list: Vec<String> = Vec::new();
    if let Some(br) = &blocking_rules {
        blocking_list = br
            .get("rules")
            .and_then(OVal::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        if blocking_list.is_empty() {
            errors.push("blocking-rules.json must contain at least one rule".into());
        }
        let mut sorted_unique: Vec<String> = blocking_list.iter().cloned().collect::<HashSet<_>>().into_iter().collect();
        sorted_unique.sort();
        if sorted_unique != blocking_list {
            errors.push("blocking-rules.json rules must be sorted and unique".into());
        }
        if has_stale_pattern(br.get("note").and_then(OVal::as_str).unwrap_or("")) {
            errors.push("blocking-rules.json note contains stale PR/pending wording".into());
        }
    }

    let report = read_json_err(root, "verification/c4/conformance/conformance-report.json", &mut errors);
    let cw = read_json_err(root, "verification/c4/conformance/divergence-crosswalk.json", &mut errors);
    if let Some(cw_val) = &cw {
        for (rid, entry) in cw_val.get("rules").and_then(OVal::as_obj).unwrap_or(&[]) {
            let mut strings = Vec::new();
            collect_strings(entry, rid, &mut strings);
            for (w, t) in strings {
                if let Some(hit) = has_stale_dec_bad(&t) {
                    errors.push(format!("divergence-crosswalk.json {w} contains stale/forbidden current wording ({hit})"));
                }
            }
        }
    }
    if let Some(rep) = &report {
        let raw = format_js_json_compact(rep);
        let raw_low = raw.to_ascii_lowercase();
        if has_blocking_79(&raw) {
            errors.push("conformance-report.json contains stale/forbidden current wording (blocking 79)".into());
        }
        if has_exchange_gt_50(&raw) {
            errors.push("conformance-report.json contains stale/forbidden current wording (exchange >50)".into());
        }
        if raw_low.contains("goal v13 runtime") || raw_low.contains("goal v13 clean-core") {
            errors.push("conformance-report.json contains stale/forbidden current wording (Goal v13 runtime/clean-core)".into());
        }
        if has_goal_v14_rt_short(&raw) {
            errors.push("conformance-report.json contains stale/forbidden current wording (Goal v14 clean-core/runtime)".into());
        }
        for p in ["547 citations", "91 open-gap", "28 data-verified", "51 modeled-invariant"] {
            if contains_word_ci(&raw, p) {
                errors.push(format!("conformance-report.json contains stale/forbidden current wording ({p})"));
            }
        }

        let mc = rep.get("modelCorrections").unwrap_or(&OVal::Null);
        if mc.get("present").and_then(OVal::as_bool) != Some(true) {
            errors.push("conformance-report.json must embed model-corrections metadata".into());
        }
        let bn = mc.get("baselineNote").and_then(OVal::as_str).unwrap_or("");
        if has_stale_pattern(bn) {
            errors.push("conformance-report.json modelCorrections.baselineNote contains stale wording".into());
        }
        if !bn.to_ascii_lowercase().contains("reference-perfect") {
            errors.push("conformance-report.json modelCorrections.baselineNote must state reference-perfect".into());
        }
        if !has_goal_v14_lean(bn) {
            errors.push("conformance-report.json modelCorrections.baselineNote must state the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization baseline".into());
        }
        if !contains_word_ci(bn, "goal v15") {
            errors.push("conformance-report.json modelCorrections.baselineNote must state the Goal v15 one-pass clean-core runtime handoff".into());
        }
        if let Some(warns) = rep.get("warnings").and_then(OVal::as_arr) {
            if !warns.is_empty() {
                errors.push(format!(
                    "conformance-report.json has warnings: {}",
                    format_js_json_compact(&OVal::Arr(warns.to_vec())).chars().take(200).collect::<String>()
                ));
            }
        }
        let rep_decs = mc.get("decisions").and_then(OVal::as_arr).unwrap_or(&[]);
        if rep_decs.len() != mc_decisions_owned.len() {
            errors.push(format!(
                "conformance-report.json modelCorrections decisions count ({}) != model-corrections.json ({})",
                rep_decs.len(),
                mc_decisions_owned.len()
            ));
        } else {
            let mut r_by_id: HashMap<&str, &OVal> = HashMap::new();
            for d in rep_decs {
                if let Some(id) = d.get("id").and_then(OVal::as_str) {
                    r_by_id.insert(id, d);
                }
            }
            for d in &mc_decisions_owned {
                let id = d.get("id").and_then(OVal::as_str).unwrap_or("");
                match r_by_id.get(id) {
                    None => errors.push(format!("conformance-report.json missing model-correction decision {id}")),
                    Some(r) => {
                        if r.get("status").and_then(OVal::as_str).unwrap_or("")
                            != d.get("status").and_then(OVal::as_str).unwrap_or("")
                            || r.get("doNotTreatAsFinal").is_some_and(OVal::js_truthy)
                                != d.get("doNotTreatAsFinal").is_some_and(OVal::js_truthy)
                        {
                            errors.push(format!("conformance-report.json decision {id} status/flags drift from model-corrections.json"));
                        }
                    }
                }
            }
        }
        let str_list = |v: Option<&OVal>| -> Vec<String> {
            v.and_then(|o| o.get("decisionIds"))
                .and_then(OVal::as_arr)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default()
        };
        let p_obj = mc.get("pendingModelCorrection").unwrap_or(&OVal::Null);
        if p_obj.get("count").and_then(OVal::as_u64) != Some(mc_pending_ids.len() as u64) {
            errors.push("conformance-report.json pendingModelCorrection.count mismatch".into());
        }
        if !same_sorted_strs(&str_list(Some(p_obj)), &mc_pending_ids) {
            errors.push("conformance-report.json pendingModelCorrection.decisionIds drift from model-corrections.json".into());
        }
        if !same_sorted_strs(&str_list(mc.get("followUp")), &mc_fu_ids) {
            errors.push("conformance-report.json followUp decision ids drift from derived classification".into());
        }
        if !same_sorted_strs(&str_list(mc.get("open")), &mc_open_ids) {
            errors.push("conformance-report.json open decision ids drift from derived classification".into());
        }
        for &id in &FINAL_CORRECTION_IDS {
            let ok = rep_decs.iter().any(|x| {
                x.get("id").and_then(OVal::as_str) == Some(id)
                    && x.get("doNotTreatAsFinal").and_then(OVal::as_bool) == Some(false)
                    && x.get("status").and_then(OVal::as_str).is_some_and(|s| s.to_ascii_lowercase().contains("final"))
            });
            if !ok {
                errors.push(format!("conformance-report.json must carry {id} as final (doNotTreatAsFinal=false)"));
            }
        }
        let blocking = rep.get("blocking").unwrap_or(&OVal::Null);
        if blocking.get("status").and_then(OVal::as_str) != Some("pass") {
            errors.push("conformance-report.json blocking.status is not pass".into());
        }
        if blocking.get("existingTestsPass").and_then(OVal::as_bool) != Some(true) {
            errors.push("conformance-report.json existingTestsPass is not true".into());
        }
        if let Some(vs) = blocking.get("violations").and_then(OVal::as_arr) {
            if !vs.is_empty() {
                errors.push(format!("conformance-report.json has blocking violations: {}", vs.len()));
            }
        }
        let cfg_ids: Vec<String> = blocking
            .get("ruleIds")
            .and_then(OVal::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        let cfg_rules_len = blocking.get("rules").and_then(OVal::as_arr).map_or(0, |a| a.len());
        if cfg_ids.len() != blocking_list.len() || cfg_rules_len != blocking_list.len() {
            errors.push(format!(
                "conformance-report.json blocking set must match blocking-rules.json ({} rules; found {}/{})",
                blocking_list.len(),
                cfg_ids.len(),
                cfg_rules_len
            ));
        }
        if cfg_ids != blocking_list {
            errors.push("conformance-report.json blocking ruleIds do not match blocking-rules.json".into());
        }
        notes.push(format!(
            "blocking: {} rules, status={}, existing tests={}",
            cfg_ids.len(),
            blocking.get("status").map(OVal::js_to_string).unwrap_or_default(),
            blocking.get("existingTestsPass").map(OVal::js_to_string).unwrap_or_default()
        ));
    }

    // 5. Crosswalk <-> report consistency.
    if let (Some(cw_val), Some(rep)) = (&cw, &report) {
        let cw_rules = cw_val.get("rules").and_then(OVal::as_obj).unwrap_or(&[]);
        let dc = rep.get("divergenceCrosswalk").unwrap_or(&OVal::Null);
        let rep_entries = dc.get("entries").and_then(OVal::as_arr).unwrap_or(&[]);
        let mut rep_entry_by_rule: HashMap<&str, &OVal> = HashMap::new();
        for e in rep_entries {
            if let Some(rid) = e.get("ruleId").and_then(OVal::as_str) {
                rep_entry_by_rule.insert(rid, e);
            }
        }
        if dc.get("present").and_then(OVal::as_bool) != Some(true) {
            errors.push("conformance-report.json must embed divergence-crosswalk data".into());
        }
        let unapplied: Vec<String> = dc
            .get("unappliedRuleIds")
            .and_then(OVal::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        if !unapplied.is_empty() {
            errors.push(format!(
                "conformance-report.json has unapplied divergence-crosswalk rules: {}",
                unapplied.join(", ")
            ));
        }
        let mut rep_rules_by_id: HashMap<&str, &OVal> = HashMap::new();
        for r in rep.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(rid) = r.get("ruleId").and_then(OVal::as_str) {
                rep_rules_by_id.insert(rid, r);
            }
        }
        let ma = rep.get("mismatchAnalysis").unwrap_or(&OVal::Null);
        let doc_ids: HashSet<&str> = ma
            .get("documented")
            .and_then(OVal::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|d| d.get("ruleId").or_else(|| d.get("id")).and_then(OVal::as_str))
            .collect();
        let nf_ids: HashSet<&str> = ma
            .get("newFindings")
            .and_then(OVal::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|d| d.get("ruleId").or_else(|| d.get("id")).and_then(OVal::as_str))
            .collect();
        let cw_keys: HashSet<&str> = cw_rules.iter().map(|(k, _)| k.as_str()).collect();
        let mut rt_lag_count = 0usize;
        for (rid, entry) in cw_rules {
            let verdict = entry.get("verdict").and_then(OVal::as_str).unwrap_or("");
            if !entry.is_obj() || !VALID_CROSSWALK_VERDICTS.contains(&verdict) {
                errors.push(format!(
                    "divergence-crosswalk.json entry {rid} has invalid verdict: {}",
                    entry.get("verdict").map(format_js_json_compact).unwrap_or_else(|| "undefined".into())
                ));
                continue;
            }
            if entry.get("note").and_then(OVal::as_str).unwrap_or("").trim().is_empty() {
                errors.push(format!("divergence-crosswalk.json entry {rid} is missing a note"));
            }
            if let Some(issue) = entry.get("issue").and_then(OVal::as_str).filter(|s| !s.is_empty()) {
                if !is_issue_url(issue) {
                    errors.push(format!("divergence-crosswalk.json entry {rid} issue must be a public fork issue URL: {issue}"));
                }
            }
            let Some(&rep_entry) = rep_entry_by_rule.get(rid.as_str()) else {
                errors.push(format!("conformance-report.json divergenceCrosswalk is missing crosswalk entry {rid}"));
                continue;
            };
            if rep_entry.get("verdict").and_then(OVal::as_str).unwrap_or("") != verdict {
                errors.push(format!("conformance-report.json crosswalk verdict drift for {rid}"));
            }
            if rep_entry.get("applied").and_then(OVal::as_bool) != Some(true) {
                errors.push(format!("conformance-report.json crosswalk entry {rid} must be applied=true"));
            }
            let Some(&rule) = rep_rules_by_id.get(rid.as_str()) else {
                errors.push(format!("conformance-report.json rules missing crosswalk rule {rid}"));
                continue;
            };
            if rule.get("divergenceAssessment").is_some_and(|da| da.get("crosswalkApplied").and_then(OVal::as_bool) != Some(true)) {
                errors.push(format!("report rule {rid} divergenceAssessment.crosswalkApplied must be true"));
            }
            let rst = rule.get("status").and_then(OVal::as_str).unwrap_or("");
            if rst == "fail" {
                if verdict == "explained" && !doc_ids.contains(rid.as_str()) {
                    errors.push(format!("crosswalk {rid} is explained but missing from mismatchAnalysis.documented"));
                }
                if verdict == "new-finding" && !nf_ids.contains(rid.as_str()) {
                    errors.push(format!("crosswalk {rid} is new-finding but missing from mismatchAnalysis.newFindings"));
                }
                if verdict == "unsupported" {
                    errors.push(format!("crosswalk {rid} is unsupported but report rule status is fail (adapter limitation mismatch)"));
                }
            } else if rst != "unsupported" && (verdict == "explained" || verdict == "new-finding") {
                errors.push(format!("crosswalk {rid} is {verdict} but report rule status is {rst}"));
            }
            if verdict == "explained" && entry.get("issue").is_some_and(OVal::js_truthy) {
                rt_lag_count += 1;
                let iss = entry.get("issue").and_then(OVal::as_str).unwrap_or("");
                if !is_issue_url(iss) {
                    errors.push(format!("runtime-lag crosswalk entry {rid} must keep a public fork issue link"));
                }
                if rep_entry.get("applied").and_then(OVal::as_bool) != Some(true) {
                    errors.push(format!("runtime-lag crosswalk entry {rid} must be applied in the conformance report"));
                }
                if rst == "fail" && !doc_ids.contains(rid.as_str()) {
                    errors.push(format!("runtime-lag crosswalk entry {rid} must stay in mismatchAnalysis.documented (current-vs-frozen consistency)"));
                }
            }
        }
        for e in rep_entries {
            if let Some(rid) = e.get("ruleId").and_then(OVal::as_str) {
                if !cw_keys.contains(rid) {
                    errors.push(format!("conformance-report.json crosswalk entry has no source in divergence-crosswalk.json: {rid}"));
                }
            }
        }
        if !cw_rules.is_empty() && rt_lag_count == 0 {
            errors.push("divergence-crosswalk.json has no explained runtime-lag entries with a public issue link (frozen-runtime divergences must stay recorded)".into());
        }
        notes.push(format!(
            "crosswalk: {} entries; {rt_lag_count} explained runtime-lag rules derived from crosswalk; unapplied=0",
            cw_rules.len()
        ));
    }

    // 6. handoff-notes.md current header block.
    let handoff_notes_path = root.join("verification/c4/conformance/handoff-notes.md");
    if handoff_notes_path.exists() {
        if let Ok(nt) = fs::read_to_string(&handoff_notes_path) {
            let header = nt
                .split("## Conformance baseline notes")
                .next()
                .unwrap_or("");
            let current_block = header.split("\n>\n").next().unwrap_or(header);
            let current_block = current_block.split("\n> \n").next().unwrap_or(current_block);
            if !has_d01_d08_final(current_block) {
                errors.push("handoff-notes.md current header must state D-01/D-08 final in conformance".into());
            }
            if !current_block.to_ascii_lowercase().contains("pending count 0") {
                errors.push("handoff-notes.md current header must state pending count 0".into());
            }
            if !current_block.to_ascii_lowercase().contains("reference-perfect") {
                errors.push("handoff-notes.md current header must state status reference-perfect".into());
            }
            if !has_goal_v14_lean(current_block) {
                errors.push("handoff-notes.md current header must state the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization baseline".into());
            }
            if !has_ready_flag_true(current_block, "readyForGoalV14") {
                errors.push("handoff-notes.md current header must state readyForGoalV14: true".into());
            }
            if !has_ready_flag_true(current_block, "readyForGoalV15") {
                errors.push("handoff-notes.md current header must state readyForGoalV15: true".into());
            }
            if !contains_word_ci(current_block, "goal v15") {
                errors.push("handoff-notes.md current header must state the Goal v15 one-pass clean-core runtime handoff".into());
            }
            if has_stale_pattern(header) {
                errors.push("handoff-notes.md current header contains stale PR/pending/Goal-v12-13/Goal-v14-runtime/readyForGoalV13 wording".into());
            }
        }
    }

    // 7. Lean completeness + Goal v15 handoff pack readiness.
    validate_lean_completeness_and_handoff(root, &mut errors);

    // 8. Scan Lean / data-audit / oracle-vectors / generated artifacts for stale Goal v14 runtime wording.
    let mut stale_hits = Vec::new();
    walk_lean_files(root, "formal/c4-spec/C4Spec", &mut stale_hits);
    walk_lean_files(root, "formal/c4-refinement/C4Refinement", &mut stale_hits);
    for rel in [
        "formal/c4-refinement/C4Refinement.lean",
        "verification/c4/rule-registry.json",
        "verification/c4/reference-divergences.json",
        "verification/c4/coverage-matrix.json",
        "verification/c4/lean-depth-matrix.json",
        "verification/c4/lean-assets.md",
        "verification/c4/refinement-audit.md",
        "verification/c4/gap-report.md",
        "verification/c4/reference-arbitration.md",
        "verification/c4/citations.json",
        "verification/c4/gen-oracle-vectors.mjs",
        "verification/c4/gen-d67-vectors.mjs",
        "crates/l2-base-c4-verifier/src/c4_checks/crosscutting_data.rs",
        "verification/c4/lean-completeness-matrix.json",
        "verification/c4/lean-to-rust-handoff.json",
        "verification/c4/conformance/mapping.json",
        "verification/c4/conformance/conformance-report.json",
        "verification/c4/conformance/handoff-notes.md",
        "verification/c4/conformance/handoff.md",
        "verification/c4/conformance/model-corrections.json",
        "verification/c4/conformance/divergence-crosswalk.json",
    ] {
        let full = root.join(rel);
        if full.is_file() {
            if let Ok(text) = fs::read_to_string(&full) {
                if has_goal14_runtime_stale_file(&text) {
                    stale_hits.push(rel.to_string());
                }
            }
        }
    }
    for dir in ["verification/c4/data-audit", "verification/c4/oracle-vectors"] {
        let full = root.join(dir);
        let Ok(rd) = fs::read_dir(&full) else {
            continue;
        };
        let mut ents: Vec<_> = rd.filter_map(Result::ok).collect();
        ents.sort_by_key(|e| e.file_name());
        for ent in ents {
            let name = ent.file_name().to_string_lossy().to_string();
            if ent.path().is_file()
                && (name.ends_with(".md") || name.ends_with(".json") || name.ends_with(".mjs"))
            {
                if let Ok(text) = fs::read_to_string(ent.path()) {
                    if has_goal14_runtime_stale_file(&text) {
                        stale_hits.push(format!("{dir}/{name}"));
                    }
                }
            }
        }
    }
    if !stale_hits.is_empty() {
        errors.push(format!(
            "current runtime wording still says Goal v14 instead of Goal v15 one-pass clean-core runtime: {}",
            stale_hits.iter().take(8).cloned().collect::<Vec<_>>().join(", ")
        ));
    }

    ReferenceStatusResult {
        ok: errors.is_empty(),
        errors,
        notes,
    }
}

// ---------------------------------------------------------------------------
// Selftest (102 cases mirroring check-reference-status.mjs --selftest)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FixOpts {
    dec12_status: Option<&'static str>,
    dec25_topic: Option<&'static str>,
    mc_status: Vec<(&'static str, &'static str)>,
    mc_pending: Vec<&'static str>,
    mc_rules: Vec<(&'static str, Vec<&'static str>)>,
    mc_summary: Vec<(&'static str, &'static str)>,
    baseline_note: Option<&'static str>,
    report_baseline_note: Option<&'static str>,
    blocking_rules: Option<Vec<String>>,
    report_blocking_rules: Option<Vec<String>>,
    blocking_status: Option<&'static str>,
    blocking_violations: bool,
    crosswalk_custom: Option<OVal>,
    rule_status: Vec<(&'static str, &'static str)>,
    unapplied_rule_ids: Vec<&'static str>,
    handoff_notes: Option<&'static str>,
    extra_files: Vec<(&'static str, &'static str)>,
}

fn owned_rules() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        ("D-01", vec!["death.exp_loss_brackets"]),
        ("D-08", vec!["party.reward_scope"]),
    ]
}

fn write_oval(dir: &Path, rel: &str, v: &OVal) {
    let mut s = format_js_json(v);
    s.push('\n');
    let _ = write_text(&dir.join(rel), &s);
}

fn build_fixture(dir: &Path, opts: &FixOpts) {
    let mut decs = Vec::new();
    for n in 1..=29 {
        let id = format!("DEC-{n}");
        let mut status = match id.as_str() {
            "DEC-12" | "DEC-25" => "internal reference review decision (not a public citation; four-build cross-check): v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff.",
            "DEC-13" => "resolved reference/internal decision (not a public citation; four-build cross-check): strict 3-D range 1500; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff.",
            "DEC-18" | "DEC-26" => "internal reference review decision (not a public citation; four-build cross-check): linear taper; v2.1 model/vectors applied and final in conformance (D-01; pending count 0); frozen runtime/context wiring remains a Goal v15 one-pass clean-core runtime handoff.",
            _ => "documented decision; Goal v15 one-pass clean-core runtime handoff.",
        }
        .to_string();
        let mut topic = format!("topic {id}");
        if id == "DEC-12" {
            if let Some(s) = opts.dec12_status {
                status = s.to_string();
            }
        }
        if id == "DEC-25" {
            if let Some(t) = opts.dec25_topic {
                topic = t.to_string();
            }
        }
        let issue = if OWNED_DECISIONS.iter().any(|(k, _)| *k == id) {
            OVal::str("https://github.com/TON14/L2Solo/issues/295")
        } else {
            OVal::Null
        };
        decs.push(OVal::obj_from(vec![
            ("id", OVal::str(id)),
            ("topic", OVal::str(topic)),
            ("ruleIds", OVal::arr()),
            ("issue", issue),
            ("owner", OVal::str("lead")),
            ("status", OVal::str(status)),
        ]));
    }
    write_oval(
        dir,
        "verification/c4/reference-divergences.json",
        &OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            ("decisionRegister", OVal::Arr(decs)),
            (
                "counts",
                OVal::obj_from(vec![
                    ("rules", OVal::Int(1)),
                    ("rulesWithDivergences", OVal::Int(1)),
                    ("divergences", OVal::Int(1)),
                    ("decisions", OVal::Int(29)),
                ]),
            ),
            (
                "divergences",
                OVal::Arr(vec![OVal::obj_from(vec![("id", OVal::str("x#1"))])]),
            ),
        ]),
    );
    let _ = write_text(
        &dir.join("crates/l2-base-c4-verifier/src/c4_checks/crosscutting_data.rs"),
        "// fixture DEC register\npub const DECISION_REGISTER_JSON: &str = \"[]\";\n",
    );

    let mc_ids = [
        "D-01", "D-02", "D-03", "D-04", "D-05", "D-06", "D-07", "D-08", "D-09", "D-10", "D-11",
    ];
    let mut mc_decs = Vec::new();
    let mut rule_index = OVal::obj();
    for id in mc_ids {
        let def_st = if FINAL_CORRECTION_IDS.contains(&id) {
            "model correction applied - final (C4-internal-canonical; Goal v15 one-pass clean-core runtime update tracked separately)"
        } else if ["D-02", "D-03", "D-04", "D-05", "D-07", "D-09"].contains(&id) {
            "model correction applied - final (C4-internal-canonical; Goal v15 one-pass clean-core runtime handoff)"
        } else if id == "D-11" {
            "resolved (reference/policy final; Goal v15 one-pass clean-core runtime handoff)"
        } else {
            "no model change; Goal v15 one-pass clean-core runtime handoff."
        };
        let st = opts
            .mc_status
            .iter()
            .find(|(k, _)| *k == id)
            .map_or(def_st, |(_, v)| *v);
        let def_sum = if FINAL_CORRECTION_IDS.contains(&id) {
            "v2.1 model applied; frozen runtime keeps the legacy model; Goal v15 one-pass clean-core runtime handoff tracked separately.".to_string()
        } else {
            format!("summary {id}; Goal v15 one-pass clean-core runtime handoff.")
        };
        let sum = opts
            .mc_summary
            .iter()
            .find(|(k, _)| *k == id)
            .map_or(def_sum, |(_, v)| (*v).to_string());
        let pend = opts.mc_pending.contains(&id);
        let rules: Vec<&str> = opts
            .mc_rules
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        for &rid in &rules {
            let entry = OVal::obj_from(vec![
                ("id", OVal::str(id)),
                ("status", OVal::str(st)),
                ("doNotTreatAsFinal", OVal::Bool(pend)),
            ]);
            if let Some(arr) = rule_index.get_mut(rid).and_then(OVal::as_arr_mut) {
                arr.push(entry);
            } else {
                rule_index.set(rid, OVal::Arr(vec![entry]));
            }
        }
        mc_decs.push(OVal::obj_from(vec![
            ("id", OVal::str(id)),
            ("topic", OVal::str(format!("topic {id}"))),
            ("status", OVal::str(st)),
            ("doNotTreatAsFinal", OVal::Bool(pend)),
            ("rules", OVal::Arr(rules.into_iter().map(OVal::str).collect())),
            ("summary", OVal::str(sum)),
        ]));
    }
    let (mc_p, mc_f, mc_o) = classify_decisions(&mc_decs);
    let p_ids: Vec<OVal> = mc_p.iter().filter_map(|d| d.get("id").cloned()).collect();
    let f_ids: Vec<OVal> = mc_f.iter().filter_map(|d| d.get("id").cloned()).collect();
    let o_ids: Vec<OVal> = mc_o.iter().filter_map(|d| d.get("id").cloned()).collect();
    let def_bn = "Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.";
    write_oval(
        dir,
        "verification/c4/conformance/model-corrections.json",
        &OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            ("source", OVal::str("fixture")),
            ("baselineNote", OVal::str(opts.baseline_note.unwrap_or(def_bn))),
            ("decisions", OVal::Arr(mc_decs.clone())),
            ("ruleIndex", rule_index),
        ]),
    );

    let default_blocking: Vec<String> = (0..FIXTURE_BLOCKING_RULE_COUNT)
        .map(|i| format!("rule.{i:03}"))
        .collect();
    let b_rules = opts.blocking_rules.clone().unwrap_or_else(|| default_blocking.clone());
    let rep_b_rules = opts.report_blocking_rules.clone().unwrap_or(default_blocking);
    write_oval(
        dir,
        "verification/c4/conformance/blocking-rules.json",
        &OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            ("note", OVal::str("Stable passing rule groups promoted to blocking; current promoted set (75 rules).")),
            ("rules", OVal::Arr(b_rules.into_iter().map(OVal::str).collect())),
        ]),
    );

    let cw_rules = opts.crosswalk_custom.clone().unwrap_or_else(|| {
        OVal::obj_from(vec![
            (
                "death.exp_loss_brackets",
                OVal::obj_from(vec![
                    ("verdict", OVal::str("explained")),
                    ("divergenceIds", OVal::Arr(vec![OVal::str("death.exp_loss_brackets#1")])),
                    ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/295")),
                    ("note", OVal::str("v2.1 runtime-lag entry; frozen runtime keeps legacy model.")),
                ]),
            ),
            (
                "party.reward_scope",
                OVal::obj_from(vec![
                    ("verdict", OVal::str("explained")),
                    ("divergenceIds", OVal::Arr(vec![OVal::str("party.reward_scope#1")])),
                    ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/291")),
                    ("note", OVal::str("v2.1 runtime-lag entry; frozen runtime keeps legacy model.")),
                ]),
            ),
            (
                "effect.impairment_gates",
                OVal::obj_from(vec![
                    ("verdict", OVal::str("new-finding")),
                    ("divergenceIds", OVal::arr()),
                    ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/366")),
                    ("note", OVal::str("new conformance finding.")),
                ]),
            ),
            (
                "skill.lethal_strike",
                OVal::obj_from(vec![
                    ("verdict", OVal::str("unsupported")),
                    ("divergenceIds", OVal::arr()),
                    ("issue", OVal::Null),
                    ("note", OVal::str("adapter-shape constraint.")),
                ]),
            ),
        ])
    });
    write_oval(
        dir,
        "verification/c4/conformance/divergence-crosswalk.json",
        &OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            ("note", OVal::str("fixture")),
            ("rules", cw_rules.clone()),
        ]),
    );

    let mut rep_rules = Vec::new();
    let mut documented = Vec::new();
    let mut new_findings = Vec::new();
    let mut rep_entries = Vec::new();
    for (rid, entry) in cw_rules.as_obj().unwrap_or(&[]) {
        let verdict = entry.get("verdict").and_then(OVal::as_str).unwrap_or("");
        let status = opts
            .rule_status
            .iter()
            .find(|(k, _)| *k == rid.as_str())
            .map_or(if verdict == "unsupported" { "unsupported" } else { "fail" }, |(_, v)| *v);
        let av = if verdict == "explained" { "documented" } else { verdict };
        rep_rules.push(OVal::obj_from(vec![
            ("ruleId", OVal::str(rid)),
            ("status", OVal::str(status)),
            (
                "divergenceAssessment",
                OVal::obj_from(vec![
                    ("crosswalkApplied", OVal::Bool(true)),
                    ("verdict", OVal::str(av)),
                ]),
            ),
        ]));
        if verdict == "explained" && status == "fail" {
            documented.push(OVal::obj_from(vec![("ruleId", OVal::str(rid))]));
        } else if verdict == "new-finding" && status == "fail" {
            new_findings.push(OVal::obj_from(vec![("ruleId", OVal::str(rid))]));
        }
        rep_entries.push(OVal::obj_from(vec![
            ("ruleId", OVal::str(rid)),
            ("verdict", OVal::str(verdict)),
            ("applied", OVal::Bool(true)),
            ("issue", entry.get("issue").cloned().unwrap_or(OVal::Null)),
            ("note", entry.get("note").cloned().unwrap_or(OVal::str(""))),
        ]));
    }
    let rep_mc_decs: Vec<OVal> = mc_decs
        .iter()
        .map(|d| {
            OVal::obj_from(vec![
                ("id", d.get("id").cloned().unwrap_or(OVal::Null)),
                ("status", d.get("status").cloned().unwrap_or(OVal::Null)),
                ("doNotTreatAsFinal", d.get("doNotTreatAsFinal").cloned().unwrap_or(OVal::Bool(false))),
            ])
        })
        .collect();
    let violations = if opts.blocking_violations {
        vec![OVal::obj_from(vec![
            ("ruleId", OVal::str("rule.000")),
            ("reasons", OVal::Arr(vec![OVal::str("fail")])),
        ])]
    } else {
        Vec::new()
    };
    write_oval(
        dir,
        "verification/c4/conformance/conformance-report.json",
        &OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            ("warnings", OVal::arr()),
            (
                "modelCorrections",
                OVal::obj_from(vec![
                    ("present", OVal::Bool(true)),
                    ("source", OVal::str("fixture")),
                    ("baselineNote", OVal::str(opts.report_baseline_note.unwrap_or(def_bn))),
                    ("decisions", OVal::Arr(rep_mc_decs)),
                    (
                        "pendingModelCorrection",
                        OVal::obj_from(vec![
                            ("decisionIds", OVal::Arr(p_ids.clone())),
                            ("ruleIds", OVal::arr()),
                            ("count", OVal::UInt(p_ids.len() as u64)),
                            ("label", OVal::str("pending")),
                        ]),
                    ),
                    (
                        "followUp",
                        OVal::obj_from(vec![
                            ("decisionIds", OVal::Arr(f_ids)),
                            ("ruleIds", OVal::arr()),
                            ("count", OVal::Int(0)),
                            ("label", OVal::str("follow-up")),
                        ]),
                    ),
                    (
                        "open",
                        OVal::obj_from(vec![
                            ("decisionIds", OVal::Arr(o_ids)),
                            ("ruleIds", OVal::arr()),
                            ("count", OVal::Int(0)),
                            ("label", OVal::str("open")),
                        ]),
                    ),
                ]),
            ),
            (
                "divergenceCrosswalk",
                OVal::obj_from(vec![
                    ("present", OVal::Bool(true)),
                    ("entries", OVal::Arr(rep_entries)),
                    (
                        "unappliedRuleIds",
                        OVal::Arr(opts.unapplied_rule_ids.iter().map(|s| OVal::str(*s)).collect()),
                    ),
                ]),
            ),
            (
                "mismatchAnalysis",
                OVal::obj_from(vec![
                    ("counts", OVal::obj()),
                    ("documented", OVal::Arr(documented)),
                    ("newFindings", OVal::Arr(new_findings)),
                ]),
            ),
            ("rules", OVal::Arr(rep_rules)),
            (
                "blocking",
                OVal::obj_from(vec![
                    ("configured", OVal::Bool(true)),
                    ("ruleIds", OVal::Arr(rep_b_rules.iter().map(OVal::str).collect())),
                    (
                        "rules",
                        OVal::Arr(rep_b_rules.iter().map(|r| OVal::obj_from(vec![("ruleId", OVal::str(r))])).collect()),
                    ),
                    ("existingTestsPass", OVal::Bool(true)),
                    ("existingTests", OVal::arr()),
                    ("violations", OVal::Arr(violations)),
                    ("status", OVal::str(opts.blocking_status.unwrap_or("pass"))),
                ]),
            ),
        ]),
    );

    let def_hn = "# Lead notes\n\n> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff; pending/follow-up/open decisions none.\n\n## Conformance baseline notes\n\n- fixture notes";
    let _ = write_text(
        &dir.join("verification/c4/conformance/handoff-notes.md"),
        opts.handoff_notes.unwrap_or(def_hn),
    );

    let rto_rule_ids: Vec<String> = (0..273).map(|i| format!("rule.{i:03}")).collect();
    let mut rto_groups = Vec::new();
    let mut rto_obs = Vec::new();
    let mut rto_pos = 0usize;
    for g in 0..10 {
        let count = if g == 9 { 273 - rto_pos } else { 27 };
        let ids: Vec<OVal> = rto_rule_ids[rto_pos..rto_pos + count].iter().map(OVal::str).collect();
        rto_pos += count;
        let gid = format!("RTO-{:02}", g + 1);
        rto_groups.push(OVal::obj_from(vec![
            ("id", OVal::str(&gid)),
            ("title", OVal::str(format!("RTO {}", g + 1))),
            ("group", OVal::str(format!("group-{}", g + 1))),
            ("scope", OVal::str("runtime-equivalence")),
            ("goal", OVal::str("Goal v15 one-pass clean-core runtime")),
            ("obligation", OVal::str("selftest obligation")),
            ("closure", OVal::str("selftest closure")),
            ("ruleIds", OVal::Arr(ids.clone())),
            ("ruleCount", OVal::UInt(ids.len() as u64)),
        ]));
        rto_obs.push(OVal::obj_from(vec![
            ("id", OVal::str(&gid)),
            ("title", OVal::str(format!("RTO {}", g + 1))),
            ("group", OVal::str(format!("group-{}", g + 1))),
            ("scope", OVal::str("runtime-equivalence")),
            ("goal", OVal::str("Goal v15 one-pass clean-core runtime")),
            ("obligation", OVal::str("selftest obligation")),
            ("closure", OVal::str("selftest closure")),
            ("ruleIds", OVal::Arr(ids)),
            ("handoffIssues", OVal::Arr(vec![OVal::str("https://github.com/TON14/L2Solo/issues/295")])),
            ("semanticItemIds", OVal::Arr(vec![OVal::str("A10")])),
        ]));
    }
    let mut lc_rows = Vec::new();
    for i in 0..316 {
        let rid = format!("rule.{i:03}");
        let (cls, reason) = if (290..295).contains(&i) {
            ("bridgeable-now", "target-matching verified kernel bridged now (selftest fixture)")
        } else if (295..315).contains(&i) {
            ("runtime-dependent-bridge", "runtime-dependent kernel (selftest fixture)")
        } else if i == 315 {
            ("policy", "L2Solo policy extension (selftest fixture)")
        } else {
            ("lean-model-complete", "complete Lean model proof (selftest fixture)")
        };
        let mut row = OVal::obj_from(vec![
            ("ruleId", OVal::str(&rid)),
            ("domain", OVal::str("D1")),
            ("title", OVal::str(format!("Fixture rule {rid}"))),
            ("classification", OVal::str(cls)),
            ("reason", OVal::str(reason)),
        ]);
        if cls == "bridgeable-now" {
            row.set("bridgedNow", OVal::Bool(true));
            row.set("bridgeStatus", OVal::str("proven"));
            row.set("bridgeModule", OVal::str("Selftest/Bridge.lean"));
            row.set("refinementStatus", OVal::str("proven"));
            row.set("bridge", OVal::obj_from(vec![("status", OVal::str("proven")), ("existingBridge", OVal::Bool(true))]));
        } else if cls == "runtime-dependent-bridge" {
            let rto_id = format!("RTO-{:02}", 1 + (i % 10));
            row.set("rtoId", OVal::str(&rto_id));
            row.set("rto", OVal::obj_from(vec![("id", OVal::str(&rto_id))]));
        } else if cls == "policy" {
            row.set("policyRationale", OVal::str("L2Solo policy extension"));
        }
        lc_rows.push(row);
    }
    let lc_counts = OVal::obj_from(vec![
        ("lean-model-complete", OVal::Int(290)),
        ("bridgeable-now", OVal::Int(5)),
        ("runtime-dependent-bridge", OVal::Int(20)),
        ("policy", OVal::Int(1)),
    ]);
    write_oval(
        dir,
        "verification/c4/lean-completeness-matrix.json",
        &OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            ("schema", OVal::str("lean-completeness-matrix/v1")),
            ("status", OVal::str("reference-perfect")),
            ("counts", lc_counts.clone()),
            ("classification", lc_counts.clone()),
            ("rules", OVal::Arr(lc_rows)),
            ("pureLeanGapsRemaining", OVal::Int(0)),
            ("p3Closed", OVal::Int(3)),
            ("fakeBridges", OVal::Int(0)),
            ("rtoCoverage", OVal::obj_from(vec![("rtoGroups", OVal::Int(10)), ("ruleIds", OVal::Int(273))])),
        ]),
    );
    write_oval(
        dir,
        "verification/c4/lean-to-rust-handoff.json",
        &OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            ("schema", OVal::str("c4-lean-to-rust-handoff/v1")),
            ("readyForGoalV15", OVal::Bool(true)),
            ("readyForRuntime", OVal::Bool(true)),
            ("publicSafe", OVal::Bool(true)),
            (
                "counts",
                OVal::obj_from(vec![
                    ("rtoGroups", OVal::Int(10)),
                    ("ruleIds", OVal::Int(273)),
                    ("uniqueRuleIds", OVal::Int(273)),
                    ("runtimeHandoff", OVal::Int(265)),
                    ("resolvedResidual", OVal::Int(8)),
                ]),
            ),
            ("ruleIds", OVal::Arr(rto_rule_ids.iter().map(OVal::str).collect())),
            ("rtoGroups", OVal::Arr(rto_groups)),
            (
                "rules",
                OVal::Arr(
                    rto_rule_ids
                        .iter()
                        .enumerate()
                        .map(|(i, rid)| {
                            OVal::obj_from(vec![
                                ("ruleId", OVal::str(rid)),
                                ("rtoId", OVal::str(format!("RTO-{:02}", 1 + (i / 27)))),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
    );
    let lc_meta = OVal::obj_from(vec![
        ("status", OVal::str("lean-complete")),
        ("totalRules", OVal::Int(316)),
        ("classification", lc_counts),
        ("pureLeanGapsRemaining", OVal::Int(0)),
        ("p3Closed", OVal::Int(3)),
        ("fakeBridges", OVal::Int(0)),
        ("rtoGroups", OVal::Int(10)),
        ("rtoRuleIds", OVal::Int(273)),
        ("unbridgedBridgeableNow", OVal::Int(0)),
        ("readyForGoalV15", OVal::Bool(true)),
    ]);
    let mut dec_fix = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("status", OVal::str("reference-perfect")),
        ("readyForRuntime", OVal::Bool(true)),
        ("readyForGoalV14", OVal::Bool(true)),
        ("readyForGoalV15", OVal::Bool(true)),
        ("leanCompleteness", lc_meta.clone()),
    ]);
    let mut mat_fix = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("schema", OVal::str("c4-runtime-target-matrix/v1")),
        ("status", OVal::str("reference-perfect")),
        ("readyForRuntime", OVal::Bool(true)),
        ("readyForGoalV14", OVal::Bool(true)),
        ("readyForGoalV15", OVal::Bool(true)),
        ("leanCompleteness", lc_meta),
    ]);
    for &f in &ZERO_FIELDS {
        dec_fix.set(f, OVal::Int(0));
        mat_fix.set(f, OVal::Int(0));
    }
    dec_fix.set("runtimeEquivalenceObligations", OVal::Arr(rto_obs));
    mat_fix.set(
        "rules",
        OVal::Arr(
            rto_rule_ids
                .iter()
                .enumerate()
                .map(|(i, rid)| {
                    OVal::obj_from(vec![
                        ("ruleId", OVal::str(rid)),
                        ("status", OVal::str(if i < 265 { "runtime-handoff" } else { "resolved" })),
                    ])
                })
                .collect(),
        ),
    );
    write_oval(dir, "verification/c4/runtime-target-decisions.json", &dec_fix);
    write_oval(dir, "verification/c4/runtime-target-matrix.json", &mat_fix);
    for &(rel, body) in &opts.extra_files {
        let _ = write_text(&dir.join(rel), body);
    }
}

fn mutate_json_file(dir: &Path, rel: &str, f: impl FnOnce(&mut OVal)) {
    let p: PathBuf = dir.join(rel);
    if let Ok(mut v) = read_ordered_json(&p) {
        f(&mut v);
        write_oval(dir, rel, &v);
    }
}

pub fn run_reference_status_selftest() -> Result<usize, String> {
    let mut failed = 0usize;
    let mut total = 0usize;
    let mut failures = Vec::new();

    let mut run_case = |name: &str, opts: FixOpts, mutate: Option<Box<dyn FnOnce(&Path)>>| {
        total += 1;
        let dir = match create_temp_dir("c4-ref-status") {
            Ok(d) => d,
            Err(e) => {
                failed += 1;
                failures.push(format!("{name}: temp dir error {e}"));
                return;
            }
        };
        build_fixture(&dir, &opts);
        if let Some(m) = mutate {
            m(&dir);
        }
        let res = run_reference_status_check(&dir);
        let _ = fs::remove_dir_all(&dir);
        let should_fail = name.starts_with("negative:");
        let ok = if should_fail { !res.ok } else { res.ok };
        if !ok {
            failed += 1;
            failures.push(format!(
                "FAIL [{name}] errors={} ({})",
                res.errors.len(),
                res.errors.iter().take(3).cloned().collect::<Vec<_>>().join(" | ")
            ));
        }
    };

    let base = || FixOpts {
        mc_rules: owned_rules(),
        ..FixOpts::default()
    };

    // 5 positives
    run_case("positive: clean current-truth fixture", base(), None);
    {
        let mut o = base();
        o.mc_rules = vec![
            ("D-01", vec!["death.exp_loss_brackets"]),
            ("D-08", vec!["party.reward_scope", "exp.party_bonus_table"]),
        ];
        o.crosswalk_custom = Some(OVal::obj_from(vec![
            ("death.exp_loss_brackets", OVal::obj_from(vec![("verdict", OVal::str("explained")), ("divergenceIds", OVal::arr()), ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/295")), ("note", OVal::str("v2.1 runtime-lag."))])),
            ("party.reward_scope", OVal::obj_from(vec![("verdict", OVal::str("explained")), ("divergenceIds", OVal::arr()), ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/291")), ("note", OVal::str("v2.1 runtime-lag."))])),
            ("exp.party_bonus_table", OVal::obj_from(vec![("verdict", OVal::str("explained")), ("divergenceIds", OVal::arr()), ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/291")), ("note", OVal::str("v2.1 runtime-lag."))])),
            ("clan_war.period_and_cooldown", OVal::obj_from(vec![("verdict", OVal::str("explained")), ("divergenceIds", OVal::arr()), ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/364")), ("note", OVal::str("future declaration runtime-lag entry."))])),
        ]));
        run_case("positive: extra future explained runtime-lag crosswalk entry is tolerated", o, None);
    }
    {
        let mut o = base();
        o.crosswalk_custom = Some(OVal::Obj(Vec::new()));
        run_case("positive: empty crosswalk allowed when no runtime-lag entries remain", o, None);
    }
    {
        let mut o = base();
        o.crosswalk_custom = Some(OVal::obj_from(vec![
            ("death.exp_loss_brackets", OVal::obj_from(vec![("verdict", OVal::str("explained")), ("divergenceIds", OVal::arr()), ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/295")), ("note", OVal::str("v2.1 runtime-lag."))])),
            ("party.reward_scope", OVal::obj_from(vec![("verdict", OVal::str("explained")), ("divergenceIds", OVal::arr()), ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/291")), ("note", OVal::str("v2.1 runtime-lag."))])),
            ("skill.lethal_strike", OVal::obj_from(vec![("verdict", OVal::str("explained")), ("divergenceIds", OVal::arr()), ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/375")), ("note", OVal::str("adapter-limited runtime-lag."))])),
        ]));
        o.rule_status = vec![("skill.lethal_strike", "unsupported")];
        run_case("positive: explained crosswalk entry for an unsupported rule does not require mismatch documented", o, None);
    }
    {
        let mut o = base();
        o.extra_files = vec![("verification/c4/README.md", "Current truth: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff.\n")];
        run_case("positive: Goal v14 Lean-completeness + Goal v15 runtime wording accepted in current doc", o, None);
    }
    {
        let mut o = base();
        o.extra_files = vec![("verification/c4/README.md", "## Historical Goal v13 baseline (retained historical)\n\nGoal v14 clean-core runtime handoff was the previous plan.\n")];
        run_case("positive: historical Goal v14 clean-core wording in explicitly historical doc section accepted", o, None);
    }

    // DEC / model-corrections negatives (19)
    struct NegRunner<'a> {
        base: &'a dyn Fn() -> FixOpts,
        total: &'a mut usize,
        failed: &'a mut usize,
        failures: &'a mut Vec<String>,
    }
    impl NegRunner<'_> {
        fn neg_o(&mut self, name: &str, f: fn(&mut FixOpts)) {
            let mut o = (self.base)();
            f(&mut o);
            *self.total += 1;
            let dir = match create_temp_dir("c4-ref-status") {
                Ok(d) => d,
                Err(e) => {
                    *self.failed += 1;
                    self.failures.push(format!("{name}: temp dir error {e}"));
                    return;
                }
            };
            build_fixture(&dir, &o);
            let res = run_reference_status_check(&dir);
            let _ = fs::remove_dir_all(&dir);
            if res.ok {
                *self.failed += 1;
                self.failures.push(format!("FAIL [{name}] expected failure, got 0 errors"));
            }
        }
        fn neg_m(&mut self, name: &str, m: fn(&Path)) {
            let o = (self.base)();
            *self.total += 1;
            let dir = match create_temp_dir("c4-ref-status") {
                Ok(d) => d,
                Err(e) => {
                    *self.failed += 1;
                    self.failures.push(format!("{name}: temp dir error {e}"));
                    return;
                }
            };
            build_fixture(&dir, &o);
            m(&dir);
            let res = run_reference_status_check(&dir);
            let _ = fs::remove_dir_all(&dir);
            if res.ok {
                *self.failed += 1;
                self.failures.push(format!("FAIL [{name}] expected failure, got 0 errors"));
            }
        }
    }
    let mut nr = NegRunner { base: &base, total: &mut total, failed: &mut failed, failures: &mut failures };

    nr.neg_o("negative: stale DEC-12 PR-C status", |o| o.dec12_status = Some("model/vectors corrected in PR-B, conformance refresh tracked in PR-C."));
    nr.neg_o("negative: stale pending wording in DEC register", |o| o.dec12_status = Some("internal reference review decision; v2.1 applied; pending until conformance refresh; frozen runtime remains a Goal v15 one-pass clean-core runtime handoff."));
    nr.neg_o("negative: DEC status missing Goal v15 handoff", |o| o.dec12_status = Some("internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a clean-core handoff."));
    nr.neg_o("negative: DEC status stale Goal v13 clean-core handoff", |o| o.dec12_status = Some("internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v13 clean-core handoff; Goal v15."));
    nr.neg_o("negative: DEC status stale readyForGoalV13 wording", |o| o.dec12_status = Some("internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0; readyForGoalV13: true); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff."));
    nr.neg_o("negative: DEC status stale Goal v14 clean-core handoff", |o| o.dec12_status = Some("internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v14 clean-core handoff; Goal v15."));
    nr.neg_o("negative: DEC status stale Goal v14 runtime-equivalence", |o| o.dec12_status = Some("internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); Goal v14 runtime-equivalence obligation; Goal v15."));
    nr.neg_o("negative: DEC-25 topic mentions merged PR", |o| o.dec25_topic = Some("Party model correction (D-08 applied in PR-B)"));
    nr.neg_o("negative: D-01 marked pending in model-corrections", |o| { o.mc_status = vec![("D-01", "pending model correction")]; o.mc_pending = vec!["D-01"]; });
    nr.neg_o("negative: final decision carries pending wording", |o| o.mc_status = vec![("D-08", "model correction applied - final; pending until conformance refresh")]);
    nr.neg_o("negative: model-corrections follow-up decision remains", |o| o.mc_status = vec![("D-07", "parity follow-up / model wording check")]);
    nr.neg_o("negative: model-corrections open decision remains", |o| o.mc_status = vec![("D-03", "no model change (five-day public rule; enforcement open)")]);
    nr.neg_o("negative: D-01 summary missing Goal v15 handoff", |o| o.mc_summary = vec![("D-01", "v2.1 model applied; frozen runtime keeps the legacy model.")]);
    nr.neg_o("negative: model-corrections baseline missing reference-perfect", |o| o.baseline_note = Some("Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff."));
    nr.neg_o("negative: model-corrections baseline missing Goal v14 Lean mention", |o| o.baseline_note = Some("Baseline: reference-perfect; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff."));
    nr.neg_o("negative: model-corrections baseline missing Goal v15 handoff", |o| o.baseline_note = Some("Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0."));
    nr.neg_o("negative: model-corrections baseline stale Goal v13 clean-core", |o| o.baseline_note = Some("Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v13 clean-core runtime handoff."));
    nr.neg_o("negative: model-corrections baseline stale Goal v14 clean-core", |o| o.baseline_note = Some("Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v14 clean-core runtime handoff."));
    nr.neg_o("negative: model-corrections summary stale Goal v14 clean-core", |o| o.mc_summary = vec![("D-01", "v2.1 model applied; Goal v14 clean-core runtime handoff tracked separately.")]);

    nr.neg_m("negative: report pending count drift", |d| mutate_json_file(d, "verification/c4/conformance/conformance-report.json", |r| { if let Some(p) = r.get_mut("modelCorrections").and_then(|m| m.get_mut("pendingModelCorrection")) { p.set("count", OVal::Int(1)); } }));
    nr.neg_m("negative: report follow-up decision drift", |d| mutate_json_file(d, "verification/c4/conformance/conformance-report.json", |r| { if let Some(p) = r.get_mut("modelCorrections").and_then(|m| m.get_mut("followUp")) { p.set("decisionIds", OVal::Arr(vec![OVal::str("D-03")])); } }));
    nr.neg_m("negative: report open decision drift", |d| mutate_json_file(d, "verification/c4/conformance/conformance-report.json", |r| { if let Some(p) = r.get_mut("modelCorrections").and_then(|m| m.get_mut("open")) { p.set("decisionIds", OVal::Arr(vec![OVal::str("D-11")])); } }));
    nr.neg_m("negative: ruleIndex missing decision rule mapping", |d| mutate_json_file(d, "verification/c4/conformance/model-corrections.json", |mc| { if let Some(ri) = mc.get_mut("ruleIndex") { ri.remove_key("death.exp_loss_brackets"); } }));
    nr.neg_m("negative: ruleIndex references unknown decision", |d| mutate_json_file(d, "verification/c4/conformance/model-corrections.json", |mc| { if let Some(ri) = mc.get_mut("ruleIndex") { ri.set("ghost.rule", OVal::Arr(vec![OVal::obj_from(vec![("id", OVal::str("D-99")), ("status", OVal::str("no model change")), ("doNotTreatAsFinal", OVal::Bool(false))])])); } }));
    nr.neg_m("negative: report decision status drift", |d| mutate_json_file(d, "verification/c4/conformance/conformance-report.json", |r| { if let Some(a) = r.get_mut("modelCorrections").and_then(|m| m.get_mut("decisions")).and_then(OVal::as_arr_mut) { a[0].set("status", OVal::str("no model change")); } }));

    nr.neg_o("negative: stale wording in reference doc", |o| o.extra_files = vec![("verification/c4/README.md", "Status: conformance refresh tracked in PR-C; pending until conformance refresh.\n")]);
    nr.neg_o("negative: stale Goal v14 clean-core in non-historical reference doc", |o| o.extra_files = vec![("verification/c4/README.md", "Runtime handoff: Goal v14 clean-core runtime.\n")]);
    nr.neg_o("negative: stale Goal v14 runtime-equivalence in non-historical reference doc", |o| o.extra_files = vec![("verification/c4/README.md", "Tracked as a Goal v14 runtime-equivalence obligation.\n")]);
    nr.neg_o("negative: PR-B mention in handoff header", |o| o.handoff_notes = Some("> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; PR-B v2.1 model/vectors; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n"));
    nr.neg_o("negative: blocking rules count drift", |o| o.blocking_rules = Some((0..FIXTURE_BLOCKING_RULE_COUNT - 1).map(|i| format!("rule.{i:03}")).collect()));
    nr.neg_o("negative: report blocking list mismatches blocking-rules.json", |o| { let mut v: Vec<String> = (0..FIXTURE_BLOCKING_RULE_COUNT).map(|i| format!("rule.{i:03}")).collect(); v[0] = "rule.renamed".into(); o.report_blocking_rules = Some(v); });
    nr.neg_o("negative: blocking status fail", |o| { o.blocking_status = Some("fail"); o.blocking_violations = true; });
    nr.neg_m("negative: report crosswalk entry not applied", |d| mutate_json_file(d, "verification/c4/conformance/conformance-report.json", |r| { if let Some(a) = r.get_mut("divergenceCrosswalk").and_then(|c| c.get_mut("entries")).and_then(OVal::as_arr_mut) { a[0].set("applied", OVal::Bool(false)); } }));
    nr.neg_o("negative: unapplied crosswalk rule", |o| o.unapplied_rule_ids = vec!["party.reward_scope"]);
    nr.neg_m("negative: invalid crosswalk verdict", |d| mutate_json_file(d, "verification/c4/conformance/divergence-crosswalk.json", |c| { if let Some(p) = c.get_mut("rules").and_then(|r| r.get_mut("party.reward_scope")) { p.set("verdict", OVal::str("new")); } }));
    nr.neg_m("negative: explained crosswalk entry missing from documented", |d| mutate_json_file(d, "verification/c4/conformance/conformance-report.json", |r| { if let Some(a) = r.get_mut("mismatchAnalysis").and_then(|m| m.get_mut("documented")).and_then(OVal::as_arr_mut) { a.retain(|x| x.get("ruleId").and_then(OVal::as_str) != Some("party.reward_scope")); } }));
    nr.neg_o("negative: no explained runtime-lag entries with issue link", |o| {
        o.crosswalk_custom = Some(OVal::obj_from(vec![(
            "effect.impairment_gates",
            OVal::obj_from(vec![("verdict", OVal::str("new-finding")), ("divergenceIds", OVal::arr()), ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/366")), ("note", OVal::str("new finding."))]),
        )]));
    });
    nr.neg_o("negative: report baseline mentions PR-B", |o| o.report_baseline_note = Some("Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); PR-B merge; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff."));
    nr.neg_o("negative: report baseline missing reference-perfect", |o| o.report_baseline_note = Some("Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff."));
    nr.neg_o("negative: report baseline missing Goal v14 Lean mention", |o| o.report_baseline_note = Some("Baseline: reference-perfect; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff."));
    nr.neg_o("negative: report baseline missing Goal v15 handoff", |o| o.report_baseline_note = Some("Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0."));
    nr.neg_o("negative: report baseline stale Goal v14 clean-core", |o| o.report_baseline_note = Some("Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v14 clean-core runtime handoff."));

    nr.neg_o("negative: handoff header missing pending count 0", |o| o.handoff_notes = Some("> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n"));
    nr.neg_o("negative: handoff header missing reference-perfect", |o| o.handoff_notes = Some("> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n"));
    nr.neg_o("negative: handoff header missing Goal v14 Lean mention", |o| o.handoff_notes = Some("> Baseline: status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n"));
    nr.neg_o("negative: handoff header missing readyForGoalV15", |o| o.handoff_notes = Some("> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n"));
    nr.neg_o("negative: handoff header missing Goal v15 handoff", |o| o.handoff_notes = Some("> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v14 clean-core runtime handoff.\n\n## Conformance baseline notes\n"));
    nr.neg_o("negative: handoff header stale readyForGoalV13", |o| o.handoff_notes = Some("> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV13: true; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n"));
    nr.neg_o("negative: handoff header stale Goal v13 clean-core", |o| o.handoff_notes = Some("> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v13 clean-core runtime handoff and Goal v15.\n\n## Conformance baseline notes\n"));
    nr.neg_o("negative: handoff header stale Goal v14 clean-core", |o| o.handoff_notes = Some("> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v14 clean-core runtime handoff and Goal v15.\n\n## Conformance baseline notes\n"));

    nr.neg_o("negative: stale readyForGoalV13 in reference doc", |o| o.extra_files = vec![("verification/c4/README.md", "Status: readyForGoalV13: true.\n")]);
    nr.neg_o("negative: stale Goal v13 clean-core in reference doc", |o| o.extra_files = vec![("verification/c4/README.md", "Runtime handoff: Goal v13 clean-core runtime.\n")]);
    nr.neg_o("negative: model-corrections D-11 summary contains limitation wording", |o| o.mc_summary = vec![("D-11", "D-11 final; recorded limitation; Goal v15.")]);
    nr.neg_o("negative: model-corrections D-04 status lacks Goal v15 handoff", |o| { o.mc_status = vec![("D-04", "model correction applied - final (runtime handoff #349)")]; o.mc_summary = vec![("D-04", "D-04 final (runtime handoff #349).")]; });
    nr.neg_o("negative: registry gapNotes contains limitation wording", |o| o.extra_files = vec![("verification/c4/rule-registry.json", r#"{"rules":[{"id":"test.rule","gapNotes":"recorded limitation"}]}"#)]);
    nr.neg_o("negative: registry description says blocking 79", |o| o.extra_files = vec![("verification/c4/rule-registry.json", r#"{"rules":[{"id":"test.rule","description":"final target (blocking 79)"}]}"#)]);
    nr.neg_o("negative: Lean comment current runtime says Goal v14", |o| o.extra_files = vec![("formal/c4-spec/C4Spec/Test.lean", "/-! Goal v14 clean-core runtime handoff. -/\n")]);
    nr.neg_o("negative: data-audit current runtime says Goal v14", |o| o.extra_files = vec![("verification/c4/data-audit/README.md", "Goal v14 runtime-equivalence obligation\n")]);
    nr.neg_o("negative: oracle-vector note current runtime says Goal v14", |o| o.extra_files = vec![("verification/c4/oracle-vectors/test.json", r#"{"note":"Goal v14 runtime handoff"}"#)]);
    nr.neg_o("negative: registry nested leanSpec.notes limitation wording", |o| o.extra_files = vec![("verification/c4/rule-registry.json", r#"{"rules":[{"id":"test.rule","leanSpec":{"notes":"Post-runtime formal proof debt remains"}}]}"#)]);
    nr.neg_o("negative: registry Goal v14 clean-core runtime wording", |o| o.extra_files = vec![("verification/c4/rule-registry.json", r#"{"rules":[{"id":"test.rule","description":"Goal v14 clean-core runtime alignment"}]}"#)]);
    nr.neg_o("negative: coverage row stale 547 citations", |o| o.extra_files = vec![("verification/c4/coverage-matrix.json", r#"{"rows":[{"rowId":"D8.x","dataAudit":"547 citations"}]}"#)]);
    nr.neg_o("negative: coverage row Goal v13 runtime wording", |o| o.extra_files = vec![("verification/c4/coverage-matrix.json", r#"{"rows":[{"rowId":"D5.x","plan":"not part of Goal v13 runtime"}]}"#)]);
    nr.neg_o("negative: coverage row Goal v14 clean-core runtime wording", |o| o.extra_files = vec![("verification/c4/coverage-matrix.json", r#"{"rows":[{"rowId":"D5.x","plan":"Goal v14 clean-core runtime alignment"}]}"#)]);
    nr.neg_o("negative: DEC status says blocking 79", |o| o.dec12_status = Some("internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff; advisory in blocking 79."));
    nr.neg_m("negative: crosswalk note says blocking 79", |d| mutate_json_file(d, "verification/c4/conformance/divergence-crosswalk.json", |c| { if let Some(p) = c.get_mut("rules").and_then(|r| r.get_mut("death.exp_loss_brackets")) { p.set("note", OVal::str("blocking 79 unaffected.")); } }));

    // Lean completeness + Goal v15 handoff gates (31)
    nr.neg_m("negative: lean-completeness-matrix.json missing", |d| { let _ = fs::remove_file(d.join("verification/c4/lean-completeness-matrix.json")); });
    nr.neg_m("negative: lean-completeness-matrix 315 rules", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { if let Some(a) = m.get_mut("rules").and_then(OVal::as_arr_mut) { a.pop(); } }));
    nr.neg_m("negative: lean-completeness-matrix invalid classification", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { if let Some(a) = m.get_mut("rules").and_then(OVal::as_arr_mut) { a[0].set("classification", OVal::str("mystery")); } }));
    nr.neg_m("negative: lean-completeness-matrix classification counts mismatch", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { if let Some(c) = m.get_mut("counts") { c.set("policy", OVal::Int(2)); } }));
    nr.neg_m("negative: lean-completeness-matrix pureLeanGapsRemaining non-zero", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { m.set("pureLeanGapsRemaining", OVal::Int(1)); }));
    nr.neg_m("negative: lean-completeness-matrix p3Closed not 3", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { m.set("p3Closed", OVal::Int(2)); }));
    nr.neg_m("negative: lean-completeness-matrix fakeBridges non-zero", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { m.set("fakeBridges", OVal::Int(1)); }));
    nr.neg_m("negative: lean-completeness-matrix runtime-dependent missing RTO", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| x.get("classification").and_then(OVal::as_str) == Some("runtime-dependent-bridge"))) { r.remove_key("rtoId"); r.remove_key("rto"); } }));
    nr.neg_m("negative: lean-completeness-matrix unbridged bridgeable-now", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| x.get("classification").and_then(OVal::as_str) == Some("bridgeable-now"))) { r.set("bridgedNow", OVal::Bool(false)); r.set("bridgeStatus", OVal::str("runtime-dependent")); r.remove_key("bridgeModule"); r.set("bridge", OVal::obj_from(vec![("existingBridge", OVal::Bool(false))])); r.set("refinementStatus", OVal::str("none")); } }));
    nr.neg_m("negative: lean-completeness-matrix policy missing rationale", |d| mutate_json_file(d, "verification/c4/lean-completeness-matrix.json", |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| x.get("classification").and_then(OVal::as_str) == Some("policy"))) { r.set("reason", OVal::str("some reason")); r.remove_key("policyRationale"); } }));
    nr.neg_m("negative: lean-to-rust-handoff.json missing", |d| { let _ = fs::remove_file(d.join("verification/c4/lean-to-rust-handoff.json")); });
    nr.neg_m("negative: lean-to-rust-handoff wrong schema", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { h.set("schema", OVal::str("wrong")); }));
    nr.neg_m("negative: lean-to-rust-handoff readyForGoalV15 false", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { h.set("readyForGoalV15", OVal::Bool(false)); }));
    nr.neg_m("negative: lean-to-rust-handoff rtoGroups 9", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { if let Some(a) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut) { a.pop(); } }));
    nr.neg_m("negative: lean-to-rust-handoff duplicate RTO group", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { if let Some(a) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut) { if let Some(first) = a.first().and_then(|x| x.get("id")).cloned() { a[1].set("id", first); } } }));
    nr.neg_m("negative: lean-to-rust-handoff ruleIds 272", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { if let Some(a) = h.get_mut("ruleIds").and_then(OVal::as_arr_mut) { a.remove(0); } }));
    nr.neg_m("negative: lean-to-rust-handoff duplicate ruleIds", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { if let Some(a) = h.get_mut("ruleIds").and_then(OVal::as_arr_mut) { let first = a[0].clone(); a[1] = first; } }));
    nr.neg_m("negative: lean-to-rust-handoff missing rule in rtoGroups", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { if let Some(g) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut).map(|a| &mut a[0]) { if let Some(rids) = g.get_mut("ruleIds").and_then(OVal::as_arr_mut) { rids.remove(0); let n = rids.len(); g.set("ruleCount", OVal::UInt(n as u64)); } } }));
    nr.neg_m("negative: lean-to-rust-handoff ruleIds differ from decisions RTO union", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { if let Some(a) = h.get_mut("ruleIds").and_then(OVal::as_arr_mut) { a[0] = OVal::str("ghost.rule"); } if let Some(rids) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut).and_then(|a| a[0].get_mut("ruleIds")).and_then(OVal::as_arr_mut) { rids[0] = OVal::str("ghost.rule"); } if let Some(rs) = h.get_mut("rules").and_then(OVal::as_arr_mut) { rs[0].set("ruleId", OVal::str("ghost.rule")); } }));
    nr.neg_m("negative: lean-to-rust-handoff counts ruleIds mismatch", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { if let Some(c) = h.get_mut("counts") { c.set("ruleIds", OVal::Int(272)); } }));
    nr.neg_m("negative: lean-to-rust-handoff extra RTO group not in decisions", |d| mutate_json_file(d, "verification/c4/lean-to-rust-handoff.json", |h| { if let Some(a) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut) { a[9].set("id", OVal::str("RTO-11")); } }));
    nr.neg_m("negative: decisions readyForGoalV15 false", |d| mutate_json_file(d, "verification/c4/runtime-target-decisions.json", |x| { x.set("readyForGoalV15", OVal::Bool(false)); }));
    nr.neg_m("negative: decisions readyForGoalV14 false", |d| mutate_json_file(d, "verification/c4/runtime-target-decisions.json", |x| { x.set("readyForGoalV14", OVal::Bool(false)); }));
    nr.neg_m("negative: decisions leanCompleteness missing", |d| mutate_json_file(d, "verification/c4/runtime-target-decisions.json", |x| { x.remove_key("leanCompleteness"); }));
    nr.neg_m("negative: decisions leanCompleteness classification counts mismatch matrix", |d| mutate_json_file(d, "verification/c4/runtime-target-decisions.json", |x| { if let Some(c) = x.get_mut("leanCompleteness").and_then(|l| l.get_mut("classification")) { c.set("policy", OVal::Int(2)); c.set("lean-model-complete", OVal::Int(289)); } }));
    nr.neg_m("negative: decisions leanCompleteness unbridgedBridgeableNow non-zero", |d| mutate_json_file(d, "verification/c4/runtime-target-decisions.json", |x| { if let Some(l) = x.get_mut("leanCompleteness") { l.set("unbridgedBridgeableNow", OVal::Int(1)); } }));
    nr.neg_m("negative: decisions zero field semanticUnresolved non-zero", |d| mutate_json_file(d, "verification/c4/runtime-target-decisions.json", |x| { x.set("semanticUnresolved", OVal::Int(1)); }));
    nr.neg_m("negative: matrix readyForGoalV15 false", |d| mutate_json_file(d, "verification/c4/runtime-target-matrix.json", |x| { x.set("readyForGoalV15", OVal::Bool(false)); }));
    nr.neg_m("negative: matrix leanCompleteness missing", |d| mutate_json_file(d, "verification/c4/runtime-target-matrix.json", |x| { x.remove_key("leanCompleteness"); }));
    nr.neg_m("negative: matrix runtime-handoff rule not covered by handoff RTO groups", |d| mutate_json_file(d, "verification/c4/runtime-target-matrix.json", |x| { if let Some(a) = x.get_mut("rules").and_then(OVal::as_arr_mut) { a.push(OVal::obj_from(vec![("ruleId", OVal::str("extra.rule")), ("status", OVal::str("runtime-handoff"))])); } }));
    nr.neg_m("negative: matrix zero field semanticUnresolved non-zero", |d| mutate_json_file(d, "verification/c4/runtime-target-matrix.json", |x| { x.set("semanticUnresolved", OVal::Int(1)); }));

    if failed > 0 {
        Err(format!("{failed}/{total} failed:\n{}", failures.join("\n")))
    } else {
        Ok(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_status_selftest_103_cases() {
        let count = run_reference_status_selftest().expect("reference status selftest passed");
        assert_eq!(count, 103);
    }

    #[test]
    fn utf8_multibyte_and_multi_occurrence_safety() {
        assert!(!match_after_ws_prefix_ci("Goal v14 Lean — 316", "goal v14", &["runtime"]));
        assert!(!match_after_ws_prefix_starts_ci("Goal v14 — clean", "goal v14", &["clean-core"]));
        assert!(!has_ready_flag_true("readyForGoalV15: —x", "readyForGoalV15"));
        assert!(!has_ready_flag_true("readyForGoalV15: ok—x", "readyForGoalV15"));
        assert!(has_ready_flag_true("readyForGoalV15: true—x", "readyForGoalV15"));
        let pad = "a".repeat(69);
        assert_eq!(
            has_reg_bad(&format!("not part of {pad}—end")),
            None
        );
        assert_eq!(
            has_reg_bad("not part of scope. not part of goal v13x"),
            Some("not part of Goal v13")
        );
    }
}
