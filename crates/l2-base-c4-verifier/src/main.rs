#![forbid(unsafe_code)]

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use std::time::Duration;

use l2_base_c4_verifier::c4_checks::catalog_dump::run_catalog_dump;
use l2_base_c4_verifier::c4_checks::crosscutting_catalog::run_crosscutting_catalog;
use l2_base_c4_verifier::c4_checks::d2_reconciliation::run_d2_reconciliation;
use l2_base_c4_verifier::c4_checks::depth_matrix::run_depth_matrix;
use l2_base_c4_verifier::c4_checks::economy_no_arbitrage::{
    run_economy_no_arbitrage, run_economy_selftest,
};
use l2_base_c4_verifier::c4_checks::eval_formulas::eval_formulas_json;
use l2_base_c4_verifier::c4_checks::item_inventory::{run_item_inventory_integrity, AuditMode};
use l2_base_c4_verifier::c4_checks::reference_status::{
    run_reference_status_check, run_reference_status_selftest,
};
use l2_base_c4_verifier::c4_checks::runtime_target_matrix::{
    run_check as run_rtm_check, run_dump_counts as run_rtm_dump_counts,
    run_write as run_rtm_write,
};
use l2_base_c4_verifier::c4_checks::runtime_target_selftest::run_runtime_target_selftest;
use l2_base_c4_verifier::c4_checks::true_c4_audit::{
    format_true_c4_audit_human, run_true_c4_audit,
};
use l2_base_c4_verifier::c4_map::{
    build_completeness_map_report, build_completeness_map_summary, format_completeness_map_human,
    validate_c4_map,
};
use l2_base_c4_verifier::checker::{
    run_build_and_tree, run_formal_checks_with_jobs, run_pillar1, DEFAULT_FORMAL_JOBS,
};
use l2_base_c4_verifier::ci_guard::{run_clippy_diff, run_domain_static_lint};
use l2_base_c4_verifier::cli::{help_text, parse_args};
use l2_base_c4_verifier::oracles::{
    matching_checks_in_module, run_oracle_module, OracleConfig, OracleStatus, ServerSlotGate,
};
use l2_base_c4_verifier::perf::{run_isolated_perf_probe, LivePerfResult};
use l2_base_c4_verifier::registry::{base_c4_subsystems, validate_subsystem_registry};
use l2_base_c4_verifier::repo_checks::{
    analyze_pull_request, check_ci_workflows, check_syntax, check_tables,
    format_issue_token_report, load_issue_token_inputs, run_issue_token_selftest,
};
use l2_base_c4_verifier::report::{
    format_human_report, iso_timestamp_now, FullReport, Pillar3, Pillars, ReportOptions,
};
use l2_base_c4_verifier::selftest::run_selftest;
use l2_base_c4_verifier::smokes::{run_smokes, SmokeConfig};
use l2_base_c4_verifier::strict::{format_strict_human_report, run_strict};

const DEFAULT_OBSERVE_MS: u64 = 3500;

fn is_repo_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file()
        && dir
            .join("verification")
            .join("c4")
            .join("conformance")
            .join("conformance-report.json")
            .is_file()
}

fn resolve_repo_root(cwd: &Path) -> PathBuf {
    for ancestor in cwd.ancestors() {
        if is_repo_root(ancestor) {
            return ancestor.to_path_buf();
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors() {
            if is_repo_root(ancestor) {
                return ancestor.to_path_buf();
            }
        }
    }
    let manifest_parent = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent);
    if let Some(root) = manifest_parent {
        if is_repo_root(root) {
            return root.to_path_buf();
        }
    }
    cwd.to_path_buf()
}

fn write_json_file(path: &Path, json: &str) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
    }
    fs::write(path, format!("{json}\n"))
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

fn main() -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = match parse_args(&args, &cwd) {
        Ok(o) => o,
        Err(err) => {
            eprintln!("Error: {err}");
            return ExitCode::from(2);
        }
    };

    if opts.help {
        print!("{}", help_text());
        return ExitCode::SUCCESS;
    }

    let repo_root = resolve_repo_root(&cwd);

    if opts.eval_formulas {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let data_dir = opts.data_dir.unwrap_or_else(|| root.join("data"));
        let raw_input = if let Some(in_path) = &opts.input_file {
            match fs::read_to_string(in_path) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("FAIL: --eval-formulas failed to read {}: {err}", in_path.display());
                    return ExitCode::from(2);
                }
            }
        } else {
            let mut buf = String::new();
            if let Err(err) = std::io::stdin().read_to_string(&mut buf) {
                eprintln!("FAIL: --eval-formulas failed to read stdin: {err}");
                return ExitCode::from(2);
            }
            buf
        };
        let resp = match eval_formulas_json(&raw_input, &data_dir) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("FAIL: --eval-formulas: {err}");
                return ExitCode::from(2);
            }
        };
        let serialized = match serde_json::to_string_pretty(&resp) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --eval-formulas output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        println!("{serialized}");
        return ExitCode::SUCCESS;
    }

    if let Some(out_path) = &opts.dump_catalog {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let data_dir = opts.data_dir.unwrap_or_else(|| root.join("data"));
        let res = match run_catalog_dump(&root, &data_dir, out_path) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("FAIL: --dump-catalog: {err}");
                return ExitCode::FAILURE;
            }
        };
        if opts.json {
            match serde_json::to_string_pretty(&res) {
                Ok(s) => println!("{s}"),
                Err(err) => {
                    eprintln!("Failed to serialize --dump-catalog summary: {err}");
                    return ExitCode::FAILURE;
                }
            }
        } else {
            let c = &res.counts;
            println!(
                "OK: dumped C4 catalog to {} ({} bytes: {} items, {} skills [{} active / {} passive / {} switch / {} npc], {} NPCs, {} shops, {} multisell lists, {} recipes, {} registered / {} disabled quests, {} teleports, {} C->S + {} S->C opcodes)",
                res.out_path,
                res.bytes_written,
                c.items,
                c.skills_total,
                c.skills_active,
                c.skills_passive,
                c.skills_switch,
                c.skills_npc,
                c.npcs,
                c.shops,
                c.multisell_lists,
                c.recipes,
                c.registered_quests,
                c.disabled_quests,
                c.teleports,
                c.opcodes_c2s,
                c.opcodes_s2c,
            );
        }
        return ExitCode::SUCCESS;
    }

    if opts.c4_depth_matrix {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let res = run_depth_matrix(&root, opts.write_output);
        for d in &res.drift {
            eprintln!("{d}");
        }
        if !res.errors.is_empty() {
            eprintln!("FAIL: {} depth matrix error(s):", res.errors.len());
            for e in &res.errors {
                eprintln!("  - {e}");
            }
        }
        if res.ok {
            println!("{}", res.summary);
            return ExitCode::SUCCESS;
        }
        return ExitCode::FAILURE;
    }

    if opts.c4_economy_no_arbitrage {
        if opts.selftest {
            match run_economy_selftest() {
                Ok(n) => {
                    println!("SELFTEST OK: check_economy_no_arbitrage ({n} checks: 0%/15% tax, null fallback, partial & fractional recipes, clean control)");
                    return ExitCode::SUCCESS;
                }
                Err(e) => {
                    eprintln!("SELFTEST FAILED: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let emit = opts.json || opts.emit_baseline;
        let res = run_economy_no_arbitrage(&root, emit);
        if let Some(err) = &res.error {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
        if emit {
            println!("{}", res.snapshot_json);
        } else {
            println!("{}", res.summary);
        }
        return ExitCode::SUCCESS;
    }

    if opts.c4_item_integrity {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let mode = if opts.emit_baseline {
            AuditMode::EmitBaseline
        } else if opts.json {
            AuditMode::Json
        } else {
            AuditMode::Check
        };
        let res = run_item_inventory_integrity(&root, mode);
        if mode != AuditMode::Check && res.exit_code == 0 {
            println!("{}", res.output_json);
        } else {
            for line in &res.lines {
                println!("{line}");
            }
            for e in &res.errors {
                eprintln!("{e}");
            }
        }
        return ExitCode::from(res.exit_code);
    }

    if opts.c4_d2_reconciliation {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let mode = if opts.emit_baseline {
            AuditMode::EmitBaseline
        } else if opts.json {
            AuditMode::Json
        } else {
            AuditMode::Check
        };
        let res = run_d2_reconciliation(&root, mode);
        if mode != AuditMode::Check && res.exit_code == 0 {
            println!("{}", res.output_json);
        } else if res.exit_code == 0 {
            println!("{}", res.summary);
        } else {
            for e in &res.errors {
                eprintln!("{e}");
            }
        }
        return ExitCode::from(res.exit_code);
    }

    if opts.c4_crosscutting_catalog {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let res = run_crosscutting_catalog(&root, opts.write_output);
        if res.ok {
            println!("{}", res.summary);
            return ExitCode::SUCCESS;
        }
        for e in &res.errors {
            eprintln!("FAIL: {e}");
        }
        return ExitCode::FAILURE;
    }

    if opts.c4_reference_status {
        if opts.selftest {
            match run_reference_status_selftest() {
                Ok(n) => {
                    println!("SELFTEST PASSED: {n} cases");
                    return ExitCode::SUCCESS;
                }
                Err(e) => {
                    eprintln!("SELFTEST FAILED: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let res = run_reference_status_check(&root);
        for note in &res.notes {
            println!("info: {note}");
        }
        if res.ok {
            println!("OK: reference status current (Goal v14 Lean-complete + Goal v15 one-pass clean-core runtime; DEC final; model-corrections final; lean-completeness-matrix 316 classified; handoff 10 RTO / 273 ids; readyForGoalV15 true; blocking consistent/pass; crosswalk/runtime-lag consistent)");
            return ExitCode::SUCCESS;
        }
        eprintln!(
            "FAIL: reference status/stale-reference guard found {} issue(s):",
            res.errors.len()
        );
        for e in &res.errors {
            eprintln!("  - {e}");
        }
        return ExitCode::FAILURE;
    }

    if opts.c4_runtime_target_matrix {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        if opts.selftest {
            match run_runtime_target_selftest(&root) {
                Ok(n) => {
                    println!("SELFTEST PASSED: {n} cases");
                    return ExitCode::SUCCESS;
                }
                Err(e) => {
                    eprintln!("SELFTEST FAILED: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        if opts.dump_counts {
            let res = run_rtm_dump_counts(&root);
            if res.ok {
                println!("{}", res.output_json);
                return ExitCode::SUCCESS;
            }
            for e in &res.errors {
                eprintln!("  - {e}");
            }
            return ExitCode::FAILURE;
        }
        let res = if opts.write_output {
            run_rtm_write(&root)
        } else {
            run_rtm_check(&root)
        };
        for note in &res.notes {
            println!("info: {note}");
        }
        if res.ok {
            if opts.write_output {
                println!("OK: runtime target matrix written: 316 rules / 8 domains / A1-A11 / reference-perfect / all zero fields 0 / readyForRuntime / readyForGoalV14 + readyForGoalV15");
            } else {
                println!("OK: runtime target matrix fresh and drift-guarded (316 rules, 8 domains, A1-A11, reference-perfect, all zero fields 0, formalAudit, runtimeEquivalenceObligations, runtimeOnly, readyForRuntime, readyForGoalV14 + readyForGoalV15, leanCompleteness, 10 RTO groups / 273 rule ids, lead-decided sign-off; forbidden-token scan clean)");
            }
            return ExitCode::SUCCESS;
        }
        eprintln!(
            "FAIL: runtime target matrix ({} issue(s)):",
            res.errors.len()
        );
        for e in &res.errors {
            eprintln!("  - {e}");
        }
        return ExitCode::FAILURE;
    }

    if opts.c4_true_audit {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let data_dir = opts.data_dir.unwrap_or_else(|| root.join("data"));
        let report = match run_true_c4_audit(&root, &data_dir) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("FAIL: --c4-true-audit error: {err}");
                return ExitCode::FAILURE;
            }
        };
        let serialized = match serde_json::to_string_pretty(&report) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --c4-true-audit output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else {
            print!("{}", format_true_c4_audit_human(&report));
        }
        if opts.c4_check && !report.ok {
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }

    if opts.check_tables {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let strict = opts.tables_strict || std::env::var("CI").as_deref() == Ok("true");
        let report = check_tables(&root, strict);
        let serialized = match serde_json::to_string_pretty(&report) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --check-tables output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else {
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
            for e in &report.errors {
                eprintln!("error: {e}");
            }
            if report.ok {
                let n = report.fresh.len();
                let suffix = if n == 1 { "" } else { "s" };
                let warn_part = if report.warnings.is_empty() {
                    String::new()
                } else {
                    let wn = report.warnings.len();
                    let ws = if wn == 1 { "" } else { "s" };
                    format!(", {wn} warning{ws}")
                };
                println!("Bot tables check passed: {n} valid table{suffix}{warn_part}");
            }
        }
        return if report.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.f64_parity_probe {
        let report = l2_base_c4_verifier::f64_parity_probe::run_probe();
        print!("{}", l2_base_c4_verifier::f64_parity_probe::format_probe_report(&report));
        return ExitCode::SUCCESS;
    }

    if opts.check_syntax {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let report = check_syntax(&root);
        let serialized = match serde_json::to_string_pretty(&report) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --check-syntax output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else if report.ok {
            println!("Syntax check passed for {} JavaScript files", report.checked_files);
        } else if let Some(err) = &report.error {
            eprintln!("error: {err}");
        }
        return if report.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.check_ci_workflows {
        let root = opts.root_dir.unwrap_or_else(|| repo_root.clone());
        let report = check_ci_workflows(&root);
        let serialized = match serde_json::to_string_pretty(&report) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --check-ci-workflows output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else {
            for info in &report.infos {
                println!("info: {info}");
            }
            if report.ok {
                println!(
                    "OK: CI workflow consistency lint passed ({} workflows, {} composites, single-source pins verified)",
                    report.workflow_count, report.composite_count
                );
            } else {
                eprintln!(
                    "FAIL: CI workflow consistency lint found {} issue(s):",
                    report.errors.len()
                );
                for err in &report.errors {
                    eprintln!("  - {err}");
                }
            }
        }
        return if report.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.check_pr_issue_tokens {
        if opts.selftest {
            match run_issue_token_selftest() {
                Ok(n) => {
                    println!("SELFTEST PASSED: {n} issue-token cases");
                    return ExitCode::SUCCESS;
                }
                Err(err) => {
                    eprintln!("SELFTEST FAILED:\n{err}");
                    return ExitCode::FAILURE;
                }
            }
        }
        let inputs = match load_issue_token_inputs(
            opts.event_file.as_deref(),
            opts.body_file.as_deref(),
            opts.body_text.as_deref(),
            opts.commits_file.as_deref(),
            opts.title_text.as_deref(),
            opts.fork_repo.as_deref(),
        ) {
            Ok(i) => i,
            Err(err) => {
                eprintln!("ERROR: cannot load PR inputs: {err}");
                return ExitCode::from(2);
            }
        };
        let report = analyze_pull_request(&inputs);
        let serialized = match serde_json::to_string_pretty(&report) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --check-pr-issue-tokens output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else if !opts.quiet {
            println!("{}", format_issue_token_report(&report));
        }
        return if report.errors.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.selftest {
        let res = match run_selftest(&repo_root) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("FAIL: l2-base-c4-verifier selftest: {err}");
                return ExitCode::FAILURE;
            }
        };
        let serialized = match serde_json::to_string_pretty(&res) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize selftest output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if opts.json {
            println!("{serialized}");
        } else {
            println!(
                "PASS: l2-base-c4-verifier selftest ({}/{} checks passed)",
                res.passed, res.passed
            );
        }
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }

    if opts.map {
        if let Err(err) = validate_c4_map(Some(&repo_root)) {
            eprintln!("FAIL: l2-base-c4-verifier --map validation failed: {err}");
            return ExitCode::FAILURE;
        }
        let map_report = build_completeness_map_report(&repo_root, opts.domain);
        let serialized = match serde_json::to_string_pretty(&map_report) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --map output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else {
            print!("{}", format_completeness_map_human(&map_report));
        }
        return if map_report.summary.js_scan_error.is_none() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.ci_guard {
        let res = match run_domain_static_lint(&repo_root) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("FAIL: l2-base-c4-verifier --ci-guard: {err}");
                return ExitCode::FAILURE;
            }
        };
        let serialized = match serde_json::to_string_pretty(&res) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --ci-guard output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else if res.ok {
            println!(
                "PASS: L2Solo domain static guard ({} files scanned, 0 violations)",
                res.scanned_files
            );
        } else {
            eprintln!(
                "FAIL: L2Solo domain static guard ({} violation(s) across {} files):",
                res.violations.len(),
                res.scanned_files
            );
            for v in &res.violations {
                eprintln!("  - {}:{} [{}] {} ({})", v.file, v.line, v.rule, v.message, v.snippet);
            }
        }
        return if res.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.clippy_diff {
        let res = match run_clippy_diff(&repo_root, &opts.base_ref) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("FAIL: l2-base-c4-verifier --clippy-diff: {err}");
                return ExitCode::FAILURE;
            }
        };
        let serialized = match serde_json::to_string_pretty(&res) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize --clippy-diff output: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else {
            for w in &res.advisory_warnings {
                eprintln!("  WARN: {w}");
            }
            if res.ok {
                println!(
                    "PASS: diff-scoped Clippy guard ({} crate(s) checked against {}, 0 hard issues, {} advisory warning(s))",
                    res.checked_crates.len(),
                    res.base_ref,
                    res.advisory_warnings.len()
                );
            } else {
                eprintln!(
                    "FAIL: diff-scoped Clippy guard ({} hard issue(s), {} advisory warning(s) across {} crate(s)):",
                    res.hard_findings.len(),
                    res.advisory_warnings.len(),
                    res.checked_crates.len()
                );
                for h in &res.hard_findings {
                    eprintln!("  FAIL: {h}");
                }
            }
        }
        return if res.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.ci_smoke {
        let external_endpoints = match opts.external_endpoints() {
            Ok(ep) => ep,
            Err(err) => {
                eprintln!("Error: {err}");
                return ExitCode::from(2);
            }
        };
        let binary_path = match (opts.binary, &external_endpoints) {
            (Some(b), _) => b,
            (None, Some(ep)) => PathBuf::from(format!(
                "external://{}/{}",
                ep.auth_addr_string(),
                ep.game_addr_string()
            )),
            (None, None) => {
                eprintln!("Error: --ci-smoke requires --binary <path>");
                return ExitCode::from(2);
            }
        };
        let smoke_cfg = SmokeConfig {
            repo_root: repo_root.clone(),
            binary_path,
            data_dir: opts.data_dir,
            timeout: Duration::from_millis(opts.timeout_ms),
            external_endpoints,
        };
        let report = run_smokes(&smoke_cfg, opts.suite, opts.json);
        let serialized = match serde_json::to_string_pretty(&report) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize smoke report: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        }
        return if report.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if let Some(module) = opts.module {
        if let Some(needle) = opts.check_filter.as_deref() {
            let matched = matching_checks_in_module(module, needle);
            if matched.is_empty() {
                eprintln!(
                    "FAIL: --check '{needle}' matched 0 checks in module '{}'",
                    module.as_str()
                );
                return ExitCode::from(2);
            }
        }
        let external_endpoints = match opts.external_endpoints() {
            Ok(ep) => ep,
            Err(err) => {
                eprintln!("Error: {err}");
                return ExitCode::from(2);
            }
        };
        let binary_path = if let Some(explicit_bin) = opts.binary {
            explicit_bin
        } else if let Some(ep) = &external_endpoints {
            PathBuf::from(format!(
                "external://{}/{}",
                ep.auth_addr_string(),
                ep.game_addr_string()
            ))
        } else {
            let build = run_build_and_tree(&repo_root, true);
            if build.status != "PASS" {
                eprintln!(
                    "FAIL: base-game build or bot-crate exclusion check failed before --module {}: {}",
                    module.as_str(),
                    build.error.as_deref().unwrap_or("unknown build error")
                );
                return ExitCode::FAILURE;
            }
            PathBuf::from(build.binary_path)
        };
        let data_dir = opts.data_dir.unwrap_or_else(|| repo_root.join("data"));
        let effective_jobs = if external_endpoints.is_some() {
            1
        } else {
            opts.jobs
        };
        let config = OracleConfig {
            repo_root,
            binary_path,
            data_dir,
            timeout: Duration::from_millis(opts.timeout_ms),
            check_filter: opts.check_filter,
            progress: !opts.json,
            server_slots: ServerSlotGate::new(effective_jobs),
            external_endpoints,
        };
        let result = run_oracle_module(module, &config);
        let serialized = match serde_json::to_string_pretty(&result) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize module report: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        let module_ok = result.fail_count == 0 && !result.checks.is_empty();
        if opts.json {
            println!("{serialized}");
        } else {
            println!(
                "Diagnostic Oracle Module `{}`: {} ({} pass / {} fail, {} ms)",
                result.module,
                if module_ok { "PASS" } else { "FAIL" },
                result.pass_count,
                result.fail_count,
                result.elapsed_ms
            );
            if result.checks.is_empty() {
                eprintln!(
                    "  - FAIL [{}] no checks executed for module '{}'",
                    result.module, result.module
                );
            }
            for c in result
                .checks
                .iter()
                .filter(|c| c.status == OracleStatus::Fail)
            {
                let suffix = c
                    .evidence
                    .as_deref()
                    .map(|e| format!(" | evidence: {e}"))
                    .unwrap_or_default();
                println!("  - FAIL [{}] {}: {}{}", c.group, c.id, c.message, suffix);
            }
        }
        return if module_ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.strict {
        let report = run_strict(
            &repo_root,
            opts.data_dir.as_deref(),
            opts.timeout_ms,
            opts.jobs,
            opts.skip_formal,
            opts.skip_live,
        );
        let serialized = match serde_json::to_string_pretty(&report) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Failed to serialize strict report: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(out_path) = &opts.out {
            if let Err(err) = write_json_file(out_path, &serialized) {
                eprintln!("Error: {err}");
                return ExitCode::FAILURE;
            }
        }
        if opts.json {
            println!("{serialized}");
        } else {
            print!("{}", format_strict_human_report(&report));
        }
        return if report.exit_code == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    let build = run_build_and_tree(&repo_root, !opts.skip_live);
    let pillar1 = run_pillar1(&repo_root, opts.skip_formal);
    let formal = run_formal_checks_with_jobs(
        &repo_root,
        opts.skip_formal,
        opts.jobs.clamp(1, DEFAULT_FORMAL_JOBS),
    );
    let subsystems = base_c4_subsystems();
    let registry_validation = validate_subsystem_registry(&subsystems, &repo_root);
    let completeness_map = build_completeness_map_summary(&repo_root);

    let live_perf = if opts.skip_live {
        LivePerfResult {
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason: Some("Skipped via --skip-live".to_string()),
            errors: Vec::new(),
            metrics: None,
            observe_ms: None,
        }
    } else if build.status != "PASS" {
        let reason = if !build.build_ok {
            "Skipped because --no-default-features build failed"
        } else {
            "Skipped because bot-crate exclusion check failed"
        };
        LivePerfResult {
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason: Some(reason.to_string()),
            errors: Vec::new(),
            metrics: None,
            observe_ms: None,
        }
    } else {
        run_isolated_perf_probe(&repo_root, Path::new(&build.binary_path), DEFAULT_OBSERVE_MS)
    };

    let has_fail = build.status == "FAIL"
        || pillar1.status == "FAIL"
        || formal.status == "FAIL"
        || !registry_validation.ok
        || live_perf.status == "FAIL";

    let report = FullReport {
        schema_version: 1,
        generated_at: iso_timestamp_now(),
        overall_status: if has_fail { "FAIL" } else { "PASS" }.to_string(),
        options: ReportOptions {
            skip_live: opts.skip_live,
            skip_formal: opts.skip_formal,
        },
        pillars: Pillars {
            build,
            pillar1,
            formal,
            pillar3: Pillar3 {
                registry_validation,
                subsystems,
                live_perf,
            },
        },
        completeness_map,
    };

    let serialized = match serde_json::to_string_pretty(&report) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to serialize report: {err}");
            return ExitCode::FAILURE;
        }
    };

    if let Some(out_path) = &opts.out {
        if let Err(err) = write_json_file(out_path, &serialized) {
            eprintln!("Error: {err}");
            return ExitCode::FAILURE;
        }
    }

    if opts.json {
        println!("{serialized}");
    } else {
        print!("{}", format_human_report(&report));
    }

    if has_fail {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
