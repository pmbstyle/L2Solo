//! JSON and human-readable report formatting for `l2-base-c4-verifier`.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::c4_map::CompletenessMapSummary;
use crate::checker::{
    BuildCheckResult, FormalCheckResult, FormalChecksResult, Pillar1Result, BOT_CRATES,
};
use crate::perf::LivePerfResult;
use crate::registry::{RegistryValidation, SubsystemEntry};

/// CLI options recorded in the JSON report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportOptions {
    pub skip_live: bool,
    pub skip_formal: bool,
}

/// Pillar 3 aggregate (registry validation + 8-group registry + isolated live perf probe).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pillar3 {
    pub registry_validation: RegistryValidation,
    pub subsystems: Vec<SubsystemEntry>,
    pub live_perf: LivePerfResult,
}

/// All verification pillars combined.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pillars {
    pub build: BuildCheckResult,
    pub pillar1: Pillar1Result,
    pub formal: FormalChecksResult,
    pub pillar3: Pillar3,
}

/// Top-level JSON report matching `schemaVersion: 1`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FullReport {
    pub schema_version: u32,
    pub generated_at: String,
    pub overall_status: String,
    pub options: ReportOptions,
    pub pillars: Pillars,
    pub completeness_map: CompletenessMapSummary,
}

/// Formats an optional latency in milliseconds to 3 decimals, or `"n/a"` if absent/non-finite.
pub fn fmt_ms(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{v:.3}"),
        _ => "n/a".to_string(),
    }
}

/// Summarizes a formal check group (`FAIL` > all `PASS` > `SKIPPED/UNAVAILABLE`).
pub fn summarize_formal_group(items: &[FormalCheckResult]) -> &'static str {
    if items.iter().any(|i| i.status == "FAIL") {
        "FAIL"
    } else if !items.is_empty() && items.iter().all(|i| i.status == "PASS") {
        "PASS"
    } else {
        "SKIPPED/UNAVAILABLE"
    }
}

/// Formats current UTC time as ISO-8601 (`YYYY-MM-DDTHH:MM:SS.mmmZ`) without extra dependencies.
pub fn iso_timestamp_now() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let total_secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Formats a human-readable summary report matching `scripts/verify-base-c4.mjs`.
pub fn format_human_report(report: &FullReport) -> String {
    let mut lines = vec![
        "Layer 1 — Base C4 Game Verification Report (0 bots)".to_string(),
        "====================================================".to_string(),
        format!("Overall: {}", report.overall_status),
        String::new(),
    ];

    let build = &report.pillars.build;
    let verifier_ok = build
        .verifier_bot_crate_check
        .as_ref()
        .is_none_or(|c| c.ok);
    let build_details = if build.bot_crate_check.ok && verifier_ok {
        format!(
            "0/{} bot crates linked (--no-default-features)",
            BOT_CRATES.len()
        )
    } else if !build.bot_crate_check.leaked_crates.is_empty() {
        format!("LEAKED: {}", build.bot_crate_check.leaked_crates.join(", "))
    } else {
        build
            .error
            .clone()
            .unwrap_or_else(|| "build or dependency check failed".to_string())
    };

    let conf = &report.pillars.pillar1.conformance;
    let mut conf_parts = Vec::new();
    if let Some(total) = conf.total {
        conf_parts.push(format!(
            "{} pass / {} fail / {} unsupported / {} not-executed (of {total})",
            conf.pass, conf.fail, conf.unsupported_count, conf.not_executed_count
        ));
    }
    if !conf.ok && !conf.errors.is_empty() {
        conf_parts.push(format!("ERRORS: {}", conf.errors.join("; ")));
    }

    let live_perf = &report.pillars.pillar3.live_perf;
    let mut live_parts = Vec::new();
    if let Some(metrics) = &live_perf.metrics {
        let bots_str = metrics
            .bots_count
            .map_or_else(|| "n/a".to_string(), |v| v.to_string());
        let ticks_str = metrics
            .tick_count
            .map_or_else(|| "n/a".to_string(), |v| v.to_string());
        live_parts.push(format!(
            "bots={bots_str}, ticks={ticks_str}, avg={}ms, p95={}ms, max={}ms",
            fmt_ms(metrics.avg_ms),
            fmt_ms(metrics.p95_ms),
            fmt_ms(metrics.max_ms)
        ));
    }
    if live_perf.status == "FAIL" && !live_perf.errors.is_empty() {
        live_parts.push(format!("ERRORS: {}", live_perf.errors.join("; ")));
    } else if live_perf.metrics.is_none() {
        if let Some(reason) = &live_perf.reason {
            live_parts.push(reason.clone());
        } else {
            live_parts.push(live_perf.errors.join("; "));
        }
    }

    let reg_val = &report.pillars.pillar3.registry_validation;
    let mut reg_parts = vec![format!(
        "{} groups (verified={}, partial={}, unchecked={})",
        reg_val.counts.total,
        reg_val.counts.verified,
        reg_val.counts.partial,
        reg_val.counts.unchecked
    )];
    if !reg_val.ok && !reg_val.errors.is_empty() {
        reg_parts.push(format!("ERRORS: {}", reg_val.errors.join("; ")));
    }

    let aeneas_details = report
        .pillars
        .pillar1
        .aeneas
        .iter()
        .map(|c| format!("{}={}", c.name, c.status))
        .collect::<Vec<_>>()
        .join(", ");
    let kani_details = report
        .pillars
        .formal
        .kani
        .iter()
        .map(|c| format!("{}={}", c.name, c.status))
        .collect::<Vec<_>>()
        .join(", ");
    let tla_details = report
        .pillars
        .formal
        .tla
        .iter()
        .map(|c| format!("{}={}", c.name, c.status))
        .collect::<Vec<_>>()
        .join(", ");

    let rows = vec![
        (
            "Pillar 0 (Build & Deps)",
            build.status.as_str(),
            build_details,
        ),
        (
            "Pillar 1 (Conformance)",
            if conf.ok { "PASS" } else { "FAIL" },
            conf_parts.join("; "),
        ),
        (
            "Pillar 1 (Lean c4-spec)",
            report.pillars.pillar1.lean.status.as_str(),
            report.pillars.pillar1.lean.reason.clone(),
        ),
        (
            "Pillar 1 (Lean c4-ref)",
            report.pillars.pillar1.refinement.status.as_str(),
            report.pillars.pillar1.refinement.reason.clone(),
        ),
        (
            "Pillar 1 (Lean Aeneas)",
            summarize_formal_group(&report.pillars.pillar1.aeneas),
            aeneas_details,
        ),
        (
            "Pillar 2 (Kani Protocol)",
            summarize_formal_group(&report.pillars.formal.kani),
            kani_details,
        ),
        (
            "Pillar 4 (TLA+ Races)",
            summarize_formal_group(&report.pillars.formal.tla),
            tla_details,
        ),
        (
            "Pillar 3 (Registry)",
            if reg_val.ok { "PASS" } else { "FAIL" },
            reg_parts.join("; "),
        ),
        (
            "Pillar 3 (Live Perf)",
            live_perf.status.as_str(),
            live_parts.join("; "),
        ),
    ];

    let col1 = rows.iter().map(|r| r.0.len()).max().unwrap_or(6).max(6);
    let col2 = rows.iter().map(|r| r.1.len()).max().unwrap_or(6).max(6);
    lines.push(format!("{:<col1$}  {:<col2$}  Details", "Check", "Status"));
    lines.push(format!(
        "{}  {}  -------",
        "-".repeat(col1),
        "-".repeat(col2)
    ));
    for (label, status, details) in rows {
        lines.push(format!("{label:<col1$}  {status:<col2$}  {details}"));
    }

    lines.push(String::new());
    let rw = &conf.runtime_wiring;
    lines.push(format!(
        "Conformance Blocking: {} ({} rules; runtimeWired={}, coreOnly={}, dataOnly={})",
        if conf.blocking_pass { "PASS" } else { "FAIL" },
        conf.blocking_rules,
        rw.runtime_wired,
        rw.core_only,
        rw.data_only
    ));
    if let Some(pct) = conf.union_coverage_pct {
        lines.push(format!("Oracle Vector Union Coverage: {pct}%"));
    }
    if !conf.failed_rules.is_empty() {
        lines.push(format!(
            "Advisory failed ({}): {}",
            conf.fail,
            conf.failed_rules.join(", ")
        ));
    }
    lines.push(format!(
        "Remaining unsupported ({}): {}",
        conf.unsupported_count,
        conf.unsupported_rules.join(", ")
    ));
    lines.push(format!(
        "Remaining not-executed ({}): {}",
        conf.not_executed_count,
        conf.not_executed_rules.join(", ")
    ));

    lines.push(String::new());
    let cm = &report.completeness_map;
    lines.push(format!(
        "C4 Completeness Map:     c4ParityComplete={}, e2eReadiness={:.1}% ({}/{} green; red={}, stub={}, smoke={}, blind={}, jsDebt={})",
        cm.c4_parity_complete,
        cm.e2e_readiness_pct,
        cm.verified_e2e_green,
        cm.total_contracts,
        cm.oracle_ready_red,
        cm.stub_bypassable,
        cm.smoke_only,
        cm.blind,
        cm.remaining_js_scripts_count,
    ));

    lines.push(String::new());
    lines.push("Base C4 Subsystem Registry (8 groups):".to_string());
    for group in &report.pillars.pillar3.subsystems {
        let issue_str = if group.open_issues.is_empty() {
            String::new()
        } else {
            format!(" [issues: {}]", group.open_issues.join(", "))
        };
        lines.push(format!(
            "  - [{}] {}: {}{}",
            group.status, group.id, group.title, issue_str
        ));
        lines.push(format!("      oracles: {}", group.live_oracles.join(", ")));
        for gap in &group.gaps {
            lines.push(format!("      gap: {gap}"));
        }
    }

    let mut out = lines.join("\n");
    out.push('\n');
    out
}
