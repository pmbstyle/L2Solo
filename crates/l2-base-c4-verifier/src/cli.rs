//! Command-line argument parsing for `l2-base-c4-verifier`.

use std::path::{Path, PathBuf};

use crate::c4_map::DomainId;
use crate::server_harness::{parse_host_port, ExternalEndpoints};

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
    C4ServicesWorld,
    C4CombatSkills,
    C4PartyPetsAi,
    C4EndgameSystems,
    TrueC4Tcp,
    ExhaustiveSweeps,
}

impl OracleModuleName {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "lobby_relog" => Ok(Self::LobbyRelog),
            "town_npcs" => Ok(Self::TownNpcs),
            "combat_ai_pets" => Ok(Self::CombatAiPets),
            "clans_economy_endgame" => Ok(Self::ClansEconomyEndgame),
            "c4_services_world" => Ok(Self::C4ServicesWorld),
            "c4_combat_skills" => Ok(Self::C4CombatSkills),
            "c4_party_pets_ai" => Ok(Self::C4PartyPetsAi),
            "c4_endgame_systems" => Ok(Self::C4EndgameSystems),
            "true_c4_tcp" => Ok(Self::TrueC4Tcp),
            "exhaustive_sweeps" => Ok(Self::ExhaustiveSweeps),
            other => Err(format!(
                "Invalid --module '{other}' (expected one of: lobby_relog, town_npcs, combat_ai_pets, clans_economy_endgame, c4_services_world, c4_combat_skills, c4_party_pets_ai, c4_endgame_systems, true_c4_tcp, exhaustive_sweeps)"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::LobbyRelog => "lobby_relog",
            Self::TownNpcs => "town_npcs",
            Self::CombatAiPets => "combat_ai_pets",
            Self::ClansEconomyEndgame => "clans_economy_endgame",
            Self::C4ServicesWorld => "c4_services_world",
            Self::C4CombatSkills => "c4_combat_skills",
            Self::C4PartyPetsAi => "c4_party_pets_ai",
            Self::C4EndgameSystems => "c4_endgame_systems",
            Self::TrueC4Tcp => "true_c4_tcp",
            Self::ExhaustiveSweeps => "exhaustive_sweeps",
        }
    }

    /// Returns whether this module honors `--check <substring>` filtering.
    pub fn supports_check_filter(self) -> bool {
        matches!(
            self,
            Self::LobbyRelog
                | Self::ClansEconomyEndgame
                | Self::CombatAiPets
                | Self::C4CombatSkills
                | Self::C4ServicesWorld
                | Self::C4PartyPetsAi
                | Self::C4EndgameSystems
                | Self::TrueC4Tcp
                | Self::ExhaustiveSweeps
        )
    }
}

/// Maximum accepted `--timeout-ms` (5 minutes) to prevent absurd waits or overflow.
pub const MAX_TIMEOUT_MS: u64 = 300_000;
/// Default simultaneous live `l2-server` child processes across parallel oracle shards/modules.
pub const DEFAULT_ORACLE_JOBS: usize = 6;
/// Maximum accepted `--jobs` concurrency limit.
pub const MAX_ORACLE_JOBS: usize = 12;

/// Parsed CLI options for `l2-base-c4-verifier`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliOptions {
    pub mode: String,
    pub json: bool,
    pub selftest: bool,
    pub map: bool,
    pub domain: Option<DomainId>,
    pub ci_guard: bool,
    pub clippy_diff: bool,
    pub check_tables: bool,
    pub tables_strict: bool,
    pub check_syntax: bool,
    pub f64_parity_probe: bool,
    pub check_ci_workflows: bool,
    pub check_pr_issue_tokens: bool,
    pub c4_depth_matrix: bool,
    pub c4_economy_no_arbitrage: bool,
    pub c4_item_integrity: bool,
    pub c4_d2_reconciliation: bool,
    pub c4_crosscutting_catalog: bool,
    pub c4_reference_status: bool,
    pub c4_runtime_target_matrix: bool,
    pub c4_true_audit: bool,
    pub dump_catalog: Option<PathBuf>,
    pub eval_formulas: bool,
    pub input_file: Option<PathBuf>,
    pub c4_check: bool,
    pub write_output: bool,
    pub emit_baseline: bool,
    pub dump_counts: bool,
    pub root_dir: Option<PathBuf>,
    pub event_file: Option<PathBuf>,
    pub body_file: Option<PathBuf>,
    pub body_text: Option<String>,
    pub commits_file: Option<PathBuf>,
    pub title_text: Option<String>,
    pub fork_repo: Option<String>,
    pub quiet: bool,
    pub base_ref: String,
    pub ci_smoke: bool,
    pub strict: bool,
    pub module: Option<OracleModuleName>,
    pub check_filter: Option<String>,
    pub jobs: usize,
    pub binary: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub external_auth_addr: Option<String>,
    pub external_game_addr: Option<String>,
    pub external_db_path: Option<PathBuf>,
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
            map: false,
            domain: None,
            ci_guard: false,
            clippy_diff: false,
            check_tables: false,
            tables_strict: false,
            check_syntax: false,
            f64_parity_probe: false,
            check_ci_workflows: false,
            check_pr_issue_tokens: false,
            c4_depth_matrix: false,
            c4_economy_no_arbitrage: false,
            c4_item_integrity: false,
            c4_d2_reconciliation: false,
            c4_crosscutting_catalog: false,
            c4_reference_status: false,
            c4_runtime_target_matrix: false,
            c4_true_audit: false,
            dump_catalog: None,
            eval_formulas: false,
            input_file: None,
            c4_check: false,
            write_output: false,
            emit_baseline: false,
            dump_counts: false,
            root_dir: None,
            event_file: None,
            body_file: None,
            body_text: None,
            commits_file: None,
            title_text: None,
            fork_repo: None,
            quiet: false,
            base_ref: "upstream/develop".to_string(),
            ci_smoke: false,
            strict: false,
            module: None,
            check_filter: None,
            jobs: DEFAULT_ORACLE_JOBS,
            binary: None,
            data_dir: None,
            external_auth_addr: None,
            external_game_addr: None,
            external_db_path: None,
            timeout_ms: 6000,
            suite: SmokeSuite::All,
            skip_live: false,
            skip_formal: false,
            out: None,
            help: false,
        }
    }
}

impl CliOptions {
    pub fn external_endpoints(&self) -> Result<Option<ExternalEndpoints>, String> {
        match (&self.external_auth_addr, &self.external_game_addr) {
            (Some(auth), Some(game)) => Ok(Some(
                ExternalEndpoints::parse(auth, game)?.with_db_path(self.external_db_path.clone()),
            )),
            (None, None) => Ok(None),
            _ => Err("--external-auth-addr and --external-game-addr must be specified together".to_string()),
        }
    }

    pub fn is_c4_mode(&self) -> bool {
        self.c4_depth_matrix
            || self.c4_economy_no_arbitrage
            || self.c4_item_integrity
            || self.c4_d2_reconciliation
            || self.c4_crosscutting_catalog
            || self.c4_reference_status
            || self.c4_runtime_target_matrix
            || self.c4_true_audit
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
    let mut iter = args.into_iter().peekable();
    while let Some(raw_arg) = iter.next() {
        let arg = raw_arg.as_ref();
        match arg {
            "--report" => opts.mode = "report".to_string(),
            "--json" => opts.json = true,
            "--selftest" => opts.selftest = true,
            "--map" => {
                opts.map = true;
                opts.mode = "map".to_string();
            }
            "--domain" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing domain number for --domain (expected 0..=10)".to_string())?;
                opts.domain = Some(DomainId::parse(raw.as_ref())?);
            }
            "--ci-guard" => {
                opts.ci_guard = true;
                opts.mode = "ci-guard".to_string();
            }
            "--clippy-diff" => {
                opts.clippy_diff = true;
                opts.mode = "clippy-diff".to_string();
            }
            "--check-tables" => {
                opts.check_tables = true;
                opts.mode = "check-tables".to_string();
            }
            "--check-syntax" => {
                opts.check_syntax = true;
                opts.mode = "check-syntax".to_string();
            }
            "--f64-parity-probe" => {
                opts.f64_parity_probe = true;
                opts.mode = "f64-parity-probe".to_string();
            }
            "--check-ci-workflows" => {
                opts.check_ci_workflows = true;
                opts.mode = "check-ci-workflows".to_string();
            }
            "--check-pr-issue-tokens" => {
                opts.check_pr_issue_tokens = true;
                opts.mode = "check-pr-issue-tokens".to_string();
            }
            "--c4-depth-matrix" => {
                opts.c4_depth_matrix = true;
                opts.mode = "c4-depth-matrix".to_string();
            }
            "--c4-economy-no-arbitrage" => {
                opts.c4_economy_no_arbitrage = true;
                opts.mode = "c4-economy-no-arbitrage".to_string();
            }
            "--c4-item-integrity" => {
                opts.c4_item_integrity = true;
                opts.mode = "c4-item-integrity".to_string();
            }
            "--c4-d2-reconciliation" => {
                opts.c4_d2_reconciliation = true;
                opts.mode = "c4-d2-reconciliation".to_string();
            }
            "--c4-crosscutting-catalog" => {
                opts.c4_crosscutting_catalog = true;
                opts.mode = "c4-crosscutting-catalog".to_string();
            }
            "--c4-reference-status" => {
                opts.c4_reference_status = true;
                opts.mode = "c4-reference-status".to_string();
            }
            "--c4-runtime-target-matrix" => {
                opts.c4_runtime_target_matrix = true;
                opts.mode = "c4-runtime-target-matrix".to_string();
            }
            "--c4-true-audit" => {
                opts.c4_true_audit = true;
                opts.mode = "c4-true-audit".to_string();
            }
            "--dump-catalog" => {
                opts.dump_catalog = Some(take_non_empty_path(&mut iter, "--dump-catalog", cwd)?);
                opts.mode = "dump-catalog".to_string();
            }
            "--eval-formulas" => {
                opts.eval_formulas = true;
                opts.mode = "eval-formulas".to_string();
            }
            "--in" => {
                opts.input_file = Some(take_non_empty_path(&mut iter, "--in", cwd)?);
            }
            "--write" => opts.write_output = true,
            "--emit-baseline" => opts.emit_baseline = true,
            "--dump-counts" => opts.dump_counts = true,
            "--root" => {
                opts.root_dir = Some(take_non_empty_path(&mut iter, "--root", cwd)?);
            }
            arg if arg.starts_with("--root=") => {
                let val = &arg["--root=".len()..];
                if val.trim().is_empty() {
                    return Err("Empty file path for --root".to_string());
                }
                opts.root_dir = Some(resolve_path_against(cwd, val));
            }
            "--event-file" => {
                opts.event_file = Some(take_non_empty_path(&mut iter, "--event-file", cwd)?);
            }
            "--body-file" => {
                opts.body_file = Some(take_non_empty_path(&mut iter, "--body-file", cwd)?);
            }
            "--body" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "Missing value for --body".to_string())?;
                opts.body_text = Some(val.as_ref().to_string());
            }
            "--commits-file" => {
                opts.commits_file = Some(take_non_empty_path(&mut iter, "--commits-file", cwd)?);
            }
            "--title" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "Missing value for --title".to_string())?;
                opts.title_text = Some(val.as_ref().to_string());
            }
            "--repo" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "Missing value for --repo".to_string())?;
                let s = val.as_ref().trim();
                if s.is_empty() {
                    return Err("Empty value for --repo".to_string());
                }
                opts.fork_repo = Some(s.to_string());
            }
            "--quiet" => opts.quiet = true,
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
                if opts.check_tables {
                    opts.tables_strict = true;
                } else {
                    opts.strict = true;
                    opts.mode = "strict".to_string();
                }
            }
            "--module" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing value for --module".to_string())?;
                opts.module = Some(OracleModuleName::parse(raw.as_ref())?);
                opts.mode = "module".to_string();
            }
            "--check" => {
                let peek_is_bare = iter
                    .peek()
                    .is_none_or(|n| n.as_ref().starts_with('-'));
                if peek_is_bare {
                    opts.c4_check = true;
                } else {
                    let raw = iter
                        .next()
                        .ok_or_else(|| "Missing substring value for --check".to_string())?;
                    let val = raw.as_ref().trim();
                    if val.is_empty() || val.starts_with('-') {
                        return Err("Invalid substring value for --check".to_string());
                    }
                    opts.check_filter = Some(val.to_string());
                }
            }
            "--jobs" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing value for --jobs".to_string())?;
                let parsed = raw
                    .as_ref()
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| format!("Invalid --jobs: '{}'", raw.as_ref()))?;
                if !(1..=MAX_ORACLE_JOBS).contains(&parsed) {
                    return Err(format!(
                        "Invalid --jobs: {parsed} (must be between 1 and {MAX_ORACLE_JOBS})"
                    ));
                }
                opts.jobs = parsed;
            }
            "--binary" => {
                opts.binary = Some(take_non_empty_path(&mut iter, "--binary", cwd)?);
            }
            "--data-dir" => {
                opts.data_dir = Some(take_non_empty_path(&mut iter, "--data-dir", cwd)?);
            }
            "--external-auth-addr" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing <host:port> for --external-auth-addr".to_string())?;
                let _ = parse_host_port(raw.as_ref(), "--external-auth-addr")?;
                opts.external_auth_addr = Some(raw.as_ref().trim().to_string());
            }
            "--external-game-addr" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing <host:port> for --external-game-addr".to_string())?;
                let _ = parse_host_port(raw.as_ref(), "--external-game-addr")?;
                opts.external_game_addr = Some(raw.as_ref().trim().to_string());
            }
            "--external-db-path" => {
                opts.external_db_path = Some(take_non_empty_path(&mut iter, "--external-db-path", cwd)?);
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
    if opts.strict && opts.check_tables {
        // Allow `--strict --check-tables` in either flag order.
        opts.strict = false;
        opts.tables_strict = true;
        opts.mode = "check-tables".to_string();
    }
    let selftest_allowed_with_mode = opts.check_pr_issue_tokens
        || opts.c4_economy_no_arbitrage
        || opts.c4_reference_status
        || opts.c4_runtime_target_matrix;
    let standalone_selftest = opts.selftest && !selftest_allowed_with_mode;
    let active_modes = usize::from(standalone_selftest)
        + usize::from(opts.map)
        + usize::from(opts.ci_smoke)
        + usize::from(opts.ci_guard)
        + usize::from(opts.clippy_diff)
        + usize::from(opts.check_tables)
        + usize::from(opts.check_syntax)
        + usize::from(opts.f64_parity_probe)
        + usize::from(opts.check_ci_workflows)
        + usize::from(opts.check_pr_issue_tokens)
        + usize::from(opts.c4_depth_matrix)
        + usize::from(opts.c4_economy_no_arbitrage)
        + usize::from(opts.c4_item_integrity)
        + usize::from(opts.c4_d2_reconciliation)
        + usize::from(opts.c4_crosscutting_catalog)
        + usize::from(opts.c4_reference_status)
        + usize::from(opts.c4_runtime_target_matrix)
        + usize::from(opts.c4_true_audit)
        + usize::from(opts.dump_catalog.is_some())
        + usize::from(opts.eval_formulas)
        + usize::from(opts.strict)
        + usize::from(opts.module.is_some());
    if !opts.help {
        if active_modes > 1 {
            return Err(
                "Verifier modes (--selftest, --map, --ci-smoke, --ci-guard, --clippy-diff, --check-*, --c4-*, --dump-catalog, --eval-formulas, --strict, --module) are mutually exclusive"
                    .to_string(),
            );
        }
        if opts.input_file.is_some() && !opts.eval_formulas {
            return Err("--in requires --eval-formulas".to_string());
        }
        let has_issue_token_arg = opts.event_file.is_some()
            || opts.body_file.is_some()
            || opts.body_text.is_some()
            || opts.commits_file.is_some()
            || opts.title_text.is_some()
            || opts.fork_repo.is_some()
            || opts.quiet;
        if has_issue_token_arg && !opts.check_pr_issue_tokens {
            return Err(
                "--event-file, --body-file, --body, --commits-file, --title, --repo, and --quiet require --check-pr-issue-tokens"
                    .to_string(),
            );
        }
        if opts.write_output
            && !(opts.c4_depth_matrix
                || opts.c4_crosscutting_catalog
                || opts.c4_runtime_target_matrix)
        {
            return Err(
                "--write requires --c4-depth-matrix, --c4-crosscutting-catalog, or --c4-runtime-target-matrix"
                    .to_string(),
            );
        }
        if opts.emit_baseline
            && !(opts.c4_economy_no_arbitrage
                || opts.c4_item_integrity
                || opts.c4_d2_reconciliation)
        {
            return Err(
                "--emit-baseline requires --c4-economy-no-arbitrage, --c4-item-integrity, or --c4-d2-reconciliation"
                    .to_string(),
            );
        }
        if opts.dump_counts && !opts.c4_runtime_target_matrix {
            return Err("--dump-counts requires --c4-runtime-target-matrix".to_string());
        }
        if opts.c4_check && !opts.is_c4_mode() {
            return Err("--check requires --module <name> or a --c4-* mode".to_string());
        }
        if opts.is_c4_mode() {
            if !opts.c4_true_audit {
                let action_count = usize::from(opts.c4_check)
                    + usize::from(opts.write_output)
                    + usize::from(opts.emit_baseline)
                    + usize::from(opts.dump_counts)
                    + usize::from(opts.selftest)
                    + usize::from(opts.json);
                if action_count > 1 {
                    return Err(
                        "Sub-mode flags (--check, --write, --emit-baseline, --dump-counts, --selftest, --json) are mutually exclusive for --c4-* modes"
                            .to_string(),
                    );
                }
            }
            if opts.json
                && !(opts.c4_economy_no_arbitrage
                    || opts.c4_item_integrity
                    || opts.c4_d2_reconciliation
                    || opts.c4_true_audit)
            {
                return Err(
                    "--json requires --c4-economy-no-arbitrage, --c4-item-integrity, --c4-d2-reconciliation, or --c4-true-audit"
                        .to_string(),
                );
            }
        }
        if opts.root_dir.is_some()
            && !(opts.check_tables
                || opts.check_syntax
                || opts.check_ci_workflows
                || opts.is_c4_mode()
                || opts.dump_catalog.is_some()
                || opts.eval_formulas)
        {
            return Err(
                "--root requires --check-tables, --check-syntax, --check-ci-workflows, --dump-catalog, --eval-formulas, or a --c4-* mode"
                    .to_string(),
            );
        }
        if opts.domain.is_some() && !opts.map {
            return Err("--domain requires --map".to_string());
        }
        if saw_base && !opts.clippy_diff {
            return Err("--base requires --clippy-diff".to_string());
        }
        if opts.external_auth_addr.is_some() != opts.external_game_addr.is_some() {
            return Err(
                "--external-auth-addr and --external-game-addr must be specified together"
                    .to_string(),
            );
        }
        let has_external_endpoints =
            opts.external_auth_addr.is_some() && opts.external_game_addr.is_some();
        if opts.external_db_path.is_some() && !has_external_endpoints {
            return Err(
                "--external-db-path requires --external-auth-addr and --external-game-addr"
                    .to_string(),
            );
        }
        if has_external_endpoints && !(opts.ci_smoke || opts.module.is_some()) {
            return Err(
                "--external-auth-addr and --external-game-addr require --ci-smoke or --module <name>"
                    .to_string(),
            );
        }
        if opts.ci_smoke && opts.binary.is_none() && !has_external_endpoints {
            return Err(
                "--ci-smoke requires --binary <path> (or --external-auth-addr + --external-game-addr)"
                    .to_string(),
            );
        }
        if opts.strict && opts.binary.is_some() {
            return Err(
                "--strict does not accept --binary <path>: it must build l2-server --no-default-features --locked from the workspace to guarantee 0/13 bot crates"
                    .to_string(),
            );
        }
        if opts.strict && saw_suite {
            return Err(
                "--strict always runs all 8 oracle modules and does not accept --suite <name>"
                    .to_string(),
            );
        }
        if opts.module.is_some() && saw_suite {
            return Err(
                "--module runs a single diagnostic oracle module and does not accept --suite <name>"
                    .to_string(),
            );
        }
        if opts.check_filter.is_some() {
            match opts.module {
                None => return Err("--check requires --module <name>".to_string()),
                Some(m) if !m.supports_check_filter() => {
                    return Err(format!(
                        "--check is supported for modular suites (lobby_relog, clans_economy_endgame, combat_ai_pets, c4_combat_skills, c4_services_world, c4_party_pets_ai, c4_endgame_systems, true_c4_tcp); unsupported for --module {}",
                        m.as_str()
                    ));
                }
                Some(_) => {}
            }
        }
    }
    Ok(opts)
}

/// Returns CLI usage text.
pub fn help_text() -> &'static str {
    "Usage: l2-base-c4-verifier [options]\n\
     \x20 --report                     Human-readable summary report (default)\n\
     \x20 --json                       Print machine-readable JSON report to stdout\n\
     \x20 --selftest                   Run pure unit self-tests (positive + negative controls, no cargo/live server)\n\
     \x20 --map                        Print unified honest 11-domain C4 (656) completeness map & JS debt (<1s, no server)\n\
     \x20 --domain <0..10>             Filter --map output to a single domain (requires --map)\n\
     \x20 --ci-guard                   Run L2Solo domain static Rust lint + unused-dependency audit across all crates\n\
     \x20 --check-tables               Validate committed data/Bots/*.json tables (use --strict to fail on missing required tables)\n\
     \x20 --check-syntax               Run node --check across remaining JS/CJS files under src/scripts/tests/launcher\n\
     \x20 --f64-parity-probe           Run the (5/6)^k rational vs fixed-point f64 parity probe\n\
     \x20 --check-ci-workflows         Validate CI workflow pins, concurrency, path filters, and guard wiring\n\
     \x20 --check-pr-issue-tokens      Validate PR title/body/commit issue tokens\n\
     \x20 --c4-depth-matrix            Validate/generate Lean depth matrix (--check|--write)\n\
     \x20 --c4-economy-no-arbitrage    Audit NPC shop & recipe economy (--check|--json|--emit-baseline|--selftest)\n\
     \x20 --c4-item-integrity          Audit D2 item/recipe/reward/shop invariants (--check|--json|--emit-baseline)\n\
     \x20 --c4-d2-reconciliation       Audit D2-11 full C4 snapshot reconciliation (--check|--json|--emit-baseline)\n\
     \x20 --c4-crosscutting-catalog    Validate/generate D8 divergences & table inventory (--check|--write)\n\
     \x20 --c4-reference-status        Run C4 stale-reference & status guard (--check|--selftest)\n\
     \x20 --c4-runtime-target-matrix   Validate/generate runtime target matrix (--check|--write|--selftest|--dump-counts)\n\
     \x20 --c4-true-audit              Run 6-section canonical C4 completeness & fidelity audit ([--check] [--json] [--data-dir <dir>])\n\
     \x20 --dump-catalog <out.json>    Export deterministic JSON snapshot of the runtime-loaded C4 catalog\n\
     \x20 --eval-formulas              Evaluate JSON formula/geodata queries from stdin (or --in <file>) against compiled Rust core functions\n\
     \x20 --in <file>                  Input JSON file for --eval-formulas (defaults to stdin)\n\
     \x20 --root <dir>                 Override repo root for --check-*, --c4-*, --dump-catalog, and --eval-formulas modes\n\
     \x20 --clippy-diff                Run diff-scoped cargo clippy regression guard against --base <ref>\n\
     \x20 --base <git-ref>             Base git ref for --clippy-diff (default: upstream/develop)\n\
     \x20 --ci-smoke                   Run live TCP base-game smoke suite(s) against an isolated l2-server\n\
     \x20 --strict                     Run strict 4-pillar Base C4 judge incl. all 8 live TCP oracles\n\
     \x20 --module <name>              Diagnostic single oracle module (lobby_relog, town_npcs, combat_ai_pets, clans_economy_endgame, c4_*, true_c4_tcp, exhaustive_sweeps)\n\
     \x20 --check [substring]          Bare flag for --c4-* modes, or substring filter for supported --module suites (lobby_relog, clans_economy_endgame, combat_ai_pets, c4_*, true_c4_tcp, exhaustive_sweeps)\n\
     \x20 --jobs <1..12>               Max concurrent live l2-server processes (default: 6)\n\
     \x20 --binary <path>              Path to native l2-server binary\n\
     \x20 --data-dir <path>            Static C4 data directory (default: <repo>/data)\n\
     \x20 --external-auth-addr <h:p>   Connect TCP clients to an external AuthServer (requires --external-game-addr)\n\
     \x20 --external-game-addr <h:p>   Connect TCP clients to an external GameServer (requires --external-auth-addr)\n\
     \x20 --external-db-path <path>    SQLite database path for DbProbe checks when using external endpoints\n\
     \x20 --timeout-ms <ms>            Client packet timeout in ms (default: 6000, range: 500..=300000)\n\
     \x20 --suite <name>               Smoke suite: all|exp|party-trade|no-bots|death-quest|echelon2|e2e|npc-dialog\n\
     \x20 --skip-live                  Skip isolated --no-default-features live /observer/api/perf probe\n\
     \x20 --skip-formal                Skip Lean, Kani, and TLA+ execution\n\
     \x20 --out <file>                 Write JSON report to <file>\n\
     \x20 -h, --help                   Show this help\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_flag_works_for_both_module_filter_and_c4_modes() {
        let cwd = Path::new("/tmp");
        let mc = parse_args(["--module", "clans_economy_endgame", "--check", "fishing_activity"], cwd).unwrap();
        assert_eq!(mc.check_filter.as_deref(), Some("fishing_activity"));
        let ml = parse_args(["--module", "lobby_relog", "--check", "login"], cwd).unwrap();
        assert_eq!(ml.check_filter.as_deref(), Some("login"));
        assert!(parse_args(["--module", "town_npcs", "--check", "shop"], cwd).is_err());
        let m = parse_args(["--module", "c4_combat_skills", "--check", "slash"], cwd).unwrap();
        assert_eq!(m.check_filter.as_deref(), Some("slash"));
        assert!(!m.c4_check);

        let c = parse_args(["--c4-reference-status", "--check"], cwd).unwrap();
        assert!(c.c4_reference_status && c.c4_check);
        assert!(c.check_filter.is_none());

        let c2 = parse_args(["--c4-reference-status", "--selftest"], cwd).unwrap();
        assert!(c2.c4_reference_status && c2.selftest);

        assert!(parse_args(["--check"], cwd).is_err());
        assert!(parse_args(["--c4-depth-matrix", "--check", "--write"], cwd).is_err());
        assert!(parse_args(["--c4-reference-status", "--check", "--selftest"], cwd).is_err());
        assert!(parse_args(["--c4-runtime-target-matrix", "--check", "--dump-counts"], cwd).is_err());
        assert!(parse_args(["--c4-item-integrity", "--check", "--json"], cwd).is_err());
        assert!(parse_args(["--c4-depth-matrix", "--json"], cwd).is_err());

        let ta = parse_args(["--c4-true-audit", "--check", "--json"], cwd).unwrap();
        assert!(ta.c4_true_audit && ta.c4_check && ta.json);
        let tcp = parse_args(["--module", "true_c4_tcp", "--check", "counter_talk"], cwd).unwrap();
        assert_eq!(tcp.module, Some(OracleModuleName::TrueC4Tcp));
        assert_eq!(tcp.check_filter.as_deref(), Some("counter_talk"));
        let dc = parse_args(["--dump-catalog", "out.json", "--data-dir", "data"], cwd).unwrap();
        assert_eq!(dc.dump_catalog, Some(PathBuf::from("/tmp/out.json")));
        assert_eq!(dc.data_dir, Some(PathBuf::from("/tmp/data")));
        assert!(parse_args(["--dump-catalog"], cwd).is_err());
        assert!(parse_args(["--dump-catalog", "out.json", "--ci-guard"], cwd).is_err());
        let ef = parse_args(["--eval-formulas", "--in", "q.json", "--data-dir", "data"], cwd).unwrap();
        assert!(ef.eval_formulas);
        assert_eq!(ef.input_file, Some(PathBuf::from("/tmp/q.json")));
        assert_eq!(ef.data_dir, Some(PathBuf::from("/tmp/data")));
        assert!(parse_args(["--in", "q.json"], cwd).is_err());
        assert!(parse_args(["--eval-formulas", "--ci-guard"], cwd).is_err());

        // External endpoint proxy flags: both required together, valid for --ci-smoke and --module.
        let ext_mod = parse_args(
            [
                "--module",
                "lobby_relog",
                "--external-auth-addr",
                "127.0.0.1:12106",
                "--external-game-addr",
                "127.0.0.1:17777",
            ],
            cwd,
        )
        .unwrap();
        let ep = ext_mod.external_endpoints().unwrap().expect("external endpoints");
        assert_eq!(ep.auth_host, "127.0.0.1");
        assert_eq!(ep.auth_port, 12106);
        assert_eq!(ep.game_host, "127.0.0.1");
        assert_eq!(ep.game_port, 17777);

        let ext_smoke = parse_args(
            [
                "--ci-smoke",
                "--suite",
                "exp",
                "--external-auth-addr",
                "localhost:2106",
                "--external-game-addr",
                "[::1]:7777",
            ],
            cwd,
        )
        .unwrap();
        assert!(ext_smoke.ci_smoke);
        assert!(ext_smoke.binary.is_none());
        assert!(ext_smoke.external_endpoints().unwrap().is_some());

        // Reject setting only one of the two external flags.
        assert!(parse_args(["--module", "lobby_relog", "--external-auth-addr", "127.0.0.1:2106"], cwd).is_err());
        assert!(parse_args(["--module", "lobby_relog", "--external-game-addr", "127.0.0.1:7777"], cwd).is_err());
        assert!(parse_args(["--ci-smoke", "--binary", "/tmp/l2", "--external-auth-addr", "127.0.0.1:2106"], cwd).is_err());
        // Reject --external-db-path without external endpoints, and verify it passes through when set.
        assert!(parse_args(["--module", "lobby_relog", "--external-db-path", "/tmp/ext.sqlite"], cwd).is_err());
        let ext_with_db = parse_args(
            [
                "--module",
                "town_npcs",
                "--external-auth-addr",
                "127.0.0.1:12106",
                "--external-game-addr",
                "127.0.0.1:17777",
                "--external-db-path",
                "/tmp/ext.sqlite",
            ],
            cwd,
        )
        .unwrap();
        assert_eq!(
            ext_with_db.external_endpoints().unwrap().unwrap().db_path,
            Some(PathBuf::from("/tmp/ext.sqlite"))
        );
        // Reject malformed host:port or unsupported mode.
        assert!(parse_args(["--module", "lobby_relog", "--external-auth-addr", "127.0.0.1:0", "--external-game-addr", "127.0.0.1:7777"], cwd).is_err());
        assert!(parse_args(["--module", "lobby_relog", "--external-auth-addr", "badaddr", "--external-game-addr", "127.0.0.1:7777"], cwd).is_err());
        assert!(parse_args(["--report", "--external-auth-addr", "127.0.0.1:2106", "--external-game-addr", "127.0.0.1:7777"], cwd).is_err());
    }
}
