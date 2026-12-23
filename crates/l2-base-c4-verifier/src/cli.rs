//! Command-line argument parsing for `l2-base-c4-verifier`.

use std::path::{Path, PathBuf};

/// Selectable live TCP smoke suite for `--ci-smoke`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmokeSuite {
    All,
    Exp,
    PartyTrade,
    NoBots,
    DeathQuest,
    Echelon2,
    E2e,
    NpcDialog,
}

impl SmokeSuite {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "all" => Ok(Self::All),
            "exp" => Ok(Self::Exp),
            "party-trade" => Ok(Self::PartyTrade),
            "no-bots" => Ok(Self::NoBots),
            "death-quest" => Ok(Self::DeathQuest),
            "echelon2" => Ok(Self::Echelon2),
            "e2e" => Ok(Self::E2e),
            "npc-dialog" => Ok(Self::NpcDialog),
            other => Err(format!(
                "Invalid --suite '{other}' (expected one of: all, exp, party-trade, no-bots, death-quest, echelon2, e2e, npc-dialog)"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Exp => "exp",
            Self::PartyTrade => "party-trade",
            Self::NoBots => "no-bots",
            Self::DeathQuest => "death-quest",
            Self::Echelon2 => "echelon2",
            Self::E2e => "e2e",
            Self::NpcDialog => "npc-dialog",
        }
    }
}

/// Selectable diagnostic Layer 1 oracle module for `--module`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OracleModuleName {
    LobbyRelog,
    TownNpcs,
    CombatAiPets,
    ClansEconomyEndgame,
}

impl OracleModuleName {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "lobby_relog" => Ok(Self::LobbyRelog),
            "town_npcs" => Ok(Self::TownNpcs),
            "combat_ai_pets" => Ok(Self::CombatAiPets),
            "clans_economy_endgame" => Ok(Self::ClansEconomyEndgame),
            other => Err(format!(
                "Invalid --module '{other}' (expected one of: lobby_relog, town_npcs, combat_ai_pets, clans_economy_endgame)"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::LobbyRelog => "lobby_relog",
            Self::TownNpcs => "town_npcs",
            Self::CombatAiPets => "combat_ai_pets",
            Self::ClansEconomyEndgame => "clans_economy_endgame",
        }
    }
}

/// Maximum accepted `--timeout-ms` (5 minutes) to prevent absurd waits or overflow.
pub const MAX_TIMEOUT_MS: u64 = 300_000;

/// Parsed CLI options for `l2-base-c4-verifier`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliOptions {
    pub mode: String,
    pub json: bool,
    pub selftest: bool,
    pub ci_guard: bool,
    pub clippy_diff: bool,
    pub base_ref: String,
    pub ci_smoke: bool,
    pub strict: bool,
    pub module: Option<OracleModuleName>,
    pub binary: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub timeout_ms: u64,
    pub suite: SmokeSuite,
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
            ci_guard: false,
            clippy_diff: false,
            base_ref: "upstream/develop".to_string(),
            ci_smoke: false,
            strict: false,
            module: None,
            binary: None,
            data_dir: None,
            timeout_ms: 6000,
            suite: SmokeSuite::All,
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

fn take_non_empty_path<I, S>(
    iter: &mut I,
    flag: &str,
    cwd: &Path,
) -> Result<PathBuf, String>
where
    I: Iterator<Item = S>,
    S: AsRef<str>,
{
    let value = iter
        .next()
        .ok_or_else(|| format!("Missing file path for {flag}"))?;
    let val = value.as_ref();
    if val.trim().is_empty() {
        return Err(format!("Empty file path for {flag}"));
    }
    Ok(resolve_path_against(cwd, val))
}

/// Parses CLI arguments (excluding argv[0]), matching `scripts/verify-base-c4.mjs` semantics.
pub fn parse_args<I, S>(args: I, cwd: &Path) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut opts = CliOptions::default();
    let mut saw_base = false;
    let mut saw_suite = false;
    let mut iter = args.into_iter();
    while let Some(raw_arg) = iter.next() {
        let arg = raw_arg.as_ref();
        match arg {
            "--report" => opts.mode = "report".to_string(),
            "--json" => opts.json = true,
            "--selftest" => opts.selftest = true,
            "--ci-guard" => {
                opts.ci_guard = true;
                opts.mode = "ci-guard".to_string();
            }
            "--clippy-diff" => {
                opts.clippy_diff = true;
                opts.mode = "clippy-diff".to_string();
            }
            "--base" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "Missing git ref for --base".to_string())?;
                let val = value.as_ref().trim();
                if val.is_empty() || val.starts_with('-') {
                    return Err("Invalid git ref for --base".to_string());
                }
                opts.base_ref = val.to_string();
                saw_base = true;
            }
            "--ci-smoke" => {
                opts.ci_smoke = true;
                opts.mode = "ci-smoke".to_string();
            }
            "--strict" => {
                opts.strict = true;
                opts.mode = "strict".to_string();
            }
            "--module" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing value for --module".to_string())?;
                opts.module = Some(OracleModuleName::parse(raw.as_ref())?);
                opts.mode = "module".to_string();
            }
            "--binary" => {
                opts.binary = Some(take_non_empty_path(&mut iter, "--binary", cwd)?);
            }
            "--data-dir" => {
                opts.data_dir = Some(take_non_empty_path(&mut iter, "--data-dir", cwd)?);
            }
            "--timeout-ms" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing value for --timeout-ms".to_string())?;
                let parsed = raw
                    .as_ref()
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| format!("Invalid --timeout-ms: '{}'", raw.as_ref()))?;
                if !(500..=MAX_TIMEOUT_MS).contains(&parsed) {
                    return Err(format!(
                        "Invalid --timeout-ms: {parsed} (must be between 500 and {MAX_TIMEOUT_MS})"
                    ));
                }
                opts.timeout_ms = parsed;
            }
            "--suite" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing value for --suite".to_string())?;
                opts.suite = SmokeSuite::parse(raw.as_ref())?;
                saw_suite = true;
            }
            "--skip-live" => opts.skip_live = true,
            "--skip-formal" => opts.skip_formal = true,
            "--out" => {
                opts.out = Some(take_non_empty_path(&mut iter, "--out", cwd)?);
            }
            "-h" | "--help" => opts.help = true,
            other => return Err(format!("Unknown option: {other}")),
        }
    }
    let active_modes = usize::from(opts.selftest)
        + usize::from(opts.ci_smoke)
        + usize::from(opts.ci_guard)
        + usize::from(opts.clippy_diff)
        + usize::from(opts.strict)
        + usize::from(opts.module.is_some());
    if !opts.help {
        if active_modes > 1 {
            return Err(
                "--selftest, --ci-smoke, --ci-guard, --clippy-diff, --strict, and --module are mutually exclusive modes"
                    .to_string(),
            );
        }
        if saw_base && !opts.clippy_diff {
            return Err("--base requires --clippy-diff".to_string());
        }
        if opts.ci_smoke && opts.binary.is_none() {
            return Err("--ci-smoke requires --binary <path>".to_string());
        }
        if opts.strict && opts.binary.is_some() {
            return Err(
                "--strict does not accept --binary <path>: it must build l2-server --no-default-features --locked from the workspace to guarantee 0/13 bot crates"
                    .to_string(),
            );
        }
        if opts.strict && saw_suite {
            return Err(
                "--strict always runs all 4 oracle modules and does not accept --suite <name>"
                    .to_string(),
            );
        }
        if opts.module.is_some() && saw_suite {
            return Err(
                "--module runs a single diagnostic oracle module and does not accept --suite <name>"
                    .to_string(),
            );
        }
    }
    Ok(opts)
}

/// Returns CLI usage text.
pub fn help_text() -> &'static str {
    "Usage: l2-base-c4-verifier [options]\n\
     \x20 --report                Human-readable summary report (default)\n\
     \x20 --json                  Print machine-readable JSON report to stdout\n\
     \x20 --selftest              Run pure unit self-tests (positive + negative controls, no cargo/live server)\n\
     \x20 --ci-guard              Run L2Solo domain static Rust lint + unused-dependency audit across all crates\n\
     \x20 --clippy-diff           Run diff-scoped cargo clippy regression guard against --base <ref>\n\
     \x20 --base <git-ref>        Base git ref for --clippy-diff (default: upstream/develop)\n\
     \x20 --ci-smoke              Run live TCP base-game smoke suite(s) against an isolated l2-server\n\
     \x20 --strict                Run strict 4-pillar Base C4 judge incl. all 4 live TCP oracles (exit 1 on any red/skipped)\n\
     \x20 --module <name>         Diagnostic single oracle module: lobby_relog|town_npcs|combat_ai_pets|clans_economy_endgame (disallowed with --strict)\n\
     \x20 --binary <path>         Path to native l2-server binary (required with --ci-smoke; optional with --module; disallowed with --strict)\n\
     \x20 --data-dir <path>       Static C4 data directory (default: <repo>/data)\n\
     \x20 --timeout-ms <ms>       Client packet timeout in ms (default: 6000, range: 500..=300000)\n\
     \x20 --suite <name>          Smoke suite: all|exp|party-trade|no-bots|death-quest|echelon2|e2e|npc-dialog\n\
     \x20 --skip-live             Skip isolated --no-default-features live /observer/api/perf probe\n\
     \x20 --skip-formal           Skip Lean, Kani, and TLA+ execution (reported as SKIPPED/UNAVAILABLE)\n\
     \x20 --out <file>            Write JSON report to <file>\n\
     \x20 -h, --help              Show this help\n"
}
