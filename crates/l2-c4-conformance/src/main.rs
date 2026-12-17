#![forbid(unsafe_code)]
#![allow(unused_crate_dependencies)]
//! C4 conformance runner: executes oracle vectors against registered Rust
//! adapter functions and writes a machine-readable result report.
//!
//! Usage (from `server/`):
//!   cargo run -q -p l2-c4-conformance -- [--vectors <dir>] [--out <file>] [--list-supported] [--rule <id>] [--strict]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use l2_c4_conformance::adapters::adapter_for;
use l2_c4_conformance::Outcome;
use serde_json::{json, Map, Value};

struct RuleStats {
    vectors: u64,
    executed: u64,
    pass: u64,
    fail: u64,
    unsupported: u64,
}

impl Default for RuleStats {
    fn default() -> Self {
        Self { vectors: 0, executed: 0, pass: 0, fail: 0, unsupported: 0 }
    }
}

impl RuleStats {
    /// Vectors that produced an executable verdict (pass or fail).
    /// `executed` counts every vector handed to an adapter (including
    /// `Unsupported` outcomes); `supported` excludes unsupported shapes.
    fn supported(&self) -> u64 {
        self.pass + self.fail
    }
}

fn main() -> ExitCode {
    let mut vectors_dir = PathBuf::from("verification/c4/oracle-vectors");
    let mut out: Option<PathBuf> = None;
    let mut list_supported = false;
    let mut only_rule: Option<String> = None;
    let mut strict = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--vectors" => {
                vectors_dir = PathBuf::from(args.next().expect("--vectors needs a path"));
            }
            "--out" => out = Some(PathBuf::from(args.next().expect("--out needs a path"))),
            "--list-supported" => list_supported = true,
            "--rule" => only_rule = Some(args.next().expect("--rule needs a rule id")),
            "--strict" => strict = true,
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::from(2);
            }
        }
    }

    let mut files: Vec<PathBuf> = match fs::read_dir(&vectors_dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect(),
        Err(err) => {
            eprintln!("cannot read vectors dir {}: {err}", vectors_dir.display());
            return ExitCode::from(2);
        }
    };
    files.sort();

    // (rule, vector file, vector id, inputs, expected) collected once so both
    // the list and execute modes share the same inventory logic.
    let mut per_rule: BTreeMap<String, RuleStats> = BTreeMap::new();
    let mut failures: Vec<Value> = Vec::new();
    let mut unsupported: Vec<Value> = Vec::new();
    let mut supported_rules: Vec<String> = Vec::new();
    let mut file_count = 0u64;

    for path in &files {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(err) => {
                eprintln!("read {}: {err}", path.display());
                return ExitCode::from(2);
            }
        };
        let doc: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(err) => {
                eprintln!("parse {}: {err}", path.display());
                return ExitCode::from(2);
            }
        };
        let Some(vectors) = doc.get("vectors").and_then(Value::as_array) else {
            continue;
        };
        file_count += 1;
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("<unknown>").to_string();
        for vector in vectors {
            // counted per-rule below
            let rule = vector.get("ruleId").and_then(Value::as_str).unwrap_or("<missing>").to_string();
            let vector_id = vector.get("id").and_then(Value::as_str).unwrap_or("<missing>").to_string();
            let stats = per_rule.entry(rule.clone()).or_default();
            stats.vectors += 1;
            if let Some(filter) = &only_rule {
                if filter != &rule {
                    continue;
                }
            }
            let Some(adapter) = adapter_for(&rule) else {
                continue;
            };
            if list_supported {
                if !supported_rules.contains(&rule) {
                    supported_rules.push(rule.clone());
                }
                continue;
            }
            stats.executed += 1;
            match adapter(vector) {
                Outcome::Pass => stats.pass += 1,
                Outcome::Fail(message) => {
                    stats.fail += 1;
                    failures.push(json!({
                        "ruleId": rule,
                        "vectorId": vector_id,
                        "file": file_name,
                        "message": message,
                        "inputs": vector.get("inputs").cloned().unwrap_or(Value::Null),
                        "expected": vector.get("expected").cloned().unwrap_or(Value::Null),
                    }));
                }
                Outcome::Unsupported(message) => {
                    stats.unsupported += 1;
                    unsupported.push(json!({
                        "ruleId": rule,
                        "vectorId": vector_id,
                        "file": file_name,
                        "message": message,
                    }));
                }
            }
        }
    }

    if list_supported {
        let payload = json!({
            "schemaVersion": 1,
            "tool": "l2-c4-conformance",
            "rules": supported_rules,
        });
        println!("{}", serde_json::to_string_pretty(&payload).unwrap());
        return ExitCode::SUCCESS;
    }

    let mut rules_json: Vec<Value> = Vec::new();
    let mut totals = RuleStats::default();
    for (rule, s) in &per_rule {
        let mut row = Map::new();
        row.insert("ruleId".into(), json!(rule));
        row.insert("vectors".into(), json!(s.vectors));
        row.insert("executed".into(), json!(s.executed));
        row.insert("supported".into(), json!(s.supported()));
        row.insert("pass".into(), json!(s.pass));
        row.insert("fail".into(), json!(s.fail));
        row.insert("unsupported".into(), json!(s.unsupported));
        row.insert("hasAdapter".into(), json!(adapter_for(rule).is_some()));
        rules_json.push(Value::Object(row));
        totals.vectors += s.vectors;
        totals.executed += s.executed;
        totals.pass += s.pass;
        totals.fail += s.fail;
        totals.unsupported += s.unsupported;
    }
    let rules_with_adapter = rules_json
        .iter()
        .filter(|r| r.get("hasAdapter").and_then(Value::as_bool) == Some(true))
        .count();
    let rules_with_adapter_execution = rules_json
        .iter()
        .filter(|r| {
            r.get("hasAdapter").and_then(Value::as_bool) == Some(true)
                && r.get("supported").and_then(Value::as_u64).unwrap_or(0) > 0
        })
        .count();
    let payload = json!({
        "schemaVersion": 1,
        "tool": "l2-c4-conformance",
        "vectorsDir": "verification/c4/oracle-vectors",
        "files": file_count,
        "totals": {
            "rules": per_rule.len(),
            "rulesWithAdapter": rules_with_adapter,
            "rulesWithAdapterExecution": rules_with_adapter_execution,
            "vectors": totals.vectors,
            "executed": totals.executed,
            "supported": totals.supported(),
            "pass": totals.pass,
            "fail": totals.fail,
            "unsupported": totals.unsupported,
        },
        "rules": rules_json,
        "failures": failures,
        "unsupported": unsupported,
    });
    let serialized = serde_json::to_string_pretty(&payload).unwrap();
    if let Some(path) = &out {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(err) = fs::write(path, &serialized) {
            eprintln!("write {}: {err}", path.display());
            return ExitCode::from(2);
        }
        println!(
            "wrote {} ({} rules, {} vectors handled, {} with verdict: {} pass, {} fail, {} unsupported)",
            path.display(),
            per_rule.len(),
            totals.executed,
            totals.supported(),
            totals.pass,
            totals.fail,
            totals.unsupported
        );
    } else {
        println!("{serialized}");
    }
    if strict && totals.fail > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

#[allow(dead_code)]
fn _assert_path(_p: &Path) {}
