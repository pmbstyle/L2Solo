//! Command-line argument parsing for `l2-base-c4-verifier`.

use std::path::{Path, PathBuf};

/// Parsed CLI options for `l2-base-c4-verifier`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliOptions {
    pub mode: String,
    pub json: bool,
    pub selftest: bool,
    pub skip_live: bool,
    pub skip_formal: bool,
    pub out: Option<PathBuf>,
    pub help: bool,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            mode: "report".to_string(),
            json: false,
            selftest: false,
            skip_live: false,
            skip_formal: false,
            out: None,
            help: false,
        }
    }
}

fn resolve_path_against(cwd: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

/// Parses CLI arguments (excluding argv[0]), matching `scripts/verify-base-c4.mjs` semantics.
pub fn parse_args<I, S>(args: I, cwd: &Path) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut opts = CliOptions::default();
    let mut iter = args.into_iter();
    while let Some(raw_arg) = iter.next() {
        let arg = raw_arg.as_ref();
        match arg {
            "--report" => opts.mode = "report".to_string(),
            "--json" => opts.json = true,
            "--selftest" => opts.selftest = true,
            "--skip-live" => opts.skip_live = true,
            "--skip-formal" => opts.skip_formal = true,
            "--out" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "Missing file path for --out".to_string())?;
                let val = value.as_ref();
                if val.trim().is_empty() {
                    return Err("Empty file path for --out".to_string());
                }
                opts.out = Some(resolve_path_against(cwd, val));
            }
            "-h" | "--help" => opts.help = true,
            other => return Err(format!("Unknown option: {other}")),
        }
    }
    Ok(opts)
}

/// Returns CLI usage text.
pub fn help_text() -> &'static str {
    "Usage: l2-base-c4-verifier [options]\n\
     \x20 --report       Human-readable summary report (default)\n\
     \x20 --json         Print machine-readable JSON report to stdout\n\
     \x20 --selftest     Run pure unit self-tests (positive + negative controls, no cargo/live server)\n\
     \x20 --skip-live    Skip isolated --no-default-features live /observer/api/perf probe\n\
     \x20 --skip-formal  Skip Lean, Kani, and TLA+ execution (reported as SKIPPED/UNAVAILABLE)\n\
     \x20 --out <file>   Write JSON report to <file>\n\
     \x20 -h, --help     Show this help\n"
}
