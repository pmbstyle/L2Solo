#![forbid(unsafe_code)]
//! C4 conformance bridge orchestrator.
//! Port of `verification/c4/conformance/run-conformance.mjs` to native Rust.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::json_util::{cmp_js_str, format_js_json, read_ordered_json, rel_display, OVal};

const CONFORMANCE_REL: &str = "verification/c4/conformance";
const EXISTING_TEST_TARGETS: &[&str] = &[
    "c4_parity_vectors",
    "c4_reference_vectors",
    "c4_death_oracle_vectors",
    "c4_damage_modifier_oracle_vectors",
    "c4_world_oracle_vectors",
    "c4_conformance_server_pure",
];

fn local_shared_target_dir(repo_root: &Path) -> Option<PathBuf> {
    let parts: Vec<String> = repo_root
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if let Some(wt) = parts.iter().position(|p| p == ".worktrees") {
        let mut p = repo_root.to_path_buf();
        for _ in wt..parts.len() {
            p.pop();
        }
        let shared = p.join("server").join("target");
        if shared.exists() {
            return Some(shared);
        }
    }
    let local = repo_root.join("target");
    if local.exists() {
        Some(local)
    } else {
        None
    }
}

fn resolve_target_dir(repo_root: &Path, explicit: Option<&str>) -> Option<PathBuf> {
    if let Some(dir) = explicit {
        return Some(repo_root.join(dir));
    }
    if let Some(env_dir) = std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(env_dir));
    }
    local_shared_target_dir(repo_root)
}

fn tail_lines(text: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = text.trim_end().split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

struct ParsedTest {
    name: String,
    status: String,
}

struct ParsedBinary {
    binary: String,
    target: String,
    tests: Vec<ParsedTest>,
    pass: u64,
    fail: u64,
    ignored: u64,
}

struct TestBlock {
    declared: usize,
    tests: Vec<ParsedTest>,
    summary: Option<(u64, u64, u64, u64, u64)>,
}

fn parse_summary_line(line: &str) -> Option<(u64, u64, u64, u64, u64)> {
    let rest = line
        .strip_prefix("test result: ok. ")
        .or_else(|| line.strip_prefix("test result: FAILED. "))?;
    let mut nums = [0u64; 5];
    let labels = [
        " passed; ",
        " failed; ",
        " ignored; ",
        " measured; ",
        " filtered out",
    ];
    let mut cur = rest;
    for (idx, label) in labels.iter().enumerate() {
        let pos = cur.find(label)?;
        nums[idx] = cur[..pos].parse::<u64>().ok()?;
        cur = &cur[pos + label.len()..];
    }
    Some((nums[0], nums[1], nums[2], nums[3], nums[4]))
}

fn parse_running_header(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix("Running ")?;
    let rest = rest.strip_prefix("unittests ").unwrap_or(rest);
    let end = rest.find(|c: char| c.is_ascii_whitespace())?;
    let token = &rest[..end];
    let after = rest[end..].trim_start();
    if after.starts_with('(') {
        Some(token.to_string())
    } else {
        None
    }
}

fn parse_cargo_test_output(repo_root: &Path, stdout: &str, stderr: &str) -> Result<Vec<ParsedBinary>, String> {
    let mut headers = Vec::new();
    for line in stderr.split('\n') {
        if let Some(h) = parse_running_header(line.trim_end_matches('\r')) {
            headers.push(h);
        }
    }

    let mut blocks: Vec<TestBlock> = Vec::new();
    let mut in_failures = false;
    for raw_line in stdout.split('\n') {
        let line = raw_line.trim_end_matches('\r');
        if in_failures {
            if let Some(summary) = parse_summary_line(line) {
                if let Some(cur) = blocks.last_mut() {
                    cur.summary = Some(summary);
                }
                in_failures = false;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("running ") {
            if let Some(num_str) = rest
                .strip_suffix(" tests")
                .or_else(|| rest.strip_suffix(" test"))
            {
                if let Ok(declared) = num_str.parse::<usize>() {
                    blocks.push(TestBlock {
                        declared,
                        tests: Vec::new(),
                        summary: None,
                    });
                    continue;
                }
            }
        }
        if line == "failures:" {
            in_failures = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("test ") {
            if let Some(name) = rest.strip_suffix(" ... ok") {
                if let Some(cur) = blocks.last_mut() {
                    cur.tests.push(ParsedTest {
                        name: name.to_string(),
                        status: "ok".to_string(),
                    });
                }
                continue;
            }
            if let Some(name) = rest.strip_suffix(" ... FAILED") {
                if let Some(cur) = blocks.last_mut() {
                    cur.tests.push(ParsedTest {
                        name: name.to_string(),
                        status: "failed".to_string(),
                    });
                }
                continue;
            }
            if let Some(name) = rest.strip_suffix(" ... ignored") {
                if let Some(cur) = blocks.last_mut() {
                    cur.tests.push(ParsedTest {
                        name: name.to_string(),
                        status: "ignored".to_string(),
                    });
                }
                continue;
            }
        }
        if let Some(summary) = parse_summary_line(line) {
            if let Some(cur) = blocks.last_mut() {
                cur.summary = Some(summary);
            }
        }
    }

    if headers.is_empty() && blocks.is_empty() {
        return Err("no cargo test output parsed (compile error or tests did not run)".to_string());
    }
    if headers.len() != blocks.len() {
        return Err(format!(
            "cannot align {} cargo test binary header(s) with {} test output block(s)",
            headers.len(),
            blocks.len()
        ));
    }

    let mut binaries = Vec::new();
    for (raw_target, mut block) in headers.into_iter().zip(blocks.into_iter()) {
        let target_path = Path::new(&raw_target);
        let target = if target_path.is_absolute() {
            rel_display(repo_root, target_path)
        } else {
            raw_target.replace('\\', "/")
        };
        let Some((sp, sf, si, _, _)) = block.summary else {
            return Err(format!(
                "test binary {target} produced no test result summary (crashed or aborted?)"
            ));
        };
        if block.tests.len() != block.declared {
            return Err(format!(
                "test binary {target} declared {} test(s) but {} were parsed",
                block.declared,
                block.tests.len()
            ));
        }
        block.tests.sort_by(|a, b| cmp_js_str(&a.name, &b.name));
        let pass = block.tests.iter().filter(|t| t.status == "ok").count() as u64;
        let fail = block.tests.iter().filter(|t| t.status == "failed").count() as u64;
        let ignored = block.tests.iter().filter(|t| t.status == "ignored").count() as u64;
        if sp != pass || sf != fail || si != ignored {
            return Err(format!(
                "test binary {target} parsed counts disagree with cargo summary: parsed {pass}/{fail}/{ignored}, summary {sp}/{sf}/{si}"
            ));
        }
        let binary = Path::new(&target)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&target)
            .strip_suffix(".rs")
            .unwrap_or(&target)
            .to_string();
        binaries.push(ParsedBinary {
            binary,
            target,
            tests: block.tests,
            pass,
            fail,
            ignored,
        });
    }
    binaries.sort_by(|a, b| cmp_js_str(&a.binary, &b.binary));
    Ok(binaries)
}

fn validate_existing_test_results(doc: &OVal) -> Result<(), String> {
    if doc.as_obj().is_none() {
        return Err("existing-test-results.json is not a JSON object".to_string());
    }
    if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        return Err("existing-test-results.json schemaVersion must be 1".to_string());
    }
    if doc.get("binaries").and_then(OVal::as_arr).is_none() {
        return Err("existing-test-results.json missing binaries[]".to_string());
    }
    if doc.get("totals").and_then(OVal::as_obj).is_none() {
        return Err("existing-test-results.json missing totals".to_string());
    }
    Ok(())
}

fn validate_adapter_results(doc: &OVal) -> Result<(), String> {
    if doc.as_obj().is_none() {
        return Err("adapter-results.json is not a JSON object".to_string());
    }
    if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        return Err("adapter-results.json schemaVersion must be 1".to_string());
    }
    if doc.get("totals").and_then(OVal::as_obj).is_none() {
        return Err("adapter-results.json missing totals".to_string());
    }
    if doc.get("rules").and_then(OVal::as_arr).is_none() {
        return Err("adapter-results.json missing rules[]".to_string());
    }
    if doc.get("failures").and_then(OVal::as_arr).is_none() {
        return Err("adapter-results.json missing failures[]".to_string());
    }
    if doc.get("unsupported").and_then(OVal::as_arr).is_none() {
        return Err("adapter-results.json missing unsupported[]".to_string());
    }
    Ok(())
}

fn run_existing_tests(repo_root: &Path, target_dir: Option<&Path>) -> Result<(OVal, u64, u64, u64, u64), String> {
    let cargo = std::env::var_os("CARGO")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "cargo".into());
    let mut args = vec!["test", "--locked", "-p", "l2-server"];
    for target in EXISTING_TEST_TARGETS {
        args.push("--test");
        args.push(target);
    }
    println!("$ {} {}", cargo.to_string_lossy(), args.join(" "));
    let mut cmd = Command::new(&cargo);
    cmd.args(&args).current_dir(repo_root);
    if let Some(dir) = target_dir {
        cmd.env("CARGO_TARGET_DIR", dir);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("failed to run {}: {e}", cargo.to_string_lossy()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let exit_code = output.status.code().unwrap_or(2);
    let binaries = parse_cargo_test_output(repo_root, &stdout, &stderr)?;
    let total_bins = binaries.len() as u64;
    let mut total_tests = 0u64;
    let mut total_pass = 0u64;
    let mut total_fail = 0u64;
    let mut total_ignored = 0u64;
    for b in &binaries {
        total_tests += b.tests.len() as u64;
        total_pass += b.pass;
        total_fail += b.fail;
        total_ignored += b.ignored;
    }
    let expected: Vec<String> = EXISTING_TEST_TARGETS
        .iter()
        .map(|t| format!("tests/{t}.rs"))
        .collect();
    let ran: BTreeSet<&str> = binaries.iter().map(|b| b.target.as_str()).collect();
    if output.status.success() {
        let missing: Vec<&str> = expected
            .iter()
            .map(String::as_str)
            .filter(|t| !ran.contains(*t))
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "cargo test exited 0 but expected test binaries did not run: {}",
                missing.join(", ")
            ));
        }
    } else if total_fail == 0 {
        return Err(format!(
            "cargo test exited with status {exit_code} but no failed test was parsed:\n{}",
            tail_lines(&stderr, 25)
        ));
    }

    let mut command_vec = vec!["cargo", "test", "--locked", "-p", "l2-server"];
    for target in EXISTING_TEST_TARGETS {
        command_vec.push("--test");
        command_vec.push(target);
    }

    let bins_oval = OVal::Arr(
        binaries
            .into_iter()
            .map(|b| {
                OVal::obj_from(vec![
                    ("binary", OVal::str(b.binary)),
                    ("target", OVal::str(b.target)),
                    (
                        "tests",
                        OVal::Arr(
                            b.tests
                                .into_iter()
                                .map(|t| {
                                    OVal::obj_from(vec![
                                        ("name", OVal::str(t.name)),
                                        ("status", OVal::str(t.status)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                    ("pass", OVal::UInt(b.pass)),
                    ("fail", OVal::UInt(b.fail)),
                    ("ignored", OVal::UInt(b.ignored)),
                ])
            })
            .collect(),
    );

    let doc = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("tool", OVal::str("crates/l2-c4-conformance (run)")),
        ("description", OVal::str("Existing C4 Rust conformance test results (blocking group)")),
        ("command", OVal::Arr(command_vec.into_iter().map(OVal::str).collect())),
        ("targets", OVal::Arr(expected.into_iter().map(OVal::str).collect())),
        ("binaries", bins_oval),
        (
            "totals",
            OVal::obj_from(vec![
                ("binaries", OVal::UInt(total_bins)),
                ("tests", OVal::UInt(total_tests)),
                ("pass", OVal::UInt(total_pass)),
                ("fail", OVal::UInt(total_fail)),
                ("ignored", OVal::UInt(total_ignored)),
            ]),
        ),
        ("cargoExitCode", OVal::Int(i64::from(exit_code))),
    ]);

    Ok((doc, total_bins, total_tests, total_pass, total_fail))
}

pub fn cli(repo_root: &Path, args: &[String]) -> u8 {
    let mut check = false;
    let mut blocking = false;
    let mut write = false;
    let mut advisory = false;
    let mut skip_tests = false;
    let mut skip_adapters = false;
    let mut target_dir: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--check" => check = true,
            "--blocking" => blocking = true,
            "--write" => write = true,
            "--advisory" => advisory = true,
            "--skip-tests" => skip_tests = true,
            "--skip-adapters" => skip_adapters = true,
            "--target-dir" => {
                let Some(v) = args.get(i + 1).filter(|s| !s.starts_with("--")) else {
                    eprintln!("ERROR: --target-dir needs a directory path");
                    return 2;
                };
                target_dir = Some(v.clone());
                i += 1;
            }
            "--help" | "-h" => {
                println!("Usage: l2-c4-conformance run [mode] [options]");
                println!();
                println!("Modes: --advisory (default), --write, --check, --blocking");
                println!("Options: --skip-tests, --skip-adapters, --target-dir <dir>, --help");
                println!("Exit codes: 0 ok/advisory, 1 check drift or blocking violation, 2 infrastructure/parse error.");
                return 0;
            }
            other => {
                eprintln!("ERROR: unknown argument: {other}");
                return 2;
            }
        }
        i += 1;
    }

    if check && (write || advisory) {
        eprintln!("ERROR: --check cannot be combined with --write/--advisory");
        return 2;
    }
    if advisory && blocking {
        eprintln!("ERROR: --advisory and --blocking are mutually exclusive");
        return 2;
    }

    let here = repo_root.join(CONFORMANCE_REL);
    let p_existing = here.join("existing-test-results.json");
    let p_adapter = here.join("adapter-results.json");
    let p_blocking = here.join("blocking-rules.json");
    let p_mapping = here.join("mapping.json");
    let p_report_json = here.join("conformance-report.json");
    let p_report_md = here.join("conformance-report.md");
    let oracle_vectors = repo_root.join("verification/c4/oracle-vectors");
    if !oracle_vectors.exists() {
        eprintln!("ERROR: missing oracle vectors directory verification/c4/oracle-vectors");
        return 2;
    }

    let mode = if check {
        "check"
    } else if blocking {
        "blocking"
    } else if write {
        "write"
    } else {
        "advisory"
    };
    println!(
        "c4-conformance: mode={mode}{}{}",
        if skip_tests { " skip-tests" } else { "" },
        if skip_adapters { " skip-adapters" } else { "" }
    );

    if check {
        for file in [&p_mapping, &p_adapter, &p_existing, &p_report_json, &p_report_md] {
            if !file.exists() {
                eprintln!(
                    "ERROR: missing {}; run `cargo run -q --locked -p l2-c4-conformance -- run --write` first",
                    rel_display(repo_root, file)
                );
                return 2;
            }
        }
        let map_rc = crate::mapping::run(repo_root, false, None);
        if map_rc != 0 {
            eprintln!("FAIL: mapping drift check failed");
            return if map_rc == 2 { 2 } else { 1 };
        }
        let rep_rc = crate::report::run_default(repo_root, false);
        if rep_rc != 0 {
            eprintln!("FAIL: report drift check failed");
            return if rep_rc == 2 { 2 } else { 1 };
        }
        if !blocking {
            let wire_rc = crate::runtime_wiring::cli(repo_root, &["--check".to_string()]);
            if wire_rc != 0 {
                eprintln!("FAIL: runtime wiring check failed");
                return if wire_rc == 2 { 2 } else { 1 };
            }
        }
    } else {
        let resolved_target = resolve_target_dir(repo_root, target_dir.as_deref());
        if let Some(ref td) = resolved_target {
            println!("cargo target dir: {}", td.display());
        }
        if skip_tests {
            if !p_existing.exists() {
                eprintln!("ERROR: --skip-tests requires existing {CONFORMANCE_REL}/existing-test-results.json");
                return 2;
            }
            if let Err(e) = read_ordered_json(&p_existing).and_then(|(_, d)| validate_existing_test_results(&d)) {
                eprintln!("ERROR: {e}");
                return 2;
            }
            println!("existing tests: reused {CONFORMANCE_REL}/existing-test-results.json");
        } else {
            match run_existing_tests(repo_root, resolved_target.as_deref()) {
                Ok((doc, bins, tests, pass, fail)) => {
                    if let Err(e) = fs::write(&p_existing, format!("{}\n", format_js_json(&doc))) {
                        eprintln!("ERROR: write existing-test-results.json: {e}");
                        return 2;
                    }
                    println!("wrote {CONFORMANCE_REL}/existing-test-results.json: {bins} binaries, {tests} tests, {pass} pass, {fail} fail");
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 2;
                }
            }
        }
        if skip_adapters {
            if !p_adapter.exists() {
                eprintln!("ERROR: --skip-adapters requires existing {CONFORMANCE_REL}/adapter-results.json");
                return 2;
            }
            if let Err(e) = read_ordered_json(&p_adapter).and_then(|(_, d)| validate_adapter_results(&d)) {
                eprintln!("ERROR: {e}");
                return 2;
            }
            println!("adapters: reused {CONFORMANCE_REL}/adapter-results.json");
        } else {
            match crate::run_adapters_to_file(&oracle_vectors, &p_adapter, None, false) {
                Ok(summary) => {
                    println!(
                        "wrote {CONFORMANCE_REL}/adapter-results.json: {} rules, {} vectors, {} executed, {} pass, {} fail, {} unsupported",
                        summary.rules, summary.vectors, summary.executed, summary.pass, summary.fail, summary.unsupported
                    );
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return 2;
                }
            }
        }
        let map_rc = crate::mapping::run(repo_root, true, None);
        if map_rc != 0 {
            eprintln!("ERROR: mapping --write failed with status {map_rc}");
            return 2;
        }
        let rep_rc = crate::report::run_default(repo_root, true);
        if rep_rc != 0 {
            eprintln!("ERROR: report --write failed with status {rep_rc}");
            return 2;
        }
    }

    if blocking {
        if !p_blocking.exists() {
            eprintln!("ERROR: --blocking requires {CONFORMANCE_REL}/blocking-rules.json");
            return 2;
        }
        let (_, report) = match read_ordered_json(&p_report_json) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("ERROR: {e}");
                return 2;
            }
        };
        let Some(blocking_sec) = report.get("blocking").filter(|v| v.as_obj().is_some()) else {
            eprintln!("ERROR: conformance-report.json has no blocking section; regenerate with `l2-c4-conformance report --write`");
            return 2;
        };
        let violations = blocking_sec.get("violations").and_then(OVal::as_arr).unwrap_or(&[]);
        let configured = blocking_sec.get("rules").and_then(OVal::as_arr).map_or(0, <[OVal]>::len);
        let tests_ok = blocking_sec.get("existingTestsPass").and_then(OVal::as_bool) == Some(true);
        let tests_label = if tests_ok { "pass" } else { "FAIL" };
        println!("blocking group: {configured} rule(s); existing C4 tests {tests_label}");
        if blocking_sec.get("status").and_then(OVal::as_str) != Some("pass") || !violations.is_empty() {
            eprintln!("BLOCKING: FAIL");
            for v in violations {
                if let Some(s) = v.as_str() {
                    eprintln!("  - {s}");
                } else {
                    let who = v
                        .get("ruleId")
                        .or_else(|| v.get("scope"))
                        .and_then(OVal::as_str)
                        .unwrap_or("blocking");
                    let reasons = v
                        .get("reasons")
                        .and_then(OVal::as_arr)
                        .map(|arr| {
                            arr.iter()
                                .map(OVal::js_to_string)
                                .collect::<Vec<_>>()
                                .join("; ")
                        })
                        .unwrap_or_else(|| crate::json_util::format_js_json_compact(v));
                    eprintln!("  - {who}: {reasons}");
                }
            }
            return 1;
        }
        let self_rc = crate::runtime_wiring::cli(repo_root, &["--selftest".to_string()]);
        if self_rc != 0 {
            eprintln!("BLOCKING: FAIL (runtime wiring selftest failed)");
            return if self_rc == 2 { 2 } else { 1 };
        }
        let wire_rc = crate::runtime_wiring::cli(repo_root, &["--check".to_string()]);
        if wire_rc != 0 {
            eprintln!("BLOCKING: FAIL (runtime wiring check failed)");
            return if wire_rc == 2 { 2 } else { 1 };
        }
        println!("BLOCKING: PASS");
    }

    if check {
        println!("CHECK: OK (mapping and conformance report are in sync)");
    } else if !blocking {
        println!("ADVISORY: artifacts written; vector mismatches and unsupported vectors do not fail this mode");
    }
    0
}
