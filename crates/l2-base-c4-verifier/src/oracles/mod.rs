//! Unified Layer 1 (Base C4 Game, 0 bots) live TCP & catalog oracle suite.
//!
//! All oracle modules follow strict judge/executor separation:
//! - Freshly bootstrapped isolated `--no-default-features` server instances
//! - ZERO manual SQL `INSERT`/`UPDATE`/`DELETE` outcome seeding
//! - Read-only SQLite inspection via `OpenFlags::SQLITE_OPEN_READ_ONLY`
//! - Paired positive + negative controls on the same fixture
//! - Collects every `PASS` and `FAIL` verdict without short-circuiting

mod ast_wiring;
pub mod c4_combat_skills;
pub(crate) mod c4_skills_buffs_ext;
pub mod c4_endgame_systems;
pub mod c4_party_pets_ai;
pub mod c4_services_world;
pub mod clans_economy_endgame;
pub mod combat_ai_pets;
pub mod lobby_relog;
pub(crate) mod parity_helpers;
pub mod sweep_all_items_quests;
pub mod sweep_all_skills;
pub mod sweep_doors_areas;
pub mod town_npcs;
pub mod true_c4_tcp_audit;
pub mod world_npc_sweep;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;

use crate::checker::ConformanceReportResult;
use crate::cli::{OracleModuleName, DEFAULT_ORACLE_JOBS};
use crate::server_harness::{ExternalEndpoints, ScopedExternalEndpointsGuard};

/// Verdict status for one oracle check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OracleStatus {
    Pass,
    Fail,
}

impl OracleStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
        }
    }
}

/// One structured check verdict emitted by an oracle module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OracleCheck {
    pub id: String,
    pub group: String,
    pub status: OracleStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// Result of running one oracle module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OracleModuleResult {
    pub module: String,
    pub groups: Vec<String>,
    pub elapsed_ms: u64,
    pub pass_count: usize,
    pub fail_count: usize,
    pub checks: Vec<OracleCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_log_tail: Option<String>,
}

/// Structured entry in the `--strict` red-bug inventory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RedBugEntry {
    pub id: String,
    pub group: String,
    pub pillar: String,
    pub severity: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// Aggregate result across all 8 live TCP & catalog oracle modules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OracleSuiteResult {
    pub ok: bool,
    pub total_elapsed_ms: u64,
    pub pass_count: usize,
    pub fail_count: usize,
    pub modules: Vec<OracleModuleResult>,
}

/// Bounded concurrency gate limiting simultaneous live `l2-server` child processes across
/// parallel oracle modules (`--strict`) and parallel shards (`c4_combat_skills`, `c4_party_pets_ai`).
#[derive(Debug)]
pub struct ServerSlotGate {
    max: usize,
    active: Mutex<usize>,
    cv: Condvar,
}

/// RAII permit acquired from [`ServerSlotGate`]; automatically releases on drop or unwind.
#[derive(Debug)]
pub struct ServerSlotGuard {
    gate: Arc<ServerSlotGate>,
}

impl ServerSlotGate {
    pub fn new(max: usize) -> Arc<Self> {
        Arc::new(Self {
            max: max.max(1),
            active: Mutex::new(0),
            cv: Condvar::new(),
        })
    }

    pub fn max_slots(&self) -> usize {
        self.max
    }

    pub fn acquire(self: &Arc<Self>) -> ServerSlotGuard {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= self.max {
            active = self.cv.wait(active).unwrap_or_else(|e| e.into_inner());
        }
        *active += 1;
        ServerSlotGuard {
            gate: Arc::clone(self),
        }
    }
}

impl Drop for ServerSlotGuard {
    fn drop(&mut self) {
        let mut active = self.gate.active.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        self.gate.cv.notify_one();
    }
}

/// Shared configuration passed into every oracle module.
#[derive(Clone, Debug)]
pub struct OracleConfig {
    pub repo_root: PathBuf,
    pub binary_path: PathBuf,
    pub data_dir: PathBuf,
    pub timeout: Duration,
    /// Optional diagnostic check-ID substring filter (supported on modular `c4_*` suites).
    pub check_filter: Option<String>,
    /// Emit per-check PASS/FAIL progress lines on stderr (used by interactive `--module` runs).
    pub progress: bool,
    /// Shared concurrency gate limiting simultaneous live `l2-server` child processes.
    pub server_slots: Arc<ServerSlotGate>,
    /// Optional external Auth/Game endpoint pair (bypasses spawning `l2-server`).
    pub external_endpoints: Option<ExternalEndpoints>,
}

impl OracleConfig {
    /// Returns a default concurrency gate sized to [`DEFAULT_ORACLE_JOBS`].
    pub fn default_server_slots() -> Arc<ServerSlotGate> {
        ServerSlotGate::new(DEFAULT_ORACLE_JOBS)
    }

    /// Acquires one concurrency slot before spawning a live `l2-server` subprocess.
    pub fn acquire_server_slot(&self) -> ServerSlotGuard {
        self.server_slots.acquire()
    }

    /// Returns `true` when `check_id` should run under the active `--check` filter.
    pub fn matches_check(&self, check_id: &str) -> bool {
        self.check_filter
            .as_deref()
            .is_none_or(|needle| check_id.contains(needle))
    }
}

/// Canonical check IDs for the standalone `--module exhaustive_sweeps` live-TCP suite.
pub const EXHAUSTIVE_SWEEP_CHECK_IDS: &[&str] = &[
    sweep_all_skills::CHECK_ID,
    sweep_all_items_quests::CHECK_ID,
    sweep_doors_areas::CHECK_ID,
];

/// Returns all canonical check IDs belonging to `module` whose ID contains `needle`.
pub fn matching_checks_in_module(module: OracleModuleName, needle: &str) -> Vec<&'static str> {
    if module == OracleModuleName::TrueC4Tcp {
        return true_c4_tcp_audit::TRUE_C4_TCP_CHECK_IDS
            .iter()
            .copied()
            .filter(|id| id.contains(needle))
            .collect();
    }
    if module == OracleModuleName::ExhaustiveSweeps {
        return EXHAUSTIVE_SWEEP_CHECK_IDS
            .iter()
            .copied()
            .filter(|id| id.contains(needle))
            .collect();
    }
    let prefix = format!("{}::", module.as_str());
    crate::c4_map::ALL_ORACLE_CHECK_IDS
        .iter()
        .copied()
        .filter(|id| id.starts_with(&prefix) && id.contains(needle))
        .collect()
}

/// Accumulates verdicts inside one oracle module without short-circuiting.
pub struct OracleCtx {
    pub module: &'static str,
    pub checks: Vec<OracleCheck>,
    pub server_log_tail: Option<String>,
    pub progress: bool,
}

impl OracleCtx {
    pub fn new(module: &'static str) -> Self {
        Self {
            module,
            checks: Vec::new(),
            server_log_tail: None,
            progress: false,
        }
    }

    pub fn set_progress(&mut self, enabled: bool) {
        self.progress = enabled;
    }

    pub fn pass(&mut self, id: impl Into<String>, group: &str, message: impl Into<String>) {
        let id = id.into();
        if self.progress {
            eprintln!("  [PASS] {id}");
        }
        self.checks.push(OracleCheck {
            id,
            group: group.to_string(),
            status: OracleStatus::Pass,
            issue_ref: None,
            rule_id: None,
            message: message.into(),
            evidence: None,
        });
    }

    pub fn pass_with_rule(
        &mut self,
        id: impl Into<String>,
        group: &str,
        rule_id: &str,
        message: impl Into<String>,
    ) {
        let id = id.into();
        if self.progress {
            eprintln!("  [PASS] {id}");
        }
        self.checks.push(OracleCheck {
            id,
            group: group.to_string(),
            status: OracleStatus::Pass,
            issue_ref: None,
            rule_id: Some(rule_id.to_string()),
            message: message.into(),
            evidence: None,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fail(
        &mut self,
        id: impl Into<String>,
        group: &str,
        issue_ref: Option<&str>,
        rule_id: Option<&str>,
        message: impl Into<String>,
        evidence: Option<String>,
    ) {
        let id = id.into();
        if self.progress {
            eprintln!("  [FAIL] {id}");
        }
        self.checks.push(OracleCheck {
            id,
            group: group.to_string(),
            status: OracleStatus::Fail,
            issue_ref: issue_ref.map(ToString::to_string),
            rule_id: rule_id.map(ToString::to_string),
            message: message.into(),
            evidence,
        });
    }

    pub fn into_result(self, groups: &[&str], elapsed_ms: u64) -> OracleModuleResult {
        let mut pass_count = 0usize;
        let mut fail_count = 0usize;
        for c in &self.checks {
            match c.status {
                OracleStatus::Pass => pass_count += 1,
                OracleStatus::Fail => fail_count += 1,
            }
        }
        OracleModuleResult {
            module: self.module.to_string(),
            groups: groups.iter().map(|s| (*s).to_string()).collect(),
            elapsed_ms,
            pass_count,
            fail_count,
            checks: self.checks,
            server_log_tail: self.server_log_tail,
        }
    }
}

/// Opens an isolated server SQLite database strictly read-only.
///
/// Oracles MUST use this helper instead of read-write connections to uphold
/// zero manual SQL outcome seeding.
pub fn open_db_readonly(db_path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Failed opening read-only SQLite DB {}: {e}", db_path.display()))?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|e| format!("Failed setting read-only SQLite busy_timeout: {e}"))?;
    Ok(conn)
}

/// Runs all 3 standalone live-TCP exhaustive sweep modules concurrently (gated by `server_slots`).
pub fn run_exhaustive_sweeps(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let shard_results = std::thread::scope(|s| {
        let h_skills = s.spawn(|| {
            let mut ctx = OracleCtx::new("exhaustive_sweeps");
            ctx.set_progress(config.progress);
            sweep_all_skills::run_into(config, &mut ctx);
            ctx
        });
        let h_items = s.spawn(|| {
            let mut ctx = OracleCtx::new("exhaustive_sweeps");
            ctx.set_progress(config.progress);
            sweep_all_items_quests::run_into(config, &mut ctx);
            ctx
        });
        let h_doors = s.spawn(|| {
            let mut ctx = OracleCtx::new("exhaustive_sweeps");
            ctx.set_progress(config.progress);
            sweep_doors_areas::run_into(config, &mut ctx);
            ctx
        });
        [
            ("sweep_all_skills", h_skills.join()),
            ("sweep_all_items_quests", h_items.join()),
            ("sweep_doors_areas", h_doors.join()),
        ]
    });

    let mut combined = OracleCtx::new("exhaustive_sweeps");
    combined.set_progress(config.progress);
    for (label, joined) in shard_results {
        match joined {
            Ok(shard) => {
                combined.checks.extend(shard.checks);
                if combined.server_log_tail.is_none() {
                    combined.server_log_tail = shard.server_log_tail;
                }
            }
            Err(_) => {
                combined.fail(
                    format!("exhaustive_sweeps::{label}_panicked"),
                    "exhaustive_sweeps",
                    None,
                    None,
                    format!("Exhaustive sweep worker thread `{label}` panicked unexpectedly"),
                    None,
                );
            }
        }
    }
    let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    combined.into_result(&["exhaustive_sweeps"], elapsed_ms)
}

/// Runs one diagnostic live TCP & catalog oracle module without short-circuiting.
pub fn run_oracle_module(module: OracleModuleName, config: &OracleConfig) -> OracleModuleResult {
    let _external_guard = config
        .external_endpoints
        .clone()
        .map(ScopedExternalEndpointsGuard::enter);
    match module {
        OracleModuleName::LobbyRelog => lobby_relog::run(config),
        OracleModuleName::TownNpcs => town_npcs::run(config),
        OracleModuleName::CombatAiPets => combat_ai_pets::run(config),
        OracleModuleName::ClansEconomyEndgame => clans_economy_endgame::run(config),
        OracleModuleName::C4ServicesWorld => c4_services_world::run(config),
        OracleModuleName::C4CombatSkills => c4_combat_skills::run(config),
        OracleModuleName::C4PartyPetsAi => c4_party_pets_ai::run(config),
        OracleModuleName::C4EndgameSystems => c4_endgame_systems::run(config),
        OracleModuleName::TrueC4Tcp => true_c4_tcp_audit::run(config),
        OracleModuleName::ExhaustiveSweeps => run_exhaustive_sweeps(config),
    }
}

fn panicked_module_result(module: &'static str, elapsed_ms: u64) -> OracleModuleResult {
    let mut ctx = OracleCtx::new(module);
    ctx.fail(
        format!("{module}::worker_thread_panicked"),
        module,
        None,
        None,
        format!("Oracle worker thread for `{module}` panicked unexpectedly"),
        None,
    );
    ctx.into_result(&[module], elapsed_ms)
}

/// Runs all 8 isolated ephemeral-port live TCP & catalog oracle modules concurrently
/// via `std::thread::scope`, preserving deterministic module ordering in the result.
pub fn run_all_oracles(config: &OracleConfig) -> OracleSuiteResult {
    let start = Instant::now();
    let modules = std::thread::scope(|s| {
        let h_lobby = s.spawn(|| lobby_relog::run(config));
        let h_towns = s.spawn(|| town_npcs::run(config));
        let h_combat = s.spawn(|| combat_ai_pets::run(config));
        let h_endgame = s.spawn(|| clans_economy_endgame::run(config));
        let h_p_services = s.spawn(|| c4_services_world::run(config));
        let h_p_combat = s.spawn(|| c4_combat_skills::run(config));
        let h_p_party = s.spawn(|| c4_party_pets_ai::run(config));
        let h_p_endgame = s.spawn(|| c4_endgame_systems::run(config));

        let elapsed = || u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        vec![
            h_lobby
                .join()
                .unwrap_or_else(|_| panicked_module_result("lobby_relog", elapsed())),
            h_towns
                .join()
                .unwrap_or_else(|_| panicked_module_result("town_npcs", elapsed())),
            h_combat
                .join()
                .unwrap_or_else(|_| panicked_module_result("combat_ai_pets", elapsed())),
            h_endgame
                .join()
                .unwrap_or_else(|_| panicked_module_result("clans_economy_endgame", elapsed())),
            h_p_services
                .join()
                .unwrap_or_else(|_| panicked_module_result("c4_services_world", elapsed())),
            h_p_combat
                .join()
                .unwrap_or_else(|_| panicked_module_result("c4_combat_skills", elapsed())),
            h_p_party
                .join()
                .unwrap_or_else(|_| panicked_module_result("c4_party_pets_ai", elapsed())),
            h_p_endgame
                .join()
                .unwrap_or_else(|_| panicked_module_result("c4_endgame_systems", elapsed())),
        ]
    });

    let mut pass_count = 0usize;
    let mut fail_count = 0usize;
    for m in &modules {
        pass_count += m.pass_count;
        fail_count += m.fail_count;
    }

    OracleSuiteResult {
        ok: fail_count == 0,
        total_elapsed_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        pass_count,
        fail_count,
        modules,
    }
}

/// Base INI used by isolated Layer 1 oracle servers (0 bots, observer enabled, zero auth for fast local TCP).
pub fn oracle_base_ini_content() -> &'static str {
    "[AuthServer]\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     \n\
     [GameServer]\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     allowDirectZeroAuth = true\n\
     \n\
     [WorldObserver]\n\
     enabled = true\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     \n\
     [BotPopulation]\n\
     enabled = false\n\
     backgroundResolverEnabled = false\n\
     backgroundPartyEnabled = false\n\
     opportunisticRaidsEnabled = false\n\
     starterBotsPerRace = 0\n\
     maxPlayingPopulation = 0\n\
     maxBots = 0\n\
     generatedColdBatchSize = 0\n\
     activationRadius = 0\n\
     \n\
     [ClanSimulation]\n\
     enabled = false\n\
     \n\
     [ClanWars]\n\
     enabled = false\n\
     \n\
     [Sieges]\n\
     enabled = true\n\
     botSieges = false\n\
     \n\
     [SevenSigns]\n\
     botParticipation = false\n"
}

/// Returns `true` when `dir` contains at least one lowercase `<rx>_<ry>.l2j` geodata file (`0..=40`).
pub(crate) fn dir_has_geodata_file(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.filter_map(Result::ok).any(|e| {
        let p = e.path();
        if !p.is_file() {
            return false;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let Some(stem) = name.strip_suffix(".l2j") else {
            return false;
        };
        let Some((rx_s, ry_s)) = stem.split_once('_') else {
            return false;
        };
        !rx_s.is_empty()
            && !ry_s.is_empty()
            && rx_s.bytes().all(|b| b.is_ascii_digit())
            && ry_s.bytes().all(|b| b.is_ascii_digit())
            && rx_s.parse::<u8>().is_ok_and(|v| v <= 40)
            && ry_s.parse::<u8>().is_ok_and(|v| v <= 40)
    })
}

/// Build an isolated env map enforcing `TZ=UTC` and stripping `L2NODE_GEODATA_DIR`.
pub fn oracle_env() -> HashMap<String, String> {
    let mut env = crate::checker::current_env_map();
    env.insert("TZ".to_string(), "UTC".to_string());
    env.remove("L2NODE_GEODATA_DIR");
    env
}

/// Build an isolated env map enforcing `TZ=UTC` and pointing `L2NODE_GEODATA_DIR`
/// at `data_dir/Geodata` when real lowercase `<rx>_<ry>.l2j` files exist on disk.
pub fn oracle_env_with_geodata(data_dir: &Path) -> HashMap<String, String> {
    let mut env = oracle_env();
    let geo_dir = data_dir.join("Geodata");
    if geo_dir.is_dir() && dir_has_geodata_file(&geo_dir) {
        env.insert(
            "L2NODE_GEODATA_DIR".to_string(),
            geo_dir.to_string_lossy().into_owned(),
        );
    }
    env
}

// ---------------------------------------------------------------------------
// Exhaustive 64-rule coverage matrix (55 unsupported/advisory + 9 not-executed)
// ---------------------------------------------------------------------------

/// Pillar assigned to cover a conformance rule that is currently `unsupported` or `not-executed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleCoverageTarget {
    LiveOracle(&'static str),
    LeanFsm(&'static str),
    DataAudit(&'static str),
}

impl RuleCoverageTarget {
    pub fn kind_str(self) -> &'static str {
        match self {
            Self::LiveOracle(_) => "live_oracle",
            Self::LeanFsm(_) => "lean_fsm",
            Self::DataAudit(_) => "data_audit",
        }
    }

    pub fn target_str(self) -> &'static str {
        match self {
            Self::LiveOracle(s) | Self::LeanFsm(s) | Self::DataAudit(s) => s,
        }
    }
}

/// Mapping from a non-pass conformance rule ID to its owning verifier target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleCoverageEntry {
    pub rule_id: &'static str,
    pub group: &'static str,
    pub target: RuleCoverageTarget,
    pub issue_ref: Option<&'static str>,
}

/// Exhaustive matrix covering all 55 tracked `unsupported`/advisory and 9 `not-executed` rules.
pub const RULE_COVERAGE_MATRIX: &[RuleCoverageEntry] = &[
    // --- unsupported (55) ---
    RuleCoverageEntry {
        rule_id: "alliance.management",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::alliance_management"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "arena.giran_zone",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::arena_giran_zone"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "clan.level_up_cost",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::clan_level_up_cost"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "clan_hall.functions",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::clan_hall_functions"),
        issue_ref: Some("TON14/L2Solo#212"),
    },
    RuleCoverageEntry {
        rule_id: "clan_war.period_and_cooldown",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::clan_war_lifecycle"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "damage.target_modifiers",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::damage_target_modifiers"),
        issue_ref: Some("TON14/L2Solo#293"),
    },
    RuleCoverageEntry {
        rule_id: "death.npc_kill_item_drop",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::npc_kill_item_drop"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "drop.ground_scatter_and_instances",
        group: "economy_shops_wh_trade_craft_manor",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::ground_drop_lifecycle"),
        issue_ref: Some("TON14/L2Solo#485"),
    },
    RuleCoverageEntry {
        rule_id: "effect.damage_reflection",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::DataAudit("combat_ai_pets::equipment_reflect_catalog_audit"),
        issue_ref: Some("TON14/L2Solo#486"),
    },
    RuleCoverageEntry {
        rule_id: "effect.expiry_persistence",
        group: "lobby_relog_macros_shortcuts",
        target: RuleCoverageTarget::LiveOracle("lobby_relog::buff_and_effect_relog_persistence"),
        issue_ref: Some("TON14/L2Solo#293"),
    },
    RuleCoverageEntry {
        rule_id: "geodata.barrier_garden_of_eva",
        group: "mob_ai_geodata_doors",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.Geodata.gardenBlocks"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "geodata.barrier_siege",
        group: "mob_ai_geodata_doors",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.Geodata.siegeBlocks"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "geodata.los",
        group: "mob_ai_geodata_doors",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::geodata_los_and_doors"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "karma.access_restrictions",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.PvpParty.gatekeeperRefuses"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "karma.pk_state",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.Karma.pkKillKarma"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "manor.order_and_trade",
        group: "economy_shops_wh_trade_craft_manor",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::manor_order_and_trade"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "noblesse.grant_and_status",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::noblesse_grant_and_status"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.ai.combat_loop",
        group: "mob_ai_geodata_doors",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::mob_ai_combat_loop"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.grand_boss_overlay",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::DataAudit("clans_economy_endgame::grand_boss_catalog_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.raid_entity_balance",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::raid_entity_balance_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.strong_type_max_hp_mul",
        group: "mob_ai_geodata_doors",
        target: RuleCoverageTarget::DataAudit("combat_ai_pets::strong_type_hp_mul_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "olympiad.competition",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::olympiad_competition"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "olympiad.hero_selection_and_status",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::olympiad_hero_status"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "party.membership_invariants",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::party_lifecycle"),
        issue_ref: Some("TON14/L2Solo#298"),
    },
    RuleCoverageEntry {
        rule_id: "party.reward_scope",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::party_reward_scope"),
        issue_ref: Some("TON14/L2Solo#298"),
    },
    RuleCoverageEntry {
        rule_id: "prototype.geodata_model",
        group: "mob_ai_geodata_doors",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.Geodata.decodeRegionBlock"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "pvp.config_defaults",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.Config.defaultPvpConfig"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "pvp.kill_tally",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.Pvp.tallyAfterKill"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "quest.declarative_drop_rules",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::quest_data_integrity_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "quest.quest_spawn_ownership",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::quest_data_integrity_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "quest.recipe_field_contract",
        group: "economy_shops_wh_trade_craft_manor",
        target: RuleCoverageTarget::DataAudit("clans_economy_endgame::recipe_catalog_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "quest.third_profession_routes",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::quest_data_integrity_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "regen.posture_residence",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::posture_regen_check"),
        issue_ref: Some("TON14/L2Solo#297"),
    },
    RuleCoverageEntry {
        rule_id: "sa.weapon_procs",
        group: "combat_skills_sa_effects",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::sa_weapon_procs"),
        issue_ref: Some("TON14/L2Solo#293"),
    },
    RuleCoverageEntry {
        rule_id: "seven_signs.cycle_periods",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::seven_signs_cycle"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "seven_signs.dungeon_access",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::seven_signs_dungeon_access"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "seven_signs.priest_blessing",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::seven_signs_priest_blessing"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "seven_signs.record_item",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::seven_signs_record_item"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "shop.castle_tax",
        group: "economy_shops_wh_trade_craft_manor",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::shop_castle_tax"),
        issue_ref: Some("TON14/L2Solo#359"),
    },
    RuleCoverageEntry {
        rule_id: "shop.price_resolution",
        group: "economy_shops_wh_trade_craft_manor",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::item_shop_numeric_audit"),
        issue_ref: Some("TON14/L2Solo#359"),
    },
    RuleCoverageEntry {
        rule_id: "siege.artifacts_and_capture",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::siege_artifacts_capture"),
        issue_ref: None,
    },
    // Partial/advisory: 12/17 runtime-wired vectors pass; 5/17 mercenary-* remain Unsupported until
    // mercenary ticket catalog, persistence, and spawn AI are wired in l2-server.
    RuleCoverageEntry {
        rule_id: "siege.castle_services_and_recovery",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.Siege.autoRenewAllowed"),
        issue_ref: Some("TON14/L2Solo#212"),
    },
    RuleCoverageEntry {
        rule_id: "siege.headquarters_and_siege_skills",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::siege_hq_and_skills"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "spawn.corpse_decay",
        group: "mob_ai_geodata_doors",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::spawn_corpse_decay"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "spawn.grand_boss_respawn",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::DataAudit("clans_economy_endgame::grand_boss_catalog_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "spawn.managed_spawns",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::managed_spawns_gap"),
        issue_ref: Some("TON14/L2Solo#355"),
    },
    RuleCoverageEntry {
        rule_id: "summon.pet_cubic",
        group: "pets_summons_cubics",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::pet_cubic_lifecycle"),
        issue_ref: Some("TON14/L2Solo#344"),
    },
    RuleCoverageEntry {
        rule_id: "summon.servitor_lifecycle",
        group: "pets_summons_cubics",
        target: RuleCoverageTarget::LiveOracle("combat_ai_pets::servitor_lifecycle"),
        issue_ref: Some("TON14/L2Solo#344"),
    },
    RuleCoverageEntry {
        rule_id: "npc.ai_type_assignment",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::npc_catalogue_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.dynamic_service_npcs",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::LiveOracle("town_npcs::dynamic_service_npcs_gap"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.quest_content_bindings",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::quest_data_integrity_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.skill_binding_integrity",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::npc_catalogue_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.spawn_catalogue_integrity",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::spawn_catalogue_full_gap"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.template_precedence",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::npc_catalogue_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "zone.siege_battlefield",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LeanFsm("formal/c4-spec:C4Spec.Geodata.siegeAreaContains"),
        issue_ref: None,
    },
    // --- not-executed (9) ---
    RuleCoverageEntry {
        rule_id: "content.audit_coverage",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::content_audit_coverage"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "content.cross_reference_integrity",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::content_cross_reference_gap"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "fishing.activity",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::fishing_activity"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.quest_npc_availability",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::quest_npc_availability_gap"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "npc.skill_catalogue_composition",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::npc_catalogue_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "quest.authored_reward_data",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::quest_data_integrity_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "quest.family_runtime_adapters",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::quest_data_integrity_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "quest.registry_activation",
        group: "npc_dialogs_town_services",
        target: RuleCoverageTarget::DataAudit("town_npcs::quest_data_integrity_audit"),
        issue_ref: None,
    },
    RuleCoverageEntry {
        rule_id: "rift.passage_access",
        group: "arena_olympiad_ssq_rift_fishing_epics",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::rift_passage_access"),
        issue_ref: None,
    },
];

/// Summary of verifying every `unsupported` and `not-executed` conformance rule against `RULE_COVERAGE_MATRIX`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCoverageAuditResult {
    pub ok: bool,
    pub total_non_pass: usize,
    pub covered: usize,
    pub uncovered_rules: Vec<String>,
    pub duplicate_matrix_entries: Vec<String>,
    pub stale_matrix_entries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub promoted_matrix_entries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_matrix_entries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_lean_targets: Vec<String>,
    pub by_pillar: BTreeMap<String, usize>,
}

/// Verifies every `LeanFsm("formal/c4-spec:<Namespace>.<decl>")` entry in [`RULE_COVERAGE_MATRIX`]
/// resolves to a real declaration in a `.lean` file under `formal/c4-spec/`.
pub fn verify_lean_targets_on_disk(repo_root: &Path) -> Vec<String> {
    let spec_root = repo_root.join("formal").join("c4-spec");
    let mut file_cache: HashMap<String, Option<String>> = HashMap::new();
    let mut missing = Vec::new();
    for entry in RULE_COVERAGE_MATRIX {
        let RuleCoverageTarget::LeanFsm(spec_ref) = entry.target else {
            continue;
        };
        let Some(fqn) = spec_ref.strip_prefix("formal/c4-spec:") else {
            missing.push(format!("{}: unexpected LeanFsm prefix '{spec_ref}'", entry.rule_id));
            continue;
        };
        let Some((namespace, decl)) = fqn.rsplit_once('.') else {
            missing.push(format!("{}: invalid Lean FQN '{fqn}'", entry.rule_id));
            continue;
        };
        let rel = format!("{}.lean", namespace.replace('.', "/"));
        let content_opt = file_cache
            .entry(rel.clone())
            .or_insert_with(|| fs::read_to_string(spec_root.join(&rel)).ok());
        let Some(content) = content_opt else {
            missing.push(format!("{}: missing Lean file formal/c4-spec/{rel}", entry.rule_id));
            continue;
        };
        let has_ns = content
            .lines()
            .any(|l| l.trim() == format!("namespace {namespace}"));
        let has_decl = content.lines().any(|l| {
            let t = l.trim_start();
            for kw in ["def ", "theorem ", "structure ", "inductive ", "abbrev "] {
                if let Some(rest) = t.strip_prefix(kw) {
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'')
                        .collect();
                    if name == decl {
                        return true;
                    }
                }
            }
            false
        });
        if !has_ns || !has_decl {
            missing.push(format!(
                "{}: declaration '{fqn}' not found in formal/c4-spec/{rel}",
                entry.rule_id
            ));
        }
    }
    missing.sort();
    missing
}

/// Cross-checks `conformance-report.json` non-pass rules against [`RULE_COVERAGE_MATRIX`].
pub fn check_rule_coverage(conformance: &ConformanceReportResult) -> RuleCoverageAuditResult {
    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut duplicate_matrix_entries = Vec::new();
    let mut map: HashMap<&'static str, &'static RuleCoverageEntry> = HashMap::new();
    for entry in RULE_COVERAGE_MATRIX {
        if !seen.insert(entry.rule_id) {
            duplicate_matrix_entries.push(entry.rule_id.to_string());
        } else {
            map.insert(entry.rule_id, entry);
        }
    }
    duplicate_matrix_entries.sort();

    let mut non_pass: Vec<&str> = conformance
        .unsupported_rules
        .iter()
        .chain(conformance.not_executed_rules.iter())
        .map(String::as_str)
        .collect();
    non_pass.sort_unstable();
    non_pass.dedup();

    let non_pass_set: HashSet<&str> = non_pass.iter().copied().collect();
    let passed_set: HashSet<&str> = conformance.passed_rules.iter().map(String::as_str).collect();
    let failed_set: HashSet<&str> = conformance.failed_rules.iter().map(String::as_str).collect();
    let mut uncovered_rules = Vec::new();
    let mut by_pillar: BTreeMap<String, usize> = BTreeMap::new();
    let mut covered = 0usize;

    for rule_id in &non_pass {
        if let Some(entry) = map.get(rule_id) {
            covered += 1;
            *by_pillar
                .entry(entry.target.kind_str().to_string())
                .or_insert(0) += 1;
        } else {
            uncovered_rules.push((*rule_id).to_string());
        }
    }

    let mut promoted_matrix_entries = Vec::new();
    let mut failed_matrix_entries = Vec::new();
    let mut stale_matrix_entries = Vec::new();
    for &id in map.keys() {
        if non_pass_set.contains(id) {
            continue;
        }
        if passed_set.contains(id) {
            promoted_matrix_entries.push(id.to_string());
        } else if failed_set.contains(id) {
            failed_matrix_entries.push(id.to_string());
        } else {
            stale_matrix_entries.push(id.to_string());
        }
    }
    promoted_matrix_entries.sort();
    failed_matrix_entries.sort();
    stale_matrix_entries.sort();

    let ok = uncovered_rules.is_empty()
        && duplicate_matrix_entries.is_empty()
        && stale_matrix_entries.is_empty();
    RuleCoverageAuditResult {
        ok,
        total_non_pass: non_pass.len(),
        covered,
        uncovered_rules,
        duplicate_matrix_entries,
        stale_matrix_entries,
        promoted_matrix_entries,
        failed_matrix_entries,
        missing_lean_targets: Vec::new(),
        by_pillar,
    }
}

/// Cross-checks `conformance-report.json` non-pass rules AND verifies all `LeanFsm` targets on disk.
pub fn check_rule_coverage_with_root(
    conformance: &ConformanceReportResult,
    repo_root: &Path,
) -> RuleCoverageAuditResult {
    let mut res = check_rule_coverage(conformance);
    let missing = verify_lean_targets_on_disk(repo_root);
    if !missing.is_empty() {
        res.ok = false;
        res.missing_lean_targets = missing;
    }
    res
}

// ---------------------------------------------------------------------------
// Static scan: unwired `pub fn` items & oracle refs (backed by `syn` AST)
// ---------------------------------------------------------------------------

pub use ast_wiring::{
    layer1_server_uses_crate_symbols, scan_unwired_rules_core, UnwiredRuleFn,
    UnwiredRulesScanResult, STATIC_WIRING_NOTE,
};

fn blank_line_ranges(scrubbed: &str, ranges: &[(usize, usize)]) -> String {
    if ranges.is_empty() {
        return scrubbed.to_string();
    }
    let mut out = String::with_capacity(scrubbed.len());
    for (idx, line) in scrubbed.lines().enumerate() {
        let line_no = idx + 1;
        let in_range = ranges
            .iter()
            .any(|&(start, end)| line_no >= start && line_no <= end);
        if !in_range {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Strips Rust line/block comments, string/char literals, and strictly non-production
/// (`#[cfg(test)]`, `#[cfg(kani)]`, `#[cfg(all(...))]`, `#[test]`, etc.) items from source text.
/// Preserves line numbers for accurate reporting by reusing `crate::ci_guard`'s lexer and
/// non-production range finder.
pub fn strip_rust_comments_strings_and_tests(src: &str) -> String {
    let lexed = crate::ci_guard::lex_rust_source(src);
    let non_prod_ranges = crate::ci_guard::find_non_prod_line_ranges(&lexed.scrubbed);
    blank_line_ranges(&lexed.scrubbed, &non_prod_ranges)
}

/// Strips comments, string/char literals, test/kani items, `#[cfg(feature = "bots")]`,
/// and `#[cfg_attr(not(feature = "bots"), allow(dead_code))]` items from Layer-1 `l2-server` files.
pub fn strip_rust_comments_strings_tests_and_bots(src: &str) -> String {
    let lexed = crate::ci_guard::lex_rust_source(src);
    let non_layer1 = crate::ci_guard::find_non_layer1_line_ranges(src, &lexed.scrubbed);
    blank_line_ranges(&lexed.scrubbed, &non_layer1)
}
