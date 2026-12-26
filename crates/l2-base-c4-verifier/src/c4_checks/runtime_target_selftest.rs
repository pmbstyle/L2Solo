#![forbid(unsafe_code)]
//! 197-case selftest suite for `runtime_target_matrix`, running in-memory over
//! borrowed base `Sources` so every case executes the full validator in <1s.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use super::runtime_target_matrix::{
    build_matrix, check_matrix_in_memory, load_sources, render_markdown, validate_sources,
    DECISIONS_JSON, GOAL_V15_CANONICAL,
};
use super::runtime_target_matrix::{LeanInputs, OptJson, Sources};
use super::{format_js_json, read_ordered_json, OVal};

fn gs<'a>(v: &'a OVal, k: &str) -> &'a str {
    v.get(k).and_then(OVal::as_str).unwrap_or("")
}

fn first_override_key(d: &OVal) -> String {
    d.get("ruleOverrides")
        .and_then(OVal::as_obj)
        .and_then(|o| o.first())
        .map(|(k, _)| k.clone())
        .unwrap_or_else(|| "death.exp_loss_brackets".into())
}

fn obligation_entry(id: &str, scope: &str, rule_ids: Vec<&str>) -> OVal {
    OVal::obj_from(vec![
        ("id", OVal::str(id)),
        ("title", OVal::str("Selftest runtime-equivalence obligation")),
        ("group", OVal::str("runtime-kernel-equivalence")),
        ("scope", OVal::str(scope)),
        ("goal", OVal::str(GOAL_V15_CANONICAL)),
        ("ruleIds", OVal::Arr(rule_ids.into_iter().map(OVal::str).collect())),
        ("obligation", OVal::str("Prove the Goal v15 one-pass clean-core runtime kernel refines the reference model.")),
        ("closure", OVal::str("Goal v15 Aeneas/Lean runtime refinement proof over clean-core kernels/state.")),
        ("handoffIssues", OVal::Arr(vec![OVal::str("https://github.com/TON14/L2Solo/issues/295")])),
        ("semanticItemIds", OVal::Arr(vec![OVal::str("A10")])),
    ])
}

fn normalize_sources(s: &mut Sources) {
    let mut by_id: HashMap<String, OVal> = HashMap::new();
    for r in s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
        by_id.insert(gs(r, "id").to_string(), r.clone());
    }
    let sync = |row: &mut OVal| {
        let rid = gs(row, "ruleId").to_string();
        let Some(r) = by_id.get(&rid) else { return };
        for (dst, src) in [
            ("title", "title"),
            ("domain", "domain"),
            ("classification", "classification"),
            ("leanStatus", "leanStatus"),
            ("gapStatus", "gapStatus"),
            ("currentClassification", "classification"),
            ("currentLeanStatus", "leanStatus"),
            ("currentGapStatus", "gapStatus"),
            ("currentRefinementStatus", "refinementStatus"),
            ("refinementStatus", "refinementStatus"),
        ] {
            if row.has_key(dst) {
                row.set(dst, r.get(src).cloned().unwrap_or(OVal::Null));
            }
        }
        let ov = r.get("oracleVectors").cloned().unwrap_or_else(OVal::arr);
        if row.has_key("oracleFiles") { row.set("oracleFiles", ov.clone()); }
        if let Some(existing) = row.get("oracleVectors") {
            if existing.is_arr() {
                row.set("oracleVectors", ov);
            } else if existing.as_f64().is_some() {
                row.set("oracleVectors", OVal::UInt(ov.as_arr().map_or(0, |a| a.len() as u64)));
            } else if existing.is_obj() {
                let len = ov.as_arr().map_or(0, |a| a.len() as u64);
                row.set("oracleVectors", OVal::obj_from(vec![("files", ov), ("total", OVal::UInt(len))]));
            }
        }
    };
    for arr in [
        s.mapping.get_mut("rules").and_then(OVal::as_arr_mut),
        s.report.get_mut("rules").and_then(OVal::as_arr_mut),
        s.depth.get_mut("rules").and_then(OVal::as_arr_mut),
        s.coverage.get_mut("rows").and_then(OVal::as_arr_mut),
    ]
    .into_iter()
    .flatten()
    {
        for row in arr.iter_mut() { sync(row); }
    }
}

fn build_template_lc_inputs(s: &Sources, decisions: &mut OVal) -> LeanInputs {
    let mut errs = Vec::new();
    let counts0 = validate_sources(s, &mut errs);
    let mut status_by_id: HashMap<String, String> = HashMap::new();
    if let Some(c0) = &counts0 {
        let mut be = Vec::new();
        let built0 = build_matrix(s, decisions, c0, &mut be);
        for r in built0.get("rules").and_then(OVal::as_arr).unwrap_or(&[]) {
            status_by_id.insert(gs(r, "ruleId").to_string(), gs(r, "status").to_string());
        }
        decisions.set("baselineCounts", c0.clone());
        let fc = c0.get("formal").unwrap_or(&OVal::Null);
        if let Some(lc) = decisions.get_mut("leanCompleteness") {
            let bn = lc.get("bridgeableNow").cloned().unwrap_or(OVal::Int(0));
            let rdb = lc.get("runtimeDependentBridge").cloned().unwrap_or(OVal::Int(0));
            let pol = lc.get("policy").cloned().unwrap_or(OVal::Int(0));
            let br = c0.get("bridgedRules").and_then(OVal::as_i64).unwrap_or(0);
            for k in ["bridgedRules", "bridgedProven", "refinedRules"] {
                lc.set(k, c0.get(k).cloned().unwrap_or(OVal::Int(0)));
            }
            for k in ["c4SpecAudits", "c4RefinementAudits", "refinementModules", "ruleTheoremClaims"] {
                lc.set(k, fc.get(k).cloned().unwrap_or(OVal::Int(0)));
            }
            lc.set("bridgedRuntimeEquivalence", fc.get("bridgedRuntimeEquivalence").cloned().unwrap_or(OVal::Int(0)));
            lc.set("modelProofCoverage", OVal::obj_from(vec![
                ("totalRules", OVal::Int(316)),
                ("modeledRules", OVal::Int(316)),
                ("rulesAtTarget", OVal::Int(316)),
                ("rulesWithLeanModelGap", OVal::Int(0)),
                ("c4SpecAudits", fc.get("c4SpecAudits").cloned().unwrap_or(OVal::Int(0))),
                ("ruleTheoremClaims", fc.get("ruleTheoremClaims").cloned().unwrap_or(OVal::Int(0))),
                ("leanLayerGaps", OVal::Int(0)),
            ]));
            lc.set("bridgeCoverage", OVal::obj_from(vec![
                ("totalRules", OVal::Int(316)),
                ("bridgedRules", OVal::Int(br)),
                ("bridgedProven", c0.get("bridgedProven").cloned().unwrap_or(OVal::Int(0))),
                ("bridgedRuntimeEquivalence", fc.get("bridgedRuntimeEquivalence").cloned().unwrap_or(OVal::Int(0))),
                ("refinedRules", c0.get("refinedRules").cloned().unwrap_or(OVal::Int(0))),
                ("bridgeableNowRules", bn),
                ("runtimeDependentBridgeRules", rdb),
                ("policyRules", pol),
                ("unbridgedRules", OVal::Int(316 - br)),
                ("refinementModules", fc.get("refinementModules").cloned().unwrap_or(OVal::Int(0))),
                ("c4RefinementAudits", fc.get("c4RefinementAudits").cloned().unwrap_or(OVal::Int(0))),
                ("fakeBridges", OVal::Int(0)),
            ]));
        }
    }
    let lc = decisions.get("leanCompleteness").cloned().unwrap_or_else(OVal::obj);
    let cls = lc.get("classification").cloned().unwrap_or_else(OVal::obj);
    let mut rto_by_rule: HashMap<String, String> = HashMap::new();
    let obs = decisions.get("runtimeEquivalenceObligations").and_then(OVal::as_arr).map(<[OVal]>::to_vec).unwrap_or_default();
    for ob in &obs {
        let oid = gs(ob, "id").to_string();
        for rid in ob.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(rs) = rid.as_str() {
                rto_by_rule.entry(rs.to_string()).or_insert_with(|| oid.clone());
            }
        }
    }
    let mut sorted_rules: Vec<&OVal> = s.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().collect();
    sorted_rules.sort_by(|a, b| gs(a, "id").cmp(gs(b, "id")));
    let order = ["lean-model-complete", "bridgeable-now", "runtime-dependent-bridge", "policy"];
    let mut rows = Vec::new();
    let mut idx = 0usize;
    let mut cnt_map: HashMap<&str, i64> = HashMap::new();
    for k in order {
        let n = usize::try_from(cls.get(k).and_then(OVal::as_i64).unwrap_or(0)).unwrap_or(0);
        for _ in 0..n {
            if idx >= sorted_rules.len() { break; }
            let rule = sorted_rules[idx];
            idx += 1;
            let rid = gs(rule, "id");
            *cnt_map.entry(k).or_insert(0) += 1;
            let mut row = OVal::obj_from(vec![
                ("ruleId", OVal::str(rid)),
                ("domain", rule.get("domain").cloned().unwrap_or(OVal::Null)),
                ("title", rule.get("title").cloned().unwrap_or(OVal::Null)),
                ("classification", OVal::str(k)),
                ("leanStatus", rule.get("leanStatus").cloned().unwrap_or(OVal::Null)),
                ("refinementStatus", rule.get("refinementStatus").cloned().unwrap_or(OVal::Null)),
            ]);
            match k {
                "lean-model-complete" => row.set("reason", OVal::str("complete Lean model proof (selftest fixture)")),
                "bridgeable-now" => {
                    row.set("reason", OVal::str("target-matching verified kernel bridgeable now (selftest fixture)"));
                    row.set("bridgeEvidence", OVal::str("selftest bridge evidence"));
                    row.set("bridgedNow", OVal::Bool(true));
                    row.set("bridgeStatus", OVal::str("proven"));
                    row.set("refinementModule", OVal::str("Selftest"));
                    row.set("theorems", OVal::Arr(vec![OVal::str("selftest_bridge")]));
                }
                "runtime-dependent-bridge" => {
                    let rt = rto_by_rule.get(rid).cloned().unwrap_or_else(|| obs.first().map(|o| gs(o, "id").to_string()).unwrap_or_else(|| "RTO-01".into()));
                    row.set("rtoId", OVal::str(&rt));
                    row.set("rtoGroup", OVal::str(&rt));
                    row.set("rtoIds", OVal::Arr(vec![OVal::str(&rt)]));
                    row.set("reason", OVal::str(format!("runtime-dependent kernel; tracked under {rt} (selftest fixture)")));
                }
                _ => {
                    row.set("reason", OVal::str("L2Solo policy/configurable extension; not a C4 Lean model rule (selftest fixture)"));
                    row.set("policyRationale", OVal::str("L2Solo policy/configurable extension"));
                }
            }
            rows.push(row);
        }
    }
    while idx < sorted_rules.len() {
        let rule = sorted_rules[idx];
        idx += 1;
        *cnt_map.entry("policy").or_insert(0) += 1;
        rows.push(OVal::obj_from(vec![
            ("ruleId", rule.get("id").cloned().unwrap_or(OVal::Null)),
            ("domain", rule.get("domain").cloned().unwrap_or(OVal::Null)),
            ("title", rule.get("title").cloned().unwrap_or(OVal::Null)),
            ("classification", OVal::str("policy")),
            ("reason", OVal::str("L2Solo policy/configurable extension (selftest fixture)")),
            ("policyRationale", OVal::str("L2Solo policy/configurable extension")),
        ]));
    }
    let mut counts_oval = OVal::obj();
    for k in order { counts_oval.set(k, OVal::Int(*cnt_map.get(k).unwrap_or(&0))); }
    let lc_mat = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("schema", OVal::str("lean-completeness-matrix/v1")),
        ("status", lc.get("status").cloned().unwrap_or_else(|| OVal::str("lean-complete"))),
        ("publicSafe", OVal::Bool(true)),
        ("counts", counts_oval.clone()),
        ("classification", counts_oval),
        ("rules", OVal::Arr(rows)),
        ("modelProofCoverage", lc.get("modelProofCoverage").cloned().unwrap_or_else(OVal::obj)),
        ("bridgeCoverage", lc.get("bridgeCoverage").cloned().unwrap_or_else(OVal::obj)),
        ("c4SpecAudits", lc.get("c4SpecAudits").cloned().unwrap_or(OVal::Null)),
        ("c4RefinementAudits", lc.get("c4RefinementAudits").cloned().unwrap_or(OVal::Null)),
        ("refinementModules", lc.get("refinementModules").cloned().unwrap_or(OVal::Null)),
        ("ruleTheoremClaims", lc.get("ruleTheoremClaims").cloned().unwrap_or(OVal::Null)),
        ("pureLeanGapsRemaining", OVal::Int(0)),
        ("p3Closed", OVal::Int(3)),
        ("fakeBridges", OVal::Int(0)),
        ("rtoCoverage", OVal::obj_from(vec![("rtoGroups", OVal::UInt(obs.len() as u64)), ("ruleIds", OVal::UInt(rto_by_rule.len() as u64))])),
    ]);
    let all_rids: Vec<String> = {
        let mut s: BTreeSet<String> = BTreeSet::new();
        for o in &obs {
            for r in o.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
                if let Some(rs) = r.as_str() { s.insert(rs.to_string()); }
            }
        }
        s.into_iter().collect()
    };
    let rh_cnt = all_rids.iter().filter(|id| status_by_id.get(*id).is_some_and(|st| st == "runtime-handoff")).count();
    let rto_groups: Vec<OVal> = obs.iter().map(|o| {
        let rids = o.get("ruleIds").and_then(OVal::as_arr).map(<[OVal]>::to_vec).unwrap_or_default();
        OVal::obj_from(vec![
            ("id", o.get("id").cloned().unwrap_or(OVal::Null)),
            ("title", o.get("title").cloned().unwrap_or(OVal::Null)),
            ("group", o.get("group").cloned().unwrap_or(OVal::Null)),
            ("scope", o.get("scope").cloned().unwrap_or(OVal::Null)),
            ("goal", o.get("goal").cloned().unwrap_or(OVal::Null)),
            ("obligation", o.get("obligation").cloned().unwrap_or(OVal::Null)),
            ("closure", o.get("closure").cloned().unwrap_or(OVal::Null)),
            ("ruleCount", OVal::UInt(rids.len() as u64)),
            ("ruleIds", OVal::Arr(rids)),
        ])
    }).collect();
    let handoff = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("schema", OVal::str("c4-lean-to-rust-handoff/v1")),
        ("title", OVal::str("Selftest handoff")),
        ("goal", OVal::str(GOAL_V15_CANONICAL)),
        ("status", OVal::str("reference-perfect")),
        ("publicSafe", OVal::Bool(true)),
        ("readyForGoalV15", OVal::Bool(true)),
        ("readyForRuntime", OVal::Bool(true)),
        ("counts", OVal::obj_from(vec![
            ("rtoGroups", OVal::UInt(rto_groups.len() as u64)),
            ("ruleIds", OVal::UInt(all_rids.len() as u64)),
            ("uniqueRuleIds", OVal::UInt(all_rids.len() as u64)),
            ("runtimeHandoff", OVal::UInt(rh_cnt as u64)),
            ("resolvedResidual", OVal::UInt((all_rids.len() - rh_cnt) as u64)),
        ])),
        ("ruleIds", OVal::Arr(all_rids.iter().map(OVal::str).collect())),
        ("rtoGroups", OVal::Arr(rto_groups)),
        ("rules", OVal::Arr(all_rids.iter().map(|rid| OVal::obj_from(vec![
            ("ruleId", OVal::str(rid)),
            ("rtoId", OVal::opt_str(rto_by_rule.get(rid).map(String::as_str))),
            ("status", OVal::opt_str(status_by_id.get(rid).map(String::as_str))),
        ])).collect())),
    ]);
    LeanInputs {
        matrix: OptJson { present: true, value: Some(lc_mat), error: None },
        handoff: OptJson { present: true, value: Some(handoff), error: None },
    }
}

pub fn run_runtime_target_selftest(src_root: &Path) -> Result<usize, String> {
    let mut errs = Vec::new();
    let Some(mut base_sources) = load_sources(src_root, &mut errs) else {
        return Err(format!("SELFTEST SETUP FAILED: {}", errs.join(" | ")));
    };
    normalize_sources(&mut base_sources);
    let mut base_dec = read_ordered_json(&src_root.join(DECISIONS_JSON))?;
    let base_lc = build_template_lc_inputs(&base_sources, &mut base_dec);
    let mut s_errs = Vec::new();
    let Some(base_counts) = validate_sources(&base_sources, &mut s_errs) else {
        return Err(format!("SELFTEST SETUP FAILED (sources): {}", s_errs.join(" | ")));
    };
    let mut b_errs = Vec::new();
    let base_mat = build_matrix(&base_sources, &base_dec, &base_counts, &mut b_errs);
    if !b_errs.is_empty() {
        return Err(format!("SELFTEST SETUP FAILED (template build): {}", b_errs.join(" | ")));
    }
    let base_dec_txt = format_js_json(&base_dec) + "\n";
    let base_mat_txt = format_js_json(&base_mat) + "\n";
    let base_md = render_markdown(&base_mat);

    struct RtmRunner<'a> {
        base_sources: &'a Sources,
        base_dec: &'a OVal,
        base_dec_txt: &'a str,
        base_lc: &'a LeanInputs,
        base_counts: &'a OVal,
        base_mat: &'a OVal,
        base_mat_txt: &'a str,
        base_md: &'a str,
        total: usize,
        failed: usize,
        failures: Vec<String>,
    }
    impl<'a> RtmRunner<'a> {
        fn record(&mut self, name: &str, errors: Vec<String>) {
            self.total += 1;
            let should_fail = name.starts_with("negative:");
            let pass = if should_fail { !errors.is_empty() } else { errors.is_empty() };
            if !pass {
                self.failed += 1;
                self.failures.push(format!(
                    "FAIL [{name}] errors={} ({})",
                    errors.len(),
                    errors.iter().take(3).cloned().collect::<Vec<_>>().join(" | ")
                ));
            }
        }
        fn mat(&mut self, name: &str, f: &mut dyn FnMut(&mut OVal)) {
            let mut m = self.base_mat.clone();
            f(&mut m);
            let mt = format_js_json(&m);
            let errs = check_matrix_in_memory(self.base_sources, self.base_dec, self.base_dec_txt, self.base_lc, Some(&m), &mt, Some(self.base_md));
            self.record(name, errs);
        }
        fn row(&mut self, name: &str, f: &mut dyn FnMut(&mut OVal)) {
            self.mat(name, &mut |m| {
                if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) {
                    f(r);
                }
            });
        }
        fn dec(&mut self, name: &str, f: &mut dyn FnMut(&mut OVal)) {
            let mut d = self.base_dec.clone();
            f(&mut d);
            let dt = format_js_json(&d);
            let errs = check_matrix_in_memory(self.base_sources, &d, &dt, self.base_lc, Some(self.base_mat), self.base_mat_txt, Some(self.base_md));
            self.record(name, errs);
        }
        fn dec_expect(&mut self, name: &str, expected_substr: &str, f: &mut dyn FnMut(&mut OVal)) {
            let mut d = self.base_dec.clone();
            f(&mut d);
            let dt = format_js_json(&d);
            // Pass None for committed so validate_lc_metadata errors are never masked by first_diff against base_mat.
            let errs = check_matrix_in_memory(self.base_sources, &d, &dt, self.base_lc, None, "", None);
            self.total += 1;
            if !errs.iter().any(|e| e.contains(expected_substr)) {
                self.failed += 1;
                self.failures.push(format!("FAIL [{name}] expected error containing '{expected_substr}', got: {errs:?}"));
            }
        }
        fn gen_case(&mut self, name: &str, f: &mut dyn FnMut(&mut OVal)) {
            let mut d = self.base_dec.clone();
            f(&mut d);
            let dt = format_js_json(&d);
            let mut be = Vec::new();
            let m = build_matrix(self.base_sources, &d, self.base_counts, &mut be);
            if !be.is_empty() {
                self.record(name, be);
                return;
            }
            let mt = format_js_json(&m);
            let md = render_markdown(&m);
            let errs = check_matrix_in_memory(self.base_sources, &d, &dt, self.base_lc, Some(&m), &mt, Some(&md));
            self.record(name, errs);
        }
        fn lc(&mut self, name: &str, f: &mut dyn FnMut(&mut OVal)) {
            let mut lc = self.base_lc.clone();
            if let Some(v) = lc.matrix.value.as_mut() { f(v); }
            let errs = check_matrix_in_memory(self.base_sources, self.base_dec, self.base_dec_txt, &lc, Some(self.base_mat), self.base_mat_txt, Some(self.base_md));
            self.record(name, errs);
        }
        fn ho(&mut self, name: &str, f: &mut dyn FnMut(&mut OVal)) {
            let mut lc = self.base_lc.clone();
            if let Some(v) = lc.handoff.value.as_mut() { f(v); }
            let errs = check_matrix_in_memory(self.base_sources, self.base_dec, self.base_dec_txt, &lc, Some(self.base_mat), self.base_mat_txt, Some(self.base_md));
            self.record(name, errs);
        }
        fn src(&mut self, name: &str, f: &mut dyn FnMut(&mut Sources)) {
            let mut s = self.base_sources.clone();
            f(&mut s);
            let errs = check_matrix_in_memory(&s, self.base_dec, self.base_dec_txt, self.base_lc, Some(self.base_mat), self.base_mat_txt, Some(self.base_md));
            self.record(name, errs);
        }
    }
    let mut runner = RtmRunner {
        base_sources: &base_sources,
        base_dec: &base_dec,
        base_dec_txt: &base_dec_txt,
        base_lc: &base_lc,
        base_counts: &base_counts,
        base_mat: &base_mat,
        base_mat_txt: &base_mat_txt,
        base_md: &base_md,
        total: 0,
        failed: 0,
        failures: Vec::new(),
    };

    let ov_key = first_override_key(&base_dec);

    // 7 Positives
    runner.record("positive: clean generated fixture passes --check", check_matrix_in_memory(&base_sources, &base_dec, &base_dec_txt, &base_lc, Some(&base_mat), &base_mat_txt, Some(&base_md)));
    runner.gen_case("positive: runtime-handoff rule override accepted (write+check)", &mut |d| {
        if let Some(ro) = d.get_mut("ruleOverrides") {
            let mut ov = ro.get("death.exp_loss_brackets").cloned().unwrap_or_else(|| OVal::obj_from(vec![("reason", OVal::str("selftest runtime-handoff override"))]));
            ov.set("status", OVal::str("runtime-handoff"));
            ov.set("handoffIssue", OVal::str("https://github.com/TON14/L2Solo/issues/295"));
            ov.set("openIssue", OVal::str("https://github.com/TON14/L2Solo/issues/295"));
            ro.set("death.exp_loss_brackets", ov);
        }
    });
    runner.gen_case("positive: Goal v15 runtime-equivalence obligation wording accepted (write+check)", &mut |d| {
        if let Some(o) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) {
            let ob = format!("{} Under Goal v15 one-pass clean-core runtime.", gs(o, "obligation"));
            let cl = format!("{} Goal v15 one-pass clean-core runtime closure.", gs(o, "closure"));
            o.set("obligation", OVal::str(ob));
            o.set("closure", OVal::str(cl));
        }
    });
    runner.gen_case("positive: shorter Goal v15 clean-core runtime wording accepted in row override (write+check)", &mut |d| {
        if let Some(ro) = d.get_mut("ruleOverrides") {
            let mut ov = ro.get("death.exp_loss_brackets").cloned().unwrap_or_else(|| OVal::obj_from(vec![("reason", OVal::str("selftest"))]));
            ov.set("runtimeExpectation", OVal::str("Goal v15 clean-core runtime: align death penalty pipeline to the final target."));
            ro.set("death.exp_loss_brackets", ov);
        }
    });
    runner.gen_case("positive: Goal v14 Lean-completeness wording allowed in semantic item evidence (write+check)", &mut |d| {
        if let Some(it) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) {
            let ev = format!("{} Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization evidence.", gs(it, "evidence"));
            it.set("evidence", OVal::str(ev));
        }
    });
    runner.gen_case("positive: negated zero-field wording accepted (write+check)", &mut |d| {
        let k = first_override_key(d);
        if let Some(ro) = d.get_mut("ruleOverrides") {
            let mut ov = ro.get(&k).cloned().unwrap_or_else(|| OVal::obj_from(vec![("reason", OVal::str("selftest negated wording"))]));
            ov.set("canonicalRuleOrDefault", OVal::str("Selftest target: no reference limitations, zero data gaps, no open divergences, no open/TBD targets."));
            ro.set(k, ov);
        }
    });
    runner.gen_case("positive: lead-decided sign-off with negated user-required wording accepted", &mut |d| {
        if let Some(it) = d.get_mut("signOff").and_then(|s| s.get_mut("items")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) {
            let rat = format!("{} No user sign-off required.", gs(it, "rationale"));
            it.set("rationale", OVal::str(rat));
        }
    });

    // Row & matrix negatives
    runner.mat("negative: missing rule row", &mut |m| { if let Some(a) = m.get_mut("rules").and_then(OVal::as_arr_mut) { a.remove(0); } });
    runner.mat("negative: extra unknown rule row", &mut |m| { if let Some(a) = m.get_mut("rules").and_then(OVal::as_arr_mut) { let mut x = a[0].clone(); x.set("ruleId", OVal::str("extra.unknown.rule")); a.push(x); } });
    runner.row("negative: invalid targetClass", &mut |r| r.set("targetClass", OVal::str("C4-canonical-unknown")));
    runner.row("negative: legacy explicit-ceiling targetClass in row", &mut |r| r.set("targetClass", OVal::str("explicit-ceiling/default")));
    runner.row("negative: legacy out-of-scope row", &mut |r| { r.set("targetClass", OVal::str("out-of-scope")); r.set("authorityLabel", OVal::str("out-of-scope")); r.set("status", OVal::str("out-of-scope")); });
    runner.row("negative: explicit defaults/ceilings wording in row", &mut |r| r.set("canonicalRuleOrDefault", OVal::str("explicit defaults/ceilings frozen")));
    runner.row("negative: out-of-target ceiling wording in row", &mut |r| r.set("runtimeExpectation", OVal::str("out-of-target ceiling remains")));
    runner.row("negative: runtimeExpectation still says Goal v12", &mut |r| r.set("runtimeExpectation", OVal::str("Goal v12: do runtime work")));
    runner.row("negative: runtimeExpectation still says Goal v13 clean-core runtime", &mut |r| r.set("runtimeExpectation", OVal::str("Goal v13 clean-core runtime: do runtime work")));
    runner.dec("negative: override reason still says Goal 12", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { ov.set("reason", OVal::str("Goal 12: do runtime work")); } });
    runner.dec("negative: override reason still says Goal 13", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { ov.set("reason", OVal::str("Goal 13: do runtime work")); } });
    runner.dec("negative: override reason contains formalProofDebt", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { ov.set("reason", OVal::str("tracked in formalProofDebt")); } });
    runner.dec("negative: override reason contains limitation wording", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { ov.set("reason", OVal::str("recorded limitation")); } });
    runner.dec("negative: root notes still say Goal 13", &mut |d| d.set("notes", OVal::str("Goal 13: do runtime work")));
    runner.dec("negative: root notes contain readyForGoalV13", &mut |d| d.set("notes", OVal::str("readyForGoalV13 true")));
    runner.dec("negative: schemaNotes contain limitation wording", &mut |d| { if let Some(a) = d.get_mut("schemaNotes").and_then(OVal::as_arr_mut) { a[0] = OVal::str("recorded limitation"); } });
    runner.row("negative: legacy explicit-ceiling status in row", &mut |r| r.set("status", OVal::str("explicit-ceiling")));
    runner.row("negative: legacy provisional authorityLabel in row", &mut |r| r.set("authorityLabel", OVal::str("C4-internal-provisional")));
    runner.row("negative: invalid authorityLabel", &mut |r| r.set("authorityLabel", OVal::str("C4-mystery")));
    runner.row("negative: invalid status", &mut |r| r.set("status", OVal::str("open")));
    runner.row("negative: data-handoff status rejected in row", &mut |r| { r.set("status", OVal::str("data-handoff")); r.set("handoffIssue", OVal::Null); r.set("openIssue", OVal::Null); r.set("issueRefs", OVal::arr()); });
    runner.mat("negative: matrix status not reference-perfect", &mut |m| { m.set("status", OVal::str("ready-for-runtime")); if let Some(md) = m.get_mut("metadata") { md.set("status", OVal::str("ready-for-runtime")); } });
    runner.mat("negative: matrix readyForGoalV14 false", &mut |m| { m.set("readyForGoalV14", OVal::Bool(false)); if let Some(md) = m.get_mut("metadata") { md.set("readyForGoalV14", OVal::Bool(false)); } });
    runner.mat("negative: stale matrix readyForGoalV13 property", &mut |m| m.set("readyForGoalV13", OVal::Bool(true)));
    runner.mat("negative: stale metadata readyForGoalV13 property", &mut |m| { if let Some(md) = m.get_mut("metadata") { md.set("readyForGoalV13", OVal::Bool(true)); } });
    runner.mat("negative: matrix semanticUnresolved > 0", &mut |m| { m.set("semanticUnresolved", OVal::Int(1)); if let Some(md) = m.get_mut("metadata") { md.set("semanticUnresolved", OVal::Int(1)); } });
    runner.mat("negative: matrix signOff userSignOffRequired true", &mut |m| { if let Some(s) = m.get_mut("signOff") { s.set("userSignOffRequired", OVal::Bool(true)); } });
    runner.mat("negative: matrix signOff item pending", &mut |m| { if let Some(i) = m.get_mut("signOff").and_then(|s| s.get_mut("items")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("status", OVal::str("pending-lead-sign-off")); } });
    runner.mat("negative: stale metadata count", &mut |m| { if let Some(c) = m.get_mut("metadata").and_then(|md| md.get_mut("counts")) { c.set("rules", OVal::Int(315)); } });
    runner.mat("negative: stale formal audit count", &mut |m| { if let Some(c) = m.get_mut("formalAudit").and_then(|f| f.get_mut("counts")) { let n = c.get("bridgedRules").and_then(OVal::as_i64).unwrap_or(0); c.set("bridgedRules", OVal::Int(n + 1)); } });
    runner.mat("negative: stale formalProofDebt reference section present", &mut |m| m.set("formalProofDebt", OVal::obj_from(vec![("status", OVal::str("legacy"))])));
    runner.mat("negative: stale runtime-only count", &mut |m| { if let Some(mm) = m.get_mut("runtimeOnly").and_then(|r| r.get_mut("counts")).and_then(|c| c.get_mut("mismatch")) { let n = mm.get("rules").and_then(OVal::as_i64).unwrap_or(0); mm.set("rules", OVal::Int(n + 1)); } });
    runner.row("negative: empty evidenceConfidence", &mut |r| r.set("evidenceConfidence", OVal::str("")));
    runner.row("negative: empty runtimeExpectation", &mut |r| r.set("runtimeExpectation", OVal::str("")));
    runner.row("negative: open/TBD target wording", &mut |r| r.set("canonicalRuleOrDefault", OVal::str("TBD — open target")));
    runner.mat("negative: missing A item", &mut |m| { if let Some(a) = m.get_mut("semanticItems").and_then(OVal::as_arr_mut) { a.retain(|i| gs(i, "id") != "A5"); } });
    runner.mat("negative: missing semantic required field", &mut |m| { if let Some(i) = m.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "id") == "A3")) { i.remove_key("runtimeExpectation"); } });
    runner.mat("negative: missing sign-off item (A7)", &mut |m| { if let Some(a) = m.get_mut("signOff").and_then(|s| s.get_mut("items")).and_then(OVal::as_arr_mut) { a.retain(|i| gs(i, "id") != "A7"); } });
    runner.row("negative: forbidden private token in matrix", &mut |r| { let tok = ["l2", "of", "f"].concat(); let c = format!("{} {tok}", gs(r, "canonicalRuleOrDefault")); r.set("canonicalRuleOrDefault", OVal::str(c)); });
    runner.row("negative: rule formalStatus drift vs source", &mut |r| { if let Some(f) = r.get_mut("formalStatus") { let next = if gs(f, "classification") == "proven" { "tested-only" } else { "proven" }; f.set("classification", OVal::str(next)); } });
    runner.row("negative: domain drift vs source", &mut |r| { let next = if gs(r, "domain") == "D8" { "D1" } else { "D8" }; r.set("domain", OVal::str(next)); });
    runner.row("negative: empty publicDivergence summary", &mut |r| { if let Some(p) = r.get_mut("publicDivergence") { p.set("summary", OVal::str("")); } });
    runner.row("negative: bad row issue URL", &mut |r| r.set("handoffIssue", OVal::str("not-a-url")));

    // Decisions negatives
    runner.dec("negative: unknown rule override in decisions", &mut |d| { if let Some(ro) = d.get_mut("ruleOverrides") { ro.set("ghost.rule", OVal::obj_from(vec![("reason", OVal::str("unknown rule override"))])); } });
    runner.dec("negative: missing signOff in decisions", &mut |d| { d.remove_key("signOff"); });
    runner.dec("negative: missing A item in decisions", &mut |d| { if let Some(a) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut) { a.retain(|i| gs(i, "id") != "A10"); } });
    runner.dec("negative: open/TBD in decisions canonical", &mut |d| { if let Some(i) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("canonicalRuleOrDefault", OVal::str("TBD")); } });
    runner.dec("negative: decisions modelSyncDebt non-zero number", &mut |d| d.set("modelSyncDebt", OVal::Int(3)));
    runner.dec("negative: decisions modelSyncDebt legacy array rejected", &mut |d| d.set("modelSyncDebt", OVal::Arr(vec![OVal::obj_from(vec![("id", OVal::str("MSD-X")), ("status", OVal::str("resolved"))])])));
    runner.dec("negative: readyForRuntime false", &mut |d| d.set("readyForRuntime", OVal::Bool(false)));
    runner.dec("negative: readyForGoalV14 false in decisions", &mut |d| d.set("readyForGoalV14", OVal::Bool(false)));
    runner.dec("negative: stale readyForGoalV13 in decisions", &mut |d| d.set("readyForGoalV13", OVal::Bool(true)));
    runner.dec("negative: decisions status not reference-perfect", &mut |d| d.set("status", OVal::str("ready-for-runtime")));
    runner.dec("negative: decisions semanticUnresolved > 0", &mut |d| d.set("semanticUnresolved", OVal::Int(1)));
    runner.dec("negative: decisions legacy targetClass definition key", &mut |d| { if let Some(t) = d.get_mut("targetClasses") { t.set("explicit-ceiling/default", OVal::str("legacy key")); } });
    runner.dec("negative: decisions semantic item explicit-ceiling target", &mut |d| { if let Some(i) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("targetClass", OVal::str("explicit-ceiling/default")); } });
    runner.dec("negative: decisions component out-of-scope", &mut |d| { if let Some(c) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "id") == "A10")).and_then(|i| i.get_mut("components")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { c.set("targetClass", OVal::str("out-of-scope")); } });
    runner.dec("negative: decisions semantic item data-handoff status", &mut |d| { if let Some(i) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("status", OVal::str("data-handoff")); i.set("handoffIssue", OVal::Null); i.set("openIssue", OVal::Null); } });
    runner.dec("negative: decisions computed semanticUnresolved from item wording", &mut |d| { if let Some(i) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("evidence", OVal::str("target remains open for review")); } });
    runner.dec("negative: decisions signOff userSignOffRequired true", &mut |d| { if let Some(s) = d.get_mut("signOff") { s.set("userSignOffRequired", OVal::Bool(true)); } });
    runner.dec("negative: decisions signOff userSignOffRequired missing", &mut |d| { if let Some(s) = d.get_mut("signOff") { s.remove_key("userSignOffRequired"); } });
    runner.dec("negative: decisions signOff item not signed-off", &mut |d| { if let Some(i) = d.get_mut("signOff").and_then(|s| s.get_mut("items")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("status", OVal::str("pending-lead-sign-off")); } });
    runner.dec("negative: decisions signOff user-required wording", &mut |d| { if let Some(i) = d.get_mut("signOff").and_then(|s| s.get_mut("items")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let r = format!("{} User sign-off is required.", gs(i, "rationale")); i.set("rationale", OVal::str(r)); } });
    runner.dec("negative: decisions runtimeReadiness stale readyForGoalV13", &mut |d| { let mut rr = d.get("runtimeReadiness").cloned().unwrap_or_else(|| OVal::obj_from(vec![("status", OVal::str("reference-perfect")), ("readyForRuntime", OVal::Bool(true)), ("readyForGoalV14", OVal::Bool(true))])); rr.set("readyForGoalV13", OVal::Bool(true)); d.set("runtimeReadiness", rr); });
    runner.src("negative: source drift (rule title changed)", &mut |s| { if let Some(r) = s.registry.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let t = format!("{} drift", gs(r, "title")); r.set("title", OVal::str(t)); } });
    runner.src("negative: source count drift changes baseline", &mut |s| { if let Some(r) = s.mapping.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let next = if gs(r, "conformanceClass") == "model-only" { "data-only" } else { "model-only" }; r.set("conformanceClass", OVal::str(next)); } });

    // Zero fields (8 matrix + 7 decisions)
    for field in ["referenceLimitations", "dataGaps", "openUnresolvedDivergences", "referenceProofDebt", "explicitCeiling", "C4OutOfScope", "mediumConfidenceOpen", "modelSyncDebt"] {
        let name = format!("negative: non-zero matrix zero field {field}");
        runner.mat(&name, &mut |m| { m.set(field, OVal::Int(1)); if let Some(md) = m.get_mut("metadata") { md.set(field, OVal::Int(1)); } });
    }
    for field in ["referenceLimitations", "dataGaps", "openUnresolvedDivergences", "referenceProofDebt", "explicitCeiling", "C4OutOfScope", "mediumConfidenceOpen"] {
        let name = format!("negative: non-zero decisions zero field {field}");
        runner.dec(&name, &mut |d| d.set(field, OVal::Int(1)));
    }

    // Confidence, wording, data-handoff
    runner.row("negative: medium confidence row", &mut |r| r.set("evidenceConfidence", OVal::str("medium")));
    runner.dec("negative: medium confidence decisions override", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { ov.set("evidenceConfidence", OVal::str("medium")); } });
    runner.dec("negative: medium confidence semantic item", &mut |d| { if let Some(i) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("evidenceConfidence", OVal::str("medium")); } });
    runner.dec("negative: medium confidence semantic component", &mut |d| { if let Some(c) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "id") == "A6")).and_then(|i| i.get_mut("components")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { c.set("evidenceConfidence", OVal::str("medium")); } });
    runner.row("negative: low confidence row", &mut |r| r.set("evidenceConfidence", OVal::str("low")));
    runner.row("negative: recorded limitation wording in row canonical", &mut |r| { let t = format!("{} (recorded limitation)", gs(r, "canonicalRuleOrDefault")); r.set("canonicalRuleOrDefault", OVal::str(t)); });
    runner.row("negative: data gap wording in row runtimeExpectation", &mut |r| { let t = format!("{}; data gap remains", gs(r, "runtimeExpectation")); r.set("runtimeExpectation", OVal::str(t)); });
    runner.row("negative: open divergence wording in row summary", &mut |r| { if let Some(p) = r.get_mut("publicDivergence") { let t = format!("{}; open divergence", gs(p, "summary")); p.set("summary", OVal::str(t)); } });
    runner.dec("negative: limitation wording in decisions semantic item", &mut |d| { if let Some(i) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let t = format!("{} recorded limitations", gs(i, "evidence")); i.set("evidence", OVal::str(t)); } });
    runner.dec("negative: reference proof debt wording in decisions override", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { let t = format!("{} reference proof debt", gs(ov, "canonicalRuleOrDefault")); ov.set("canonicalRuleOrDefault", OVal::str(t)); } });
    runner.dec("negative: needs-evidence wording in decisions component", &mut |d| { if let Some(c) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "id") == "A6")).and_then(|i| i.get_mut("components")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let t = format!("{} needs evidence", gs(c, "scopeReference")); c.set("scopeReference", OVal::str(t)); } });
    runner.src("negative: unresolved wording in divergence input", &mut |s| { if let Some(x) = s.divergences.get_mut("divergences").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let t = format!("{} unresolved question", gs(x, "summary")); x.set("summary", OVal::str(t)); } });
    runner.src("negative: data_gap divergence classification input", &mut |s| { if let Some(x) = s.divergences.get_mut("divergences").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { x.set("classification", OVal::str("data_gap")); } });
    runner.src("negative: unresolved wording in DEC register input", &mut |s| { if let Some(x) = s.divergences.get_mut("decisionRegister").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let t = format!("{} unresolved divergence", gs(x, "status")); x.set("status", OVal::str(t)); } });
    runner.dec("negative: data-handoff decisions override", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { ov.set("status", OVal::str("data-handoff")); ov.set("handoffIssue", OVal::str("https://github.com/TON14/L2Solo/issues/295")); ov.set("openIssue", OVal::str("https://github.com/TON14/L2Solo/issues/295")); } });
    runner.dec("negative: data-handoff decisions component", &mut |d| { if let Some(c) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "id") == "A10")).and_then(|i| i.get_mut("components")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { c.set("status", OVal::str("data-handoff")); } });
    runner.dec("negative: data-handoff legacy statusValues definition", &mut |d| { if let Some(sv) = d.get_mut("statusValues") { sv.set("data-handoff", OVal::str("legacy status")); } });

    // Obligations & referenceProofDebt
    runner.dec("negative: obligation reference scope counts as referenceProofDebt", &mut |d| { if let Some(a) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut) { a.push(obligation_entry("RTO-REF", "reference", vec!["death.exp_loss_brackets"])); } });
    runner.dec("negative: obligation goal not Goal v15", &mut |d| { if let Some(o) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { o.set("goal", OVal::str("Goal v13 clean-core runtime")); } });
    runner.dec("negative: obligation missing closure", &mut |d| { if let Some(o) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { o.remove_key("closure"); } });
    runner.dec("negative: obligation unknown rule", &mut |d| { if let Some(a) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut) { a.push(obligation_entry("RTO-UNKNOWN", "runtime-equivalence", vec!["ghost.rule"])); } });
    runner.dec("negative: obligation duplicate id", &mut |d| { if let Some(a) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut) { let first = gs(&a[0], "id").to_string(); a.push(obligation_entry(&first, "runtime-equivalence", vec!["death.exp_loss_brackets"])); } });
    runner.dec("negative: obligation bad handoff issue", &mut |d| { if let Some(o) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { o.set("handoffIssues", OVal::Arr(vec![OVal::str("not-a-url")])); } });
    runner.dec("negative: empty runtime-equivalence obligations", &mut |d| d.set("runtimeEquivalenceObligations", OVal::arr()));
    runner.dec("negative: referenceProofDebtRuleIds present", &mut |d| d.set("referenceProofDebtRuleIds", OVal::Arr(vec![OVal::str("death.exp_loss_brackets")])));
    let partial_ids: Vec<String> = base_sources.registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]).iter().filter(|r| gs(r, "refinementStatus") == "partial").map(|r| gs(r, "id").to_string()).collect();
    if !partial_ids.is_empty() {
        runner.dec("negative: partial refinement not covered by runtime-equivalence obligation", &mut |d| {
            if let Some(a) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut) {
                for o in a.iter_mut() {
                    if let Some(rids) = o.get_mut("ruleIds").and_then(OVal::as_arr_mut) {
                        rids.retain(|x| !partial_ids.iter().any(|p| Some(p.as_str()) == x.as_str()));
                    }
                }
                a.retain(|o| o.get("ruleIds").and_then(OVal::as_arr).is_some_and(|r| !r.is_empty()));
                a.push(obligation_entry("RTO-COVER-OTHER", "runtime-equivalence", vec!["death.exp_loss_brackets"]));
            }
        });
    }
    runner.dec("negative: stale formalProofDebtPolicy in decisions", &mut |d| d.set("formalProofDebtPolicy", OVal::obj()));
    runner.mat("negative: matrix referenceProofDebt > 0", &mut |m| { m.set("referenceProofDebt", OVal::Int(1)); if let Some(md) = m.get_mut("metadata") { md.set("referenceProofDebt", OVal::Int(1)); } });

    // Goal v13/v14 stale wording
    runner.dec("negative: Goal v13 wording in decisions override", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { ov.set("runtimeExpectation", OVal::str("Goal v13 clean-core runtime: do runtime work")); } });
    runner.dec("negative: Goal v13 wording in decisions semantic item", &mut |d| { if let Some(i) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("runtimeExpectation", OVal::str("Goal v13 clean-core runtime: do runtime work")); } });
    runner.dec("negative: Goal v13 wording in decisions component", &mut |d| { if let Some(c) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "id") == "A6")).and_then(|i| i.get_mut("components")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { c.set("runtimeExpectation", OVal::str("Goal v13 clean-core runtime: do runtime work")); } });

    // Gate fidelity
    runner.mat("negative: crosswalk entry count drift from source", &mut |m| { if let Some(ro) = m.get_mut("runtimeOnly") { if let Some(x) = ro.get_mut("crosswalk") { let n = x.get("entryCount").and_then(OVal::as_i64).unwrap_or(0); x.set("entryCount", OVal::Int(n + 1)); } if let Some(x) = ro.get_mut("counts").and_then(|c| c.get_mut("crosswalk")) { let n = x.get("entries").and_then(OVal::as_i64).unwrap_or(0); x.set("entries", OVal::Int(n + 1)); } } });
    runner.mat("negative: crosswalk unsupported count drift from source", &mut |m| { if let Some(ro) = m.get_mut("runtimeOnly") { if let Some(x) = ro.get_mut("crosswalk") { let n = x.get("unsupportedCount").and_then(OVal::as_i64).unwrap_or(0); x.set("unsupportedCount", OVal::Int(n + 1)); } if let Some(x) = ro.get_mut("counts").and_then(|c| c.get_mut("crosswalk")) { let n = x.get("unsupported").and_then(OVal::as_i64).unwrap_or(0); x.set("unsupported", OVal::Int(n + 1)); } } });
    runner.mat("negative: crosswalk explained runtime-lag count drift from source", &mut |m| { if let Some(ro) = m.get_mut("runtimeOnly") { if let Some(x) = ro.get_mut("crosswalk") { let n = x.get("explainedRuntimeLagCount").and_then(OVal::as_i64).unwrap_or(0); x.set("explainedRuntimeLagCount", OVal::Int(n - 1)); } if let Some(x) = ro.get_mut("counts").and_then(|c| c.get_mut("crosswalk")) { let n = x.get("explainedRuntimeLag").and_then(OVal::as_i64).unwrap_or(0); x.set("explainedRuntimeLag", OVal::Int(n - 1)); } } });
    runner.mat("negative: blocking count drift from source", &mut |m| { if let Some(ro) = m.get_mut("runtimeOnly") { if let Some(b) = ro.get_mut("blocking") { let n = b.get("rules").and_then(OVal::as_i64).unwrap_or(0); b.set("rules", OVal::Int(n + 1)); } if let Some(c) = ro.get_mut("counts") { let n = c.get("blocking").and_then(OVal::as_i64).unwrap_or(0); c.set("blocking", OVal::Int(n + 1)); } } });
    runner.mat("negative: existing tests pass drift from source", &mut |m| { if let Some(e) = m.get_mut("runtimeOnly").and_then(|r| r.get_mut("existingTests")) { let n = e.get("pass").and_then(OVal::as_i64).unwrap_or(0); e.set("pass", OVal::Int(n - 1)); } });
    runner.mat("negative: mismatch rule count drift from source", &mut |m| { if let Some(mm) = m.get_mut("runtimeOnly").and_then(|r| r.get_mut("counts")).and_then(|c| c.get_mut("mismatch")) { let n = mm.get("rules").and_then(OVal::as_i64).unwrap_or(0); mm.set("rules", OVal::Int(n + 1)); } });
    runner.src("negative: new-finding mismatch", &mut |s| { if let Some(ma) = s.report.get_mut("mismatchAnalysis") { if let Some(c) = ma.get_mut("counts") { c.set("newFindingRules", OVal::Int(1)); } ma.set("newFindings", OVal::Arr(vec![OVal::obj_from(vec![("ruleId", OVal::str("selftest.new.finding"))])])); } });

    // LeanCompleteness metadata & matrix & handoff negatives
    runner.mat("negative: matrix readyForGoalV15 false", &mut |m| { m.set("readyForGoalV15", OVal::Bool(false)); if let Some(md) = m.get_mut("metadata") { md.set("readyForGoalV15", OVal::Bool(false)); } });
    runner.mat("negative: stale matrix readyForGoalV13 property (2)", &mut |m| m.set("readyForGoalV13", OVal::Bool(true)));
    runner.mat("negative: stale metadata readyForGoalV13 property (2)", &mut |m| { if let Some(md) = m.get_mut("metadata") { md.set("readyForGoalV13", OVal::Bool(true)); } });
    runner.mat("negative: matrix leanCompleteness missing", &mut |m| { m.remove_key("leanCompleteness"); });
    runner.mat("negative: metadata leanCompleteness missing", &mut |m| { if let Some(md) = m.get_mut("metadata") { md.remove_key("leanCompleteness"); } });
    runner.mat("negative: matrix leanCompleteness classification drift", &mut |m| { if let Some(c) = m.get_mut("leanCompleteness").and_then(|l| l.get_mut("classification")) { let n = c.get("policy").and_then(OVal::as_i64).unwrap_or(0); c.set("policy", OVal::Int(n + 1)); } });
    runner.dec("negative: decisions leanCompleteness missing", &mut |d| { d.remove_key("leanCompleteness"); });
    runner.dec("negative: decisions readyForGoalV15 false", &mut |d| d.set("readyForGoalV15", OVal::Bool(false)));
    runner.dec("negative: decisions readyForGoalV15 non-boolean", &mut |d| d.set("readyForGoalV15", OVal::str("yes")));
    runner.dec("negative: decisions leanCompleteness readyForGoalV15 false", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("readyForGoalV15", OVal::Bool(false)); } });
    runner.dec("negative: decisions leanCompleteness classification sum mismatch", &mut |d| { if let Some(c) = d.get_mut("leanCompleteness").and_then(|l| l.get_mut("classification")) { let n = c.get("policy").and_then(OVal::as_i64).unwrap_or(0); c.set("policy", OVal::Int(n + 1)); } });
    runner.dec("negative: decisions leanCompleteness classification disagree with matrix", &mut |d| { if let Some(c) = d.get_mut("leanCompleteness").and_then(|l| l.get_mut("classification")) { let a = c.get("lean-model-complete").and_then(OVal::as_i64).unwrap_or(0); let b = c.get("runtime-dependent-bridge").and_then(OVal::as_i64).unwrap_or(0); c.set("lean-model-complete", OVal::Int(a - 1)); c.set("runtime-dependent-bridge", OVal::Int(b + 1)); } });
    runner.dec("negative: decisions leanCompleteness matrix path wrong", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("matrix", OVal::str("verification/c4/other.json")); } });
    runner.dec("negative: decisions leanCompleteness handoffPack path wrong", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("handoffPack", OVal::str("verification/c4/other-handoff.json")); } });
    runner.dec("negative: decisions leanCompleteness status wrong", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("status", OVal::str("not-complete")); } });
    runner.dec("negative: decisions leanCompleteness bridgedRules mismatch", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { let n = l.get("bridgedRules").and_then(OVal::as_i64).unwrap_or(0); l.set("bridgedRules", OVal::Int(n + 1)); } });
    runner.dec("negative: decisions leanCompleteness pureLeanGapsRemaining non-zero", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("pureLeanGapsRemaining", OVal::Int(1)); } });
    runner.dec("negative: decisions leanCompleteness p3Closed not 3", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("p3Closed", OVal::Int(2)); } });
    runner.dec("negative: decisions leanCompleteness fakeBridges non-zero", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("fakeBridges", OVal::Int(1)); } });
    runner.dec("negative: decisions leanCompleteness rtoCoverage wrong", &mut |d| { if let Some(r) = d.get_mut("leanCompleteness").and_then(|l| l.get_mut("rtoCoverage")) { r.set("ruleIds", OVal::Int(272)); } });
    runner.dec_expect("negative: decisions leanCompleteness modelProofCoverage mismatch", "runtime-target-decisions.json: leanCompleteness.modelProofCoverage", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("modelProofCoverage", OVal::obj_from(vec![("rules", OVal::Int(1)), ("total", OVal::Int(316)), ("pct", OVal::Int(0))])); } });
    runner.dec_expect("negative: decisions leanCompleteness bridgeCoverage mismatch", "runtime-target-decisions.json: leanCompleteness.bridgeCoverage", &mut |d| { if let Some(l) = d.get_mut("leanCompleteness") { l.set("bridgeCoverage", OVal::obj_from(vec![("rules", OVal::Int(999)), ("total", OVal::Int(316)), ("pct", OVal::Int(100))])); } });
    runner.dec("negative: root goal missing Goal v15 runtime", &mut |d| d.set("goal", OVal::str("GIGA GOAL v14 — Lean Reference Completeness & Aeneas Bridge Maximization")));
    runner.dec("negative: root title missing Goal v14 Lean completeness", &mut |d| d.set("title", OVal::str("C4 Runtime Target Decisions — Goal v15 one-pass clean-core runtime")));
    runner.dec("negative: root notes contain Goal v14 clean-core runtime", &mut |d| { let t = format!("{} Goal v14 clean-core runtime.", gs(d, "notes")); d.set("notes", OVal::str(t)); });
    runner.dec("negative: root schemaNotes contain Goal v14 runtime-equivalence", &mut |d| { if let Some(a) = d.get_mut("schemaNotes").and_then(OVal::as_arr_mut) { a[0] = OVal::str("Goal v14 runtime-equivalence obligations."); } });

    { let mut lc = base_lc.clone(); lc.matrix = OptJson { present: false, value: None, error: None }; runner.record("negative: lean-completeness-matrix.json missing", check_matrix_in_memory(&base_sources, &base_dec, &base_dec_txt, &lc, Some(&base_mat), &base_mat_txt, Some(&base_md))); }
    { let mut lc = base_lc.clone(); lc.matrix = OptJson { present: true, value: None, error: Some("invalid JSON".into()) }; runner.record("negative: lean-completeness-matrix.json invalid JSON", check_matrix_in_memory(&base_sources, &base_dec, &base_dec_txt, &lc, Some(&base_mat), &base_mat_txt, Some(&base_md))); }
    runner.lc("negative: lean-completeness-matrix missing rows", &mut |m| { m.remove_key("rules"); });
    runner.lc("negative: lean-completeness-matrix missing rule row", &mut |m| { if let Some(a) = m.get_mut("rules").and_then(OVal::as_arr_mut) { a.remove(0); } });
    runner.lc("negative: lean-completeness-matrix duplicate rule row", &mut |m| { if let Some(a) = m.get_mut("rules").and_then(OVal::as_arr_mut) { let x = a[0].clone(); a.push(x); } });
    runner.lc("negative: lean-completeness-matrix invalid classification", &mut |m| { if let Some(a) = m.get_mut("rules").and_then(OVal::as_arr_mut) { a[0].set("classification", OVal::str("mystery-class")); } });
    runner.lc("negative: lean-completeness-matrix missing reason", &mut |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "classification") == "lean-model-complete")) { r.remove_key("reason"); } });
    runner.lc("negative: lean-completeness-matrix runtime-dependent-bridge without RTO", &mut |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "classification") == "runtime-dependent-bridge")) { r.remove_key("rtoId"); r.remove_key("rtoGroup"); r.remove_key("rtoIds"); } });
    runner.lc("negative: lean-completeness-matrix runtime-dependent-bridge unknown RTO", &mut |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "classification") == "runtime-dependent-bridge")) { r.set("rtoId", OVal::str("RTO-99")); r.set("rtoGroup", OVal::str("RTO-99")); r.set("rtoIds", OVal::Arr(vec![OVal::str("RTO-99")])); } });
    runner.lc("negative: lean-completeness-matrix policy without policy rationale", &mut |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "classification") == "policy")) { r.set("reason", OVal::str("some reason")); r.remove_key("policyRationale"); } });
    runner.lc("negative: lean-completeness-matrix unbridged bridgeable-now", &mut |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "refinementStatus") == "none")) { r.set("classification", OVal::str("bridgeable-now")); r.set("reason", OVal::str("bridgeable now")); r.set("refinementStatus", OVal::str("none")); r.remove_key("bridgeEvidence"); r.remove_key("bridgedNow"); r.remove_key("bridgeStatus"); r.remove_key("refinementModule"); r.remove_key("theorems"); } });
    runner.lc("negative: lean-completeness-matrix lean-model-complete contradicts partial Lean layer", &mut |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "classification") == "lean-model-complete")) { r.set("leanLayerStatus", OVal::str("partial")); } });
    runner.lc("negative: lean-completeness-matrix fakeBridges non-zero", &mut |m| m.set("fakeBridges", OVal::Int(1)));
    runner.lc("negative: lean-completeness-matrix pureLeanGapsRemaining non-zero", &mut |m| m.set("pureLeanGapsRemaining", OVal::Int(1)));
    runner.lc("negative: lean-completeness-matrix p3Closed not 3", &mut |m| m.set("p3Closed", OVal::Int(2)));
    runner.lc("negative: lean-completeness-matrix c4SpecAudits mismatch", &mut |m| { let n = m.get("c4SpecAudits").and_then(OVal::as_i64).unwrap_or(0); m.set("c4SpecAudits", OVal::Int(n + 1)); });
    runner.lc("negative: lean-completeness-matrix classification count disagrees with derived", &mut |m| { if let Some(c) = m.get_mut("counts") { let n = c.get("policy").and_then(OVal::as_i64).unwrap_or(0); c.set("policy", OVal::Int(n + 1)); } });

    { let mut lc = base_lc.clone(); lc.handoff = OptJson { present: false, value: None, error: None }; runner.record("negative: lean-to-rust-handoff.json missing", check_matrix_in_memory(&base_sources, &base_dec, &base_dec_txt, &lc, Some(&base_mat), &base_mat_txt, Some(&base_md))); }
    { let mut lc = base_lc.clone(); lc.handoff = OptJson { present: true, value: None, error: Some("invalid JSON".into()) }; runner.record("negative: lean-to-rust-handoff.json invalid JSON", check_matrix_in_memory(&base_sources, &base_dec, &base_dec_txt, &lc, Some(&base_mat), &base_mat_txt, Some(&base_md))); }
    runner.ho("negative: handoff wrong schema", &mut |h| h.set("schema", OVal::str("c4-handoff/wrong")));
    runner.ho("negative: handoff readyForGoalV15 false", &mut |h| h.set("readyForGoalV15", OVal::Bool(false)));
    runner.ho("negative: handoff rtoGroups 9", &mut |h| { if let Some(a) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut) { a.pop(); } });
    runner.ho("negative: handoff duplicate RTO group", &mut |h| { if let Some(a) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut) { if let Some(first) = a.first().and_then(|x| x.get("id")).cloned() { a[1].set("id", first); } } });
    runner.ho("negative: handoff ruleIds 272", &mut |h| { if let Some(a) = h.get_mut("ruleIds").and_then(OVal::as_arr_mut) { a.remove(0); } });
    runner.ho("negative: handoff duplicate ruleIds", &mut |h| { if let Some(a) = h.get_mut("ruleIds").and_then(OVal::as_arr_mut) { let first = a[0].clone(); a[1] = first; } });
    runner.ho("negative: handoff missing RTO rule id from rtoGroups", &mut |h| { if let Some(g) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { if let Some(rids) = g.get_mut("ruleIds").and_then(OVal::as_arr_mut) { rids.remove(0); let n = rids.len() as u64; g.set("ruleCount", OVal::UInt(n)); } } });
    runner.ho("negative: handoff rules missing entry", &mut |h| { if let Some(a) = h.get_mut("rules").and_then(OVal::as_arr_mut) { a.pop(); } });
    runner.ho("negative: handoff rules duplicate ruleId", &mut |h| { if let Some(a) = h.get_mut("rules").and_then(OVal::as_arr_mut) { if let Some(first) = a.first().and_then(|x| x.get("ruleId")).cloned() { a[1].set("ruleId", first); } } });
    runner.ho("negative: handoff rules extra unknown ruleId", &mut |h| { if let Some(a) = h.get_mut("rules").and_then(OVal::as_arr_mut) { a[0].set("ruleId", OVal::str("ghost.rule")); } });
    runner.ho("negative: handoff rules invalid rtoId", &mut |h| { if let Some(a) = h.get_mut("rules").and_then(OVal::as_arr_mut) { a[0].set("rtoId", OVal::str("RTO-99")); } });
    runner.ho("negative: handoff counts rtoGroups mismatch", &mut |h| { if let Some(c) = h.get_mut("counts") { c.set("rtoGroups", OVal::Int(9)); } });
    runner.ho("negative: handoff counts ruleIds mismatch", &mut |h| { if let Some(c) = h.get_mut("counts") { c.set("ruleIds", OVal::Int(272)); } });
    runner.ho("negative: handoff counts runtimeHandoff mismatch", &mut |h| { if let Some(c) = h.get_mut("counts") { let n = c.get("runtimeHandoff").and_then(OVal::as_i64).unwrap_or(0); c.set("runtimeHandoff", OVal::Int(n + 1)); } });
    runner.ho("negative: handoff counts resolvedResidual mismatch", &mut |h| { if let Some(c) = h.get_mut("counts") { let n = c.get("resolvedResidual").and_then(OVal::as_i64).unwrap_or(0); c.set("resolvedResidual", OVal::Int(n + 1)); } });
    runner.ho("negative: handoff group goal not Goal v15", &mut |h| { if let Some(g) = h.get_mut("rtoGroups").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { g.set("goal", OVal::str("Goal v13 clean-core runtime")); } });

    runner.mat("negative: row runtimeExpectation Goal v15 missing", &mut |m| { if let Some(r) = m.get_mut("rules").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "status") == "runtime-handoff")) { r.set("runtimeExpectation", OVal::str("align runtime behavior to the final reference target")); } });
    runner.row("negative: row runtimeExpectation Goal v14 clean-core runtime stale", &mut |r| r.set("runtimeExpectation", OVal::str("Goal v14 clean-core runtime: do runtime work")));
    runner.row("negative: row runtimeExpectation Goal v14 runtime-equivalence stale", &mut |r| r.set("runtimeExpectation", OVal::str("Goal v14 runtime-equivalence obligation: do runtime work")));
    runner.row("negative: row runtimeExpectation Goal v14 runtime handoff stale", &mut |r| r.set("runtimeExpectation", OVal::str("Goal v14 runtime handoff: do runtime work")));
    runner.dec("negative: semantic item runtimeExpectation Goal v14 clean-core runtime stale", &mut |d| { if let Some(i) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { i.set("runtimeExpectation", OVal::str("Goal v14 clean-core runtime: do runtime work")); } });
    runner.dec("negative: component runtimeExpectation Goal v14 clean-core runtime stale", &mut |d| { if let Some(c) = d.get_mut("semanticItems").and_then(OVal::as_arr_mut).and_then(|a| a.iter_mut().find(|x| gs(x, "id") == "A6")).and_then(|i| i.get_mut("components")).and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { c.set("runtimeExpectation", OVal::str("Goal v14 clean-core runtime: do runtime work")); } });
    runner.dec("negative: override runtimeExpectation Goal v14 runtime-equivalence stale", &mut |d| { if let Some(ov) = d.get_mut("ruleOverrides").and_then(|o| o.get_mut(&ov_key)) { ov.set("runtimeExpectation", OVal::str("Goal v14 runtime-equivalence: do runtime work")); } });
    runner.dec("negative: obligation goal not Goal v15 (2)", &mut |d| { if let Some(o) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { o.set("goal", OVal::str("Goal v13 clean-core runtime")); } });
    runner.dec("negative: obligation obligation Goal v14 clean-core runtime stale", &mut |d| { if let Some(o) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let t = format!("{} Goal v14 clean-core runtime.", gs(o, "obligation")); o.set("obligation", OVal::str(t)); } });
    runner.dec("negative: obligation closure Goal v14 runtime handoff stale", &mut |d| { if let Some(o) = d.get_mut("runtimeEquivalenceObligations").and_then(OVal::as_arr_mut).and_then(|a| a.first_mut()) { let t = format!("{} Goal v14 runtime handoff.", gs(o, "closure")); o.set("closure", OVal::str(t)); } });
    runner.dec("negative: statusValues runtime-handoff Goal v14 stale", &mut |d| { if let Some(sv) = d.get_mut("statusValues") { sv.set("runtime-handoff", OVal::str("Final reference target; Goal v14 clean-core runtime implements/aligns; handoff issue recorded.")); } });

    if runner.failed > 0 {
        Err(format!("{}/{} failed:\n{}", runner.failed, runner.total, runner.failures.join("\n")))
    } else {
        Ok(runner.total)
    }
}
