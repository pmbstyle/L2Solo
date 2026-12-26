#![forbid(unsafe_code)]
//! Native Rust port of `verification/c4/check-runtime-target-matrix.mjs`
//! (generator, drift guard, and count dumper).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use super::runtime_target_patterns::{
    collect_text_fields, goal_wording_reasons, has_data_gap_clean, has_explicit_ceiling_clean,
    has_explicit_ceiling_raw, has_legacy_label_word, has_limitation_text, has_out_of_scope_clean,
    has_out_of_target_label, has_target_open_marker, has_unresolved_divergence_marker,
    has_unresolved_text_marker, has_user_signoff_requirement, item_unresolved_reasons,
    names_v14_lean_and_v15_runtime, row_unresolved_reasons, runtime_field_goal_reasons,
    scan_forbidden_text, AUTHORITY_LABELS, CONFIDENCES, REFERENCE_PERFECT_ZERO_FIELDS,
    RUNTIME_OBLIGATION_SCOPES, STATUSES, TARGET_CLASSES, UNRESOLVED_DIVERGENCE_CLASSIFICATIONS,
    ZERO_SCAN_ITEM_SKIP,
};
use super::{
    contains_word_ci, escape_md, first_diff, format_js_json, format_js_json_compact, is_issue_url,
    oval_stable_equal, read_ordered_json, read_text, write_text, OVal,
};

pub const C4: &str = "verification/c4";
pub const MATRIX_JSON: &str = "verification/c4/runtime-target-matrix.json";
pub const MATRIX_MD: &str = "verification/c4/runtime-target-matrix.md";
pub const DECISIONS_JSON: &str = "verification/c4/runtime-target-decisions.json";
pub const LEAN_COMPLETENESS_MATRIX: &str = "verification/c4/lean-completeness-matrix.json";
pub const HANDOFF_PACK: &str = "verification/c4/lean-to-rust-handoff.json";

pub const SCHEMA_STATUS: &str = "reference-perfect";
pub const GOAL_V15_CANONICAL: &str = "Goal v15 one-pass clean-core runtime";
const DOMAIN_ORDER: [&str; 8] = ["D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8"];
const SIGN_OFF_IDS: [&str; 3] = ["policy-boundary", "A7", "A10"];
const KNOWN_CONFIDENCES: [&str; 5] = ["high", "medium-high", "medium", "low", "not-applicable"];
const PUBLIC_DIVERGENCE_STATUSES: [&str; 3] = ["none-recorded", "recorded-divergence", "policy-boundary"];
const LEAN_COMPLETENESS_STATUSES: [&str; 2] = ["lean-complete", "lean-maximal"];
const LEAN_CLASSIFICATIONS: [&str; 4] = [
    "lean-model-complete",
    "bridgeable-now",
    "runtime-dependent-bridge",
    "policy",
];
const RTO_GROUP_COUNT: usize = 10;
const RTO_RULE_ID_COUNT: usize = 273;

const LABEL_MAPPING_NOTE: &str = "Public-safe label mapping: the internal working labels that used the private-source acronym are published here as C4-internal-canonical (authority) / C4-canonical-internal (target class); 1:1 mapping, no semantic change; internal working notes retain the acronym.";
const AUTHORITY_POLICY_SUMMARY: &str = "Evidence hierarchy applied to the final reference target: (1) internal four-build cross-check agreement is the final internal canonical for C4-family behavior, confidence medium-high, with public divergence recorded; (2) internal + public/emulator agreement raises confidence; (3) internal-only vs public conflict follows the internal canonical target and records public divergence; (4) public/emulator-only evidence is secondary and cited; (5) web/guides are context/corroboration only, never the sole basis for constants; (6) product/simulation policy choices are lead-decided and labelled L2Solo-policy/configurable.";

fn authority_by_target(tc: &str) -> &'static str {
    match tc {
        "C4-canonical-internal" => "C4-internal-canonical",
        "L2Solo-policy" | "configurable" => "L2Solo-policy",
        _ => "C4-public",
    }
}

fn is_semantic_id(s: &str) -> bool {
    if let Some(rest) = s.strip_prefix('A') {
        if let Ok(n) = rest.parse::<u32>() {
            return (1..=11).contains(&n) && n.to_string() == rest;
        }
    }
    false
}

fn is_rto_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 6 && s.starts_with("RTO-") && b[4].is_ascii_digit() && b[5].is_ascii_digit()
}

pub fn issue_num(url: &str) -> Option<i64> {
    let idx = url.rfind("/issues/")?;
    let tail = &url[idx + "/issues/".len()..];
    if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
        tail.parse::<i64>().ok()
    } else {
        None
    }
}

fn sorted_unique_strings(iter: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    for s in iter {
        set.insert(s);
    }
    set.into_iter().collect()
}

fn sorted_count_oval<'a>(iter: impl IntoIterator<Item = &'a str>) -> OVal {
    let mut map: BTreeMap<&'a str, i64> = BTreeMap::new();
    for k in iter {
        *map.entry(k).or_insert(0) += 1;
    }
    let mut o = OVal::obj();
    for (k, v) in map {
        o.set(k, OVal::Int(v));
    }
    o
}

fn get_str<'a>(v: &'a OVal, k: &str) -> &'a str {
    v.get(k).and_then(OVal::as_str).unwrap_or("")
}

fn get_i64(v: &OVal, k: &str) -> i64 {
    v.get(k).and_then(OVal::as_i64).unwrap_or(0)
}

fn has_lead_word(s: &str) -> bool {
    super::contains_word_ci(s, "lead")
}

fn has_hex_offset(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    let b = low.as_bytes();
    for i in 0..b.len().saturating_sub(2) {
        if b[i] == b'0' && b[i + 1] == b'x' && b[i + 2].is_ascii_hexdigit() {
            return true;
        }
    }
    false
}

#[derive(Clone)]
pub struct Sources {
    pub registry: OVal,
    pub divergences: OVal,
    pub citations: OVal,
    pub depth: OVal,
    pub coverage: OVal,
    pub mapping: OVal,
    pub model_corrections: OVal,
    pub report: OVal,
    pub adapter: OVal,
    pub crosswalk: OVal,
    pub blocking: OVal,
    pub existing_tests: OVal,
    pub lean_assets: String,
}

#[derive(Clone)]
pub struct OptJson {
    pub present: bool,
    pub value: Option<OVal>,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct LeanInputs {
    pub matrix: OptJson,
    pub handoff: OptJson,
}

pub fn load_sources(root: &Path, errors: &mut Vec<String>) -> Option<Sources> {
    let rj = |rel: &str, errs: &mut Vec<String>| match read_ordered_json(&root.join(rel)) {
        Ok(v) => Some(v),
        Err(e) => {
            errs.push(format!("{rel}: {e}"));
            None
        }
    };
    let registry = rj("verification/c4/rule-registry.json", errors);
    let divergences = rj("verification/c4/reference-divergences.json", errors);
    let citations = rj("verification/c4/citations.json", errors);
    let depth = rj("verification/c4/lean-depth-matrix.json", errors);
    let coverage = rj("verification/c4/coverage-matrix.json", errors);
    let mapping = rj("verification/c4/conformance/mapping.json", errors);
    let model_corrections = rj("verification/c4/conformance/model-corrections.json", errors);
    let report = rj("verification/c4/conformance/conformance-report.json", errors);
    let adapter = rj("verification/c4/conformance/adapter-results.json", errors);
    let crosswalk = rj("verification/c4/conformance/divergence-crosswalk.json", errors);
    let blocking = rj("verification/c4/conformance/blocking-rules.json", errors);
    let existing_tests = rj("verification/c4/conformance/existing-test-results.json", errors);
    let lean_assets = match read_text(&root.join("verification/c4/lean-assets.md")) {
        Ok(t) => Some(t),
        Err(e) => {
            errors.push(format!("verification/c4/lean-assets.md: {e}"));
            None
        }
    };
    Some(Sources {
        registry: registry?,
        divergences: divergences?,
        citations: citations?,
        depth: depth?,
        coverage: coverage?,
        mapping: mapping?,
        model_corrections: model_corrections?,
        report: report?,
        adapter: adapter?,
        crosswalk: crosswalk?,
        blocking: blocking?,
        existing_tests: existing_tests?,
        lean_assets: lean_assets?,
    })
}

pub fn read_lean_inputs(root: &Path) -> LeanInputs {
    let ro = |rel: &str| {
        let full = root.join(rel);
        if !full.exists() {
            return OptJson {
                present: false,
                value: None,
                error: None,
            };
        }
        match read_ordered_json(&full) {
            Ok(v) => OptJson {
                present: true,
                value: Some(v),
                error: None,
            },
            Err(e) => OptJson {
                present: true,
                value: None,
                error: Some(e),
            },
        }
    };
    LeanInputs {
        matrix: ro(LEAN_COMPLETENESS_MATRIX),
        handoff: ro(HANDOFF_PACK),
    }
}

fn parse_lean_assets_counts(text: &str) -> (Option<i64>, Option<i64>) {
    let marker = "C4Spec ";
    let mid = ", C4Refinement ";
    let mut pos = 0;
    while let Some(rel) = text[pos..].find(marker) {
        let s = pos + rel + marker.len();
        let dl = text[s..].bytes().take_while(|b| b.is_ascii_digit()).count();
        if dl > 0 && text[s + dl..].starts_with(mid) {
            let r_s = s + dl + mid.len();
            let r_dl = text[r_s..].bytes().take_while(|b| b.is_ascii_digit()).count();
            if r_dl > 0 {
                return (
                    text[s..s + dl].parse::<i64>().ok(),
                    text[r_s..r_s + r_dl].parse::<i64>().ok(),
                );
            }
        }
        pos = s;
    }
    (None, None)
}

pub fn compute_counts(s: &Sources) -> OVal {
    let rules = s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    let rep = &s.report;
    let rep_rules = rep.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    let by_status = rep
        .get("summary")
        .and_then(|x| x.get("rules"))
        .and_then(|x| x.get("byStatus"))
        .unwrap_or(&OVal::Null);
    let (spec_audits, ref_audits) = parse_lean_assets_counts(&s.lean_assets);
    let bridged: Vec<&OVal> = rules
        .iter()
        .filter(|r| get_str(r, "refinementStatus") != "none")
        .collect();
    let ref_mods: HashSet<&str> = bridged.iter().map(|r| get_str(r, "refinementModule")).collect();
    let xw_entries = s
        .crosswalk
        .get("rules")
        .and_then(OVal::as_obj)
        .unwrap_or(&[]);
    let xw_explained: Vec<&(String, OVal)> = xw_entries
        .iter()
        .filter(|(_, v)| get_str(v, "verdict") == "explained")
        .collect();
    let xw_lag = xw_explained
        .iter()
        .filter(|(_, v)| v.get("issue").is_some_and(OVal::js_truthy))
        .count();
    let mut fail_ids: Vec<String> = rep_rules
        .iter()
        .filter(|r| get_str(r, "status") == "fail")
        .map(|r| get_str(r, "ruleId").to_string())
        .collect();
    fail_ids.sort();
    let divs = s.divergences.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]);
    let div_rules: HashSet<&str> = divs.iter().map(|d| get_str(d, "ruleId")).collect();
    let cit_obj = s.citations.get("citations").and_then(OVal::as_obj).unwrap_or(&[]);
    let ov_files = s.citations.get("oracleVectorFiles").and_then(OVal::as_obj).unwrap_or(&[]);
    let ov_sum = rep.get("summary").and_then(|x| x.get("oracleVectors")).unwrap_or(&OVal::Null);
    let ov_cov = ov_sum.get("coverage").unwrap_or(&OVal::Null);
    let ov_union = ov_sum.get("union").unwrap_or(&OVal::Null);
    let dep_sum = s.depth.get("summary").unwrap_or(&OVal::Null);
    let sort_obj_keys = |v: Option<&OVal>| -> OVal {
        let mut map: BTreeMap<&str, OVal> = BTreeMap::new();
        for (k, val) in v.and_then(OVal::as_obj).unwrap_or(&[]) {
            map.insert(k.as_str(), val.clone());
        }
        let mut o = OVal::obj();
        for (k, val) in map {
            o.set(k, val);
        }
        o
    };
    let dep_comp = s.depth.get("completion").unwrap_or(&OVal::Null);
    let rules_at_target = if get_i64(dep_comp, "rulesBelowTarget") == 0
        && get_i64(dep_comp, "rulesNotModeled") == 0
    {
        get_i64(dep_comp, "totalRules")
    } else {
        0
    };
    let adapters = rep.get("adapters").unwrap_or(&OVal::Null);
    let ex_tot = rep.get("existingTests").and_then(|x| x.get("totals")).unwrap_or(&OVal::Null);
    let ma_c = rep.get("mismatchAnalysis").and_then(|x| x.get("counts")).unwrap_or(&OVal::Null);
    let rep_bl = rep.get("blocking").unwrap_or(&OVal::Null);
    let rep_mc = rep.get("modelCorrections").unwrap_or(&OVal::Null);
    let mut rules_by_dom = OVal::obj();
    for d in DOMAIN_ORDER {
        rules_by_dom.set(
            d,
            OVal::UInt(rules.iter().filter(|r| get_str(r, "domain") == d).count() as u64),
        );
    }
    let map_rules = s.mapping.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    let cov_rows = s.coverage.get("rows").and_then(OVal::as_arr).unwrap_or(&[]);
    let theorem_claims: u64 = rules
        .iter()
        .map(|r| {
            let ls = r
                .get("leanSpec")
                .and_then(|x| x.get("theorems"))
                .and_then(OVal::as_arr)
                .map_or(0, |a| a.len() as u64);
            let rf = r
                .get("refinementTheorems")
                .and_then(OVal::as_arr)
                .map_or(0, |a| a.len() as u64);
            ls + rf
        })
        .sum();
    let bridged_proven = bridged
        .iter()
        .filter(|r| get_str(r, "refinementStatus") == "proven")
        .count() as u64;
    let bridged_partial = bridged
        .iter()
        .filter(|r| get_str(r, "refinementStatus") == "partial")
        .count() as u64;
    let bridged_re = bridged
        .iter()
        .filter(|r| get_str(r, "refinementStatus") == "runtime-equivalence")
        .count() as u64;
    let refined_cnt = rules
        .iter()
        .filter(|r| get_str(r, "classification") == "refined")
        .count() as u64;
    let opt_i64 = |v: Option<i64>| v.map(OVal::Int).unwrap_or(OVal::Null);

    OVal::obj_from(vec![
        ("rules", OVal::UInt(rules.len() as u64)),
        ("domains", OVal::UInt(DOMAIN_ORDER.len() as u64)),
        ("rulesByDomain", rules_by_dom),
        ("classification", sorted_count_oval(rules.iter().map(|r| get_str(r, "classification")))),
        ("leanStatus", sorted_count_oval(rules.iter().map(|r| get_str(r, "leanStatus")))),
        ("refinementStatus", sorted_count_oval(rules.iter().map(|r| get_str(r, "refinementStatus")))),
        ("gapStatus", sorted_count_oval(rules.iter().map(|r| get_str(r, "gapStatus")))),
        ("conformanceClass", sorted_count_oval(map_rules.iter().map(|r| get_str(r, "conformanceClass")))),
        ("conformanceStatus", sorted_count_oval(rep_rules.iter().map(|r| get_str(r, "status")))),
        ("handoffPriority", sorted_count_oval(map_rules.iter().map(|r| get_str(r, "handoffPriority")))),
        ("bridgedRules", OVal::UInt(bridged.len() as u64)),
        ("bridgedProven", OVal::UInt(bridged_proven)),
        ("bridgedPartial", OVal::UInt(bridged_partial)),
        ("bridgedRuntimeEquivalence", OVal::UInt(bridged_re)),
        ("refinedRules", OVal::UInt(refined_cnt)),
        ("refinementModules", OVal::UInt(ref_mods.len() as u64)),
        ("divergences", OVal::UInt(divs.len() as u64)),
        ("rulesWithDivergences", OVal::UInt(div_rules.len() as u64)),
        (
            "decisions",
            OVal::UInt(
                s.divergences
                    .get("decisionRegister")
                    .and_then(OVal::as_arr)
                    .map_or(0, |a| a.len() as u64),
            ),
        ),
        ("citations", OVal::UInt(cit_obj.len() as u64)),
        ("citationKinds", sorted_count_oval(cit_obj.iter().map(|(_, c)| get_str(c, "kind")))),
        ("oracleVectorFiles", OVal::UInt(ov_files.len() as u64)),
        ("oracleVectors", ov_sum.get("total").cloned().unwrap_or(OVal::Int(0))),
        ("coverageRows", OVal::UInt(cov_rows.len() as u64)),
        (
            "coverageOutOfScopeRows",
            OVal::UInt(cov_rows.iter().filter(|r| r.get("outOfScopeReason").is_some_and(OVal::js_truthy)).count() as u64),
        ),
        (
            "depth",
            OVal::obj_from(vec![
                ("byCurrentLevel", sort_obj_keys(dep_sum.get("byCurrentLevel"))),
                ("byTargetLevel", sort_obj_keys(dep_sum.get("byTargetLevel"))),
                ("rulesAtTarget", OVal::Int(rules_at_target)),
            ]),
        ),
        (
            "conformance",
            OVal::obj_from(vec![
                ("pass", OVal::Int(get_i64(by_status, "pass"))),
                ("fail", OVal::Int(get_i64(by_status, "fail"))),
                ("unsupported", OVal::Int(get_i64(by_status, "unsupported"))),
                ("notExecuted", OVal::Int(get_i64(by_status, "not-executed"))),
            ]),
        ),
        (
            "adapter",
            OVal::obj_from(vec![
                ("handled", adapters.get("executed").cloned().unwrap_or(OVal::Int(0))),
                ("supported", adapters.get("supported").cloned().unwrap_or(OVal::Int(0))),
                ("pass", adapters.get("pass").cloned().unwrap_or(OVal::Int(0))),
                ("fail", adapters.get("fail").cloned().unwrap_or(OVal::Int(0))),
                ("unsupported", adapters.get("unsupported").cloned().unwrap_or(OVal::Int(0))),
                ("rulesWithAdapter", adapters.get("rulesWithAdapter").cloned().unwrap_or(OVal::Int(0))),
                ("rulesWithAdapterExecution", adapters.get("rulesWithAdapterExecution").cloned().unwrap_or(OVal::Int(0))),
                ("rulesAllUnsupported", adapters.get("rulesAllUnsupported").cloned().unwrap_or(OVal::Int(0))),
            ]),
        ),
        (
            "existingOracle",
            OVal::obj_from(vec![
                ("executed", ov_sum.get("executedByExistingOracleTests").cloned().unwrap_or(OVal::Int(0))),
                ("fileLevel", ov_sum.get("fileLevelByExistingOracleTests").cloned().unwrap_or(OVal::Int(0))),
                ("unionLower", ov_union.get("lowerBound").cloned().unwrap_or(OVal::Int(0))),
                ("unionUpper", ov_union.get("upperBound").cloned().unwrap_or(OVal::Int(0))),
                ("unionTotal", ov_sum.get("total").cloned().unwrap_or(OVal::Int(0))),
                ("unionPct", ov_cov.get("combinedLowerBoundPct").cloned().unwrap_or(OVal::Int(0))),
                ("adapterSupportedPct", ov_cov.get("adapterVerdictPct").cloned().unwrap_or(OVal::Int(0))),
                ("adapterHandledPct", ov_cov.get("adapterHandledPct").cloned().unwrap_or(OVal::Int(0))),
            ]),
        ),
        (
            "existingTests",
            OVal::obj_from(vec![
                ("binaries", ex_tot.get("binaries").cloned().unwrap_or(OVal::Int(0))),
                ("tests", ex_tot.get("tests").cloned().unwrap_or(OVal::Int(0))),
                ("pass", ex_tot.get("pass").cloned().unwrap_or(OVal::Int(0))),
                ("fail", ex_tot.get("fail").cloned().unwrap_or(OVal::Int(0))),
                ("ignored", ex_tot.get("ignored").cloned().unwrap_or(OVal::Int(0))),
                ("complete", rep.get("existingTests").and_then(|x| x.get("complete")).cloned().unwrap_or(OVal::Bool(false))),
            ]),
        ),
        (
            "mismatch",
            OVal::obj_from(vec![
                ("rules", ma_c.get("rules").cloned().unwrap_or(OVal::Int(0))),
                ("vectors", ma_c.get("vectors").cloned().unwrap_or(OVal::Int(0))),
                ("documentedRules", ma_c.get("documentedRules").cloned().unwrap_or(OVal::Int(0))),
                ("documentedVectors", ma_c.get("documentedVectors").cloned().unwrap_or(OVal::Int(0))),
                ("newFindingRules", ma_c.get("newFindingRules").cloned().unwrap_or(OVal::Int(0))),
                ("newFindingVectors", ma_c.get("newFindingVectors").cloned().unwrap_or(OVal::Int(0))),
            ]),
        ),
        (
            "crosswalk",
            OVal::obj_from(vec![
                ("entries", OVal::UInt(xw_entries.len() as u64)),
                ("explained", OVal::UInt(xw_explained.len() as u64)),
                ("explainedRuntimeLag", OVal::UInt(xw_lag as u64)),
                ("unsupported", OVal::UInt(xw_entries.iter().filter(|(_, v)| get_str(v, "verdict") == "unsupported").count() as u64)),
                (
                    "unapplied",
                    OVal::UInt(
                        rep.get("divergenceCrosswalk")
                            .and_then(|x| x.get("unappliedRuleIds"))
                            .and_then(OVal::as_arr)
                            .map_or(0, |a| a.len() as u64),
                    ),
                ),
            ]),
        ),
        (
            "blocking",
            OVal::obj_from(vec![
                ("rules", OVal::UInt(s.blocking.get("rules").and_then(OVal::as_arr).map_or(0, |a| a.len() as u64))),
                ("status", rep_bl.get("status").cloned().unwrap_or(OVal::Null)),
                ("violations", OVal::UInt(rep_bl.get("violations").and_then(OVal::as_arr).map_or(0, |a| a.len() as u64))),
                ("existingTestsPass", rep_bl.get("existingTestsPass").cloned().unwrap_or(OVal::Bool(false))),
            ]),
        ),
        (
            "modelCorrections",
            {
                let mut mc = OVal::obj_from(vec![
                    ("decisions", OVal::UInt(s.model_corrections.get("decisions").and_then(OVal::as_arr).map_or(0, |a| a.len() as u64))),
                    ("rulesWithDecision", OVal::UInt(s.model_corrections.get("ruleIndex").and_then(OVal::as_obj).map_or(0, |o| o.len() as u64))),
                ]);
                for (dst, src_key) in [
                    ("pending", "pendingModelCorrectionRules"),
                    ("followUp", "followUpRules"),
                    ("open", "openRules"),
                ] {
                    if let Some(v) = rep_mc.get(src_key) {
                        mc.set(dst, v.clone());
                    }
                }
                mc
            },
        ),
        ("failRuleIds", OVal::Arr(fail_ids.into_iter().map(OVal::str).collect())),
        (
            "formal",
            OVal::obj_from(vec![
                ("c4SpecAudits", opt_i64(spec_audits)),
                ("c4RefinementAudits", opt_i64(ref_audits)),
                ("refinementModules", OVal::UInt(ref_mods.len() as u64)),
                ("bridgedRules", OVal::UInt(bridged.len() as u64)),
                ("bridgedProven", OVal::UInt(bridged_proven)),
                ("bridgedRuntimeEquivalence", OVal::UInt(bridged_re)),
                ("refinedRules", OVal::UInt(refined_cnt)),
                ("ruleTheoremClaims", OVal::UInt(theorem_claims)),
            ]),
        ),
    ])
}

pub fn validate_sources(s: &Sources, errors: &mut Vec<String>) -> Option<OVal> {
    let Some(rules) = s.registry.get("rules").and_then(OVal::as_arr) else {
        errors.push("rule-registry.json: expected 316 rules, found n/a".into());
        return None;
    };
    if rules.len() != 316 {
        errors.push(format!("rule-registry.json: expected 316 rules, found {}", rules.len()));
        return None;
    }
    let ids: Vec<&str> = rules.iter().map(|r| get_str(r, "id")).collect();
    let id_set: HashSet<&str> = ids.iter().copied().collect();
    if id_set.len() != ids.len() {
        errors.push("rule-registry.json: duplicate rule id".into());
    }
    let map_rules = s.mapping.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    let rep_rules = s.report.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    let dep_rules = s.depth.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    let cov_rule_rows: Vec<&OVal> = s
        .coverage
        .get("rows")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter(|r| r.get("ruleId").is_some_and(OVal::js_truthy))
        .collect();
    let mut map_by: HashMap<&str, &OVal> = HashMap::new();
    for r in map_rules { map_by.insert(get_str(r, "ruleId"), r); }
    let mut rep_by: HashMap<&str, &OVal> = HashMap::new();
    for r in rep_rules { rep_by.insert(get_str(r, "ruleId"), r); }
    let mut dep_by: HashMap<&str, &OVal> = HashMap::new();
    for r in dep_rules { dep_by.insert(get_str(r, "ruleId"), r); }
    let mut cov_by: HashMap<&str, &OVal> = HashMap::new();
    for r in &cov_rule_rows { cov_by.insert(get_str(r, "ruleId"), *r); }

    for (label, list) in [
        ("mapping", map_rules.iter().collect::<Vec<_>>()),
        ("conformance-report", rep_rules.iter().collect::<Vec<_>>()),
        ("lean-depth-matrix", dep_rules.iter().collect::<Vec<_>>()),
        ("coverage rule rows", cov_rule_rows),
    ] {
        let set: HashSet<&str> = list.iter().map(|r| get_str(r, "ruleId")).collect();
        if set.len() != 316 || list.len() != 316 {
            errors.push(format!("{label}: expected 316 unique rule rows, found {} / {}", list.len(), set.len()));
        }
        for &id in &ids {
            if !set.contains(id) { errors.push(format!("{label}: missing rule {id}")); }
        }
        for &id in &set {
            if !id_set.contains(id) { errors.push(format!("{label}: extra rule {id}")); }
        }
    }
    for r in rules {
        let rid = get_str(r, "id");
        let (Some(&m), Some(&rp), Some(&dp), Some(&cv)) = (map_by.get(rid), rep_by.get(rid), dep_by.get(rid), cov_by.get(rid)) else {
            continue;
        };
        if get_str(m, "domain") != get_str(r, "domain") || get_str(rp, "domain") != get_str(r, "domain") || get_str(dp, "domain") != get_str(r, "domain") || get_str(cv, "domain") != get_str(r, "domain") {
            errors.push(format!("domain drift for {rid}"));
        }
        if get_str(m, "title") != get_str(r, "title") || get_str(rp, "title") != get_str(r, "title") || get_str(dp, "title") != get_str(r, "title") || get_str(cv, "title") != get_str(r, "title") {
            errors.push(format!("title drift for {rid}"));
        }
        if get_str(m, "classification") != get_str(r, "classification") || get_str(dp, "currentClassification") != get_str(r, "classification") || get_str(cv, "classification") != get_str(r, "classification") {
            errors.push(format!("classification drift for {rid}"));
        }
        if get_str(m, "leanStatus") != get_str(r, "leanStatus") || get_str(dp, "currentLeanStatus") != get_str(r, "leanStatus") || get_str(cv, "leanStatus") != get_str(r, "leanStatus") {
            errors.push(format!("leanStatus drift for {rid}"));
        }
        if get_str(m, "gapStatus") != get_str(r, "gapStatus") || get_str(dp, "currentGapStatus") != get_str(r, "gapStatus") || get_str(cv, "gapStatus") != get_str(r, "gapStatus") {
            errors.push(format!("gapStatus drift for {rid}"));
        }
        if get_str(dp, "currentRefinementStatus") != get_str(r, "refinementStatus") || get_str(cv, "refinementStatus") != get_str(r, "refinementStatus") {
            errors.push(format!("refinementStatus drift for {rid}"));
        }
        let rv = r.get("oracleVectors").map(format_js_json_compact).unwrap_or_default();
        if m.get("oracleFiles").map(format_js_json_compact).unwrap_or_default() != rv {
            errors.push(format!("oracle file list drift for {rid}"));
        }
        if cv.get("oracleVectors").map(format_js_json_compact).unwrap_or_default() != rv {
            errors.push(format!("coverage oracle file list drift for {rid}"));
        }
        if m.get("oracleVectors").and_then(OVal::as_i64) != rp.get("oracleVectors").and_then(|o| o.get("total")).and_then(OVal::as_i64) {
            errors.push(format!("oracle vector count drift for {rid}"));
        }
    }
    let divs = s.divergences.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]);
    let d_cnt = s.divergences.get("counts").unwrap_or(&OVal::Null);
    if divs.len() as i64 != get_i64(d_cnt, "divergences") {
        errors.push("reference-divergences counts.divergences mismatch".into());
    }
    let div_rules: HashSet<&str> = divs.iter().map(|d| get_str(d, "ruleId")).collect();
    if div_rules.len() as i64 != get_i64(d_cnt, "rulesWithDivergences") {
        errors.push("reference-divergences counts.rulesWithDivergences mismatch".into());
    }
    for d in divs {
        let rid = get_str(d, "ruleId");
        if !id_set.contains(rid) {
            errors.push(format!("reference-divergences unknown rule {rid}"));
        }
    }
    let decs: Vec<&str> = s.divergences.get("decisionRegister").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|d| get_str(d, "id")).collect();
    if decs.len() != 29 || (1..=29).any(|n| !decs.contains(&format!("DEC-{n}").as_str())) {
        errors.push("reference-divergences decisionRegister must contain DEC-1..DEC-29".into());
    }
    let counts = compute_counts(s);
    let rep = &s.report;
    if rep.get("summary").and_then(|x| x.get("rules")).and_then(|x| x.get("total")).and_then(OVal::as_i64) != Some(316) {
        errors.push("conformance-report summary rule total drift".into());
    }
    let conf = counts.get("conformance").unwrap_or(&OVal::Null);
    if get_i64(conf, "pass") + get_i64(conf, "fail") + get_i64(conf, "unsupported") + get_i64(conf, "notExecuted") != 316 {
        errors.push("conformance-report status buckets do not sum to 316".into());
    }
    let ad_rep = rep.get("adapters").unwrap_or(&OVal::Null);
    let ad_tot = s.adapter.get("totals").unwrap_or(&OVal::Null);
    for k in ["executed", "supported", "pass", "fail"] {
        if ad_rep.get(k) != ad_tot.get(k) {
            errors.push("conformance-report adapters disagree with adapter-results totals".into());
            break;
        }
    }
    if get_i64(ad_tot, "rules") != 316 || ad_rep.get("vectors") != counts.get("oracleVectors") {
        errors.push("adapter totals rules/vectors drift".into());
    }
    let et_s = s.existing_tests.get("totals").unwrap_or(&OVal::Null);
    let et_r = rep.get("existingTests").and_then(|x| x.get("totals")).unwrap_or(&OVal::Null);
    if et_s.get("tests") != et_r.get("tests") || et_s.get("pass") != et_r.get("pass") || et_s.get("fail") != et_r.get("fail") {
        errors.push("existing-test-results disagree with conformance-report".into());
    }
    if get_i64(et_s, "tests") <= 0
        || get_i64(et_s, "fail") != 0
        || get_i64(et_s, "pass") != get_i64(et_s, "tests")
        || get_i64(et_r, "fail") != 0
        || get_i64(et_r, "pass") != get_i64(et_r, "tests")
        || rep.get("existingTests").and_then(|x| x.get("complete")).and_then(OVal::as_bool) != Some(true)
        || s.existing_tests.get("cargoExitCode").is_some_and(|v| v.as_i64() != Some(0))
    {
        errors.push("existing tests must all pass with 0 failures and complete=true".into());
    }
    let bl_len = s.blocking.get("rules").and_then(OVal::as_arr).map_or(0, |a| a.len());
    let rep_bl = rep.get("blocking").unwrap_or(&OVal::Null);
    let rep_bl_len = rep_bl.get("ruleIds").and_then(OVal::as_arr).map_or(0, |a| a.len());
    if bl_len != rep_bl_len {
        errors.push("blocking-rules list length differs from conformance-report".into());
    }
    if get_str(rep_bl, "status") != "pass"
        || !rep_bl.get("violations").and_then(OVal::as_arr).is_some_and(|a| a.is_empty())
        || rep_bl.get("existingTestsPass").and_then(OVal::as_bool) != Some(true)
    {
        errors.push("blocking gate is not PASS".into());
    }
    let doc_len = rep.get("mismatchAnalysis").and_then(|x| x.get("documented")).and_then(OVal::as_arr).map_or(0, |a| a.len()) as i64;
    let mm_rules = counts.get("mismatch").and_then(|x| x.get("rules")).and_then(OVal::as_i64).unwrap_or(-1);
    if doc_len != mm_rules {
        errors.push("mismatchAnalysis.documented length differs from mismatch count".into());
    }
    if mm_rules != get_i64(conf, "fail") {
        errors.push("mismatch rule count differs from conformance fail count".into());
    }
    Some(counts)
}

pub fn compare_baseline(expected: &OVal, actual: Option<&OVal>, where_path: &str, errors: &mut Vec<String>) {
    match expected {
        OVal::Arr(_) => {
            let eq = actual.is_some_and(|a| format_js_json_compact(expected) == format_js_json_compact(a));
            if !eq {
                errors.push(format!(
                    "baseline drift at {where_path}: expected {}, source {}",
                    format_js_json_compact(expected),
                    actual.map(format_js_json_compact).unwrap_or_else(|| "undefined".into())
                ));
            }
        }
        OVal::Obj(entries) => {
            for (k, v) in entries {
                compare_baseline(v, actual.and_then(|a| a.get(k)), &format!("{where_path}.{k}"), errors);
            }
        }
        _ => {
            let eq = actual.is_some_and(|a| match (expected.as_f64(), a.as_f64()) {
                (Some(x), Some(y)) => x == y,
                _ => expected == a,
            });
            if !eq {
                errors.push(format!(
                    "baseline drift at {where_path}: expected {}, source {}",
                    format_js_json_compact(expected),
                    actual.map(format_js_json_compact).unwrap_or_else(|| "undefined".into())
                ));
            }
        }
    }
}

struct Ctx<'a> {
    closed: HashSet<i64>,
    non_runtime: HashSet<i64>,
    fallback_issue: String,
    rule_by_id: HashMap<&'a str, &'a OVal>,
    map_by_id: HashMap<&'a str, &'a OVal>,
    rep_by_id: HashMap<&'a str, &'a OVal>,
    dep_by_id: HashMap<&'a str, &'a OVal>,
    div_by_rule: HashMap<&'a str, Vec<&'a OVal>>,
    mc_by_rule: HashMap<&'a str, Vec<&'a str>>,
    dec_by_rule: HashMap<&'a str, Vec<&'a str>>,
    dec_by_id: HashMap<&'a str, &'a OVal>,
}

fn make_ctx<'a>(s: &'a Sources, decisions: &OVal) -> Ctx<'a> {
    let closed: HashSet<i64> = decisions
        .get("closedIssues")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(OVal::as_i64)
        .collect();
    let rip = decisions.get("runtimeIssuePolicy");
    let non_runtime: HashSet<i64> = rip
        .and_then(|p| p.get("nonRuntimeIssues"))
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(OVal::as_i64)
        .collect();
    let fb_num = rip
        .and_then(|p| p.get("fallbackHandoffIssue"))
        .and_then(OVal::as_i64)
        .unwrap_or(375);
    let fallback_issue = format!("https://github.com/TON14/L2Solo/issues/{fb_num}");
    let mut rule_by_id = HashMap::new();
    for r in s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
        rule_by_id.insert(get_str(r, "id"), r);
    }
    let mut map_by_id = HashMap::new();
    for r in s.mapping.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
        map_by_id.insert(get_str(r, "ruleId"), r);
    }
    let mut rep_by_id = HashMap::new();
    for r in s.report.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
        rep_by_id.insert(get_str(r, "ruleId"), r);
    }
    let mut dep_by_id = HashMap::new();
    for r in s.depth.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
        dep_by_id.insert(get_str(r, "ruleId"), r);
    }
    let mut div_by_rule: HashMap<&'a str, Vec<&'a OVal>> = HashMap::new();
    for d in s.divergences.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]) {
        div_by_rule.entry(get_str(d, "ruleId")).or_default().push(d);
    }
    let mut mc_by_rule: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    for d in s.model_corrections.get("decisions").and_then(OVal::as_arr).unwrap_or(&[]) {
        let did = get_str(d, "id");
        for rid in d.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(rs) = rid.as_str() {
                mc_by_rule.entry(rs).or_default().push(did);
            }
        }
    }
    let mut dec_by_rule: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    let mut dec_by_id: HashMap<&'a str, &'a OVal> = HashMap::new();
    for d in s.divergences.get("decisionRegister").and_then(OVal::as_arr).unwrap_or(&[]) {
        let did = get_str(d, "id");
        dec_by_id.insert(did, d);
        for rid in d.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(rs) = rid.as_str() {
                dec_by_rule.entry(rs).or_default().push(did);
            }
        }
    }
    Ctx {
        closed,
        non_runtime,
        fallback_issue,
        rule_by_id,
        map_by_id,
        rep_by_id,
        dep_by_id,
        div_by_rule,
        mc_by_rule,
        dec_by_rule,
        dec_by_id,
    }
}

fn collect_issues(rule: &OVal, ctx: &Ctx<'_>) -> (Vec<String>, Vec<String>) {
    let rid = get_str(rule, "id");
    let rp = ctx.rep_by_id.get(rid).copied();
    let mut raw: Vec<String> = Vec::new();
    let mut push = |u: Option<&str>| {
        if let Some(s) = u.filter(|x| is_issue_url(x)) {
            raw.push(s.to_string());
        }
    };
    push(rule.get("issue").and_then(OVal::as_str));
    for u in rule.get("relatedIssues").and_then(OVal::as_arr).unwrap_or(&[]) {
        push(u.as_str());
    }
    push(
        rp.and_then(|r| r.get("divergenceAssessment"))
            .and_then(|d| d.get("issue"))
            .and_then(OVal::as_str),
    );
    if let Some(divs) = ctx.div_by_rule.get(rid) {
        for d in divs {
            push(d.get("issue").and_then(OVal::as_str));
        }
    }
    if let Some(decs) = ctx.dec_by_rule.get(rid) {
        for did in decs {
            if let Some(dec) = ctx.dec_by_id.get(did) {
                push(dec.get("issue").and_then(OVal::as_str));
            }
        }
    }
    let mut open: Vec<String> = raw
        .into_iter()
        .filter(|u| issue_num(u).is_none_or(|n| !ctx.closed.contains(&n)))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    open.sort_by_key(|u| issue_num(u).unwrap_or(0));
    let runtime_open: Vec<String> = open
        .iter()
        .filter(|u| issue_num(u).is_none_or(|n| !ctx.non_runtime.contains(&n)))
        .cloned()
        .collect();
    (open, runtime_open)
}

fn residual_gap(rule: &OVal) -> bool {
    if get_str(rule, "gapStatus") == "open" {
        return true;
    }
    rule.get("knownDivergences")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .any(|k| {
            matches!(
                get_str(k, "classification"),
                "implementation_gap" | "runtime_gap" | "feature_gap" | "conservation_edge"
            )
        })
}

fn derive_target_class(rule: &OVal, ctx: &Ctx<'_>) -> &'static str {
    let auth = get_str(rule, "authority").to_ascii_lowercase();
    let internal_auth = auth.contains("internal canonical")
        || auth.contains("internal provisional canonical")
        || auth.contains("four-build cross-check")
        || auth.contains("internal reference review")
        || auth.contains("four-build");
    let internal_mc = ctx.mc_by_rule.get(get_str(rule, "id")).is_some_and(|list| {
        list.iter()
            .any(|d| ["D-01", "D-02", "D-03", "D-04", "D-07", "D-08", "D-09"].contains(d))
    });
    if internal_auth || internal_mc {
        "C4-canonical-internal"
    } else {
        "C4-canonical-public"
    }
}

fn derive_canonical(rule: &OVal) -> String {
    let title = get_str(rule, "title").trim();
    let formula = get_str(rule, "formula").trim();
    if !formula.is_empty()
        && formula != title
        && formula.chars().count() <= 190
        && !has_hex_offset(formula)
        && !contains_word_ci(formula, "todo")
        && !contains_word_ci(formula, "tbd")
        && !has_target_open_marker(formula)
    {
        format!("{title} — {formula}")
    } else {
        title.to_string()
    }
}

fn default_confidence(tc: &str, gap: &str, div_classes: &[String]) -> &'static str {
    if tc == "C4-canonical-internal" {
        return "medium-high";
    }
    if tc == "L2Solo-policy" || tc == "configurable" {
        return "high";
    }
    if gap == "open"
        || div_classes.iter().any(|c| {
            matches!(
                c.as_str(),
                "unresolved_authority" | "data_gap" | "data_audit_pending" | "feature_gap"
            )
        })
    {
        return "medium";
    }
    if gap == "partial"
        || div_classes.iter().any(|c| {
            matches!(
                c.as_str(),
                "implementation_gap" | "runtime_gap" | "reference_divergence" | "conservation_edge"
            )
        })
    {
        return "medium-high";
    }
    "high"
}

fn default_pub_div_status(tc: &str, count: usize) -> &'static str {
    if tc == "L2Solo-policy" || tc == "configurable" {
        "policy-boundary"
    } else if count > 0 {
        "recorded-divergence"
    } else {
        "none-recorded"
    }
}

fn default_pub_div_summary(tc: &str, auth: &str, div_ids: &[String], classes: &[String], refs: &[String]) -> String {
    let issue_refs = if refs.is_empty() {
        String::new()
    } else {
        format!(" Tracking: {}.", refs.join(", "))
    };
    if tc == "L2Solo-policy" || tc == "configurable" {
        format!("L2Solo policy/configurable boundary; not a C4 rule; see policyBoundary.{issue_refs}")
    } else if !div_ids.is_empty() {
        format!(
            "Recorded reference-divergence entries: {} ({}).{issue_refs}",
            div_ids.join(", "),
            classes.join(", ")
        )
    } else {
        format!("No recorded reference-divergence entry; target follows {auth} authority.{issue_refs}")
    }
}

fn default_runtime_expectation(status: &str, rule: &OVal, rid: &str, refs: &[String]) -> String {
    let r_str = if refs.is_empty() {
        String::new()
    } else {
        format!(" Tracked: {}.", refs.join(", "))
    };
    let title = {
        let t = get_str(rule, "title");
        if t.is_empty() { rid } else { t }
    };
    if status == "runtime-handoff" {
        format!("{GOAL_V15_CANONICAL}: align runtime behavior to the final reference target for this rule ({title}), update runtime conformance/oracle parity, and close the handoff.{r_str}")
    } else {
        format!("{GOAL_V15_CANONICAL}: no target change required; keep existing runtime behavior aligned to the final reference target ({title}) and keep oracle/vector parity.{r_str}")
    }
}

fn compute_semantic_unresolved(rows: &[OVal], semantic_items: &[OVal]) -> (Vec<(String, Vec<String>)>, Vec<(String, Vec<String>)>) {
    let mut bad_rules = Vec::new();
    for row in rows {
        let rs = row_unresolved_reasons(row);
        if !rs.is_empty() {
            let rid = row.get("ruleId").and_then(OVal::as_str).unwrap_or("?");
            bad_rules.push((rid.to_string(), rs));
        }
    }
    let mut bad_items = Vec::new();
    for item in semantic_items {
        let rs = item_unresolved_reasons(item);
        if !rs.is_empty() {
            let id = item.get("id").and_then(OVal::as_str).unwrap_or("?");
            bad_items.push((id.to_string(), rs));
        }
    }
    (bad_rules, bad_items)
}

fn collect_zero_info(
    rows: &[OVal],
    semantic_items: &[OVal],
    decisions: &OVal,
    s: &Sources,
) -> HashMap<&'static str, Vec<String>> {
    let mut out: HashMap<&'static str, Vec<String>> = HashMap::new();
    for f in REFERENCE_PERFECT_ZERO_FIELDS {
        out.insert(f, Vec::new());
    }
    let (su_r, su_i) = compute_semantic_unresolved(rows, semantic_items);
    let mut su_details = Vec::new();
    for (rid, rs) in su_r {
        su_details.push(format!("rule {rid} ({})", rs.join("; ")));
    }
    for (id, rs) in su_i {
        su_details.push(format!("item {id} ({})", rs.join("; ")));
    }
    out.insert("semanticUnresolved", su_details);

    fn row_text_fields(row: &OVal) -> [(&'static str, &str); 4] {
        [
            ("title", get_str(row, "title")),
            ("canonicalRuleOrDefault", get_str(row, "canonicalRuleOrDefault")),
            ("runtimeExpectation", get_str(row, "runtimeExpectation")),
            (
                "publicDivergence.summary",
                row.get("publicDivergence").map(|p| get_str(p, "summary")).unwrap_or(""),
            ),
        ]
    }

    // referenceLimitations
    let mut rl = Vec::new();
    for row in rows {
        let bad: Vec<&str> = row_text_fields(row)
            .into_iter()
            .filter(|(_, t)| has_limitation_text(t))
            .map(|(p, _)| p)
            .collect();
        if !bad.is_empty() {
            rl.push(format!("rule {} [{}]", get_str(row, "ruleId"), bad.join(",")));
        }
    }
    for item in semantic_items {
        let mut fields = Vec::new();
        collect_text_fields(item, "", &mut fields, &ZERO_SCAN_ITEM_SKIP);
        let bad: Vec<String> = fields
            .into_iter()
            .filter(|(_, t)| has_limitation_text(t))
            .map(|(p, _)| p)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .take(6)
            .collect();
        if !bad.is_empty() {
            rl.push(format!("item {} [{}]", get_str(item, "id"), bad.join(",")));
        }
    }
    out.insert("referenceLimitations", rl);

    // dataGaps
    let mut dg = Vec::new();
    for row in rows {
        let rid = get_str(row, "ruleId");
        let combined = row_text_fields(row).iter().map(|(_, t)| *t).collect::<Vec<_>>().join(" ");
        if get_str(row, "status") == "data-handoff" {
            dg.push(format!("rule {rid} status=data-handoff"));
        } else if has_data_gap_clean(&combined) {
            dg.push(format!("rule {rid} data-gap wording"));
        }
    }
    for item in semantic_items {
        let id = get_str(item, "id");
        let mut fields = Vec::new();
        collect_text_fields(item, "", &mut fields, &ZERO_SCAN_ITEM_SKIP);
        if get_str(item, "status") == "data-handoff" {
            dg.push(format!("item {id} status=data-handoff"));
        } else if fields.iter().any(|(_, t)| has_data_gap_clean(t)) {
            dg.push(format!("item {id} data-gap wording"));
        }
        for comp in item.get("components").and_then(OVal::as_arr).unwrap_or(&[]) {
            if get_str(comp, "status") == "data-handoff" {
                dg.push(format!("item {id} component {} status=data-handoff", get_str(comp, "componentId")));
            }
        }
    }
    for d in s.divergences.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]) {
        let cls = get_str(d, "classification");
        if cls == "data_gap" || cls == "data_audit_pending" {
            dg.push(format!("divergence {} classification={cls}", get_str(d, "id")));
        }
    }
    out.insert("dataGaps", dg);

    // openUnresolvedDivergences
    let mut oud = Vec::new();
    for d in s.divergences.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]) {
        let cls = get_str(d, "classification");
        let id = get_str(d, "id");
        if UNRESOLVED_DIVERGENCE_CLASSIFICATIONS.contains(&cls) {
            oud.push(format!("divergence {id} classification={cls}"));
        } else {
            let txt = format!(
                "{} {}",
                get_str(d, "summary"),
                d.get("canonicalOutcome").map(OVal::js_to_string).unwrap_or_default()
            );
            if has_unresolved_divergence_marker(&txt) {
                oud.push(format!("divergence {id} carries unresolved/open wording"));
            }
        }
    }
    for dec in s.divergences.get("decisionRegister").and_then(OVal::as_arr).unwrap_or(&[]) {
        if has_unresolved_divergence_marker(get_str(dec, "status")) {
            oud.push(format!("decision {} carries unresolved/open wording", get_str(dec, "id")));
        }
    }
    out.insert("openUnresolvedDivergences", oud);

    // explicitCeiling & C4OutOfScope
    let mut ec = Vec::new();
    let mut oos = Vec::new();
    for row in rows {
        let rid = get_str(row, "ruleId");
        let txt = row_text_fields(row).iter().map(|(_, t)| *t).collect::<Vec<_>>().join(" ");
        let lbls = format!("{} {} {}", get_str(row, "targetClass"), get_str(row, "authorityLabel"), get_str(row, "status"));
        if has_explicit_ceiling_raw(&txt) || has_legacy_label_word(&lbls) {
            ec.push(format!("rule {rid}"));
        }
        if has_out_of_target_label(&txt) || has_out_of_target_label(&lbls) {
            oos.push(format!("rule {rid}"));
        }
    }
    for item in semantic_items {
        let id = get_str(item, "id");
        let mut fields = Vec::new();
        collect_text_fields(item, "", &mut fields, &ZERO_SCAN_ITEM_SKIP);
        let mut bad_ec = fields.iter().any(|(_, t)| has_explicit_ceiling_clean(t));
        let mut bad_oos = fields.iter().any(|(_, t)| has_out_of_scope_clean(t));
        for comp in item.get("components").and_then(OVal::as_arr).unwrap_or(&[]) {
            let lbls = format!("{} {} {}", get_str(comp, "targetClass"), get_str(comp, "authorityLabel"), get_str(comp, "status"));
            if has_legacy_label_word(&lbls) { bad_ec = true; }
            if has_out_of_target_label(&lbls) { bad_oos = true; }
        }
        let ilbls = format!("{} {} {}", get_str(item, "targetClass"), get_str(item, "authorityLabel"), get_str(item, "status"));
        if bad_ec || has_legacy_label_word(&ilbls) { ec.push(format!("item {id}")); }
        if bad_oos || has_out_of_target_label(&ilbls) { oos.push(format!("item {id}")); }
    }
    out.insert("explicitCeiling", ec);
    out.insert("C4OutOfScope", oos);

    // mediumConfidenceOpen
    let mut mco = Vec::new();
    for row in rows {
        let c = get_str(row, "evidenceConfidence");
        if !CONFIDENCES.contains(&c) {
            mco.push(format!("rule {} confidence={c}", get_str(row, "ruleId")));
        }
    }
    for item in semantic_items {
        let c = get_str(item, "evidenceConfidence");
        let id = get_str(item, "id");
        if !CONFIDENCES.contains(&c) {
            mco.push(format!("item {id} confidence={c}"));
        }
        for comp in item.get("components").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(cc) = comp.get("evidenceConfidence").and_then(OVal::as_str) {
                if !CONFIDENCES.contains(&cc) {
                    mco.push(format!("item {id} component {} confidence={cc}", get_str(comp, "componentId")));
                }
            }
        }
    }
    out.insert("mediumConfidenceOpen", mco);

    // referenceProofDebt
    let mut rpd = Vec::new();
    let mut covered: HashSet<&str> = HashSet::new();
    for o in decisions.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).unwrap_or(&[]) {
        if !o.is_obj() {
            rpd.push("invalid runtime-equivalence obligation entry".into());
            continue;
        }
        for rid in o.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(rs) = rid.as_str() { covered.insert(rs); }
        }
        let sc = get_str(o, "scope");
        if !RUNTIME_OBLIGATION_SCOPES.contains(&sc) {
            rpd.push(format!("obligation {} scope={sc} (reference proof-debt item)", get_str(o, "id")));
        }
    }
    for r in s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
        let rid = get_str(r, "id");
        if get_str(r, "refinementStatus") == "partial" && !covered.contains(rid) {
            rpd.push(format!("rule {rid} partial refinement not covered by a runtime-equivalence obligation"));
        }
    }
    for rid in decisions.get("referenceProofDebtRuleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
        rpd.push(format!("referenceProofDebtRuleIds contains {}", rid.js_to_string()));
    }
    out.insert("referenceProofDebt", rpd);

    // modelSyncDebt
    let mut msd = Vec::new();
    match decisions.get("modelSyncDebt") {
        Some(v) if v.as_f64().is_some() => {
            if v.as_i64() != Some(0) {
                msd.push(format!("decisions.modelSyncDebt={}", v.js_to_string()));
            }
        }
        Some(OVal::Arr(arr)) => {
            let open = arr.iter().filter(|e| get_str(e, "status") == "model-sync-debt").count();
            if open > 0 {
                msd.push(format!("model-sync-debt items: {open}"));
            } else {
                msd.push("modelSyncDebt must be numeric 0 (resolved MSD history belongs in notes/docs)".into());
            }
        }
        Some(_) => msd.push("modelSyncDebt must be numeric 0".into()),
        None => {}
    }
    out.insert("modelSyncDebt", msd);
    out
}

fn validate_runtime_obligations(obligations: Option<&OVal>, s: &Sources, errors: &mut Vec<String>, where_label: &str) {
    let Some(arr) = obligations.and_then(OVal::as_arr).filter(|a| !a.is_empty()) else {
        errors.push(format!("{where_label}: runtimeEquivalenceObligations must be a non-empty array"));
        return;
    };
    let rule_ids: HashSet<&str> = s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|r| get_str(r, "id")).collect();
    let mut ids: HashSet<&str> = HashSet::new();
    for ob in arr {
        let oid = ob.get("id").and_then(OVal::as_str).unwrap_or("?");
        let w = format!("{where_label}[{oid}]");
        if !ob.is_obj() {
            errors.push(format!("{w}: must be an object"));
            continue;
        }
        for f in ["id", "title", "group", "scope", "goal", "ruleIds", "obligation", "closure", "handoffIssues", "semanticItemIds"] {
            if !ob.has_key(f) {
                errors.push(format!("{w}: missing required field {f}"));
            }
        }
        if oid.trim().is_empty() || !ob.get("id").is_some_and(|v| v.as_str().is_some()) {
            errors.push(format!("{w}: id must be non-empty"));
        } else if !ids.insert(oid) {
            errors.push(format!("{w}: duplicate id"));
        }
        for f in ["title", "group", "obligation", "closure"] {
            if get_str(ob, f).trim().is_empty() {
                errors.push(format!("{w}: {f} must be non-empty"));
            }
        }
        let sc = get_str(ob, "scope");
        if !RUNTIME_OBLIGATION_SCOPES.contains(&sc) {
            errors.push(format!("{w}: scope must be runtime-equivalence; got {sc}"));
        }
        let goal = get_str(ob, "goal");
        if !contains_word_ci(goal, "goal v15") {
            errors.push(format!("{w}: goal must name Goal v15 one-pass clean-core runtime; got {goal}"));
        }
        for r in goal_wording_reasons(goal) {
            errors.push(format!("{w}.goal: {r}"));
        }
        match ob.get("ruleIds").and_then(OVal::as_arr) {
            Some(rids) if !rids.is_empty() => {
                for rv in rids {
                    let rs = rv.as_str().unwrap_or("");
                    if !rule_ids.contains(rs) {
                        errors.push(format!("{w}: unknown rule {rs}"));
                    }
                }
            }
            _ => errors.push(format!("{w}: ruleIds must be a non-empty array")),
        }
        for f in ["title", "obligation", "closure"] {
            if let Some(txt) = ob.get(f).and_then(OVal::as_str) {
                if has_target_open_marker(txt) {
                    errors.push(format!("{w}: {f} contains open/TBD target wording"));
                }
                for r in goal_wording_reasons(txt) {
                    errors.push(format!("{w}.{f}: {r}"));
                }
            }
        }
        match ob.get("handoffIssues").and_then(OVal::as_arr) {
            Some(hi) => {
                for u in hi {
                    if !u.as_str().is_some_and(is_issue_url) {
                        errors.push(format!("{w}: bad handoff issue {}", u.js_to_string()));
                    }
                }
            }
            None => errors.push(format!("{w}: handoffIssues must be an array")),
        }
        match ob.get("semanticItemIds").and_then(OVal::as_arr) {
            Some(si) => {
                for a in si {
                    if !a.as_str().is_some_and(is_semantic_id) {
                        errors.push(format!("{w}: unknown semantic item {}", a.js_to_string()));
                    }
                }
            }
            None => errors.push(format!("{w}: semanticItemIds must be an array")),
        }
    }
}

pub struct LcSummary {
    pub classification: HashMap<&'static str, i64>,
    pub total_rules: usize,
    pub unbridged_bridgeable_now: i64,
    pub unexplained_lean_gaps: i64,
    pub pure_lean_gap_rows: i64,
    pub rows_by_id: HashMap<String, String>,
    pub model_cov: Option<OVal>,
    pub bridge_cov: Option<OVal>,
    pub outside_rto: Vec<String>,
}

pub struct RtoCoverage {
    pub rto_groups: usize,
    pub rule_ids: HashSet<String>,
}

fn derive_rto_coverage(decisions: &OVal) -> RtoCoverage {
    let obs = decisions.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).unwrap_or(&[]);
    let mut ids = HashSet::new();
    for o in obs {
        for rid in o.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(s) = rid.as_str() {
                ids.insert(s.to_string());
            }
        }
    }
    RtoCoverage {
        rto_groups: obs.len(),
        rule_ids: ids,
    }
}

fn coverage_core(v: &OVal) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(n);
    }
    if v.is_obj() {
        for k in ["rules", "count", "covered", "bridged", "ruleIds", "rulesCovered"] {
            if let Some(x) = v.get(k) {
                if let Some(arr) = x.as_arr() {
                    return Some(arr.len() as i64);
                }
                if let Some(n) = x.as_i64() {
                    return Some(n);
                }
            }
        }
    }
    None
}

const BRIDGE_COVERAGE_MATRIX_ONLY_KEYS: [&str; 7] = [
    "bridgeClaimAccounting",
    "c4RefinementAuditsAdded",
    "refinementClaimAttachments",
    "refinementClaimAttachmentsBase",
    "uniqueClaimedRefinementTheorems",
    "uniqueClaimedRefinementTheoremsAdded",
    "uniqueClaimedRefinementTheoremsBase",
];

fn compare_coverage_object(
    got: &OVal,
    exp: &OVal,
    allowed_omitted: &[&str],
    where_label: &str,
    errors: &mut Vec<String>,
) {
    match (got.is_obj(), exp.is_obj()) {
        (true, true) => {
            let g_entries = got.as_obj().unwrap_or(&[]);
            let e_entries = exp.as_obj().unwrap_or(&[]);
            if g_entries.is_empty() && !e_entries.is_empty() {
                errors.push(format!("{where_label} must not be empty"));
                return;
            }
            for (k, ev) in e_entries {
                if let Some(gv) = got.get(k) {
                    if !oval_stable_equal(gv, ev) {
                        errors.push(format!("{where_label}.{k}={} disagrees with lean-completeness-matrix {}", format_js_json_compact(gv), format_js_json_compact(ev)));
                    }
                } else if !allowed_omitted.contains(&k.as_str()) {
                    errors.push(format!("{where_label}.{k} missing required key from lean-completeness-matrix"));
                }
            }
            for (k, _) in g_entries {
                if exp.get(k).is_none() {
                    errors.push(format!("{where_label}.{k} unexpected key not in lean-completeness-matrix"));
                }
            }
        }
        (false, false) => match (coverage_core(got), coverage_core(exp)) {
            (Some(g), Some(e)) if g == e => {}
            (Some(g), Some(e)) => errors.push(format!("{where_label}={g} disagrees with expected {e}")),
            _ => errors.push(format!("{where_label}={} disagrees with expected {}", format_js_json_compact(got), format_js_json_compact(exp))),
        },
        _ => errors.push(format!("{where_label} type mismatch vs lean-completeness-matrix: {} vs {}", format_js_json_compact(got), format_js_json_compact(exp))),
    }
}

fn summarize_lc_matrix(lc: &OVal, s: &Sources, decisions: &OVal, counts: &OVal, errors: &mut Vec<String>) -> Option<LcSummary> {
    let w = "lean-completeness-matrix.json";
    if !lc.is_obj() {
        errors.push(format!("{w}: root must be an object"));
        return None;
    }
    let Some(rows) = lc.get("rules").and_then(OVal::as_arr).or_else(|| lc.get("rows").and_then(OVal::as_arr)) else {
        errors.push(format!("{w}: rules/rows array missing"));
        return None;
    };
    let rule_by_id: HashMap<&str, &OVal> = s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|r| (get_str(r, "id"), r)).collect();
    let rto_group_ids: HashSet<&str> = decisions.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|o| get_str(o, "id")).collect();
    let mut cls_counts: HashMap<&'static str, i64> = LEAN_CLASSIFICATIONS.iter().map(|&k| (k, 0)).collect();
    let mut seen = HashSet::new();
    let mut rows_by_id = HashMap::new();
    let mut unbridged = 0i64;
    let mut unexplained = 0i64;
    let mut pure_gap_rows = 0i64;
    let mut p3_rows = 0i64;
    let mut fake_rows = 0i64;

    for row in rows {
        let rid = row.get("ruleId").or_else(|| row.get("id")).and_then(OVal::as_str).unwrap_or("");
        let rw = format!("{w}[{}]", if rid.is_empty() { "?" } else { rid });
        if !row.is_obj() {
            errors.push(format!("{rw}: row must be an object"));
            continue;
        }
        let Some(&rule) = rule_by_id.get(rid) else {
            errors.push(format!("{rw}: unknown/missing ruleId"));
            continue;
        };
        if !seen.insert(rid) {
            errors.push(format!("{rw}: duplicate ruleId"));
            continue;
        }
        rows_by_id.insert(
            rid.to_string(),
            row.get("referenceStatus")
                .or_else(|| row.get("status"))
                .and_then(OVal::as_str)
                .unwrap_or("")
                .to_string(),
        );
        let cls = row
            .get("classification")
            .or_else(|| row.get("completeness"))
            .or_else(|| row.get("leanCompletenessClass"))
            .or_else(|| row.get("leanCompleteness"))
            .and_then(OVal::as_str)
            .unwrap_or("");
        if let Some(slot) = cls_counts.get_mut(cls) {
            *slot += 1;
        } else {
            errors.push(format!("{rw}: invalid classification {cls}"));
        }
        let reason = row
            .get("reason")
            .or_else(|| row.get("rationale"))
            .or_else(|| row.get("explanation"))
            .or_else(|| row.get("why"))
            .or_else(|| row.get("notes"))
            .and_then(OVal::as_str)
            .unwrap_or("")
            .trim();
        if reason.is_empty() {
            errors.push(format!("{rw}: classification requires non-empty reason/rationale"));
        }
        let mut rto_list: Vec<&str> = Vec::new();
        for k in ["rtoId", "rtoGroupId"] {
            if let Some(v) = row.get(k).and_then(OVal::as_str) { rto_list.push(v); }
        }
        if let Some(v) = row.get("rto").and_then(|o| o.get("id")).and_then(OVal::as_str) { rto_list.push(v); }
        for v in row.get("rtoIds").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(vs) = v.as_str() { rto_list.push(vs); }
        }
        for &rt in &rto_list {
            if !is_rto_id(rt) || !rto_group_ids.contains(rt) {
                errors.push(format!("{rw}: invalid/unknown RTO citation {rt}"));
            }
        }
        if cls == "runtime-dependent-bridge" && rto_list.is_empty() {
            errors.push(format!("{rw}: runtime-dependent-bridge must cite an RTO group"));
        }
        if cls == "policy" {
            let pt = format!(
                "{reason} {} {} {} {}",
                get_str(row, "policyRationale"),
                get_str(row, "policyReference"),
                get_str(row, "policy"),
                get_str(row, "boundary")
            )
            .to_ascii_lowercase();
            if !["policy", "l2solo", "configurable", "extension", "non-c4", "product", "simulation"]
                .iter()
                .any(|k| pt.contains(k))
            {
                errors.push(format!("{rw}: policy classification must cite policy rationale"));
            }
        }
        let lean_layer = row
            .get("leanLayerStatus")
            .or_else(|| row.get("leanStatus"))
            .or_else(|| row.get("leanCoverageStatus"))
            .or_else(|| row.get("coverageStatus"))
            .and_then(OVal::as_str)
            .unwrap_or("");
        if matches!(lean_layer, "none" | "partial" | "unsupported") {
            if cls == "lean-model-complete" {
                errors.push(format!("{rw}: lean-model-complete contradicts {lean_layer} Lean-layer status"));
            }
            if reason.is_empty() { unexplained += 1; }
            if cls == "runtime-dependent-bridge" && rto_list.is_empty() { unexplained += 1; }
        }
        if cls == "bridgeable-now" {
            let row_ev = row.get("bridgedNow").and_then(OVal::as_bool) == Some(true)
                || row.get("bridgeNow").and_then(OVal::as_bool) == Some(true)
                || row.get("bridged").and_then(OVal::as_bool) == Some(true)
                || row.get("bridge").and_then(|b| b.get("existingBridge")).and_then(OVal::as_bool) == Some(true)
                || !get_str(row, "bridgeModule").trim().is_empty()
                || !get_str(row, "refinementModule").trim().is_empty()
                || matches!(get_str(row, "bridgeStatus"), "proven" | "runtime-equivalence")
                || matches!(get_str(row, "refinementStatus"), "proven" | "runtime-equivalence")
                || row.get("bridgeTheorems").and_then(OVal::as_arr).is_some_and(|a| !a.is_empty())
                || row.get("theorems").and_then(OVal::as_arr).is_some_and(|a| !a.is_empty());
            let reg_bridged = {
                let rs = get_str(rule, "refinementStatus");
                !rs.is_empty() && rs != "none"
            };
            if !row_ev && !reg_bridged {
                unbridged += 1;
                errors.push(format!("{rw}: bridgeable-now has no bridge evidence"));
            }
        }
        if row.get("pureLeanGap").and_then(OVal::as_bool) == Some(true) || row.get("leanGap").and_then(OVal::as_bool) == Some(true) { pure_gap_rows += 1; }
        if row.get("fakeBridge").and_then(OVal::as_bool) == Some(true) { fake_rows += 1; }
        if row.get("p3Closed").and_then(OVal::as_bool) == Some(true) { p3_rows += 1; }
    }
    for &id in rule_by_id.keys() {
        if !seen.contains(id) {
            errors.push(format!("{w}: missing rule {id}"));
        }
    }
    if rows.len() != rule_by_id.len() || seen.len() != rule_by_id.len() {
        errors.push(format!("{w}: expected {} unique classified rules, found {} rows / {} unique", rule_by_id.len(), rows.len(), seen.len()));
    }
    let explicit = lc
        .get("counts")
        .and_then(|c| {
            c.get("classification")
                .or_else(|| c.get("byClassification"))
                .or_else(|| if c.get("policy").and_then(OVal::as_f64).is_some() { Some(c) } else { None })
        })
        .or_else(|| lc.get("classification"))
        .or_else(|| lc.get("summary").and_then(|x| x.get("classification")));
    if let Some(exp) = explicit.filter(|v| v.is_obj()) {
        for &k in &LEAN_CLASSIFICATIONS {
            if let Some(ev) = exp.get(k) {
                if ev.as_i64() != Some(cls_counts[k]) {
                    errors.push(format!("{w}: declared classification.{k} disagrees with derived {}", cls_counts[k]));
                }
            }
        }
        for (k, v) in exp.as_obj().unwrap_or(&[]) {
            if v.as_f64().is_some() && !LEAN_CLASSIFICATIONS.contains(&k.as_str()) {
                errors.push(format!("{w}: unknown classification key {k}"));
            }
        }
    }
    let formal = counts.get("formal").unwrap_or(&OVal::Null);
    for k in ["c4SpecAudits", "c4RefinementAudits", "ruleTheoremClaims"] {
        if let Some(v) = lc.get(k).and_then(OVal::as_i64) {
            if v != get_i64(formal, k) {
                errors.push(format!("{w}: {k}={v} disagrees with computed {}", get_i64(formal, k)));
            }
        }
    }
    for k in ["c4RefinementModules", "refinementModules"] {
        if let Some(v) = lc.get(k).and_then(OVal::as_i64) {
            if v != get_i64(formal, "refinementModules") {
                errors.push(format!("{w}: {k}={v} disagrees with computed {}", get_i64(formal, "refinementModules")));
            }
        }
    }
    if let Some(fb) = lc.get("fakeBridges").or_else(|| lc.get("fakeBridgeAudit").and_then(|f| f.get("fakeBridges"))) {
        let n = fb.as_arr().map_or_else(|| fb.as_i64().unwrap_or(-1), |a| a.len() as i64);
        if n != 0 { errors.push(format!("{w}: fakeBridges must be 0")); }
    }
    if lc.get("fakeBridgeCount").is_some_and(|v| v.as_i64() != Some(0)) { errors.push(format!("{w}: fakeBridgeCount must be 0")); }
    if fake_rows > 0 { errors.push(format!("{w}: {fake_rows} row(s) marked fakeBridge=true")); }
    if lc.get("pureLeanGapsRemaining").is_some_and(|v| v.as_i64() != Some(0)) { errors.push(format!("{w}: pureLeanGapsRemaining must be 0")); }
    if lc.get("pureLeanGapCount").is_some_and(|v| v.as_i64() != Some(0)) { errors.push(format!("{w}: pureLeanGapCount must be 0")); }
    if let Some(mpc) = lc.get("modelProofCoverage").filter(|v| v.is_obj()) {
        for k in ["leanLayerGaps", "rulesWithLeanModelGap", "openLeanGaps"] {
            if mpc.get(k).is_some_and(|v| v.as_i64() != Some(0)) { errors.push(format!("{w}: modelProofCoverage.{k} must be 0")); }
        }
        if let Some(lls) = mpc.get("leanLayerStatuses").filter(|v| v.is_obj()) {
            for k in ["none", "partial", "unsupported"] {
                if lls.get(k).is_some_and(|v| v.as_i64() != Some(0)) { errors.push(format!("{w}: modelProofCoverage.leanLayerStatuses.{k} must be 0")); }
            }
        }
    }
    if pure_gap_rows > 0 { errors.push(format!("{w}: {pure_gap_rows} pureLeanGap row(s) remain")); }
    if let Some(p3) = lc.get("p3Closed").or_else(|| lc.get("p3Closures")).or_else(|| lc.get("p3ClosedCount")) {
        let n = p3.as_arr().map_or_else(|| p3.as_i64().unwrap_or(-1), |a| a.len() as i64);
        if n != 3 { errors.push(format!("{w}: p3Closed must be 3")); }
    } else if p3_rows != 3 {
        errors.push(format!("{w}: p3Closed count is not recorded (expected 3)"));
    }
    if let Some(st) = lc.get("status").and_then(OVal::as_str) {
        if st != "reference-perfect" && !LEAN_COMPLETENESS_STATUSES.contains(&st) {
            errors.push(format!("{w}: invalid status {st}"));
        }
    }
    for g in lc.get("pureLeanGaps").and_then(OVal::as_arr).unwrap_or(&[]) {
        if g.get("closed").and_then(OVal::as_bool) != Some(true) && get_str(g, "status") != "closed" {
            errors.push(format!("{w}: pureLeanGap {} is not closed", get_str(g, "id")));
        }
    }
    if let Some(rc) = lc.get("rtoCoverage").filter(|v| v.is_obj()) {
        let g = rc.get("rtoGroups").or_else(|| rc.get("groupCount"));
        if g.is_some_and(|v| v.as_u64() != Some(RTO_GROUP_COUNT as u64)) { errors.push(format!("{w}: rtoCoverage.rtoGroups must be 10")); }
        if rc.get("ruleIds").is_some_and(|v| v.as_u64() != Some(RTO_RULE_ID_COUNT as u64)) { errors.push(format!("{w}: rtoCoverage.ruleIds must be 273")); }
        if let Some(gids) = rc.get("groupIds").and_then(OVal::as_arr) {
            let mut got: Vec<&str> = gids.iter().filter_map(OVal::as_str).collect();
            got.sort();
            let mut exp: Vec<&str> = decisions.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|o| get_str(o, "id")).collect();
            exp.sort();
            if got != exp { errors.push(format!("{w}: rtoCoverage.groupIds disagree with decisions RTO groups")); }
        }
    }
    let outside_rto: Vec<String> = lc
        .get("runtimeObligationsOutsideRto")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(|o| {
            if o.is_obj() { o.get("ruleId").and_then(OVal::as_str).map(String::from) } else { o.as_str().map(String::from) }
        })
        .collect();
    Some(LcSummary {
        classification: cls_counts,
        total_rules: rows.len(),
        unbridged_bridgeable_now: unbridged,
        unexplained_lean_gaps: unexplained,
        pure_lean_gap_rows: pure_gap_rows,
        rows_by_id,
        model_cov: lc.get("modelProofCoverage").or_else(|| lc.get("modelCoverage")).or_else(|| lc.get("coverage").and_then(|c| c.get("modelProofCoverage"))).cloned(),
        bridge_cov: lc.get("bridgeCoverage").or_else(|| lc.get("coverage").and_then(|c| c.get("bridgeCoverage"))).cloned(),
        outside_rto,
    })
}

fn validate_handoff_pack(handoff: &OVal, s: &Sources, decisions: &OVal, rto_cov: &RtoCoverage, errors: &mut Vec<String>) {
    let w = "lean-to-rust-handoff.json";
    if !handoff.is_obj() {
        errors.push(format!("{w}: root must be an object"));
        return;
    }
    let rule_ids: HashSet<&str> = s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|r| get_str(r, "id")).collect();
    if handoff.get("schemaVersion").and_then(OVal::as_i64) != Some(1) { errors.push(format!("{w}: schemaVersion must be 1")); }
    if get_str(handoff, "schema") != "c4-lean-to-rust-handoff/v1" { errors.push(format!("{w}: schema must be c4-lean-to-rust-handoff/v1")); }
    if handoff.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) { errors.push(format!("{w}: readyForGoalV15 must be true")); }
    if handoff.get("readyForRuntime").is_some_and(|v| v.as_bool() != Some(true)) { errors.push(format!("{w}: readyForRuntime must be true when present")); }
    if handoff.get("publicSafe").is_some_and(|v| v.as_bool() != Some(true)) { errors.push(format!("{w}: publicSafe must be true when present")); }
    if handoff.get("readyForGoalV14").is_some_and(|v| v.as_bool() != Some(true)) { errors.push(format!("{w}: readyForGoalV14 must be true when present")); }
    if rto_cov.rto_groups != RTO_GROUP_COUNT { errors.push("decisions.runtimeEquivalenceObligations must contain 10 RTO groups".into()); }
    if rto_cov.rule_ids.len() != RTO_RULE_ID_COUNT { errors.push("decisions.runtimeEquivalenceObligations must cover 273 unique rule ids".into()); }
    let rto_groups = handoff.get("rtoGroups").and_then(OVal::as_arr).unwrap_or(&[]);
    if rto_groups.len() != RTO_GROUP_COUNT { errors.push(format!("{w}: rtoGroups must contain 10 RTO groups; got {}", rto_groups.len())); }
    let mut group_ids: HashSet<String> = HashSet::new();
    let mut group_rids: HashSet<String> = HashSet::new();
    for g in rto_groups {
        let gid = get_str(g, "id");
        let gw = format!("{w}.rtoGroups[{}]", if gid.is_empty() { "?" } else { gid });
        if !g.is_obj() { errors.push(format!("{gw}: must be an object")); continue; }
        if !is_rto_id(gid) { errors.push(format!("{gw}: invalid id")); }
        else if !group_ids.insert(gid.to_string()) { errors.push(format!("{gw}: duplicate group id")); }
        let Some(rids) = g.get("ruleIds").and_then(OVal::as_arr).filter(|a| !a.is_empty()) else {
            errors.push(format!("{gw}: ruleIds must be non-empty"));
            continue;
        };
        let mut uniq = HashSet::new();
        for rv in rids {
            let rs = rv.as_str().unwrap_or("");
            if !uniq.insert(rs) { errors.push(format!("{gw}: duplicate ruleIds")); }
            group_rids.insert(rs.to_string());
            if !rule_ids.contains(rs) { errors.push(format!("{gw}: unknown rule id {rs}")); }
        }
        if g.get("ruleCount").is_some_and(|v| v.as_u64() != Some(rids.len() as u64)) {
            errors.push(format!("{gw}: ruleCount drift"));
        }
        for f in ["title", "group", "scope", "obligation", "closure"] {
            if let Some(v) = g.get(f) {
                if v.as_str().is_none_or(|x| x.trim().is_empty()) {
                    errors.push(format!("{gw}: {f} must be non-empty when present"));
                }
            }
        }
        if let Some(gl) = g.get("goal") {
            if !contains_word_ci(&gl.js_to_string(), "goal v15") {
                errors.push(format!("{gw}: goal must name Goal v15 one-pass clean-core runtime"));
            }
        }
    }
    let exp_groups: HashSet<String> = decisions.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|o| get_str(o, "id").to_string()).collect();
    for id in &exp_groups { if !group_ids.contains(id) { errors.push(format!("{w}: missing RTO group {id}")); } }
    for id in &group_ids { if !exp_groups.contains(id) { errors.push(format!("{w}: extra RTO group {id}")); } }
    if group_rids.len() != RTO_RULE_ID_COUNT { errors.push(format!("{w}: rtoGroups ruleIds union must cover 273 unique ids; got {}", group_rids.len())); }
    for rid in &rto_cov.rule_ids { if !group_rids.contains(rid) { errors.push(format!("{w}: missing RTO rule id {rid}")); } }
    for rid in &group_rids { if !rto_cov.rule_ids.contains(rid) { errors.push(format!("{w}: extra RTO rule id {rid}")); } }
    if let Some(top) = handoff.get("ruleIds").and_then(OVal::as_arr) {
        let set: HashSet<String> = top.iter().filter_map(|v| v.as_str().map(String::from)).collect();
        if set.len() != top.len() { errors.push(format!("{w}: top-level ruleIds contains duplicates")); }
        if top.len() != RTO_RULE_ID_COUNT || set.len() != RTO_RULE_ID_COUNT { errors.push(format!("{w}: top-level ruleIds must be 273 unique ids")); }
        if set != rto_cov.rule_ids { errors.push(format!("{w}: top-level ruleIds set differs from decisions RTO union")); }
    } else {
        errors.push(format!("{w}: ruleIds must be an array"));
    }
    let rules = handoff.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    if rules.len() != RTO_RULE_ID_COUNT {
        errors.push(format!("{w}: rules must contain 273 entries; got {}", rules.len()));
    } else {
        let mut rset = HashSet::new();
        for rr in rules {
            let Some(rid) = rr.get("ruleId").and_then(OVal::as_str) else {
                errors.push(format!("{w}: rules entry missing ruleId"));
                continue;
            };
            if !rset.insert(rid.to_string()) { errors.push(format!("{w}: duplicate rules entry {rid}")); }
            if !rto_cov.rule_ids.contains(rid) { errors.push(format!("{w}: rules entry not in RTO set {rid}")); }
            if let Some(rt) = rr.get("rtoId") {
                if !rt.as_str().is_some_and(|x| group_ids.contains(x)) {
                    errors.push(format!("{w}: rules[{rid}] has invalid rtoId"));
                }
            }
        }
        if rset != rto_cov.rule_ids { errors.push(format!("{w}: rules ruleId set differs from decisions RTO union")); }
    }
    if let Some(c) = handoff.get("counts").filter(|v| v.is_obj()) {
        for (k, exp) in [("rtoGroups", RTO_GROUP_COUNT as u64), ("ruleIds", RTO_RULE_ID_COUNT as u64), ("uniqueRuleIds", RTO_RULE_ID_COUNT as u64)] {
            if c.get(k).is_some_and(|v| v.as_u64() != Some(exp)) {
                errors.push(format!("{w}: counts.{k} must be {exp}"));
            }
        }
    }
}

pub fn validate_decisions(decisions: &OVal, s: &Sources, errors: &mut Vec<String>) {
    if !decisions.is_obj() {
        errors.push("runtime-target-decisions.json: root must be an object".into());
        return;
    }
    let mut req: Vec<&str> = vec![
        "schemaVersion", "schema", "title", "goal", "status", "readyForRuntime",
        "readyForGoalV14", "readyForGoalV15", "leanCompleteness",
    ];
    req.extend(REFERENCE_PERFECT_ZERO_FIELDS);
    req.extend([
        "publicSafe", "date", "baseCommit", "branch", "schemaNotes", "targetClasses",
        "authorityLabels", "statusValues", "evidenceConfidenceValues", "baselineCounts",
        "closedIssues", "runtimeIssuePolicy", "runtimeEquivalenceObligations", "semanticItems",
        "ruleOverrides", "signOff", "notes",
    ]);
    for k in req {
        if !decisions.has_key(k) { errors.push(format!("runtime-target-decisions.json: missing root field {k}")); }
    }
    if get_str(decisions, "schema") != "c4-runtime-target-decisions/v1" {
        errors.push("runtime-target-decisions.json: schema must be c4-runtime-target-decisions/v1".into());
    }
    if get_str(decisions, "status") != SCHEMA_STATUS {
        errors.push(format!("runtime-target-decisions.json: status must be {SCHEMA_STATUS}"));
    }
    if decisions.get("readyForRuntime").and_then(OVal::as_bool) != Some(true) { errors.push("runtime-target-decisions.json: readyForRuntime must be true".into()); }
    if decisions.get("readyForGoalV14").and_then(OVal::as_bool) != Some(true) { errors.push("runtime-target-decisions.json: readyForGoalV14 must be true".into()); }
    if decisions.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) { errors.push("runtime-target-decisions.json: readyForGoalV15 must be true".into()); }
    for stale in ["readyForGoalV13", "readyForGoalV12"] {
        if decisions.has_key(stale) { errors.push(format!("runtime-target-decisions.json: {stale} is stale")); }
    }
    for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
        if decisions.get(f).and_then(OVal::as_f64) != Some(0.0) {
            errors.push(format!("runtime-target-decisions.json: {f} must be numeric 0"));
        }
    }
    if decisions.has_key("formalProofDebtPolicy") { errors.push("runtime-target-decisions.json: formalProofDebtPolicy is stale".into()); }
    if !names_v14_lean_and_v15_runtime(get_str(decisions, "goal")) { errors.push("runtime-target-decisions.json: goal must name Goal v14 Lean and Goal v15 one-pass clean-core runtime".into()); }
    if !names_v14_lean_and_v15_runtime(get_str(decisions, "title")) { errors.push("runtime-target-decisions.json: title must name Goal v14 Lean and Goal v15 one-pass clean-core runtime".into()); }
    let sn_joined = decisions.get("schemaNotes").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(OVal::js_to_string).collect::<Vec<_>>().join(" ");
    if !names_v14_lean_and_v15_runtime(&sn_joined) { errors.push("runtime-target-decisions.json: schemaNotes must name Goal v14 Lean and Goal v15 one-pass clean-core runtime".into()); }
    if !names_v14_lean_and_v15_runtime(get_str(decisions, "notes")) { errors.push("runtime-target-decisions.json: notes must name Goal v14 Lean and Goal v15 one-pass clean-core runtime".into()); }
    if !decisions.get("leanCompleteness").is_some_and(OVal::is_obj) { errors.push("runtime-target-decisions.json: leanCompleteness must be an object".into()); }
    if decisions.get("publicSafe").and_then(OVal::as_bool) != Some(true) { errors.push("runtime-target-decisions.json: publicSafe must be true".into()); }
    if !decisions.get("schemaNotes").and_then(OVal::as_arr).is_some_and(|a| !a.is_empty()) { errors.push("runtime-target-decisions.json: schemaNotes must be non-empty".into()); }
    for label in ["title", "goal", "notes"] {
        if let Some(t) = decisions.get(label).and_then(OVal::as_str) {
            for r in goal_wording_reasons(t) { errors.push(format!("runtime-target-decisions.json: {label} {r}")); }
        }
    }
    for (i, v) in decisions.get("schemaNotes").and_then(OVal::as_arr).unwrap_or(&[]).iter().enumerate() {
        if let Some(t) = v.as_str() {
            for r in goal_wording_reasons(t) { errors.push(format!("runtime-target-decisions.json: schemaNotes[{i}] {r}")); }
            if has_unresolved_text_marker(t) || contains_word_ci(t, "readyforgoalv13") || contains_word_ci(t, "formalproofdebt") {
                errors.push(format!("runtime-target-decisions.json: schemaNotes[{i}] contains forbidden wording"));
            }
        }
    }
    if let Some(t) = decisions.get("notes").and_then(OVal::as_str) {
        if has_unresolved_text_marker(t) || contains_word_ci(t, "readyforgoalv13") || contains_word_ci(t, "formalproofdebt") {
            errors.push("runtime-target-decisions.json: notes contains forbidden wording".into());
        }
    }
    for (key, allowed) in [
        ("targetClasses", &TARGET_CLASSES[..]),
        ("authorityLabels", &AUTHORITY_LABELS[..]),
        ("statusValues", &STATUSES[..]),
    ] {
        let Some(obj) = decisions.get(key).filter(|v| v.is_obj()) else {
            errors.push(format!("runtime-target-decisions.json: {key} must be an object"));
            continue;
        };
        for &v in allowed {
            if !obj.get(v).is_some_and(OVal::js_truthy) { errors.push(format!("runtime-target-decisions.json: {key} missing {v}")); }
        }
        for (k, _) in obj.as_obj().unwrap_or(&[]) {
            if !allowed.contains(&k.as_str()) { errors.push(format!("runtime-target-decisions.json: {key} contains unsupported key {k}")); }
        }
    }
    if let Some(obj) = decisions.get("evidenceConfidenceValues").filter(|v| v.is_obj()) {
        for &v in &CONFIDENCES {
            if !obj.get(v).is_some_and(OVal::js_truthy) { errors.push(format!("runtime-target-decisions.json: evidenceConfidenceValues missing {v}")); }
        }
        for (k, _) in obj.as_obj().unwrap_or(&[]) {
            if !KNOWN_CONFIDENCES.contains(&k.as_str()) { errors.push(format!("runtime-target-decisions.json: evidenceConfidenceValues unsupported key {k}")); }
        }
    } else {
        errors.push("runtime-target-decisions.json: evidenceConfidenceValues must be an object".into());
    }
    for k in ["resolved", "runtime-handoff"] {
        if let Some(txt) = decisions.get("statusValues").and_then(|sv| sv.get(k)).and_then(OVal::as_str) {
            for r in runtime_field_goal_reasons(txt, &format!("statusValues.{k}")) {
                errors.push(format!("runtime-target-decisions.json: {r}"));
            }
        }
    }
    if let Some(rr) = decisions.get("runtimeReadiness") {
        if !rr.is_obj() {
            errors.push("runtime-target-decisions.json: runtimeReadiness must be an object".into());
        } else {
            if get_str(rr, "status") != SCHEMA_STATUS { errors.push("runtimeReadiness.status invalid".into()); }
            if rr.get("readyForRuntime").and_then(OVal::as_bool) != Some(true) { errors.push("runtimeReadiness.readyForRuntime must be true".into()); }
            if rr.get("readyForGoalV14").and_then(OVal::as_bool) != Some(true) { errors.push("runtimeReadiness.readyForGoalV14 must be true".into()); }
            if rr.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) { errors.push("runtimeReadiness.readyForGoalV15 must be true".into()); }
            if !rr.get("leanCompleteness").is_some_and(OVal::is_obj) { errors.push("runtimeReadiness.leanCompleteness missing".into()); }
            for stale in ["readyForGoalV13", "readyForGoalV12"] {
                if rr.has_key(stale) { errors.push(format!("runtimeReadiness.{stale} is stale")); }
            }
            if rr.has_key("formalProofDebt") { errors.push("runtimeReadiness.formalProofDebt is stale".into()); }
            for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
                if rr.get(f).is_some_and(|v| v.as_f64() != Some(0.0)) { errors.push(format!("runtimeReadiness.{f} must be 0")); }
            }
        }
    }
    validate_runtime_obligations(decisions.get("runtimeEquivalenceObligations"), s, errors, "decisions.runtimeEquivalenceObligations");
    match decisions.get("closedIssues").and_then(OVal::as_arr) {
        Some(arr) if arr.iter().all(|v| v.as_i64().is_some_and(|n| n > 0)) => {}
        _ => errors.push("runtime-target-decisions.json: closedIssues must be positive integers".into()),
    }
    match decisions.get("runtimeIssuePolicy").filter(|v| v.is_obj()) {
        None => errors.push("runtime-target-decisions.json: runtimeIssuePolicy invalid".into()),
        Some(rip) => {
            if !rip.get("nonRuntimeIssues").is_some_and(OVal::is_arr)
                || rip.get("fallbackHandoffIssue").and_then(OVal::as_i64).is_none()
            {
                errors.push("runtime-target-decisions.json: runtimeIssuePolicy invalid".into());
            } else {
                for r in runtime_field_goal_reasons(get_str(rip, "note"), "runtimeIssuePolicy.note") {
                    errors.push(format!("runtime-target-decisions.json: {r}"));
                }
            }
        }
    }
    let rule_ids: HashSet<&str> = s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|r| get_str(r, "id")).collect();
    let sem_items = decisions.get("semanticItems").and_then(OVal::as_arr).unwrap_or(&[]);
    if sem_items.len() != 11 { errors.push("runtime-target-decisions.json: semanticItems must contain A1..A11 (11 items)".into()); }
    let mut seen_sem = HashSet::new();
    for item in sem_items {
        let id = get_str(item, "id");
        let w = format!("decisions.semanticItems[{}]", if id.is_empty() { "?" } else { id });
        if !item.is_obj() { errors.push(format!("{w}: must be an object")); continue; }
        if !is_semantic_id(id) { errors.push(format!("{w}: invalid id")); }
        if !seen_sem.insert(id) { errors.push(format!("{w}: duplicate id")); }
        for f in [
            "id", "title", "targetClass", "authorityLabel", "canonicalRuleOrDefault",
            "evidenceConfidence", "publicDivergence", "runtimeExpectation", "status",
            "handoffIssue", "openIssue", "handoffIssues", "openIssues", "ruleIds",
            "relatedRuleIds", "evidence", "publicSafeNote", "components",
        ] {
            if !item.has_key(f) { errors.push(format!("{w}: missing required field {f}")); }
        }
        if !TARGET_CLASSES.contains(&get_str(item, "targetClass")) { errors.push(format!("{w}: invalid targetClass")); }
        if !AUTHORITY_LABELS.contains(&get_str(item, "authorityLabel")) { errors.push(format!("{w}: invalid authorityLabel")); }
        let item_st = get_str(item, "status");
        if !STATUSES.contains(&item_st) { errors.push(format!("{w}: invalid status")); }
        if !CONFIDENCES.contains(&get_str(item, "evidenceConfidence")) { errors.push(format!("{w}: invalid evidenceConfidence")); }
        for f in ["title", "canonicalRuleOrDefault", "publicDivergence", "runtimeExpectation", "evidence", "publicSafeNote"] {
            if get_str(item, f).trim().is_empty() { errors.push(format!("{w}: {f} must be non-empty")); }
        }
        errors.extend(runtime_field_goal_reasons(get_str(item, "runtimeExpectation"), &format!("{w}.runtimeExpectation")));
        for f in ["handoffIssue", "openIssue"] {
            if let Some(v) = item.get(f) {
                if !matches!(v, OVal::Null) && !v.as_str().is_some_and(is_issue_url) {
                    errors.push(format!("{w}: {f} must be null or a public issue URL"));
                }
            }
        }
        for f in ["handoffIssues", "openIssues", "ruleIds", "relatedRuleIds"] {
            let Some(arr) = item.get(f).and_then(OVal::as_arr) else {
                errors.push(format!("{w}: {f} must be an array"));
                continue;
            };
            for v in arr {
                let sv = v.as_str().unwrap_or("");
                if f == "handoffIssues" || f == "openIssues" {
                    if !is_issue_url(sv) { errors.push(format!("{w}: bad issue URL in {f}: {sv}")); }
                } else if !rule_ids.contains(sv) {
                    errors.push(format!("{w}: unknown rule id in {f}: {sv}"));
                }
            }
        }
        if item_st == "runtime-handoff" && !item.get("handoffIssue").is_some_and(OVal::js_truthy) && !item.get("openIssue").is_some_and(OVal::js_truthy) {
            errors.push(format!("{w}: {item_st} requires handoffIssue or openIssue"));
        }
        let mut fields = Vec::new();
        collect_text_fields(item, "", &mut fields, &ZERO_SCAN_ITEM_SKIP);
        for (p, t) in fields {
            if has_unresolved_text_marker(&t) { errors.push(format!("{w}.{p} contains forbidden wording")); }
            for r in goal_wording_reasons(&t) { errors.push(format!("{w}.{p} {r}")); }
        }
        let comps = item.get("components").and_then(OVal::as_arr).unwrap_or(&[]);
        if comps.is_empty() { errors.push(format!("{w}: components must be non-empty")); }
        let mut seen_comps = HashSet::new();
        for comp in comps {
            let cid = get_str(comp, "componentId");
            let cw = format!("{w}.component[{cid}]");
            if !comp.is_obj() { errors.push(format!("{cw}: must be an object")); continue; }
            for f in ["componentId", "title", "targetClass", "authorityLabel", "status"] {
                if get_str(comp, f).trim().is_empty() { errors.push(format!("{cw}: missing/empty {f}")); }
            }
            if !seen_comps.insert(cid) { errors.push(format!("{cw}: duplicate componentId")); }
            if !TARGET_CLASSES.contains(&get_str(comp, "targetClass")) { errors.push(format!("{cw}: invalid targetClass")); }
            if !AUTHORITY_LABELS.contains(&get_str(comp, "authorityLabel")) { errors.push(format!("{cw}: invalid authorityLabel")); }
            let cst = get_str(comp, "status");
            if !STATUSES.contains(&cst) { errors.push(format!("{cw}: invalid status")); }
            if cst == "runtime-handoff"
                && !comp.get("handoffIssue").is_some_and(OVal::js_truthy)
                && !comp.get("openIssue").is_some_and(OVal::js_truthy)
                && !comp.get("issueRefs").and_then(OVal::as_arr).is_some_and(|a| !a.is_empty())
            {
                errors.push(format!("{cw}: {cst} requires handoffIssue, openIssue or issueRefs"));
            }
            if let Some(ec) = comp.get("evidenceConfidence").and_then(OVal::as_str) {
                if !CONFIDENCES.contains(&ec) { errors.push(format!("{cw}: invalid evidenceConfidence {ec}")); }
            }
            let rids_ok = comp.get("ruleIds").is_none_or(OVal::is_arr);
            let rrel_ok = comp.get("relatedRuleIds").is_none_or(OVal::is_arr);
            if !rids_ok || !rrel_ok {
                errors.push(format!("{cw}: ruleIds/relatedRuleIds must be arrays"));
            } else {
                let rids = comp.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]);
                let rrel = comp.get("relatedRuleIds").and_then(OVal::as_arr).unwrap_or(&[]);
                for v in rids { if !rule_ids.contains(v.as_str().unwrap_or("")) { errors.push(format!("{cw}: unknown rule id in ruleIds")); } }
                for v in rrel { if !rule_ids.contains(v.as_str().unwrap_or("")) { errors.push(format!("{cw}: unknown rule id in relatedRuleIds")); } }
                if rids.is_empty() && rrel.is_empty() && get_str(comp, "scopeReference").trim().is_empty() {
                    errors.push(format!("{cw}: must reference ruleIds, relatedRuleIds or scopeReference"));
                }
            }
            for f in ["canonicalRuleOrDefault", "runtimeExpectation", "publicDivergenceSummary"] {
                if let Some(v) = comp.get(f) {
                    let s_val = v.as_str().unwrap_or("");
                    if s_val.trim().is_empty() { errors.push(format!("{cw}: {f} must be non-empty when present")); }
                    else {
                        if has_unresolved_text_marker(s_val) { errors.push(format!("{cw}: {f} contains forbidden wording")); }
                        for r in goal_wording_reasons(s_val) { errors.push(format!("{cw}.{f}: {r}")); }
                    }
                }
            }
            if let Some(rt) = comp.get("runtimeExpectation").and_then(OVal::as_str) {
                errors.extend(runtime_field_goal_reasons(rt, &format!("{cw}.runtimeExpectation")));
            }
            for f in ["handoffIssue", "openIssue"] {
                if let Some(v) = comp.get(f) {
                    if !matches!(v, OVal::Null) && !v.as_str().is_some_and(is_issue_url) {
                        errors.push(format!("{cw}: {f} must be null or issue URL"));
                    }
                }
            }
            if let Some(irefs) = comp.get("issueRefs") {
                match irefs.as_arr() {
                    None => errors.push(format!("{cw}: issueRefs must be an array")),
                    Some(arr) => for v in arr {
                        if !v.as_str().is_some_and(is_issue_url) { errors.push(format!("{cw}: bad issue URL in issueRefs")); }
                    },
                }
            }
            if let Some(cro) = comp.get("canonicalRuleOverrides") {
                match cro.as_obj() {
                    None => errors.push(format!("{cw}: canonicalRuleOverrides must be an object")),
                    Some(entries) => for (crid, cv) in entries {
                        if !rule_ids.contains(crid.as_str()) { errors.push(format!("{cw}: canonicalRuleOverrides unknown rule {crid}")); }
                        let s_val = cv.as_str().unwrap_or("");
                        if s_val.trim().is_empty() { errors.push(format!("{cw}: canonicalRuleOverrides[{crid}] must be non-empty")); }
                        if has_unresolved_text_marker(s_val) { errors.push(format!("{cw}: canonicalRuleOverrides[{crid}] contains forbidden wording")); }
                        for r in goal_wording_reasons(s_val) { errors.push(format!("{cw}: canonicalRuleOverrides[{crid}] {r}")); }
                    },
                }
            }
            let comp_skip = [
                "componentId", "targetClass", "authorityLabel", "status", "evidenceConfidence",
                "handoffIssue", "openIssue", "issueRefs", "ruleIds", "relatedRuleIds",
                "classification", "signOffRef", "canonicalRuleOrDefault", "runtimeExpectation",
                "publicDivergenceSummary", "canonicalRuleOverrides",
            ];
            let mut cfields = Vec::new();
            collect_text_fields(comp, "", &mut cfields, &comp_skip);
            for (p, t) in cfields {
                if has_unresolved_text_marker(&t) { errors.push(format!("{cw}.{p} contains forbidden wording")); }
                for r in goal_wording_reasons(&t) { errors.push(format!("{cw}.{p} {r}")); }
            }
        }
    }
    for n in 1..=11 {
        let aid = format!("A{n}");
        if !seen_sem.contains(aid.as_str()) { errors.push(format!("runtime-target-decisions.json: missing semantic item {aid}")); }
    }
    const OVERRIDE_ALLOWED: [&str; 12] = [
        "reason", "targetClass", "authorityLabel", "status", "canonicalRuleOrDefault",
        "publicDivergenceSummary", "runtimeExpectation", "evidenceConfidence",
        "handoffIssue", "openIssue", "issueRefs", "semanticItemIds",
    ];
    match decisions.get("ruleOverrides").and_then(OVal::as_obj) {
        None => errors.push("runtime-target-decisions.json: ruleOverrides must be an object".into()),
        Some(entries) => for (rid, ov) in entries {
            let ow = format!("decisions.ruleOverrides[{rid}]");
            if !rule_ids.contains(rid.as_str()) { errors.push(format!("{ow}: unknown rule id")); }
            if !ov.is_obj() { errors.push(format!("{ow}: must be an object")); continue; }
            for (k, _) in ov.as_obj().unwrap_or(&[]) {
                if !OVERRIDE_ALLOWED.contains(&k.as_str()) { errors.push(format!("{ow}: unknown field {k}")); }
            }
            if get_str(ov, "reason").trim().is_empty() { errors.push(format!("{ow}: reason must be non-empty")); }
            if let Some(tc) = ov.get("targetClass").and_then(OVal::as_str) { if !TARGET_CLASSES.contains(&tc) { errors.push(format!("{ow}: invalid targetClass")); } }
            if let Some(au) = ov.get("authorityLabel").and_then(OVal::as_str) { if !AUTHORITY_LABELS.contains(&au) { errors.push(format!("{ow}: invalid authorityLabel")); } }
            if let Some(st) = ov.get("status").and_then(OVal::as_str) { if !STATUSES.contains(&st) { errors.push(format!("{ow}: invalid status {st}")); } }
            if let Some(ec) = ov.get("evidenceConfidence").and_then(OVal::as_str) { if !CONFIDENCES.contains(&ec) { errors.push(format!("{ow}: invalid evidenceConfidence {ec}")); } }
            for (k, v) in ov.as_obj().unwrap_or(&[]) {
                if k == "handoffIssue" || k == "openIssue" { continue; }
                if let Some(t) = v.as_str() {
                    if has_unresolved_text_marker(t) { errors.push(format!("{ow}: {k} contains forbidden wording")); }
                    for r in goal_wording_reasons(t) { errors.push(format!("{ow}: {k} {r}")); }
                }
            }
            for f in ["canonicalRuleOrDefault", "publicDivergenceSummary", "runtimeExpectation"] {
                if let Some(v) = ov.get(f) {
                    if v.as_str().is_none_or(|t| t.trim().is_empty()) { errors.push(format!("{ow}: {f} must be non-empty")); }
                }
            }
            if let Some(rt) = ov.get("runtimeExpectation").and_then(OVal::as_str) {
                if ov.get("status").and_then(OVal::as_str) == Some("runtime-handoff") {
                    errors.extend(runtime_field_goal_reasons(rt, &format!("{ow}.runtimeExpectation")));
                } else {
                    for r in goal_wording_reasons(rt) { errors.push(format!("{ow}.runtimeExpectation {r}")); }
                }
            }
            for f in ["handoffIssue", "openIssue"] {
                if let Some(v) = ov.get(f) {
                    if !matches!(v, OVal::Null) && !v.as_str().is_some_and(is_issue_url) {
                        errors.push(format!("{ow}: {f} must be null or issue URL"));
                    }
                }
            }
            if let Some(irefs) = ov.get("issueRefs") {
                match irefs.as_arr() {
                    None => errors.push(format!("{ow}: issueRefs must be an array")),
                    Some(arr) => for v in arr {
                        if !v.as_str().is_some_and(is_issue_url) { errors.push(format!("{ow}: bad issue URL")); }
                    },
                }
            }
            if let Some(sids) = ov.get("semanticItemIds") {
                match sids.as_arr() {
                    None => errors.push(format!("{ow}: semanticItemIds must be an array")),
                    Some(arr) => for v in arr {
                        if !v.as_str().is_some_and(is_semantic_id) { errors.push(format!("{ow}: unknown semantic item")); }
                    },
                }
            }
        },
    }
    match decisions.get("signOff").filter(|v| v.is_obj()) {
        None => errors.push("runtime-target-decisions.json: signOff missing".into()),
        Some(so) => {
            if so.get("required").and_then(OVal::as_bool) != Some(true) { errors.push("decisions.signOff.required must be true".into()); }
            if so.get("userSignOffRequired").and_then(OVal::as_bool) != Some(false) { errors.push("decisions.signOff.userSignOffRequired must be false".into()); }
            if so.get("userRequired").is_some_and(|v| v.as_bool() != Some(false)) { errors.push("decisions.signOff.userRequired must be false".into()); }
            if so.has_key("decidedBy") && !has_lead_word(get_str(so, "decidedBy")) {
                errors.push("decisions.signOff.decidedBy must name lead when present".into());
            }
            for (k, v) in so.as_obj().unwrap_or(&[]) {
                if k == "items" || k == "userSignOffRequired" || k == "required" { continue; }
                if let Some(t) = v.as_str() {
                    if has_user_signoff_requirement(t) { errors.push(format!("decisions.signOff.{k} contains user-required sign-off wording")); }
                }
            }
            let items = so.get("items").and_then(OVal::as_arr).unwrap_or(&[]);
            if items.is_empty() { errors.push("decisions.signOff.items must be non-empty".into()); }
            let mut so_ids = HashSet::new();
            for item in items {
                let id = get_str(item, "id");
                let iw = format!("decisions.signOff.items[{id}]");
                for f in ["id", "scope", "title", "decision", "status", "signedBy", "date", "rationale"] {
                    if !item.has_key(f) { errors.push(format!("{iw}: missing field {f}")); }
                }
                if get_str(item, "status") != "signed-off" { errors.push(format!("{iw}: must be signed-off")); }
                for f in ["title", "decision", "rationale"] {
                    if get_str(item, f).trim().is_empty() { errors.push(format!("{iw}: {f} must be non-empty")); }
                }
                if !has_lead_word(get_str(item, "signedBy")) { errors.push(format!("{iw}: signedBy must name lead")); }
                if get_str(item, "date").trim().is_empty() { errors.push(format!("{iw}: date required")); }
                if has_target_open_marker(get_str(item, "decision")) { errors.push(format!("{iw}: open/TBD wording")); }
                for f in ["title", "decision", "rationale", "scope"] {
                    if let Some(t) = item.get(f).and_then(OVal::as_str) {
                        for r in goal_wording_reasons(t) { errors.push(format!("{iw}.{f}: {r}")); }
                    }
                }
                let txt = format!("{} {} {} {}", get_str(item, "decision"), get_str(item, "rationale"), get_str(item, "scope"), get_str(item, "title"));
                if has_user_signoff_requirement(&txt) { errors.push(format!("{iw}: user-required sign-off wording")); }
                if !so_ids.insert(id) { errors.push(format!("{iw}: duplicate sign-off id")); }
            }
            for req_id in SIGN_OFF_IDS {
                if !so_ids.contains(req_id) { errors.push(format!("decisions.signOff.items missing {req_id}")); }
            }
        }
    }
}

pub fn validate_lc_inputs(lc_inputs: &LeanInputs, s: &Sources, decisions: &OVal, counts: Option<&OVal>, errors: &mut Vec<String>) -> (Option<LcSummary>, RtoCoverage) {
    let rto_cov = derive_rto_coverage(decisions);
    let mut lc_sum = None;
    if !lc_inputs.matrix.present {
        errors.push(format!("lean-completeness-matrix.json: missing required file {LEAN_COMPLETENESS_MATRIX}"));
    } else if let Some(e) = &lc_inputs.matrix.error {
        errors.push(format!("{LEAN_COMPLETENESS_MATRIX}: invalid JSON: {e}"));
    } else if let (Some(m), Some(c)) = (&lc_inputs.matrix.value, counts) {
        lc_sum = summarize_lc_matrix(m, s, decisions, c, errors);
    }
    if !lc_inputs.handoff.present {
        errors.push(format!("lean-to-rust-handoff.json: missing required file {HANDOFF_PACK}"));
    } else if let Some(e) = &lc_inputs.handoff.error {
        errors.push(format!("{HANDOFF_PACK}: invalid JSON: {e}"));
    } else if let Some(h) = &lc_inputs.handoff.value {
        validate_handoff_pack(h, s, decisions, &rto_cov, errors);
    }
    (lc_sum, rto_cov)
}

pub fn validate_lc_metadata(lc: Option<&OVal>, counts: &OVal, lc_sum: Option<&LcSummary>, rto_cov: &RtoCoverage, errors: &mut Vec<String>) {
    let w = "runtime-target-decisions.json: leanCompleteness";
    let Some(lc) = lc.filter(|v| v.is_obj()) else { errors.push(format!("{w} must be an object")); return; };
    for k in [
        "status", "matrix", "handoffPack", "totalRules", "leanModelComplete", "bridgeableNow",
        "bridgeableNowBridged", "unbridgedBridgeableNow", "runtimeDependentBridge", "policy",
        "classification", "modelProofCoverage", "bridgeCoverage", "bridgedRules", "bridgedProven",
        "bridgedRuntimeEquivalence", "refinedRules", "c4SpecAudits", "c4RefinementAudits",
        "refinementModules", "ruleTheoremClaims", "pureLeanGapsRemaining", "p3Closed",
        "fakeBridges", "rtoGroups", "rtoRuleIds", "rtoCoverage", "nonRtoResiduals", "readyForGoalV15",
    ] {
        if !lc.has_key(k) { errors.push(format!("{w}: missing field {k}")); }
    }
    if !LEAN_COMPLETENESS_STATUSES.contains(&get_str(lc, "status")) { errors.push(format!("{w}.status invalid")); }
    if get_str(lc, "matrix") != LEAN_COMPLETENESS_MATRIX { errors.push(format!("{w}.matrix wrong")); }
    if get_str(lc, "handoffPack") != HANDOFF_PACK { errors.push(format!("{w}.handoffPack wrong")); }
    let tot_rules = get_i64(counts, "rules");
    if lc.get("totalRules").and_then(OVal::as_i64) != Some(tot_rules) { errors.push(format!("{w}.totalRules mismatch")); }
    if lc.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) { errors.push(format!("{w}.readyForGoalV15 must be true")); }
    if let Some(cls) = lc.get("classification").filter(|v| v.is_obj()) {
        let mut sum: i128 = 0;
        for &k in &LEAN_CLASSIFICATIONS {
            let v = cls.get(k).and_then(OVal::as_i64).unwrap_or(-1);
            if v < 0 { errors.push(format!("{w}.classification.{k} invalid")); } else { sum += i128::from(v); }
            if let Some(ls) = lc_sum {
                if v != ls.classification[k] { errors.push(format!("{w}.classification.{k} disagrees with matrix")); }
            }
        }
        for (k, _) in cls.as_obj().unwrap_or(&[]) {
            if !LEAN_CLASSIFICATIONS.contains(&k.as_str()) {
                errors.push(format!("{w}.classification contains unsupported key {k}"));
            }
        }
        if sum != i128::from(tot_rules) { errors.push(format!("{w}.classification sum {sum} != {tot_rules}")); }
        for (f, k) in [
            ("leanModelComplete", "lean-model-complete"),
            ("bridgeableNow", "bridgeable-now"),
            ("runtimeDependentBridge", "runtime-dependent-bridge"),
            ("policy", "policy"),
        ] {
            if lc.get(f).and_then(OVal::as_i64) != cls.get(k).and_then(OVal::as_i64) {
                errors.push(format!("{w}.{f} disagrees with classification.{k}"));
            }
        }
    } else {
        errors.push(format!("{w}.classification must be an object"));
    }
    let bnb_opt = lc.get("bridgeableNowBridged").and_then(OVal::as_i64).filter(|&v| v >= 0);
    if bnb_opt.is_none() {
        errors.push(format!("{w}.bridgeableNowBridged must be a non-negative integer"));
    }
    if let (Some(bnb), Some(ubn), Some(bn)) = (
        bnb_opt,
        lc.get("unbridgedBridgeableNow").and_then(OVal::as_i64),
        lc.get("bridgeableNow").and_then(OVal::as_i64),
    ) {
        match bnb.checked_add(ubn) {
            Some(total) if total == bn => {}
            _ => errors.push(format!("{w}.bridgeableNowBridged + unbridgedBridgeableNow must equal bridgeableNow ({bn})")),
        }
    }
    if lc.get("unbridgedBridgeableNow").and_then(OVal::as_i64) != Some(0) { errors.push(format!("{w}.unbridgedBridgeableNow must be 0")); }
    if let Some(ls) = lc_sum {
        if ls.unbridged_bridgeable_now != 0 { errors.push(format!("{w}: unbridged bridgeable-now rules present")); }
    }
    let formal = counts.get("formal").unwrap_or(&OVal::Null);
    for (k, exp) in [
        ("bridgedRules", get_i64(counts, "bridgedRules")),
        ("bridgedProven", get_i64(counts, "bridgedProven")),
        ("bridgedRuntimeEquivalence", get_i64(formal, "bridgedRuntimeEquivalence")),
        ("refinedRules", get_i64(counts, "refinedRules")),
        ("c4SpecAudits", get_i64(formal, "c4SpecAudits")),
        ("c4RefinementAudits", get_i64(formal, "c4RefinementAudits")),
        ("refinementModules", get_i64(formal, "refinementModules")),
        ("ruleTheoremClaims", get_i64(formal, "ruleTheoremClaims")),
    ] {
        if lc.get(k).and_then(OVal::as_i64) != Some(exp) { errors.push(format!("{w}.{k} disagrees with computed {exp}")); }
    }
    if lc.get("pureLeanGapsRemaining").and_then(OVal::as_i64) != Some(0) { errors.push(format!("{w}.pureLeanGapsRemaining must be 0")); }
    if lc.get("p3Closed").and_then(OVal::as_i64) != Some(3) { errors.push(format!("{w}.p3Closed must be 3")); }
    if lc.get("fakeBridges").and_then(OVal::as_i64) != Some(0) { errors.push(format!("{w}.fakeBridges must be 0")); }
    if lc.get("rtoGroups").and_then(OVal::as_u64) != Some(RTO_GROUP_COUNT as u64) {
        errors.push(format!("{w}.rtoGroups must be {RTO_GROUP_COUNT}"));
    }
    if lc.get("rtoRuleIds").and_then(OVal::as_u64) != Some(RTO_RULE_ID_COUNT as u64) {
        errors.push(format!("{w}.rtoRuleIds must be {RTO_RULE_ID_COUNT}"));
    }
    match lc.get("rtoCoverage").filter(|v| v.is_obj()) {
        None => errors.push(format!("{w}.rtoCoverage must be an object")),
        Some(rc) => {
            if rc.get("rtoGroups").and_then(OVal::as_u64) != Some(RTO_GROUP_COUNT as u64)
                || rc.get("rtoGroups").and_then(OVal::as_u64) != Some(rto_cov.rto_groups as u64)
            {
                errors.push(format!("{w}.rtoCoverage.rtoGroups invalid"));
            }
            if rc.get("ruleIds").and_then(OVal::as_u64) != Some(RTO_RULE_ID_COUNT as u64)
                || rc.get("ruleIds").and_then(OVal::as_u64) != Some(rto_cov.rule_ids.len() as u64)
            {
                errors.push(format!("{w}.rtoCoverage.ruleIds invalid"));
            }
        }
    }
    match lc.get("nonRtoResiduals").and_then(OVal::as_arr) {
        None => errors.push(format!("{w}.nonRtoResiduals must be a non-empty array")),
        Some(nrr) => {
            if nrr.is_empty() { errors.push(format!("{w}.nonRtoResiduals must be a non-empty array")); }
            for x in nrr {
                if x.as_str().is_none_or(|s| s.trim().is_empty()) {
                    errors.push(format!("{w}.nonRtoResiduals entries must be non-empty strings"));
                }
            }
            if let Some(ls) = lc_sum {
                for rid in &ls.outside_rto {
                    if !nrr.iter().any(|x| x.as_str().is_some_and(|s| s == rid || s.starts_with(&format!("{rid}#")))) {
                        errors.push(format!("{w}.nonRtoResiduals missing {rid}"));
                    }
                }
            }
        }
    }
    for (field, exp_opt, allowed_omitted) in [
        ("modelProofCoverage", lc_sum.and_then(|x| x.model_cov.as_ref()), &[][..]),
        ("bridgeCoverage", lc_sum.and_then(|x| x.bridge_cov.as_ref()), &BRIDGE_COVERAGE_MATRIX_ONLY_KEYS[..]),
    ] {
        match lc.get(field).filter(|v| !matches!(v, OVal::Null)) {
            None => errors.push(format!("{w}.{field} is required")),
            Some(got) => match exp_opt {
                Some(exp) => compare_coverage_object(got, exp, allowed_omitted, &format!("{w}.{field}"), errors),
                None => {
                    if coverage_core(got).is_none() {
                        errors.push(format!("{w}.{field} must be a number or object with rules/count"));
                    }
                }
            },
        }
    }
}

pub fn validate_lc_gate(matrix: Option<&OVal>, decisions: &OVal, counts: &OVal, lc_inputs: &LeanInputs, lc_sum: Option<&LcSummary>, rto_cov: &RtoCoverage, errors: &mut Vec<String>) {
    let w = "readyForGoalV15 gate";
    if decisions.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) {
        errors.push(format!("{w}: decisions.readyForGoalV15 must be true"));
        return;
    }
    if !lc_inputs.matrix.present { errors.push(format!("{w}: {LEAN_COMPLETENESS_MATRIX} missing")); }
    if !lc_inputs.handoff.present { errors.push(format!("{w}: {HANDOFF_PACK} missing")); }
    if let Some(ls) = lc_sum {
        if ls.total_rules as i64 != get_i64(counts, "rules") { errors.push(format!("{w}: totalRules mismatch")); }
        if ls.unbridged_bridgeable_now != 0 { errors.push(format!("{w}: unbridged bridgeable-now remain")); }
        if ls.unexplained_lean_gaps != 0 { errors.push(format!("{w}: unexplained Lean gaps remain")); }
        if ls.pure_lean_gap_rows != 0 { errors.push(format!("{w}: pure Lean gaps remain")); }
    }
    if rto_cov.rto_groups != RTO_GROUP_COUNT || rto_cov.rule_ids.len() != RTO_RULE_ID_COUNT {
        errors.push(format!("{w}: expected 10 RTO groups / 273 rule ids"));
    }
    if let Some(handoff) = &lc_inputs.handoff.value {
        let mut covered: HashSet<String> = HashSet::new();
        for g in handoff.get("rtoGroups").and_then(OVal::as_arr).unwrap_or(&[]) {
            for rid in g.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
                if let Some(s) = rid.as_str() { covered.insert(s.to_string()); }
            }
        }
        let mut rh_set: HashSet<String> = HashSet::new();
        if let Some(m) = matrix {
            for r in m.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
                if get_str(r, "status") == "runtime-handoff" { rh_set.insert(get_str(r, "ruleId").to_string()); }
            }
        } else if let Some(ls) = lc_sum {
            for (rid, st) in &ls.rows_by_id {
                if st == "runtime-handoff" { rh_set.insert(rid.clone()); }
            }
        }
        let res_res = covered.iter().filter(|id| !rh_set.contains(*id)).count() as u64;
        if let Some(c) = handoff.get("counts").filter(|v| v.is_obj()) {
            if c.get("runtimeHandoff").is_some_and(|v| v.as_u64() != Some(rh_set.len() as u64)) {
                errors.push(format!("{w}: handoff counts.runtimeHandoff mismatch"));
            }
            if c.get("resolvedResidual").is_some_and(|v| v.as_u64() != Some(res_res)) {
                errors.push(format!("{w}: handoff counts.resolvedResidual mismatch"));
            }
        }
        for rid in &rh_set {
            if !covered.contains(rid) {
                errors.push(format!("{w}: runtime-handoff rule {rid} not covered by handoff pack"));
            }
        }
    }
}

pub fn build_matrix(s: &Sources, decisions: &OVal, counts: &OVal, errors: &mut Vec<String>) -> OVal {
    let ctx = make_ctx(s, decisions);
    let mut item_rule_index: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut add_ir = |item_id: &str, rid: &str| {
        item_rule_index.entry(rid.to_string()).or_default().insert(item_id.to_string());
    };
    let mut comp_assign: HashMap<String, &OVal> = HashMap::new();
    for item in decisions.get("semanticItems").and_then(OVal::as_arr).unwrap_or(&[]) {
        let iid = get_str(item, "id");
        for rid in item.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) { if let Some(rs) = rid.as_str() { add_ir(iid, rs); } }
        for rid in item.get("relatedRuleIds").and_then(OVal::as_arr).unwrap_or(&[]) { if let Some(rs) = rid.as_str() { add_ir(iid, rs); } }
        for comp in item.get("components").and_then(OVal::as_arr).unwrap_or(&[]) {
            for rid in comp.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
                let Some(rs) = rid.as_str() else { continue };
                add_ir(iid, rs);
                if ctx.rule_by_id.contains_key(rs) {
                    comp_assign.entry(rs.to_string()).or_insert(comp);
                }
            }
            for rid in comp.get("relatedRuleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
                if let Some(rs) = rid.as_str() { add_ir(iid, rs); }
            }
        }
    }
    for (rid, ov) in decisions.get("ruleOverrides").and_then(OVal::as_obj).unwrap_or(&[]) {
        for iid in ov.get("semanticItemIds").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(is) = iid.as_str() { add_ir(is, rid); }
        }
    }

    let mut ordered_rules: Vec<&OVal> = s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().collect();
    ordered_rules.sort_by(|a, b| {
        let da = DOMAIN_ORDER.iter().position(|d| *d == get_str(a, "domain")).unwrap_or(99);
        let db = DOMAIN_ORDER.iter().position(|d| *d == get_str(b, "domain")).unwrap_or(99);
        da.cmp(&db).then_with(|| get_str(a, "id").cmp(get_str(b, "id")))
    });

    let mut rows: Vec<OVal> = Vec::new();
    for rule in ordered_rules {
        let rid = get_str(rule, "id");
        let rp = ctx.rep_by_id.get(rid).copied().unwrap_or(&OVal::Null);
        let mp = ctx.map_by_id.get(rid).copied().unwrap_or(&OVal::Null);
        let dp = ctx.dep_by_id.get(rid).copied().unwrap_or(&OVal::Null);
        let comp = comp_assign.get(rid).copied();
        let ov = decisions.get("ruleOverrides").and_then(|ro| ro.get(rid));
        let use_str = |k: &str| ov.and_then(|o| o.get(k)).and_then(OVal::as_str).or_else(|| comp.and_then(|c| c.get(k)).and_then(OVal::as_str));

        let tc = use_str("targetClass").unwrap_or_else(|| derive_target_class(rule, &ctx)).to_string();
        let auth = use_str("authorityLabel").unwrap_or_else(|| authority_by_target(&tc)).to_string();
        let (open_iss, rt_open_iss) = collect_issues(rule, &ctx);
        let divs = ctx.div_by_rule.get(rid).map(Vec::as_slice).unwrap_or(&[]);
        let div_ids: Vec<String> = divs.iter().map(|d| get_str(d, "id").to_string()).collect();
        let div_classes = sorted_unique_strings(divs.iter().map(|d| get_str(d, "classification").to_string()));

        let status = if let Some(st) = use_str("status") {
            st.to_string()
        } else if tc == "L2Solo-policy" || tc == "configurable" {
            if !rt_open_iss.is_empty() { "runtime-handoff" } else { "resolved" }.to_string()
        } else if !rt_open_iss.is_empty()
            || (rule.get("issue").and_then(OVal::as_str).and_then(issue_num).is_some_and(|n| ctx.closed.contains(&n)) && residual_gap(rule))
            || get_str(rp, "status") == "fail"
        {
            "runtime-handoff".to_string()
        } else {
            "resolved".to_string()
        };

        let ov_hi = ov.and_then(|o| o.get("handoffIssue"));
        let comp_hi = comp.and_then(|c| c.get("handoffIssue"));
        let ov_oi = ov.and_then(|o| o.get("openIssue"));
        let comp_oi = comp.and_then(|c| c.get("openIssue"));
        let ov_ir = ov.and_then(|o| o.get("issueRefs"));
        let comp_ir = comp.and_then(|c| c.get("issueRefs"));

        let mut handoff_issue: Option<Option<String>> = ov_hi
            .or(comp_hi)
            .map(|v| v.as_str().map(String::from));
        let mut open_issue: Option<Option<String>> = ov_oi
            .or(comp_oi)
            .map(|v| v.as_str().map(String::from));
        let raw_refs = ov_ir.or(comp_ir);
        let fallback = if status == "runtime-handoff"
            && rt_open_iss.is_empty()
            && handoff_issue.is_none()
            && open_issue.is_none()
            && raw_refs.is_none()
        {
            Some(ctx.fallback_issue.clone())
        } else {
            None
        };
        let mut issue_refs: Vec<String> = match raw_refs.and_then(OVal::as_arr) {
            Some(arr) => arr.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            None => {
                let mut v = open_iss.clone();
                if let Some(fb) = &fallback { v.push(fb.clone()); }
                v
            }
        };
        issue_refs = sorted_unique_strings(issue_refs);
        if status == "runtime-handoff" {
            if let Some(fb) = &fallback {
                if !issue_refs.contains(fb) {
                    issue_refs.push(fb.clone());
                    issue_refs = sorted_unique_strings(issue_refs);
                }
            }
            if handoff_issue.is_none() {
                handoff_issue = Some(
                    open_issue
                        .as_ref()
                        .and_then(|x| x.clone())
                        .or_else(|| rt_open_iss.first().cloned())
                        .or_else(|| fallback.clone())
                        .or_else(|| open_iss.first().cloned()),
                );
            }
            if open_issue.is_none() {
                open_issue = Some(
                    handoff_issue
                        .as_ref()
                        .and_then(|x| x.clone())
                        .or_else(|| rt_open_iss.first().cloned())
                        .or_else(|| fallback.clone())
                        .or_else(|| open_iss.first().cloned()),
                );
            }
        }
        let hi_final = handoff_issue.flatten();
        let oi_final = open_issue.flatten();
        let mut all_refs = issue_refs;
        if let Some(h) = &hi_final { if !h.is_empty() { all_refs.push(h.clone()); } }
        if let Some(o) = &oi_final { if !o.is_empty() { all_refs.push(o.clone()); } }
        let final_refs = sorted_unique_strings(all_refs);

        let canonical = if let Some(s) = ov.and_then(|o| o.get("canonicalRuleOrDefault")).and_then(OVal::as_str) {
            s.to_string()
        } else if let Some(s) = comp.and_then(|c| c.get("canonicalRuleOverrides")).and_then(|co| co.get(rid)).and_then(OVal::as_str) {
            s.to_string()
        } else if let Some(s) = comp.and_then(|c| c.get("canonicalRuleOrDefault")).and_then(OVal::as_str) {
            s.to_string()
        } else {
            derive_canonical(rule)
        };
        let conf = use_str("evidenceConfidence").unwrap_or_else(|| default_confidence(&tc, get_str(rule, "gapStatus"), &div_classes)).to_string();
        let rt_exp = use_str("runtimeExpectation").map(String::from).unwrap_or_else(|| default_runtime_expectation(&status, rule, rid, &final_refs));
        let pd_status = default_pub_div_status(&tc, div_ids.len());
        let pd_summary = use_str("publicDivergenceSummary").map(String::from).unwrap_or_else(|| default_pub_div_summary(&tc, &auth, &div_ids, &div_classes, &final_refs));

        let ov_src = if ov.is_some() {
            "override".to_string()
        } else if let Some(c) = comp {
            format!("component:{}", get_str(c, "componentId"))
        } else {
            "default".to_string()
        };
        let sem_ids: Vec<OVal> = item_rule_index
            .get(rid)
            .map(|s| s.iter().map(OVal::str).collect())
            .unwrap_or_default();
        let formal_status = OVal::obj_from(vec![
            ("classification", rule.get("classification").cloned().unwrap_or(OVal::Null)),
            ("leanStatus", rule.get("leanStatus").cloned().unwrap_or(OVal::Null)),
            ("refinementStatus", rule.get("refinementStatus").cloned().unwrap_or(OVal::Null)),
            ("depthLevel", dp.get("currentLevel").cloned().unwrap_or(OVal::Null)),
            ("depthTarget", dp.get("targetLevel").cloned().unwrap_or(OVal::Null)),
            ("oracleVectors", rule.get("oracleVectors").cloned().unwrap_or(OVal::arr())),
            ("oracleVectorCount", mp.get("oracleVectors").cloned().unwrap_or(OVal::Int(0))),
            ("conformanceClass", mp.get("conformanceClass").cloned().unwrap_or(OVal::Null)),
            ("conformanceStatus", rp.get("status").cloned().unwrap_or(OVal::Null)),
            ("gapStatus", rule.get("gapStatus").cloned().unwrap_or(OVal::Null)),
            ("handoffPriority", mp.get("handoffPriority").cloned().unwrap_or(OVal::Null)),
        ]);
        let row = OVal::obj_from(vec![
            ("ruleId", OVal::str(rid)),
            ("domain", rule.get("domain").cloned().unwrap_or(OVal::Null)),
            ("title", rule.get("title").cloned().unwrap_or(OVal::Null)),
            ("targetClass", OVal::str(&tc)),
            ("authorityLabel", OVal::str(&auth)),
            ("canonicalRuleOrDefault", OVal::str(&canonical)),
            ("evidenceConfidence", OVal::str(&conf)),
            (
                "publicDivergence",
                OVal::obj_from(vec![
                    ("status", OVal::str(pd_status)),
                    ("count", OVal::UInt(div_ids.len() as u64)),
                    ("divergenceIds", OVal::Arr(div_ids.into_iter().map(OVal::str).collect())),
                    ("classifications", OVal::Arr(div_classes.into_iter().map(OVal::str).collect())),
                    ("summary", OVal::str(&pd_summary)),
                ]),
            ),
            ("formalStatus", formal_status),
            ("runtimeExpectation", OVal::str(&rt_exp)),
            ("handoffIssue", OVal::opt_string(hi_final)),
            ("openIssue", OVal::opt_string(oi_final)),
            ("issueRefs", OVal::Arr(final_refs.into_iter().map(OVal::str).collect())),
            ("status", OVal::str(&status)),
            ("semanticItemIds", OVal::Arr(sem_ids)),
            ("overrideSource", OVal::str(ov_src)),
        ]);
        if !TARGET_CLASSES.contains(&tc.as_str()) { errors.push(format!("row {rid}: invalid targetClass {tc}")); }
        if !AUTHORITY_LABELS.contains(&auth.as_str()) { errors.push(format!("row {rid}: invalid authorityLabel {auth}")); }
        if !STATUSES.contains(&status.as_str()) { errors.push(format!("row {rid}: invalid status {status}")); }
        if !CONFIDENCES.contains(&conf.as_str()) { errors.push(format!("row {rid}: invalid evidenceConfidence {conf}")); }
        if canonical.trim().is_empty() || has_unresolved_text_marker(&canonical) { errors.push(format!("row {rid}: bad canonicalRuleOrDefault")); }
        if rt_exp.trim().is_empty() || has_unresolved_text_marker(&rt_exp) { errors.push(format!("row {rid}: bad runtimeExpectation")); }
        if status == "runtime-handoff" { errors.extend(runtime_field_goal_reasons(&rt_exp, &format!("row {rid}: runtimeExpectation"))); }
        else { for r in goal_wording_reasons(&rt_exp) { errors.push(format!("row {rid}: runtimeExpectation {r}")); } }
        rows.push(row);
    }

    let row_by_rule: HashMap<&str, &OVal> = rows.iter().map(|r| (get_str(r, "ruleId"), r)).collect();
    let cov_dom_names: HashMap<&str, &str> = s.coverage.get("domains").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|d| (get_str(d, "id"), get_str(d, "name"))).collect();
    let domains: Vec<OVal> = DOMAIN_ORDER
        .iter()
        .map(|&id| {
            let list: Vec<&OVal> = rows.iter().filter(|r| get_str(r, "domain") == id).collect();
            OVal::obj_from(vec![
                ("id", OVal::str(id)),
                ("name", OVal::str(*cov_dom_names.get(id).unwrap_or(&id))),
                ("ruleCount", OVal::UInt(list.len() as u64)),
                ("byTargetClass", sorted_count_oval(list.iter().map(|r| get_str(r, "targetClass")))),
                ("byAuthorityLabel", sorted_count_oval(list.iter().map(|r| get_str(r, "authorityLabel")))),
                ("byStatus", sorted_count_oval(list.iter().map(|r| get_str(r, "status")))),
                ("ruleIds", OVal::Arr(list.iter().map(|r| OVal::str(get_str(r, "ruleId"))).collect())),
            ])
        })
        .collect();

    let semantic_items: Vec<OVal> = decisions
        .get("semanticItems")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|item| {
            let mut out = item.clone();
            let mut affected = BTreeSet::new();
            let mut applied = BTreeSet::new();
            for r in item.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) { if let Some(s) = r.as_str() { affected.insert(s.to_string()); } }
            for r in item.get("relatedRuleIds").and_then(OVal::as_arr).unwrap_or(&[]) { if let Some(s) = r.as_str() { affected.insert(s.to_string()); } }
            let comps = item.get("components").and_then(OVal::as_arr).unwrap_or(&[]);
            for c in comps {
                for r in c.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) { if let Some(s) = r.as_str() { affected.insert(s.to_string()); applied.insert(s.to_string()); } }
                for r in c.get("relatedRuleIds").and_then(OVal::as_arr).unwrap_or(&[]) { if let Some(s) = r.as_str() { affected.insert(s.to_string()); } }
            }
            out.set("componentCount", OVal::UInt(comps.len() as u64));
            out.set("appliedRuleIds", OVal::Arr(applied.into_iter().map(OVal::str).collect()));
            out.set("affectedRuleIds", OVal::Arr(affected.into_iter().map(OVal::str).collect()));
            out
        })
        .collect();

    let (su_rules, su_items) = compute_semantic_unresolved(&rows, &semantic_items);
    let su_count = su_rules.len() + su_items.len();
    if su_count != 0 {
        errors.push(format!("semanticUnresolved must be 0; computed {su_count}"));
    }
    let zero_info = collect_zero_info(&rows, &semantic_items, decisions, s);
    let mut zero_fields_obj = OVal::obj();
    for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
        let cnt = zero_info[f].len() as i64;
        zero_fields_obj.set(f, OVal::Int(cnt));
        if cnt != 0 {
            errors.push(format!(
                "reference-perfect zero field {f} must be 0; computed {cnt}: {}",
                zero_info[f].iter().take(4).cloned().collect::<Vec<_>>().join(" | ")
            ));
        }
        if decisions.get(f).and_then(OVal::as_i64) != Some(cnt) {
            errors.push(format!("runtime-target-decisions.json: {f} declares mismatch vs computed {cnt}"));
        }
    }

    let rtos = decisions.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).map(<[OVal]>::to_vec).unwrap_or_default();
    let bridged_ids = sorted_unique_strings(rows.iter().filter(|r| get_str(r.get("formalStatus").unwrap_or(&OVal::Null), "refinementStatus") != "none").map(|r| get_str(r, "ruleId").to_string()));
    let partial_ids = sorted_unique_strings(rows.iter().filter(|r| get_str(r.get("formalStatus").unwrap_or(&OVal::Null), "refinementStatus") == "partial").map(|r| get_str(r, "ruleId").to_string()));
    let refined_ids = sorted_unique_strings(rows.iter().filter(|r| get_str(r.get("formalStatus").unwrap_or(&OVal::Null), "classification") == "refined").map(|r| get_str(r, "ruleId").to_string()));
    let cov_ob_ids: HashSet<String> = rtos.iter().flat_map(|o| o.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(String::from))).collect();
    let formal_c = counts.get("formal").unwrap_or(&OVal::Null);
    let formal_audit = OVal::obj_from(vec![
        ("status", OVal::str("reference proof obligations 0; formal gates pass; runtime-equivalence obligations tracked separately for Goal v15 one-pass clean-core runtime")),
        (
            "counts",
            OVal::obj_from(vec![
                ("bridgedRules", counts.get("bridgedRules").cloned().unwrap_or(OVal::Int(0))),
                ("bridgedProven", counts.get("bridgedProven").cloned().unwrap_or(OVal::Int(0))),
                ("bridgedPartial", counts.get("bridgedPartial").cloned().unwrap_or(OVal::Int(0))),
                ("bridgedRuntimeEquivalence", formal_c.get("bridgedRuntimeEquivalence").cloned().unwrap_or(OVal::Int(0))),
                ("refinedRules", counts.get("refinedRules").cloned().unwrap_or(OVal::Int(0))),
                ("refinementStatus", counts.get("refinementStatus").cloned().unwrap_or(OVal::obj())),
                ("semanticBlockers", OVal::Int(0)),
                ("c4SpecAudits", formal_c.get("c4SpecAudits").cloned().unwrap_or(OVal::Null)),
                ("c4RefinementAudits", formal_c.get("c4RefinementAudits").cloned().unwrap_or(OVal::Null)),
                ("refinementModules", formal_c.get("refinementModules").cloned().unwrap_or(OVal::Int(0))),
                ("ruleTheoremClaims", formal_c.get("ruleTheoremClaims").cloned().unwrap_or(OVal::Int(0))),
            ]),
        ),
        ("bridgedRuleIds", OVal::Arr(bridged_ids.into_iter().map(OVal::str).collect())),
        ("refinedRuleIds", OVal::Arr(refined_ids.into_iter().map(OVal::str).collect())),
        ("partialRefinementRuleIds", OVal::Arr(partial_ids.into_iter().map(OVal::str).collect())),
        (
            "gates",
            OVal::obj_from(vec![
                ("zeroWarnings", OVal::Bool(true)),
                ("standardAxiomsOnly", OVal::Bool(true)),
                ("noSorryAdmit", OVal::Bool(true)),
                ("c4SpecAudits", formal_c.get("c4SpecAudits").cloned().unwrap_or(OVal::Null)),
                ("c4RefinementAudits", formal_c.get("c4RefinementAudits").cloned().unwrap_or(OVal::Null)),
                ("refinementModules", formal_c.get("refinementModules").cloned().unwrap_or(OVal::Int(0))),
                ("ruleTheoremClaims", formal_c.get("ruleTheoremClaims").cloned().unwrap_or(OVal::Int(0))),
            ]),
        ),
        ("semanticBlockers", OVal::arr()),
        (
            "fakeBridgeAudit",
            OVal::obj_from(vec![
                ("fakeBridges", OVal::Int(0)),
                ("partialToProvenDrift", OVal::Int(0)),
                ("note", OVal::str(format!("All {} refinement theorems are audited with standard axioms only; partial refinement rules are listed in runtimeEquivalenceObligations for Goal v15 one-pass clean-core runtime; no fake bridge.", get_i64(formal_c, "c4RefinementAudits")))),
            ]),
        ),
        ("runtimeEquivalenceObligationCount", OVal::UInt(rtos.len() as u64)),
        ("runtimeEquivalenceObligationRuleCount", OVal::UInt(cov_ob_ids.len() as u64)),
        ("note", OVal::str("Reference proof obligations are closed; formal gates remain as audit evidence. Proving the Goal v15 one-pass clean-core runtime refines the reference model is a Goal v15 runtime-equivalence obligation, not a reference limitation.")),
    ]);

    let xw_obj = s.crosswalk.get("rules").and_then(OVal::as_obj).unwrap_or(&[]);
    let mut mismatch_rules = Vec::new();
    let mut mm_vec_sum = 0i64;
    let mut mm_issue_map: BTreeMap<i64, (String, Vec<String>, i64)> = BTreeMap::new();
    for d in s.report.get("mismatchAnalysis").and_then(|m| m.get("documented")).and_then(OVal::as_arr).unwrap_or(&[]) {
        let rid = get_str(d, "ruleId");
        let row = row_by_rule.get(rid).copied();
        let xw = xw_obj.iter().find(|(k, _)| k == rid).map(|(_, v)| v);
        let rr = ctx.rep_by_id.get(rid).copied().unwrap_or(&OVal::Null);
        let mc = get_i64(d, "vectors");
        mm_vec_sum += mc;
        let hi = d.get("trackingIssue").and_then(OVal::as_str)
            .or_else(|| d.get("issue").and_then(OVal::as_str))
            .or_else(|| xw.and_then(|x| x.get("issue")).and_then(OVal::as_str))
            .or_else(|| row.and_then(|r| r.get("handoffIssue").or_else(|| r.get("openIssue")).and_then(OVal::as_str)));
        if let Some(h) = hi {
            if let Some(num) = issue_num(h) {
                let entry = mm_issue_map.entry(num).or_insert_with(|| (h.to_string(), Vec::new(), 0));
                entry.1.push(rid.to_string());
                entry.2 += mc;
            }
        }
        let fs_r = row.and_then(|r| r.get("formalStatus"));
        mismatch_rules.push(OVal::obj_from(vec![
            ("ruleId", OVal::str(rid)),
            ("domain", OVal::str(row.map(|r| get_str(r, "domain")).unwrap_or_else(|| ctx.rule_by_id.get(rid).map(|r| get_str(r, "domain")).unwrap_or("")))),
            ("mismatchCount", OVal::Int(mc)),
            ("vectorNames", d.get("vectorIds").cloned().unwrap_or_else(OVal::arr)),
            ("divergenceRefs", d.get("matchingDivergenceIds").cloned().unwrap_or_else(OVal::arr)),
            ("handoffIssue", OVal::opt_str(hi)),
            ("runtimeExpectation", OVal::str(row.map(|r| get_str(r, "runtimeExpectation")).unwrap_or(""))),
            ("crosswalkVerdict", OVal::opt_str(xw.map(|x| get_str(x, "verdict")))),
            ("crosswalkRuntimeLag", OVal::Bool(xw.is_some_and(|x| get_str(x, "verdict") == "explained" && x.get("issue").is_some_and(OVal::js_truthy)))),
            ("divergenceClassifications", OVal::Arr(sorted_unique_strings(d.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|x| get_str(x, "classification").to_string())).into_iter().map(OVal::str).collect())),
            ("modelCorrectionDecisionIds", d.get("modelCorrection").and_then(|m| m.get("decisionIds")).cloned().unwrap_or_else(OVal::arr)),
            ("status", rr.get("status").cloned().unwrap_or(OVal::Null)),
            ("leanStatus", fs_r.and_then(|f| f.get("leanStatus")).cloned().unwrap_or(OVal::Null)),
            ("refinementStatus", fs_r.and_then(|f| f.get("refinementStatus")).cloned().unwrap_or(OVal::Null)),
            ("oracleVectorsTotal", rr.get("oracleVectors").and_then(|o| o.get("total")).cloned().unwrap_or(OVal::Null)),
            ("adapter", rr.get("adapter").cloned().unwrap_or(OVal::Null)),
        ]));
    }
    let mm_groups: Vec<OVal> = mm_issue_map
        .into_values()
        .map(|(issue, mut rs, cnt)| {
            rs.sort();
            OVal::obj_from(vec![
                ("issue", OVal::str(issue)),
                ("rules", OVal::Arr(rs.into_iter().map(OVal::str).collect())),
                ("mismatchVectorCount", OVal::Int(cnt)),
            ])
        })
        .collect();
    let exp_lag = sorted_unique_strings(xw_obj.iter().filter(|(_, v)| get_str(v, "verdict") == "explained" && v.get("issue").is_some_and(OVal::js_truthy)).map(|(k, _)| k.clone()));
    let exp_non_lag = sorted_unique_strings(xw_obj.iter().filter(|(_, v)| get_str(v, "verdict") == "explained" && !v.get("issue").is_some_and(OVal::js_truthy)).map(|(k, _)| k.clone()));
    let unsup_rules = sorted_unique_strings(xw_obj.iter().filter(|(_, v)| get_str(v, "verdict") == "unsupported").map(|(k, _)| k.clone()));
    let rh_ids = sorted_unique_strings(rows.iter().filter(|r| get_str(r, "status") == "runtime-handoff").map(|r| get_str(r, "ruleId").to_string()));
    let all_hi = sorted_unique_strings(rows.iter().flat_map(|r| {
        let mut v = Vec::new();
        if let Some(s) = r.get("handoffIssue").and_then(OVal::as_str) { v.push(s.to_string()); }
        if let Some(s) = r.get("openIssue").and_then(OVal::as_str) { v.push(s.to_string()); }
        for ir in r.get("issueRefs").and_then(OVal::as_arr).unwrap_or(&[]) { if let Some(s) = ir.as_str() { v.push(s.to_string()); } }
        v
    }));
    let ne_rows: Vec<&OVal> = s.report.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter(|r| get_str(r, "status") == "not-executed").collect();
    let mut bl_sorted: Vec<String> = s.blocking.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(String::from)).collect();
    bl_sorted.sort();
    let mm_c = counts.get("mismatch").unwrap_or(&OVal::Null);
    let xw_c = counts.get("crosswalk").unwrap_or(&OVal::Null);
    let bl_c = counts.get("blocking").unwrap_or(&OVal::Null);
    let et_c = counts.get("existingTests").unwrap_or(&OVal::Null);
    let eo_c = counts.get("existingOracle").unwrap_or(&OVal::Null);
    let rep_un = s.report.get("summary").and_then(|x| x.get("unsupported")).unwrap_or(&OVal::Null);
    let pass_rids = sorted_unique_strings(s.report.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter(|r| get_str(r, "status") == "pass").map(|r| get_str(r, "ruleId").to_string()));
    let mm_rids = sorted_unique_strings(mismatch_rules.iter().map(|m| get_str(m, "ruleId").to_string()));

    let runtime_only = OVal::obj_from(vec![
        ("status", OVal::str("runtime-only parity lag; separate from Goal v15 one-pass clean-core runtime-equivalence obligations and the final reference target")),
        (
            "sources",
            OVal::obj_from(vec![
                ("mismatch", OVal::str("verification/c4/conformance/conformance-report.json mismatchAnalysis + rules[].divergenceAssessment; verification/c4/conformance/adapter-results.json")),
                ("note", OVal::str("verification/c4/conformance/vector-mismatches.json is absent in this tree; mismatch data is derived from conformance-report.json. No Rust runtime/data/live change is claimed in Goal v14 Lean completeness or the Goal v15 runtime handoff.")),
            ]),
        ),
        (
            "counts",
            OVal::obj_from(vec![
                (
                    "mismatch",
                    OVal::obj_from(vec![
                        ("rules", mm_c.get("rules").cloned().unwrap_or(OVal::Int(0))),
                        ("vectors", mm_c.get("vectors").cloned().unwrap_or(OVal::Int(0))),
                        ("newFindingRules", mm_c.get("newFindingRules").cloned().unwrap_or(OVal::Int(0))),
                        ("newFindingVectors", mm_c.get("newFindingVectors").cloned().unwrap_or(OVal::Int(0))),
                    ]),
                ),
                ("conformanceStatus", counts.get("conformanceStatus").cloned().unwrap_or_else(OVal::obj)),
                ("conformance", counts.get("conformance").cloned().unwrap_or_else(OVal::obj)),
                ("adapter", counts.get("adapter").cloned().unwrap_or_else(OVal::obj)),
                (
                    "crosswalk",
                    OVal::obj_from(vec![
                        ("entries", xw_c.get("entries").cloned().unwrap_or(OVal::Int(0))),
                        ("explained", xw_c.get("explained").cloned().unwrap_or(OVal::Int(0))),
                        ("explainedRuntimeLag", xw_c.get("explainedRuntimeLag").cloned().unwrap_or(OVal::Int(0))),
                        ("unsupported", xw_c.get("unsupported").cloned().unwrap_or(OVal::Int(0))),
                    ]),
                ),
                ("blocking", bl_c.get("rules").cloned().unwrap_or(OVal::Int(0))),
                (
                    "existingTests",
                    OVal::obj_from(vec![
                        ("tests", et_c.get("tests").cloned().unwrap_or(OVal::Int(0))),
                        ("pass", et_c.get("pass").cloned().unwrap_or(OVal::Int(0))),
                        ("fail", et_c.get("fail").cloned().unwrap_or(OVal::Int(0))),
                        ("complete", et_c.get("complete").cloned().unwrap_or(OVal::Bool(false))),
                    ]),
                ),
                ("existingOracle", eo_c.clone()),
                ("classes", counts.get("conformanceClass").cloned().unwrap_or_else(OVal::obj)),
                ("handoffPriority", counts.get("handoffPriority").cloned().unwrap_or_else(OVal::obj)),
                ("mismatchRuleCount", OVal::UInt(mismatch_rules.len() as u64)),
                ("mismatchVectorCount", OVal::Int(mm_vec_sum)),
                ("runtimeHandoffRules", OVal::UInt(rh_ids.len() as u64)),
            ]),
        ),
        ("mismatchRules", OVal::Arr(mismatch_rules)),
        (
            "crosswalk",
            OVal::obj_from(vec![
                ("entryCount", OVal::UInt(xw_obj.len() as u64)),
                ("explainedCount", xw_c.get("explained").cloned().unwrap_or(OVal::Int(0))),
                ("explainedRuntimeLagCount", xw_c.get("explainedRuntimeLag").cloned().unwrap_or(OVal::Int(0))),
                ("explainedNonLagCount", OVal::UInt(exp_non_lag.len() as u64)),
                ("unsupportedCount", xw_c.get("unsupported").cloned().unwrap_or(OVal::Int(0))),
                ("unappliedCount", xw_c.get("unapplied").cloned().unwrap_or(OVal::Int(0))),
                ("explainedLagRules", OVal::Arr(exp_lag.into_iter().map(OVal::str).collect())),
                ("explainedNonLagRules", OVal::Arr(exp_non_lag.into_iter().map(OVal::str).collect())),
                ("unsupportedRules", OVal::Arr(unsup_rules.into_iter().map(OVal::str).collect())),
                ("runtimeLagDefinition", OVal::str("verdict === explained && truthy public issue (same derivation as check-reference-status.mjs)")),
            ]),
        ),
        (
            "statusBuckets",
            OVal::obj_from(vec![
                ("byStatus", counts.get("conformanceStatus").cloned().unwrap_or_else(OVal::obj)),
                ("failRuleIds", counts.get("failRuleIds").cloned().unwrap_or_else(OVal::arr)),
                ("mismatchRuleIds", OVal::Arr(mm_rids.into_iter().map(OVal::str).collect())),
                ("passRuleIds", OVal::Arr(pass_rids.into_iter().map(OVal::str).collect())),
            ]),
        ),
        (
            "unsupported",
            OVal::obj_from(vec![
                ("vectors", rep_un.get("vectors").cloned().unwrap_or(OVal::Int(0))),
                ("rules", rep_un.get("rules").cloned().unwrap_or(OVal::Int(0))),
                ("allUnsupportedRules", rep_un.get("allUnsupportedRules").cloned().unwrap_or(OVal::Int(0))),
                ("allUnsupportedVectors", rep_un.get("allUnsupportedVectors").cloned().unwrap_or(OVal::Int(0))),
            ]),
        ),
        (
            "notExecuted",
            OVal::obj_from(vec![
                ("count", counts.get("conformance").and_then(|c| c.get("notExecuted")).cloned().unwrap_or(OVal::Int(0))),
                ("byClass", sorted_count_oval(ne_rows.iter().map(|r| get_str(r, "conformanceClass")))),
                ("byHandoffPriority", sorted_count_oval(ne_rows.iter().map(|r| get_str(r, "handoffPriority")))),
            ]),
        ),
        (
            "blocking",
            OVal::obj_from(vec![
                ("configured", OVal::Bool(true)),
                ("rules", bl_c.get("rules").cloned().unwrap_or(OVal::Int(0))),
                ("status", bl_c.get("status").cloned().unwrap_or(OVal::Null)),
                ("violations", bl_c.get("violations").cloned().unwrap_or(OVal::Int(0))),
                ("existingTestsPass", bl_c.get("existingTestsPass").cloned().unwrap_or(OVal::Bool(false))),
                ("ruleIds", OVal::Arr(bl_sorted.into_iter().map(OVal::str).collect())),
            ]),
        ),
        ("existingTests", et_c.clone()),
        ("runtimeOnlyHandoffIssues", OVal::Arr(mm_groups)),
        ("allRuntimeHandoffIssues", OVal::Arr(all_hi.into_iter().map(OVal::str).collect())),
        ("runtimeHandoffRuleCount", OVal::UInt(rh_ids.len() as u64)),
        ("runtimeHandoffRuleIds", OVal::Arr(rh_ids.into_iter().map(OVal::str).collect())),
        ("zeroNewFindingStatement", OVal::str(format!("0 new-finding: all {} mismatch rules / {} mismatch vectors are documented divergence or runtime parity lag; no new semantic target is introduced in the Goal v14 Lean-complete reference-perfect baseline (target-vector mismatches such as magic.resist_outcome remain explained by the crosswalk as frozen adapter/runtime lag).", get_i64(mm_c, "rules"), get_i64(mm_c, "vectors")))),
        ("runtimeEquivalenceObligationsSeparate", OVal::Bool(true)),
    ]);

    let by_auth = sorted_count_oval(rows.iter().map(|r| get_str(r, "authorityLabel")));
    let by_tc = sorted_count_oval(rows.iter().map(|r| get_str(r, "targetClass")));
    let internal_rids = sorted_unique_strings(rows.iter().filter(|r| get_str(r, "authorityLabel") == "C4-internal-canonical").map(|r| get_str(r, "ruleId").to_string()));
    let unlab_rids = sorted_unique_strings(rows.iter().filter(|r| !AUTHORITY_LABELS.contains(&get_str(r, "authorityLabel"))).map(|r| get_str(r, "ruleId").to_string()));
    let unlab_sids = sorted_unique_strings(semantic_items.iter().filter(|i| !AUTHORITY_LABELS.contains(&get_str(i, "authorityLabel"))).map(|i| get_str(i, "id").to_string()));
    let authority_ledger = OVal::obj_from(vec![
        (
            "definitions",
            OVal::obj_from(vec![
                ("targetClasses", decisions.get("targetClasses").cloned().unwrap_or_else(OVal::obj)),
                ("authorityLabels", decisions.get("authorityLabels").cloned().unwrap_or_else(OVal::obj)),
                ("statusValues", decisions.get("statusValues").cloned().unwrap_or_else(OVal::obj)),
                ("evidenceConfidenceValues", decisions.get("evidenceConfidenceValues").cloned().unwrap_or_else(OVal::obj)),
            ]),
        ),
        ("labelMappingNote", OVal::str(LABEL_MAPPING_NOTE)),
        (
            "authorityPolicy",
            OVal::obj_from(vec![
                ("summary", OVal::str(AUTHORITY_POLICY_SUMMARY)),
                ("noUnlabelledTargets", OVal::Bool(true)),
                ("publicSafeArtifactsOnly", OVal::Bool(true)),
            ]),
        ),
        (
            "counts",
            OVal::obj_from(vec![
                ("citations", counts.get("citations").cloned().unwrap_or(OVal::Int(0))),
                ("citationKinds", counts.get("citationKinds").cloned().unwrap_or_else(OVal::obj)),
                ("divergences", counts.get("divergences").cloned().unwrap_or(OVal::Int(0))),
                ("rulesWithDivergences", counts.get("rulesWithDivergences").cloned().unwrap_or(OVal::Int(0))),
                ("decisions", counts.get("decisions").cloned().unwrap_or(OVal::Int(0))),
                ("modelCorrections", counts.get("modelCorrections").cloned().unwrap_or_else(OVal::obj)),
                ("oracleVectorFiles", counts.get("oracleVectorFiles").cloned().unwrap_or(OVal::Int(0))),
                ("oracleVectors", counts.get("oracleVectors").cloned().unwrap_or(OVal::Int(0))),
                ("ruleRows", OVal::UInt(rows.len() as u64)),
                ("ruleRowsWithAuthority", OVal::UInt(rows.iter().filter(|r| AUTHORITY_LABELS.contains(&get_str(r, "authorityLabel"))).count() as u64)),
                ("semanticItems", OVal::UInt(semantic_items.len() as u64)),
                ("semanticItemsWithAuthority", OVal::UInt(semantic_items.iter().filter(|i| AUTHORITY_LABELS.contains(&get_str(i, "authorityLabel"))).count() as u64)),
                ("rulesByAuthorityLabel", by_auth.clone()),
                ("rulesByTargetClass", by_tc.clone()),
                ("semanticItemsByAuthorityLabel", sorted_count_oval(semantic_items.iter().map(|i| get_str(i, "authorityLabel")))),
                ("internalCanonicalRules", OVal::UInt(internal_rids.len() as u64)),
                ("publicRules", OVal::UInt(rows.iter().filter(|r| get_str(r, "authorityLabel") == "C4-public").count() as u64)),
                ("policyRules", OVal::UInt(rows.iter().filter(|r| get_str(r, "authorityLabel") == "L2Solo-policy").count() as u64)),
                ("semanticUnresolvedRules", OVal::UInt(su_rules.len() as u64)),
                ("semanticUnresolvedSemanticItems", OVal::UInt(su_items.len() as u64)),
                ("unlabelledRuleIds", OVal::Arr(unlab_rids.iter().map(OVal::str).collect())),
                ("unlabelledSemanticItemIds", OVal::Arr(unlab_sids.iter().map(OVal::str).collect())),
            ]),
        ),
        ("internalCanonicalRuleIds", OVal::Arr(internal_rids.into_iter().map(OVal::str).collect())),
        (
            "decisionRegister",
            OVal::Arr(
                s.divergences.get("decisionRegister").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|d| {
                    OVal::obj_from(vec![
                        ("id", d.get("id").cloned().unwrap_or(OVal::Null)),
                        ("topic", d.get("topic").cloned().unwrap_or(OVal::Null)),
                        ("issue", d.get("issue").filter(|v| v.js_truthy()).cloned().unwrap_or(OVal::Null)),
                        ("ruleIds", d.get("ruleIds").cloned().unwrap_or_else(OVal::arr)),
                    ])
                }).collect(),
            ),
        ),
        (
            "modelCorrections",
            OVal::Arr(
                s.model_corrections.get("decisions").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|d| {
                    OVal::obj_from(vec![
                        ("id", d.get("id").cloned().unwrap_or(OVal::Null)),
                        ("topic", d.get("topic").cloned().unwrap_or(OVal::Null)),
                        ("rules", d.get("rules").cloned().unwrap_or_else(OVal::arr)),
                    ])
                }).collect(),
            ),
        ),
        (
            "citations",
            OVal::obj_from(vec![
                ("total", counts.get("citations").cloned().unwrap_or(OVal::Int(0))),
                ("kinds", counts.get("citationKinds").cloned().unwrap_or_else(OVal::obj)),
                ("publicOnly", OVal::Bool(true)),
                ("source", OVal::str("verification/c4/citations.json")),
            ]),
        ),
        (
            "oracleVectors",
            OVal::obj_from(vec![
                ("files", counts.get("oracleVectorFiles").cloned().unwrap_or(OVal::Int(0))),
                ("vectors", counts.get("oracleVectors").cloned().unwrap_or(OVal::Int(0))),
                ("note", OVal::str("Oracle vectors encode the canonical outcome; mismatches are documented in reference-divergences/conformance.")),
            ]),
        ),
        (
            "unlabelled",
            OVal::obj_from(vec![
                ("ruleIds", OVal::Arr(unlab_rids.iter().map(OVal::str).collect())),
                ("semanticItemIds", OVal::Arr(unlab_sids.iter().map(OVal::str).collect())),
                ("targetCount", OVal::UInt((unlab_rids.len() + unlab_sids.len()) as u64)),
            ]),
        ),
        ("note", OVal::str("Every rule row and semantic item carries exactly one public-safe authority label; no target is unlabelled; public artifacts contain no private names, script keys, raw paths or offsets.")),
    ]);

    let policy_item = |item: &OVal, comp: &OVal| {
        OVal::obj_from(vec![
            ("semanticItemId", item.get("id").cloned().unwrap_or(OVal::Null)),
            ("componentId", comp.get("componentId").cloned().unwrap_or(OVal::Null)),
            ("title", comp.get("title").cloned().unwrap_or(OVal::Null)),
            ("classification", comp.get("classification").filter(|v| v.js_truthy()).cloned().unwrap_or(OVal::Null)),
            ("targetClass", comp.get("targetClass").cloned().unwrap_or(OVal::Null)),
            ("authorityLabel", comp.get("authorityLabel").cloned().unwrap_or(OVal::Null)),
            ("status", comp.get("status").cloned().unwrap_or(OVal::Null)),
            ("recommendation", comp.get("recommendation").filter(|v| v.js_truthy()).cloned().unwrap_or(OVal::Null)),
            ("signOffRef", comp.get("signOffRef").or_else(|| item.get("signOffRef")).filter(|v| v.js_truthy()).cloned().unwrap_or(OVal::Null)),
            ("ruleIds", comp.get("ruleIds").cloned().unwrap_or_else(OVal::arr)),
            ("relatedRuleIds", comp.get("relatedRuleIds").cloned().unwrap_or_else(OVal::arr)),
            ("runtimeExpectation", comp.get("runtimeExpectation").or_else(|| item.get("runtimeExpectation")).cloned().unwrap_or(OVal::str(""))),
            ("openIssue", comp.get("openIssue").cloned().unwrap_or(OVal::Null)),
            ("issueRefs", comp.get("issueRefs").cloned().unwrap_or_else(OVal::arr)),
        ])
    };
    let a10 = semantic_items.iter().find(|i| get_str(i, "id") == "A10");
    let a7 = semantic_items.iter().find(|i| get_str(i, "id") == "A7");
    let policy_items: Vec<OVal> = a10.map(|i| i.get("components").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|c| policy_item(i, c)).collect()).unwrap_or_default();
    let scope_rulings: Vec<OVal> = a7.map(|i| i.get("components").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|c| policy_item(i, c)).collect()).unwrap_or_default();
    let policy_rids = sorted_unique_strings(policy_items.iter().flat_map(|p| p.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(String::from))));
    let cfg_rids = sorted_unique_strings(policy_items.iter().filter(|p| get_str(p, "targetClass") == "configurable").flat_map(|p| p.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(String::from))));
    let policy_boundary = OVal::obj_from(vec![
        ("signOffRef", OVal::str("A10")),
        ("signOffRefs", OVal::Arr(SIGN_OFF_IDS.iter().map(|x| OVal::str(*x)).collect())),
        ("signOffPresent", OVal::Bool(true)),
        ("items", OVal::Arr(policy_items.clone())),
        ("scopeRulings", OVal::Arr(scope_rulings.clone())),
        ("policyRuleIds", OVal::Arr(policy_rids.into_iter().map(OVal::str).collect())),
        ("configurableRuleIds", OVal::Arr(cfg_rids.into_iter().map(OVal::str).collect())),
        (
            "recommendationSummary",
            OVal::obj_from(vec![
                ("preserve", OVal::UInt(policy_items.iter().filter(|p| get_str(p, "recommendation").to_ascii_lowercase().contains("preserve")).count() as u64)),
                ("configurable", OVal::UInt(policy_items.iter().filter(|p| { let low = get_str(p, "recommendation").to_ascii_lowercase(); low.contains("configurable") || low.contains("decide") }).count() as u64)),
            ]),
        ),
        ("note", OVal::str("L2Solo policy/extensions boundary: C4 canonical targets stay in rule rows; policy/configurable choices require lead A10/policy-boundary sign-off (no user sign-off required).")),
    ]);

    let so_items = decisions.get("signOff").and_then(|x| x.get("items")).and_then(OVal::as_arr).map(<[OVal]>::to_vec).unwrap_or_default();
    let lead_decided = decisions.get("signOff").and_then(|x| x.get("userSignOffRequired")).and_then(OVal::as_bool) == Some(false)
        && !so_items.is_empty()
        && so_items.iter().all(|i| get_str(i, "status") == "signed-off" && has_lead_word(get_str(i, "signedBy")));
    let sign_off = OVal::obj_from(vec![
        ("required", OVal::Bool(true)),
        ("userSignOffRequired", decisions.get("signOff").and_then(|x| x.get("userSignOffRequired")).cloned().unwrap_or(OVal::Null)),
        ("leadDecided", OVal::Bool(lead_decided)),
        ("present", OVal::Bool(true)),
        ("requiredIds", OVal::Arr(SIGN_OFF_IDS.iter().map(|x| OVal::str(*x)).collect())),
        ("requiredIdsPresent", OVal::Bool(SIGN_OFF_IDS.iter().all(|id| so_items.iter().any(|i| get_str(i, "id") == *id)))),
        ("items", OVal::Arr(so_items.clone())),
        (
            "counts",
            OVal::obj_from(vec![
                ("total", OVal::UInt(so_items.len() as u64)),
                ("pending", OVal::UInt(so_items.iter().filter(|i| get_str(i, "status") == "pending-lead-sign-off").count() as u64)),
                ("signedOff", OVal::UInt(so_items.iter().filter(|i| get_str(i, "status") == "signed-off").count() as u64)),
                ("rejected", OVal::UInt(so_items.iter().filter(|i| get_str(i, "status") == "rejected").count() as u64)),
            ]),
        ),
        ("note", OVal::str("Lead-decided sign-off: policy-boundary, A7 and A10 are required; reference-perfect requires userSignOffRequired=false and every item signed-off by lead.")),
    ]);

    let mut mat_counts = counts.clone();
    let mut mx_obj = OVal::obj_from(vec![
        ("byTargetClass", by_tc),
        ("byAuthorityLabel", by_auth),
        ("byStatus", sorted_count_oval(rows.iter().map(|r| get_str(r, "status")))),
        ("byConfidence", sorted_count_oval(rows.iter().map(|r| get_str(r, "evidenceConfidence")))),
        ("semanticItems", OVal::UInt(semantic_items.len() as u64)),
        ("policyBoundaryItems", OVal::UInt(policy_items.len() as u64)),
        ("scopeRulings", OVal::UInt(scope_rulings.len() as u64)),
        ("runtimeHandoffRules", OVal::UInt(rows.iter().filter(|r| get_str(r, "status") == "runtime-handoff").count() as u64)),
        ("resolvedRules", OVal::UInt(rows.iter().filter(|r| get_str(r, "status") == "resolved").count() as u64)),
        ("runtimeEquivalenceObligations", OVal::UInt(rtos.len() as u64)),
    ]);
    for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
        mx_obj.set(f, zero_fields_obj.get(f).cloned().unwrap_or(OVal::Int(0)));
    }
    mat_counts.set("matrix", mx_obj);
    mat_counts.set("formalAudit", formal_audit.get("counts").cloned().unwrap_or_else(OVal::obj));
    let ro_c = runtime_only.get("counts").unwrap_or(&OVal::Null);
    mat_counts.set(
        "runtimeOnly",
        OVal::obj_from(vec![
            ("mismatch", ro_c.get("mismatch").cloned().unwrap_or_else(OVal::obj)),
            ("conformanceStatus", ro_c.get("conformanceStatus").cloned().unwrap_or_else(OVal::obj)),
            ("adapter", ro_c.get("adapter").cloned().unwrap_or_else(OVal::obj)),
            ("crosswalk", ro_c.get("crosswalk").cloned().unwrap_or_else(OVal::obj)),
            ("blocking", ro_c.get("blocking").cloned().unwrap_or(OVal::Int(0))),
            ("existingTests", ro_c.get("existingTests").cloned().unwrap_or_else(OVal::obj)),
            ("existingOracle", ro_c.get("existingOracle").cloned().unwrap_or_else(OVal::obj)),
        ]),
    );
    mat_counts.set("signOff", sign_off.get("counts").cloned().unwrap_or_else(OVal::obj));

    let goal_str = decisions.get("goal").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or("GIGA GOAL v14 — Lean Reference Completeness & Aeneas Bridge Maximization; ready for Goal v15 one-pass clean-core runtime");
    let mut metadata = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("schema", OVal::str("c4-runtime-target-matrix/v1")),
        ("title", OVal::str("C4 Runtime Target Matrix")),
        ("goal", OVal::str(goal_str)),
        ("status", decisions.get("status").cloned().unwrap_or(OVal::Null)),
        ("readyForRuntime", OVal::Bool(decisions.get("readyForRuntime").and_then(OVal::as_bool) == Some(true))),
        ("readyForGoalV14", OVal::Bool(decisions.get("readyForGoalV14").and_then(OVal::as_bool) == Some(true))),
        ("readyForGoalV15", OVal::Bool(decisions.get("readyForGoalV15").and_then(OVal::as_bool) == Some(true))),
        ("leanCompleteness", decisions.get("leanCompleteness").cloned().unwrap_or(OVal::Null)),
    ]);
    for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
        metadata.set(f, zero_fields_obj.get(f).cloned().unwrap_or(OVal::Int(0)));
    }
    metadata.set("publicSafe", OVal::Bool(true));
    metadata.set("date", decisions.get("date").cloned().unwrap_or(OVal::Null));
    metadata.set("baseCommit", decisions.get("baseCommit").cloned().unwrap_or(OVal::Null));
    metadata.set("branch", decisions.get("branch").cloned().unwrap_or(OVal::Null));
    metadata.set("generatedBy", OVal::str("verification/c4/check-runtime-target-matrix.mjs --write"));
    metadata.set(
        "sourceFiles",
        OVal::Arr([
            "verification/c4/rule-registry.json", "verification/c4/reference-divergences.json", "verification/c4/citations.json",
            "verification/c4/lean-depth-matrix.json", "verification/c4/coverage-matrix.json", "verification/c4/lean-assets.md",
            "verification/c4/conformance/mapping.json", "verification/c4/conformance/model-corrections.json",
            "verification/c4/conformance/conformance-report.json", "verification/c4/conformance/adapter-results.json",
            "verification/c4/conformance/divergence-crosswalk.json", "verification/c4/conformance/blocking-rules.json",
            "verification/c4/conformance/existing-test-results.json", "verification/c4/runtime-target-decisions.json",
            "verification/c4/lean-completeness-matrix.json", "verification/c4/lean-to-rust-handoff.json",
        ].into_iter().map(OVal::str).collect()),
    );
    metadata.set(
        "sourceNotes",
        OVal::Arr(vec![
            OVal::str("Mismatch data is derived from conformance-report.json mismatchAnalysis + rules[].divergenceAssessment and adapter-results.json; verification/c4/conformance/vector-mismatches.json is absent in this tree."),
            OVal::str("Formal audit counts derive from rule-registry refinement/classification fields and lean-assets.md audit counts; runtime-equivalence obligations are validated from decisions.runtimeEquivalenceObligations and are separate from the reference target."),
            OVal::str("Goal v14 Lean-completeness metadata (classification/model/bridge coverage, C4Spec/C4Refinement audits, pureLeanGapsRemaining 0, p3Closed 3, fakeBridges 0) is validated against lean-completeness-matrix.json; readyForGoalV15 additionally requires lean-to-rust-handoff.json with 10 RTO groups covering 273 rule ids."),
            OVal::str("All 316 rule rows and A1-A11 are drift-guarded against the listed sources; run --write after intentional source/decision updates."),
        ]),
    );
    metadata.set("labelMappingNote", OVal::str(LABEL_MAPPING_NOTE));
    metadata.set("authorityOrder", s.registry.get("authorityOrder").cloned().unwrap_or_else(OVal::arr));
    metadata.set("targetClasses", decisions.get("targetClasses").cloned().unwrap_or_else(OVal::obj));
    metadata.set("authorityLabels", decisions.get("authorityLabels").cloned().unwrap_or_else(OVal::obj));
    metadata.set("statusValues", decisions.get("statusValues").cloned().unwrap_or_else(OVal::obj));
    metadata.set("evidenceConfidenceValues", decisions.get("evidenceConfidenceValues").cloned().unwrap_or_else(OVal::obj));
    metadata.set("counts", mat_counts);

    let mut matrix = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("schema", OVal::str("c4-runtime-target-matrix/v1")),
        ("title", OVal::str("C4 Runtime Target Matrix")),
        ("goal", OVal::str(goal_str)),
        ("status", metadata.get("status").cloned().unwrap_or(OVal::Null)),
        ("readyForRuntime", metadata.get("readyForRuntime").cloned().unwrap_or(OVal::Bool(false))),
        ("readyForGoalV14", metadata.get("readyForGoalV14").cloned().unwrap_or(OVal::Bool(false))),
        ("readyForGoalV15", metadata.get("readyForGoalV15").cloned().unwrap_or(OVal::Bool(false))),
        ("leanCompleteness", metadata.get("leanCompleteness").cloned().unwrap_or(OVal::Null)),
    ]);
    for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
        matrix.set(f, zero_fields_obj.get(f).cloned().unwrap_or(OVal::Int(0)));
    }
    matrix.set("metadata", metadata);
    matrix.set("runtimeReadiness", decisions.get("runtimeReadiness").cloned().unwrap_or(OVal::Null));
    matrix.set("authorityLedger", authority_ledger);
    matrix.set("policyBoundary", policy_boundary);
    matrix.set("semanticItems", OVal::Arr(semantic_items));
    matrix.set("runtimeEquivalenceObligations", OVal::Arr(rtos));
    matrix.set("formalAudit", formal_audit);
    matrix.set("runtimeOnly", runtime_only);
    matrix.set("domains", OVal::Arr(domains));
    matrix.set("rules", OVal::Arr(rows));
    matrix.set("signOff", sign_off);
    matrix
}

pub fn validate_matrix_shape(matrix: &OVal, s: &Sources, decisions: &OVal, counts: &OVal, errors: &mut Vec<String>, lc_sum: Option<&LcSummary>) {
    if !matrix.is_obj() { errors.push("matrix: root must be an object".into()); return; }
    if get_str(matrix, "schema") != "c4-runtime-target-matrix/v1" { errors.push("matrix: schema mismatch".into()); }
    let md = matrix.get("metadata").unwrap_or(&OVal::Null);
    if !md.is_obj() { errors.push("matrix: missing metadata".into()); }
    if get_str(matrix, "status") != SCHEMA_STATUS { errors.push("matrix: status must be reference-perfect".into()); }
    if md.get("status").is_some_and(|v| v.as_str() != Some(SCHEMA_STATUS)) { errors.push("matrix.metadata.status must be reference-perfect".into()); }
    if matrix.get("readyForRuntime").and_then(OVal::as_bool) != Some(true) || md.get("readyForRuntime").and_then(OVal::as_bool) != Some(true) { errors.push("matrix: readyForRuntime must be true".into()); }
    if matrix.get("readyForGoalV14").and_then(OVal::as_bool) != Some(true) || md.get("readyForGoalV14").and_then(OVal::as_bool) != Some(true) { errors.push("matrix: readyForGoalV14 must be true".into()); }
    if matrix.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) || md.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true) { errors.push("matrix: readyForGoalV15 must be true".into()); }
    for stale in ["readyForGoalV13", "readyForGoalV12"] {
        if matrix.has_key(stale) { errors.push(format!("matrix: {stale} is stale")); }
        if md.has_key(stale) { errors.push(format!("matrix.metadata.{stale} is stale")); }
    }
    match (matrix.get("leanCompleteness"), decisions.get("leanCompleteness")) {
        (Some(ml), Some(dl)) if ml.is_obj() && oval_stable_equal(ml, dl) => {}
        _ => errors.push("matrix: leanCompleteness missing or differs from decisions".into()),
    }
    match (md.get("leanCompleteness"), decisions.get("leanCompleteness")) {
        (Some(ml), Some(dl)) if ml.is_obj() && oval_stable_equal(ml, dl) => {}
        _ => errors.push("matrix.metadata: leanCompleteness missing or differs from decisions".into()),
    }
    if let Some(ls) = lc_sum {
        let cls = decisions.get("leanCompleteness").and_then(|l| l.get("classification"));
        for &k in &LEAN_CLASSIFICATIONS {
            if cls.and_then(|c| c.get(k)).and_then(OVal::as_i64) != Some(ls.classification[k]) {
                errors.push(format!("matrix: leanCompleteness.classification.{k} mismatch"));
            }
        }
        if ls.unbridged_bridgeable_now != 0 { errors.push("matrix: unbridged bridgeable-now rules present".into()); }
    }
    for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
        if matrix.get(f).and_then(OVal::as_f64) != Some(0.0) { errors.push(format!("matrix: {f} must be numeric 0")); }
        if md.get(f).and_then(OVal::as_f64) != Some(0.0) { errors.push(format!("matrix.metadata: {f} must be numeric 0")); }
    }
    if matrix.has_key("formalProofDebt") { errors.push("matrix: formalProofDebt is stale".into()); }
    if matrix.get("modelSyncDebt").and_then(OVal::as_f64).is_none() {
        errors.push("matrix: modelSyncDebt must be numeric 0".into());
    }
    let Some(rules) = matrix.get("rules").and_then(OVal::as_arr) else { errors.push("matrix: rules must be an array".into()); return; };
    if rules.len() != 316 { errors.push(format!("matrix: expected 316 rules, found {}", rules.len())); }
    let ctx = make_ctx(s, decisions);
    let mut seen = HashSet::new();
    for row in rules {
        let rid = get_str(row, "ruleId");
        let w = format!("matrix.rules[{rid}]");
        if !row.is_obj() { errors.push(format!("{w}: must be an object")); continue; }
        for f in [
            "ruleId", "domain", "title", "targetClass", "authorityLabel", "canonicalRuleOrDefault",
            "evidenceConfidence", "publicDivergence", "formalStatus", "runtimeExpectation",
            "handoffIssue", "openIssue", "status",
        ] {
            if !row.has_key(f) { errors.push(format!("{w}: missing required field {f}")); }
        }
        let Some(&rule) = ctx.rule_by_id.get(rid) else { errors.push(format!("{w}: ruleId not in registry")); continue; };
        if !seen.insert(rid) { errors.push(format!("{w}: duplicate ruleId")); }
        if get_str(row, "domain") != get_str(rule, "domain") { errors.push(format!("{w}: domain drift")); }
        if get_str(row, "title") != get_str(rule, "title") { errors.push(format!("{w}: title drift")); }
        if !TARGET_CLASSES.contains(&get_str(row, "targetClass")) { errors.push(format!("{w}: invalid targetClass")); }
        if !AUTHORITY_LABELS.contains(&get_str(row, "authorityLabel")) { errors.push(format!("{w}: invalid authorityLabel")); }
        let st = get_str(row, "status");
        if !STATUSES.contains(&st) { errors.push(format!("{w}: invalid status")); }
        if !CONFIDENCES.contains(&get_str(row, "evidenceConfidence")) { errors.push(format!("{w}: invalid evidenceConfidence")); }
        for f in ["canonicalRuleOrDefault", "runtimeExpectation", "evidenceConfidence"] {
            if get_str(row, f).trim().is_empty() { errors.push(format!("{w}: {f} must be non-empty")); }
        }
        if has_unresolved_text_marker(get_str(row, "canonicalRuleOrDefault")) { errors.push(format!("{w}: bad canonicalRuleOrDefault wording")); }
        if has_unresolved_text_marker(get_str(row, "runtimeExpectation")) { errors.push(format!("{w}: bad runtimeExpectation wording")); }
        if has_unresolved_text_marker(get_str(row, "title")) { errors.push(format!("{w}: bad title wording")); }
        if st == "runtime-handoff" { errors.extend(runtime_field_goal_reasons(get_str(row, "runtimeExpectation"), &format!("{w}.runtimeExpectation"))); }
        else { for r in goal_wording_reasons(get_str(row, "runtimeExpectation")) { errors.push(format!("{w}.runtimeExpectation {r}")); } }
        for f in ["handoffIssue", "openIssue"] {
            if let Some(v) = row.get(f) {
                if !matches!(v, OVal::Null) && !v.as_str().is_some_and(is_issue_url) {
                    errors.push(format!("{w}: bad {f}"));
                }
            }
        }
        match row.get("issueRefs").and_then(OVal::as_arr) {
            None => errors.push(format!("{w}: issueRefs must be an array")),
            Some(arr) => for u in arr {
                if !u.as_str().is_some_and(is_issue_url) { errors.push(format!("{w}: bad issueRef")); }
            },
        }
        if st == "runtime-handoff" && !row.get("handoffIssue").is_some_and(OVal::js_truthy) && !row.get("openIssue").is_some_and(OVal::js_truthy) {
            errors.push(format!("{w}: runtime-handoff requires handoffIssue or openIssue"));
        }
        let pd = row.get("publicDivergence").unwrap_or(&OVal::Null);
        let divs = ctx.div_by_rule.get(rid).map(Vec::as_slice).unwrap_or(&[]);
        if !pd.is_obj() {
            errors.push(format!("{w}: publicDivergence must be an object"));
        } else {
            if !PUBLIC_DIVERGENCE_STATUSES.contains(&get_str(pd, "status")) { errors.push(format!("{w}: invalid publicDivergence.status")); }
            let exp_ids: Vec<String> = sorted_unique_strings(divs.iter().map(|d| get_str(d, "id").to_string()));
            let got_ids: Vec<String> = sorted_unique_strings(pd.get("divergenceIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).map(String::from));
            if pd.get("count").and_then(OVal::as_u64) != Some(divs.len() as u64) { errors.push(format!("{w}: publicDivergence.count drift")); }
            if got_ids != exp_ids { errors.push(format!("{w}: publicDivergence.divergenceIds mismatch")); }
            let exp_cls: Vec<String> = sorted_unique_strings(divs.iter().map(|d| get_str(d, "classification").to_string()));
            let got_cls: Vec<String> = pd.get("classifications").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).map(String::from).collect();
            if got_cls != exp_cls { errors.push(format!("{w}: publicDivergence.classifications mismatch")); }
            if get_str(pd, "summary").trim().is_empty() || has_unresolved_text_marker(get_str(pd, "summary")) { errors.push(format!("{w}: bad publicDivergence.summary")); }
            let exp_st = default_pub_div_status(get_str(row, "targetClass"), divs.len());
            if get_str(pd, "status") != exp_st { errors.push(format!("{w}: publicDivergence.status expected {exp_st}")); }
        }
        if let Some(fsx) = row.get("formalStatus").filter(|v| v.is_obj()) {
            let mp = ctx.map_by_id.get(rid).copied().unwrap_or(&OVal::Null);
            let rp = ctx.rep_by_id.get(rid).copied().unwrap_or(&OVal::Null);
            let dp = ctx.dep_by_id.get(rid).copied().unwrap_or(&OVal::Null);
            if get_str(fsx, "classification") != get_str(rule, "classification")
                || get_str(fsx, "leanStatus") != get_str(rule, "leanStatus")
                || get_str(fsx, "refinementStatus") != get_str(rule, "refinementStatus")
                || get_str(fsx, "gapStatus") != get_str(rule, "gapStatus")
                || fsx.get("depthLevel") != dp.get("currentLevel")
                || fsx.get("depthTarget") != dp.get("targetLevel")
                || fsx.get("conformanceClass") != mp.get("conformanceClass")
                || fsx.get("conformanceStatus") != rp.get("status")
                || fsx.get("oracleVectorCount") != mp.get("oracleVectors")
                || fsx.get("handoffPriority") != mp.get("handoffPriority")
            {
                errors.push(format!("{w}.formalStatus drift"));
            }
            if !fsx.get("oracleVectors").is_some_and(|v| v.is_arr() && rule.get("oracleVectors").is_some_and(|rv| oval_stable_equal(v, rv))) {
                errors.push(format!("{w}.formalStatus.oracleVectors drift"));
            }
        } else {
            errors.push(format!("{w}: formalStatus missing"));
        }
    }
    match matrix.get("domains").and_then(OVal::as_arr) {
        Some(doms) if doms.len() == 8 => {
            for d in doms {
                let did = get_str(d, "id");
                let actual = rules.iter().filter(|r| get_str(r, "domain") == did).count();
                if d.get("ruleCount").and_then(OVal::as_u64) != Some(actual as u64) {
                    errors.push(format!("matrix.domains[{did}]: ruleCount drift"));
                }
                if d.get("ruleIds").and_then(OVal::as_arr).map(<[OVal]>::len) != Some(actual) {
                    errors.push(format!("matrix.domains[{did}]: ruleIds drift"));
                }
            }
        }
        _ => errors.push("matrix.domains: expected 8 domains".into()),
    }
    let sem_items = matrix.get("semanticItems").and_then(OVal::as_arr).unwrap_or(&[]);
    if sem_items.len() != 11 { errors.push("matrix.semanticItems: expected 11 items".into()); }
    for n in 1..=11 {
        let aid = format!("A{n}");
        if !sem_items.iter().any(|i| get_str(i, "id") == aid) { errors.push(format!("matrix.semanticItems: missing {aid}")); }
    }
    for item in sem_items {
        let iw = format!("matrix.semanticItems[{}]", get_str(item, "id"));
        for f in ["title", "canonicalRuleOrDefault", "publicDivergence", "runtimeExpectation", "evidence", "publicSafeNote"] {
            if get_str(item, f).trim().is_empty() { errors.push(format!("{iw}: {f} must be non-empty")); }
        }
    }
    let (su_r, su_i) = compute_semantic_unresolved(rules, sem_items);
    if !su_r.is_empty() || !su_i.is_empty() { errors.push(format!("matrix: semanticUnresolved is {}", su_r.len() + su_i.len())); }
    let mut zero_dec = decisions.clone();
    zero_dec.set("runtimeEquivalenceObligations", matrix.get("runtimeEquivalenceObligations").cloned().unwrap_or_else(OVal::arr));
    zero_dec.set("modelSyncDebt", matrix.get("modelSyncDebt").cloned().unwrap_or(OVal::Null));
    let zero_info = collect_zero_info(rules, sem_items, &zero_dec, s);
    for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
        let c = zero_info[f].len() as i64;
        if matrix.get(f).and_then(OVal::as_i64) != Some(c) { errors.push(format!("matrix: {f} mismatch vs computed {c}")); }
        if md.get(f).and_then(OVal::as_i64) != Some(c) { errors.push(format!("matrix.metadata: {f} mismatch vs computed {c}")); }
    }
    validate_runtime_obligations(matrix.get("runtimeEquivalenceObligations"), s, errors, "matrix.runtimeEquivalenceObligations");
    if let Some(so) = matrix.get("signOff").filter(|v| v.is_obj()) {
        if so.get("required").and_then(OVal::as_bool) != Some(true) || so.get("userSignOffRequired").and_then(OVal::as_bool) != Some(false) || so.get("leadDecided").and_then(OVal::as_bool) != Some(true) {
            errors.push("matrix.signOff flags invalid".into());
        }
        let items = so.get("items").and_then(OVal::as_arr).unwrap_or(&[]);
        if items.is_empty() { errors.push("matrix.signOff.items must be non-empty".into()); }
        for id in SIGN_OFF_IDS {
            if !items.iter().any(|i| get_str(i, "id") == id) { errors.push(format!("matrix.signOff missing {id}")); }
        }
        for i in items {
            let iw = format!("matrix.signOff[{}]", get_str(i, "id"));
            if get_str(i, "status") != "signed-off" { errors.push(format!("{iw}: not signed-off")); }
            if !has_lead_word(get_str(i, "signedBy")) { errors.push(format!("{iw}: signedBy must name lead")); }
            for f in ["date", "decision", "rationale"] {
                if get_str(i, f).trim().is_empty() { errors.push(format!("{iw}: {f} must be non-empty")); }
            }
            let txt = format!("{} {} {} {}", get_str(i, "decision"), get_str(i, "rationale"), get_str(i, "scope"), get_str(i, "title"));
            if has_user_signoff_requirement(&txt) { errors.push(format!("{iw}: user-required sign-off wording")); }
        }
        let sc = so.get("counts").unwrap_or(&OVal::Null);
        if sc.get("pending").and_then(OVal::as_i64) != Some(0)
            || sc.get("rejected").and_then(OVal::as_i64) != Some(0)
            || sc.get("signedOff").and_then(OVal::as_u64) != Some(items.len() as u64)
            || sc.get("total").and_then(OVal::as_u64) != Some(items.len() as u64)
        {
            errors.push("matrix.signOff.counts must be all signed-off (pending 0, rejected 0)".into());
        }
    } else {
        errors.push("matrix: missing signOff".into());
    }
    if let Some(mc) = md.get("counts").filter(|v| v.is_obj()) {
        for k in ["rules", "domains", "bridgedRules", "bridgedProven", "bridgedPartial", "refinedRules", "divergences", "rulesWithDivergences", "decisions", "citations", "oracleVectorFiles", "oracleVectors", "coverageRows"] {
            if mc.get(k) != counts.get(k) { errors.push(format!("matrix.metadata.counts.{k} drift")); }
        }
        let mx = mc.get("matrix").unwrap_or(&OVal::Null);
        let exp_tc = sorted_count_oval(rules.iter().map(|r| get_str(r, "targetClass")));
        let exp_auth = sorted_count_oval(rules.iter().map(|r| get_str(r, "authorityLabel")));
        let exp_st = sorted_count_oval(rules.iter().map(|r| get_str(r, "status")));
        if !mx.get("byTargetClass").is_some_and(|v| oval_stable_equal(v, &exp_tc)) { errors.push("matrix.metadata.counts.matrix.byTargetClass drift".into()); }
        if !mx.get("byAuthorityLabel").is_some_and(|v| oval_stable_equal(v, &exp_auth)) { errors.push("matrix.metadata.counts.matrix.byAuthorityLabel drift".into()); }
        if !mx.get("byStatus").is_some_and(|v| oval_stable_equal(v, &exp_st)) { errors.push("matrix.metadata.counts.matrix.byStatus drift".into()); }
        let rh_cnt = rules.iter().filter(|r| get_str(r, "status") == "runtime-handoff").count() as u64;
        let res_cnt = rules.iter().filter(|r| get_str(r, "status") == "resolved").count() as u64;
        let rto_cnt = matrix.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64;
        if mx.get("semanticItems").and_then(OVal::as_i64) != Some(11) { errors.push("matrix.metadata.counts.matrix.semanticItems drift".into()); }
        if mx.get("runtimeHandoffRules").and_then(OVal::as_u64) != Some(rh_cnt) { errors.push("matrix.metadata.counts.matrix.runtimeHandoffRules drift".into()); }
        if mx.get("resolvedRules").and_then(OVal::as_u64) != Some(res_cnt) { errors.push("matrix.metadata.counts.matrix.resolvedRules drift".into()); }
        if mx.get("runtimeEquivalenceObligations").and_then(OVal::as_u64) != Some(rto_cnt) { errors.push("matrix.metadata.counts.matrix.runtimeEquivalenceObligations drift".into()); }
        for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
            if mx.get(f).and_then(OVal::as_u64) != Some(zero_info[f].len() as u64) {
                errors.push(format!("matrix.metadata.counts.matrix.{f} drift"));
            }
        }
    } else {
        errors.push("matrix.metadata.counts missing".into());
    }
    if let Some(fa) = matrix.get("formalAudit").filter(|v| v.is_obj()) {
        let fc = fa.get("counts").unwrap_or(&OVal::Null);
        let formal_c = counts.get("formal").unwrap_or(&OVal::Null);
        for k in ["bridgedRules", "bridgedProven", "bridgedPartial", "refinedRules"] {
            if fc.get(k) != counts.get(k) { errors.push(format!("matrix.formalAudit.counts.{k} drift")); }
        }
        if fc.get("bridgedRuntimeEquivalence") != formal_c.get("bridgedRuntimeEquivalence") {
            errors.push("matrix.formalAudit.counts.bridgedRuntimeEquivalence drift".into());
        }
        if !fc.get("refinementStatus").is_some_and(|v| counts.get("refinementStatus").is_some_and(|e| oval_stable_equal(v, e))) {
            errors.push("matrix.formalAudit.counts.refinementStatus drift".into());
        }
        if fc.get("semanticBlockers").and_then(OVal::as_i64) != Some(0)
            || fa.get("semanticBlockers").and_then(OVal::as_arr).is_some_and(|a| !a.is_empty())
        {
            errors.push("matrix.formalAudit.semanticBlockers must be 0".into());
        }
        let exp_bridged: Vec<String> = sorted_unique_strings(rules.iter().filter(|r| r.get("formalStatus").is_some_and(|fs| get_str(fs, "refinementStatus") != "none")).map(|r| get_str(r, "ruleId").to_string()));
        let exp_partial: Vec<String> = sorted_unique_strings(rules.iter().filter(|r| r.get("formalStatus").is_some_and(|fs| get_str(fs, "refinementStatus") == "partial")).map(|r| get_str(r, "ruleId").to_string()));
        let exp_refined: Vec<String> = sorted_unique_strings(rules.iter().filter(|r| r.get("formalStatus").is_some_and(|fs| get_str(fs, "classification") == "refined")).map(|r| get_str(r, "ruleId").to_string()));
        for (k, exp) in [("bridgedRuleIds", exp_bridged), ("refinedRuleIds", exp_refined), ("partialRefinementRuleIds", exp_partial)] {
            let got: Vec<String> = fa.get(k).and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).map(String::from).collect();
            if got != exp { errors.push(format!("matrix.formalAudit.{k} drift")); }
        }
        let gates = fa.get("gates").unwrap_or(&OVal::Null);
        if gates.get("zeroWarnings").and_then(OVal::as_bool) != Some(true)
            || gates.get("standardAxiomsOnly").and_then(OVal::as_bool) != Some(true)
            || gates.get("noSorryAdmit").and_then(OVal::as_bool) != Some(true)
        {
            errors.push("matrix.formalAudit.gates must keep zeroWarnings/standardAxiomsOnly/noSorryAdmit true".into());
        }
        for k in ["c4SpecAudits", "c4RefinementAudits", "refinementModules", "ruleTheoremClaims"] {
            if !matches!((gates.get(k), formal_c.get(k)), (Some(g), Some(e)) if oval_stable_equal(g, e)) {
                errors.push(format!("matrix.formalAudit.gates.{k} drift"));
            }
        }
        if fa.get("fakeBridgeAudit").and_then(|fb| fb.get("fakeBridges")).and_then(OVal::as_i64) != Some(0)
            || fa.get("fakeBridgeAudit").and_then(|fb| fb.get("partialToProvenDrift")).and_then(OVal::as_i64) != Some(0)
        {
            errors.push("matrix.formalAudit.fakeBridgeAudit must show fakeBridges 0 / partialToProvenDrift 0".into());
        }
        let rto_cnt = matrix.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64;
        if fa.get("runtimeEquivalenceObligationCount").and_then(OVal::as_u64) != Some(rto_cnt) {
            errors.push("matrix.formalAudit.runtimeEquivalenceObligationCount drift".into());
        }
        let note_txt = format!("{} {}", get_str(fa, "note"), get_str(fa, "status"));
        if !contains_word_ci(&note_txt, "goal v15") {
            errors.push("matrix.formalAudit must state Goal v15 separation".into());
        }
        for r in goal_wording_reasons(&note_txt) {
            errors.push(format!("matrix.formalAudit: {r}"));
        }
    } else {
        errors.push("matrix: missing formalAudit".into());
    }
    if let Some(ro) = matrix.get("runtimeOnly").filter(|v| v.is_obj()) {
        let rc = ro.get("counts").unwrap_or(&OVal::Null);
        let mm = rc.get("mismatch").unwrap_or(&OVal::Null);
        let exp_mm = counts.get("mismatch").unwrap_or(&OVal::Null);
        for k in ["rules", "vectors", "newFindingRules", "newFindingVectors"] {
            if mm.get(k) != exp_mm.get(k) { errors.push(format!("matrix.runtimeOnly.counts.mismatch.{k} drift")); }
        }
        if mm.get("newFindingRules").and_then(OVal::as_i64) != Some(0) || mm.get("newFindingVectors").and_then(OVal::as_i64) != Some(0) {
            errors.push("conformance mismatch must have 0 new-finding rules/vectors".into());
        }
        if !rc.get("conformanceStatus").is_some_and(|v| counts.get("conformanceStatus").is_some_and(|e| oval_stable_equal(v, e))) {
            errors.push("matrix.runtimeOnly.counts.conformanceStatus drift".into());
        }
        if !rc.get("adapter").is_some_and(|v| counts.get("adapter").is_some_and(|e| oval_stable_equal(v, e))) {
            errors.push("matrix.runtimeOnly.counts.adapter drift".into());
        }
        let xw = ro.get("crosswalk").unwrap_or(&OVal::Null);
        let xw_c = rc.get("crosswalk").unwrap_or(&OVal::Null);
        let exp_xw = counts.get("crosswalk").unwrap_or(&OVal::Null);
        if xw.get("entryCount") != exp_xw.get("entries")
            || xw_c.get("entries") != exp_xw.get("entries")
            || xw.get("unsupportedCount") != exp_xw.get("unsupported")
            || xw_c.get("unsupported") != exp_xw.get("unsupported")
            || xw.get("explainedRuntimeLagCount") != exp_xw.get("explainedRuntimeLag")
            || xw_c.get("explainedRuntimeLag") != exp_xw.get("explainedRuntimeLag")
            || xw_c.get("explained") != exp_xw.get("explained")
            || xw.get("explainedCount") != exp_xw.get("explained")
            || xw.get("unappliedCount") != exp_xw.get("unapplied")
        {
            errors.push("matrix.runtimeOnly.crosswalk drift".into());
        }
        let exp_lag: Vec<String> = sorted_unique_strings(
            s.crosswalk.get("rules").and_then(OVal::as_obj).unwrap_or(&[]).iter()
                .filter(|(_, v)| get_str(v, "verdict") == "explained" && v.get("issue").is_some_and(OVal::js_truthy))
                .map(|(k, _)| k.clone())
        );
        let got_lag: Vec<String> = xw.get("explainedLagRules").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).map(String::from).collect();
        if got_lag != exp_lag { errors.push("matrix.runtimeOnly.crosswalk.explainedLagRules drift".into()); }
        let exp_bl = counts.get("blocking").unwrap_or(&OVal::Null);
        let bl = ro.get("blocking").unwrap_or(&OVal::Null);
        if rc.get("blocking") != exp_bl.get("rules")
            || bl.get("rules") != exp_bl.get("rules")
            || get_str(bl, "status") != "pass"
            || bl.get("violations").and_then(OVal::as_i64) != Some(0)
            || bl.get("existingTestsPass").and_then(OVal::as_bool) != Some(true)
        {
            errors.push("matrix.runtimeOnly.blocking drift".into());
        }
        let exp_et = counts.get("existingTests").unwrap_or(&OVal::Null);
        let et_c = rc.get("existingTests").unwrap_or(&OVal::Null);
        let et = ro.get("existingTests").unwrap_or(&OVal::Null);
        for k in ["tests", "pass", "fail"] {
            if et_c.get(k) != exp_et.get(k) || et.get(k) != exp_et.get(k) {
                errors.push(format!("matrix.runtimeOnly.existingTests.{k} drift"));
            }
        }
        if et.get("complete") != exp_et.get("complete") {
            errors.push("matrix.runtimeOnly.existingTests.complete drift".into());
        }
        let exp_rh: Vec<String> = sorted_unique_strings(rules.iter().filter(|r| get_str(r, "status") == "runtime-handoff").map(|r| get_str(r, "ruleId").to_string()));
        let got_rh: Vec<String> = ro.get("runtimeHandoffRuleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).map(String::from).collect();
        if rc.get("runtimeHandoffRules").and_then(OVal::as_u64) != Some(exp_rh.len() as u64)
            || ro.get("runtimeHandoffRuleCount").and_then(OVal::as_u64) != Some(exp_rh.len() as u64)
            || got_rh != exp_rh
        {
            errors.push("matrix.runtimeOnly.runtimeHandoffRuleIds drift".into());
        }
        if ro.has_key("dataHandoffRuleCount") || ro.has_key("dataHandoffRuleIds") || rc.has_key("dataHandoffRules") {
            errors.push("matrix.runtimeOnly still carries stale data-handoff fields".into());
        }
    } else {
        errors.push("matrix: missing runtimeOnly".into());
    }
    if let Some(al) = matrix.get("authorityLedger").filter(|v| v.is_obj()) {
        if let Some(ac) = al.get("counts").filter(|v| v.is_obj()) {
            for k in ["citations", "divergences", "rulesWithDivergences", "decisions", "oracleVectorFiles", "oracleVectors"] {
                if ac.get(k) != counts.get(k) { errors.push(format!("matrix.authorityLedger.counts.{k} drift")); }
            }
            if ac.get("unlabelledRuleIds").and_then(OVal::as_arr).is_some_and(|a| !a.is_empty())
                || ac.get("unlabelledSemanticItemIds").and_then(OVal::as_arr).is_some_and(|a| !a.is_empty())
            {
                errors.push("matrix.authorityLedger: unlabelled targets present".into());
            }
            if ac.get("semanticUnresolvedRules").and_then(OVal::as_u64).unwrap_or(0) != su_r.len() as u64
                || ac.get("semanticUnresolvedSemanticItems").and_then(OVal::as_u64).unwrap_or(0) != su_i.len() as u64
            {
                errors.push("matrix.authorityLedger semanticUnresolved counts drift".into());
            }
            if ac.get("ruleRowsWithAuthority").and_then(OVal::as_i64) != Some(316) {
                errors.push("matrix.authorityLedger: ruleRowsWithAuthority must be 316".into());
            }
            if ac.get("semanticItemsWithAuthority").and_then(OVal::as_i64) != Some(11) {
                errors.push("matrix.authorityLedger: semanticItemsWithAuthority must be 11".into());
            }
            let ic_cnt = rules.iter().filter(|r| get_str(r, "authorityLabel") == "C4-internal-canonical").count() as u64;
            if ac.get("internalCanonicalRules").and_then(OVal::as_u64).unwrap_or(0) != ic_cnt {
                errors.push("matrix.authorityLedger.counts.internalCanonicalRules drift".into());
            }
        } else {
            errors.push("matrix.authorityLedger.counts missing".into());
        }
        if al.get("decisionRegister").and_then(OVal::as_arr).map(<[OVal]>::len) != Some(29) {
            errors.push("matrix.authorityLedger.decisionRegister must contain 29 decisions".into());
        }
        if al.get("modelCorrections").and_then(OVal::as_arr).map(<[OVal]>::len) != Some(11) {
            errors.push("matrix.authorityLedger.modelCorrections must contain 11 decisions".into());
        }
        if !al.get("internalCanonicalRuleIds").is_some_and(OVal::is_arr) {
            errors.push("matrix.authorityLedger.internalCanonicalRuleIds missing".into());
        }
        if al.get("unlabelled").and_then(|u| u.get("targetCount")).and_then(OVal::as_i64) != Some(0) {
            errors.push("matrix.authorityLedger.unlabelled.targetCount must be 0".into());
        }
    } else {
        errors.push("matrix: missing authorityLedger".into());
    }
    match matrix.get("policyBoundary").filter(|v| v.is_obj()) {
        None => errors.push("matrix: missing policyBoundary".into()),
        Some(pb) => {
            if !pb.get("items").and_then(OVal::as_arr).is_some_and(|a| !a.is_empty()) {
                errors.push("matrix.policyBoundary.items must be non-empty".into());
            }
            if pb.get("signOffPresent").and_then(OVal::as_bool) != Some(true) {
                errors.push("matrix.policyBoundary.signOffPresent must be true".into());
            }
            let refs = pb.get("signOffRefs").and_then(OVal::as_arr).unwrap_or(&[]);
            for id in SIGN_OFF_IDS {
                if !refs.iter().any(|x| x.as_str() == Some(id)) {
                    errors.push(format!("matrix.policyBoundary.signOffRefs missing {id}"));
                }
            }
        }
    }
    if let Some(rrm) = matrix.get("runtimeReadiness").filter(|v| !matches!(v, OVal::Null)) {
        if !rrm.is_obj() {
            errors.push("matrix.runtimeReadiness must be an object or null".into());
        } else {
            if get_str(rrm, "status") != SCHEMA_STATUS { errors.push("matrix.runtimeReadiness.status invalid".into()); }
            if rrm.get("readyForRuntime").and_then(OVal::as_bool) != Some(true)
                || rrm.get("readyForGoalV14").and_then(OVal::as_bool) != Some(true)
                || rrm.get("readyForGoalV15").and_then(OVal::as_bool) != Some(true)
            {
                errors.push("matrix.runtimeReadiness flags must be true".into());
            }
            match (rrm.get("leanCompleteness"), decisions.get("leanCompleteness")) {
                (Some(rl), Some(dl)) if rl.is_obj() && oval_stable_equal(rl, dl) => {}
                _ => errors.push("matrix.runtimeReadiness.leanCompleteness differs from decisions".into()),
            }
            for stale in ["readyForGoalV13", "readyForGoalV12", "formalProofDebt"] {
                if rrm.has_key(stale) { errors.push(format!("matrix.runtimeReadiness.{stale} is stale")); }
            }
            for &f in &REFERENCE_PERFECT_ZERO_FIELDS {
                if rrm.get(f).is_some_and(|v| v.as_f64() != Some(0.0)) {
                    errors.push(format!("matrix.runtimeReadiness.{f} must be 0"));
                }
            }
        }
    }
}

fn fmt_kv_entries(obj: Option<&OVal>, sep: &str) -> String {
    obj.and_then(OVal::as_obj)
        .unwrap_or(&[])
        .iter()
        .map(|(k, v)| format!("{k} {}", v.js_to_string()))
        .collect::<Vec<_>>()
        .join(sep)
}

pub fn render_markdown(matrix: &OVal) -> String {
    let mut lines: Vec<String> = Vec::new();
    let md = matrix.get("metadata").unwrap_or(&OVal::Null);
    let c = md.get("counts").unwrap_or(&OVal::Null);
    let cm = c.get("matrix").unwrap_or(&OVal::Null);
    let lc = matrix.get("leanCompleteness").unwrap_or(&OVal::Null);
    let fa = matrix.get("formalAudit").unwrap_or(&OVal::Null);
    let fac = fa.get("counts").unwrap_or(&OVal::Null);
    let ro = matrix.get("runtimeOnly").unwrap_or(&OVal::Null);
    let roc = ro.get("counts").unwrap_or(&OVal::Null);
    let rom = roc.get("mismatch").unwrap_or(&OVal::Null);
    let roxw = ro.get("crosswalk").unwrap_or(&OVal::Null);
    let robl = ro.get("blocking").unwrap_or(&OVal::Null);
    let roet = ro.get("existingTests").unwrap_or(&OVal::Null);
    let roeo = roc.get("existingOracle").unwrap_or(&OVal::Null);
    let so = matrix.get("signOff").unwrap_or(&OVal::Null);
    let soc = so.get("counts").unwrap_or(&OVal::Null);
    let cs = c.get("conformanceStatus").unwrap_or(&OVal::Null);
    let ad = c.get("adapter").unwrap_or(&OVal::Null);
    let rs = c.get("refinementStatus").unwrap_or(&OVal::Null);
    let al = matrix.get("authorityLedger").unwrap_or(&OVal::Null);
    let alc = al.get("counts").unwrap_or(&OVal::Null);
    let pb = matrix.get("policyBoundary").unwrap_or(&OVal::Null);
    let sem_items = matrix.get("semanticItems").and_then(OVal::as_arr).unwrap_or(&[]);
    let rtos = matrix.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).unwrap_or(&[]);
    let tf = |v: &OVal, k: &str| if v.get(k).and_then(OVal::as_bool) == Some(true) { "true" } else { "false" };

    lines.push("# C4 Runtime Target Matrix".into());
    lines.push(String::new());
    lines.push(format!("> Goal: {}", get_str(matrix, "goal")));
    lines.push(format!(
        "> Status: **{}** · readyForRuntime: **{}** · readyForGoalV14: **{}** · readyForGoalV15: **{}** · leanCompleteness: **{}** · semanticUnresolved: **{}** · referenceLimitations: **{}** · dataGaps: **{}** · openUnresolvedDivergences: **{}** · referenceProofDebt: **{}** · explicitCeiling: **{}** · C4OutOfScope: **{}** · mediumConfidenceOpen: **{}** · modelSyncDebt: **{}** · date: {} · base: {} · branch: {}",
        get_str(matrix, "status"), tf(matrix, "readyForRuntime"), tf(matrix, "readyForGoalV14"), tf(matrix, "readyForGoalV15"),
        if lc.is_obj() { get_str(lc, "status") } else { "missing" },
        get_i64(matrix, "semanticUnresolved"), get_i64(matrix, "referenceLimitations"), get_i64(matrix, "dataGaps"),
        get_i64(matrix, "openUnresolvedDivergences"), get_i64(matrix, "referenceProofDebt"), get_i64(matrix, "explicitCeiling"),
        get_i64(matrix, "C4OutOfScope"), get_i64(matrix, "mediumConfidenceOpen"), get_i64(matrix, "modelSyncDebt"),
        get_str(md, "date"), get_str(md, "baseCommit"), get_str(md, "branch")
    ));
    lines.push(format!("> Generated by: {} (do not edit by hand; edit verification/c4/runtime-target-decisions.json and run --write).", get_str(md, "generatedBy")));
    lines.push(format!("> Public-safe: {}", get_str(md, "labelMappingNote")));
    let sn0 = md.get("sourceNotes").and_then(OVal::as_arr).and_then(|a| a.first()).and_then(OVal::as_str).unwrap_or("");
    lines.push(format!("> Sources: verification/c4/rule-registry.json, reference-divergences.json, citations.json, lean-depth-matrix.json, coverage-matrix.json, lean-assets.md, conformance/*, runtime-target-decisions.json, lean-completeness-matrix.json, lean-to-rust-handoff.json. {sn0}"));
    lines.push(String::new());
    lines.push("## 1. Summary counts".into());
    lines.push(String::new());
    lines.push("| Metric | Value |".into());
    lines.push("|---|---|".into());
    lines.push(format!("| Rules / domains | {} / {} |", get_i64(c, "rules"), get_i64(c, "domains")));
    lines.push(format!("| Rule rows by target class | {} |", fmt_kv_entries(cm.get("byTargetClass"), "; ")));
    lines.push(format!("| Rule rows by authority label | {} |", fmt_kv_entries(cm.get("byAuthorityLabel"), "; ")));
    lines.push(format!("| Rule rows by status | {} |", fmt_kv_entries(cm.get("byStatus"), "; ")));
    lines.push(format!("| Rule rows by confidence | {} |", fmt_kv_entries(cm.get("byConfidence"), "; ")));
    lines.push(format!("| Semantic items | {} (A1-A11) |", sem_items.len()));
    lines.push(format!(
        "| Reference-perfect zero fields | semanticUnresolved {} · referenceLimitations {} · dataGaps {} · openUnresolvedDivergences {} · referenceProofDebt {} · explicitCeiling {} · C4OutOfScope {} · mediumConfidenceOpen {} · modelSyncDebt {} |",
        get_i64(matrix, "semanticUnresolved"), get_i64(matrix, "referenceLimitations"), get_i64(matrix, "dataGaps"),
        get_i64(matrix, "openUnresolvedDivergences"), get_i64(matrix, "referenceProofDebt"), get_i64(matrix, "explicitCeiling"),
        get_i64(matrix, "C4OutOfScope"), get_i64(matrix, "mediumConfidenceOpen"), get_i64(matrix, "modelSyncDebt")
    ));
    lines.push(format!(
        "| Formal audit / runtime-equivalence obligations | formal gates pass: bridged {} ({} proven / {} runtime-equivalence / {} partial), refined {}; refinement none {} / proven {} / partial {} / runtime-equivalence {}; semantic blockers 0; Goal v15 one-pass clean-core runtime-equivalence obligations {} |",
        get_i64(fac, "bridgedRules"), get_i64(fac, "bridgedProven"), get_i64(fac, "bridgedRuntimeEquivalence"), get_i64(fac, "bridgedPartial"),
        get_i64(fac, "refinedRules"), get_i64(rs, "none"), get_i64(rs, "proven"), get_i64(rs, "partial"), get_i64(rs, "runtime-equivalence"), rtos.len()
    ));
    lines.push(format!("| Runtime-only mismatch | {} rules / {} vectors / {} new-finding |", get_i64(rom, "rules"), get_i64(rom, "vectors"), get_i64(rom, "newFindingRules")));
    lines.push(format!("| Conformance status | pass {} / fail {} / unsupported {} / not-executed {} |", get_i64(cs, "pass"), get_i64(cs, "fail"), get_i64(cs, "unsupported"), get_i64(cs, "not-executed")));
    lines.push(format!("| Adapter | handled {} / supported {} / pass {} / fail {} / unsupported {} |", get_i64(ad, "handled"), get_i64(ad, "supported"), get_i64(ad, "pass"), get_i64(ad, "fail"), get_i64(ad, "unsupported")));
    lines.push(format!("| Crosswalk | {} entries / {} explained runtime-lag / {} unsupported |", get_i64(roxw, "entryCount"), get_i64(roxw, "explainedRuntimeLagCount"), get_i64(roxw, "unsupportedCount")));
    lines.push(format!("| Blocking / existing tests | {} PASS / {}/{} tests |", get_i64(robl, "rules"), get_i64(roet, "tests"), get_i64(roet, "pass")));
    lines.push(format!("| Sign-off | lead-decided (userSignOffRequired={}); required {}; pending {}; signed-off {}; rejected {} |", tf(so, "userSignOffRequired"), get_i64(soc, "total"), get_i64(soc, "pending"), get_i64(soc, "signedOff"), get_i64(soc, "rejected")));
    lines.push(String::new());
    lines.push("## 1a. Lean completeness (Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization)".into());
    lines.push(String::new());
    lines.push(format!("- Status: **{}** (matrix `{}`); readyForGoalV15: **{}**; handoff pack `{}`; total rules {}.", get_str(lc, "status"), get_str(lc, "matrix"), tf(lc, "readyForGoalV15"), get_str(lc, "handoffPack"), get_i64(lc, "totalRules")));
    let lc_cls_sum: i64 = lc.get("classification").and_then(OVal::as_obj).unwrap_or(&[]).iter().map(|(_, v)| v.as_i64().unwrap_or(0)).sum();
    lines.push(format!("- Classification: {} (sum {} / 316).", fmt_kv_entries(lc.get("classification"), " · "), lc_cls_sum));
    lines.push(format!(
        "- Model proof coverage: {}; bridge coverage: {}.",
        lc.get("modelProofCoverage").map(format_js_json_compact).unwrap_or_else(|| "undefined".into()),
        lc.get("bridgeCoverage").map(format_js_json_compact).unwrap_or_else(|| "undefined".into())
    ));
    lines.push(format!(
        "- Bridges: bridged {} ({} proven + {} runtime-equivalence); refined {}; C4Spec audits {}; C4Refinement audits {} across {} modules; rule theorem claims {}.",
        get_i64(lc, "bridgedRules"), get_i64(lc, "bridgedProven"), get_i64(lc, "bridgedRuntimeEquivalence"), get_i64(lc, "refinedRules"),
        get_i64(lc, "c4SpecAudits"), get_i64(lc, "c4RefinementAudits"), get_i64(lc, "refinementModules"), get_i64(lc, "ruleTheoremClaims")
    ));
    let rto_cov_str = lc.get("rtoCoverage").filter(|v| v.is_obj()).map(|rc| format!("{} groups / {} rule ids", get_i64(rc, "rtoGroups"), get_i64(rc, "ruleIds"))).unwrap_or_else(|| "missing".into());
    lines.push(format!("- Gates: pureLeanGapsRemaining **{}**; p3Closed **{}**; fakeBridges **{}**; RTO coverage {rto_cov_str}.", get_i64(lc, "pureLeanGapsRemaining"), get_i64(lc, "p3Closed"), get_i64(lc, "fakeBridges")));
    lines.push(String::new());
    lines.push("## 2. Target classes, authority labels, statuses".into());
    lines.push(String::new());
    for k in TARGET_CLASSES { lines.push(format!("- **{k}** — {}", md.get("targetClasses").map(|o| get_str(o, k)).unwrap_or(""))); }
    lines.push(String::new());
    for k in AUTHORITY_LABELS { lines.push(format!("- **{k}** — {}", md.get("authorityLabels").map(|o| get_str(o, k)).unwrap_or(""))); }
    lines.push(String::new());
    for k in STATUSES { lines.push(format!("- **{k}** — {}", md.get("statusValues").map(|o| get_str(o, k)).unwrap_or(""))); }
    lines.push(String::new());
    lines.push("## 3. Sign-off".into());
    lines.push(String::new());
    lines.push("Lead-decided sign-off: userSignOffRequired=false; every sign-off item is signed-off by lead.".into());
    lines.push(String::new());
    lines.push("| Id | Scope | Status | Decision | Rationale |".into());
    lines.push("|---|---|---|---|---|".into());
    for i in so.get("items").and_then(OVal::as_arr).unwrap_or(&[]) {
        lines.push(format!("| {} | {} | {} | {} | {} |", escape_md(get_str(i, "id")), escape_md(get_str(i, "scope")), escape_md(get_str(i, "status")), escape_md(get_str(i, "decision")), escape_md(get_str(i, "rationale"))));
    }
    lines.push(String::new());
    lines.push("## 4. Authority ledger (A11)".into());
    lines.push(String::new());
    lines.push(format!("- Citations: **{}** (all public https); kinds: {}.", get_i64(alc, "citations"), fmt_kv_entries(alc.get("citationKinds"), ", ")));
    let al_mc = alc.get("modelCorrections").unwrap_or(&OVal::Null);
    lines.push(format!(
        "- Reference divergences: **{}** across {} rules / {} decisions; model corrections: {} decisions / {} rules; oracle vectors: {} files / {} vectors.",
        get_i64(alc, "divergences"), get_i64(alc, "rulesWithDivergences"), get_i64(alc, "decisions"),
        get_i64(al_mc, "decisions"), get_i64(al_mc, "rulesWithDecision"), get_i64(alc, "oracleVectorFiles"), get_i64(alc, "oracleVectors")
    ));
    lines.push(format!("- Rules by authority: {}; unlabelled: 0.", fmt_kv_entries(alc.get("rulesByAuthorityLabel"), "; ")));
    let int_rids: Vec<&str> = al.get("internalCanonicalRuleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).collect();
    lines.push(format!("- Internal canonical rules ({}): {}", int_rids.len(), int_rids.join(", ")));
    lines.push(format!("- Evidence hierarchy: {}", al.get("authorityPolicy").map(|p| get_str(p, "summary")).unwrap_or("")));
    lines.push(format!("- Public-safe mapping: {}", get_str(al, "labelMappingNote")));
    lines.push(String::new());
    lines.push("### Decision register (29)".into());
    lines.push(String::new());
    lines.push("| Decision | Topic | Issue | Rules |".into());
    lines.push("|---|---|---|---|".into());
    for d in al.get("decisionRegister").and_then(OVal::as_arr).unwrap_or(&[]) {
        let rstr = d.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|r| escape_md(r.as_str().unwrap_or(""))).collect::<Vec<_>>().join(", ");
        let iss = d.get("issue").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or("—");
        lines.push(format!("| {} | {} | {} | {rstr} |", escape_md(get_str(d, "id")), escape_md(get_str(d, "topic")), escape_md(iss)));
    }
    lines.push(String::new());
    lines.push("## 5. Policy boundary (A10) and scope rulings (A7)".into());
    lines.push(String::new());
    for (heading, key, fallback_so) in [
        ("### A10 L2Solo policy/extensions boundary", "items", "A10"),
        ("### A7 scope rulings", "scopeRulings", "A7"),
    ] {
        lines.push(heading.into());
        lines.push(String::new());
        lines.push("| Component | Classification | Target class | Status | Recommendation | Related rules / scope | Sign-off |".into());
        lines.push("|---|---|---|---|---|---|---|".into());
        for it in pb.get(key).and_then(OVal::as_arr).unwrap_or(&[]) {
            let mut rids: Vec<String> = it.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(escape_md)).collect();
            rids.extend(it.get("relatedRuleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(escape_md)));
            let cls = it.get("classification").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or("—");
            let rec = it.get("recommendation").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or("—");
            let sof = it.get("signOffRef").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or(fallback_so);
            lines.push(format!("| {} | {} | {} | {} | {} | {} | {} |", escape_md(get_str(it, "title")), escape_md(cls), escape_md(get_str(it, "targetClass")), escape_md(get_str(it, "status")), escape_md(rec), rids.join(", "), escape_md(sof)));
        }
        lines.push(String::new());
    }
    lines.push("## 6. Semantic/scope items A1-A11".into());
    lines.push(String::new());
    for item in sem_items {
        lines.push(format!("### {} — {}", get_str(item, "id"), get_str(item, "title")));
        lines.push(String::new());
        lines.push(format!("- **Target / authority / status / confidence**: {} / {} / {} / {}", get_str(item, "targetClass"), get_str(item, "authorityLabel"), get_str(item, "status"), get_str(item, "evidenceConfidence")));
        lines.push(format!("- **Canonical rule or default**: {}", get_str(item, "canonicalRuleOrDefault")));
        lines.push(format!("- **Public divergence**: {}", get_str(item, "publicDivergence")));
        lines.push(format!("- **Runtime expectation (Goal v15)**: {}", get_str(item, "runtimeExpectation")));
        let hi = item.get("handoffIssue").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or("—");
        let oi = item.get("openIssue").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or("—");
        let his: Vec<&str> = item.get("handoffIssues").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).collect();
        let hi_tail = if his.is_empty() { String::new() } else { format!("; handoff issues: {}", his.join(", ")) };
        lines.push(format!("- **Handoff / open issue**: {hi} / {oi}{hi_tail}"));
        let rids: Vec<&str> = item.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).collect();
        let rrids: Vec<&str> = item.get("relatedRuleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).collect();
        let r_head = if rids.is_empty() { "—".to_string() } else { rids.join(", ") };
        let r_tail = if rrids.is_empty() { String::new() } else { format!("; related: {}", rrids.join(", ")) };
        lines.push(format!("- **Rules**: {r_head}{r_tail}"));
        lines.push(format!("- **Evidence**: {}", get_str(item, "evidence")));
        let sof_tail = item.get("signOffRef").and_then(OVal::as_str).filter(|s| !s.is_empty()).map(|s| format!(" · sign-off: {s}")).unwrap_or_default();
        lines.push(format!("- **Public-safe note**: {}{sof_tail}", get_str(item, "publicSafeNote")));
        lines.push(String::new());
        let comps = item.get("components").and_then(OVal::as_arr).unwrap_or(&[]);
        if !comps.is_empty() {
            lines.push("| Component | Target class | Authority | Status | Rules | Related | Runtime expectation |".into());
            lines.push("|---|---|---|---|---|---|---|".into());
            for comp in comps {
                let cr = comp.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(escape_md)).collect::<Vec<_>>().join(", ");
                let crr = comp.get("relatedRuleIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(escape_md)).collect::<Vec<_>>().join(", ");
                let crt = comp.get("runtimeExpectation").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or_else(|| get_str(item, "runtimeExpectation"));
                lines.push(format!("| {} | {} | {} | {} | {cr} | {crr} | {} |", escape_md(get_str(comp, "componentId")), escape_md(get_str(comp, "targetClass")), escape_md(get_str(comp, "authorityLabel")), escape_md(get_str(comp, "status")), escape_md(crt)));
            }
            lines.push(String::new());
        }
    }
    lines.push("## 7. Formal audit and Goal v15 one-pass clean-core runtime-equivalence obligations (separate from the reference target)".into());
    lines.push(String::new());
    lines.push(format!("- {}; referenceProofDebt: **0**; semantic blockers: 0.", get_str(fa, "status")));
    lines.push(format!("- Counts: bridged {} ({} proven / {} partial); refined {}; C4Spec audits {}; C4Refinement audits {} across {} modules; rule theorem claims {}.", get_i64(fac, "bridgedRules"), get_i64(fac, "bridgedProven"), get_i64(fac, "bridgedPartial"), get_i64(fac, "refinedRules"), get_i64(fac, "c4SpecAudits"), get_i64(fac, "c4RefinementAudits"), get_i64(fac, "refinementModules"), get_i64(fac, "ruleTheoremClaims")));
    lines.push("- Gates: zero warnings; standard axioms only; no sorry/admit; no fake bridge; partial-to-proven drift 0.".into());
    lines.push(format!("- Runtime-equivalence obligations ({}) are Goal v15 one-pass clean-core runtime proof obligations; they are not reference limitations or reference proof debt.", rtos.len()));
    lines.push(String::new());
    lines.push(format!("### Runtime-equivalence obligations ({})", rtos.len()));
    lines.push(String::new());
    lines.push("| Id | Group | Scope | Goal | Rules | Obligation | Closure | Handoff issues | Semantic items |".into());
    lines.push("|---|---|---|---|---|---|---|---|---|".into());
    for ob in rtos {
        let j = |k: &str| ob.get(k).and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(escape_md)).collect::<Vec<_>>().join(", ");
        lines.push(format!("| {} | {} | {} | {} | {} | {} | {} | {} | {} |", escape_md(get_str(ob, "id")), escape_md(get_str(ob, "group")), escape_md(get_str(ob, "scope")), escape_md(get_str(ob, "goal")), j("ruleIds"), escape_md(get_str(ob, "obligation")), escape_md(get_str(ob, "closure")), j("handoffIssues"), j("semanticItemIds")));
    }
    lines.push(String::new());
    lines.push("## 8. Runtime-only lag and conformance handoff (Goal v15)".into());
    lines.push(String::new());
    lines.push(format!("- {}", get_str(ro, "zeroNewFindingStatement")));
    let rocs = roc.get("conformanceStatus").unwrap_or(&OVal::Null);
    lines.push(format!("- Mismatch: {} rules / {} vectors / {} new-finding; conformance: pass {} / fail {} / unsupported {} / not-executed {}.", get_i64(rom, "rules"), get_i64(rom, "vectors"), get_i64(rom, "newFindingRules"), get_i64(rocs, "pass"), get_i64(rocs, "fail"), get_i64(rocs, "unsupported"), get_i64(rocs, "not-executed")));
    let road = roc.get("adapter").unwrap_or(&OVal::Null);
    lines.push(format!("- Adapter: handled {} / supported {}; existing-oracle executed {} / file-level {}; union {}..{} / {} ({}%).", get_i64(road, "handled"), get_i64(road, "supported"), get_i64(roeo, "executed"), get_i64(roeo, "fileLevel"), get_i64(roeo, "unionLower"), get_i64(roeo, "unionUpper"), get_i64(roeo, "unionTotal"), roeo.get("unionPct").map(OVal::js_to_string).unwrap_or_default()));
    let exp_lag_s = roxw.get("explainedLagRules").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).collect::<Vec<_>>().join(", ");
    lines.push(format!("- Crosswalk: {} entries / {} explained runtime-lag / {} unsupported; explained runtime-lag rules: {exp_lag_s}.", get_i64(roxw, "entryCount"), get_i64(roxw, "explainedRuntimeLagCount"), get_i64(roxw, "unsupportedCount")));
    lines.push(format!("- Blocking: {} {}; existing tests: {}/{} pass (fail {}).", get_i64(robl, "rules"), get_str(robl, "status"), get_i64(roet, "tests"), get_i64(roet, "pass"), get_i64(roet, "fail")));
    lines.push(format!("- Handoff status rows: runtime-handoff {}; data-handoff 0 (eliminated; dataGaps=0).", get_i64(ro, "runtimeHandoffRuleCount")));
    let ro_src = ro.get("sources").unwrap_or(&OVal::Null);
    lines.push(format!("- Sources: {}. {}", get_str(ro_src, "mismatch"), get_str(ro_src, "note")));
    lines.push(String::new());
    let mm_arr = ro.get("mismatchRules").and_then(OVal::as_arr).unwrap_or(&[]);
    lines.push(format!("### Mismatch rules ({})", mm_arr.len()));
    lines.push(String::new());
    lines.push("| Rule | Domain | Vectors | Vector names | Divergence refs | Handoff issue | Runtime expectation |".into());
    lines.push("|---|---|---|---|---|---|---|".into());
    for m in mm_arr {
        let vn = m.get("vectorNames").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).collect::<Vec<_>>().join(", ");
        let dr = m.get("divergenceRefs").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).collect::<Vec<_>>().join(", ");
        let hi = m.get("handoffIssue").and_then(OVal::as_str).filter(|s| !s.is_empty()).unwrap_or("—");
        lines.push(format!("| {} | {} | {} | {} | {} | {} | {} |", escape_md(get_str(m, "ruleId")), escape_md(get_str(m, "domain")), get_i64(m, "mismatchCount"), escape_md(&vn), escape_md(&dr), escape_md(hi), escape_md(get_str(m, "runtimeExpectation"))));
    }
    lines.push(String::new());
    let hig = ro.get("runtimeOnlyHandoffIssues").and_then(OVal::as_arr).unwrap_or(&[]);
    lines.push(format!("### Runtime-only handoff issue groups ({})", hig.len()));
    lines.push(String::new());
    lines.push("| Issue | Rules | Mismatch vectors |".into());
    lines.push("|---|---|---|".into());
    for g in hig {
        let rs = g.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(|v| v.as_str().map(escape_md)).collect::<Vec<_>>().join(", ");
        lines.push(format!("| {} | {rs} | {} |", escape_md(get_str(g, "issue")), get_i64(g, "mismatchVectorCount")));
    }
    lines.push(String::new());
    lines.push("### Not-executed buckets".into());
    lines.push(String::new());
    let ne = ro.get("notExecuted").unwrap_or(&OVal::Null);
    lines.push(format!("- Not-executed: {}; by class: {}; by handoff priority: {}.", get_i64(ne, "count"), fmt_kv_entries(ne.get("byClass"), ", "), fmt_kv_entries(ne.get("byHandoffPriority"), ", ")));
    lines.push(format!("- Handoff priority: {}.", fmt_kv_entries(roc.get("handoffPriority"), ", ")));
    lines.push(String::new());
    lines.push("## 9. Reference-perfect zero fields and model-sync closure".into());
    lines.push(String::new());
    let zf_str = REFERENCE_PERFECT_ZERO_FIELDS.iter().map(|f| format!("{f} {}", get_i64(matrix, f))).collect::<Vec<_>>().join(" · ");
    lines.push(format!("- Zero fields: {zf_str} (all 0; rejected non-zero)."));
    lines.push("- Model-sync debt: **0** (MSD-01/02/03 resolved in Goal v11; history in verification docs, not an open target).".into());
    lines.push("- Data-handoff is eliminated: dataGaps=0; runtime loading/DB work remains runtime-handoff for Goal v15 one-pass clean-core runtime.".into());
    lines.push(String::new());
    lines.push("## 10. Rule matrix (all 316 rules, 8 domains)".into());
    lines.push(String::new());
    let all_rules = matrix.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    for dom in matrix.get("domains").and_then(OVal::as_arr).unwrap_or(&[]) {
        let did = get_str(dom, "id");
        lines.push(format!("### {did} — {} ({} rules)", get_str(dom, "name"), get_i64(dom, "ruleCount")));
        lines.push(String::new());
        lines.push(format!("Target class: {} · Status: {}", fmt_kv_entries(dom.get("byTargetClass"), "; "), fmt_kv_entries(dom.get("byStatus"), "; ")));
        lines.push(String::new());
        lines.push("| Rule | Target class | Authority | Status | Conf | Formal status | Canonical target or default | Public divergence | Runtime expectation (Goal v15) | Issues |".into());
        lines.push("|---|---|---|---|---|---|---|---|---|---|".into());
        for row in all_rules.iter().filter(|r| get_str(r, "domain") == did) {
            let f = row.get("formalStatus").unwrap_or(&OVal::Null);
            let formal = format!(
                "{} / {} / ref:{} / depth {}→{} / oracle {} / {} / {} / gap:{}",
                get_str(f, "classification"), get_str(f, "leanStatus"), get_str(f, "refinementStatus"),
                f.get("depthLevel").map(OVal::js_to_string).unwrap_or_else(|| "null".into()),
                f.get("depthTarget").map(OVal::js_to_string).unwrap_or_else(|| "null".into()),
                get_i64(f, "oracleVectorCount"), get_str(f, "conformanceClass"), get_str(f, "conformanceStatus"), get_str(f, "gapStatus")
            );
            let irs = row.get("issueRefs").and_then(OVal::as_arr).unwrap_or(&[]);
            let issues = if irs.is_empty() {
                "—".to_string()
            } else {
                irs.iter().filter_map(|u| u.as_str().and_then(issue_num).map(|n| format!("#{n}"))).collect::<Vec<_>>().join(", ")
            };
            let hi = row.get("handoffIssue").and_then(OVal::as_str).filter(|s| !s.is_empty());
            let oi = row.get("openIssue").and_then(OVal::as_str).filter(|s| !s.is_empty());
            let iss_tail = if hi.is_some() || oi.is_some() {
                format!("; handoff {}; open {}", escape_md(hi.unwrap_or("—")), escape_md(oi.unwrap_or("—")))
            } else {
                String::new()
            };
            let pd = row.get("publicDivergence").unwrap_or(&OVal::Null);
            let dids: Vec<&str> = pd.get("divergenceIds").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter_map(OVal::as_str).collect();
            let pd_ids = if dids.is_empty() { String::new() } else { format!(": {}", dids.join(", ")) };
            let pd_str = format!("{} ({}){pd_ids} — {}", get_str(pd, "status"), get_i64(pd, "count"), get_str(pd, "summary"));
            lines.push(format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {}{iss_tail} |",
                escape_md(get_str(row, "ruleId")), escape_md(get_str(row, "targetClass")), escape_md(get_str(row, "authorityLabel")),
                escape_md(get_str(row, "status")), escape_md(get_str(row, "evidenceConfidence")), escape_md(&formal),
                escape_md(get_str(row, "canonicalRuleOrDefault")), escape_md(&pd_str), escape_md(get_str(row, "runtimeExpectation")), escape_md(&issues)
            ));
        }
        lines.push(String::new());
    }
    lines.push("---".into());
    lines.push("Generated from verification/c4/runtime-target-decisions.json and authoritative reference sources. Do not hand-edit this file; run node verification/c4/check-runtime-target-matrix.mjs --write.".into());
    lines.push(String::new());
    lines.join("\n")
}

#[derive(Clone, Debug)]
pub struct MatrixRunResult {
    pub ok: bool,
    pub errors: Vec<String>,
    pub notes: Vec<String>,
    pub output_json: String,
}

pub fn run_dump_counts(root: &Path) -> MatrixRunResult {
    let mut errors = Vec::new();
    let Some(s) = load_sources(root, &mut errors) else {
        return MatrixRunResult { ok: false, errors, notes: Vec::new(), output_json: String::new() };
    };
    let Some(counts) = validate_sources(&s, &mut errors) else {
        return MatrixRunResult { ok: false, errors, notes: Vec::new(), output_json: String::new() };
    };
    MatrixRunResult {
        ok: true,
        errors,
        notes: Vec::new(),
        output_json: format_js_json(&counts),
    }
}

pub fn check_matrix_in_memory(
    s: &Sources,
    decisions: &OVal,
    decisions_text: &str,
    lc_inputs: &LeanInputs,
    committed: Option<&OVal>,
    committed_text: &str,
    md_text: Option<&str>,
) -> Vec<String> {
    let mut errors = Vec::new();
    let counts = validate_sources(s, &mut errors);
    validate_decisions(decisions, s, &mut errors);
    let (lc_sum, rto_cov) = validate_lc_inputs(lc_inputs, s, decisions, counts.as_ref(), &mut errors);
    if let Some(c) = &counts {
        validate_lc_metadata(decisions.get("leanCompleteness"), c, lc_sum.as_ref(), &rto_cov, &mut errors);
        if let Some(bc) = decisions.get("baselineCounts") {
            compare_baseline(bc, Some(c), "baselineCounts", &mut errors);
        }
    }
    let expected = counts.as_ref().map(|c| build_matrix(s, decisions, c, &mut errors));
    if let (Some(cm), Some(c)) = (committed, counts.as_ref()) {
        validate_matrix_shape(cm, s, decisions, c, &mut errors, lc_sum.as_ref());
    }
    if let Some(c) = counts.as_ref() {
        validate_lc_gate(expected.as_ref().or(committed), decisions, c, lc_inputs, lc_sum.as_ref(), &rto_cov, &mut errors);
    }
    if let (Some(exp), Some(cm)) = (&expected, committed) {
        if !oval_stable_equal(exp, cm) {
            let d = first_diff(exp, cm, "matrix").unwrap_or_else(|| "content differs".into());
            errors.push(format!("runtime-target-matrix.json is stale/drifted: {d}"));
        }
        let exp_md = render_markdown(exp);
        if super::contains_word(&exp_md, "undefined") {
            errors.push("runtime-target-matrix.md rendered text contains undefined".into());
        }
        if let Some(mt) = md_text {
            if mt != exp_md {
                errors.push("runtime-target-matrix.md is stale/drifted from authoritative sources".into());
            }
            scan_forbidden_text(mt, MATRIX_MD, &mut errors);
        }
        scan_forbidden_text(committed_text, MATRIX_JSON, &mut errors);
        scan_forbidden_text(decisions_text, DECISIONS_JSON, &mut errors);
    }
    errors
}

pub fn run_write(root: &Path) -> MatrixRunResult {
    let mut errors = Vec::new();
    let mut notes = Vec::new();
    let Some(s) = load_sources(root, &mut errors) else {
        return MatrixRunResult { ok: false, errors, notes, output_json: String::new() };
    };
    let counts = validate_sources(&s, &mut errors);
    let dec_path = root.join(DECISIONS_JSON);
    let dec_text = match read_text(&dec_path) {
        Ok(t) => t,
        Err(e) => {
            errors.push(format!("{DECISIONS_JSON}: {e}"));
            return MatrixRunResult { ok: false, errors, notes, output_json: String::new() };
        }
    };
    let decisions = match super::parse_ordered_json(&dec_text) {
        Ok(v) => v,
        Err(e) => {
            errors.push(format!("{DECISIONS_JSON}: invalid JSON: {e}"));
            return MatrixRunResult { ok: false, errors, notes, output_json: String::new() };
        }
    };
    let lc_inputs = read_lean_inputs(root);
    let Some(c) = counts else {
        return MatrixRunResult { ok: false, errors, notes, output_json: String::new() };
    };
    let dec = decisions;
    validate_decisions(&dec, &s, &mut errors);
    let (lc_sum, rto_cov) = validate_lc_inputs(&lc_inputs, &s, &dec, Some(&c), &mut errors);
    validate_lc_metadata(dec.get("leanCompleteness"), &c, lc_sum.as_ref(), &rto_cov, &mut errors);
    if let Some(bc) = dec.get("baselineCounts") { compare_baseline(bc, Some(&c), "baselineCounts", &mut errors); }
    let matrix = build_matrix(&s, &dec, &c, &mut errors);
    let mut json_text = format_js_json(&matrix);
    json_text.push('\n');
    let md_text = render_markdown(&matrix);
    scan_forbidden_text(&json_text, MATRIX_JSON, &mut errors);
    scan_forbidden_text(&md_text, MATRIX_MD, &mut errors);
    scan_forbidden_text(&dec_text, DECISIONS_JSON, &mut errors);
    validate_matrix_shape(&matrix, &s, &dec, &c, &mut errors, lc_sum.as_ref());
    validate_lc_gate(Some(&matrix), &dec, &c, &lc_inputs, lc_sum.as_ref(), &rto_cov, &mut errors);
    if errors.is_empty() {
        if let Err(e) = write_text(&root.join(MATRIX_JSON), &json_text) { errors.push(e); }
        if let Err(e) = write_text(&root.join(MATRIX_MD), &md_text) { errors.push(e); }
        notes.push(format!("wrote {MATRIX_JSON} ({} bytes), {MATRIX_MD} ({} bytes)", json_text.len(), md_text.len()));
    }
    MatrixRunResult { ok: errors.is_empty(), errors, notes, output_json: String::new() }
}

pub fn run_check(root: &Path) -> MatrixRunResult {
    let mut errors = Vec::new();
    let Some(s) = load_sources(root, &mut errors) else {
        return MatrixRunResult { ok: false, errors, notes: Vec::new(), output_json: String::new() };
    };
    let dec_text = match read_text(&root.join(DECISIONS_JSON)) {
        Ok(t) => t,
        Err(e) => {
            errors.push(format!("{DECISIONS_JSON}: {e}"));
            return MatrixRunResult { ok: false, errors, notes: Vec::new(), output_json: String::new() };
        }
    };
    let decisions = match super::parse_ordered_json(&dec_text) {
        Ok(v) => v,
        Err(e) => {
            errors.push(format!("{DECISIONS_JSON}: invalid JSON: {e}"));
            return MatrixRunResult { ok: false, errors, notes: Vec::new(), output_json: String::new() };
        }
    };
    let lc_inputs = read_lean_inputs(root);
    let committed_text = match read_text(&root.join(MATRIX_JSON)) {
        Ok(t) => t,
        Err(e) => {
            errors.push(format!("{MATRIX_JSON}: missing: {e}"));
            String::new()
        }
    };
    let committed = if committed_text.is_empty() {
        None
    } else {
        match super::parse_ordered_json(&committed_text) {
            Ok(v) => Some(v),
            Err(e) => {
                errors.push(format!("{MATRIX_JSON}: invalid JSON: {e}"));
                None
            }
        }
    };
    let md_text = match read_text(&root.join(MATRIX_MD)) {
        Ok(t) => Some(t),
        Err(e) => {
            errors.push(format!("{MATRIX_MD}: missing: {e}"));
            None
        }
    };
    let mut chk_errors = check_matrix_in_memory(
        &s,
        &decisions,
        &dec_text,
        &lc_inputs,
        committed.as_ref(),
        &committed_text,
        md_text.as_deref(),
    );
    errors.append(&mut chk_errors);
    let notes = if errors.is_empty() {
        vec!["matrix drift guard OK: 316 rules / 8 domains / A1-A11 / reference-perfect / all zero fields 0 / readyForGoalV14 + readyForGoalV15 / leanCompleteness / 10 RTO groups / 273 rule ids / runtimeEquivalenceObligations / formalAudit / runtimeOnly / lead-decided sign-off".into()]
    } else {
        Vec::new()
    };
    MatrixRunResult { ok: errors.is_empty(), errors, notes, output_json: String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_coverage_object_strict_bidirectional_and_int_uint_parity() {
        let exp = OVal::obj_from(vec![
            ("totalRules", OVal::UInt(316)),
            ("pct", OVal::Int(100)),
            ("bridgeClaimAccounting", OVal::Int(7)),
        ]);
        let same_int = OVal::obj_from(vec![
            ("totalRules", OVal::Int(316)),
            ("pct", OVal::UInt(100)),
            ("bridgeClaimAccounting", OVal::UInt(7)),
        ]);
        let mut errs = Vec::new();
        compare_coverage_object(&same_int, &exp, &[], "cov", &mut errs);
        assert!(errs.is_empty(), "Int/UInt parity should pass: {errs:?}");

        // Allowed matrix-only omission passes for bridgeCoverage, fails for modelProofCoverage.
        let without_matrix_only = OVal::obj_from(vec![
            ("totalRules", OVal::Int(316)),
            ("pct", OVal::Int(100)),
        ]);
        let mut bc_errs = Vec::new();
        compare_coverage_object(&without_matrix_only, &exp, &BRIDGE_COVERAGE_MATRIX_ONLY_KEYS, "bridgeCoverage", &mut bc_errs);
        assert!(bc_errs.is_empty(), "allowed omission should pass: {bc_errs:?}");
        let mut mp_errs = Vec::new();
        compare_coverage_object(&without_matrix_only, &exp, &[], "modelProofCoverage", &mut mp_errs);
        assert!(mp_errs.iter().any(|e| e.contains("missing required key")), "expected rejection for modelProofCoverage: {mp_errs:?}");

        // 1-key stub {"totalRules": 316} must be rejected for BOTH modelProofCoverage and bridgeCoverage.
        let stub = OVal::obj_from(vec![("totalRules", OVal::Int(316))]);
        for (label, omitted) in [
            ("modelProofCoverage", &[][..]),
            ("bridgeCoverage", &BRIDGE_COVERAGE_MATRIX_ONLY_KEYS[..]),
        ] {
            let mut s_errs = Vec::new();
            compare_coverage_object(&stub, &exp, omitted, label, &mut s_errs);
            assert!(s_errs.iter().any(|e| e.contains("pct missing required key")), "{label} must reject 1-key stub: {s_errs:?}");
        }

        for bad in [
            OVal::obj(),
            OVal::Null,
            OVal::obj_from(vec![("other", OVal::Int(1))]),
            OVal::obj_from(vec![("totalRules", OVal::Int(316)), ("pct", OVal::Int(100)), ("bridgeClaimAccounting", OVal::Int(7)), ("extra", OVal::Int(1))]),
        ] {
            let mut e = Vec::new();
            compare_coverage_object(&bad, &exp, &[], "cov", &mut e);
            assert!(!e.is_empty(), "expected rejection for {bad:?}");
        }
    }

    #[test]
    fn validate_lc_metadata_catches_missing_and_extra_fields() {
        let counts = OVal::obj_from(vec![
            ("rules", OVal::Int(316)),
            ("bridgedRules", OVal::Int(10)),
            ("bridgedProven", OVal::Int(10)),
            ("refinedRules", OVal::Int(10)),
            ("formal", OVal::obj_from(vec![
                ("bridgedRuntimeEquivalence", OVal::Int(0)),
                ("c4SpecAudits", OVal::Int(1)),
                ("c4RefinementAudits", OVal::Int(1)),
                ("refinementModules", OVal::Int(1)),
                ("ruleTheoremClaims", OVal::Int(1)),
            ])),
        ]);
        let rto_cov = RtoCoverage {
            rto_groups: 10,
            rule_ids: (0..273).map(|i| format!("r.{i}")).collect(),
        };
        let make_lc = |bnb: OVal| OVal::obj_from(vec![
            ("status", OVal::str("lean-complete")),
            ("matrix", OVal::str(LEAN_COMPLETENESS_MATRIX)),
            ("handoffPack", OVal::str(HANDOFF_PACK)),
            ("totalRules", OVal::Int(316)),
            ("leanModelComplete", OVal::Int(299)),
            ("bridgeableNow", OVal::Int(6)),
            ("bridgeableNowBridged", bnb),
            ("unbridgedBridgeableNow", OVal::Int(0)),
            ("runtimeDependentBridge", OVal::Int(5)),
            ("policy", OVal::Int(5)),
            ("classification", OVal::obj_from(vec![
                ("lean-model-complete", OVal::Int(300)),
                ("bridgeable-now", OVal::Int(6)),
                ("runtime-dependent-bridge", OVal::Int(5)),
                ("policy", OVal::Int(5)),
                ("bogus-extra", OVal::Int(0)),
            ])),
            ("modelProofCoverage", OVal::obj()),
            ("bridgeCoverage", OVal::Null),
            ("bridgedRules", OVal::Int(10)),
            ("bridgedProven", OVal::Int(10)),
            ("bridgedRuntimeEquivalence", OVal::Int(0)),
            ("refinedRules", OVal::Int(10)),
            ("c4SpecAudits", OVal::Int(1)),
            ("c4RefinementAudits", OVal::Int(1)),
            ("refinementModules", OVal::Int(1)),
            ("ruleTheoremClaims", OVal::Int(1)),
            ("pureLeanGapsRemaining", OVal::Int(0)),
            ("p3Closed", OVal::Int(3)),
            ("fakeBridges", OVal::Int(0)),
            ("rtoGroups", OVal::Int(9)),
            ("rtoRuleIds", OVal::Int(272)),
            ("rtoCoverage", OVal::Int(10)),
            ("nonRtoResiduals", OVal::Arr(vec![OVal::str("")])),
            ("readyForGoalV15", OVal::Bool(true)),
        ]);
        let mut errs = Vec::new();
        validate_lc_metadata(Some(&make_lc(OVal::Int(5))), &counts, None, &rto_cov, &mut errs);
        for needle in [
            "unsupported key bogus-extra",
            "leanModelComplete disagrees",
            "bridgeableNowBridged + unbridgedBridgeableNow",
            "rtoGroups must be 10",
            "rtoRuleIds must be 273",
            "rtoCoverage must be an object",
            "nonRtoResiduals entries must be non-empty strings",
            "modelProofCoverage must be a number or object",
            "bridgeCoverage is required",
        ] {
            assert!(errs.iter().any(|e| e.contains(needle)), "missing '{needle}' in {errs:?}");
        }
        // Null and string bridgeableNowBridged must be explicitly rejected, not skipped.
        for bad_bnb in [OVal::Null, OVal::str("0")] {
            let mut be = Vec::new();
            validate_lc_metadata(Some(&make_lc(bad_bnb.clone())), &counts, None, &rto_cov, &mut be);
            assert!(
                be.iter().any(|e| e.contains("bridgeableNowBridged must be a non-negative integer")),
                "missing non-negative integer error for {bad_bnb:?}: {be:?}"
            );
        }
        // Overflow guard: i64::MAX + 1 in classification sum must not panic.
        let mut ov_lc = make_lc(OVal::Int(i64::MAX));
        ov_lc.set("unbridgedBridgeableNow", OVal::Int(1));
        ov_lc.set("classification", OVal::obj_from(vec![
            ("lean-model-complete", OVal::Int(i64::MAX)),
            ("bridgeable-now", OVal::Int(10)),
            ("runtime-dependent-bridge", OVal::Int(0)),
            ("policy", OVal::Int(0)),
        ]));
        let mut ov_errs = Vec::new();
        validate_lc_metadata(Some(&ov_lc), &counts, None, &rto_cov, &mut ov_errs);
        assert!(ov_errs.iter().any(|e| e.contains("classification sum")), "expected sum error: {ov_errs:?}");
        assert!(ov_errs.iter().any(|e| e.contains("bridgeableNowBridged + unbridgedBridgeableNow")), "expected checked_add error: {ov_errs:?}");
    }

    #[test]
    fn run_write_and_check_report_corrupt_decisions_json() {
        let dir = crate::c4_checks::create_temp_dir("rtm-corrupt").expect("temp dir");
        for rel in [
            "verification/c4/rule-registry.json",
            "verification/c4/reference-divergences.json",
            "verification/c4/citations.json",
            "verification/c4/lean-depth-matrix.json",
            "verification/c4/coverage-matrix.json",
            "verification/c4/conformance/mapping.json",
            "verification/c4/conformance/model-corrections.json",
            "verification/c4/conformance/conformance-report.json",
            "verification/c4/conformance/adapter-results.json",
            "verification/c4/conformance/divergence-crosswalk.json",
            "verification/c4/conformance/blocking-rules.json",
            "verification/c4/conformance/existing-test-results.json",
        ] {
            write_text(&dir.join(rel), "{}").expect("seed json");
        }
        write_text(&dir.join("verification/c4/lean-assets.md"), "").expect("seed lean-assets");

        // Missing DECISIONS_JSON must fail explicitly naming DECISIONS_JSON.
        let wm = run_write(&dir);
        assert!(!wm.ok && wm.errors.iter().any(|e| e.contains(DECISIONS_JSON)), "missing write errs: {:?}", wm.errors);
        let cm = run_check(&dir);
        assert!(!cm.ok && cm.errors.iter().any(|e| e.contains(DECISIONS_JSON)), "missing check errs: {:?}", cm.errors);

        // Corrupt JSON DECISIONS_JSON must fail with explicit invalid JSON diagnostic.
        write_text(&dir.join(DECISIONS_JSON), "{not-valid-json").expect("write corrupt decisions");
        let wc = run_write(&dir);
        assert!(!wc.ok && wc.errors.iter().any(|e| e.contains(DECISIONS_JSON) && e.contains("invalid JSON")), "corrupt write errs: {:?}", wc.errors);
        let cc = run_check(&dir);
        assert!(!cc.ok && cc.errors.iter().any(|e| e.contains(DECISIONS_JSON) && e.contains("invalid JSON")), "corrupt check errs: {:?}", cc.errors);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
