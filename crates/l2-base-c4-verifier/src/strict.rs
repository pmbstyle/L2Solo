//! Strict Layer 1 Base C4 judge (`--strict`).
//!
//! Enforces zero bot crates, Lean/Kani/TLA+ (treating `SKIPPED`/`UNAVAILABLE` as failure),
//! conformance report `fail == 0` + exhaustive 63-rule coverage matrix, `l2-c4-rules-core`
//! runtime wiring scan, all 8 live TCP & catalog oracle modules, and `/observer/api/perf`
//! (`bots.count == 0`, `botsEnabled == false`, `tick_total.count > 0`, `p95_ms <= 25.0`).
//! Never short-circuits; emits a clean `redBugs` inventory and exits `1` whenever any check
//! fails or any bug/gap is red.

use std::path::Path;
use std::time::Duration;

use serde::Serialize;

use crate::c4_map::{build_completeness_map_summary, CompletenessMapSummary};
use crate::checker::{
    run_build_and_tree, run_formal_checks_with_jobs, run_pillar1, BuildCheckResult,
    FormalChecksResult, DEFAULT_FORMAL_JOBS,
    Pillar1Result, AENEAS_PROMOTED_KEYS, BOT_CRATES,
};
use crate::oracles::{
    check_rule_coverage_with_root, oracle_env, run_all_oracles, scan_unwired_rules_core,
    OracleConfig, OracleStatus, OracleSuiteResult, RedBugEntry, RuleCoverageAuditResult,
    ServerSlotGate,
    UnwiredRulesScanResult,
};
use crate::perf::{run_isolated_perf_probe_with_options, LivePerfResult};
use crate::registry::{
    base_c4_subsystems, validate_subsystem_registry, RegistryValidation, SubsystemEntry,
};
use crate::report::{fmt_ms, iso_timestamp_now, summarize_formal_group};

/// Maximum acceptable p95 tick latency (ms) in a 0-bot Base C4 server.
pub const STRICT_MAX_P95_MS: f64 = 25.0;

/// Options captured in a `--strict` report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrictOptions {
    pub skip_formal: bool,
    pub skip_live: bool,
    pub binary_override: Option<String>,
    pub binary_provenance: String,
    pub timeout_ms: u64,
}

/// Top-level JSON output for `--strict`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrictReport {
    pub schema_version: u32,
    pub generated_at: String,
    pub strict: bool,
    pub overall_status: String,
    pub exit_code: i32,
    pub options: StrictOptions,
    pub build: BuildCheckResult,
    pub pillar1: Pillar1Result,
    pub rule_coverage: RuleCoverageAuditResult,
    pub unwired_rules_core: UnwiredRulesScanResult,
    pub formal: FormalChecksResult,
    pub oracles: Option<OracleSuiteResult>,
    pub live_perf: LivePerfResult,
    pub registry_validation: RegistryValidation,
    pub subsystems: Vec<SubsystemEntry>,
    pub completeness_map: CompletenessMapSummary,
    pub red_bugs: Vec<RedBugEntry>,
}

/// Evaluates `/observer/api/perf` against strict thresholds (adds `p95_ms <= 25.0`).
pub fn check_strict_perf_budget(live_perf: &LivePerfResult) -> Vec<RedBugEntry> {
    let mut bugs = Vec::new();
    if live_perf.status != "PASS" {
        bugs.push(RedBugEntry {
            id: "perf::observer_api_perf".to_string(),
            group: "runtime_perf".to_string(),
            pillar: "pillar3_perf".to_string(),
            severity: "high".to_string(),
            status: live_perf.status.to_ascii_lowercase(),
            issue_ref: None,
            rule_id: None,
            message: format!(
                "Strict /observer/api/perf probe did not pass (status={})",
                live_perf.status
            ),
            evidence: live_perf
                .reason
                .clone()
                .or_else(|| (!live_perf.errors.is_empty()).then(|| live_perf.errors.join("; "))),
        });
        return bugs;
    }

    let Some(m) = &live_perf.metrics else {
        bugs.push(RedBugEntry {
            id: "perf::metrics_missing".to_string(),
            group: "runtime_perf".to_string(),
            pillar: "pillar3_perf".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: "Base C4 /observer/api/perf reported PASS without metrics payload".to_string(),
            evidence: None,
        });
        return bugs;
    };
    if let Some(p95) = m.p95_ms {
        if !p95.is_finite() || p95 > STRICT_MAX_P95_MS {
            bugs.push(RedBugEntry {
                id: "perf::p95_budget_exceeded".to_string(),
                group: "runtime_perf".to_string(),
                pillar: "pillar3_perf".to_string(),
                severity: "high".to_string(),
                status: "fail".to_string(),
                issue_ref: None,
                rule_id: None,
                message: format!(
                    "Base C4 tick_total p95_ms ({p95:.3}) exceeded strict budget ({STRICT_MAX_P95_MS:.1} ms)"
                ),
                evidence: Some(format!(
                    "avg={}ms p95={}ms max={}ms",
                    fmt_ms(m.avg_ms),
                    fmt_ms(m.p95_ms),
                    fmt_ms(m.max_ms)
                )),
            });
        }
    } else {
        bugs.push(RedBugEntry {
            id: "perf::p95_missing".to_string(),
            group: "runtime_perf".to_string(),
            pillar: "pillar3_perf".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: "Base C4 /observer/api/perf missing finite p95_ms".to_string(),
            evidence: None,
        });
    }
    bugs
}

/// Pure strict aggregator: collects every failure, gap, and `SKIPPED/UNAVAILABLE` formal check
/// into `redBugs` without short-circuiting. Returns `(overall_status, exit_code, red_bugs)`.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_strict_outcome(
    build: &BuildCheckResult,
    pillar1: &Pillar1Result,
    rule_coverage: &RuleCoverageAuditResult,
    unwired_rules_core: &UnwiredRulesScanResult,
    formal: &FormalChecksResult,
    oracles: Option<&OracleSuiteResult>,
    live_perf: &LivePerfResult,
    registry_validation: &RegistryValidation,
) -> (&'static str, i32, Vec<RedBugEntry>) {
    let mut red_bugs = Vec::new();

    // Pillar 0: Build + bot-crate exclusion for BOTH l2-server --no-default-features and l2-base-c4-verifier
    if build.status != "PASS" {
        red_bugs.push(RedBugEntry {
            id: "pillar0::build_or_bot_crate_leak".to_string(),
            group: "build_deps".to_string(),
            pillar: "pillar0".to_string(),
            severity: "critical".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: "Base-game build or 0/13 bot-crate exclusion failed".to_string(),
            evidence: build.error.clone(),
        });
    }

    // Pillar 1: Conformance report (fail == 0)
    if !pillar1.conformance.ok || pillar1.conformance.fail > 0 {
        red_bugs.push(RedBugEntry {
            id: "pillar1::conformance".to_string(),
            group: "conformance".to_string(),
            pillar: "pillar1_conformance".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: format!(
                "Conformance report validation failed (ok={}, fail={})",
                pillar1.conformance.ok, pillar1.conformance.fail
            ),
            evidence: if !pillar1.conformance.failed_rules.is_empty() {
                Some(pillar1.conformance.failed_rules.join(", "))
            } else if !pillar1.conformance.errors.is_empty() {
                Some(pillar1.conformance.errors.join("; "))
            } else {
                None
            },
        });
    }

    // Pillar 1: Exhaustive 63-rule coverage matrix
    if !rule_coverage.ok {
        red_bugs.push(RedBugEntry {
            id: "pillar1::rule_coverage_matrix".to_string(),
            group: "conformance".to_string(),
            pillar: "pillar1_coverage".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: Some("TON14/L2Solo#288".to_string()),
            rule_id: None,
            message: format!(
                "Rule coverage matrix incomplete ({}/{} covered, {} uncovered, {} duplicates, {} stale, {} missing Lean targets)",
                rule_coverage.covered,
                rule_coverage.total_non_pass,
                rule_coverage.uncovered_rules.len(),
                rule_coverage.duplicate_matrix_entries.len(),
                rule_coverage.stale_matrix_entries.len(),
                rule_coverage.missing_lean_targets.len(),
            ),
            evidence: {
                let mut parts = Vec::new();
                if !rule_coverage.uncovered_rules.is_empty() {
                    parts.push(format!("uncovered: {}", rule_coverage.uncovered_rules.join(", ")));
                }
                if !rule_coverage.duplicate_matrix_entries.is_empty() {
                    parts.push(format!("duplicates: {}", rule_coverage.duplicate_matrix_entries.join(", ")));
                }
                if !rule_coverage.stale_matrix_entries.is_empty() {
                    parts.push(format!("stale: {}", rule_coverage.stale_matrix_entries.join(", ")));
                }
                if !rule_coverage.missing_lean_targets.is_empty() {
                    parts.push(format!("missingLean: {}", rule_coverage.missing_lean_targets.join(", ")));
                }
                (!parts.is_empty()).then(|| parts.join("; "))
            },
        });
    }

    // Static wiring check: crates/l2-c4-rules-core/src/ pub fn referenced in non-test crates/l2-server/src/
    if let Some(err) = &unwired_rules_core.error {
        red_bugs.push(RedBugEntry {
            id: "wiring::scan_error".to_string(),
            group: "rules_core_wiring".to_string(),
            pillar: "pillar1_wiring".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: Some("TON14/L2Solo#288".to_string()),
            rule_id: None,
            message: "Failed scanning l2-c4-rules-core runtime wiring".to_string(),
            evidence: Some(err.clone()),
        });
    }
    for u in &unwired_rules_core.unwired {
        let note = if u.called_internally {
            format!(" (called internally in {})", u.crate_name)
        } else {
            " (unreferenced outside tests)".to_string()
        };
        let ref_suffix = if u.referenced_by.is_empty() {
            String::new()
        } else {
            format!("; oracle refs: {}", u.referenced_by.join(", "))
        };
        let severity = if !u.referenced_by.is_empty() {
            "high"
        } else if u.called_internally {
            "low"
        } else {
            "medium"
        };
        red_bugs.push(RedBugEntry {
            id: format!("wiring::{}::{}", u.crate_name, u.name),
            group: "rules_core_wiring".to_string(),
            pillar: "pillar1_wiring".to_string(),
            severity: severity.to_string(),
            status: "unwired".to_string(),
            issue_ref: None,
            rule_id: None,
            message: format!(
                "`{}` ({}) at {}:{} is not transitively reachable from non-test Layer-1 crates/l2-server/src/{note}{ref_suffix}",
                u.name, u.crate_name, u.file, u.line
            ),
            evidence: Some(format!("{}:{}{ref_suffix}", u.file, u.line)),
        });
    }

    // Pillar 1 Lean (c4-spec, c4-refinement, 8 Aeneas cores) + Pillar 2 Kani + Pillar 4 TLA+:
    // in --strict, SKIPPED/UNAVAILABLE == FAILURE!
    if pillar1.lean.status != "PASS" {
        red_bugs.push(RedBugEntry {
            id: format!("formal::{}", pillar1.lean.name),
            group: "formal_lean".to_string(),
            pillar: "pillar1_lean".to_string(),
            severity: "high".to_string(),
            status: pillar1.lean.status.to_ascii_lowercase(),
            issue_ref: None,
            rule_id: None,
            message: format!(
                "Strict mode requires Lean `{}` PASS, got {}",
                pillar1.lean.name, pillar1.lean.status
            ),
            evidence: Some(pillar1.lean.reason.clone()),
        });
    }
    if pillar1.refinement.status != "PASS" {
        red_bugs.push(RedBugEntry {
            id: format!("formal::{}", pillar1.refinement.name),
            group: "formal_lean".to_string(),
            pillar: "pillar1_lean_refinement".to_string(),
            severity: "high".to_string(),
            status: pillar1.refinement.status.to_ascii_lowercase(),
            issue_ref: None,
            rule_id: None,
            message: format!(
                "Strict mode requires Lean `{}` PASS, got {}",
                pillar1.refinement.name, pillar1.refinement.status
            ),
            evidence: Some(pillar1.refinement.reason.clone()),
        });
    }
    if pillar1.aeneas.is_empty() {
        red_bugs.push(RedBugEntry {
            id: "formal::aeneas_empty".to_string(),
            group: "formal_lean".to_string(),
            pillar: "pillar1_aeneas".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: "Strict mode requires all 8 promoted Aeneas core proof results".to_string(),
            evidence: None,
        });
    } else {
        for key in AENEAS_PROMOTED_KEYS {
            let expected = format!("lean-aeneas-{key}");
            if !pillar1.aeneas.iter().any(|c| c.name == expected) {
                red_bugs.push(RedBugEntry {
                    id: format!("formal::{expected}_missing"),
                    group: "formal_lean".to_string(),
                    pillar: "pillar1_aeneas".to_string(),
                    severity: "high".to_string(),
                    status: "fail".to_string(),
                    issue_ref: None,
                    rule_id: None,
                    message: format!("Strict mode missing required Aeneas core check `{expected}`"),
                    evidence: None,
                });
            }
        }
        for item in &pillar1.aeneas {
            if item.status != "PASS" {
                red_bugs.push(RedBugEntry {
                    id: format!("formal::{}", item.name),
                    group: "formal_lean".to_string(),
                    pillar: "pillar1_aeneas".to_string(),
                    severity: "high".to_string(),
                    status: item.status.to_ascii_lowercase(),
                    issue_ref: None,
                    rule_id: None,
                    message: format!(
                        "Strict mode requires Aeneas `{}` PASS, got {}",
                        item.name, item.status
                    ),
                    evidence: Some(item.reason.clone()),
                });
            }
        }
    }
    if formal.kani.is_empty() {
        red_bugs.push(RedBugEntry {
            id: "formal::kani_empty".to_string(),
            group: "formal_kani".to_string(),
            pillar: "pillar2_kani".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: "Strict mode requires at least one Kani check result".to_string(),
            evidence: None,
        });
    }
    for item in &formal.kani {
        if item.status != "PASS" {
            red_bugs.push(RedBugEntry {
                id: format!("formal::{}", item.name),
                group: "formal_kani".to_string(),
                pillar: "pillar2_kani".to_string(),
                severity: "high".to_string(),
                status: item.status.to_ascii_lowercase(),
                issue_ref: None,
                rule_id: None,
                message: format!(
                    "Strict mode requires Kani `{}` PASS, got {}",
                    item.name, item.status
                ),
                evidence: Some(item.reason.clone()),
            });
        }
    }
    if formal.tla.is_empty() {
        red_bugs.push(RedBugEntry {
            id: "formal::tla_empty".to_string(),
            group: "formal_tla".to_string(),
            pillar: "pillar4_tla".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: "Strict mode requires at least one TLA+ check result".to_string(),
            evidence: None,
        });
    }
    for item in &formal.tla {
        if item.status != "PASS" {
            red_bugs.push(RedBugEntry {
                id: format!("formal::{}", item.name),
                group: "formal_tla".to_string(),
                pillar: "pillar4_tla".to_string(),
                severity: "high".to_string(),
                status: item.status.to_ascii_lowercase(),
                issue_ref: None,
                rule_id: None,
                message: format!(
                    "Strict mode requires TLA+ `{}` PASS, got {}",
                    item.name, item.status
                ),
                evidence: Some(item.reason.clone()),
            });
        }
    }
    if formal.status != "PASS"
        && formal.kani.iter().all(|c| c.status == "PASS")
        && formal.tla.iter().all(|c| c.status == "PASS")
        && !formal.kani.is_empty()
        && !formal.tla.is_empty()
    {
        red_bugs.push(RedBugEntry {
            id: "formal::aggregate_not_pass".to_string(),
            group: "formal_aggregate".to_string(),
            pillar: "pillar2_kani".to_string(),
            severity: "high".to_string(),
            status: formal.status.to_ascii_lowercase(),
            issue_ref: None,
            rule_id: None,
            message: format!("Strict mode requires formal.status PASS, got {}", formal.status),
            evidence: None,
        });
    }

    // Pillar 3: Registry validation
    if !registry_validation.ok {
        red_bugs.push(RedBugEntry {
            id: "pillar3::registry_validation".to_string(),
            group: "registry".to_string(),
            pillar: "pillar3_registry".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: "Base C4 subsystem registry validation failed".to_string(),
            evidence: Some(registry_validation.errors.join("; ")),
        });
    }

    // Pillar 3: Live TCP & catalog oracle modules
    match oracles {
        None => {
            red_bugs.push(RedBugEntry {
                id: "pillar3::oracles_skipped".to_string(),
                group: "live_oracles".to_string(),
                pillar: "pillar3_oracles".to_string(),
                severity: "high".to_string(),
                status: "skipped/unavailable".to_string(),
                issue_ref: None,
                rule_id: None,
                message: "Live TCP oracle modules did not execute".to_string(),
                evidence: None,
            });
        }
        Some(suite) => {
            if suite.modules.is_empty() {
                red_bugs.push(RedBugEntry {
                    id: "pillar3::oracles_empty".to_string(),
                    group: "live_oracles".to_string(),
                    pillar: "pillar3_oracles".to_string(),
                    severity: "high".to_string(),
                    status: "fail".to_string(),
                    issue_ref: None,
                    rule_id: None,
                    message: "Strict mode requires non-empty live oracle module results".to_string(),
                    evidence: None,
                });
            }
            let mut saw_non_pass = false;
            for m in &suite.modules {
                for chk in &m.checks {
                    if chk.status == OracleStatus::Pass {
                        continue;
                    }
                    saw_non_pass = true;
                    let severity = "high";
                    red_bugs.push(RedBugEntry {
                        id: chk.id.clone(),
                        group: chk.group.clone(),
                        pillar: "pillar3_oracles".to_string(),
                        severity: severity.to_string(),
                        status: chk.status.as_str().to_string(),
                        issue_ref: chk.issue_ref.clone(),
                        rule_id: chk.rule_id.clone(),
                        message: chk.message.clone(),
                        evidence: chk.evidence.clone(),
                    });
                }
            }
            if !suite.ok && !saw_non_pass && !suite.modules.is_empty() {
                red_bugs.push(RedBugEntry {
                    id: "pillar3::oracles_ok_false".to_string(),
                    group: "live_oracles".to_string(),
                    pillar: "pillar3_oracles".to_string(),
                    severity: "high".to_string(),
                    status: "fail".to_string(),
                    issue_ref: None,
                    rule_id: None,
                    message: "Live oracle suite reported ok=false without a failing check entry".to_string(),
                    evidence: None,
                });
            }
        }
    }

    // Pillar 3: Strict `/observer/api/perf` check
    red_bugs.extend(check_strict_perf_budget(live_perf));

    red_bugs.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.id.cmp(&b.id)));

    if red_bugs.is_empty() {
        ("PASS", 0, red_bugs)
    } else {
        ("FAIL", 1, red_bugs)
    }
}

/// Runs the complete `--strict` Layer 1 judge without short-circuiting.
///
/// Always builds `l2-server --no-default-features --locked` directly from the workspace
/// so Pillar 0 genuinely proves `0/13` bot crates in the tested binary.
///
/// When both formal and live oracle suites are enabled with `jobs > 1`, overlaps the
/// CPU-bound formal suite (bounded to `<= 4` permits) with the I/O-bound live TCP oracle
/// suite, then runs `live_perf` exclusively after both finish so tick latency is always
/// measured on an uncontended host.
pub fn run_strict(
    repo_root: &Path,
    data_dir_override: Option<&Path>,
    timeout_ms: u64,
    jobs: usize,
    skip_formal: bool,
    skip_live: bool,
) -> StrictReport {
    let build = run_build_and_tree(repo_root, true);
    let data_dir = data_dir_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| repo_root.join("data"));
    let bin_path = Path::new(&build.binary_path);
    let can_run_live = !skip_live && build.build_ok && build.status == "PASS" && bin_path.is_file();
    let (formal_jobs, live_jobs) = if can_run_live && !skip_formal && jobs > 1 {
        let fj = (jobs / 2).clamp(1, DEFAULT_FORMAL_JOBS);
        let lj = (jobs - fj).max(1);
        (fj, lj)
    } else if jobs <= 1 {
        (1, 1)
    } else {
        (jobs.clamp(2, DEFAULT_FORMAL_JOBS), jobs)
    };

    let mut formal_panic_reason: Option<String> = None;
    let (
        pillar1,
        rule_coverage,
        unwired_rules_core,
        completeness_map,
        formal,
        subsystems,
        registry_validation,
        oracles,
    ) = if can_run_live && !skip_formal && jobs > 1 {
        let cfg = OracleConfig {
            repo_root: repo_root.to_path_buf(),
            binary_path: bin_path.to_path_buf(),
            data_dir: data_dir.clone(),
            timeout: Duration::from_millis(timeout_ms),
            check_filter: None,
            progress: false,
            server_slots: ServerSlotGate::new(live_jobs),
            external_endpoints: None,
        };
        let (formal_join, oracle_suite) = std::thread::scope(|s| {
            let h_formal = s.spawn(|| {
                let pillar1 = run_pillar1(repo_root, skip_formal);
                let rule_coverage = check_rule_coverage_with_root(&pillar1.conformance, repo_root);
                let unwired_rules_core = scan_unwired_rules_core(repo_root);
                let completeness_map = build_completeness_map_summary(repo_root);
                let formal = run_formal_checks_with_jobs(repo_root, skip_formal, formal_jobs);
                let subsystems = base_c4_subsystems();
                let registry_validation = validate_subsystem_registry(&subsystems, repo_root);
                (
                    pillar1,
                    rule_coverage,
                    unwired_rules_core,
                    completeness_map,
                    formal,
                    subsystems,
                    registry_validation,
                )
            });
            let oracle_suite = run_all_oracles(&cfg);
            (h_formal.join(), oracle_suite)
        });
        match formal_join {
            Ok((
                pillar1,
                rule_coverage,
                unwired_rules_core,
                completeness_map,
                formal,
                subsystems,
                registry_validation,
            )) => (
                pillar1,
                rule_coverage,
                unwired_rules_core,
                completeness_map,
                formal,
                subsystems,
                registry_validation,
                Some(oracle_suite),
            ),
            Err(payload) => {
                let msg = payload
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                    .unwrap_or("non-string panic payload");
                let reason = format!("strict formal verification track panicked: {msg}");
                formal_panic_reason = Some(reason.clone());
                let fail_check = |name: &str| crate::checker::FormalCheckResult {
                    name: name.to_string(),
                    status: "FAIL".to_string(),
                    reason: reason.clone(),
                    summary: None,
                    exit_code: None,
                };
                let pillar1 = Pillar1Result {
                    status: "FAIL".to_string(),
                    conformance: crate::checker::ConformanceReportResult {
                        ok: false,
                        errors: vec![reason.clone()],
                        ..Default::default()
                    },
                    lean: fail_check("c4-spec"),
                    refinement: fail_check("c4-refinement"),
                    aeneas: Vec::new(),
                };
                let rule_coverage = RuleCoverageAuditResult {
                    ok: false,
                    total_non_pass: 0,
                    covered: 0,
                    uncovered_rules: Vec::new(),
                    duplicate_matrix_entries: Vec::new(),
                    stale_matrix_entries: Vec::new(),
                    promoted_matrix_entries: Vec::new(),
                    failed_matrix_entries: Vec::new(),
                    missing_lean_targets: Vec::new(),
                    by_pillar: std::collections::BTreeMap::new(),
                };
                let unwired_rules_core = UnwiredRulesScanResult {
                    ok: false,
                    total_pub_fns: 0,
                    wired_count: 0,
                    oracle_refs_checked: 0,
                    oracle_refs_wired: 0,
                    unwired: Vec::new(),
                    verification_note: reason.clone(),
                    error: Some(reason.clone()),
                };
                let completeness_map = CompletenessMapSummary {
                    total_contracts: 0,
                    verified_e2e_green: 0,
                    oracle_ready_red: 0,
                    stub_bypassable: 0,
                    smoke_only: 0,
                    blind: 0,
                    harness_infra_checks: 0,
                    mapped_oracle_checks: 0,
                    e2e_readiness_pct: 0.0,
                    c4_parity_complete: false,
                    remaining_js_scripts_count: 0,
                    remaining_js_scripts: Vec::new(),
                    js_scan_error: Some(reason.clone()),
                    domains: Vec::new(),
                };
                let formal = FormalChecksResult {
                    status: "FAIL".to_string(),
                    runner_configured: false,
                    discovered: crate::checker::FormalDiscovered::default(),
                    kani: Vec::new(),
                    tla: Vec::new(),
                };
                let registry_validation = RegistryValidation {
                    ok: false,
                    errors: vec![reason],
                    counts: crate::registry::RegistryCounts::default(),
                };
                (
                    pillar1,
                    rule_coverage,
                    unwired_rules_core,
                    completeness_map,
                    formal,
                    Vec::new(),
                    registry_validation,
                    Some(oracle_suite),
                )
            }
        }
    } else {
        let pillar1 = run_pillar1(repo_root, skip_formal);
        let rule_coverage = check_rule_coverage_with_root(&pillar1.conformance, repo_root);
        let unwired_rules_core = scan_unwired_rules_core(repo_root);
        let completeness_map = build_completeness_map_summary(repo_root);
        let formal = run_formal_checks_with_jobs(repo_root, skip_formal, formal_jobs);
        let subsystems = base_c4_subsystems();
        let registry_validation = validate_subsystem_registry(&subsystems, repo_root);
        let oracles = if can_run_live {
            let cfg = OracleConfig {
                repo_root: repo_root.to_path_buf(),
                binary_path: bin_path.to_path_buf(),
                data_dir: data_dir.clone(),
                timeout: Duration::from_millis(timeout_ms),
                check_filter: None,
                progress: false,
                server_slots: ServerSlotGate::new(live_jobs),
                external_endpoints: None,
            };
            Some(run_all_oracles(&cfg))
        } else {
            None
        };
        (
            pillar1,
            rule_coverage,
            unwired_rules_core,
            completeness_map,
            formal,
            subsystems,
            registry_validation,
            oracles,
        )
    };

    // Always measure live tick latency after all formal/oracle threads have joined so CPU load
    // from parallel verification cannot skew the 25ms p95 tick budget check.
    let live_perf = if !can_run_live {
        let reason = if skip_live {
            "Skipped via --skip-live"
        } else if !build.build_ok || build.status != "PASS" {
            "Skipped because --no-default-features build or bot-crate exclusion failed (refusing stale binary)"
        } else {
            "Skipped because built base-game binary was missing on disk"
        };
        LivePerfResult {
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason: Some(reason.to_string()),
            errors: Vec::new(),
            metrics: None,
            observe_ms: None,
        }
    } else {
        let perf_env = oracle_env();
        run_isolated_perf_probe_with_options(
            repo_root,
            bin_path,
            Some(&data_dir),
            3500,
            &perf_env,
        )
    };

    let (mut overall_status, mut exit_code, mut red_bugs) = evaluate_strict_outcome(
        &build,
        &pillar1,
        &rule_coverage,
        &unwired_rules_core,
        &formal,
        oracles.as_ref(),
        &live_perf,
        &registry_validation,
    );
    if let Some(reason) = formal_panic_reason {
        red_bugs.push(RedBugEntry {
            id: "formal::thread_panic".to_string(),
            group: "formal_aggregate".to_string(),
            pillar: "pillar1_formal".to_string(),
            severity: "high".to_string(),
            status: "fail".to_string(),
            issue_ref: None,
            rule_id: None,
            message: reason,
            evidence: None,
        });
        red_bugs.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.id.cmp(&b.id)));
        overall_status = "FAIL";
        exit_code = 1;
    }

    StrictReport {
        schema_version: 1,
        generated_at: iso_timestamp_now(),
        strict: true,
        overall_status: overall_status.to_string(),
        exit_code,
        options: StrictOptions {
            skip_formal,
            skip_live,
            binary_override: None,
            binary_provenance: "built-from-workspace".to_string(),
            timeout_ms,
        },
        build,
        pillar1,
        rule_coverage,
        unwired_rules_core,
        formal,
        oracles,
        live_perf,
        registry_validation,
        subsystems,
        completeness_map,
        red_bugs,
    }
}

/// Formats a concise human-readable `--strict` summary and red-bug inventory.
pub fn format_strict_human_report(report: &StrictReport) -> String {
    let mut lines = vec![
        "Layer 1 — Base C4 STRICT Verification Report (0 bots)".to_string(),
        "======================================================".to_string(),
        format!(
            "Overall: {} (exit={}, redBugs={})",
            report.overall_status,
            report.exit_code,
            report.red_bugs.len()
        ),
        String::new(),
        format!(
            "Pillar 0 (Build & Deps): {} (0/{} bot crates, binary={})",
            report.build.status,
            BOT_CRATES.len(),
            report.options.binary_provenance,
        ),
        format!(
            "Pillar 1 (Conformance):  {} ({} pass / {} fail / {} unsupported / {} not-executed)",
            if report.pillar1.conformance.ok { "PASS" } else { "FAIL" },
            report.pillar1.conformance.pass,
            report.pillar1.conformance.fail,
            report.pillar1.conformance.unsupported_count,
            report.pillar1.conformance.not_executed_count,
        ),
        format!(
            "Pillar 1 (Rule Matrix):  {} ({}/{} covered, {} uncovered)",
            if report.rule_coverage.ok { "PASS" } else { "FAIL" },
            report.rule_coverage.covered,
            report.rule_coverage.total_non_pass,
            report.rule_coverage.uncovered_rules.len(),
        ),
        format!(
            "Pillar 1 (Rules Wiring): {} (rules-core {}/{}, oracle-refs {}/{}, {} unwired)",
            if report.unwired_rules_core.ok { "PASS" } else { "FAIL" },
            report.unwired_rules_core.wired_count,
            report.unwired_rules_core.total_pub_fns,
            report.unwired_rules_core.oracle_refs_wired,
            report.unwired_rules_core.oracle_refs_checked,
            report.unwired_rules_core.unwired.len(),
        ),
        format!(
            "  note: {}",
            report.unwired_rules_core.verification_note
        ),
        format!(
            "C4 Completeness Map:     c4ParityComplete={}, e2eReadiness={:.1}% ({}/{} green; red={}, stub={}, smoke={}, blind={}, jsDebt={})",
            report.completeness_map.c4_parity_complete,
            report.completeness_map.e2e_readiness_pct,
            report.completeness_map.verified_e2e_green,
            report.completeness_map.total_contracts,
            report.completeness_map.oracle_ready_red,
            report.completeness_map.stub_bypassable,
            report.completeness_map.smoke_only,
            report.completeness_map.blind,
            report.completeness_map.remaining_js_scripts_count,
        ),
        format!(
            "Pillar 1 (Lean c4-spec): {}",
            report.pillar1.lean.status
        ),
        format!(
            "Pillar 1 (Lean c4-ref):  {}",
            report.pillar1.refinement.status
        ),
        format!(
            "Pillar 1 (Lean Aeneas):  {} ({}/{} pass)",
            summarize_formal_group(&report.pillar1.aeneas),
            report.pillar1.aeneas.iter().filter(|c| c.status == "PASS").count(),
            report.pillar1.aeneas.len()
        ),
        format!(
            "Pillar 2 (Kani):         {}",
            summarize_formal_group(&report.formal.kani)
        ),
        format!(
            "Pillar 4 (TLA+):         {}",
            summarize_formal_group(&report.formal.tla)
        ),
    ];

    if let Some(oracles) = &report.oracles {
        lines.push(format!(
            "Pillar 3 (Live Oracles): {} ({} pass / {} fail, {} ms)",
            if oracles.ok { "PASS" } else { "FAIL" },
            oracles.pass_count,
            oracles.fail_count,
            oracles.total_elapsed_ms
        ));
    } else {
        lines.push("Pillar 3 (Live Oracles): SKIPPED/UNAVAILABLE".to_string());
    }

    if let Some(m) = &report.live_perf.metrics {
        lines.push(format!(
            "Pillar 3 (Live Perf):    {} (bots={:?}, botsEnabled={:?}, ticks={:?}, p95={}ms, budget<={:.1}ms)",
            report.live_perf.status,
            m.bots_count,
            m.bots_enabled,
            m.tick_count,
            fmt_ms(m.p95_ms),
            STRICT_MAX_P95_MS
        ));
    } else {
        lines.push(format!("Pillar 3 (Live Perf):    {}", report.live_perf.status));
    }

    if !report.red_bugs.is_empty() {
        lines.push(String::new());
        lines.push(format!("Red Bugs / Gaps ({}):", report.red_bugs.len()));
        for bug in &report.red_bugs {
            let refs = match (&bug.issue_ref, &bug.rule_id) {
                (Some(i), Some(r)) => format!(" [{i}, {r}]"),
                (Some(i), None) => format!(" [{i}]"),
                (None, Some(r)) => format!(" [{r}]"),
                (None, None) => String::new(),
            };
            lines.push(format!(
                "  - [{}|{}|{}] {}{}: {}",
                bug.severity, bug.status, bug.group, bug.id, refs, bug.message
            ));
        }
    }

    let mut out = lines.join("\n");
    out.push('\n');
    out
}
