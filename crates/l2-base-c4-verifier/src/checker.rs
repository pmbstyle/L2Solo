//! Pillar 0 (build & bot-crate exclusion), Pillar 1 (conformance & Lean), and external formal checks.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

const DEFAULT_CMD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Kani runs 45 CBMC harnesses and 28 `game_requests` mutations (~35m sequential, ~10m parallel).
const KANI_CMD_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// Default bounded concurrency budget for independent external formal checks (Kani + TLA+).
pub const DEFAULT_FORMAL_JOBS: usize = 4;

/// All 8 promoted Aeneas/Lean verified cores checked by `verification/check-proofs.sh`.
pub const AENEAS_PROMOTED_KEYS: [&str; 8] = [
    "progression",
    "c4-rules",
    "economy",
    "combat",
    "stat",
    "geodata",
    "planner",
    "wish",
];

/// All 13 Layer 2 bot crates that must never appear in Base C4 or verifier dependency trees.
pub const BOT_CRATES: [&str; 13] = [
    "l2-bot-ai-core",
    "l2-bot-ai-planning-core",
    "l2-bot-economy-core",
    "l2-bot-ops-core",
    "l2-bot-party-core",
    "l2-bot-policy-core",
    "l2-bot-population-core",
    "l2-bot-travel-core",
    "l2-cold-resolver-core",
    "l2-population-state-core",
    "l2-spot-eval-core",
    "l2-wish-core",
    "l2-wish-verified",
];

/// Result of checking a `cargo tree` output for bot-crate leaks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BotCrateCheck {
    pub ok: bool,
    pub leaked_crates: Vec<String>,
    pub checked_crates: Vec<String>,
    pub error: Option<String>,
}

/// Build and dependency exclusion check result (Pillar 0).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildCheckResult {
    pub status: String,
    pub build_ok: bool,
    pub build_args: Vec<String>,
    pub build_duration_ms: u64,
    pub binary_path: String,
    pub bot_crate_check: BotCrateCheck,
    pub verifier_bot_crate_check: Option<BotCrateCheck>,
    pub error: Option<String>,
}

/// Runtime-wiring counts extracted from `summary.blocking.runtimeWiring`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeWiring {
    pub total: i64,
    pub runtime_wired: i64,
    pub core_only: i64,
    pub data_only: i64,
}

/// Strict validation result for `verification/c4/conformance/conformance-report.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConformanceReportResult {
    pub ok: bool,
    pub errors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    pub pass: i64,
    pub fail: i64,
    pub advisory_ok: bool,
    pub advisory_failures: i64,
    pub failed_rules: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passed_rules: Vec<String>,
    pub unsupported_count: i64,
    pub not_executed_count: i64,
    pub unsupported_rules: Vec<String>,
    pub not_executed_rules: Vec<String>,
    pub blocking_pass: bool,
    pub blocking_rules: i64,
    pub runtime_wiring: RuntimeWiring,
    pub union_coverage_pct: Option<f64>,
}

/// Captured outcome of an executed subprocess.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandOutcome {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Inputs to [`evaluate_formal_status`].
pub struct FormalStatusInput<'a> {
    pub name: &'a str,
    pub skill_dir_exists: bool,
    pub missing_skill_reason: &'a str,
    pub scripts_present: bool,
    pub skip_formal: bool,
    pub target_found: bool,
    pub target_reason: Option<&'a str>,
    pub run_result: Option<&'a CommandOutcome>,
}

impl<'a> FormalStatusInput<'a> {
    pub fn skipped(name: &'a str) -> Self {
        Self {
            name,
            skill_dir_exists: false,
            missing_skill_reason: "Set FORMAL_VERIFY_SKILL_DIR to run external Kani/TLA+ verification",
            scripts_present: false,
            skip_formal: true,
            target_found: true,
            target_reason: None,
            run_result: None,
        }
    }
}

/// Normalized status of an external formal verification check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormalCheckResult {
    pub name: String,
    pub status: String,
    pub reason: String,
    pub summary: Option<String>,
    pub exit_code: Option<i32>,
}

/// Pillar 1 aggregate result (conformance report + Lean `c4-spec`, `c4-refinement`, and Aeneas cores).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pillar1Result {
    pub status: String,
    pub conformance: ConformanceReportResult,
    pub lean: FormalCheckResult,
    pub refinement: FormalCheckResult,
    pub aeneas: Vec<FormalCheckResult>,
}

/// Discovered Kani/TLA+ target files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormalDiscovered {
    pub has_kani_harness: bool,
    pub kani_mutations: Vec<String>,
    pub tla_matrices: Vec<String>,
    pub tla_mutations: Vec<String>,
}

/// External formal verification aggregate result (Pillar 2 & Pillar 4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormalChecksResult {
    pub status: String,
    pub runner_configured: bool,
    pub discovered: FormalDiscovered,
    pub kani: Vec<FormalCheckResult>,
    pub tla: Vec<FormalCheckResult>,
}

/// Captures the current process environment as a `HashMap` (lossy for non-UTF-8 entries).
pub fn current_env_map() -> HashMap<String, String> {
    std::env::vars_os()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

fn resolve_against(cwd: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

/// Resolves `FORMAL_VERIFY_SKILL_DIR` (returns `None` when unset or blank).
pub fn resolve_formal_skill_dir_from(env: &HashMap<String, String>, cwd: &Path) -> Option<PathBuf> {
    let raw = env.get("FORMAL_VERIFY_SKILL_DIR")?.trim();
    if raw.is_empty() {
        None
    } else {
        Some(resolve_against(cwd, raw))
    }
}

/// Resolves `TMPDIR`, falling back to `std::env::temp_dir()`.
pub fn resolve_default_tmp_base_from(env: &HashMap<String, String>, cwd: &Path) -> PathBuf {
    if let Some(raw) = env.get("TMPDIR").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        resolve_against(cwd, raw)
    } else {
        std::env::temp_dir()
    }
}

fn resolve_tool_bin_from(env: &HashMap<String, String>, cwd: &Path, var: &str, default: &str) -> String {
    let raw = env.get(var).map(|s| s.trim()).unwrap_or("");
    if raw.is_empty() {
        return default.to_string();
    }
    if raw.contains('/') || raw.contains(std::path::MAIN_SEPARATOR) {
        resolve_against(cwd, raw).to_string_lossy().into_owned()
    } else {
        raw.to_string()
    }
}

/// Resolves `LAKE_BIN` (defaults to `"lake"`; resolves relative paths containing a separator).
pub fn resolve_lake_bin_from(env: &HashMap<String, String>, cwd: &Path) -> String {
    resolve_tool_bin_from(env, cwd, "LAKE_BIN", "lake")
}

/// Resolves `LEAN_BIN` (defaults to `"lean"`; resolves relative paths containing a separator).
pub fn resolve_lean_bin_from(env: &HashMap<String, String>, cwd: &Path) -> String {
    resolve_tool_bin_from(env, cwd, "LEAN_BIN", "lean")
}

/// Resolves the Aeneas Lean backend directory (`backends/lean`), matching
/// `verification/check-proofs.sh` precedence:
/// `AENEAS_LEAN_DIR` > `$AENEAS_TOOLCHAIN_DIR/backends/lean` >
/// `$HOME/.local/opt/aeneas-toolchain/aeneas/backends/lean`.
pub fn resolve_aeneas_lean_dir_from(env: &HashMap<String, String>, cwd: &Path) -> PathBuf {
    if let Some(raw) = env
        .get("AENEAS_LEAN_DIR")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return resolve_against(cwd, raw);
    }
    let toolchain_dir = if let Some(raw) = env
        .get("AENEAS_TOOLCHAIN_DIR")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        resolve_against(cwd, raw)
    } else {
        let home = env
            .get("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".local")
            .join("opt")
            .join("aeneas-toolchain")
            .join("aeneas")
    };
    toolchain_dir.join("backends").join("lean")
}

/// Resolves `LAKE_SHARED_PACKAGES_DIR` so `c4-refinement` and all 8 promoted
/// Aeneas cores share one `.lake/packages` tree (single ~7.3 GiB Mathlib4
/// checkout instead of 9 duplicates).
///
/// Explicit values are resolved against `cwd`; when unset or blank, defaults
/// to `<repo_root>/formal/c4-refinement/.lake/packages` (already gitignored
/// and populated by the preceding `c4-refinement` build).
pub fn resolve_lake_shared_packages_dir_from(
    env: &HashMap<String, String>,
    cwd: &Path,
    repo_root: &Path,
) -> PathBuf {
    if let Some(raw) = env
        .get("LAKE_SHARED_PACKAGES_DIR")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return resolve_against(cwd, raw);
    }
    repo_root
        .join("formal")
        .join("c4-refinement")
        .join(".lake")
        .join("packages")
}

/// Returns the working directory for Lean/Lake probing so `elan` shims pick up
/// the pinned `formal/c4-spec/lean-toolchain` even without a global default toolchain.
pub fn lean_probe_dir(repo_root: &Path) -> PathBuf {
    let spec_dir = repo_root.join("formal").join("c4-spec");
    if spec_dir.is_dir() {
        spec_dir
    } else {
        repo_root.to_path_buf()
    }
}

/// Probes `(has_lake, has_lean)` inside `probe_dir`, resolving `lean_bin` through
/// `lake env` so `LAKE_BIN=/path/to/toolchain/bin/lake` overrides work even when
/// `lean` is absent from the outer `PATH`/`~/.elan/bin`.
pub fn probe_lean_toolchain_in_dir(
    lake_bin: &str,
    lean_bin: &str,
    probe_dir: &Path,
    env: &HashMap<String, String>,
) -> (bool, bool) {
    let has_lake = command_exists_in_env_dir(lake_bin, &["--version"], Some(probe_dir), env);
    let has_lean = has_lake
        && command_exists_in_env_dir(
            lake_bin,
            &["env", lean_bin, "--version"],
            Some(probe_dir),
            env,
        );
    (has_lake, has_lean)
}

/// Inputs to [`evaluate_lean_prereqs`].
pub struct LeanPrereqInput<'a> {
    pub repo_root: &'a Path,
    pub name: &'a str,
    pub requires_aeneas: bool,
    pub lake_bin: &'a str,
    pub has_lake: bool,
    pub lean_bin: &'a str,
    pub has_lean: bool,
    pub aeneas_lean_dir: &'a Path,
}

/// Validates Lean/Aeneas prerequisites before invoking `verification/check-proofs.sh`.
/// Returns `Some(SKIPPED/UNAVAILABLE)` when a required binary, backend directory, or script is missing.
pub fn evaluate_lean_prereqs(input: &LeanPrereqInput<'_>) -> Option<FormalCheckResult> {
    if !input.has_lake {
        return Some(FormalCheckResult {
            name: input.name.to_string(),
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason: format!("{} not found on PATH or ~/.elan/bin", input.lake_bin),
            summary: None,
            exit_code: None,
        });
    }
    if !input.has_lean {
        return Some(FormalCheckResult {
            name: input.name.to_string(),
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason: format!(
                "{} not found via `{} env {} --version`",
                input.lean_bin, input.lake_bin, input.lean_bin
            ),
            summary: None,
            exit_code: None,
        });
    }
    if input.requires_aeneas && !input.aeneas_lean_dir.join("Aeneas").is_dir() {
        return Some(FormalCheckResult {
            name: input.name.to_string(),
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason: format!(
                "Aeneas Lean backend not found at {} (missing Aeneas/ directory)",
                input.aeneas_lean_dir.display()
            ),
            summary: None,
            exit_code: None,
        });
    }
    let script_path = input.repo_root.join("verification").join("check-proofs.sh");
    if !script_path.is_file() {
        return Some(FormalCheckResult {
            name: input.name.to_string(),
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason: "verification/check-proofs.sh not found".to_string(),
            summary: None,
            exit_code: None,
        });
    }
    None
}

/// Resolves Cargo target dir from `CARGO_BUILD_TARGET_DIR`, `CARGO_TARGET_DIR`, or `<repo>/target`.
pub fn resolve_cargo_target_dir_from(repo_root: &Path, env: &HashMap<String, String>) -> PathBuf {
    for key in ["CARGO_BUILD_TARGET_DIR", "CARGO_TARGET_DIR"] {
        if let Some(raw) = env.get(key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            return resolve_against(repo_root, raw);
        }
    }
    repo_root.join("target")
}

/// Augments `PATH` with `$HOME/.elan/bin` so Lean/Lake resolves cleanly even in minimal shells.
pub fn build_augmented_elan_path_from(env: &HashMap<String, String>) -> String {
    let home = env
        .get("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let elan_bin = home.join(".elan").join("bin");
    let elan_str = elan_bin.to_string_lossy();
    let sep = if cfg!(windows) { ";" } else { ":" };
    match env.get("PATH").filter(|p| !p.is_empty()) {
        Some(current) => format!("{elan_str}{sep}{current}"),
        None => elan_str.into_owned(),
    }
}

fn strip_parenthesized(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut depth = 0usize;
    for ch in line.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                if depth > 0 {
                    depth -= 1;
                } else {
                    out.push(ch);
                }
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn contains_token(haystack: &str, token: &str) -> bool {
    let h = haystack.as_bytes();
    let t = token.as_bytes();
    if t.is_empty() || t.len() > h.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(token) {
        let idx = start + rel;
        let end = idx + t.len();
        let before_ok = idx == 0 || !is_ident_char(h[idx - 1]);
        let after_ok = end == h.len() || !is_ident_char(h[end]);
        if before_ok && after_ok {
            return true;
        }
        start = idx + haystack[idx..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Checks `cargo tree` output for `root_crate` presence and ensures none of the 13 bot crates appear.
pub fn check_bot_crate_exclusion_for(tree_output: &str, root_crate: &str) -> BotCrateCheck {
    let checked_crates: Vec<String> = BOT_CRATES.iter().map(|s| (*s).to_string()).collect();
    let sanitized: String = tree_output
        .lines()
        .map(strip_parenthesized)
        .collect::<Vec<_>>()
        .join("\n");

    if !contains_token(&sanitized, root_crate) {
        return BotCrateCheck {
            ok: false,
            leaked_crates: Vec::new(),
            checked_crates,
            error: Some(format!("cargo tree output did not contain {root_crate}")),
        };
    }

    let leaked_crates: Vec<String> = BOT_CRATES
        .iter()
        .filter(|crate_name| contains_token(&sanitized, crate_name))
        .map(|s| (*s).to_string())
        .collect();

    let error = if leaked_crates.is_empty() {
        None
    } else {
        Some(format!("Bot crate(s) leaked: {}", leaked_crates.join(", ")))
    };

    BotCrateCheck {
        ok: leaked_crates.is_empty(),
        leaked_crates,
        checked_crates,
        error,
    }
}

/// Checks `cargo tree -p l2-server --no-default-features` output for bot-crate exclusion.
pub fn check_bot_crate_exclusion(tree_output: &str) -> BotCrateCheck {
    check_bot_crate_exclusion_for(tree_output, "l2-server")
}

fn as_strict_i64(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
}

fn as_finite_f64(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

/// Parses and strictly validates `verification/c4/conformance/conformance-report.json`.
pub fn parse_conformance_report(
    report: &Value,
    fail_on_advisory_failure: bool,
) -> ConformanceReportResult {
    let Some(obj) = report.as_object() else {
        return ConformanceReportResult {
            ok: false,
            errors: vec!["conformance report must be an object".to_string()],
            ..ConformanceReportResult::default()
        };
    };

    let summary_obj = obj.get("summary").and_then(Value::as_object);
    let summary_rules = summary_obj
        .and_then(|s| s.get("rules"))
        .and_then(Value::as_object);
    let Some(total) = summary_rules
        .and_then(|r| r.get("total"))
        .and_then(as_strict_i64)
    else {
        return ConformanceReportResult {
            ok: false,
            errors: vec!["conformance report missing summary.rules.total integer".to_string()],
            ..ConformanceReportResult::default()
        };
    };

    let Some(rules_arr) = obj.get("rules").and_then(Value::as_array) else {
        return ConformanceReportResult {
            ok: false,
            errors: vec!["conformance report missing rules array".to_string()],
            ..ConformanceReportResult::default()
        };
    };

    let mut errors = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut dup_ids = HashSet::new();
    let mut failed_rules = Vec::new();
    let mut passed_rules = Vec::new();
    let mut unsupported_rules = Vec::new();
    let mut not_executed_rules = Vec::new();
    let mut pass = 0i64;
    let mut fail = 0i64;
    let mut unsupported_count = 0i64;
    let mut not_executed_count = 0i64;

    for rule_val in rules_arr {
        let Some(rule) = rule_val.as_object() else {
            errors.push("rules array contains non-object entry".to_string());
            continue;
        };
        let id = rule
            .get("ruleId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                rule.get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            });
        let Some(id) = id else {
            errors.push("rule entry missing ruleId".to_string());
            continue;
        };
        if !seen_ids.insert(id.to_string()) {
            dup_ids.insert(id.to_string());
            continue;
        }
        match rule.get("status").and_then(Value::as_str) {
            Some("pass") => {
                pass += 1;
                passed_rules.push(id.to_string());
            }
            Some("fail") => {
                fail += 1;
                failed_rules.push(id.to_string());
            }
            Some("unsupported") => {
                unsupported_count += 1;
                unsupported_rules.push(id.to_string());
            }
            Some("not-executed") => {
                not_executed_count += 1;
                not_executed_rules.push(id.to_string());
            }
            other => {
                let status_str = other.unwrap_or("missing");
                errors.push(format!("unexpected rule status for {id}: {status_str}"));
            }
        }
    }

    if !dup_ids.is_empty() {
        let mut sorted_dups: Vec<String> = dup_ids.into_iter().collect();
        sorted_dups.sort();
        errors.push(format!("duplicate ruleId(s): {}", sorted_dups.join(", ")));
    }

    failed_rules.sort();
    passed_rules.sort();
    unsupported_rules.sort();
    not_executed_rules.sort();

    if total <= 0 {
        errors.push("summary.rules.total must be > 0".to_string());
    }
    if rules_arr.len() as i64 != total {
        errors.push(format!(
            "rules.length ({}) != summary.rules.total ({total})",
            rules_arr.len()
        ));
    }
    let counted_sum = pass + fail + unsupported_count + not_executed_count;
    if counted_sum != total {
        errors.push(format!("status sum ({counted_sum}) != total ({total})"));
    }

    match summary_rules
        .and_then(|r| r.get("byStatus"))
        .and_then(Value::as_object)
    {
        None => errors.push("conformance report missing summary.rules.byStatus object".to_string()),
        Some(by_status) => {
            for (key, actual) in [
                ("pass", pass),
                ("fail", fail),
                ("unsupported", unsupported_count),
                ("not-executed", not_executed_count),
            ] {
                match by_status.get(key).and_then(as_strict_i64) {
                    None => errors.push(format!(
                        "summary.rules.byStatus.{key} must be an integer"
                    )),
                    Some(expected) if expected != actual => errors.push(format!(
                        "summary.rules.byStatus.{key} ({expected}) != counted ({actual})"
                    )),
                    Some(_) => {}
                }
            }
        }
    }

    if fail_on_advisory_failure && fail > 0 {
        errors.push(format!("conformance report has {fail} failing rule(s)"));
    }

    let mut blocking_pass = false;
    let blocking_obj = summary_obj
        .and_then(|s| s.get("blocking"))
        .and_then(Value::as_object);
    match blocking_obj {
        None => errors.push("conformance report missing summary.blocking object".to_string()),
        Some(blocking) => {
            let mut blocking_errors = Vec::new();
            match blocking.get("configured").and_then(Value::as_bool) {
                Some(true) => {}
                other => blocking_errors.push(format!(
                    "summary.blocking.configured must be true, got {}",
                    other.map_or_else(
                        || blocking
                            .get("configured")
                            .map_or_else(|| "undefined".to_string(), ToString::to_string),
                        |b| b.to_string(),
                    )
                )),
            }
            match blocking.get("status").and_then(Value::as_str) {
                Some("") | None => {
                    blocking_errors
                        .push("summary.blocking.status must be a non-empty string".to_string());
                }
                Some("pass") => {}
                Some(other) => {
                    blocking_errors.push(format!(
                        "summary.blocking.status must be \"pass\", got \"{other}\""
                    ));
                }
            }
            match blocking.get("existingTestsPass").and_then(Value::as_bool) {
                Some(true) => {}
                Some(false) => {
                    blocking_errors
                        .push("summary.blocking.existingTestsPass must be true".to_string());
                }
                None => {
                    blocking_errors
                        .push("summary.blocking.existingTestsPass must be a boolean".to_string());
                }
            }
            match blocking.get("violations").and_then(as_strict_i64) {
                Some(0) => {}
                Some(v) => {
                    blocking_errors
                        .push(format!("summary.blocking.violations must be 0, got {v}"));
                }
                None => {
                    blocking_errors
                        .push("summary.blocking.violations must be an integer".to_string());
                }
            }
            if blocking_errors.is_empty() {
                blocking_pass = true;
            } else {
                errors.extend(blocking_errors);
            }
        }
    }

    let rw_obj = blocking_obj
        .and_then(|b| b.get("runtimeWiring"))
        .and_then(Value::as_object);
    let runtime_wiring = RuntimeWiring {
        total: rw_obj
            .and_then(|r| r.get("total"))
            .and_then(as_strict_i64)
            .unwrap_or(0),
        runtime_wired: rw_obj
            .and_then(|r| r.get("runtimeWired"))
            .and_then(as_strict_i64)
            .unwrap_or(0),
        core_only: rw_obj
            .and_then(|r| r.get("coreOnly"))
            .and_then(as_strict_i64)
            .unwrap_or(0),
        data_only: rw_obj
            .and_then(|r| r.get("dataOnly"))
            .and_then(as_strict_i64)
            .unwrap_or(0),
    };

    let blocking_rules = blocking_obj
        .and_then(|b| b.get("rules"))
        .and_then(as_strict_i64)
        .unwrap_or(0);

    let union_coverage_pct = summary_obj
        .and_then(|s| s.get("oracleVectors"))
        .and_then(Value::as_object)
        .and_then(|o| o.get("coverage"))
        .and_then(Value::as_object)
        .and_then(|c| c.get("combinedLowerBoundPct"))
        .and_then(as_finite_f64);

    ConformanceReportResult {
        ok: errors.is_empty(),
        errors,
        total: Some(total),
        pass,
        fail,
        advisory_ok: fail == 0,
        advisory_failures: fail,
        failed_rules,
        passed_rules,
        unsupported_count,
        not_executed_count,
        unsupported_rules,
        not_executed_rules,
        blocking_pass,
        blocking_rules,
        runtime_wiring,
        union_coverage_pct,
    }
}

fn contains_word_ci(line: &str, word: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let needle = word.to_ascii_lowercase();
    let b = lower.as_bytes();
    let n = needle.as_bytes();
    let mut start = 0;
    while let Some(rel) = lower[start..].find(&needle) {
        let idx = start + rel;
        let end = idx + n.len();
        let before_ok = idx == 0 || !b[idx - 1].is_ascii_alphanumeric();
        let after_ok = end == b.len() || !b[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = idx + lower[idx..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn extract_summary_line(text: &str, prefer_error: bool) -> Option<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    if !prefer_error {
        for &line in lines.iter().rev() {
            if contains_word_ci(line, "SUMMARY") {
                return Some(line.to_string());
            }
        }
        for &line in lines.iter().rev() {
            if line.starts_with("OK:") {
                return Some(line.to_string());
            }
        }
        return Some(lines[lines.len() - 1].to_string());
    }
    for &line in lines.iter().rev() {
        if !line.starts_with("OK:") {
            return Some(line.to_string());
        }
    }
    Some(lines[lines.len() - 1].to_string())
}

pub(crate) fn extract_error_summary(stderr: &str, stdout: &str) -> Option<String> {
    extract_summary_line(stderr, true).or_else(|| extract_summary_line(stdout, true))
}

/// Normalizes external formal verifier status so missing tools, disabled runs, or exit 3
/// ALWAYS yield `SKIPPED/UNAVAILABLE`, never `PASS`.
pub fn evaluate_formal_status(input: &FormalStatusInput<'_>) -> FormalCheckResult {
    let skipped = |reason: String, summary: Option<String>, exit_code: Option<i32>| {
        FormalCheckResult {
            name: input.name.to_string(),
            status: "SKIPPED/UNAVAILABLE".to_string(),
            reason,
            summary,
            exit_code,
        }
    };

    if input.skip_formal {
        return skipped("Skipped via --skip-formal".to_string(), None, None);
    }
    if !input.skill_dir_exists {
        return skipped(input.missing_skill_reason.to_string(), None, None);
    }
    if !input.scripts_present {
        return skipped(
            "Required formal-verify runner script missing".to_string(),
            None,
            None,
        );
    }
    if !input.target_found {
        return skipped(
            input
                .target_reason
                .unwrap_or("No matching harnesses or matrices found")
                .to_string(),
            None,
            None,
        );
    }
    let Some(res) = input.run_result else {
        return skipped("Formal runner did not execute".to_string(), None, None);
    };

    if res.exit_code == 3 {
        let reason = extract_error_summary(&res.stderr, &res.stdout);
        return skipped(
            reason
                .clone()
                .unwrap_or_else(|| "Tool unavailable (exit 3)".to_string()),
            reason,
            Some(3),
        );
    }
    if res.exit_code == 0 {
        let combined = match (res.stdout.is_empty(), res.stderr.is_empty()) {
            (false, false) => format!("{}\n{}", res.stdout, res.stderr),
            (false, true) => res.stdout.clone(),
            (true, false) => res.stderr.clone(),
            (true, true) => String::new(),
        };
        let summary = extract_summary_line(&combined, false);
        return FormalCheckResult {
            name: input.name.to_string(),
            status: "PASS".to_string(),
            reason: summary.clone().unwrap_or_else(|| "Passed".to_string()),
            summary,
            exit_code: Some(0),
        };
    }

    let error_summary = extract_error_summary(&res.stderr, &res.stdout);
    FormalCheckResult {
        name: input.name.to_string(),
        status: "FAIL".to_string(),
        reason: error_summary
            .clone()
            .unwrap_or_else(|| format!("Runner exited with code {}", res.exit_code)),
        summary: error_summary,
        exit_code: Some(res.exit_code),
    }
}

pub const OUTPUT_TRUNCATED_MARKER: &str = "[output truncated at 32 MiB]";
const MAX_BUFFER_BYTES: usize = 32 * 1024 * 1024;
const MAX_STREAMING_SINGLE_LINE_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_KILL_AFTER: Duration = Duration::from_secs(2);
const DEFAULT_PIPE_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Default)]
struct CapturedPipe {
    bytes: Vec<u8>,
    truncated: bool,
    error: Option<String>,
}

fn spawn_capped_pipe_reader<R: Read + Send + 'static>(
    mut reader: R,
) -> (
    std::sync::Arc<std::sync::Mutex<CapturedPipe>>,
    std::sync::mpsc::Receiver<()>,
) {
    let state = std::sync::Arc::new(std::sync::Mutex::new(CapturedPipe::default()));
    let state_clone = std::sync::Arc::clone(&state);
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if let Ok(mut guard) = state_clone.lock() {
                        let remaining = MAX_BUFFER_BYTES.saturating_sub(guard.bytes.len());
                        if remaining > 0 {
                            let take = n.min(remaining);
                            guard.bytes.extend_from_slice(&chunk[..take]);
                            if take < n {
                                guard.truncated = true;
                            }
                        } else {
                            guard.truncated = true;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    if let Ok(mut guard) = state_clone.lock() {
                        guard.error = Some(e.to_string());
                    }
                    break;
                }
            }
        }
        let _ = tx.send(());
    });
    (state, rx)
}

fn extract_captured_pipe(
    state: Option<std::sync::Arc<std::sync::Mutex<CapturedPipe>>>,
) -> (String, Option<String>) {
    let Some(state) = state else {
        return (String::new(), None);
    };
    let Ok(guard) = state.lock() else {
        return (String::new(), Some("pipe capture lock poisoned".to_string()));
    };
    let mut text = String::from_utf8_lossy(&guard.bytes).into_owned();
    if guard.truncated {
        text.push('\n');
        text.push_str(OUTPUT_TRUNCATED_MARKER);
    }
    (text, guard.error.clone())
}

fn spawn_streaming_line_pipe_reader<R: Read + Send + 'static>(
    mut reader: R,
    mut on_line: Box<dyn FnMut(&str) + Send>,
) -> (
    std::sync::Arc<std::sync::Mutex<CapturedPipe>>,
    std::sync::mpsc::Receiver<()>,
) {
    let state = std::sync::Arc::new(std::sync::Mutex::new(CapturedPipe::default()));
    let state_clone = std::sync::Arc::clone(&state);
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0u8; 16384];
        let mut line_buf: Vec<u8> = Vec::with_capacity(4096);
        let mut oversized_line = false;
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => {
                    if !oversized_line && !line_buf.is_empty() {
                        if line_buf.last().copied() == Some(b'\r') {
                            line_buf.pop();
                        }
                        let s = String::from_utf8_lossy(&line_buf);
                        on_line(&s);
                    }
                    break;
                }
                Ok(n) => {
                    let mut slice = &chunk[..n];
                    while let Some(nl_pos) = slice.iter().position(|&b| b == b'\n') {
                        let part = &slice[..nl_pos];
                        if !oversized_line {
                            if line_buf.len() + part.len() <= MAX_STREAMING_SINGLE_LINE_BYTES {
                                line_buf.extend_from_slice(part);
                                if line_buf.last().copied() == Some(b'\r') {
                                    line_buf.pop();
                                }
                                let s = String::from_utf8_lossy(&line_buf);
                                on_line(&s);
                            } else if let Ok(mut guard) = state_clone.lock() {
                                guard.error = Some(
                                    "single stdout line exceeded 16 MiB safety cap".to_string(),
                                );
                            }
                        }
                        line_buf.clear();
                        oversized_line = false;
                        slice = &slice[nl_pos + 1..];
                    }
                    if !slice.is_empty() && !oversized_line {
                        if line_buf.len() + slice.len() <= MAX_STREAMING_SINGLE_LINE_BYTES {
                            line_buf.extend_from_slice(slice);
                        } else {
                            oversized_line = true;
                            line_buf.clear();
                            if let Ok(mut guard) = state_clone.lock() {
                                guard.error = Some(
                                    "single stdout line exceeded 16 MiB safety cap".to_string(),
                                );
                            }
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    if let Ok(mut guard) = state_clone.lock() {
                        guard.error = Some(e.to_string());
                    }
                    break;
                }
            }
        }
        let _ = tx.send(());
    });
    (state, rx)
}

fn wait_pipes_shared_deadline(
    stdout_rx: Option<&std::sync::mpsc::Receiver<()>>,
    stderr_rx: Option<&std::sync::mpsc::Receiver<()>>,
    drain_timeout: Duration,
) -> (Option<String>, Option<String>) {
    let deadline = Instant::now().checked_add(drain_timeout);
    let wait_one = |rx: Option<&std::sync::mpsc::Receiver<()>>, label: &str| -> Option<String> {
        let rx = rx?;
        let remaining = match deadline {
            Some(d) => d.saturating_duration_since(Instant::now()),
            None => drain_timeout,
        };
        match rx.recv_timeout(remaining) {
            Ok(()) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Some(format!(
                "{label} reader timed out after {}ms; detached",
                drain_timeout.as_millis()
            )),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Some(format!("{label} reader thread exited unexpectedly"))
            }
        }
    };
    let out_err = wait_one(stdout_rx, "stdout");
    let err_err = wait_one(stderr_rx, "stderr");
    (out_err, err_err)
}

fn format_duration_secs(dur: Duration) -> String {
    let secs = dur.as_secs();
    let millis = dur.subsec_millis();
    if millis == 0 {
        format!("{secs}s")
    } else {
        format!("{secs}.{millis:03}s")
    }
}

fn command_exists_in_env_dir(
    cmd: &str,
    args: &[&str],
    dir: Option<&Path>,
    env: &HashMap<String, String>,
) -> bool {
    let mut command = Command::new(cmd);
    command
        .args(args)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(d) = dir {
        command.current_dir(d);
    }
    command.status().is_ok_and(|s| s.success())
}

fn command_exists_in_env(cmd: &str, args: &[&str], env: &HashMap<String, String>) -> bool {
    command_exists_in_env_dir(cmd, args, None, env)
}

static TIMEOUT_MARKER_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) const TIMEOUT_GROUP_GUARD_SH: &str = "\
exec 3<&0
marker=\"$1\"; wd_marker=\"$2\"; shift 2
(
  trap '' TERM INT QUIT HUP
  IFS= read -r _ <&3
  : > \"$wd_marker\" 2>/dev/null || true
  kill -TERM 0 2>/dev/null
  sleep 0.2 2>/dev/null || true
  kill -KILL 0 2>/dev/null
) >/dev/null 2>/dev/null &
wd_pid=$!
exec 3<&-
trap 'trap \"\" TERM INT QUIT HUP; [ -e \"$wd_marker\" ] || : > \"$marker\" 2>/dev/null || true; kill -TERM 0 2>/dev/null; exec sleep 3600' TERM
trap 'trap \"\" TERM INT QUIT HUP; kill -TERM 0 2>/dev/null; sleep 0.2 2>/dev/null || true; kill -KILL 0 2>/dev/null; exit 130' INT
trap 'trap \"\" TERM INT QUIT HUP; kill -TERM 0 2>/dev/null; sleep 0.2 2>/dev/null || true; kill -KILL 0 2>/dev/null; exit 131' QUIT
\"$@\" </dev/null &
child_pid=$!
wait \"$child_pid\" 2>/dev/null
rc=$?
kill -KILL \"$wd_pid\" 2>/dev/null || true
wait \"$wd_pid\" 2>/dev/null || true
exit \"$rc\"";

struct TempMarkerGuard {
    dir: PathBuf,
    path: PathBuf,
    wd_path: PathBuf,
}

fn create_private_dir(base: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(base)
        .map_err(|e| format!("failed creating temp base {}: {e}", base.display()))?;
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = TIMEOUT_MARKER_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let dir = base.join(format!("l2-verifier-to-{pid}-{seq}-{nanos}"));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "failed creating private marker dir {}: {e}",
                    dir.display()
                ));
            }
        }
    }
    Err(format!(
        "exhausted retries creating private marker dir under {}",
        base.display()
    ))
}

impl TempMarkerGuard {
    fn new(env: &HashMap<String, String>, cwd: &Path) -> Result<Self, String> {
        let primary = resolve_default_tmp_base_from(env, cwd);
        let fallback = std::env::temp_dir();
        let dir = match create_private_dir(&primary) {
            Ok(d) => d,
            Err(primary_err) if fallback != primary => create_private_dir(&fallback).map_err(
                |fallback_err| {
                    format!(
                        "Failed to prepare timeout marker directory ({primary_err}; fallback: {fallback_err})"
                    )
                },
            )?,
            Err(primary_err) => {
                return Err(format!(
                    "Failed to prepare timeout marker directory ({primary_err})"
                ));
            }
        };
        let path = dir.join("to");
        let wd_path = dir.join("wd");
        Ok(Self { dir, path, wd_path })
    }
}

impl Drop for TempMarkerGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(unix)]
fn status_exit_code(status: Option<std::process::ExitStatus>) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.and_then(|s| s.code().or_else(|| s.signal().map(|sig| 128 + sig)))
}

#[cfg(not(unix))]
fn status_exit_code(status: Option<std::process::ExitStatus>) -> Option<i32> {
    status.and_then(|s| s.code())
}

pub(crate) fn run_command_sync_with_options(
    cmd: &str,
    args: &[String],
    cwd: &Path,
    env: &HashMap<String, String>,
    timeout: Duration,
    kill_after: Duration,
    drain_timeout: Duration,
) -> CommandOutcome {
    run_command_sync_core(
        cmd,
        args,
        cwd,
        env,
        timeout,
        kill_after,
        drain_timeout,
        None,
    )
}

/// Streams stdout line-by-line without a total 32 MiB output ceiling (capping only single lines
/// at 16 MiB fail-closed), while preserving full process-group timeout and stdin-EOF watchdog safety.
pub fn run_command_streaming_stdout_lines<F>(
    cmd: &str,
    args: &[String],
    cwd: &Path,
    env: &HashMap<String, String>,
    timeout: Duration,
    on_line: F,
) -> CommandOutcome
where
    F: FnMut(&str) + Send + 'static,
{
    run_command_sync_core(
        cmd,
        args,
        cwd,
        env,
        timeout,
        DEFAULT_KILL_AFTER,
        DEFAULT_PIPE_DRAIN_TIMEOUT,
        Some(Box::new(on_line)),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_command_sync_core(
    cmd: &str,
    args: &[String],
    cwd: &Path,
    env: &HashMap<String, String>,
    timeout: Duration,
    kill_after: Duration,
    drain_timeout: Duration,
    stdout_line_sink: Option<Box<dyn FnMut(&str) + Send>>,
) -> CommandOutcome {
    // GNU `timeout` (without `--foreground`) places the command in its own process
    // group so `timeout -k` reliably SIGKILLs `trap '' TERM` grandchildren, while
    // the stdin-EOF `read` watchdog tears down the entire child process group if
    // the verifier dies on Ctrl-C/SIGINT/SIGTERM/SIGKILL or hits `outer_timeout`
    // (note `"$@" </dev/null &` does not receive terminal SIGINT directly, which
    // is why the watchdog closes that gap).
    let marker_guard = if command_exists_in_env("timeout", &["--version"], env)
        && command_exists_in_env("sh", &["-c", "true"], env)
    {
        match TempMarkerGuard::new(env, cwd) {
            Ok(guard) => Some(guard),
            Err(err) => {
                return CommandOutcome {
                    exit_code: 1,
                    stdout: String::new(),
                    stderr: err,
                };
            }
        }
    } else {
        None
    };
    let use_timeout_wrapper = marker_guard.is_some();
    let mut command = if let Some(ref marker) = marker_guard {
        let mut c = Command::new("timeout");
        c.arg("-k")
            .arg(format_duration_secs(kill_after))
            .arg(format_duration_secs(timeout))
            .arg("sh")
            .arg("-c")
            .arg(TIMEOUT_GROUP_GUARD_SH)
            .arg("_")
            .arg(&marker.path)
            .arg(&marker.wd_path)
            .arg(cmd)
            .args(args);
        c
    } else {
        let mut c = Command::new(cmd);
        c.args(args);
        c
    };

    command
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        .stdin(if use_timeout_wrapper {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(err) => {
            let exit_code = if err.kind() == std::io::ErrorKind::NotFound {
                127
            } else {
                1
            };
            return CommandOutcome {
                exit_code,
                stdout: String::new(),
                stderr: err.to_string(),
            };
        }
    };

    let mut child_stdin = child.stdin.take();
    let (stdout_buf, stdout_rx) = match (child.stdout.take(), stdout_line_sink) {
        (Some(r), Some(sink)) => {
            let (b, rx) = spawn_streaming_line_pipe_reader(r, sink);
            (Some(b), Some(rx))
        }
        (Some(r), None) => {
            let (b, rx) = spawn_capped_pipe_reader(r);
            (Some(b), Some(rx))
        }
        (None, _) => (None, None),
    };
    let (stderr_buf, stderr_rx) = match child.stderr.take() {
        Some(r) => {
            let (b, rx) = spawn_capped_pipe_reader(r);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };

    let outer_timeout = if use_timeout_wrapper {
        timeout
            .saturating_add(kill_after)
            .saturating_add(Duration::from_secs(5))
    } else {
        timeout
    };
    let deadline = Instant::now().checked_add(outer_timeout);
    let mut outer_timed_out = false;
    let mut wait_err: Option<String> = None;
    let stop_with_watchdog = |child: &mut std::process::Child, stdin: &mut Option<std::process::ChildStdin>| {
        drop(stdin.take());
        let grace_deadline = Instant::now().checked_add(Duration::from_millis(350));
        while grace_deadline.is_some_and(|d| Instant::now() < d) {
            match child.try_wait() {
                Ok(Some(st)) => return Some(st),
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(_) => break,
            }
        }
        let _ = child.kill();
        child.wait().ok()
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                drop(child_stdin.take());
                break Some(st);
            }
            Ok(None) => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    outer_timed_out = true;
                    break stop_with_watchdog(&mut child, &mut child_stdin);
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                wait_err = Some(format!("Failed waiting on child process: {err}"));
                break stop_with_watchdog(&mut child, &mut child_stdin);
            }
        }
    };

    let (stdout_drain_err, stderr_drain_err) =
        wait_pipes_shared_deadline(stdout_rx.as_ref(), stderr_rx.as_ref(), drain_timeout);
    let (stdout, stdout_read_err) = extract_captured_pipe(stdout_buf);
    let (mut stderr, stderr_read_err) = extract_captured_pipe(stderr_buf);
    let marker_timed_out = marker_guard.as_ref().is_some_and(|m| m.path.exists());

    let incomplete_capture = stdout_drain_err.is_some()
        || stderr_drain_err.is_some()
        || stdout_read_err.is_some()
        || stderr_read_err.is_some();

    for extra in [
        wait_err,
        stdout_drain_err,
        stderr_drain_err,
        stdout_read_err.map(|e| format!("stdout read error: {e}")),
        stderr_read_err.map(|e| format!("stderr read error: {e}")),
    ]
    .into_iter()
    .flatten()
    {
        if !stderr.is_empty() {
            stderr.push('\n');
        }
        stderr.push_str(&extra);
    }

    let raw_code = status_exit_code(status);
    let timed_out = outer_timed_out || marker_timed_out;
    if timed_out {
        if !stderr.is_empty() {
            stderr.push('\n');
        }
        stderr.push_str(&format!(
            "Command timed out after {}ms",
            timeout.as_millis()
        ));
    }

    let mut exit_code = if outer_timed_out {
        124
    } else {
        raw_code.unwrap_or(1)
    };
    if incomplete_capture && exit_code == 0 {
        exit_code = 1;
    }

    CommandOutcome {
        exit_code,
        stdout,
        stderr,
    }
}

/// Runs a subprocess synchronously with captured stdout/stderr (capped at 32 MiB) and a hard timeout.
pub fn run_command_sync(
    cmd: &str,
    args: &[String],
    cwd: &Path,
    env: &HashMap<String, String>,
    timeout: Duration,
) -> CommandOutcome {
    run_command_sync_with_options(
        cmd,
        args,
        cwd,
        env,
        timeout,
        DEFAULT_KILL_AFTER,
        DEFAULT_PIPE_DRAIN_TIMEOUT,
    )
}

fn command_exists(cmd: &str, env: &HashMap<String, String>) -> bool {
    command_exists_in_env(cmd, &["--version"], env)
}

fn list_files_recursive<F>(dir_path: &Path, predicate: &F) -> Vec<PathBuf>
where
    F: Fn(&Path, &str) -> bool,
{
    if !dir_path.is_dir() {
        return Vec::new();
    }
    let mut results = Vec::new();
    let mut stack = vec![dir_path.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let full = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if ft.is_dir() {
                if matches!(name_str.as_ref(), ".lake" | "target" | "node_modules") {
                    continue;
                }
                stack.push(full);
            } else if ft.is_file() && predicate(&full, &name_str) {
                results.push(full);
            }
        }
    }
    results.sort();
    results
}

fn rel_path_string(repo_root: &Path, path: &Path) -> String {
    path.strip_prefix(repo_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Runs Pillar 0: builds `l2-server --no-default-features --locked` and verifies both
/// `l2-server --no-default-features` and `l2-base-c4-verifier` exclude all 13 bot crates.
pub fn run_build_and_tree(repo_root: &Path, release: bool) -> BuildCheckResult {
    let env = current_env_map();
    let target_dir = resolve_cargo_target_dir_from(repo_root, &env);
    let profile_dir = if release { "release" } else { "debug" };
    let exe_name = if cfg!(windows) {
        "l2-server.exe"
    } else {
        "l2-server"
    };
    let binary_path = target_dir.join(profile_dir).join(exe_name);
    let binary_str = binary_path.to_string_lossy().into_owned();

    let mut build_args = vec![
        "build".to_string(),
        "-p".to_string(),
        "l2-server".to_string(),
        "--no-default-features".to_string(),
        "--locked".to_string(),
    ];
    if release {
        build_args.push("--release".to_string());
    }

    let start = Instant::now();
    let build_res = run_command_sync("cargo", &build_args, repo_root, &env, DEFAULT_CMD_TIMEOUT);
    let build_duration_ms = start.elapsed().as_millis() as u64;

    let empty_bot_check = BotCrateCheck {
        ok: false,
        leaked_crates: Vec::new(),
        checked_crates: BOT_CRATES.iter().map(|s| (*s).to_string()).collect(),
        error: None,
    };

    if build_res.exit_code != 0 {
        return BuildCheckResult {
            status: "FAIL".to_string(),
            build_ok: false,
            build_args,
            build_duration_ms,
            binary_path: binary_str,
            bot_crate_check: empty_bot_check,
            verifier_bot_crate_check: None,
            error: extract_error_summary(&build_res.stderr, &build_res.stdout)
                .or_else(|| Some(format!("cargo build failed ({})", build_res.exit_code))),
        };
    }

    let tree_args: Vec<String> = [
        "tree",
        "-p",
        "l2-server",
        "--no-default-features",
        "--locked",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let tree_res = run_command_sync("cargo", &tree_args, repo_root, &env, DEFAULT_CMD_TIMEOUT);
    if tree_res.exit_code != 0 {
        return BuildCheckResult {
            status: "FAIL".to_string(),
            build_ok: true,
            build_args,
            build_duration_ms,
            binary_path: binary_str,
            bot_crate_check: empty_bot_check,
            verifier_bot_crate_check: None,
            error: extract_error_summary(&tree_res.stderr, &tree_res.stdout)
                .or_else(|| Some(format!("cargo tree failed ({})", tree_res.exit_code))),
        };
    }

    let bot_crate_check = check_bot_crate_exclusion(&tree_res.stdout);

    let verifier_tree_args: Vec<String> = ["tree", "-p", "l2-base-c4-verifier", "--locked"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let verifier_tree_res = run_command_sync(
        "cargo",
        &verifier_tree_args,
        repo_root,
        &env,
        DEFAULT_CMD_TIMEOUT,
    );
    let verifier_bot_crate_check = if verifier_tree_res.exit_code == 0 {
        check_bot_crate_exclusion_for(&verifier_tree_res.stdout, "l2-base-c4-verifier")
    } else {
        BotCrateCheck {
            ok: false,
            leaked_crates: Vec::new(),
            checked_crates: BOT_CRATES.iter().map(|s| (*s).to_string()).collect(),
            error: extract_error_summary(&verifier_tree_res.stderr, &verifier_tree_res.stdout)
                .or_else(|| {
                    Some(format!(
                        "cargo tree -p l2-base-c4-verifier failed ({})",
                        verifier_tree_res.exit_code
                    ))
                }),
        }
    };

    let ok = bot_crate_check.ok && verifier_bot_crate_check.ok;
    let error = if !bot_crate_check.ok {
        bot_crate_check
            .error
            .clone()
            .or_else(|| Some(format!("Bot crate(s) leaked: {}", bot_crate_check.leaked_crates.join(", "))))
    } else if !verifier_bot_crate_check.ok {
        verifier_bot_crate_check.error.clone().or_else(|| {
            Some(format!(
                "Verifier bot crate(s) leaked: {}",
                verifier_bot_crate_check.leaked_crates.join(", ")
            ))
        })
    } else {
        None
    };

    BuildCheckResult {
        status: if ok { "PASS" } else { "FAIL" }.to_string(),
        build_ok: true,
        build_args,
        build_duration_ms,
        binary_path: binary_str,
        bot_crate_check,
        verifier_bot_crate_check: Some(verifier_bot_crate_check),
        error,
    }
}

struct LeanToolchainContext {
    base_env: HashMap<String, String>,
    cwd: PathBuf,
    lean_env: HashMap<String, String>,
    lake_bin: String,
    has_lake: bool,
    lean_bin: String,
    has_lean: bool,
    aeneas_lean_dir: PathBuf,
}

impl LeanToolchainContext {
    fn probe(repo_root: &Path) -> Self {
        let base_env = current_env_map();
        let cwd = std::env::current_dir().unwrap_or_else(|_| repo_root.to_path_buf());
        let lake_bin = resolve_lake_bin_from(&base_env, &cwd);
        let lean_bin = resolve_lean_bin_from(&base_env, &cwd);
        let aeneas_lean_dir = resolve_aeneas_lean_dir_from(&base_env, &cwd);
        let lake_shared_packages_dir =
            resolve_lake_shared_packages_dir_from(&base_env, &cwd, repo_root);
        let mut lean_env = base_env.clone();
        lean_env.insert("PATH".to_string(), build_augmented_elan_path_from(&base_env));
        lean_env.insert("LAKE_BIN".to_string(), lake_bin.clone());
        lean_env.insert("LEAN_BIN".to_string(), lean_bin.clone());
        lean_env.insert(
            "AENEAS_LEAN_DIR".to_string(),
            aeneas_lean_dir.to_string_lossy().into_owned(),
        );
        lean_env.insert(
            "LAKE_SHARED_PACKAGES_DIR".to_string(),
            lake_shared_packages_dir.to_string_lossy().into_owned(),
        );
        let probe_dir = lean_probe_dir(repo_root);
        let (has_lake, has_lean) =
            probe_lean_toolchain_in_dir(&lake_bin, &lean_bin, &probe_dir, &lean_env);
        Self {
            base_env,
            cwd,
            lean_env,
            lake_bin,
            has_lake,
            lean_bin,
            has_lean,
            aeneas_lean_dir,
        }
    }

    fn run_check(
        &self,
        repo_root: &Path,
        name: &str,
        key: &str,
        requires_aeneas: bool,
    ) -> FormalCheckResult {
        if let Some(skipped) = evaluate_lean_prereqs(&LeanPrereqInput {
            repo_root,
            name,
            requires_aeneas,
            lake_bin: &self.lake_bin,
            has_lake: self.has_lake,
            lean_bin: &self.lean_bin,
            has_lean: self.has_lean,
            aeneas_lean_dir: &self.aeneas_lean_dir,
        }) {
            return skipped;
        }
        let tmp_dir = resolve_default_tmp_base_from(&self.base_env, &self.cwd);
        if let Err(err) = fs::create_dir_all(&tmp_dir) {
            return FormalCheckResult {
                name: name.to_string(),
                status: "FAIL".to_string(),
                reason: format!("Failed to prepare TMPDIR ({}): {err}", tmp_dir.display()),
                summary: None,
                exit_code: None,
            };
        }
        let mut env = self.lean_env.clone();
        env.insert("TMPDIR".to_string(), tmp_dir.to_string_lossy().into_owned());
        let args = vec![
            "verification/check-proofs.sh".to_string(),
            key.to_string(),
        ];
        let res = run_command_sync("bash", &args, repo_root, &env, DEFAULT_CMD_TIMEOUT);
        evaluate_formal_status(&FormalStatusInput {
            name,
            skill_dir_exists: true,
            missing_skill_reason: "",
            scripts_present: true,
            skip_formal: false,
            target_found: true,
            target_reason: None,
            run_result: Some(&res),
        })
    }
}

/// Runs Pillar 1: validates `conformance-report.json` and optionally runs Lean
/// `c4-spec`, `c4-refinement`, and all 8 promoted Aeneas cores via `verification/check-proofs.sh`.
pub fn run_pillar1(repo_root: &Path, skip_formal: bool) -> Pillar1Result {
    let report_path = repo_root
        .join("verification")
        .join("c4")
        .join("conformance")
        .join("conformance-report.json");
    let conformance = match fs::read_to_string(&report_path) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(val) => parse_conformance_report(&val, false),
            Err(err) => ConformanceReportResult {
                ok: false,
                errors: vec![format!(
                    "Failed to parse {}: {err}",
                    rel_path_string(repo_root, &report_path)
                )],
                ..ConformanceReportResult::default()
            },
        },
        Err(err) => ConformanceReportResult {
            ok: false,
            errors: vec![format!(
                "Failed to read {}: {err}",
                rel_path_string(repo_root, &report_path)
            )],
            ..ConformanceReportResult::default()
        },
    };

    let (lean, refinement, aeneas) = if skip_formal {
        let skipped_aeneas: Vec<FormalCheckResult> = AENEAS_PROMOTED_KEYS
            .iter()
            .map(|key| {
                let name = format!("lean-aeneas-{key}");
                evaluate_formal_status(&FormalStatusInput::skipped(&name))
            })
            .collect();
        (
            evaluate_formal_status(&FormalStatusInput::skipped("lean-c4-spec")),
            evaluate_formal_status(&FormalStatusInput::skipped("lean-c4-refinement")),
            skipped_aeneas,
        )
    } else {
        let ctx = LeanToolchainContext::probe(repo_root);
        let lean = ctx.run_check(repo_root, "lean-c4-spec", "c4-spec", false);
        let refinement = ctx.run_check(repo_root, "lean-c4-refinement", "c4-refinement", true);
        let aeneas = AENEAS_PROMOTED_KEYS
            .iter()
            .map(|key| {
                let name = format!("lean-aeneas-{key}");
                ctx.run_check(repo_root, &name, key, true)
            })
            .collect();
        (lean, refinement, aeneas)
    };

    let status = if !conformance.ok
        || lean.status == "FAIL"
        || refinement.status == "FAIL"
        || aeneas.iter().any(|c| c.status == "FAIL")
    {
        "FAIL"
    } else {
        "PASS"
    };
    Pillar1Result {
        status: status.to_string(),
        conformance,
        lean,
        refinement,
        aeneas,
    }
}

/// Weighted RAII permit pool bounding total concurrent CPU workers across formal checks.
///
/// Only the dispatcher acquires permits; worker threads release them on `Drop` (including unwind),
/// making deadlock and permit leaks impossible.
struct FormalPermitPool {
    cap: usize,
    available: Mutex<usize>,
    ready: Condvar,
}

struct FormalPermitGuard<'a> {
    pool: &'a FormalPermitPool,
    permits: usize,
}

impl FormalPermitPool {
    fn new(cap: usize) -> Self {
        let clamped = cap.max(1);
        Self {
            cap: clamped,
            available: Mutex::new(clamped),
            ready: Condvar::new(),
        }
    }

    #[cfg(test)]
    fn acquire(&self, requested: usize) -> FormalPermitGuard<'_> {
        let permits = requested.clamp(1, self.cap);
        let mut avail = self.available.lock().unwrap_or_else(|e| e.into_inner());
        while *avail < permits {
            avail = self.ready.wait(avail).unwrap_or_else(|e| e.into_inner());
        }
        *avail -= permits;
        FormalPermitGuard {
            pool: self,
            permits,
        }
    }

    /// Picks the first task in `pending` whose clamped weight fits in currently available
    /// permits (LPT + backfilling), waiting only when no pending task fits.
    fn acquire_next_fitting<T>(
        &self,
        pending: &mut Vec<T>,
        weight_of: impl Fn(&T) -> usize,
    ) -> Option<(T, FormalPermitGuard<'_>)> {
        if pending.is_empty() {
            return None;
        }
        let mut avail = self.available.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(pos) = pending
                .iter()
                .position(|item| weight_of(item).clamp(1, self.cap) <= *avail)
            {
                let item = pending.remove(pos);
                let permits = weight_of(&item).clamp(1, self.cap);
                *avail -= permits;
                return Some((
                    item,
                    FormalPermitGuard {
                        pool: self,
                        permits,
                    },
                ));
            }
            avail = self.ready.wait(avail).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Drop for FormalPermitGuard<'_> {
    fn drop(&mut self) {
        let mut avail = self.pool.available.lock().unwrap_or_else(|e| e.into_inner());
        *avail = (*avail + self.permits).min(self.pool.cap);
        self.pool.ready.notify_all();
    }
}

/// Counts `mutation ` blocks declared in a `.mutations` file for LPT scheduling.
fn count_mutations_in_file(path: &Path) -> usize {
    let Ok(raw) = fs::read_to_string(path) else {
        return 0;
    };
    raw.lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with("mutation ") || trimmed == "mutation"
        })
        .count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormalResultBucket {
    Kani,
    Tla,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormalTaskKind {
    KaniCheck,
    KaniMutation,
    TlaMatrix,
    TlaMutation,
}

struct FormalExecTask {
    bucket: FormalResultBucket,
    slot_index: usize,
    order_key: usize,
    kind: FormalTaskKind,
    weight: usize,
    estimated_work: usize,
    name: String,
    program: &'static str,
    args: Vec<String>,
    timeout: Duration,
}

/// Discovers and optionally runs external Kani and TLA+ checks via `FORMAL_VERIFY_SKILL_DIR`
/// using the default bounded formal concurrency budget (`DEFAULT_FORMAL_JOBS`).
pub fn run_formal_checks(repo_root: &Path, skip_formal: bool) -> FormalChecksResult {
    run_formal_checks_with_jobs(repo_root, skip_formal, DEFAULT_FORMAL_JOBS)
}

/// Discovers and optionally runs external Kani and TLA+ checks via `FORMAL_VERIFY_SKILL_DIR`,
/// executing independent Kani and TLA+ checks concurrently up to `jobs.clamp(1, 4)` CPU permits
/// while preserving deterministic output order and 100% check fidelity.
pub fn run_formal_checks_with_jobs(
    repo_root: &Path,
    skip_formal: bool,
    jobs: usize,
) -> FormalChecksResult {
    let budget = jobs.clamp(1, DEFAULT_FORMAL_JOBS);
    let base_env = current_env_map();
    let cwd = std::env::current_dir().unwrap_or_else(|_| repo_root.to_path_buf());
    let skill_dir = resolve_formal_skill_dir_from(&base_env, &cwd);
    let skill_dir_exists = skill_dir.as_ref().is_some_and(|p| p.exists());
    let missing_skill_reason = match &skill_dir {
        None => "Set FORMAL_VERIFY_SKILL_DIR to run external Kani/TLA+ verification".to_string(),
        Some(p) => format!("FORMAL_VERIFY_SKILL_DIR does not exist: {}", p.display()),
    };

    let kani_script = skill_dir
        .as_ref()
        .map(|d| d.join("scripts").join("kani-check.sh"));
    let tlc_script = skill_dir
        .as_ref()
        .map(|d| d.join("scripts").join("tlc-matrix.sh"));
    let mutate_script = skill_dir
        .as_ref()
        .map(|d| d.join("scripts").join("mutate.py"));

    let kani_script_exists = kani_script.as_ref().is_some_and(|p| p.is_file());
    let tlc_script_exists = tlc_script.as_ref().is_some_and(|p| p.is_file());
    let mutate_script_exists = mutate_script.as_ref().is_some_and(|p| p.is_file());

    let proto_src_dir = repo_root.join("crates").join("l2-c4-protocol").join("src");
    let proto_rs_files = list_files_recursive(&proto_src_dir, &|_, name| name.ends_with(".rs"));
    let mut unreadable_rs = Vec::new();
    let mut has_kani_harness = false;
    for p in &proto_rs_files {
        match fs::read_to_string(p) {
            Ok(c) => {
                if c.contains("#[cfg(kani)]") || c.contains("kani::proof") {
                    has_kani_harness = true;
                }
            }
            Err(err) => unreadable_rs.push(format!("{}: {err}", rel_path_string(repo_root, p))),
        }
    }
    let kani_mutations =
        list_files_recursive(&proto_src_dir, &|_, name| name.ends_with(".mutations"));

    let tla_dir = repo_root.join("formal").join("tla");
    let tla_matrices = list_files_recursive(&tla_dir, &|_, name| name.ends_with(".matrix"));
    let tla_mutations = list_files_recursive(&tla_dir, &|_, name| name.ends_with(".mutations"));

    let discovered = FormalDiscovered {
        has_kani_harness,
        kani_mutations: kani_mutations
            .iter()
            .map(|p| rel_path_string(repo_root, p))
            .collect(),
        tla_matrices: tla_matrices
            .iter()
            .map(|p| rel_path_string(repo_root, p))
            .collect(),
        tla_mutations: tla_mutations
            .iter()
            .map(|p| rel_path_string(repo_root, p))
            .collect(),
    };

    let tmp_dir = resolve_default_tmp_base_from(&base_env, &cwd);
    let mut runner_env = base_env.clone();
    runner_env.insert("TMPDIR".to_string(), tmp_dir.to_string_lossy().into_owned());
    let has_python3 = mutate_script_exists && command_exists("python3", &runner_env);

    let will_spawn = !skip_formal
        && skill_dir_exists
        && ((kani_script_exists && has_kani_harness)
            || (has_python3 && !kani_mutations.is_empty())
            || (tlc_script_exists && !tla_matrices.is_empty())
            || (has_python3 && !tla_mutations.is_empty()));

    if will_spawn {
        if let Err(err) = fs::create_dir_all(&tmp_dir) {
            let reason = format!("Failed to prepare TMPDIR ({}): {err}", tmp_dir.display());
            let fail_item = |name: &str| FormalCheckResult {
                name: name.to_string(),
                status: "FAIL".to_string(),
                reason: reason.clone(),
                summary: None,
                exit_code: None,
            };
            return FormalChecksResult {
                status: "FAIL".to_string(),
                runner_configured: skill_dir_exists,
                discovered,
                kani: vec![fail_item("kani:crates/l2-c4-protocol")],
                tla: vec![fail_item("tla:formal/tla")],
            };
        }
    }

    let mut kani_slots: Vec<(String, Option<FormalCheckResult>)> = Vec::new();
    let mut tla_slots: Vec<(String, Option<FormalCheckResult>)> = Vec::new();
    let mut tasks: Vec<FormalExecTask> = Vec::new();
    let mut next_order = 0usize;

    if !unreadable_rs.is_empty() {
        kani_slots.push((
            "kani:crates/l2-c4-protocol".to_string(),
            Some(FormalCheckResult {
                name: "kani:crates/l2-c4-protocol".to_string(),
                status: "FAIL".to_string(),
                reason: format!(
                    "Failed to read protocol source file(s): {}",
                    unreadable_rs.join("; ")
                ),
                summary: None,
                exit_code: None,
            }),
        ));
    } else if let Some(script_path) = kani_script
        .as_ref()
        .filter(|_| !skip_formal && skill_dir_exists && kani_script_exists && has_kani_harness)
    {
        let slot_index = kani_slots.len();
        let name = "kani:crates/l2-c4-protocol".to_string();
        kani_slots.push((name.clone(), None));
        let script = script_path.to_string_lossy().into_owned();
        tasks.push(FormalExecTask {
            bucket: FormalResultBucket::Kani,
            slot_index,
            order_key: next_order,
            kind: FormalTaskKind::KaniCheck,
            weight: if budget >= 4 { 2 } else { 1 },
            estimated_work: 40,
            name,
            program: "bash",
            args: vec![script, "crates/l2-c4-protocol".to_string()],
            timeout: KANI_CMD_TIMEOUT,
        });
        next_order += 1;
    } else {
        kani_slots.push((
            "kani:crates/l2-c4-protocol".to_string(),
            Some(evaluate_formal_status(&FormalStatusInput {
                name: "kani:crates/l2-c4-protocol",
                skill_dir_exists,
                missing_skill_reason: &missing_skill_reason,
                scripts_present: kani_script_exists,
                skip_formal,
                target_found: has_kani_harness,
                target_reason: Some("No #[cfg(kani)] harnesses found in crates/l2-c4-protocol/src"),
                run_result: None,
            })),
        ));
    }

    if kani_mutations.is_empty() {
        kani_slots.push((
            "kani-mutations:crates/l2-c4-protocol".to_string(),
            Some(evaluate_formal_status(&FormalStatusInput {
                name: "kani-mutations:crates/l2-c4-protocol",
                skill_dir_exists,
                missing_skill_reason: &missing_skill_reason,
                scripts_present: mutate_script_exists,
                skip_formal,
                target_found: false,
                target_reason: Some("No *.mutations files found in crates/l2-c4-protocol/src"),
                run_result: None,
            })),
        ));
    } else {
        for mut_file in &kani_mutations {
            let name = format!("kani-mutations:{}", rel_path_string(repo_root, mut_file));
            if let Some(script_path) = mutate_script
                .as_ref()
                .filter(|_| !skip_formal && skill_dir_exists && mutate_script_exists && has_python3)
            {
                let slot_index = kani_slots.len();
                kani_slots.push((name.clone(), None));
                let mutation_count = count_mutations_in_file(mut_file);
                let weight = if mutation_count >= 20 {
                    3.min(budget)
                } else {
                    1
                };
                let script = script_path.to_string_lossy().into_owned();
                tasks.push(FormalExecTask {
                    bucket: FormalResultBucket::Kani,
                    slot_index,
                    order_key: next_order,
                    kind: FormalTaskKind::KaniMutation,
                    weight,
                    estimated_work: mutation_count.max(1) * 10,
                    name,
                    program: "python3",
                    args: vec![script, mut_file.to_string_lossy().into_owned()],
                    timeout: KANI_CMD_TIMEOUT,
                });
                next_order += 1;
            } else {
                kani_slots.push((
                    name.clone(),
                    Some(evaluate_formal_status(&FormalStatusInput {
                        name: &name,
                        skill_dir_exists,
                        missing_skill_reason: &missing_skill_reason,
                        scripts_present: mutate_script_exists,
                        skip_formal,
                        target_found: has_python3,
                        target_reason: Some("python3 not available on PATH for mutate.py"),
                        run_result: None,
                    })),
                ));
            }
        }
    }

    if tla_matrices.is_empty() {
        tla_slots.push((
            "tla:formal/tla".to_string(),
            Some(evaluate_formal_status(&FormalStatusInput {
                name: "tla:formal/tla",
                skill_dir_exists,
                missing_skill_reason: &missing_skill_reason,
                scripts_present: tlc_script_exists,
                skip_formal,
                target_found: false,
                target_reason: Some("No *.matrix files found in formal/tla"),
                run_result: None,
            })),
        ));
    } else {
        for matrix_file in &tla_matrices {
            let name = format!("tla:{}", rel_path_string(repo_root, matrix_file));
            if let Some(script_path) = tlc_script
                .as_ref()
                .filter(|_| !skip_formal && skill_dir_exists && tlc_script_exists)
            {
                let slot_index = tla_slots.len();
                tla_slots.push((name.clone(), None));
                let script = script_path.to_string_lossy().into_owned();
                tasks.push(FormalExecTask {
                    bucket: FormalResultBucket::Tla,
                    slot_index,
                    order_key: next_order,
                    kind: FormalTaskKind::TlaMatrix,
                    weight: 1,
                    estimated_work: 15,
                    name,
                    program: "bash",
                    args: vec![script, matrix_file.to_string_lossy().into_owned()],
                    timeout: DEFAULT_CMD_TIMEOUT,
                });
                next_order += 1;
            } else {
                tla_slots.push((
                    name.clone(),
                    Some(evaluate_formal_status(&FormalStatusInput {
                        name: &name,
                        skill_dir_exists,
                        missing_skill_reason: &missing_skill_reason,
                        scripts_present: tlc_script_exists,
                        skip_formal,
                        target_found: true,
                        target_reason: None,
                        run_result: None,
                    })),
                ));
            }
        }
    }

    if tla_mutations.is_empty() {
        tla_slots.push((
            "tla-mutations:formal/tla".to_string(),
            Some(evaluate_formal_status(&FormalStatusInput {
                name: "tla-mutations:formal/tla",
                skill_dir_exists,
                missing_skill_reason: &missing_skill_reason,
                scripts_present: mutate_script_exists,
                skip_formal,
                target_found: false,
                target_reason: Some("No *.mutations files found in formal/tla"),
                run_result: None,
            })),
        ));
    } else {
        for mut_file in &tla_mutations {
            let name = format!("tla-mutations:{}", rel_path_string(repo_root, mut_file));
            if let Some(script_path) = mutate_script
                .as_ref()
                .filter(|_| !skip_formal && skill_dir_exists && mutate_script_exists && has_python3)
            {
                let slot_index = tla_slots.len();
                tla_slots.push((name.clone(), None));
                let mutation_count = count_mutations_in_file(mut_file);
                let script = script_path.to_string_lossy().into_owned();
                tasks.push(FormalExecTask {
                    bucket: FormalResultBucket::Tla,
                    slot_index,
                    order_key: next_order,
                    kind: FormalTaskKind::TlaMutation,
                    weight: 1,
                    estimated_work: mutation_count.max(1) * 2,
                    name,
                    program: "python3",
                    args: vec![script, mut_file.to_string_lossy().into_owned()],
                    timeout: DEFAULT_CMD_TIMEOUT,
                });
                next_order += 1;
            } else {
                tla_slots.push((
                    name.clone(),
                    Some(evaluate_formal_status(&FormalStatusInput {
                        name: &name,
                        skill_dir_exists,
                        missing_skill_reason: &missing_skill_reason,
                        scripts_present: mutate_script_exists,
                        skip_formal,
                        target_found: has_python3,
                        target_reason: Some("python3 not available on PATH for mutate.py"),
                        run_result: None,
                    })),
                ));
            }
        }
    }

    if !tasks.is_empty() {
        // Longest Processing Time first with backfilling so heavy mutation suites start at t=0
        // and any leftover permits immediately run smaller tasks instead of sitting idle.
        tasks.sort_by_key(|t| (Reverse(t.weight), Reverse(t.estimated_work), t.order_key));

        let kani_out: Vec<Mutex<Option<FormalCheckResult>>> =
            (0..kani_slots.len()).map(|_| Mutex::new(None)).collect();
        let tla_out: Vec<Mutex<Option<FormalCheckResult>>> =
            (0..tla_slots.len()).map(|_| Mutex::new(None)).collect();
        let pool = FormalPermitPool::new(budget);
        let env_ref = &runner_env;
        let missing_reason_ref = &missing_skill_reason;

        thread::scope(|s| {
            let mut handles = Vec::with_capacity(tasks.len());
            while let Some((task, guard)) = pool.acquire_next_fitting(&mut tasks, |t| t.weight) {
                let permits = guard.permits;
                let out_slot = match task.bucket {
                    FormalResultBucket::Kani => &kani_out[task.slot_index],
                    FormalResultBucket::Tla => &tla_out[task.slot_index],
                };
                handles.push(s.spawn(move || {
                    let _guard = guard;
                    let mut task_env = env_ref.clone();
                    // Enforce our bounded permit count so inherited env vars cannot oversubscribe CPU.
                    match task.kind {
                        FormalTaskKind::KaniCheck => {
                            task_env.insert("KANI_JOBS".to_string(), permits.to_string());
                        }
                        FormalTaskKind::KaniMutation => {
                            task_env.insert("FORMAL_MUTATE_JOBS".to_string(), permits.to_string());
                        }
                        FormalTaskKind::TlaMatrix => {
                            if budget > 1 {
                                task_env.insert("TLC_WORKERS".to_string(), "1".to_string());
                            }
                        }
                        FormalTaskKind::TlaMutation => {
                            if budget > 1 {
                                task_env.insert("TLC_WORKERS".to_string(), "1".to_string());
                                task_env.insert("FORMAL_MUTATE_JOBS".to_string(), "1".to_string());
                            }
                        }
                    }
                    let res =
                        run_command_sync(task.program, &task.args, repo_root, &task_env, task.timeout);
                    let evaluated = evaluate_formal_status(&FormalStatusInput {
                        name: &task.name,
                        skill_dir_exists,
                        missing_skill_reason: missing_reason_ref,
                        scripts_present: true,
                        skip_formal: false,
                        target_found: true,
                        target_reason: None,
                        run_result: Some(&res),
                    });
                    *out_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(evaluated);
                }));
            }
            for handle in handles {
                // Swallow thread panic here so the unfilled slot surfaces as an explicit FAIL item.
                let _ = handle.join();
            }
        });

        for (idx, (_, slot)) in kani_slots.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = kani_out[idx].lock().unwrap_or_else(|e| e.into_inner()).take();
            }
        }
        for (idx, (_, slot)) in tla_slots.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = tla_out[idx].lock().unwrap_or_else(|e| e.into_inner()).take();
            }
        }
    }

    let kani_results: Vec<FormalCheckResult> = kani_slots
        .into_iter()
        .map(|(name, res)| {
            res.unwrap_or_else(|| FormalCheckResult {
                name,
                status: "FAIL".to_string(),
                reason: "Formal check worker thread panicked unexpectedly".to_string(),
                summary: None,
                exit_code: None,
            })
        })
        .collect();
    let tla_results: Vec<FormalCheckResult> = tla_slots
        .into_iter()
        .map(|(name, res)| {
            res.unwrap_or_else(|| FormalCheckResult {
                name,
                status: "FAIL".to_string(),
                reason: "Formal check worker thread panicked unexpectedly".to_string(),
                summary: None,
                exit_code: None,
            })
        })
        .collect();

    let any_fail = kani_results
        .iter()
        .chain(tla_results.iter())
        .any(|c| c.status == "FAIL");
    let all_pass = kani_results
        .iter()
        .chain(tla_results.iter())
        .all(|c| c.status == "PASS");
    let status = if any_fail {
        "FAIL"
    } else if all_pass {
        "PASS"
    } else {
        "SKIPPED/UNAVAILABLE"
    };

    FormalChecksResult {
        status: status.to_string(),
        runner_configured: skill_dir_exists,
        discovered,
        kani: kani_results,
        tla: tla_results,
    }
}

#[cfg(test)]
mod formal_parallel_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Barrier;

    #[test]
    fn formal_permit_pool_clamps_zero_and_enforces_weighted_budget() {
        // Negative control: cap=0 clamps to 1 and serializes all workers.
        let serial = FormalPermitPool::new(0);
        let active_serial = AtomicUsize::new(0);
        let max_serial = AtomicUsize::new(0);
        thread::scope(|s| {
            for _ in 0..4 {
                let g = serial.acquire(3);
                s.spawn(|| {
                    let _g = g;
                    let cur = active_serial.fetch_add(1, Ordering::SeqCst) + 1;
                    max_serial.fetch_max(cur, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(10));
                    active_serial.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        assert_eq!(max_serial.load(Ordering::SeqCst), 1);

        // Positive control: cap=4 runs a weight-3 + weight-1 pair truly concurrently (Barrier)
        // and never exceeds total active weight 4 across additional queued tasks.
        let pool = FormalPermitPool::new(4);
        let pair_barrier = Barrier::new(2);
        let active_weight = AtomicUsize::new(0);
        let max_weight = AtomicUsize::new(0);
        thread::scope(|s| {
            let g3 = pool.acquire(3);
            let b = &pair_barrier;
            let aw = &active_weight;
            let mw = &max_weight;
            s.spawn(move || {
                let _g = g3;
                let cur = aw.fetch_add(3, Ordering::SeqCst) + 3;
                mw.fetch_max(cur, Ordering::SeqCst);
                b.wait();
                thread::sleep(Duration::from_millis(15));
                aw.fetch_sub(3, Ordering::SeqCst);
            });
            let g1 = pool.acquire(1);
            s.spawn(move || {
                let _g = g1;
                let cur = aw.fetch_add(1, Ordering::SeqCst) + 1;
                mw.fetch_max(cur, Ordering::SeqCst);
                b.wait();
                thread::sleep(Duration::from_millis(15));
                aw.fetch_sub(1, Ordering::SeqCst);
            });
            for w in [2usize, 1, 2] {
                let g = pool.acquire(w);
                s.spawn(move || {
                    let _g = g;
                    let cur = aw.fetch_add(w, Ordering::SeqCst) + w;
                    mw.fetch_max(cur, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(10));
                    aw.fetch_sub(w, Ordering::SeqCst);
                });
            }
        });
        assert_eq!(active_weight.load(Ordering::SeqCst), 0);
        assert_eq!(max_weight.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn formal_permit_pool_releases_permits_on_worker_panic() {
        let pool = FormalPermitPool::new(3);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = pool.acquire(3);
            panic!("simulated worker panic");
        }));
        assert!(panicked.is_err());
        // If permits were not released on unwind, this acquire would deadlock.
        let g = pool.acquire(3);
        drop(g);
    }

    #[test]
    fn formal_permit_pool_backfills_smaller_tasks_around_heavy_task() {
        // Under cap=4, queue [weight=3, weight=2, weight=1] must backfill weight=1 alongside
        // weight=3 instead of blocking on weight=2 and idling 1 permit.
        let pool = FormalPermitPool::new(4);
        let mut pending = vec![("heavy", 3usize), ("medium", 2usize), ("small", 1usize)];
        let pair_barrier = Barrier::new(2);
        let dispatched = Mutex::new(Vec::new());
        thread::scope(|s| {
            let mut handles = Vec::new();
            while let Some(((label, _), guard)) = pool.acquire_next_fitting(&mut pending, |&(_, w)| w)
            {
                dispatched.lock().unwrap().push(label);
                let b = &pair_barrier;
                handles.push(s.spawn(move || {
                    let _g = guard;
                    if label == "heavy" || label == "small" {
                        b.wait();
                    }
                    thread::sleep(Duration::from_millis(10));
                }));
            }
            for h in handles {
                h.join().expect("worker joined cleanly");
            }
        });
        assert_eq!(*dispatched.lock().unwrap(), vec!["heavy", "small", "medium"]);
    }

    #[test]
    fn count_mutations_in_file_counts_declared_blocks_accurately() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = std::env::temp_dir().join(format!(
            "l2-checker-mut-count-{}-{nanos}.mutations",
            std::process::id()
        ));
        fs::write(
            &tmp,
            "# comment\ntarget foo.rs\n\nmutation first\ndetects a\n\n  mutation second\nnot_a_mutation\n",
        )
        .expect("write temp mutations file");
        assert_eq!(count_mutations_in_file(&tmp), 2);
        let _ = fs::remove_file(&tmp);
        assert_eq!(count_mutations_in_file(&tmp), 0);
    }
}
