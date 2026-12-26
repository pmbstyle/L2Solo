#![forbid(unsafe_code)]
#![allow(unused_crate_dependencies)]
//! C4 conformance suite CLI:
//!   - Default mode (oracle-vector adapter runner):
//!       `l2-c4-conformance [--vectors <dir>] [--out <file>] [--list-supported] [--rule <id>] [--strict]`
//!   - Subcommands (native Rust ports of verification/c4/conformance/*.mjs):
//!       `l2-c4-conformance run [--advisory|--write|--check|--blocking] [--skip-tests] [--skip-adapters] [--target-dir <dir>]`
//!       `l2-c4-conformance mapping --write|--check [--adapters-file <json>]`
//!       `l2-c4-conformance report --write|--check [path overrides]`
//!       `l2-c4-conformance check-runtime-wiring [--check|--selftest|--summary] [path overrides]`

use std::path::PathBuf;
use std::process::ExitCode;

use l2_c4_conformance::json_util::resolve_repo_root;
use l2_c4_conformance::{list_supported_json, mapping, report, run_adapters_to_file, runner, runtime_wiring};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = args.first().map(String::as_str) {
        if matches!(first, "run" | "mapping" | "report" | "check-runtime-wiring") {
            let repo_root = match resolve_repo_root() {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    return ExitCode::from(2);
                }
            };
            let rest = &args[1..];
            let code = match first {
                "run" => runner::cli(&repo_root, rest),
                "mapping" => mapping::cli(&repo_root, rest),
                "report" => report::cli(&repo_root, rest),
                "check-runtime-wiring" => runtime_wiring::cli(&repo_root, rest),
                _ => 2,
            };
            return ExitCode::from(code);
        }
    }

    let mut vectors_dir = PathBuf::from("verification/c4/oracle-vectors");
    let mut out: Option<PathBuf> = None;
    let mut list_supported = false;
    let mut only_rule: Option<String> = None;
    let mut strict = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--vectors" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("--vectors needs a path");
                    return ExitCode::from(2);
                };
                vectors_dir = PathBuf::from(val);
                i += 1;
            }
            "--out" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("--out needs a path");
                    return ExitCode::from(2);
                };
                out = Some(PathBuf::from(val));
                i += 1;
            }
            "--list-supported" => list_supported = true,
            "--rule" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("--rule needs a rule id");
                    return ExitCode::from(2);
                };
                only_rule = Some(val.clone());
                i += 1;
            }
            "--strict" => strict = true,
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    if list_supported {
        return match list_supported_json(&vectors_dir) {
            Ok(serialized) => {
                println!("{serialized}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::from(2)
            }
        };
    }

    if let Some(ref out_path) = out {
        return match run_adapters_to_file(&vectors_dir, out_path, only_rule.as_deref(), strict) {
            Ok(summary) => {
                println!(
                    "wrote {} ({} rules, {} vectors handled, {} with verdict: {} pass, {} fail, {} unsupported)",
                    out_path.display(),
                    summary.rules,
                    summary.executed,
                    summary.supported,
                    summary.pass,
                    summary.fail,
                    summary.unsupported
                );
                if strict && summary.fail > 0 {
                    ExitCode::from(1)
                } else {
                    ExitCode::SUCCESS
                }
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::from(2)
            }
        };
    }

    match l2_c4_conformance::run_adapters(&vectors_dir, only_rule.as_deref()) {
        Ok((serialized, summary)) => {
            println!("{serialized}");
            if strict && summary.fail > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(2)
        }
    }
}
