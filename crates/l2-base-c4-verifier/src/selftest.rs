//! Self-tests (all 7 pure positive + negative control groups) for `l2-base-c4-verifier`.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_json::{json, Value};

use crate::c4_map::{
    build_completeness_map_report, build_completeness_map_summary, scan_remaining_js_debt,
    validate_c4_map, DomainId,
};
use crate::checker::{
    check_bot_crate_exclusion, evaluate_formal_status, evaluate_lean_prereqs, lean_probe_dir,
    parse_conformance_report, probe_lean_toolchain_in_dir, resolve_aeneas_lean_dir_from,
    resolve_default_tmp_base_from, resolve_formal_skill_dir_from, resolve_lake_bin_from,
    resolve_lake_shared_packages_dir_from, resolve_lean_bin_from, run_pillar1,
    BuildCheckResult, CommandOutcome, ConformanceReportResult, FormalCheckResult,
    FormalChecksResult, FormalDiscovered, FormalStatusInput, LeanPrereqInput, Pillar1Result,
    RuntimeWiring, AENEAS_PROMOTED_KEYS, BOT_CRATES,
};
use crate::ci_guard::{
    check_crate_unused_dependencies, classify_clippy_diagnostic, classify_clippy_diagnostic_span,
    find_non_prod_line_ranges, lex_rust_source, lint_rust_file_source, parse_unified_zero_diff,
    run_domain_static_lint, ClippyVerdict,
};
use crate::cli::{parse_args, OracleModuleName, SmokeSuite, MAX_TIMEOUT_MS};
use crate::oracles::{
    check_rule_coverage_with_root, scan_unwired_rules_core, strip_rust_comments_strings_and_tests,
    strip_rust_comments_strings_tests_and_bots, OracleCheck, OracleModuleResult, OracleStatus,
    OracleSuiteResult, RuleCoverageAuditResult, UnwiredRulesScanResult, RULE_COVERAGE_MATRIX,
    STATIC_WIRING_NOTE,
};
use crate::perf::{validate_perf_snapshot, LivePerfResult, PerfMetrics};
use crate::registry::{base_c4_subsystems, validate_subsystem_registry, RegistryCounts, RegistryValidation};
use crate::report::{format_human_report, FullReport, Pillar3, Pillars, ReportOptions};
use crate::strict::{evaluate_strict_outcome, STRICT_MAX_P95_MS};

/// JSON output returned by `--selftest`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SelfTestResult {
    pub ok: bool,
    pub passed: usize,
    pub checks: Vec<String>,
}

fn check(name: &str, checks: &mut Vec<String>, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    f().map_err(|e| format!("{name}: {e}"))?;
    checks.push(name.to_string());
    Ok(())
}

fn base_valid_conformance() -> Value {
    json!({
        "summary": {
            "rules": {
                "total": 2,
                "byStatus": { "pass": 2, "fail": 0, "unsupported": 0, "not-executed": 0 }
            },
            "blocking": {
                "configured": true,
                "status": "pass",
                "violations": 0,
                "existingTestsPass": true,
                "rules": 2
            }
        },
        "rules": [
            { "ruleId": "a.ok", "status": "pass" },
            { "ruleId": "b.ok", "status": "pass" }
        ]
    })
}

/// Runs all 6 self-test groups (positive and negative controls) without spawning cargo or a server.
pub fn run_selftest(repo_root: &Path) -> Result<SelfTestResult, String> {
    let mut checks = Vec::new();

    // 1. check_bot_crate_exclusion: clean + path annotation + empty + leaked crates.
    check("checkBotCrateExclusion.clean_and_annotations", &mut checks, || {
        let clean = [
            "l2-server v0.1.0 (/work/l2-wish-core-check/crates/l2-server)",
            "├── l2-c4-protocol v0.1.0",
            "├── l2-party-core v0.1.0",
            "├── l2-clan-core v0.1.0",
            "├── my-l2-wish-core-helper v0.1.0",
            "└── l2-hot-combat-core v0.1.0",
        ]
        .join("\n");
        let res = check_bot_crate_exclusion(&clean);
        if !res.ok {
            return Err(format!("expected ok=true, got error={:?}", res.error));
        }
        if !res.leaked_crates.is_empty() {
            return Err(format!("expected no leaks, got {:?}", res.leaked_crates));
        }
        if res.checked_crates.len() != 13 {
            return Err(format!("expected 13 checked crates, got {}",res.checked_crates.len()));
        }
        Ok(())
    })?;

    check("checkBotCrateExclusion.empty_and_leaked_crates", &mut checks, || {
        if check_bot_crate_exclusion("").ok {
            return Err("empty output must fail".to_string());
        }
        if check_bot_crate_exclusion("no matching root here").ok {
            return Err("missing root must fail".to_string());
        }
        let dirty = [
            "l2-server v0.1.0",
            "├── l2-bot-party-core v0.1.0",
            "├── l2-bot-ai-planning-core v0.1.0",
            "├── l2-cold-resolver-core v0.1.0",
            "├── l2-wish-core v0.1.0",
            "└── l2-wish-verified v0.1.0",
        ]
        .join("\n");
        let res = check_bot_crate_exclusion(&dirty);
        if res.ok {
            return Err("dirty tree must fail".to_string());
        }
        let expected = vec![
            "l2-bot-ai-planning-core",
            "l2-bot-party-core",
            "l2-cold-resolver-core",
            "l2-wish-core",
            "l2-wish-verified",
        ];
        if res.leaked_crates != expected {
            return Err(format!("expected leaks {expected:?}, got {:?}", res.leaked_crates));
        }
        Ok(())
    })?;

    // 2. parse_conformance_report: synthetic positive + strict negative + real committed JSON.
    check("parseConformanceReport.synthetic_pass", &mut checks, || {
        let sample = json!({
            "summary": {
                "rules": {
                    "total": 4,
                    "byStatus": { "pass": 2, "fail": 0, "unsupported": 1, "not-executed": 1 }
                },
                "blocking": {
                    "configured": true,
                    "status": "pass",
                    "violations": 0,
                    "existingTestsPass": true,
                    "rules": 2,
                    "runtimeWiring": { "total": 2, "runtimeWired": 2, "coreOnly": 0, "dataOnly": 0 }
                },
                "oracleVectors": { "coverage": { "combinedLowerBoundPct": 90.5 } }
            },
            "rules": [
                { "ruleId": "a.one", "status": "pass" },
                { "ruleId": "b.two", "status": "pass" },
                { "ruleId": "z.unsupported", "status": "unsupported" },
                { "ruleId": "c.not_exec", "status": "not-executed" }
            ]
        });
        let res = parse_conformance_report(&sample, false);
        if !res.ok || res.total != Some(4) || res.pass != 2 || res.fail != 0 {
            return Err(format!("unexpected result: {res:?}"));
        }
        if res.unsupported_count != 1 || res.not_executed_count != 1 {
            return Err(format!("unexpected counts: {res:?}"));
        }
        if res.unsupported_rules != vec!["z.unsupported"]
            || res.not_executed_rules != vec!["c.not_exec"]
            || !res.blocking_pass
            || res.runtime_wiring.runtime_wired != 2
        {
            return Err(format!("unexpected details: {res:?}"));
        }
        Ok(())
    })?;

    check("parseConformanceReport.strict_negative_controls", &mut checks, || {
        let mut no_blocking = base_valid_conformance();
        no_blocking["summary"].as_object_mut().unwrap().remove("blocking");
        if parse_conformance_report(&no_blocking, false).ok {
            return Err("missing summary.blocking must fail".to_string());
        }

        let mut no_configured = base_valid_conformance();
        no_configured["summary"]["blocking"].as_object_mut().unwrap().remove("configured");
        if parse_conformance_report(&no_configured, false).ok {
            return Err("missing summary.blocking.configured must fail".to_string());
        }

        let mut bad_existing = base_valid_conformance();
        bad_existing["summary"]["blocking"]["existingTestsPass"] = json!("true");
        if parse_conformance_report(&bad_existing, false).ok {
            return Err("non-boolean existingTestsPass must fail".to_string());
        }

        let mut dup_rule = base_valid_conformance();
        dup_rule["rules"][1]["ruleId"] = json!("a.ok");
        if parse_conformance_report(&dup_rule, false).ok {
            return Err("duplicate ruleId must fail".to_string());
        }

        let mut mismatch = base_valid_conformance();
        mismatch["summary"]["rules"]["byStatus"]["pass"] = json!(1);
        if parse_conformance_report(&mismatch, false).ok {
            return Err("byStatus mismatch must fail".to_string());
        }

        let mut zero_total = base_valid_conformance();
        zero_total["summary"]["rules"]["total"] = json!(0);
        zero_total["rules"] = json!([]);
        zero_total["summary"]["rules"]["byStatus"]["pass"] = json!(0);
        if parse_conformance_report(&zero_total, false).ok {
            return Err("zero total must fail".to_string());
        }

        let mut advisory_fail = base_valid_conformance();
        advisory_fail["rules"][1]["status"] = json!("fail");
        advisory_fail["summary"]["rules"]["byStatus"]["pass"] = json!(1);
        advisory_fail["summary"]["rules"]["byStatus"]["fail"] = json!(1);
        let res_adv = parse_conformance_report(&advisory_fail, false);
        if !res_adv.ok
            || res_adv.fail != 1
            || res_adv.advisory_failures != 1
            || res_adv.advisory_ok
            || res_adv.failed_rules != vec!["b.ok"]
        {
            return Err(format!("unexpected advisory fail handling: {res_adv:?}"));
        }
        if parse_conformance_report(&advisory_fail, true).ok {
            return Err("failOnAdvisoryFailure=true must fail on advisory failure".to_string());
        }

        let mut blocking_fail = base_valid_conformance();
        blocking_fail["summary"]["blocking"]["status"] = json!("fail");
        let res_blk = parse_conformance_report(&blocking_fail, false);
        if res_blk.ok || res_blk.blocking_pass {
            return Err("blocking status=fail must fail".to_string());
        }

        if parse_conformance_report(&json!({ "summary": {} }), false).ok {
            return Err("missing rules array must fail".to_string());
        }
        Ok(())
    })?;

    check("parseConformanceReport.real_report_sum", &mut checks, || {
        let real_path = repo_root
            .join("verification")
            .join("c4")
            .join("conformance")
            .join("conformance-report.json");
        let raw = fs::read_to_string(&real_path)
            .map_err(|e| format!("failed reading {}: {e}", real_path.display()))?;
        let val: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let res = parse_conformance_report(&val, false);
        if !res.ok {
            return Err(format!("real conformance report failed: {}", res.errors.join("; ")));
        }
        if !res.blocking_pass {
            return Err("real conformance report blockingPass must be true".to_string());
        }
        if Some(res.pass + res.fail + res.unsupported_count + res.not_executed_count) != res.total {
            return Err("real conformance report status sum mismatch".to_string());
        }
        if res.unsupported_rules.len() as i64 != res.unsupported_count
            || res.not_executed_rules.len() as i64 != res.not_executed_count
        {
            return Err("real conformance report rule list length mismatch".to_string());
        }
        Ok(())
    })?;

    // 3. evaluate_formal_status & env resolvers & CLI --out validation.
    check("evaluateFormalStatus.matrix_and_env", &mut checks, || {
        let cwd = std::env::current_dir().unwrap_or_else(|_| repo_root.to_path_buf());
        let empty = HashMap::new();
        if resolve_formal_skill_dir_from(&empty, &cwd).is_some() {
            return Err("unset FORMAL_VERIFY_SKILL_DIR must return None".to_string());
        }
        let mut env_skill = HashMap::new();
        env_skill.insert("FORMAL_VERIFY_SKILL_DIR".to_string(), "rel/skill".to_string());
        if resolve_formal_skill_dir_from(&env_skill, &cwd) != Some(cwd.join("rel/skill")) {
            return Err("relative FORMAL_VERIFY_SKILL_DIR mismatch".to_string());
        }
        if resolve_default_tmp_base_from(&empty, &cwd) != std::env::temp_dir() {
            return Err("default TMPDIR must match std::env::temp_dir()".to_string());
        }
        let mut env_tmp = HashMap::new();
        env_tmp.insert("TMPDIR".to_string(), "rel/tmp".to_string());
        if resolve_default_tmp_base_from(&env_tmp, &cwd) != cwd.join("rel/tmp") {
            return Err("relative TMPDIR mismatch".to_string());
        }
        if resolve_lake_bin_from(&empty, &cwd) != "lake" {
            return Err("default LAKE_BIN must be 'lake'".to_string());
        }
        let mut env_lake = HashMap::new();
        env_lake.insert("LAKE_BIN".to_string(), "custom-lake".to_string());
        if resolve_lake_bin_from(&env_lake, &cwd) != "custom-lake" {
            return Err("custom LAKE_BIN mismatch".to_string());
        }
        env_lake.insert("LAKE_BIN".to_string(), "bin/lake".to_string());
        if resolve_lake_bin_from(&env_lake, &cwd) != cwd.join("bin/lake").to_string_lossy() {
            return Err("relative LAKE_BIN mismatch".to_string());
        }
        if resolve_lean_bin_from(&empty, &cwd) != "lean" {
            return Err("default LEAN_BIN must be 'lean'".to_string());
        }
        let mut env_lean = HashMap::new();
        env_lean.insert("LEAN_BIN".to_string(), "bin/lean".to_string());
        if resolve_lean_bin_from(&env_lean, &cwd) != cwd.join("bin/lean").to_string_lossy() {
            return Err("relative LEAN_BIN mismatch".to_string());
        }
        let mut env_home = HashMap::new();
        env_home.insert("HOME".to_string(), "/opt/test-home".to_string());
        let expected_default_aeneas = Path::new("/opt/test-home")
            .join(".local/opt/aeneas-toolchain/aeneas/backends/lean");
        if resolve_aeneas_lean_dir_from(&env_home, &cwd) != expected_default_aeneas {
            return Err("default AENEAS_LEAN_DIR mismatch".to_string());
        }
        env_home.insert("AENEAS_TOOLCHAIN_DIR".to_string(), "rel/aeneas".to_string());
        if resolve_aeneas_lean_dir_from(&env_home, &cwd) != cwd.join("rel/aeneas/backends/lean") {
            return Err("AENEAS_TOOLCHAIN_DIR fallback mismatch".to_string());
        }
        env_home.insert("AENEAS_LEAN_DIR".to_string(), "override/lean".to_string());
        if resolve_aeneas_lean_dir_from(&env_home, &cwd) != cwd.join("override/lean") {
            return Err("AENEAS_LEAN_DIR override mismatch".to_string());
        }

        // LAKE_SHARED_PACKAGES_DIR resolution: default reuses c4-refinement/.lake/packages;
        // explicit relative values resolve against cwd (not repo_root).
        let default_shared = repo_root
            .join("formal")
            .join("c4-refinement")
            .join(".lake")
            .join("packages");
        if resolve_lake_shared_packages_dir_from(&empty, &cwd, repo_root) != default_shared {
            return Err("default LAKE_SHARED_PACKAGES_DIR mismatch".to_string());
        }
        let mut env_shared = HashMap::new();
        env_shared.insert("LAKE_SHARED_PACKAGES_DIR".to_string(), "   ".to_string());
        if resolve_lake_shared_packages_dir_from(&env_shared, &cwd, repo_root) != default_shared {
            return Err("blank LAKE_SHARED_PACKAGES_DIR must fall back to default".to_string());
        }
        let alt_cwd = repo_root.join("__alt_cwd__");
        env_shared.insert("LAKE_SHARED_PACKAGES_DIR".to_string(), "rel/pkgs".to_string());
        if resolve_lake_shared_packages_dir_from(&env_shared, &alt_cwd, repo_root)
            != alt_cwd.join("rel/pkgs")
        {
            return Err("relative LAKE_SHARED_PACKAGES_DIR must resolve against cwd".to_string());
        }
        let abs_shared = std::env::temp_dir().join("l2-abs-lake-pkgs");
        env_shared.insert(
            "LAKE_SHARED_PACKAGES_DIR".to_string(),
            abs_shared.to_string_lossy().into_owned(),
        );
        if resolve_lake_shared_packages_dir_from(&env_shared, &alt_cwd, repo_root) != abs_shared {
            return Err("absolute LAKE_SHARED_PACKAGES_DIR mismatch".to_string());
        }

        // lean_probe_dir selects formal/c4-spec when present and falls back to repo_root.
        let expected_spec_dir = repo_root.join("formal").join("c4-spec");
        if expected_spec_dir.is_dir() && lean_probe_dir(repo_root) != expected_spec_dir {
            return Err("lean_probe_dir must select formal/c4-spec when present".to_string());
        }
        let bare_root = std::env::temp_dir().join(format!(
            "l2-verifier-bare-root-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&bare_root);
        fs::create_dir_all(&bare_root).map_err(|e| e.to_string())?;
        let bare_probe = lean_probe_dir(&bare_root);
        let _ = fs::remove_dir_all(&bare_root);
        if bare_probe != bare_root {
            return Err("lean_probe_dir must fall back to repo_root when formal/c4-spec is absent".to_string());
        }

        // probe_lean_toolchain_in_dir: LAKE_BIN outside PATH must still detect lean via `lake env`
        // inside probe_dir (positive + negative controls).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let probe_tmp = std::env::temp_dir().join(format!(
                "l2-verifier-lake-probe-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&probe_tmp);
            let spec_probe = probe_tmp.join("formal").join("c4-spec");
            fs::create_dir_all(&spec_probe).map_err(|e| e.to_string())?;
            fs::write(spec_probe.join("lean-toolchain"), "leanprover/lean4:v4.36.0\n")
                .map_err(|e| e.to_string())?;
            let fake_lake = probe_tmp.join("lake");
            fs::write(
                &fake_lake,
                "#!/bin/sh\n\
if [ \"$1\" = \"--version\" ]; then echo \"Lake version 5.0.0\"; exit 0; fi\n\
if [ \"$1\" = \"env\" ] && [ \"$2\" = \"lean\" ] && [ \"$3\" = \"--version\" ]; then\n\
  test -f ./lean-toolchain && echo \"Lean 4.36.0\" && exit 0\n\
  exit 1\n\
fi\n\
exit 127\n",
            )
            .map_err(|e| e.to_string())?;
            let mut perms = fs::metadata(&fake_lake)
                .map_err(|e| e.to_string())?
                .permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&fake_lake, perms).map_err(|e| e.to_string())?;
            let mut stripped_env = HashMap::new();
            stripped_env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
            let fake_lake_str = fake_lake.to_string_lossy();
            let pos = probe_lean_toolchain_in_dir(&fake_lake_str, "lean", &spec_probe, &stripped_env);
            let neg_cwd = probe_lean_toolchain_in_dir(&fake_lake_str, "lean", &probe_tmp, &stripped_env);
            let neg_lean = probe_lean_toolchain_in_dir(&fake_lake_str, "missing-lean", &spec_probe, &stripped_env);
            let missing_lake = probe_tmp.join("no-such-lake");
            let neg_lake = probe_lean_toolchain_in_dir(
                &missing_lake.to_string_lossy(),
                "lean",
                &spec_probe,
                &stripped_env,
            );
            let _ = fs::remove_dir_all(&probe_tmp);
            if pos != (true, true) {
                return Err(format!("LAKE_BIN outside PATH must probe lean via lake env: got {pos:?}"));
            }
            if neg_cwd != (true, false) {
                return Err(format!("probe_lean_toolchain_in_dir must run inside probe_dir: got {neg_cwd:?}"));
            }
            if neg_lean != (true, false) {
                return Err(format!("missing lean inside lake env must return (true, false): got {neg_lean:?}"));
            }
            if neg_lake != (false, false) {
                return Err(format!("missing lake must return (false, false): got {neg_lake:?}"));
            }
        }

        // Lean/Aeneas prereq matrix (positive + negative controls, no subprocesses).
        let missing_aeneas_dir = cwd.join("__nonexistent_aeneas_lean_dir__");
        if let Some(res) = evaluate_lean_prereqs(&LeanPrereqInput {
            repo_root,
            name: "lean-c4-spec",
            requires_aeneas: false,
            lake_bin: "lake",
            has_lake: false,
            lean_bin: "lean",
            has_lean: true,
            aeneas_lean_dir: &missing_aeneas_dir,
        }) {
            if res.status != "SKIPPED/UNAVAILABLE" || !res.reason.contains("lake") {
                return Err(format!("missing lake prereq mismatch: {res:?}"));
            }
        } else {
            return Err("missing lake must return SKIPPED/UNAVAILABLE".to_string());
        }
        if let Some(res) = evaluate_lean_prereqs(&LeanPrereqInput {
            repo_root,
            name: "lean-c4-spec",
            requires_aeneas: false,
            lake_bin: "lake",
            has_lake: true,
            lean_bin: "lean",
            has_lean: false,
            aeneas_lean_dir: &missing_aeneas_dir,
        }) {
            if res.status != "SKIPPED/UNAVAILABLE" || !res.reason.contains("lean") {
                return Err(format!("missing lean prereq mismatch: {res:?}"));
            }
        } else {
            return Err("missing lean must return SKIPPED/UNAVAILABLE".to_string());
        }
        if evaluate_lean_prereqs(&LeanPrereqInput {
            repo_root,
            name: "lean-c4-spec",
            requires_aeneas: false,
            lake_bin: "lake",
            has_lake: true,
            lean_bin: "lean",
            has_lean: true,
            aeneas_lean_dir: &missing_aeneas_dir,
        })
        .is_some()
        {
            return Err("c4-spec must not require Aeneas Lean backend".to_string());
        }
        if let Some(res) = evaluate_lean_prereqs(&LeanPrereqInput {
            repo_root,
            name: "lean-c4-refinement",
            requires_aeneas: true,
            lake_bin: "lake",
            has_lake: true,
            lean_bin: "lean",
            has_lean: true,
            aeneas_lean_dir: &missing_aeneas_dir,
        }) {
            if res.status != "SKIPPED/UNAVAILABLE" || !res.reason.contains("Aeneas") {
                return Err(format!("missing Aeneas prereq mismatch: {res:?}"));
            }
        } else {
            return Err("c4-refinement must return SKIPPED/UNAVAILABLE when Aeneas/ is missing".to_string());
        }
        let tmp_aeneas = std::env::temp_dir().join(format!(
            "l2-verifier-aeneas-prereq-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_aeneas);
        fs::create_dir_all(tmp_aeneas.join("Aeneas")).map_err(|e| e.to_string())?;
        let prereq_ok = evaluate_lean_prereqs(&LeanPrereqInput {
            repo_root,
            name: "lean-c4-refinement",
            requires_aeneas: true,
            lake_bin: "lake",
            has_lake: true,
            lean_bin: "lean",
            has_lean: true,
            aeneas_lean_dir: &tmp_aeneas,
        });
        let missing_script_root = tmp_aeneas.join("empty-repo");
        fs::create_dir_all(&missing_script_root).map_err(|e| e.to_string())?;
        let prereq_no_script = evaluate_lean_prereqs(&LeanPrereqInput {
            repo_root: &missing_script_root,
            name: "lean-c4-refinement",
            requires_aeneas: true,
            lake_bin: "lake",
            has_lake: true,
            lean_bin: "lean",
            has_lean: true,
            aeneas_lean_dir: &tmp_aeneas,
        });
        let _ = fs::remove_dir_all(&tmp_aeneas);
        if prereq_ok.is_some() {
            return Err(format!("expected None when lake/lean/Aeneas/script exist, got {prereq_ok:?}"));
        }
        if !matches!(prereq_no_script, Some(ref r) if r.status == "SKIPPED/UNAVAILABLE" && r.reason.contains("check-proofs.sh")) {
            return Err(format!("missing check-proofs.sh prereq mismatch: {prereq_no_script:?}"));
        }
        let skipped_p1 = run_pillar1(repo_root, true);
        if skipped_p1.lean.status != "SKIPPED/UNAVAILABLE"
            || skipped_p1.refinement.status != "SKIPPED/UNAVAILABLE"
            || skipped_p1.aeneas.len() != AENEAS_PROMOTED_KEYS.len()
            || !skipped_p1.aeneas.iter().all(|c| c.status == "SKIPPED/UNAVAILABLE")
        {
            return Err(format!("run_pillar1(skip_formal=true) must skip c4-spec, c4-refinement, and all 8 Aeneas cores: {skipped_p1:?}"));
        }

        let missing = evaluate_formal_status(&FormalStatusInput {
            name: "kani",
            skill_dir_exists: false,
            missing_skill_reason: "Set FORMAL_VERIFY_SKILL_DIR to run external Kani/TLA+ verification",
            scripts_present: false,
            skip_formal: false,
            target_found: true,
            target_reason: None,
            run_result: None,
        });
        if missing.status != "SKIPPED/UNAVAILABLE" || !missing.reason.contains("FORMAL_VERIFY_SKILL_DIR") {
            return Err(format!("missing skill dir mismatch: {missing:?}"));
        }

        let skipped = evaluate_formal_status(&FormalStatusInput::skipped("tla"));
        if skipped.status != "SKIPPED/UNAVAILABLE" {
            return Err(format!("skip_formal mismatch: {skipped:?}"));
        }

        let exit3_out = CommandOutcome {
            exit_code: 3,
            stdout: String::new(),
            stderr: "kani binary missing".to_string(),
        };
        let exit3 = evaluate_formal_status(&FormalStatusInput {
            name: "kani",
            skill_dir_exists: true,
            missing_skill_reason: "",
            scripts_present: true,
            skip_formal: false,
            target_found: true,
            target_reason: None,
            run_result: Some(&exit3_out),
        });
        if exit3.status != "SKIPPED/UNAVAILABLE" {
            return Err(format!("exit 3 must yield SKIPPED/UNAVAILABLE, got {exit3:?}"));
        }

        let pass_out = CommandOutcome {
            exit_code: 0,
            stdout: "SUMMARY 5 of 5 harnesses passed\n".to_string(),
            stderr: String::new(),
        };
        let pass = evaluate_formal_status(&FormalStatusInput {
            name: "kani",
            skill_dir_exists: true,
            missing_skill_reason: "",
            scripts_present: true,
            skip_formal: false,
            target_found: true,
            target_reason: None,
            run_result: Some(&pass_out),
        });
        if pass.status != "PASS" || pass.summary.as_deref() != Some("SUMMARY 5 of 5 harnesses passed") {
            return Err(format!("pass mismatch: {pass:?}"));
        }

        let fail_out = CommandOutcome {
            exit_code: 1,
            stdout: "SUMMARY invariant violated\n".to_string(),
            stderr: String::new(),
        };
        let fail = evaluate_formal_status(&FormalStatusInput {
            name: "tla",
            skill_dir_exists: true,
            missing_skill_reason: "",
            scripts_present: true,
            skip_formal: false,
            target_found: true,
            target_reason: None,
            run_result: Some(&fail_out),
        });
        if fail.status != "FAIL" {
            return Err(format!("fail mismatch: {fail:?}"));
        }

        let masked_out = CommandOutcome {
            exit_code: 1,
            stdout: "OK: 0 Lean linter warnings\n".to_string(),
            stderr: "error: axiom audit failed\n".to_string(),
        };
        let masked_fail = evaluate_formal_status(&FormalStatusInput {
            name: "lean-c4-spec",
            skill_dir_exists: true,
            missing_skill_reason: "",
            scripts_present: true,
            skip_formal: false,
            target_found: true,
            target_reason: None,
            run_result: Some(&masked_out),
        });
        if masked_fail.status != "FAIL" || masked_fail.reason != "error: axiom audit failed" {
            return Err(format!("masked fail mismatch: {masked_fail:?}"));
        }

        if parse_args(["--out", ""], &cwd).is_ok() {
            return Err("empty --out must fail".to_string());
        }
        if parse_args(["--out", "   "], &cwd).is_ok() {
            return Err("whitespace --out must fail".to_string());
        }
        if parse_args(["--ci-smoke"], &cwd).is_ok() {
            return Err("--ci-smoke without --binary must fail".to_string());
        }
        if parse_args(["--ci-smoke", "--binary", "srv", "--suite", "invalid"], &cwd).is_ok() {
            return Err("invalid --suite must fail".to_string());
        }
        if parse_args(["--ci-smoke", "--binary", "srv", "--timeout-ms", "100"], &cwd).is_ok() {
            return Err("--timeout-ms < 500 must fail".to_string());
        }
        let smoke_opts = parse_args(
            ["--ci-smoke", "--binary", "target/release/l2-server", "--suite", "party-trade", "--timeout-ms", "7500", "--json"],
            &cwd,
        )
        .map_err(|e| format!("valid --ci-smoke args failed: {e}"))?;
        if !smoke_opts.ci_smoke || smoke_opts.suite != SmokeSuite::PartyTrade || smoke_opts.timeout_ms != 7500 || !smoke_opts.json {
            return Err(format!("unexpected --ci-smoke parse result: {smoke_opts:?}"));
        }
        Ok(())
    })?;

    // 4. validate_subsystem_registry: real registry + negative controls.
    check("validateSubsystemRegistry.real_and_negative", &mut checks, || {
        let subsystems = base_c4_subsystems();
        let ok_res = validate_subsystem_registry(&subsystems, repo_root);
        if !ok_res.ok || ok_res.counts.total != 8 {
            return Err(format!("real registry invalid: {}", ok_res.errors.join("; ")));
        }
        let mut bad_status = subsystems.clone();
        bad_status[0].status = "maybe".to_string();
        if validate_subsystem_registry(&bad_status, repo_root).ok {
            return Err("invalid status must fail".to_string());
        }
        let mut missing_script = subsystems.clone();
        missing_script[0].live_oracles = vec!["scripts/does-not-exist-oracle.js".to_string()];
        if validate_subsystem_registry(&missing_script, repo_root).ok {
            return Err("missing oracle script must fail".to_string());
        }
        let missing_group = &subsystems[1..];
        if validate_subsystem_registry(missing_group, repo_root).ok {
            return Err("missing required group must fail".to_string());
        }
        Ok(())
    })?;

    // 5. validate_perf_snapshot: positive + negative controls.
    check("validatePerfSnapshot.positive_and_negative", &mut checks, || {
        let valid = json!({
            "botsEnabled": false,
            "tickHz": 20,
            "slowTicks": 0,
            "subsystems": {
                "bots": { "count": 0, "avg_ms": 0, "p95_ms": 0, "max_ms": 0 },
                "tick_total": { "count": 42, "avg_ms": 0.45, "p95_ms": 1.2, "max_ms": 2.8 }
            }
        });
        let ok_res = validate_perf_snapshot(&valid);
        let metrics = ok_res.metrics.as_ref().ok_or("expected metrics")?;
        if !ok_res.ok || metrics.bots_count != Some(0) || metrics.tick_count != Some(42) || metrics.p95_ms != Some(1.2) {
            return Err(format!("unexpected valid perf snapshot result: {ok_res:?}"));
        }

        let mut bots_true = valid.clone();
        bots_true["botsEnabled"] = json!(true);
        if validate_perf_snapshot(&bots_true).ok {
            return Err("botsEnabled=true must fail".to_string());
        }
        let mut no_bots_flag = valid.clone();
        no_bots_flag.as_object_mut().unwrap().remove("botsEnabled");
        if validate_perf_snapshot(&no_bots_flag).ok {
            return Err("missing botsEnabled must fail".to_string());
        }
        let mut with_bots = valid.clone();
        with_bots["subsystems"]["bots"]["count"] = json!(3);
        if validate_perf_snapshot(&with_bots).ok {
            return Err("bots.count=3 must fail".to_string());
        }
        let mut zero_ticks = valid.clone();
        zero_ticks["subsystems"]["tick_total"]["count"] = json!(0);
        if validate_perf_snapshot(&zero_ticks).ok {
            return Err("tick_total.count=0 must fail".to_string());
        }
        let mut null_lat = valid.clone();
        null_lat["subsystems"]["tick_total"]["avg_ms"] = Value::Null;
        null_lat["subsystems"]["tick_total"]["p95_ms"] = json!("Infinity");
        let null_res = validate_perf_snapshot(&null_lat);
        let nm = null_res.metrics.as_ref().ok_or("expected metrics on null latency")?;
        if null_res.ok || nm.avg_ms.is_some() || nm.p95_ms.is_some() {
            return Err(format!("null latency must fail cleanly: {null_res:?}"));
        }
        Ok(())
    })?;

    // 6. format_human_report: null-safe formatting and error surfacing.
    check("formatHumanReport.null_latency_and_errors", &mut checks, || {
        let fake_report = FullReport {
            schema_version: 1,
            generated_at: "2026-01-01T00:00:00.000Z".to_string(),
            overall_status: "FAIL".to_string(),
            options: ReportOptions {
                skip_live: false,
                skip_formal: true,
            },
            pillars: Pillars {
                build: BuildCheckResult {
                    status: "FAIL".to_string(),
                    build_ok: false,
                    build_args: Vec::new(),
                    build_duration_ms: 0,
                    binary_path: String::new(),
                    bot_crate_check: crate::checker::BotCrateCheck {
                        ok: false,
                        leaked_crates: Vec::new(),
                        checked_crates: BOT_CRATES.iter().map(|s| (*s).to_string()).collect(),
                        error: Some("cargo tree output did not contain l2-server".to_string()),
                    },
                    verifier_bot_crate_check: None,
                    error: Some("cargo tree output did not contain l2-server".to_string()),
                },
                pillar1: Pillar1Result {
                    status: "FAIL".to_string(),
                    conformance: ConformanceReportResult {
                        ok: false,
                        errors: vec!["conformance report has 1 failing rule(s)".to_string()],
                        total: Some(4),
                        pass: 3,
                        fail: 1,
                        advisory_ok: false,
                        advisory_failures: 1,
                        failed_rules: vec!["x.bad".to_string()],
                        passed_rules: Vec::new(),
                        unsupported_count: 0,
                        not_executed_count: 0,
                        unsupported_rules: Vec::new(),
                        not_executed_rules: Vec::new(),
                        blocking_pass: false,
                        blocking_rules: 2,
                        runtime_wiring: RuntimeWiring {
                            total: 2,
                            runtime_wired: 2,
                            core_only: 0,
                            data_only: 0,
                        },
                        union_coverage_pct: None,
                    },
                    lean: FormalCheckResult {
                        name: "lean-c4-spec".to_string(),
                        status: "SKIPPED/UNAVAILABLE".to_string(),
                        reason: "Skipped via --skip-formal".to_string(),
                        summary: None,
                        exit_code: None,
                    },
                    refinement: FormalCheckResult {
                        name: "lean-c4-refinement".to_string(),
                        status: "SKIPPED/UNAVAILABLE".to_string(),
                        reason: "Skipped via --skip-formal".to_string(),
                        summary: None,
                        exit_code: None,
                    },
                    aeneas: AENEAS_PROMOTED_KEYS
                        .iter()
                        .map(|key| FormalCheckResult {
                            name: format!("lean-aeneas-{key}"),
                            status: "SKIPPED/UNAVAILABLE".to_string(),
                            reason: "Skipped via --skip-formal".to_string(),
                            summary: None,
                            exit_code: None,
                        })
                        .collect(),
                },
                formal: FormalChecksResult {
                    status: "SKIPPED/UNAVAILABLE".to_string(),
                    runner_configured: false,
                    discovered: FormalDiscovered::default(),
                    kani: vec![FormalCheckResult {
                        name: "kani".to_string(),
                        status: "SKIPPED/UNAVAILABLE".to_string(),
                        reason: "Skipped".to_string(),
                        summary: None,
                        exit_code: None,
                    }],
                    tla: vec![FormalCheckResult {
                        name: "tla".to_string(),
                        status: "SKIPPED/UNAVAILABLE".to_string(),
                        reason: "Skipped".to_string(),
                        summary: None,
                        exit_code: None,
                    }],
                },
                pillar3: Pillar3 {
                    registry_validation: RegistryValidation {
                        ok: true,
                        errors: Vec::new(),
                        counts: RegistryCounts {
                            total: 8,
                            verified: 0,
                            partial: 8,
                            unchecked: 0,
                        },
                    },
                    subsystems: base_c4_subsystems(),
                    live_perf: LivePerfResult {
                        status: "FAIL".to_string(),
                        reason: None,
                        errors: vec![
                            "subsystems.tick_total.p95_ms must be a finite non-negative number"
                                .to_string(),
                        ],
                        metrics: Some(PerfMetrics {
                            tick_count: Some(10),
                            avg_ms: None,
                            p95_ms: None,
                            max_ms: None,
                            bots_count: Some(0),
                            slow_ticks: None,
                            tick_hz: None,
                            bots_enabled: Some(false),
                        }),
                        observe_ms: None,
                    },
                },
            },
            completeness_map: build_completeness_map_summary(repo_root),
        };
        let text = format_human_report(&fake_report);
        for needle in [
            "avg=n/ams, p95=n/ams, max=n/ams",
            "subsystems.tick_total.p95_ms must be a finite non-negative number",
            "conformance report has 1 failing rule(s)",
            "Conformance Blocking: FAIL",
            "cargo tree output did not contain l2-server",
        ] {
            if !text.contains(needle) {
                return Err(format!("missing expected text '{needle}' in report:\n{text}"));
            }
        }
        Ok(())
    })?;

    // 7. CI static guards (`ci_guard`): paired positive + negative controls for all 6 domain rules,
    //    unused-dependency (`cargo-shear`-compatible) audit, real workspace scan, and diff-Clippy classifier.
    check("ciGuard.domain_static_rules_and_clippy_diff", &mut checks, || {
        let bad_core = "pub fn tick() { let _ = std::time::Instant::now(); }\n";
        let v1 = lint_rust_file_source("crates/l2-trade-core/src/lib.rs", bad_core);
        if v1.len() != 1 || v1[0].rule != "no-wallclock-in-pure-core" {
            return Err(format!("expected 1 wallclock violation in *-core, got {v1:?}"));
        }
        let bad_verified = "pub fn calc() { let _ = std::time::SystemTime::now(); }\n";
        let v1b = lint_rust_file_source("crates/l2-economy-verified/src/lib.rs", bad_verified);
        if v1b.len() != 1 || v1b[0].rule != "no-wallclock-in-pure-core" {
            return Err(format!("expected 1 wallclock violation in *-verified, got {v1b:?}"));
        }
        let ok_core = "// Instant::now()\npub fn tick() -> &'static str { \"SystemTime::now()\" }\n#[cfg(test)]\nmod tests { fn t(buf: [u8; 4]) -> [u8; 4] { let _ = std::time::Instant::now(); buf } }\n";
        if !lint_rust_file_source("crates/l2-trade-core/src/lib.rs", ok_core).is_empty() {
            return Err("comments, strings, and #[cfg(test)] with [u8; 4] array signature must not trigger wallclock rule".to_string());
        }

        let bad_proto = "pub fn dec(x: Option<u8>) -> u8 { x.unwrap() }\n#[cfg(all(unix, not(test)))]\npub fn dec2(x: Result<u8, u8>) -> u8 { x.unwrap_err() }\n#[cfg(any(unix, test))]\npub fn dec3(x: Option<u8>) -> u8 { x.expect(\"boom\") }\npub fn dec_param(\n    buf: &[u8],\n    #[cfg(test)]\n    trace: bool\n) -> u8 {\n    buf.first().copied().unwrap()\n}\n";
        let v2 = lint_rust_file_source("crates/l2-c4-protocol/src/wire.rs", bad_proto);
        if v2.len() != 4 || v2.iter().any(|v| v.rule != "no-panic-unwrap-in-protocol") {
            return Err(format!("expected 4 protocol unwrap violations (incl. after #[cfg(test)] fn param), got {v2:?}"));
        }
        let ok_proto = "#[cfg(kani)]\nmod proofs { #[kani::proof] fn p(a: [u8; 4]) -> [u8; 4] { Some(a).unwrap() } }\n#[cfg(all(unix, test))]\nmod u_tests { fn t() { Some(2u8).unwrap(); } }\n";
        if !lint_rust_file_source("crates/l2-c4-protocol/src/wire.rs", ok_proto).is_empty() {
            return Err("#[cfg(kani)] with [u8; 4] and #[cfg(all(unix, test))] must not trigger protocol unwrap rule".to_string());
        }

        let bad_debit = "pub fn pay(opt: Option<&Tx>) -> Res<()> {\n    if let Some(tx) = opt {\n        tx.execute(\"UPDATE characters SET adena = adena - ?1 WHERE id = ?2 AND adena >= ?1\", [])?;\n        let _ = tx.execute(\"UPDATE characters SET sp = sp - ?1 WHERE id = ?2 AND sp >= ?1\", [])?;\n        let _u = tx.execute(\"UPDATE characters SET level = level - ?1 WHERE id = ?2 AND level >= ?1\", []).unwrap();\n    }\n    match opt {\n        Some(tx) => tx.execute(\"UPDATE characters SET exp = exp - ?1 WHERE id = ?2 AND exp >= ?1\", [])?,\n        None => 0,\n    };\n    Ok(())\n}\n";
        let v3 = lint_rust_file_source("crates/l2-server/src/persistence.rs", bad_debit);
        if v3.len() != 4 || v3.iter().any(|v| v.rule != "no-unchecked-conditional-debit-sql") {
            return Err(format!("expected 4 unchecked debit violations (bare + let _ = + let _u = + match =>), got {v3:?}"));
        }
        let ok_debit = "pub fn pay(opt: Option<&Tx>) -> Res<usize> {\n    let updated = match opt {\n        Some(tx) => tx.execute(\"UPDATE characters SET adena = adena - ?1 WHERE id = ?2 AND adena >= ?1\", [])?,\n        None => 0,\n    };\n    Ok(updated)\n}\n";
        if !lint_rust_file_source("crates/l2-server/src/persistence.rs", ok_debit).is_empty() {
            return Err("bound `let updated = match ... tx.execute(...)` must pass debit rule".to_string());
        }

        let bad_async = "pub struct S {\n    #[cfg(test)]\n    pub test_map: std::collections::HashMap<u64,\n        Vec<String>>,\n    pub prod_count: usize,\n}\npub struct S2 {\n    pub a: u8,\n    #[cfg(test)]\n    pub b: Vec<Option<u8>>\n}\npub enum E {\n    #[cfg(test)]\n    Flag = 1 << 2,\n    Prod,\n}\npub fn match_guard(x: u32) -> u32 {\n    match x {\n        #[cfg(test)]\n        v if v < 10 => { dbg!(v); v },\n        #[cfg(test)]\n        v if v <= 20 => dbg!(v),\n        _ => { todo!(); }\n    }\n}\n#[cfg(test)]\nconst CMP: bool = 1 < 2;\npub fn after_cfg_field() { todo!(); }\npub fn unimpl_fn() { unimplemented! {}; }\npub async fn net_loop(buf: [u8; 4]) -> [u8; 4] {\n    dbg!(42);\n    std::thread::sleep(std::time::Duration::from_millis(1));\n    buf\n}\n";
        let v45 = lint_rust_file_source("crates/l2-net-tokio/src/lib.rs", bad_async);
        if v45.len() != 5
            || v45[0].rule != "no-todo-dbg-in-prod"
            || v45[1].rule != "no-todo-dbg-in-prod"
            || v45[2].rule != "no-todo-dbg-in-prod"
            || v45[3].rule != "no-todo-dbg-in-prod"
            || v45[4].rule != "no-blocking-sleep-in-async"
        {
            return Err(format!("expected 4 no-todo-dbg-in-prod (incl. after match < guard, enum <<, and nested-generic #[cfg(test)] fields) + 1 no-blocking-sleep-in-async, got {v45:?}"));
        }
        let ok_async_and_sync = "pub fn sync_sleep() { std::thread::sleep(std::time::Duration::from_millis(1)); }\npub async fn async_ok() { tokio::time::sleep(std::time::Duration::from_millis(1)).await; }\n#[cfg(test)]\nfn where_helper<T, U>(_a: T, _b: U) where T: Clone, U: Copy { dbg!(1); todo!(); }\n#[cfg(test)]\nmod tests { fn t() { dbg!(1); todo!(); } }\n";
        if !lint_rust_file_source("crates/l2-net-tokio/src/lib.rs", ok_async_and_sync).is_empty() {
            return Err("sync thread::sleep, async tokio::time::sleep, and #[cfg(test)] dbg!/todo! must pass".to_string());
        }

        // Rule 6: `no-unconditional-oracle-fail` (paired positive + negative controls incl. multi-line, nested/expression conditionals, struct-literal bypass, mod.rs exclusion)
        let bad_oracle = "pub fn run(ctx: &mut OracleCtx, cond: bool) {\n    ctx.fail(\"a\", \"g\", None, None, \"stub\", None);\n    ctx\n        .fail(\"m1\", \"g\", None, None, \"multiline1\", None);\n    ctx.\n        fail(\"m2\", \"g\", None, None, \"multiline2\", None);\n    ctx.fail\n        (\"m3\", \"g\", None, None, \"multiline3\", None);\n    let r#match = 1; let _ = r#match; { ctx.fail(\"raw\", \"g\", None, None, \"stub\", None); }\n    let _ = S { x: if cond { 1 } else { 2 }, y: { ctx.fail(\"byp\", \"g\", None, None, \"stub\", None); } };\n    let f = || {\n        ctx.fail(\"b\", \"g\", None, None, \"stub2\", None);\n    };\n    f();\n}\n#[cfg(test)]\nmod tests { fn t(ctx: &mut OracleCtx) { ctx.fail(\"t\", \"g\", None, None, \"ok\", None); } }\n";
        let v6 = lint_rust_file_source("crates/l2-base-c4-verifier/src/oracles/sample.rs", bad_oracle);
        if v6.len() != 7
            || v6.iter().any(|v| v.rule != "no-unconditional-oracle-fail")
        {
            return Err(format!("expected 7 no-unconditional-oracle-fail violations, got {v6:?}"));
        }
        if !lint_rust_file_source("crates/l2-base-c4-verifier/src/oracles/mod.rs", bad_oracle).is_empty() {
            return Err("oracles/mod.rs must be excluded from no-unconditional-oracle-fail".to_string());
        }
        let ok_oracle = "pub fn run(ctx: &mut OracleCtx, ok: bool, r: Result<(), &str>, chk: Option<OracleCheck>, foo: &Foo, st: OracleStatus, opt: Option<bool>) {\n    foo.ctx.fail(\"not-oracle\");\n    if st == OracleStatus::Fail { ctx.fail(\"enum\", \"g\", None, None, \"bad\", None); }\n    if Foo { a: 1 } == y { ctx.fail(\"lit\", \"g\", None, None, \"bad\", None); }\n    if ok { ctx.pass(\"a\", \"g\", \"ok\"); } else if let Some(OracleCheck { status: _, .. }) = chk { ctx.fail(\"s\", \"g\", None, None, \"bad\", None); } else { ctx.fail(\"a\", \"g\", None, None, \"bad\", None); }\n    if let OracleCheck { status: _, .. } = c { ctx.fail(\"s2\", \"g\", None, None, \"bad\", None); }\n    if let Some(_x) = opt.map(|v| if v { 1 } else { 2 }) { ctx.fail(\"nested\", \"g\", None, None, \"bad\", None); }\n    if let Some(_v) = match opt { Some(x) => Some(x), None => None } { ctx.fail(\"unparen_match\", \"g\", None, None, \"bad\", None); }\n    if let Some(_v) = if ok { Some(1) } else { None } { ctx.fail(\"unparen_if\", \"g\", None, None, \"bad\", None); }\n    let _ = Some(match r { Ok(()) => (), Err(e) => { ctx.fail(\"expr\", \"g\", None, None, e, None); } });\n    let _ = if ok { true } else { ctx.fail(\"expr2\", \"g\", None, None, \"bad\", None); false }.then(|| ());\n    match r.map_err(|e| { e }) {\n        Ok(()) => ctx.pass(\"b\", \"g\", \"ok\"),\n        Err(e) => { ctx.fail(\"b\", \"g\", None, None, e, None); },\n    }\n}\n";
        if !lint_rust_file_source("crates/l2-base-c4-verifier/src/oracles/sample.rs", ok_oracle).is_empty() {
            return Err("conditional if/else, unparenthesized/nested header if/match, expression-position match/else, enum/struct headers, foo.ctx.fail, and match-arm ctx.fail() must pass no-unconditional-oracle-fail".to_string());
        }

        // Rule 7: `no-rw-sqlite-in-oracles` (paired positive + negative controls incl. multiline/spaced, VFS, conflict/schema SQL clauses, and smokes:: RW bypass)
        let bad_sql_oracle = "pub fn seed(p: &std::path::Path) {\n    let conn = rusqlite::Connection::\n        open (p).unwrap();\n    let _ = rusqlite::Connection::open_with_flags_and_vfs(p, rusqlite::OpenFlags::default(), \"unix\");\n    let _ = crate::smokes::open_db(p);\n    let _ = conn.execute(\"INSERT OR IGNORE INTO items (id) VALUES (1)\", []);\n    let _ = conn.execute(\"UPDATE OR REPLACE main.characters SET level = 74 WHERE id = 1\", []);\n    let _ = conn.execute(\"UPDATE main.characters SET level = 74 WHERE id = 1\", []);\n    let _ = conn.execute(\"DELETE FROM items WHERE id = 1\", []);\n}\n#[cfg(test)]\nmod tests { fn t(p: &std::path::Path) { let _ = rusqlite::Connection::open(p); let _ = \"INSERT OR IGNORE INTO items VALUES (1)\"; } }\n";
        let v7 = lint_rust_file_source("crates/l2-base-c4-verifier/src/oracles/sample.rs", bad_sql_oracle);
        if v7.len() != 7 || v7.iter().any(|v| v.rule != "no-rw-sqlite-in-oracles") {
            return Err(format!("expected 7 no-rw-sqlite-in-oracles violations, got {v7:?}"));
        }
        if !lint_rust_file_source("crates/l2-base-c4-verifier/src/oracles/mod.rs", bad_sql_oracle).is_empty() {
            return Err("oracles/mod.rs must be excluded from no-rw-sqlite-in-oracles".to_string());
        }
        let ok_sql_oracle = "pub fn inspect(p: &std::path::Path) -> Result<i64, String> {\n    let conn = crate::oracles::open_db_readonly(p)?;\n    conn.query_row(\"SELECT COUNT(*) FROM items WHERE amount > 0\", [], |r| r.get(0)).map_err(|e| e.to_string())\n}\n";
        if !lint_rust_file_source("crates/l2-base-c4-verifier/src/oracles/sample.rs", ok_sql_oracle).is_empty() {
            return Err("open_db_readonly + SELECT query must pass no-rw-sqlite-in-oracles".to_string());
        }

        let sample_toml = "[package] # inline comment\nname = \"l2-sample\"\n[dependencies]\nl2-used-core = {\n  path = \"../l2-used-core\",\n  default-features = false\n}\nl2-dead-core = { path = \"../l2-dead-core\" }\nl2-ignored-core = { path = \"../l2-ignored-core\" }\n[[bin]]\nname = \"l2-sample-bin\"\npath = \"src/main.rs\"\n[dev-dependencies]\nbolero = \"0.13\"\nproptest = \"1\"\n[[test]]\nname = \"integ\"\npath = \"tests/integ.rs\"\n[package.metadata.cargo-shear]\nignored = [\"l2-ignored-core\"]\n";
        let dep_viols = check_crate_unused_dependencies(
            "crates/l2-sample/Cargo.toml",
            sample_toml,
            &["use l2_used_core::foo;"],
            &[
                "use l2_used_core::foo;",
                "use l2_dead_core::only_in_test;",
                "use proptest::prelude::*;",
            ],
        );
        if dep_viols.len() != 2
            || dep_viols[0].rule != "unused-dependency"
            || dep_viols[0].snippet != "l2-dead-core"
            || dep_viols[1].rule != "unused-dev-dependency"
            || dep_viols[1].snippet != "bolero"
        {
            return Err(format!("expected [l2-dead-core unused-dependency, bolero unused-dev-dependency] with proptest/[[bin]]/[[test]] clean, got {dep_viols:?}"));
        }

        let live = run_domain_static_lint(repo_root)?;
        if !live.ok || live.scanned_files < 250 {
            return Err(format!(
                "expected workspace domain lint ok=true with >=250 files, got ok={} files={} violations={:?}",
                live.ok, live.scanned_files, live.violations
            ));
        }

        let diff = "+++ b/crates/l2-server/src/foo.rs\n@@ -5,2 +4,0 @@\n@@ -10,0 +11,3 @@\n@@ -25 +28 @@\n+++ b/crates/l2-combat-verified/src/lib.rs\n@@ -1,0 +2,3 @@\n";
        let changed = parse_unified_zero_diff(diff);
        if changed.get("crates/l2-server/src/foo.rs") != Some(&vec![(11, 13), (28, 28)]) {
            return Err(format!("delete-only hunk must not add changed lines: {changed:?}"));
        }
        if classify_clippy_diagnostic_span(
            "clippy::unwrap_used",
            "warning",
            "crates/l2-server/src/foo.rs",
            9,
            12,
            "l2-server",
            &changed,
            &std::collections::BTreeMap::new(),
        ) != Some(ClippyVerdict::Error)
        {
            return Err("multi-line span 9..=12 overlapping changed line 11..=13 must be Error".to_string());
        }
        let lexed = lex_rust_source("fn prod() {\n}\n#[cfg(test)]\nmod tests {\n    fn t(a: [u8; 4]) {}\n}\n");
        let ranges = find_non_prod_line_ranges(&lexed.scrubbed);
        if ranges != vec![(3, 6)] {
            return Err(format!("unexpected non-prod ranges: {ranges:?}"));
        }
        let mut non_prod = std::collections::BTreeMap::new();
        non_prod.insert("crates/l2-server/src/foo.rs".to_string(), vec![(28, 35)]);

        if classify_clippy_diagnostic(
            "clippy::unwrap_used",
            "warning",
            "crates/l2-server/src/foo.rs",
            12,
            "l2-server",
            &changed,
            &non_prod,
        ) != Some(ClippyVerdict::Error)
        {
            return Err("unwrap_used on changed prod line must be Error".to_string());
        }
        if classify_clippy_diagnostic(
            "clippy::eq_op",
            "error",
            "crates/l2-server/src/foo.rs",
            11,
            "l2-server",
            &changed,
            &non_prod,
        ) != Some(ClippyVerdict::Error)
        {
            return Err("deny-level clippy::correctness lint (clippy::eq_op) on changed line must be Error".to_string());
        }
        if classify_clippy_diagnostic(
            "clippy::cast_possible_truncation",
            "warning",
            "crates/l2-server/src/foo.rs",
            13,
            "l2-server",
            &changed,
            &non_prod,
        ) != Some(ClippyVerdict::Warn)
        {
            return Err("cast_possible_truncation on non-verified prod line must be Warn".to_string());
        }
        if classify_clippy_diagnostic(
            "clippy::cast_possible_truncation",
            "warning",
            "crates/l2-combat-verified/src/lib.rs",
            3,
            "l2-combat-verified",
            &changed,
            &non_prod,
        )
        .is_some()
        {
            return Err("cast_possible_truncation in *-verified crate must be exempt".to_string());
        }
        if classify_clippy_diagnostic(
            "clippy::unwrap_used",
            "warning",
            "crates/l2-server/src/foo.rs",
            28,
            "l2-server",
            &changed,
            &non_prod,
        )
        .is_some()
        {
            return Err("unwrap_used inside #[cfg(test)] line must be exempt".to_string());
        }
        if classify_clippy_diagnostic(
            "clippy::todo",
            "warning",
            "crates/l2-server/src/foo.rs",
            28,
            "l2-server",
            &changed,
            &non_prod,
        ) != Some(ClippyVerdict::Error)
        {
            return Err("non-exempt hard lint (clippy::todo) inside #[cfg(test)] must still be Error".to_string());
        }
        if classify_clippy_diagnostic(
            "clippy::unwrap_used",
            "warning",
            "crates/l2-server/src/foo.rs",
            99,
            "l2-server",
            &changed,
            &non_prod,
        )
        .is_some()
        {
            return Err("untouched line 99 must be ignored".to_string());
        }
        for lint in [
            "clippy::disallowed_methods",
            "clippy::disallowed_types",
            "clippy::mem_forget",
            "clippy::mut_mutex_lock",
            "clippy::rc_mutex",
            "clippy::large_futures",
            "clippy::lossy_float_literal",
            "clippy::undocumented_unsafe_blocks",
        ] {
            if classify_clippy_diagnostic(
                lint,
                "warning",
                "crates/l2-server/src/foo.rs",
                11,
                "l2-server",
                &changed,
                &non_prod,
            ) != Some(ClippyVerdict::Error)
            {
                return Err(format!("{lint} on changed prod line must be Error"));
            }
            if classify_clippy_diagnostic(
                lint,
                "warning",
                "crates/l2-server/src/foo.rs",
                28,
                "l2-server",
                &changed,
                &non_prod,
            ) != Some(ClippyVerdict::Error)
            {
                return Err(format!("{lint} inside #[cfg(test)] must still be Error"));
            }
            if classify_clippy_diagnostic(
                lint,
                "warning",
                "crates/l2-server/src/foo.rs",
                99,
                "l2-server",
                &changed,
                &non_prod,
            )
            .is_some()
            {
                return Err(format!("{lint} on untouched line 99 must be ignored"));
            }
        }

        Ok(())
    })?;

    // 8. --strict CLI parsing & --timeout-ms upper bound.
    check("cli.strict_and_timeout_cap", &mut checks, || {
        let cwd = Path::new("/tmp");
        let ok = parse_args(["--strict", "--timeout-ms", "15000", "--skip-formal"], cwd)?;
        if !ok.strict || ok.mode != "strict" || ok.timeout_ms != 15_000 || !ok.skip_formal {
            return Err(format!("unexpected parsed strict opts: {ok:?}"));
        }
        let max_str = MAX_TIMEOUT_MS.to_string();
        let at_cap = parse_args(["--strict", "--timeout-ms", &max_str], cwd)?;
        if at_cap.timeout_ms != MAX_TIMEOUT_MS {
            return Err("expected MAX_TIMEOUT_MS to be accepted".to_string());
        }
        let over = (MAX_TIMEOUT_MS + 1).to_string();
        if parse_args(["--strict", "--timeout-ms", &over], cwd).is_ok() {
            return Err("expected --timeout-ms above MAX_TIMEOUT_MS to be rejected".to_string());
        }
        for bad in [
            vec!["--strict", "--selftest"],
            vec!["--strict", "--ci-guard"],
            vec!["--strict", "--clippy-diff"],
            vec!["--strict", "--ci-smoke", "--binary", "/tmp/l2-server"],
            vec!["--selftest", "--ci-smoke", "--binary", "/tmp/l2-server"],
            vec!["--strict", "--binary", "/tmp/l2-server"],
            vec!["--strict", "--suite", "exp"],
            vec!["--strict", "--module", "town_npcs"],
            vec!["--strict", "--module", "c4_services_world"],
            vec!["--module", "town_npcs", "--suite", "exp"],
            vec!["--module", "town_npcs", "--selftest"],
            vec!["--module", "nonexistent_module"],
            vec!["--module"],
            vec!["--check", "damage_shield"],
            vec!["--strict", "--check", "damage_shield"],
            vec!["--module", "c4_combat_skills", "--check"],
            vec!["--module", "c4_combat_skills", "--check", "--json"],
            vec!["--jobs"],
            vec!["--jobs", "0"],
            vec!["--jobs", "13"],
            vec!["--jobs", "abc"],
        ] {
            if parse_args(bad, cwd).is_ok() {
                return Err("expected conflicting/disallowed flags to be rejected".to_string());
            }
        }
        for (raw, expected) in [
            ("lobby_relog", OracleModuleName::LobbyRelog),
            ("town-npcs", OracleModuleName::TownNpcs),
            ("combat_ai_pets", OracleModuleName::CombatAiPets),
            ("clans-economy-endgame", OracleModuleName::ClansEconomyEndgame),
            ("c4_services_world", OracleModuleName::C4ServicesWorld),
            ("c4-combat-skills", OracleModuleName::C4CombatSkills),
            ("c4_party_pets_ai", OracleModuleName::C4PartyPetsAi),
            ("c4-endgame-systems", OracleModuleName::C4EndgameSystems),
            ("exhaustive-sweeps", OracleModuleName::ExhaustiveSweeps),
        ] {
            let parsed = parse_args(["--module", raw, "--json"], cwd)?;
            if parsed.module != Some(expected) || parsed.mode != "module" || !parsed.json {
                return Err(format!("unexpected parsed --module {raw}: {parsed:?}"));
            }
            if OracleModuleName::parse(expected.as_str())? != expected {
                return Err(format!("round-trip mismatch for {}", expected.as_str()));
            }
        }
        // Exhaustively verify --check acceptance/rejection across all 8 OracleModuleName variants.
        for (raw, module_name) in [
            ("lobby_relog", OracleModuleName::LobbyRelog),
            ("town_npcs", OracleModuleName::TownNpcs),
            ("combat_ai_pets", OracleModuleName::CombatAiPets),
            ("clans_economy_endgame", OracleModuleName::ClansEconomyEndgame),
            ("c4_services_world", OracleModuleName::C4ServicesWorld),
            ("c4_combat_skills", OracleModuleName::C4CombatSkills),
            ("c4_party_pets_ai", OracleModuleName::C4PartyPetsAi),
            ("c4_endgame_systems", OracleModuleName::C4EndgameSystems),
            ("exhaustive_sweeps", OracleModuleName::ExhaustiveSweeps),
        ] {
            let res = parse_args(["--module", raw, "--check", "probe"], cwd);
            if module_name.supports_check_filter() {
                let parsed = res?;
                if parsed.check_filter.as_deref() != Some("probe") {
                    return Err(format!("expected --check probe for supported module {raw}"));
                }
            } else if res.is_ok() {
                return Err(format!("expected --check rejection for unsupported module {raw}"));
            }
        }
        for valid_jobs in [1usize, 6, 12] {
            let raw_j = valid_jobs.to_string();
            let parsed = parse_args(["--module", "c4_combat_skills", "--jobs", &raw_j], cwd)?;
            if parsed.jobs != valid_jobs {
                return Err(format!("expected jobs={valid_jobs}, got {}",parsed.jobs));
            }
        }
        let matched = crate::oracles::matching_checks_in_module(
            OracleModuleName::C4CombatSkills,
            "damage_shield",
        );
        if matched != vec!["c4_combat_skills::damage_shield_additive_no_bow"] {
            return Err(format!("unexpected --check match set: {matched:?}"));
        }
        let zero_match = crate::oracles::matching_checks_in_module(
            OracleModuleName::C4CombatSkills,
            "damage-shield-typo",
        );
        if !zero_match.is_empty() {
            return Err(format!("expected 0 matches for typo filter, got {zero_match:?}"));
        }
        let sweep_matched = crate::oracles::matching_checks_in_module(
            OracleModuleName::ExhaustiveSweeps,
            "sweep_all_skills",
        );
        if sweep_matched != vec!["exhaustive_sweeps::sweep_all_skills"] {
            return Err(format!(
                "unexpected exhaustive_sweeps --check match set: {sweep_matched:?}"
            ));
        }
        let sweep_all = crate::oracles::matching_checks_in_module(
            OracleModuleName::ExhaustiveSweeps,
            "exhaustive_sweeps::",
        );
        if sweep_all.len() != 3 {
            return Err(format!(
                "expected 3 exhaustive_sweeps checks, got {}",
                sweep_all.len()
            ));
        }
        let sweep_zero = crate::oracles::matching_checks_in_module(
            OracleModuleName::ExhaustiveSweeps,
            "nonexistent-sweep-check",
        );
        if !sweep_zero.is_empty() {
            return Err(format!(
                "expected 0 exhaustive_sweeps typo matches, got {sweep_zero:?}"
            ));
        }
        // Verify ServerSlotGate clamps 0 -> 1, truly allows 2 concurrent holders (positive control via Barrier),
        // never exceeds cap=2 (negative control), and completes all 6 workers cleanly.
        {
            use std::sync::atomic::{AtomicUsize, Ordering};
            if crate::oracles::ServerSlotGate::new(0).max_slots() != 1 {
                return Err("ServerSlotGate::new(0) must clamp max_slots to 1".to_string());
            }
            let gate = crate::oracles::ServerSlotGate::new(2);
            if gate.max_slots() != 2 {
                return Err(format!("expected max_slots=2, got {}",gate.max_slots()));
            }
            let current = AtomicUsize::new(0);
            let peak = AtomicUsize::new(0);
            let completed = AtomicUsize::new(0);
            let barrier = std::sync::Barrier::new(2);
            std::thread::scope(|s| {
                for idx in 0..6usize {
                    let g = std::sync::Arc::clone(&gate);
                    let cur = &current;
                    let pk = &peak;
                    let done = &completed;
                    let bar = &barrier;
                    s.spawn(move || {
                        let _guard = g.acquire();
                        let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                        pk.fetch_max(now, Ordering::SeqCst);
                        if idx < 2 {
                            // Proves 2 holders truly execute concurrently (would deadlock if serialized to 1).
                            bar.wait();
                        } else {
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        cur.fetch_sub(1, Ordering::SeqCst);
                        done.fetch_add(1, Ordering::SeqCst);
                    });
                }
            });
            if peak.load(Ordering::SeqCst) != 2
                || current.load(Ordering::SeqCst) != 0
                || completed.load(Ordering::SeqCst) != 6
            {
                return Err(format!(
                    "ServerSlotGate check failed (peak={}, final_active={}, completed={})",
                    peak.load(Ordering::SeqCst),
                    current.load(Ordering::SeqCst),
                    completed.load(Ordering::SeqCst)
                ));
            }
        }
        Ok(())
    })?;

    check("wire.parity_decoders_controls", &mut checks, || {
        use crate::wire_client::{
            decode_confirm_dlg, decode_door_info, decode_door_status_update, decode_drop_item,
            decode_ex_fishing_start, decode_magic_skill_canceld, decode_magic_skill_use,
            decode_multi_sell_list, decode_pet_info_summary, decode_pet_item_list,
            decode_purchase_list, decode_recipe_shop_item_info, decode_ssq_status, ex_sub_opcode,
            SsqStatusDecoded,
        };
        use l2_c4_protocol::wire::PacketWriter;

        // MultiSellList (0xd0) positive + negative
        let mut ms = PacketWriter::new(0xd0);
        ms.write_d(42).write_d(1).write_d(1).write_d(40).write_d(1)
            .write_d(7).write_c(1).write_h(1).write_h(1)
            .write_h(100).write_d(16).write_h(0).write_d(1).write_h(0)
            .write_h(57).write_h(0).write_d(500).write_h(0);
        let ms_bytes = ms.finish(false);
        let ms_dec = decode_multi_sell_list(&ms_bytes).map_err(|e| format!("multisell: {e}"))?;
        if ms_dec.list_id != 42 || ms_dec.entries.len() != 1 || ms_dec.entries[0].ingredients != vec![(57, 500)] {
            return Err(format!("multisell mismatch: {ms_dec:?}"));
        }
        if decode_multi_sell_list(&ms_bytes[..10]).is_ok() {
            return Err("truncated multisell must fail".to_string());
        }

        // DoorInfo (0x4c) & DoorStatusUpdate (0x4d) positive + negative
        let mut di = PacketWriter::new(0x4c);
        di.write_d(5001).write_d(19210001);
        let di_b = di.finish(false);
        let di_d = decode_door_info(&di_b).map_err(|e| format!("door_info: {e}"))?;
        if di_d.object_id != 5001 || di_d.door_id != 19210001 {
            return Err(format!("door_info mismatch: {di_d:?}"));
        }
        if decode_door_info(&[0x4c, 1, 2]).is_ok() {
            return Err("truncated door_info must fail".to_string());
        }
        let mut ds = PacketWriter::new(0x4d);
        ds.write_d(5001).write_d(1).write_d(0).write_d(1).write_d(19210001).write_d(1000).write_d(700);
        let ds_b = ds.finish(false);
        let ds_d = decode_door_status_update(&ds_b).map_err(|e| format!("door_status: {e}"))?;
        if ds_d.is_open || !ds_d.attackable || ds_d.hp != 700 {
            return Err(format!("door_status mismatch: {ds_d:?}"));
        }
        if decode_door_status_update(&ds_b[..12]).is_ok() {
            return Err("truncated door_status must fail".to_string());
        }

        // MagicSkillUse (0x48), MagicSkillCanceld (0x49), DropItem (0x0c)
        let mut msu = PacketWriter::new(0x48);
        msu.write_d(1).write_d(2).write_d(1016).write_d(3).write_d(6000).write_d(15000).write_d(10).write_d(20).write_d(30);
        let msu_b = msu.finish(false);
        let msu_d = decode_magic_skill_use(&msu_b).map_err(|e| format!("msu: {e}"))?;
        if msu_d.skill_id != 1016 || msu_d.target_id != 2 || msu_d.hit_time_ms != 6000 {
            return Err(format!("msu mismatch: {msu_d:?}"));
        }
        if decode_magic_skill_use(&msu_b[..12]).is_ok() {
            return Err("truncated msu must fail".to_string());
        }
        let mut msc = PacketWriter::new(0x49);
        msc.write_d(99);
        let msc_b = msc.finish(false);
        if decode_magic_skill_canceld(&msc_b).map_err(|e| format!("msc: {e}"))? != 99 {
            return Err("msc actor id mismatch".to_string());
        }
        if decode_magic_skill_canceld(&[0x49, 1]).is_ok() {
            return Err("truncated msc must fail".to_string());
        }
        let mut dr = PacketWriter::new(0x0c);
        dr.write_d(10).write_d(20).write_d(57).write_d(1).write_d(2).write_d(3).write_d(1).write_d(500);
        let dr_b = dr.finish(false);
        let dr_d = decode_drop_item(&dr_b).map_err(|e| format!("drop: {e}"))?;
        if dr_d.dropper_id != 10 || dr_d.item_id != 57 || !dr_d.stackable || dr_d.amount != 500 {
            return Err(format!("drop mismatch: {dr_d:?}"));
        }
        if decode_drop_item(&dr_b[..10]).is_ok() {
            return Err("truncated drop must fail".to_string());
        }

        // ConfirmDlg (0xed): C4 656 has no trailing duration/requester dwords.
        let mut cd = PacketWriter::new(0xed);
        cd.write_d(1510).write_d(1).write_d(0).write_s("HeadlessChar1");
        let cd_b = cd.finish(false);
        let cd_d = decode_confirm_dlg(&cd_b).map_err(|e| format!("confirm_dlg: {e}"))?;
        if cd_d.message_id != 1510 || cd_d.requester_id.is_some() || cd_d.params.len() != 1 {
            return Err(format!("confirm_dlg mismatch: {cd_d:?}"));
        }
        if decode_confirm_dlg(&cd_b[..5]).is_ok() {
            return Err("truncated confirm_dlg must fail".to_string());
        }

        // HennaEquipList (0xe2), HennaItemInfo (0xe3), HennaInfo (0xe4),
        // HennaUnequipList (0xe5), HennaItemRemoveInfo (0xe6)
        {
            use crate::wire_client::{
                decode_henna_equip_list, decode_henna_info, decode_henna_item_info,
                decode_henna_item_remove_info, decode_henna_unequip_list,
            };
            let mut he = PacketWriter::new(0xe2);
            he.write_d(500_000).write_d(3).write_d(1)
                .write_d(169).write_d(4613).write_d(10).write_d(628_000).write_d(1);
            let he_b = he.finish(false);
            let he_d = decode_henna_equip_list(&he_b).map_err(|e| format!("henna_equip_list: {e}"))?;
            if he_d.adena != 500_000 || he_d.slots != 3 || he_d.rows.len() != 1 || he_d.rows[0].symbol_id != 169 {
                return Err(format!("henna_equip_list mismatch: {he_d:?}"));
            }
            if decode_henna_equip_list(&he_b[..10]).is_ok() {
                return Err("truncated henna_equip_list must fail".to_string());
            }
            let mut hi = PacketWriter::new(0xe3);
            hi.write_d(169).write_d(4613).write_d(10).write_d(628_000).write_d(1).write_d(900_000);
            for (cur, proj) in [(21, 21i8), (40, 44), (43, 39), (25, 25), (30, 30), (11, 11)] {
                hi.write_d(cur).write_c(proj as u8);
            }
            let hi_b = hi.finish(false);
            let hi_d = decode_henna_item_info(&hi_b).map_err(|e| format!("henna_item_info: {e}"))?;
            if hi_d.symbol_id != 169 || hi_d.projected_stats[1] != 44 || hi_d.projected_stats[2] != 39 {
                return Err(format!("henna_item_info mismatch: {hi_d:?}"));
            }
            if decode_henna_item_info(&hi_b[..20]).is_ok() {
                return Err("truncated henna_item_info must fail".to_string());
            }
            let mut hinfo = PacketWriter::new(0xe4);
            for d in [0i8, 5, -4, 0, -4, 0] {
                hinfo.write_c(d as u8);
            }
            hinfo.write_d(3).write_d(2).write_d(169).write_d(169).write_d(170).write_d(170);
            let hinfo_b = hinfo.finish(false);
            let hinfo_d = decode_henna_info(&hinfo_b).map_err(|e| format!("henna_info: {e}"))?;
            if hinfo_d.stat_deltas != [0, 5, -4, 0, -4, 0] || hinfo_d.drawn_symbol_ids != vec![169, 170] {
                return Err(format!("henna_info mismatch: {hinfo_d:?}"));
            }
            if decode_henna_info(&hinfo_b[..10]).is_ok() {
                return Err("truncated henna_info must fail".to_string());
            }
            let mut hu = PacketWriter::new(0xe5);
            hu.write_d(500_000).write_d(3).write_d(1)
                .write_d(169).write_d(4613).write_d(5).write_d(125_600).write_d(1);
            let hu_b = hu.finish(false);
            let hu_d = decode_henna_unequip_list(&hu_b).map_err(|e| format!("henna_unequip_list: {e}"))?;
            if hu_d.rows.len() != 1 || hu_d.rows[0].amount != 5 {
                return Err(format!("henna_unequip_list mismatch: {hu_d:?}"));
            }
            let mut hri = PacketWriter::new(0xe6);
            hri.write_d(169).write_d(4613).write_d(5).write_d(125_600).write_d(1).write_d(500_000);
            for (cur, proj) in [(21, 21i8), (44, 40), (39, 43), (25, 25), (30, 30), (11, 11)] {
                hri.write_d(cur).write_c(proj as u8);
            }
            let hri_b = hri.finish(false);
            let hri_d = decode_henna_item_remove_info(&hri_b).map_err(|e| format!("henna_item_remove_info: {e}"))?;
            if hri_d.amount != 5 || hri_d.projected_stats[1] != 40 {
                return Err(format!("henna_item_remove_info mismatch: {hri_d:?}"));
            }
        }

        // ExFishingStart (0xfe 0x13, 23 bytes (ch)ddddd) & ex_sub_opcode
        let mut fs_b = Vec::with_capacity(23);
        fs_b.push(0xfe);
        fs_b.extend_from_slice(&0x13i16.to_le_bytes());
        for v in [5i32, 1, 100, 200, -3000] {
            fs_b.extend_from_slice(&v.to_le_bytes());
        }
        if ex_sub_opcode(&fs_b) != Some(0x13) {
            return Err("ex_sub_opcode mismatch".to_string());
        }
        let fs_d = decode_ex_fishing_start(&fs_b).map_err(|e| format!("fishing_start: {e}"))?;
        if fs_d.object_id != 5 || fs_d.fish_type != 1 || fs_d.x != 100 || fs_d.y != 200 || fs_d.z != -3000 {
            return Err(format!("fishing_start mismatch: {fs_d:?}"));
        }
        if decode_ex_fishing_start(&fs_b[..22]).is_ok() {
            return Err("truncated 22-byte ex_fishing_start must fail".to_string());
        }
        if decode_ex_fishing_start(&[0xfe, 0x14, 0x00, 0, 0, 0, 0]).is_ok() {
            return Err("wrong ex fishing subopcode must fail".to_string());
        }

        // RecipeShopItemInfo (0xda, 25 bytes cdddddd)
        let mut rsi_b = Vec::with_capacity(25);
        rsi_b.push(0xda);
        for v in [10i32, 20, 75, 100, 1, 250] {
            rsi_b.extend_from_slice(&v.to_le_bytes());
        }
        let rsi_d =
            decode_recipe_shop_item_info(&rsi_b).map_err(|e| format!("recipe_shop_item_info: {e}"))?;
        if rsi_d.crafter_id != 10
            || rsi_d.recipe_id != 20
            || rsi_d.mp != 75
            || rsi_d.max_mp != 100
            || rsi_d.status != 1
            || rsi_d.cost != 250
        {
            return Err(format!("recipe_shop_item_info mismatch: {rsi_d:?}"));
        }
        if decode_recipe_shop_item_info(&rsi_b[..24]).is_ok() {
            return Err("truncated 24-byte recipe_shop_item_info must fail".to_string());
        }

        // PetItemList (0xb2)
        let mut pil = PacketWriter::new(0xb2);
        pil.write_h(1).write_h(0).write_d(301).write_d(2515).write_d(5).write_h(0).write_h(0xff).write_h(0).write_d(0).write_h(0).write_h(0);
        let pil_b = pil.finish(false);
        let pil_d = decode_pet_item_list(&pil_b).map_err(|e| format!("pet_item_list: {e}"))?;
        if pil_d.len() != 1 || pil_d[0].item_id != 2515 || pil_d[0].amount != 5 {
            return Err(format!("pet_item_list mismatch: {pil_d:?}"));
        }
        if decode_pet_item_list(&pil_b[..10]).is_ok() {
            return Err("truncated pet_item_list must fail".to_string());
        }

        // SSQStatus (0xf5) page 3 & PurchaseList (0x11)
        let mut ssq = PacketWriter::new(0xf5);
        ssq.write_c(3).write_c(1).write_c(10).write_c(35).write_c(3)
            .write_c(1).write_c(2).write_c(40).write_c(60)
            .write_c(2).write_c(1).write_c(55).write_c(45)
            .write_c(3).write_c(0).write_c(10).write_c(10);
        let ssq_b = ssq.finish(false);
        match decode_ssq_status(&ssq_b).map_err(|e| format!("ssq_status: {e}"))? {
            SsqStatusDecoded::Page3 { period: 1, seals } if seals.len() == 3 && seals[0] == (1, 2, 40, 60) => {}
            other => return Err(format!("ssq_status mismatch: {other:?}")),
        }
        if decode_ssq_status(&[0xf5, 3]).is_ok() {
            return Err("truncated ssq_status must fail".to_string());
        }

        let mut pl = PacketWriter::new(0x11);
        pl.write_d(1000).write_d(77).write_h(1)
            .write_h(0).write_d(1).write_d(1060).write_d(0).write_h(0).write_h(0).write_d(0).write_h(0).write_h(0).write_h(0).write_d(50);
        let pl_b = pl.finish(false);
        let pl_d = decode_purchase_list(&pl_b).map_err(|e| format!("purchase_list: {e}"))?;
        if pl_d.list_id != 77 || pl_d.entries != vec![(1060, 50)] {
            return Err(format!("purchase_list mismatch: {pl_d:?}"));
        }
        if decode_purchase_list(&pl_b[..10]).is_ok() {
            return Err("truncated purchase_list must fail".to_string());
        }

        // PetInfo (0xb1) positive (including 1_000_000 template offset strip) + negative
        let mut pi = PacketWriter::new(0xb1);
        pi.write_d(2).write_d(9001).write_d(1_012_077).write_d(0)
            .write_d(10).write_d(20).write_d(-3000).write_d(0).write_d(0)
            .write_d(200).write_d(280).write_d(140).write_d(80);
        for _ in 0..6 {
            pi.write_d(0);
        }
        for _ in 0..4 {
            pi.write_f(1.0);
        }
        for _ in 0..3 {
            pi.write_d(0);
        }
        for _ in 0..5 {
            pi.write_c(0);
        }
        pi.write_s("HeadlessWolf").write_s("").write_d(0)
            .write_d(0).write_d(0) // owner_pvp, owner_karma
            .write_d(100).write_d(1000) // fed, max_fed
            .write_d(100).write_d(200).write_d(50).write_d(100) // hp, max_hp, mp, max_mp
            .write_d(0).write_d(15).write_d(0) // sp, level, exp
            .write_d(0).write_d(0) // exp_this, exp_next
            .write_d(120).write_d(5000); // load, max_load
        let pi_b = pi.finish(false);
        let pi_d = decode_pet_info_summary(&pi_b).map_err(|e| format!("pet_info: {e}"))?;
        if pi_d.template_id != 12_077
            || pi_d.name != "HeadlessWolf"
            || pi_d.max_fed != 1000
            || pi_d.load != 120
            || pi_d.max_load != 5000
        {
            return Err(format!("pet_info mismatch: {pi_d:?}"));
        }
        if decode_pet_info_summary(&pi_b[..16]).is_ok() {
            return Err("truncated pet_info must fail".to_string());
        }

        // SSQStatus (0xf5) page 1 positive + negative
        let mut ssq1 = PacketWriter::new(0xf5);
        ssq1.write_c(1).write_c(2)
            .write_d(5).write_d(1260).write_d(1261) // cycle, period_msg, rem_msg
            .write_c(1).write_c(1) // player_cabal, player_seal
            .write_d(100).write_d(200) // player_stone_contrib, player_adena_collect
            .write_d(300).write_d(400).write_d(700).write_c(45) // dusk scores + pct
            .write_d(500).write_d(600).write_d(1100).write_c(55); // dawn scores + pct
        let ssq1_b = ssq1.finish(false);
        match decode_ssq_status(&ssq1_b).map_err(|e| format!("ssq_status_p1: {e}"))? {
            SsqStatusDecoded::Page1 {
                period: 2,
                cycle: 5,
                dusk_total_score: 700,
                dawn_percent: 55,
                ..
            } => {}
            other => return Err(format!("ssq_status_p1 mismatch: {other:?}")),
        }
        if decode_ssq_status(&[0xf5, 1, 2]).is_ok() {
            return Err("truncated ssq_status_p1 must fail".to_string());
        }
        Ok(())
    })?;

    // 8. RULE_COVERAGE_MATRIX covers 100% of real conformance-report.json non-pass rules + negative control.
    check("oracles.rule_coverage_matrix_complete", &mut checks, || {
        let report_path = repo_root
            .join("verification")
            .join("c4")
            .join("conformance")
            .join("conformance-report.json");
        let raw = fs::read_to_string(&report_path)
            .map_err(|e| format!("read {}: {e}", report_path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", report_path.display()))?;
        let conf = parse_conformance_report(&val, false);
        let audit = check_rule_coverage_with_root(&conf, repo_root);
        if !audit.ok {
            return Err(format!(
                "RULE_COVERAGE_MATRIX incomplete: uncovered={:?}, dup={:?}, stale={:?}, missing_lean={:?}",
                audit.uncovered_rules,
                audit.duplicate_matrix_entries,
                audit.stale_matrix_entries,
                audit.missing_lean_targets
            ));
        }
        if audit.total_non_pass
            + audit.promoted_matrix_entries.len()
            + audit.failed_matrix_entries.len()
            != RULE_COVERAGE_MATRIX.len()
        {
            return Err(format!(
                "expected {} matrix entries to match {} non-pass + {} promoted + {} failed rules",
                RULE_COVERAGE_MATRIX.len(),
                audit.total_non_pass,
                audit.promoted_matrix_entries.len(),
                audit.failed_matrix_entries.len()
            ));
        }
        // Positive promotion control: moving one unsupported rule to passed_rules MUST stay ok.
        let mut promoted = conf.clone();
        if let Some(moved) = promoted.unsupported_rules.pop() {
            promoted.passed_rules.push(moved.clone());
            let prom_res = check_rule_coverage_with_root(&promoted, repo_root);
            if !prom_res.ok
                || !prom_res.promoted_matrix_entries.contains(&moved)
                || !prom_res.stale_matrix_entries.is_empty()
            {
                return Err(format!(
                    "promotion positive control failed for '{moved}': {prom_res:?}"
                ));
            }
            // Fail transition control: moving a matrix rule to failed_rules MUST classify it explicitly.
            let mut failed_rule = promoted.clone();
            failed_rule.passed_rules.retain(|r| r != &moved);
            failed_rule.failed_rules.push(moved.clone());
            let fail_res = check_rule_coverage_with_root(&failed_rule, repo_root);
            if !fail_res.ok
                || !fail_res.failed_matrix_entries.contains(&moved)
                || fail_res.total_non_pass
                    + fail_res.promoted_matrix_entries.len()
                    + fail_res.failed_matrix_entries.len()
                    != RULE_COVERAGE_MATRIX.len()
            {
                return Err(format!(
                    "fail-transition control failed for '{moved}': {fail_res:?}"
                ));
            }
            // Negative control 2: removing a matrix rule from both unsupported and passed MUST flag stale.
            let mut missing = promoted;
            missing.passed_rules.retain(|r| r != &moved);
            let stale_res = check_rule_coverage_with_root(&missing, repo_root);
            if stale_res.ok || !stale_res.stale_matrix_entries.contains(&moved) {
                return Err(format!(
                    "stale negative control failed for '{moved}': {stale_res:?}"
                ));
            }
        }
        // Negative control 1: adding an unknown unsupported rule MUST fail coverage check.
        let mut fake = conf;
        fake.unsupported_rules.push("synthetic.uncovered.rule".to_string());
        let neg = check_rule_coverage_with_root(&fake, repo_root);
        if neg.ok || !neg.uncovered_rules.contains(&"synthetic.uncovered.rule".to_string()) {
            return Err("negative control failed: uncovered rule was not flagged".to_string());
        }
        Ok(())
    })?;

    // 9. scan_unwired_rules_core: positive wired + negative unwired + ignores #[cfg(test)]/any(test)/impl/br#""#/comments/strings.
    check("oracles.scan_unwired_rules_core_controls", &mut checks, || {
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "l2-verifier-wiring-test-{}-{nonce}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).map_err(|e| e.to_string())?;
        let _guard = TempDirGuard(base.clone());

        let rules_dir = base.join("crates/l2-c4-rules-core/src");
        let stat_dir = base.join("crates/l2-stat-core/src");
        let cold_dir = base.join("crates/l2-cold-world-core/src");
        let bot_crate_dir = base.join("crates/l2-bot-ai-core/src");
        let conf_dir = base.join("crates/l2-c4-conformance/src");
        let server_dir = base.join("crates/l2-server/src");
        let bots_dir = server_dir.join("game_server/bots");
        for d in [&rules_dir, &stat_dir, &cold_dir, &bot_crate_dir, &conf_dir, &bots_dir] {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }

        fs::write(
            rules_dir.join("lib.rs"),
            "pub fn wired_alpha() -> i32 { 1 }\n\
             pub fn wired_imported_alias() -> i32 { 12 }\n\
             pub fn wired_internal_helper() -> i32 { 13 }\n\
             pub fn wired_via_stat_free() -> i32 { 14 }\n\
             pub fn wired_via_stat_method() -> i32 { 15 }\n\
             pub fn wired_via_reexport() -> i32 { 16 }\n\
             pub fn wired_via_multiline_alias() -> i32 { 20 }\n\
             pub fn dead_type_collision_kappa() -> i32 { 21 }\n\
             pub fn local_var_collision_lambda() -> i32 { 22 }\n\
             pub fn unwired_beta() -> i32 { 2 }\n\
             pub fn test_only_gamma() -> i32 { 3 }\n\
             pub fn comment_only_delta() -> i32 { 4 }\n\
             pub fn bot_only_epsilon() -> i32 { 5 }\n\
             pub fn clamp_pet_recovery_percent() -> i32 { 6 }\n\
             pub fn unused_import_eta() -> i32 { 7 }\n\
             pub fn dead_island_pub() -> i32 { dead_island_helper() }\n\
             pub fn dead_island_helper() -> i32 { 17 }\n\
             pub fn bot_crate_only_theta() -> i32 { 18 }\n\
             pub fn conf_only_iota() -> i32 { 19 }\n\
             pub struct Foo;\n\
             impl Foo {\n\
               pub fn as_str(&self) -> &'static str { \"x\" }\n\
             }\n\
             #[cfg(test)]\n\
             mod tests {\n\
               pub fn ignored_test_fn() -> i32 { 9 }\n\
             }\n\
             #[cfg(all(test, feature = \"extra\"))]\n\
             mod all_tests {\n\
               pub fn ignored_all_test_fn() -> i32 { 10 }\n\
             }\n\
             #[cfg(any(test, feature = \"extra\"))]\n\
             pub fn kept_any_test_fn() -> i32 { 11 }\n",
        )
        .map_err(|e| e.to_string())?;

        fs::write(
            stat_dir.join("lib.rs"),
            "use l2_c4_rules_core::{\n\
               wired_via_multiline_alias as ml_alias,\n\
             };\n\
             pub fn stat_entry() -> i32 {\n\
               let local_var_collision_lambda = 42;\n\
               let _ = local_var_collision_lambda;\n\
               l2_c4_rules_core::wired_via_stat_free() + ml_alias()\n\
             }\n\
             pub struct StatCalc;\n\
             impl StatCalc {\n\
               pub fn compute(&self) -> i32 { l2_c4_rules_core::wired_via_stat_method() }\n\
               pub fn run(&self) -> i32 { 0 }\n\
             }\n\
             pub struct DeadCalc;\n\
             impl DeadCalc {\n\
               pub fn run(&self) -> i32 { l2_c4_rules_core::dead_type_collision_kappa() }\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;

        fs::write(
            cold_dir.join("lib.rs"),
            "pub use l2_c4_rules_core::wired_via_reexport;\n\
             pub fn clamp_pet_recovery_percent() -> i32 { 99 }\n",
        )
        .map_err(|e| e.to_string())?;

        fs::write(
            bot_crate_dir.join("lib.rs"),
            "pub fn bot_core_fn() -> i32 { l2_c4_rules_core::bot_crate_only_theta() }\n",
        )
        .map_err(|e| e.to_string())?;

        fs::write(
            conf_dir.join("lib.rs"),
            "pub fn conf_fn() -> i32 { l2_c4_rules_core::conf_only_iota() }\n",
        )
        .map_err(|e| e.to_string())?;

        fs::write(
            bots_dir.join("bot_visibility.rs"),
            "pub fn bot_check() { let _ = l2_c4_rules_core::bot_only_epsilon(); }\n",
        )
        .map_err(|e| e.to_string())?;

        fs::write(
            server_dir.join("main.rs"),
            "use l2_c4_rules_core::{\n\
               wired_imported_alias as my_alias,\n\
               unused_import_eta,\n\
             };\n\
             use l2_stat_core::StatCalc;\n\
             fn call_it() {\n\
               let _ = l2_c4_rules_core::wired_alpha();\n\
               let _ = my_alias();\n\
               let _ = l2_stat_core::stat_entry();\n\
               let c = StatCalc;\n\
               let _ = c.compute();\n\
               let _ = c.run();\n\
               let _ = l2_cold_world_core::wired_via_reexport();\n\
             }\n\
             fn call_unrelated_same_name() { let _ = l2_cold_world_core::clamp_pet_recovery_percent(); }\n\
             // l2_c4_rules_core::comment_only_delta()\n\
             fn msg() -> &'static str { \"l2_c4_rules_core::comment_only_delta\" }\n\
             fn raw_bytes() -> &'static [u8] { br#\"l2_c4_rules_core::comment_only_delta\"# }\n\
             fn unrelated() -> &'static str { \"x\".as_str() }\n\
             #[cfg(test)]\n\
             mod tests {\n\
               fn use_test_only() { let _ = l2_c4_rules_core::test_only_gamma(); }\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;

        // Wire `wired_internal_helper` from `wired_alpha` inside l2-c4-rules-core.
        fs::write(
            rules_dir.join("lib.rs"),
            fs::read_to_string(rules_dir.join("lib.rs"))
                .map_err(|e| e.to_string())?
                .replace(
                    "pub fn wired_alpha() -> i32 { 1 }",
                    "pub fn wired_alpha() -> i32 { wired_internal_helper() }",
                ),
        )
        .map_err(|e| e.to_string())?;

        let cleaned = strip_rust_comments_strings_and_tests(
            "pub fn a() {}\n\
             let b = br#\"hidden_ident\"#;\n\
             pub struct World {\n\
               #[cfg(test)]\n\
               pub sieges: Vec<CastleState>,\n\
               pub count: usize,\n\
             }\n\
             pub fn hash64() -> u64 { 0 }\n\
             #[cfg(all(test, foo))]\n\
             mod t { pub fn c() {} }\n\
             #[cfg(all(test))]\n\
             fn d() {}\n\
             #[cfg(test)]\n\
             fn arr_hdr(buf: &[u8; 8]) { hidden_arr_body(); }\n\
             #[cfg(any(test, foo))]\n\
             pub fn kept() {}\n\
             #[cfg(all(any(feature = \"bots\", test), unix))]\n\
             pub fn kept_nested_any() {}\n\
             #[cfg(all(feature = \"bots\", not(any(windows, test))))]\n\
             pub fn kept_nested_not() {}\n",
        );
        for forbidden in ["fn c(", "fn d(", "hidden_ident", "hidden_arr_body", "pub sieges:"] {
            if cleaned.contains(forbidden) {
                return Err(format!(
                    "strip_rust_comments_strings_and_tests failed to strip '{forbidden}': {cleaned}"
                ));
            }
        }
        for required in ["fn a(", "fn hash64(", "pub count: usize,", "fn kept(", "fn kept_nested_any(", "fn kept_nested_not("] {
            if !cleaned.contains(required) {
                return Err(format!(
                    "strip_rust_comments_strings_and_tests wrongly stripped '{required}': {cleaned}"
                ));
            }
        }

        let res = scan_unwired_rules_core(&base);
        if res.error.is_some() || res.ok {
            return Err(format!("expected ok=false with no scan error, got {res:?}"));
        }
        let unwired_names: Vec<&str> = res.unwired.iter().map(|u| u.name.as_str()).collect();
        if res.wired_count != 7 || res.total_pub_fns != 20 {
            return Err(format!(
                "expected 7/20 wired (direct, alias, internal helper, stat free, stat method, reexport, multiline alias), got {res:?}"
            ));
        }
        for expected in [
            "unwired_beta",
            "test_only_gamma",
            "comment_only_delta",
            "bot_only_epsilon",
            "clamp_pet_recovery_percent",
            "unused_import_eta",
            "dead_island_pub",
            "dead_island_helper",
            "bot_crate_only_theta",
            "conf_only_iota",
            "dead_type_collision_kappa",
            "local_var_collision_lambda",
            "kept_any_test_fn",
        ] {
            if !unwired_names.contains(&expected) {
                return Err(format!("missing expected unwired fn '{expected}' in {unwired_names:?}"));
            }
        }
        for forbidden in [
            "ignored_test_fn",
            "ignored_all_test_fn",
            "as_str",
            "wired_alpha",
            "wired_imported_alias",
            "wired_internal_helper",
            "wired_via_stat_free",
            "wired_via_stat_method",
            "wired_via_reexport",
            "wired_via_multiline_alias",
        ] {
            if unwired_names.contains(&forbidden) {
                return Err(format!("unexpected fn '{forbidden}' in unwired list: {unwired_names:?}"));
            }
        }
        // Also verify geodata env helper positive/negative controls on a temp dir.
        let geo_root = base.join("geo_data");
        let geo_dir = geo_root.join("Geodata");
        fs::create_dir_all(&geo_dir).map_err(|e| e.to_string())?;
        if crate::oracles::oracle_env_with_geodata(&geo_root).contains_key("L2NODE_GEODATA_DIR") {
            return Err("empty Geodata dir must not set L2NODE_GEODATA_DIR".to_string());
        }
        fs::write(geo_dir.join("99_99.l2j"), [1u8; 4]).map_err(|e| e.to_string())?;
        if crate::oracles::oracle_env_with_geodata(&geo_root).contains_key("L2NODE_GEODATA_DIR") {
            return Err("out-of-range 99_99.l2j must not set L2NODE_GEODATA_DIR".to_string());
        }
        fs::write(geo_dir.join("19_21.l2j"), [1u8; 4]).map_err(|e| e.to_string())?;
        let env_geo = crate::oracles::oracle_env_with_geodata(&geo_root);
        if env_geo.get("L2NODE_GEODATA_DIR").map(String::as_str) != geo_dir.to_str() {
            return Err(format!("valid 19_21.l2j should set L2NODE_GEODATA_DIR={geo_dir:?}, got {env_geo:?}"));
        }
        Ok(())
    })?;

    // 10. evaluate_strict_outcome: SKIPPED/UNAVAILABLE fails, p95 > 25ms fails, never short-circuits, 100% green passes.
    check("strict.evaluate_strict_outcome_controls", &mut checks, || {
        let clean_build = BuildCheckResult {
            status: "PASS".to_string(),
            build_ok: true,
            build_args: vec![],
            build_duration_ms: 0,
            binary_path: String::new(),
            bot_crate_check: crate::checker::BotCrateCheck {
                ok: true,
                leaked_crates: vec![],
                checked_crates: vec![],
                error: None,
            },
            verifier_bot_crate_check: None,
            error: None,
        };
        let green_formal = |name: &str| FormalCheckResult {
            name: name.to_string(),
            status: "PASS".to_string(),
            reason: "ok".to_string(),
            summary: None,
            exit_code: Some(0),
        };
        let skipped_formal = |name: &str| FormalCheckResult {
            name: name.to_string(),
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason: "skipped".to_string(),
            summary: None,
            exit_code: None,
        };
        let green_aeneas: Vec<FormalCheckResult> = AENEAS_PROMOTED_KEYS
            .iter()
            .map(|key| green_formal(&format!("lean-aeneas-{key}")))
            .collect();
        let green_p1 = Pillar1Result {
            status: "PASS".to_string(),
            conformance: ConformanceReportResult {
                ok: true,
                ..ConformanceReportResult::default()
            },
            lean: green_formal("lean-c4-spec"),
            refinement: green_formal("lean-c4-refinement"),
            aeneas: green_aeneas,
        };
        let green_cov = RuleCoverageAuditResult {
            ok: true,
            total_non_pass: 0,
            covered: 0,
            uncovered_rules: vec![],
            duplicate_matrix_entries: vec![],
            stale_matrix_entries: vec![],
            promoted_matrix_entries: vec![],
            failed_matrix_entries: vec![],
            missing_lean_targets: vec![],
            by_pillar: std::collections::BTreeMap::new(),
        };
        let green_wiring = UnwiredRulesScanResult {
            ok: true,
            total_pub_fns: 1,
            wired_count: 1,
            oracle_refs_checked: 0,
            oracle_refs_wired: 0,
            unwired: vec![],
            verification_note: STATIC_WIRING_NOTE.to_string(),
            error: None,
        };
        let green_formal_suite = FormalChecksResult {
            status: "PASS".to_string(),
            runner_configured: true,
            discovered: FormalDiscovered::default(),
            kani: vec![green_formal("kani:proto")],
            tla: vec![green_formal("tla:trade")],
        };
        let green_oracles = OracleSuiteResult {
            ok: true,
            total_elapsed_ms: 10,
            pass_count: 1,
            fail_count: 0,
            modules: vec![OracleModuleResult {
                module: "m".to_string(),
                groups: vec!["g".to_string()],
                elapsed_ms: 10,
                pass_count: 1,
                fail_count: 0,
                checks: vec![OracleCheck {
                    id: "c1".to_string(),
                    group: "g".to_string(),
                    status: OracleStatus::Pass,
                    issue_ref: None,
                    rule_id: None,
                    message: "ok".to_string(),
                    evidence: None,
                }],
                server_log_tail: None,
            }],
        };
        let green_perf = LivePerfResult {
            status: "PASS".to_string(),
            reason: None,
            errors: vec![],
            metrics: Some(PerfMetrics {
                tick_count: Some(20),
                avg_ms: Some(1.0),
                p95_ms: Some(STRICT_MAX_P95_MS - 1.0),
                max_ms: Some(5.0),
                bots_count: Some(0),
                slow_ticks: Some(0),
                tick_hz: Some(20),
                bots_enabled: Some(false),
            }),
            observe_ms: Some(1000),
        };
        let green_reg = RegistryValidation {
            ok: true,
            errors: vec![],
            counts: RegistryCounts::default(),
        };

        // Positive control: 100% green -> PASS, exit 0, 0 red bugs.
        let (st, rc, bugs) = evaluate_strict_outcome(
            &clean_build,
            &green_p1,
            &green_cov,
            &green_wiring,
            &green_formal_suite,
            Some(&green_oracles),
            &green_perf,
            &green_reg,
        );
        if st != "PASS" || rc != 0 || !bugs.is_empty() {
            return Err(format!("expected strict PASS/0/0, got {st}/{rc}/{}", bugs.len()));
        }

        // Negative control: SKIPPED Lean (c4-spec/c4-refinement/Aeneas)/Kani/TLA+ + p95 > 25ms + 1 oracle gap all reported together.
        let mut red_p1 = green_p1.clone();
        red_p1.lean = skipped_formal("lean-c4-spec");
        red_p1.refinement = skipped_formal("lean-c4-refinement");
        red_p1.aeneas[0] = skipped_formal(&format!("lean-aeneas-{}", AENEAS_PROMOTED_KEYS[0]));
        let red_formal = FormalChecksResult {
            status: "SKIPPED/UNAVAILABLE".to_string(),
            runner_configured: false,
            discovered: FormalDiscovered::default(),
            kani: vec![skipped_formal("kani:proto")],
            tla: vec![skipped_formal("tla:trade")],
        };
        let mut red_perf = green_perf.clone();
        if let Some(ref mut m) = red_perf.metrics {
            m.p95_ms = Some(STRICT_MAX_P95_MS + 0.5);
        }
        let mut red_oracles = green_oracles.clone();
        red_oracles.ok = false;
        red_oracles.fail_count = 1;
        red_oracles.modules[0].fail_count = 1;
        red_oracles.modules[0].checks.push(OracleCheck {
            id: "fail1".to_string(),
            group: "g".to_string(),
            status: OracleStatus::Fail,
            issue_ref: Some("TON14/L2Solo#288".to_string()),
            rule_id: None,
            message: "dynamic failure".to_string(),
            evidence: None,
        });

        let (st2, rc2, bugs2) = evaluate_strict_outcome(
            &clean_build,
            &red_p1,
            &green_cov,
            &green_wiring,
            &red_formal,
            Some(&red_oracles),
            &red_perf,
            &green_reg,
        );
        if st2 != "FAIL" || rc2 != 1 || bugs2.len() != 7 {
            return Err(format!(
                "expected strict FAIL/1/7 red bugs (no short-circuit), got {st2}/{rc2}/{} ({bugs2:?})",
                bugs2.len()
            ));
        }
        if !bugs2.iter().any(|b| b.id == "formal::lean-c4-refinement")
            || !bugs2.iter().any(|b| b.id == format!("formal::lean-aeneas-{}", AENEAS_PROMOTED_KEYS[0]))
        {
            return Err(format!("missing refinement/aeneas red bugs in {bugs2:?}"));
        }

        // Negative control: empty or partial Aeneas list and FAIL refinement/Aeneas core must fail --strict.
        let mut empty_aeneas_p1 = green_p1.clone();
        empty_aeneas_p1.aeneas.clear();
        let (_, rc_ea, bugs_ea) = evaluate_strict_outcome(
            &clean_build, &empty_aeneas_p1, &green_cov, &green_wiring, &green_formal_suite, Some(&green_oracles), &green_perf, &green_reg,
        );
        if rc_ea != 1 || !bugs_ea.iter().any(|b| b.id == "formal::aeneas_empty") {
            return Err(format!("expected formal::aeneas_empty failure, got {bugs_ea:?}"));
        }
        let mut partial_aeneas_p1 = green_p1.clone();
        partial_aeneas_p1.aeneas.truncate(1);
        partial_aeneas_p1.refinement = FormalCheckResult {
            name: "lean-c4-refinement".to_string(),
            status: "FAIL".to_string(),
            reason: "axiom audit failed".to_string(),
            summary: None,
            exit_code: Some(1),
        };
        let (_, rc_pa, bugs_pa) = evaluate_strict_outcome(
            &clean_build, &partial_aeneas_p1, &green_cov, &green_wiring, &green_formal_suite, Some(&green_oracles), &green_perf, &green_reg,
        );
        if rc_pa != 1
            || !bugs_pa.iter().any(|b| b.id == "formal::lean-c4-refinement")
            || !bugs_pa.iter().any(|b| b.id == format!("formal::lean-aeneas-{}_missing", AENEAS_PROMOTED_KEYS[1]))
            || bugs_pa.iter().filter(|b| b.id.ends_with("_missing")).count() != AENEAS_PROMOTED_KEYS.len() - 1
        {
            return Err(format!("expected refinement FAIL + 7 missing Aeneas cores, got {bugs_pa:?}"));
        }

        // Negative control: live_perf PASS with metrics == None must fail.
        let missing_metrics_perf = LivePerfResult {
            status: "PASS".to_string(),
            reason: None,
            errors: vec![],
            metrics: None,
            observe_ms: Some(1000),
        };
        let (st3, rc3, bugs3) = evaluate_strict_outcome(
            &clean_build,
            &green_p1,
            &green_cov,
            &green_wiring,
            &green_formal_suite,
            Some(&green_oracles),
            &missing_metrics_perf,
            &green_reg,
        );
        if st3 != "FAIL" || rc3 != 1 || !bugs3.iter().any(|b| b.id == "perf::metrics_missing") {
            return Err(format!(
                "expected perf::metrics_missing failure, got {st3}/{rc3}/{bugs3:?}"
            ));
        }

        // Negative control: empty kani/tla vectors, formal.status != PASS, empty oracles.modules, and oracles.ok == false must all fail.
        let empty_formal = FormalChecksResult {
            status: "FAIL".to_string(),
            runner_configured: true,
            discovered: FormalDiscovered::default(),
            kani: vec![],
            tla: vec![],
        };
        let mut bad_status_formal = green_formal_suite.clone();
        bad_status_formal.status = "FAIL".to_string();
        let mut empty_oracles = green_oracles.clone();
        empty_oracles.modules.clear();
        let mut ok_false_oracles = green_oracles.clone();
        ok_false_oracles.ok = false;

        let (_, rc4, bugs4) = evaluate_strict_outcome(
            &clean_build, &green_p1, &green_cov, &green_wiring, &empty_formal, Some(&empty_oracles), &green_perf, &green_reg,
        );
        if rc4 != 1
            || !bugs4.iter().any(|b| b.id == "formal::kani_empty")
            || !bugs4.iter().any(|b| b.id == "formal::tla_empty")
            || !bugs4.iter().any(|b| b.id == "pillar3::oracles_empty")
        {
            return Err(format!("expected empty formal/oracles failures, got {bugs4:?}"));
        }

        let (_, rc5, bugs5) = evaluate_strict_outcome(
            &clean_build, &green_p1, &green_cov, &green_wiring, &bad_status_formal, Some(&ok_false_oracles), &green_perf, &green_reg,
        );
        if rc5 != 1
            || !bugs5.iter().any(|b| b.id == "formal::aggregate_not_pass")
            || !bugs5.iter().any(|b| b.id == "pillar3::oracles_ok_false")
        {
            return Err(format!("expected aggregate formal/oracles failures, got {bugs5:?}"));
        }
        Ok(())
    })?;

    // 9b. scan_unwired_rules_core oracle-ref reachability: catches dead core fns/consts/methods
    // across ALL Layer-1 `l2-*-core` crates referenced by verifier oracles.
    check("oracles.scan_unwired_oracle_core_refs_controls", &mut checks, || {
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "l2-verifier-oracle-wiring-{}-{nonce}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let _guard = TempDirGuard(base.clone());

        let rules_dir = base.join("crates/l2-c4-rules-core/src");
        let siege_dir = base.join("crates/l2-siege-core/src");
        let clan_dir = base.join("crates/l2-clan-core/src");
        let server_dir = base.join("crates/l2-server/src");
        let bots_dir = server_dir.join("game_server/bots");
        let oracle_dir = base.join("crates/l2-base-c4-verifier/src/oracles");
        for d in [&rules_dir, &siege_dir, &clan_dir, &bots_dir, &oracle_dir] {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }

        fs::write(rules_dir.join("lib.rs"), "pub fn base_rule() -> i32 { 1 }\n")
            .map_err(|e| e.to_string())?;
        fs::write(
            siege_dir.join("lib.rs"),
            "pub mod submod;\n\
             pub mod submod2;\n\
             pub const WIRED_CONST: i32 = 10;\n\
             pub const DEAD_CONST: i32 = 20;\n\
             pub fn wired_siege_fn() -> i32 { WIRED_CONST }\n\
             pub fn dead_siege_fn() -> i32 { 99 }\n\
             pub struct SiegeCalc;\n\
             impl SiegeCalc {\n\
               pub fn wired_method(&self) -> i32 { 1 }\n\
               pub fn dead_method(&self) -> i32 { 2 }\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            siege_dir.join("submod.rs"),
            "pub fn wired_mod_fn() -> i32 { 7 }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            siege_dir.join("submod2.rs"),
            "pub const WIRED_MOD_CONST: i32 = 11;\npub struct Helper;\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            clan_dir.join("lib.rs"),
            "pub fn bot_only_clan_fn() -> i32 { 3 }\n\
             pub use l2_siege_core::wired_siege_fn;\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            server_dir.join("main.rs"),
            "use l2_siege_core::SiegeCalc;\n\
             use l2_siege_core::submod;\n\
             use l2_siege_core::submod2::{self, Helper};\n\
             pub fn run() -> i32 {\n\
               let c = SiegeCalc;\n\
               let _h = Helper;\n\
               l2_c4_rules_core::base_rule() + l2_siege_core::wired_siege_fn() + c.wired_method() + submod::wired_mod_fn() + submod2::WIRED_MOD_CONST\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            bots_dir.join("bot.rs"),
            "pub fn bot_run() -> i32 { l2_clan_core::bot_only_clan_fn() }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            oracle_dir.join("sample_oracle.rs"),
            "use l2_siege_core::{wired_siege_fn, dead_siege_fn, WIRED_CONST, DEAD_CONST, SiegeCalc};\n\
             use l2_siege_core::submod;\n\
             use l2_siege_core::submod2::{self, Helper};\n\
             use l2_clan_core::{bot_only_clan_fn};\n\
             pub fn check() {\n\
               let c = SiegeCalc;\n\
               let _h = Helper;\n\
               let _ = wired_siege_fn() + dead_siege_fn() + WIRED_CONST + DEAD_CONST + c.wired_method() + c.dead_method() + bot_only_clan_fn();\n\
               let _ = submod::wired_mod_fn() + submod2::WIRED_MOD_CONST;\n\
               let _ = l2_clan_core::wired_siege_fn();\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;

        let res = scan_unwired_rules_core(&base);
        if res.error.is_some() || res.ok {
            return Err(format!("expected ok=false with no error, got {res:?}"));
        }
        let unwired: Vec<(&str, &str)> = res
            .unwired
            .iter()
            .map(|u| (u.crate_name.as_str(), u.name.as_str()))
            .collect();
        for expected in [
            ("l2-siege-core", "dead_siege_fn"),
            ("l2-siege-core", "DEAD_CONST"),
            ("l2-siege-core", "SiegeCalc::dead_method"),
            ("l2-clan-core", "bot_only_clan_fn"),
        ] {
            if !unwired.contains(&expected) {
                return Err(format!("missing expected unwired oracle ref {expected:?} in {unwired:?}"));
            }
        }
        for forbidden in [
            ("l2-c4-rules-core", "base_rule"),
            ("l2-siege-core", "wired_siege_fn"),
            ("l2-siege-core", "WIRED_CONST"),
            ("l2-siege-core", "SiegeCalc::wired_method"),
            ("l2-siege-core", "submod::wired_mod_fn"),
            ("l2-siege-core", "submod2::WIRED_MOD_CONST"),
            ("l2-clan-core", "wired_siege_fn"),
        ] {
            if unwired.contains(&forbidden) {
                return Err(format!("unexpected wired symbol flagged as unwired {forbidden:?}: {unwired:?}"));
            }
        }
        let has_ref_by = res
            .unwired
            .iter()
            .all(|u| u.referenced_by.iter().any(|r| r == "sample_oracle.rs"));
        if !has_ref_by {
            return Err(format!("expected referenced_by sample_oracle.rs on all unwired items: {:?}", res.unwired));
        }
        Ok(())
    })?;

    // 11. C4 completeness map CLI flags, 158/158 check bijection, and status invariants.
    check("c4_map.bijection_and_status_invariants", &mut checks, || {
        let cwd = Path::new("/work");
        let map_opts = parse_args(["--map"], cwd)?;
        if !map_opts.map || map_opts.domain.is_some() {
            return Err(format!("unexpected --map parse: {map_opts:?}"));
        }
        let map_d0 = parse_args(["--map", "--domain", "0", "--json"], cwd)?;
        if !map_d0.map || map_d0.domain != Some(DomainId::Domain0) || !map_d0.json {
            return Err(format!("unexpected --map --domain 0 --json parse: {map_d0:?}"));
        }
        // --map must accept --data-dir (auto-appended by l2dev.sh verify).
        let _map_dd = parse_args(["--map", "--data-dir", "/tmp/data"], cwd)?;
        for bad in [
            vec!["--domain", "0"],
            vec!["--map", "--domain", "11"],
            vec!["--map", "--domain", "abc"],
            vec!["--map", "--strict"],
            vec!["--map", "--selftest"],
        ] {
            if parse_args(bad.clone(), cwd).is_ok() {
                return Err(format!("expected CLI rejection for {bad:?}"));
            }
        }

        validate_c4_map(Some(repo_root))?;
        let full = build_completeness_map_report(repo_root, None);
        if full.summary.domains.len() != 11 {
            return Err(format!("expected 11 domains, got {}",full.summary.domains.len()));
        }
        if full.summary.mapped_oracle_checks != 222 {
            return Err(format!(
                "expected 222 mapped oracle checks (incl. 4 harness infra), got {}",
                full.summary.mapped_oracle_checks
            ));
        }
        if full.summary.c4_parity_complete {
            return Err("c4ParityComplete must stay false while d10.conformance_63_remaining_rules is incomplete (siege.castle_services_and_recovery 3/17 pass, 14/17 unsupported)".to_string());
        }
        if full.summary.verified_e2e_green != 220 || full.summary.blind != 1 {
            return Err(format!(
                "expected 220 VerifiedE2eGreen and 1 Blind contract, got green={}, blind={}",
                full.summary.verified_e2e_green,
                full.summary.blind
            ));
        }
        let d6 = build_completeness_map_report(repo_root, Some(DomainId::Domain6));
        for (cid, expected_status, needle) in [
            ("d6.skill_trainer_learning", crate::c4_map::ContractStatus::VerifiedE2eGreen, "autoLearnSkills"),
            ("d6.class_transfers_1_2_3", crate::c4_map::ContractStatus::VerifiedE2eGreen, "autoClassMaster"),
        ] {
            let c = d6
                .contracts
                .iter()
                .find(|c| c.id == cid)
                .ok_or_else(|| format!("missing {cid} in D6 map"))?;
            if c.status != expected_status {
                return Err(format!("{cid} expected {expected_status:?}, got {:?}", c.status));
            }
            if !c.temporary_shortcut.as_deref().is_some_and(|s| s.contains(needle)) {
                return Err(format!("{cid} missing temporary_shortcut mentioning {needle}"));
            }
        }
        let d0 = build_completeness_map_report(repo_root, Some(DomainId::Domain0));
        if d0.domain_filter != Some(0)
            || d0.summary.domains.len() != 1
            || d0.summary.domains[0].domain != 0
            || d0.contracts.is_empty()
            || d0.contracts.iter().any(|c| c.domain != 0)
        {
            return Err(format!("--domain 0 filter leaked other domains: {:?}", d0.summary.domains));
        }
        Ok(())
    })?;

    // 12. Domain 10 JS/MJS debt scanner positive & negative controls.
    check("c4_map.scan_remaining_js_debt_controls", &mut checks, || {
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "l2-verifier-js-debt-{}-{nonce}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let _guard = TempDirGuard(base.clone());

        let missing = base.join("does-not-exist");
        if scan_remaining_js_debt(&missing).is_ok() {
            return Err("missing directory must error in scan_remaining_js_debt".to_string());
        }

        for rel in [
            "scripts/legacy.js",
            "scripts/lib/helper.cjs",
            "verification/c4/check-x.mjs",
            "launcher/main/index.cjs",
            "src/WorldObserver/public/app.js",
            "verification/c4/gen-oracle-vectors.mjs",
            "verification/aeneas/gen-js-vectors.mjs",
            "node_modules/pkg/index.js",
            "target/debug/out.js",
            "formal/c4-refinement/.lake/packages/proofwidgets/widget/js/index.js",
        ] {
            let p = base.join(rel);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&p, "// fixture\n").map_err(|e| e.to_string())?;
        }

        let got = scan_remaining_js_debt(&base)?;
        let expected = vec![
            "scripts/legacy.js".to_string(),
            "scripts/lib/helper.cjs".to_string(),
            "verification/c4/check-x.mjs".to_string(),
        ];
        if got != expected {
            return Err(format!("JS debt mismatch: got={got:?}, expected={expected:?}"));
        }

        let real = scan_remaining_js_debt(repo_root)?;
        if !real.is_empty() {
            return Err(format!(
                "expected 0 remaining JS/MJS debt files under repo_root, found {}: {real:?}",
                real.len()
            ));
        }
        Ok(())
    })?;

    // 13. Wiring scanner hardening regressions: bots cfg stripping, intra-crate collisions,
    // qualified Type::assoc_fn(), dead non-call refs (`let _ = (fn1, fn2);`), inline mod & same-line attrs.
    check("oracles.scan_unwired_hardening_regressions", &mut checks, || {
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "l2-verifier-wiring-hardening-{}-{nonce}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let _guard = TempDirGuard(base.clone());

        let rules_dir = base.join("crates/l2-c4-rules-core/src");
        let items_dir = base.join("crates/l2-items-core/src");
        let hot_dir = base.join("crates/l2-hot-combat-core/src");
        let server_dir = base.join("crates/l2-server/src");
        let oracle_dir = base.join("crates/l2-base-c4-verifier/src/oracles");
        for d in [&rules_dir, &items_dir, &hot_dir, &server_dir, &oracle_dir] {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }

        // Core rules: dead tuple ref, bare ref, bots-cfg-only, cfg_attr allow(dead_code),
        // not(bots)-kept, wired const, inline mod + same-line #[inline].
        fs::write(
            rules_dir.join("lib.rs"),
            "pub const WIRED_CONST: i32 = 42;\n\
             pub const UNWIRED_CONST: i32 = 99;\n\
             pub fn real_called() -> i32 { 1 }\n\
             pub fn bot_cfg_only() -> i32 { 2 }\n\
             pub fn dead_code_helper_only() -> i32 { 3 }\n\
             pub fn not_bots_kept() -> i32 { 4 }\n\
             pub fn dead_ref_a() -> i32 { 5 }\n\
             pub fn dead_ref_b() -> i32 { 6 }\n\
             pub fn dead_ref_c() -> i32 { 7 }\n\
             pub mod inner {\n\
               #[inline] pub fn inline_wired() -> i32 { 8 }\n\
               #[inline] pub fn inline_dead() -> i32 { 9 }\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;

        // Intra-crate collision: sub_a::fetch_for_npc (wired) vs sub_b::fetch_for_npc (unwired).
        fs::write(
            items_dir.join("lib.rs"),
            "pub mod sub_a;\npub mod sub_b;\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(items_dir.join("sub_a.rs"), "pub fn fetch_for_npc() -> i32 { 1 }\n")
            .map_err(|e| e.to_string())?;
        fs::write(items_dir.join("sub_b.rs"), "pub fn fetch_for_npc() -> i32 { 2 }\n")
            .map_err(|e| e.to_string())?;

        // Qualified path Type::assoc_fn() + method call + signature-typed receiver method call.
        fs::write(
            hot_dir.join("lib.rs"),
            "pub mod effects;\n\
             pub fn use_sig_receiver(m: &effects::EffectStatModifiers, _arr: [u8; 4]) -> f64 {\n\
               m.sig_method()\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            hot_dir.join("effects.rs"),
            "#[derive(Default)]\n\
             pub struct EffectStatModifiers;\n\
             impl EffectStatModifiers {\n\
               pub fn apply_stat(&mut self, _k: &str, _v: f64) {}\n\
               pub fn sig_method(&self) -> f64 { 1.0 }\n\
               pub fn unused_sig_method(&self) -> f64 { 2.0 }\n\
               pub fn dead_method(&self) -> f64 { 0.0 }\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;

        // Layer-1 server exercises positive controls AND bot-only / dead-ref traps.
        fs::write(
            server_dir.join("main.rs"),
            "#[cfg(feature = \"bots\")]\n\
             fn only_with_bots() { let _ = l2_c4_rules_core::bot_cfg_only(); }\n\
             #[cfg_attr(not(feature = \"bots\"), allow(dead_code))]\n\
             fn on_bot_killed() { let _ = l2_c4_rules_core::dead_code_helper_only(); }\n\
             #[cfg(not(feature = \"bots\"))]\n\
             fn base_only() { let _ = l2_c4_rules_core::not_bots_kept(); }\n\
             pub fn _fake_wire() {\n\
               let _ = (l2_c4_rules_core::dead_ref_a, l2_c4_rules_core::dead_ref_b);\n\
               let _ = l2_c4_rules_core::dead_ref_c;\n\
             }\n\
             pub fn real_entry() -> i32 {\n\
               let _ = l2_c4_rules_core::WIRED_CONST;\n\
               let mut m = l2_hot_combat_core::effects::EffectStatModifiers::default();\n\
               m.apply_stat(\"k\", 1.0);\n\
               let _ = l2_hot_combat_core::use_sig_receiver(&m, [0; 4]);\n\
               l2_c4_rules_core::real_called()\n\
                 + l2_c4_rules_core::inner::inline_wired()\n\
                 + l2_items_core::sub_a::fetch_for_npc()\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;

        fs::write(
            oracle_dir.join("probe.rs"),
            "pub fn check() {\n\
               let _ = l2_items_core::sub_a::fetch_for_npc();\n\
               let _ = l2_items_core::sub_b::fetch_for_npc();\n\
               let mut m = l2_hot_combat_core::effects::EffectStatModifiers::default();\n\
               m.apply_stat(\"k\", 1.0);\n\
               let _ = m.sig_method();\n\
               let _ = m.unused_sig_method();\n\
               let _ = m.dead_method();\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;

        let stripped = strip_rust_comments_strings_tests_and_bots(
            "#[cfg(feature = \"bots\")]\nfn b() { secret_bot(); }\n\
             #[cfg_attr(not(feature = \"bots\"), allow(dead_code))]\nfn d() { secret_dead(); }\n\
             #[cfg(not(feature = \"bots\"))]\nfn k() { keep_layer1(); }\n",
        );
        if stripped.contains("secret_bot") || stripped.contains("secret_dead") {
            return Err(format!("bots stripping leaked code: {stripped}"));
        }
        if !stripped.contains("keep_layer1") {
            return Err(format!("bots stripping dropped #[cfg(not(feature = \"bots\"))]: {stripped}"));
        }

        let res = scan_unwired_rules_core(&base);
        if res.error.is_some() || res.ok {
            return Err(format!("expected ok=false with no scan error, got {res:?}"));
        }
        let unwired: Vec<(&str, &str)> = res
            .unwired
            .iter()
            .map(|u| (u.crate_name.as_str(), u.name.as_str()))
            .collect();
        for expected in [
            ("l2-c4-rules-core", "bot_cfg_only"),
            ("l2-c4-rules-core", "dead_code_helper_only"),
            ("l2-c4-rules-core", "dead_ref_a"),
            ("l2-c4-rules-core", "dead_ref_b"),
            ("l2-c4-rules-core", "dead_ref_c"),
            ("l2-c4-rules-core", "inner::inline_dead"),
            ("l2-items-core", "sub_b::fetch_for_npc"),
            ("l2-hot-combat-core", "effects::EffectStatModifiers::unused_sig_method"),
            ("l2-hot-combat-core", "effects::EffectStatModifiers::dead_method"),
        ] {
            if !unwired.contains(&expected) {
                return Err(format!("missing expected unwired {expected:?} in {unwired:?}"));
            }
        }
        for forbidden in [
            ("l2-c4-rules-core", "real_called"),
            ("l2-c4-rules-core", "not_bots_kept"),
            ("l2-c4-rules-core", "inner::inline_wired"),
            ("l2-items-core", "sub_a::fetch_for_npc"),
            ("l2-hot-combat-core", "effects::EffectStatModifiers::apply_stat"),
            ("l2-hot-combat-core", "effects::EffectStatModifiers::sig_method"),
        ] {
            if unwired.contains(&forbidden) {
                return Err(format!("wired symbol wrongly flagged {forbidden:?} in {unwired:?}"));
            }
        }
        if res.verification_note.is_empty() {
            return Err("UnwiredRulesScanResult.verification_note must not be empty".to_string());
        }
        let used_syms = crate::oracles::layer1_server_uses_crate_symbols(
            &base,
            "l2_c4_rules_core",
            &[
                "WIRED_CONST",
                "UNWIRED_CONST",
                "real_called",
                "dead_ref_c",
                "bot_cfg_only",
            ],
        )?;
        for expected in ["WIRED_CONST", "real_called"] {
            if !used_syms.contains(expected) {
                return Err(format!(
                    "layer1_server_uses_crate_symbols missed wired symbol '{expected}': {used_syms:?}"
                ));
            }
        }
        for forbidden in ["UNWIRED_CONST", "dead_ref_c", "bot_cfg_only"] {
            if used_syms.contains(forbidden) {
                return Err(format!(
                    "layer1_server_uses_crate_symbols wrongly accepted '{forbidden}': {used_syms:?}"
                ));
            }
        }
        Ok(())
    })?;

    Ok(SelfTestResult {
        ok: true,
        passed: checks.len(),
        checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::check_bot_crate_exclusion_for;
    use crate::perf::parse_http_response;
    use crate::server_harness::ServerHarness;
    use crate::wire_client::{
        decode_char_info, decode_char_select_info, decode_die, decode_items_list,
        decode_macro_list, decode_npc_html_message, decode_npc_info, decode_revive,
        decode_shortcut_init, decode_status_update, decode_system_message, decode_user_info,
        rsa_encrypt_login_block, rsa_mod_pow_raw, scramble_rsa_modulus, unscramble_rsa_modulus,
        C4WireClient, DecodeError, SysMsgParam, GAME_PROTOCOL_VERSION, LOGIN_PROTOCOL_VERSION,
        RSA_MODULUS_BYTES,
    };
    use l2_c4_protocol::economy_responses::encode_items_list;
    use l2_c4_protocol::entity_responses::{
        encode_char_info, encode_char_select_info, encode_npc_info, encode_user_info,
        CHAR_INFO_INTS_LEN, CHAR_SELECT_INT_STRIDE, NPC_INFO_INTS_LEN, USER_INFO_INTS_LEN,
    };
    use l2_c4_protocol::framing::frame_packet;
    use l2_c4_protocol::game_responses::{
        encode_cipher_init, encode_console_text, encode_die, encode_revive, encode_status_update,
        ConsoleParam,
    };
    use l2_c4_protocol::social_responses::{
        encode_macro_list, encode_npc_html, encode_shortcut_init, MacroCommandEntry,
        MacroPacketEntry,
    };
    use l2_c4_protocol::wire::PacketReader;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn selftest_passes_against_workspace_root() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root");
        let res = run_selftest(root).expect("selftest must pass");
        assert!(res.ok);
        assert_eq!(res.passed, 19);
    }

    #[test]
    fn cli_rejects_bad_flags_and_accepts_valid_flags() {
        let cwd = Path::new("/tmp");
        assert!(parse_args(["--unknown"], cwd).is_err());
        assert!(parse_args(["--out"], cwd).is_err());
        assert!(parse_args(["--out", "  "], cwd).is_err());
        assert!(parse_args(["--base"], cwd).is_err());
        assert!(parse_args(["--base", "   "], cwd).is_err());
        assert!(parse_args(["--base", "--evil"], cwd).is_err());
        assert!(parse_args(["--base", "origin/develop"], cwd).is_err());
        assert!(parse_args(["--ci-guard", "--clippy-diff"], cwd).is_err());
        assert!(parse_args(["--selftest", "--ci-guard"], cwd).is_err());
        assert!(parse_args(["--ci-guard", "--ci-smoke", "--binary", "srv"], cwd).is_err());
        let opts = parse_args(
            [
                "--json",
                "--clippy-diff",
                "--base",
                "origin/develop",
                "--skip-live",
                "--skip-formal",
                "--out",
                "r.json",
            ],
            cwd,
        )
        .unwrap();
        assert!(opts.json);
        assert!(!opts.ci_guard);
        assert!(opts.clippy_diff);
        assert_eq!(opts.base_ref, "origin/develop");
        assert!(opts.skip_live);
        assert!(opts.skip_formal);
        assert_eq!(opts.out, Some(cwd.join("r.json")));

        assert!(parse_args(["--ci-smoke"], cwd).is_err());
        assert!(parse_args(["--ci-smoke", "--binary", ""], cwd).is_err());
        assert!(parse_args(["--ci-smoke", "--binary", "bin", "--suite", "bogus"], cwd).is_err());
        assert!(parse_args(["--ci-smoke", "--binary", "bin", "--timeout-ms", "499"], cwd).is_err());
        let s = parse_args(
            ["--ci-smoke", "--binary", "l2-server", "--data-dir", "data", "--suite", "npc-dialog", "--timeout-ms", "9000", "--json"],
            cwd,
        )
        .unwrap();
        assert!(s.ci_smoke);
        assert_eq!(s.suite, SmokeSuite::NpcDialog);
        assert_eq!(s.binary, Some(cwd.join("l2-server")));
        assert_eq!(s.data_dir, Some(cwd.join("data")));
        assert_eq!(s.timeout_ms, 9000);
        assert!(s.json);
    }

    #[test]
    fn http_response_parser_handles_content_length_chunked_and_eof() {
        let cl = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
        let (code, body) = parse_http_response(cl).unwrap();
        assert_eq!(code, 200);
        assert_eq!(body, b"{\"ok\":true}");

        let ch = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let (code, body) = parse_http_response(ch).unwrap();
        assert_eq!(code, 200);
        assert_eq!(body, b"hello world");

        let eof = b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\nmissing";
        let (code, body) = parse_http_response(eof).unwrap();
        assert_eq!(code, 404);
        assert_eq!(body, b"missing");

        assert!(parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort").is_err());
        assert!(parse_http_response(b"HTTP/1.1 200 OK\r\nNoHeaderEnd").is_err());
        assert!(parse_http_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n+5\r\nhello\r\n0\r\n\r\n").is_err());
        assert!(parse_http_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel").is_err());
        assert!(parse_http_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n").is_err());
    }

    #[test]
    fn verifier_bot_exclusion_and_extra_negative_controls() {
        let ok_tree = "l2-base-c4-verifier v0.1.0 (/work/l2-wish-core/x)\n└── l2-c4-protocol v0.1.0\n";
        assert!(check_bot_crate_exclusion_for(ok_tree, "l2-base-c4-verifier").ok);
        let dirty_tree = "l2-base-c4-verifier v0.1.0\n└── l2-wish-verified v0.1.0\n";
        assert!(!check_bot_crate_exclusion_for(dirty_tree, "l2-base-c4-verifier").ok);

        let mut bad_violations = base_valid_conformance();
        bad_violations["summary"]["blocking"]["violations"] = json!(2);
        assert!(!parse_conformance_report(&bad_violations, false).ok);

        let mut bad_existing = base_valid_conformance();
        bad_existing["summary"]["blocking"]["existingTestsPass"] = json!(false);
        assert!(!parse_conformance_report(&bad_existing, false).ok);

        let neg_lat = json!({
            "botsEnabled": false,
            "subsystems": {
                "bots": { "count": 0 },
                "tick_total": { "count": 5, "avg_ms": -0.1, "p95_ms": 0.1, "max_ms": "bad" }
            }
        });
        assert!(!validate_perf_snapshot(&neg_lat).ok);
    }

    #[test]
    fn rsa_scramble_and_encrypt_roundtrip_with_known_1024_keypair() {
        // Test keypair matching standard L2 C4 raw RSA (e = 65537).
        let modulus: [u8; RSA_MODULUS_BYTES] = [
            0xe4, 0xf1, 0x8d, 0xfb, 0x10, 0xbc, 0xca, 0x9f, 0x6c, 0x3e, 0xc4, 0x79, 0x3a, 0x39,
            0x70, 0xea, 0x61, 0x76, 0x5a, 0x2d, 0x5b, 0xf9, 0xfd, 0x2a, 0x59, 0x5b, 0x26, 0xeb,
            0x7c, 0xe7, 0xc3, 0xb9, 0x2e, 0x91, 0x6b, 0x9d, 0x4e, 0x84, 0x02, 0xe2, 0x16, 0xe9,
            0xb0, 0xbf, 0x70, 0x38, 0xbf, 0xff, 0xfe, 0x90, 0x50, 0x00, 0x0c, 0x89, 0x35, 0xf1,
            0xe1, 0x2d, 0x6a, 0xf7, 0x57, 0xaf, 0x87, 0x3a, 0xf7, 0x98, 0x3e, 0x5c, 0xd6, 0x00,
            0xf2, 0x0c, 0x8d, 0x84, 0xb8, 0x35, 0x09, 0x0d, 0x24, 0xb4, 0xe1, 0xf8, 0x2b, 0xef,
            0xc4, 0xb6, 0x55, 0xba, 0x93, 0xfd, 0xe8, 0x72, 0xe7, 0x84, 0xe6, 0x23, 0x96, 0x50,
            0x8d, 0xa0, 0x86, 0x5b, 0x86, 0x3b, 0xe1, 0x78, 0x52, 0xc8, 0xbf, 0x5e, 0xe3, 0xdd,
            0x45, 0x07, 0xdf, 0xf6, 0x08, 0x61, 0x20, 0x69, 0x1d, 0x8e, 0xcd, 0x91, 0x08, 0x78,
            0x61, 0xdf,
        ];
        let priv_exp: [u8; RSA_MODULUS_BYTES] = [
            0x54, 0xec, 0x5d, 0x54, 0x42, 0x13, 0x25, 0xbe, 0x19, 0x32, 0xf7, 0x42, 0x58, 0x9c,
            0xb2, 0x0b, 0xde, 0xf7, 0x3d, 0xe0, 0x11, 0x7c, 0x1b, 0xb2, 0xb7, 0xce, 0x9e, 0x13,
            0x40, 0x13, 0xe0, 0x80, 0x32, 0x8b, 0xf2, 0xb5, 0x39, 0x48, 0xb2, 0xa1, 0x17, 0x0a,
            0xbc, 0x6b, 0x66, 0xbf, 0x46, 0x49, 0x39, 0x2e, 0x62, 0xde, 0x81, 0xc7, 0xeb, 0xe0,
            0xbb, 0x3c, 0x53, 0xaf, 0x48, 0x31, 0x6e, 0x21, 0x77, 0x9c, 0xcf, 0xba, 0xa2, 0x4f,
            0x38, 0x12, 0xa9, 0xd3, 0x8e, 0xfe, 0xe2, 0x08, 0xbd, 0x0c, 0x91, 0xb0, 0x21, 0xe8,
            0xf7, 0x07, 0x08, 0x1f, 0x65, 0x26, 0x3b, 0x02, 0xb5, 0x76, 0x3e, 0xbd, 0xd0, 0x5f,
            0x15, 0xb8, 0xb5, 0x2e, 0xa7, 0xcb, 0x62, 0xd2, 0xdd, 0xb0, 0x61, 0x02, 0x97, 0xb8,
            0xe5, 0x1e, 0x05, 0x7c, 0x52, 0xcb, 0x83, 0x3e, 0xfb, 0x2a, 0x26, 0x2e, 0x96, 0xd1,
            0xd6, 0xa1,
        ];
        let scrambled = scramble_rsa_modulus(&modulus);
        assert_ne!(scrambled, modulus);
        assert_eq!(unscramble_rsa_modulus(&scrambled), modulus);

        // Pinned byte-vector control for unscramble_rsa_modulus on sequential bytes.
        let mut seq = [0u8; RSA_MODULUS_BYTES];
        for (i, b) in seq.iter_mut().enumerate() {
            *b = i as u8;
        }
        let unscrambled_seq = unscramble_rsa_modulus(&seq);
        assert_eq!(unscrambled_seq[0..4], [0x40, 0x40, 0x40, 0x40]);
        assert_eq!(unscrambled_seq[0x0d..0x11], [0x79, 0x7b, 0x79, 0x67]);
        assert_eq!(unscrambled_seq[0x4d..0x51], [0x40, 0x41, 0x42, 0x43]);
        assert_eq!(scramble_rsa_modulus(&unscrambled_seq), seq);

        assert_eq!(LOGIN_PROTOCOL_VERSION, 0x0000_C621);
        assert_eq!(GAME_PROTOCOL_VERSION, 656);

        let ct = rsa_encrypt_login_block(&modulus, "headless_1", "secret_pw").unwrap();
        let pt = rsa_mod_pow_raw(&ct, &priv_exp, &modulus).unwrap();
        assert_eq!(&pt[0x62..0x62 + 10], b"headless_1");
        assert_eq!(pt[0x62 + 10], 0);
        assert_eq!(&pt[0x70..0x70 + 9], b"secret_pw");
        assert_eq!(pt[0x70 + 9], 0);

        assert!(rsa_encrypt_login_block(&modulus, "", "pw").is_err());
        assert!(rsa_encrypt_login_block(&modulus, "too_long_username_15", "pw").is_err());
    }

    #[test]
    fn wire_decoders_match_l2_c4_protocol_encoders() {
        let mut cs_ints = [0i32; CHAR_SELECT_INT_STRIDE];
        cs_ints[0] = 42;
        cs_ints[1] = 1;
        cs_ints[2] = 0;
        cs_ints[3] = 10;
        cs_ints[9] = 25;
        let cs = decode_char_select_info(&encode_char_select_info(
            &["HeadlessOne"],
            &["headless_1"],
            &cs_ints,
            &[300.0, 200.0, 500.0, 400.0],
        ))
        .unwrap();
        assert_eq!(cs.chars.len(), 1);
        assert_eq!(cs.chars[0].name, "HeadlessOne");
        assert_eq!(cs.chars[0].char_id, 42);
        assert_eq!(cs.chars[0].level, 25);
        assert_eq!(cs.chars[0].max_hp, 500.0);

        let mut ui_ints = [0i32; USER_INFO_INTS_LEN];
        ui_ints[0] = 83400;
        ui_ints[1] = 148600;
        ui_ints[2] = -3400;
        ui_ints[4] = 2_000_001;
        ui_ints[8] = 40;
        ui_ints[16] = 1200;
        ui_ints[17] = 1100;
        ui_ints[88] = 400;
        ui_ints[89] = 350;
        let ui = decode_user_info(&encode_user_info(
            &ui_ints,
            &[500.0, 5000.0, 1.0, 1.0, 8.0, 24.0],
            "Hero",
            "Title",
            &[1, 2],
        ))
        .unwrap();
        assert_eq!(ui.actor_id, 2_000_001);
        assert_eq!(ui.name, "Hero");
        assert_eq!(ui.title, "Title");
        assert_eq!((ui.max_hp, ui.hp, ui.max_cp, ui.cp), (1200, 1100, 400, 350));

        let items = decode_items_list(&encode_items_list(
            true,
            &[4.0, 1001.0, 57.0, 5000.0, 5.0, 1.0, 0.0, 3.0],
        ))
        .unwrap();
        assert!(items.popup);
        assert_eq!(items.items[0].item_id, 57);
        assert_eq!(items.items[0].amount, 5000);
        assert!(items.items[0].equipped);
        assert_eq!(items.items[0].enchant, 3);

        let html = decode_npc_html_message(&encode_npc_html(77, "<html>Hi</html>")).unwrap();
        assert_eq!(html.npc_object_id, 77);
        assert_eq!(html.html, "<html>Hi</html>");

        let sm = decode_system_message(&encode_console_text(
            1234,
            &[
                ConsoleParam::Text("Alice"),
                ConsoleParam::Int { kind: 1, value: 99 },
                ConsoleParam::Skill { id: 1204, level: 2 },
            ],
        ))
        .unwrap();
        assert_eq!(sm.message_id, 1234);
        assert_eq!(
            sm.params,
            vec![
                SysMsgParam::Text("Alice".to_string()),
                SysMsgParam::Int { kind: 1, value: 99 },
                SysMsgParam::Skill { id: 1204, level: 2 },
            ]
        );

        let su = decode_status_update(&encode_status_update(99, &[9, 10], &[500.0, 600.0])).unwrap();
        assert_eq!(su.object_id, 99);
        assert_eq!(su.attrs, vec![(9, 500), (10, 600)]);

        let mut ci_ints = [0i32; CHAR_INFO_INTS_LEN];
        ci_ints[4] = 2_000_002;
        ci_ints[27] = 55;
        let ci = decode_char_info(&encode_char_info(
            &ci_ints,
            &[1.0, 1.0, 8.0, 24.0],
            "Other",
            "Shop",
            &[],
        ))
        .unwrap();
        assert_eq!(ci.actor_id, 2_000_002);
        assert_eq!(ci.name, "Other");
        assert_eq!(ci.title, "Shop");
        assert_eq!(ci.clan_id, 55);

        let mut ni_ints = [0i32; NPC_INFO_INTS_LEN];
        ni_ints[0] = 3_000_001;
        ni_ints[1] = 1_007_001;
        ni_ints[2] = 1;
        ni_ints[16] = 1;
        let ni = decode_npc_info(&encode_npc_info(
            &ni_ints,
            &[1.0, 8.0, 24.0, 1.0],
            "Guard",
            "Town",
        ))
        .unwrap();
        assert_eq!(ni.object_id, 3_000_001);
        assert!(ni.attackable);
        assert!(ni.dead);
        assert_eq!(ni.name, "Guard");
        assert_eq!(ni.title, "Town");

        let die = decode_die(&encode_die(123, true, false, true, false)).unwrap();
        assert_eq!(die.object_id, 123);
        assert!(die.sweepable && die.to_castle && !die.to_clan_hall);

        let rev = decode_revive(&encode_revive(123)).unwrap();
        assert_eq!(rev.object_id, 123);

        let sc = decode_shortcut_init(&encode_shortcut_init(&[2, 0, 1204, 2, 1, 1, 3, 57, 0, 0])).unwrap();
        assert_eq!(sc.shortcuts.len(), 2);
        assert_eq!(sc.shortcuts[0].level, Some(2));
        assert_eq!(sc.shortcuts[1].level, None);

        let cmds = [MacroCommandEntry {
            cmd_type: 1,
            d1: 0,
            d2: 0,
            command: "/useskill Heal",
        }];
        let m_entry = MacroPacketEntry {
            id: 1000,
            name: "Heal",
            descr: "Self",
            acronym: "HL",
            icon: 2,
            commands: &cmds,
        };
        let ml = decode_macro_list(&encode_macro_list(5, 1, Some(&m_entry))).unwrap();
        assert_eq!(ml.revision, 5);
        assert_eq!(ml.count, 1);
        let me = ml.entry.unwrap();
        assert_eq!(me.id, 1000);
        assert_eq!(me.commands[0].command, "/useskill Heal");

        // TeleportToLocation (0x28) 5-d positive + 4-d truncated negative.
        let tp_bytes = l2_c4_protocol::game_responses::encode_teleport_to_location(10, 20, 30, 40, true);
        let tp_dec = crate::wire_client::decode_teleport_to_location(&tp_bytes).unwrap();
        assert_eq!((tp_dec.target_id, tp_dec.x, tp_dec.y, tp_dec.z, tp_dec.fast_tp), (10, 20, 30, 40, 1));
        assert!(crate::wire_client::decode_teleport_to_location(&tp_bytes[..17]).is_err());

        // FriendList (0xfa) canonical cdb + dSdd positive + bare/negative-count negatives.
        let fl_empty = l2_c4_protocol::social_responses::encode_friend_list(&[]);
        assert!(crate::wire_client::decode_friend_list(&fl_empty).unwrap().is_empty());
        let fl_pop = l2_c4_protocol::social_responses::encode_friend_list(&[
            (10, "Alice", true, 10),
            (20, "Bob", false, 0),
        ]);
        assert_eq!(
            crate::wire_client::decode_friend_list(&fl_pop).unwrap(),
            vec![(10, "Alice".to_string(), true, 10), (20, "Bob".to_string(), false, 0)]
        );
        assert!(crate::wire_client::decode_friend_list(&[0xfa]).is_err());
        assert!(crate::wire_client::decode_friend_list(&[0xfa, 0xff, 0xff, 0xff, 0xff]).is_err());

        // Negative controls: wrong opcode, empty frame, negative count, oversized count, truncated packet.
        assert_eq!(decode_die(&[]), Err(DecodeError::EmptyFrame));
        assert!(matches!(
            decode_die(&encode_revive(1)),
            Err(DecodeError::UnexpectedOpcode {
                expected: 0x06,
                actual: Some(0x07)
            })
        ));
        assert!(matches!(
            decode_items_list(&[0x1b, 0, 0, 0xff, 0xff]),
            Err(DecodeError::InvalidCount { count: -1, .. })
        ));
        assert!(matches!(
            decode_status_update(&[0x0e, 1, 0, 0, 0, 0xff, 0xff, 0xff, 0x7f]),
            Err(DecodeError::InvalidCount { count: 2_147_483_647, .. })
        ));
        assert!(matches!(
            decode_char_select_info(&[0x13, 0xff, 0xff, 0xff, 0x7f]),
            Err(DecodeError::InvalidCount { count: 2_147_483_647, .. })
        ));
        assert!(decode_revive(&[0x07, 1, 2]).is_err());
    }

    #[test]
    fn wire_client_sends_game_protocol_656_and_preserves_coalesced_frames() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut len_buf = [0u8; 2];
            sock.read_exact(&mut len_buf).unwrap();
            let total = u16::from_le_bytes(len_buf) as usize;
            let mut body = vec![0u8; total - 2];
            sock.read_exact(&mut body).unwrap();
            let mut r = PacketReader::new(&body);
            assert_eq!(r.opcode(), Some(0x00));
            assert_eq!(r.read_d().unwrap(), GAME_PROTOCOL_VERSION);

            // Plaintext CipherInit (zero xor key).
            sock.write_all(&frame_packet(&encode_cipher_init([0u8; 8])).unwrap())
                .unwrap();

            // Send 3 coalesced packets in one TCP write.
            let mut batch = Vec::new();
            batch.extend_from_slice(&frame_packet(&encode_revive(101)).unwrap());
            batch.extend_from_slice(&frame_packet(&encode_revive(202)).unwrap());
            batch.extend_from_slice(&frame_packet(&[]).unwrap()); // empty 2-byte frame -> opcode: None
            sock.write_all(&batch).unwrap();
            sock.flush().unwrap();
        });

        let mut client =
            C4WireClient::connect_game_server("127.0.0.1", port, Duration::from_secs(3)).unwrap();
        let p1 = client.poll_packet(Duration::from_secs(2)).unwrap().unwrap();
        let p2 = client.poll_packet(Duration::from_secs(2)).unwrap().unwrap();
        let p3 = client.poll_packet(Duration::from_secs(2)).unwrap().unwrap();
        assert_eq!(p1.seq, 0);
        assert_eq!(decode_revive(&p1.body).unwrap().object_id, 101);
        assert_eq!(p2.seq, 1);
        assert_eq!(decode_revive(&p2.body).unwrap().object_id, 202);
        assert_eq!(p3.seq, 2);
        assert_eq!(p3.opcode, None);
        server.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn run_command_sync_sigkills_term_ignoring_grandchild() {
        use crate::checker::run_command_sync_with_options;
        use std::process::Command;

        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let base = std::env::temp_dir().join(format!(
            "l2-cmd-pgkill-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let _guard = TempDirGuard(base.clone());
        let pidfile = base.join("grandchild.pid");

        let mut env = HashMap::new();
        env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
        let cmd_str = format!(
            "sh -c \"trap '' TERM; echo \\$\\$ > '{}'; exec sleep 30\" & wait",
            pidfile.display()
        );

        let started = std::time::Instant::now();
        let res = run_command_sync_with_options(
            "sh",
            &["-c".to_string(), cmd_str],
            &base,
            &env,
            Duration::from_millis(800),
            Duration::from_millis(250),
            Duration::from_secs(2),
        );
        let elapsed = started.elapsed();
        assert!(
            matches!(res.exit_code, 124 | 137),
            "expected timeout exit 124/137, got {} (stderr: {})",
            res.exit_code,
            res.stderr
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "timeout kill took too long: {elapsed:?}"
        );
        assert!(!res.stderr.contains("detached"), "unexpected detach: {}", res.stderr);
        assert!(!res.stderr.contains("read error"), "unexpected read error: {}", res.stderr);
        assert!(res.stderr.contains("timed out"));

        let grandchild_pid_raw = fs::read_to_string(&pidfile).unwrap().trim().to_string();
        let grandchild_pid: u32 = grandchild_pid_raw
            .parse()
            .expect("grandchild pidfile must contain a valid integer PID");
        let grandchild_pid = grandchild_pid.to_string();
        let mut alive = true;
        for _ in 0..40 {
            let status = Command::new("kill")
                .args(["-0", &grandchild_pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            if !status.success() {
                alive = false;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        if alive {
            let _ = Command::new("kill")
                .args(["-KILL", &grandchild_pid])
                .status();
            panic!("grandchild pid {grandchild_pid} survived timeout SIGKILL");
        }
    }

    #[cfg(unix)]
    #[test]
    fn run_command_sync_preserves_partial_output_and_fails_on_lingering_pipe() {
        use crate::checker::run_command_sync_with_options;
        use std::process::Command;

        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let base = std::env::temp_dir().join(format!(
            "l2-cmd-linger-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let _guard = TempDirGuard(base.clone());
        let pidfile = base.join("linger.pid");

        let mut env = HashMap::new();
        env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
        let cmd_str = format!(
            "echo hello; (sleep 5) & echo $! > '{}'; exit 0",
            pidfile.display()
        );

        let res = run_command_sync_with_options(
            "sh",
            &["-c".to_string(), cmd_str],
            &base,
            &env,
            Duration::from_secs(5),
            Duration::from_millis(200),
            Duration::from_millis(250),
        );

        if let Ok(raw_pid) = fs::read_to_string(&pidfile) {
            let pid = raw_pid.trim();
            if !pid.is_empty() {
                let _ = Command::new("kill")
                    .args(["-KILL", pid])
                    .stderr(std::process::Stdio::null())
                    .status();
            }
        }

        assert!(
            res.stdout.contains("hello"),
            "partial stdout lost: {:?}",
            res.stdout
        );
        assert_ne!(res.exit_code, 0, "incomplete capture must never return 0");
        assert!(
            res.stderr.contains("detached"),
            "expected detached note in stderr: {}",
            res.stderr
        );
    }

    #[cfg(unix)]
    #[test]
    fn run_command_sync_caps_output_at_32_mib_with_positive_control() {
        use crate::checker::run_command_sync;
        let cwd = std::env::temp_dir();
        let mut env = HashMap::new();
        env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());

        let under = run_command_sync(
            "sh",
            &["-c".to_string(), "printf 'ok-under-cap'".to_string()],
            &cwd,
            &env,
            Duration::from_secs(5),
        );
        assert_eq!(under.exit_code, 0);
        assert_eq!(under.stdout, "ok-under-cap");
        assert!(!under.stdout.contains("[output truncated at 32 MiB]"));

        let capped = run_command_sync(
            "sh",
            &["-c".to_string(), "head -c 34603008 /dev/zero".to_string()],
            &cwd,
            &env,
            Duration::from_secs(10),
        );
        assert_eq!(capped.exit_code, 0);
        assert!(capped.stdout.len() <= 32 * 1024 * 1024 + 64);
        assert!(capped.stdout.contains("[output truncated at 32 MiB]"));
    }

    #[cfg(unix)]
    #[test]
    fn run_command_sync_does_not_misattribute_child_exit_137_as_timeout() {
        use crate::checker::{extract_error_summary, run_command_sync};
        let cwd = std::env::temp_dir();
        let mut env = HashMap::new();
        env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());

        for (code, msg) in [(137, "real_oom_err"), (124, "real_tool_exit_124")] {
            let res = run_command_sync(
                "sh",
                &["-c".to_string(), format!("echo {msg} >&2; exit {code}")],
                &cwd,
                &env,
                Duration::from_secs(5),
            );
            assert_eq!(res.exit_code, code);
            assert!(res.stderr.contains(msg), "stderr: {}", res.stderr);
            assert!(!res.stderr.contains("timed out"), "false timeout: {}", res.stderr);
            assert_eq!(
                extract_error_summary(&res.stderr, &res.stdout).as_deref(),
                Some(msg)
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn run_command_sync_partial_stderr_on_timeout_preserves_text_and_reports_timeout() {
        use crate::checker::run_command_sync_with_options;
        let cwd = std::env::temp_dir();
        let mut env = HashMap::new();
        env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());

        let res = run_command_sync_with_options(
            "sh",
            &["-c".to_string(), "printf partial_err >&2; exec sleep 10".to_string()],
            &cwd,
            &env,
            Duration::from_millis(1200),
            Duration::from_millis(200),
            Duration::from_secs(2),
        );
        assert!(
            res.exit_code == 124 || res.exit_code == 137,
            "expected timeout exit 124/137, got {} (stderr: {})",
            res.exit_code,
            res.stderr
        );
        assert!(
            res.stderr.contains("partial_err\nCommand timed out after"),
            "expected exact newline boundary in stderr: {:?}",
            res.stderr
        );
    }

    #[cfg(unix)]
    #[test]
    fn timeout_guard_works_under_sighup_dfl_and_ign_watchdog() {
        use crate::checker::TIMEOUT_GROUP_GUARD_SH;
        use std::process::Command;

        let py_status = Command::new("python3")
            .arg("--version")
            .status()
            .expect("python3 must be available for timeout guard watchdog test");
        assert!(py_status.success(), "python3 --version failed: {py_status}");

        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let base = std::env::temp_dir().join(format!("l2-guard-sighup-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let _guard = TempDirGuard(base.clone());

        // 1. SIGHUP=SIG_DFL: normal command exits 0 cleanly without creating either marker.
        let m1 = base.join("m1");
        let w1 = base.join("w1");
        let py_dfl = r#"
import signal, subprocess, sys
signal.signal(signal.SIGHUP, signal.SIG_DFL)
p = subprocess.Popen(
    ["sh", "-c", sys.argv[1], "_", sys.argv[2], sys.argv[3], "sh", "-c", "echo ok"],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    start_new_session=True,
)
rc = p.wait(timeout=5)
p.stdin.close()
out = p.stdout.read()
err = p.stderr.read()
sys.stdout.buffer.write(out)
sys.stderr.buffer.write(err)
sys.exit(rc)
"#;
        let out_dfl = Command::new("python3")
            .args([
                "-c",
                py_dfl,
                TIMEOUT_GROUP_GUARD_SH,
                &m1.to_string_lossy(),
                &w1.to_string_lossy(),
            ])
            .output()
            .unwrap();
        assert_eq!(out_dfl.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out_dfl.stderr));
        assert_eq!(String::from_utf8_lossy(&out_dfl.stdout).trim(), "ok");
        assert!(!m1.exists(), "timeout marker must not exist on normal exit");
        assert!(!w1.exists(), "watchdog marker must not exist on normal exit");

        // 2. Shared helper: verify stdin-EOF watchdog teardown under BOTH SIGHUP=SIG_DFL and SIGHUP=SIG_IGN.
        let run_watchdog_case = |mode: &str| {
            let to_marker = base.join(format!("to_{mode}"));
            let wd_marker = base.join(format!("wd_{mode}"));
            let pidfile = base.join(format!("gc_{mode}.pid"));
            let cmd_str = format!(
                "sh -c \"trap '' TERM; echo \\$\\$ > '{}'; exec sleep 30\" & wait",
                pidfile.display()
            );
            let py_wd = r#"
import os, signal, subprocess, sys, time
mode = sys.argv[1]
script = sys.argv[2]
to_marker = sys.argv[3]
wd_marker = sys.argv[4]
pidfile = sys.argv[5]
cmd_str = sys.argv[6]
if mode == "dfl":
    signal.signal(signal.SIGHUP, signal.SIG_DFL)
elif mode == "ign":
    signal.signal(signal.SIGHUP, signal.SIG_IGN)
else:
    raise RuntimeError(f"unknown mode: {mode}")

p = subprocess.Popen(
    ["sh", "-c", script, "_", to_marker, wd_marker, "sh", "-c", cmd_str],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    start_new_session=True,
)

# Wait until grandchild installed `trap '' TERM` and wrote its PID.
gpid = None
deadline = time.monotonic() + 5.0
while time.monotonic() < deadline:
    if os.path.exists(pidfile):
        raw = open(pidfile, "r", encoding="utf-8").read().strip()
        if raw.isdigit():
            gpid = int(raw)
            break
    time.sleep(0.01)
if gpid is None:
    p.kill()
    p.wait(timeout=2.0)
    raise AssertionError(f"grandchild pidfile not populated within 5s for mode={mode}")

p.stdin.close()
rc = p.wait(timeout=5.0)
if rc == 0:
    raise AssertionError(f"expected non-zero rc on watchdog teardown for mode={mode}, got 0")
if not os.path.exists(wd_marker):
    raise AssertionError(f"expected watchdog marker to exist for mode={mode}")
if os.path.exists(to_marker):
    raise AssertionError(f"timeout marker must not exist on watchdog teardown for mode={mode}")

# Poll briefly for grandchild reap.
alive = True
reap_deadline = time.monotonic() + 2.0
while time.monotonic() < reap_deadline:
    try:
        os.kill(gpid, 0)
    except ProcessLookupError:
        alive = False
        break
    time.sleep(0.02)
if alive:
    try:
        os.kill(gpid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    raise AssertionError(f"grandchild pid {gpid} survived watchdog teardown for mode={mode}")
sys.exit(0)
"#;
            let started = std::time::Instant::now();
            let out = Command::new("python3")
                .args([
                    "-c",
                    py_wd,
                    mode,
                    TIMEOUT_GROUP_GUARD_SH,
                    &to_marker.to_string_lossy(),
                    &wd_marker.to_string_lossy(),
                    &pidfile.to_string_lossy(),
                    &cmd_str,
                ])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "watchdog mode={mode} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "watchdog mode={mode} took too long: {:?}",
                started.elapsed()
            );
            assert!(wd_marker.exists(), "wd_marker missing for mode={mode}");
            assert!(!to_marker.exists(), "to_marker must not exist for mode={mode}");
        };

        run_watchdog_case("dfl");
        run_watchdog_case("ign");
    }

    #[cfg(unix)]
    #[test]
    fn run_command_streaming_stdout_lines_handles_over_32_mib_and_fails_on_16_mib_single_line() {
        use crate::checker::run_command_streaming_stdout_lines;
        use std::sync::{Arc, Mutex};

        let cwd = std::env::temp_dir();
        let mut env = HashMap::new();
        env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());

        let stats = Arc::new(Mutex::new((0usize, 0usize, String::new())));
        let stats_sink = Arc::clone(&stats);
        let streamed = run_command_streaming_stdout_lines(
            "sh",
            &[
                "-c".to_string(),
                "yes '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde' | head -n 560000 && echo 'TAIL_SENTINEL_AFTER_34_MIB'".to_string(),
            ],
            &cwd,
            &env,
            Duration::from_secs(15),
            move |line| {
                if let Ok(mut g) = stats_sink.lock() {
                    g.0 += 1;
                    g.1 += line.len() + 1;
                    if line.starts_with("TAIL_SENTINEL") {
                        g.2 = line.to_string();
                    }
                }
            },
        );
        assert_eq!(streamed.exit_code, 0, "stderr: {}", streamed.stderr);
        let (line_count, total_bytes, tail_sentinel) = stats.lock().unwrap().clone();
        assert_eq!(line_count, 560_001);
        assert!(total_bytes > 34 * 1024 * 1024, "expected >34 MiB, got {total_bytes}");
        assert_eq!(tail_sentinel, "TAIL_SENTINEL_AFTER_34_MIB");

        let over_line = run_command_streaming_stdout_lines(
            "sh",
            &["-c".to_string(), "head -c 17825792 /dev/zero".to_string()],
            &cwd,
            &env,
            Duration::from_secs(10),
            |_line| {},
        );
        assert_ne!(over_line.exit_code, 0, "oversized single line must fail closed");
        assert!(
            over_line.stderr.contains("exceeded 16 MiB"),
            "expected 16 MiB single-line error in stderr: {}",
            over_line.stderr
        );
    }

    #[test]
    fn send_raw_oversize_preserves_nonzero_xor_cipher_sync() {
        use l2_c4_protocol::crypto::C4XorCipher;
        use l2_c4_protocol::framing::MAX_PAYLOAD;

        let xor_key = [0x94, 0x35, 0x00, 0x00, 0xA1, 0x6C, 0x54, 0x87];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let expected_payload = vec![0x09, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77];
        let server_expected = expected_payload.clone();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut len_buf = [0u8; 2];
            sock.read_exact(&mut len_buf).unwrap();
            let pv_len = u16::from_le_bytes(len_buf) as usize;
            let mut pv_body = vec![0u8; pv_len - 2];
            sock.read_exact(&mut pv_body).unwrap();

            sock.write_all(&frame_packet(&encode_cipher_init(xor_key)).unwrap())
                .unwrap();
            sock.flush().unwrap();

            // Receive the single valid packet after client rejected oversize send_raw.
            sock.read_exact(&mut len_buf).unwrap();
            let total = u16::from_le_bytes(len_buf) as usize;
            let mut body = vec![0u8; total - 2];
            sock.read_exact(&mut body).unwrap();
            let mut server_cipher = C4XorCipher::new(xor_key);
            server_cipher.enable();
            server_cipher.decrypt_in_place(&mut body);
            assert_eq!(body, server_expected);
        });

        let mut client =
            C4WireClient::connect_game_server("127.0.0.1", port, Duration::from_secs(3)).unwrap();
        let oversize = vec![0xABu8; MAX_PAYLOAD + 1];
        assert!(client.send_raw(&oversize).is_err());
        client.send_raw(&expected_payload).unwrap();
        server.join().unwrap();
    }

    #[test]
    #[ignore = "requires built l2-server release binary (run with -- --ignored)"]
    fn live_base_server_full_handshake_and_enter_world() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .unwrap();
        let target_dir = std::env::var("CARGO_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| root.join("target"));
        let bin = target_dir.join("release").join("l2-server");
        let mut harness = ServerHarness::spawn(root, &bin, Duration::from_secs(30)).unwrap();
        let timeout = Duration::from_secs(10);

        let mut client = C4WireClient::authenticate(
            "127.0.0.1",
            harness.auth_port(),
            Some(harness.game_port()),
            "headless_1",
            "testpass123",
            timeout,
        )
        .unwrap();
        let _lobby = client.wait_char_select(0, timeout).unwrap();
        let updated = client
            .create_char("HeadlessOne", 0, 0, 0, 0, 0, 0, timeout)
            .unwrap();
        assert_eq!(updated.chars.len(), 1);
        assert_eq!(updated.chars[0].name, "HeadlessOne");

        let ui = client.enter_world(0, timeout).unwrap();
        assert_eq!(ui.name, "HeadlessOne");
        assert!(ui.actor_id > 0);
        assert!(ui.max_hp > 0);

        client.logout_and_close(timeout).unwrap();
        harness.shutdown();
    }
}
