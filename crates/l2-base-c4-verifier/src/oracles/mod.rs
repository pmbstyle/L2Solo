//! Unified Layer 1 (Base C4 Game, 0 bots) live TCP & catalog oracle suite.
//!
//! All oracle modules follow strict judge/executor separation:
//! - Freshly bootstrapped isolated `--no-default-features` server instances
//! - ZERO manual SQL `INSERT`/`UPDATE`/`DELETE` outcome seeding
//! - Read-only SQLite inspection via `OpenFlags::SQLITE_OPEN_READ_ONLY`
//! - Paired positive + negative controls on the same fixture
//! - Collects every `PASS` and `FAIL` verdict without short-circuiting

pub mod clans_economy_endgame;
pub mod combat_ai_pets;
pub mod lobby_relog;
pub mod town_npcs;
pub mod world_npc_sweep;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;

use crate::checker::ConformanceReportResult;
use crate::cli::OracleModuleName;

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

/// Aggregate result across all 4 live TCP & catalog oracle modules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OracleSuiteResult {
    pub ok: bool,
    pub total_elapsed_ms: u64,
    pub pass_count: usize,
    pub fail_count: usize,
    pub modules: Vec<OracleModuleResult>,
}

/// Shared configuration passed into every oracle module.
#[derive(Clone, Debug)]
pub struct OracleConfig {
    pub repo_root: PathBuf,
    pub binary_path: PathBuf,
    pub data_dir: PathBuf,
    pub timeout: Duration,
}

/// Accumulates verdicts inside one oracle module without short-circuiting.
pub struct OracleCtx {
    pub module: &'static str,
    pub checks: Vec<OracleCheck>,
    pub server_log_tail: Option<String>,
}

impl OracleCtx {
    pub fn new(module: &'static str) -> Self {
        Self {
            module,
            checks: Vec::new(),
            server_log_tail: None,
        }
    }

    pub fn pass(&mut self, id: impl Into<String>, group: &str, message: impl Into<String>) {
        self.checks.push(OracleCheck {
            id: id.into(),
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
        self.checks.push(OracleCheck {
            id: id.into(),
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
        self.checks.push(OracleCheck {
            id: id.into(),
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

/// Runs one diagnostic live TCP & catalog oracle module without short-circuiting.
pub fn run_oracle_module(module: OracleModuleName, config: &OracleConfig) -> OracleModuleResult {
    match module {
        OracleModuleName::LobbyRelog => lobby_relog::run(config),
        OracleModuleName::TownNpcs => town_npcs::run(config),
        OracleModuleName::CombatAiPets => combat_ai_pets::run(config),
        OracleModuleName::ClansEconomyEndgame => clans_economy_endgame::run(config),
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

/// Runs all 4 isolated ephemeral-port live TCP & catalog oracle modules concurrently
/// via `std::thread::scope`, preserving deterministic module ordering in the result.
pub fn run_all_oracles(config: &OracleConfig) -> OracleSuiteResult {
    let start = Instant::now();
    let modules = std::thread::scope(|s| {
        let h_lobby = s.spawn(|| lobby_relog::run(config));
        let h_towns = s.spawn(|| town_npcs::run(config));
        let h_combat = s.spawn(|| combat_ai_pets::run(config));
        let h_endgame = s.spawn(|| clans_economy_endgame::run(config));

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
// Exhaustive 63-rule coverage matrix (54 unsupported + 9 not-executed)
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

/// Exhaustive matrix covering all 54 `unsupported` and 9 `not-executed` rules.
pub const RULE_COVERAGE_MATRIX: &[RuleCoverageEntry] = &[
    // --- unsupported (54) ---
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
        target: RuleCoverageTarget::DataAudit("clans_economy_endgame::raid_entity_balance_audit"),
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
        target: RuleCoverageTarget::DataAudit("clans_economy_endgame::item_shop_numeric_audit"),
        issue_ref: Some("TON14/L2Solo#359"),
    },
    RuleCoverageEntry {
        rule_id: "siege.artifacts_and_capture",
        group: "clans_wars_alliances_kh_sieges",
        target: RuleCoverageTarget::LiveOracle("clans_economy_endgame::siege_artifacts_capture"),
        issue_ref: None,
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
// Static scan: unwired `pub fn` items in `crates/l2-c4-rules-core/src/`
// ---------------------------------------------------------------------------

/// One `pub fn` declared in `crates/l2-c4-rules-core/src/` without a non-test reference in `crates/l2-server/src/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnwiredRuleFn {
    pub name: String,
    pub file: String,
    pub line: usize,
    pub called_internally: bool,
}

/// Result of scanning `crates/l2-c4-rules-core/src/` for `pub fn` runtime wiring.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnwiredRulesScanResult {
    pub ok: bool,
    pub total_pub_fns: usize,
    pub wired_count: usize,
    pub unwired: Vec<UnwiredRuleFn>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Strips Rust line/block comments, string/char literals, and strictly non-production
/// (`#[cfg(test)]`, `#[cfg(kani)]`, `#[cfg(all(...))]`, `#[test]`, etc.) items from source text.
/// Preserves line numbers for accurate reporting by reusing `crate::ci_guard`'s lexer and
/// non-production range finder.
pub fn strip_rust_comments_strings_and_tests(src: &str) -> String {
    let lexed = crate::ci_guard::lex_rust_source(src);
    let non_prod_ranges = crate::ci_guard::find_non_prod_line_ranges(&lexed.scrubbed);
    if non_prod_ranges.is_empty() {
        return lexed.scrubbed;
    }
    let mut out = String::with_capacity(lexed.scrubbed.len());
    for (idx, line) in lexed.scrubbed.lines().enumerate() {
        let line_no = idx + 1;
        let in_non_prod = non_prod_ranges
            .iter()
            .any(|&(start, end)| line_no >= start && line_no <= end);
        if !in_non_prod {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn count_ident_occurrences(haystack: &str, ident: &str) -> usize {
    let h = haystack.as_bytes();
    let n = ident.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return 0;
    }
    let mut count = 0usize;
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(ident) {
        let idx = start + rel;
        let end = idx + n.len();
        let before_ok = idx == 0 || !is_ident_byte(h[idx - 1]);
        let after_ok = end == h.len() || !is_ident_byte(h[end]);
        if before_ok && after_ok {
            count += 1;
        }
        start = end;
    }
    count
}

fn extract_pub_fns(cleaned: &str) -> Vec<(String, usize)> {
    // Only extract free top-level/module-level `pub fn` items, excluding inherent/trait `impl` methods
    // (whose generic names like `as_str`/`parse`/`is_eligible` cause false-positive matches in l2-server).
    let mut out = Vec::new();
    let mut brace_depth = 0usize;
    let mut impl_depths: Vec<usize> = Vec::new();
    let mut pending_impl = false;

    for (idx, line) in cleaned.lines().enumerate() {
        let trimmed = line.trim_start();
        let in_impl = !impl_depths.is_empty();

        if !in_impl && (trimmed.starts_with("impl ") || trimmed.starts_with("impl<")) {
            pending_impl = true;
        }

        if !in_impl {
            let after_pub = if let Some(rest) = trimmed.strip_prefix("pub const fn ") {
                Some(rest)
            } else if let Some(rest) = trimmed.strip_prefix("pub async fn ") {
                Some(rest)
            } else {
                trimmed.strip_prefix("pub fn ")
            };
            if let Some(rest) = after_pub {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    out.push((name, idx + 1));
                }
            }
        }

        for ch in line.chars() {
            match ch {
                '{' => {
                    brace_depth += 1;
                    if pending_impl {
                        impl_depths.push(brace_depth);
                        pending_impl = false;
                    }
                }
                '}' => {
                    if impl_depths.last() == Some(&brace_depth) {
                        impl_depths.pop();
                    }
                    brace_depth = brace_depth.saturating_sub(1);
                }
                ';' if pending_impl => pending_impl = false,
                _ => {}
            }
        }
    }
    out
}

fn collect_rs_files(dir: &Path, skip_test_files: bool, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("Directory not found: {}", dir.display()));
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed reading {}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed reading dir entry in {}: {e}", dir.display()))?;
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if skip_test_files && (name == "tests" || name == "bots") {
                continue;
            }
            collect_rs_files(&path, skip_test_files, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if skip_test_files
                && (name.ends_with("_tests.rs")
                    || name.ends_with("_test.rs")
                    || name == "tests.rs")
            {
                continue;
            }
            out.push(path);
        }
    }
    Ok(())
}

fn scan_use_stmt_end(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0usize;
    let mut end = start;
    while end < bytes.len() {
        match bytes[end] {
            b'{' => depth += 1,
            b'}' if depth == 0 => break,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let mut look = end + 1;
                    while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                        look += 1;
                    }
                    if look >= bytes.len() || bytes[look] != b';' {
                        return end;
                    }
                    return look;
                }
            }
            b';' => break,
            _ => {}
        }
        end += 1;
    }
    end
}

fn parse_use_tree_items(tree: &str, out: &mut Vec<(String, String, bool)>) {
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut parts = Vec::new();
    for (idx, ch) in tree.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(tree[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = tree[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if let Some(brace_open) = part.find('{') {
            let mut sub_depth = 0usize;
            let mut matching_close = None;
            for (rel, ch) in part[brace_open..].char_indices() {
                match ch {
                    '{' => sub_depth += 1,
                    '}' => {
                        sub_depth -= 1;
                        if sub_depth == 0 {
                            matching_close = Some(brace_open + rel);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(brace_close) = matching_close {
                parse_use_tree_items(&part[brace_open + 1..brace_close], out);
            }
            continue;
        }
        if let Some((orig, alias)) = part.split_once(" as ") {
            let orig_trimmed = orig.trim();
            let orig_leaf = orig_trimmed.rsplit("::").next().unwrap_or("").trim();
            let alias_ident = alias.trim();
            if !orig_leaf.is_empty() && !alias_ident.is_empty() {
                // Only record `self as alias` or lowercase snake_case module aliases (excluding `_`) for `<alias>::item` resolution.
                let is_mod_alias = alias_ident != "_"
                    && (orig_leaf == "self"
                        || (orig_leaf.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                            && !orig_leaf.chars().any(|c| c.is_ascii_uppercase())));
                out.push((orig_leaf.to_string(), alias_ident.to_string(), is_mod_alias));
            }
        } else {
            let leaf = part.rsplit("::").next().unwrap_or("").trim();
            if !leaf.is_empty() && leaf != "self" && leaf != "*" {
                out.push((leaf.to_string(), leaf.to_string(), false));
            }
        }
    }
}

/// Extracts all `crate_name` item names actually referenced in one `ci_guard`-stripped
/// source file (either via a direct `<crate_name>::...::<name>` path or via a
/// `use <crate_name>::...;` import whose local identifier appears in non-`use` code),
/// returning `(referenced_names, non_use_code)`.
fn extract_crate_refs_with_code(cleaned: &str, crate_name: &str) -> (HashSet<String>, String) {
    let prefix = format!("{crate_name}::");
    let mut non_use_code = String::with_capacity(cleaned.len());
    let mut imported_pairs: Vec<(String, String, bool)> = Vec::new();
    let mut has_glob_import = false;

    let bytes = cleaned.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        let at_word_start = i == 0 || !is_ident_byte(bytes[i - 1]);
        if at_word_start && cleaned[i..].starts_with("use") {
            let after_use = i + 3;
            if after_use < len && bytes[after_use].is_ascii_whitespace() {
                // Scan forward to the terminating `;` (or unmatched `}`) of the `use` statement.
                let end = scan_use_stmt_end(bytes, after_use);
                let stmt_raw = &cleaned[after_use..end];
                let stmt: String = stmt_raw.split_whitespace().collect::<Vec<_>>().join(" ");
                let stmt = stmt.replace(" :: ", "::").replace(":: ", "::").replace(" ::", "::");
                if let Some(rest) = stmt.strip_prefix(&prefix) {
                    if rest.contains('*') {
                        has_glob_import = true;
                    }
                    parse_use_tree_items(rest, &mut imported_pairs);
                }
                // Preserve newlines so code offsets stay clean.
                for b in &bytes[i..end.min(len)] {
                    if *b == b'\n' {
                        non_use_code.push('\n');
                    } else {
                        non_use_code.push(' ');
                    }
                }
                i = (end + 1).min(len);
                continue;
            }
        }
        let ch = cleaned[i..].chars().next().unwrap_or(' ');
        non_use_code.push(ch);
        i += ch.len_utf8();
    }

    let mut refs = HashSet::new();
    // Track ONLY genuine module aliases (`use crate_name::submod as alias;` / `{self as alias}`) so `alias::item` resolves
    // without treating type/enum aliases (`Bar as B`) as module namespaces or inserting literal `"self"` into `refs`.
    let mut module_aliases: Vec<String> = Vec::new();
    for (orig, local, is_mod_alias) in &imported_pairs {
        if local == "_" {
            continue;
        }
        if count_ident_occurrences(&non_use_code, local) > 0 {
            if orig != "self" {
                refs.insert(orig.clone());
            }
            if *is_mod_alias {
                module_aliases.push(local.clone());
            }
        }
    }

    // Walk direct `<crate_name>::...::<ident>` and `<alias>::...::<ident>` qualified paths in non-`use` code.
    let mut prefixes = vec![prefix.clone()];
    for alias in module_aliases {
        prefixes.push(format!("{alias}::"));
    }
    let nc_bytes = non_use_code.as_bytes();
    for pfx in &prefixes {
        let mut search_from = 0usize;
        while let Some(rel) = non_use_code[search_from..].find(pfx.as_str()) {
            let idx = search_from + rel;
            let before_ok = idx == 0 || (!is_ident_byte(nc_bytes[idx - 1]) && nc_bytes[idx - 1] != b':');
            search_from = idx + pfx.len();
            if !before_ok {
                continue;
            }
            let mut cur = idx + pfx.len();
            let mut last_ident: Option<&str> = None;
            loop {
                let ident_start = cur;
                while cur < nc_bytes.len() && is_ident_byte(nc_bytes[cur]) {
                    cur += 1;
                }
                if cur == ident_start {
                    break;
                }
                last_ident = Some(&non_use_code[ident_start..cur]);
                if non_use_code[cur..].starts_with("::") {
                    cur += 2;
                } else {
                    break;
                }
            }
            if let Some(leaf) = last_ident {
                refs.insert(leaf.to_string());
            }
            search_from = cur.max(idx + pfx.len());
        }
    }

    if has_glob_import {
        // Record sentinel so caller knows this file uses `use <crate_name>::...::*;`.
        refs.insert("*".to_string());
    }
    (refs, non_use_code)
}

/// Returns the subset of `symbols` from `crate_name` that are actually used in non-`use`,
/// non-test Layer 1 `crates/l2-server/src/` code (excluding `game_server/bots/`).
pub fn layer1_server_uses_crate_symbols(
    repo_root: &Path,
    crate_name: &str,
    symbols: &[&str],
) -> Result<HashSet<String>, String> {
    let server_dir = repo_root.join("crates").join("l2-server").join("src");
    let mut server_files = Vec::new();
    collect_rs_files(&server_dir, true, &mut server_files)?;
    let mut used = HashSet::new();
    for path in &server_files {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let cleaned = strip_rust_comments_strings_and_tests(&raw);
        let (file_refs, non_use_code) = extract_crate_refs_with_code(&cleaned, crate_name);
        let has_glob = file_refs.contains("*");
        for &sym in symbols {
            if !used.contains(sym)
                && (file_refs.contains(sym)
                    || (has_glob && count_ident_occurrences(&non_use_code, sym) > 0))
            {
                used.insert(sym.to_string());
            }
        }
        if used.len() == symbols.len() {
            break;
        }
    }
    Ok(used)
}

/// Discovers Layer-1 workspace crates under `<repo_root>/crates/*`, excluding
/// `l2-server`, `l2-c4-conformance`, `l2-base-c4-verifier`, and all 13 `BOT_CRATES`.
fn discover_layer1_core_crates(repo_root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let crates_dir = repo_root.join("crates");
    let entries = fs::read_dir(&crates_dir)
        .map_err(|e| format!("Failed reading {}: {e}", crates_dir.display()))?;
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed reading dir entry in {}: {e}", crates_dir.display()))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if matches!(dir_name, "l2-server" | "l2-c4-conformance" | "l2-base-c4-verifier")
            || crate::checker::BOT_CRATES.contains(&dir_name)
        {
            continue;
        }
        let src_dir = path.join("src");
        if src_dir.is_dir() {
            out.push((dir_name.replace('-', "_"), src_dir));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Extracts `pub use <dep_crate>::...;` re-exports from a stripped Rust source file,
/// returning `Vec<(dep_crate, orig_name, exported_name)>` where `"*"` marks a glob re-export.
fn extract_pub_use_reexports(
    cleaned: &str,
    known_crates: &HashSet<String>,
) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let bytes = cleaned.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        let at_word_start = i == 0 || !is_ident_byte(bytes[i - 1]);
        if at_word_start && cleaned[i..].starts_with("pub") {
            let mut cur = i + 3;
            while cur < len && bytes[cur].is_ascii_whitespace() {
                cur += 1;
            }
            if cleaned[cur..].starts_with("use")
                && cur + 3 < len
                && bytes[cur + 3].is_ascii_whitespace()
            {
                let after_use = cur + 3;
                let end = scan_use_stmt_end(bytes, after_use);
                let stmt_raw = &cleaned[after_use..end];
                let stmt: String = stmt_raw.split_whitespace().collect::<Vec<_>>().join(" ");
                let stmt = stmt.replace(" :: ", "::").replace(":: ", "::").replace(" ::", "::");
                if let Some((dep, rest)) = stmt.split_once("::") {
                    let dep_ident = dep.trim();
                    if known_crates.contains(dep_ident) {
                        if rest.contains('*') {
                            out.push((dep_ident.to_string(), "*".to_string(), "*".to_string()));
                        } else {
                            let mut items = Vec::new();
                            parse_use_tree_items(rest, &mut items);
                            for (orig, local, _) in items {
                                if orig != "self" && local != "_" {
                                    out.push((dep_ident.to_string(), orig, local));
                                }
                            }
                        }
                    }
                }
                i = (end + 1).min(len);
                continue;
            }
        }
        let ch = cleaned[i..].chars().next().unwrap_or(' ');
        i += ch.len_utf8();
    }
    out
}

/// Extracts `(fn_name, body_text, impl_type_opt)` definitions from a stripped Rust source file.
fn extract_fn_defs_with_bodies(cleaned: &str) -> Vec<(String, String, Option<String>)> {
    let mut out = Vec::new();
    let lines: Vec<&str> = cleaned.lines().collect();
    let mut brace_depth = 0usize;
    let mut impl_stack: Vec<(usize, Option<String>)> = Vec::new();
    let mut pending_impl: Option<Option<String>> = None;
    let mut pending_fn: Option<(String, Option<String>, usize, String, bool)> = None;
    // (fn_name, impl_type_opt, open_depth, body_acc, body_started)

    fn strip_fn_prefix(trimmed: &str) -> Option<&str> {
        let mut s = trimmed;
        if let Some(rest) = s.strip_prefix("pub") {
            let after_pub = rest.trim_start();
            if after_pub.starts_with('(') {
                if let Some(close) = after_pub.find(')') {
                    s = after_pub[close + 1..].trim_start();
                } else {
                    return None;
                }
            } else if after_pub.len() < rest.len() {
                s = after_pub;
            }
        }
        for kw in ["const ", "async ", "unsafe ", "extern \"C\" "] {
            if let Some(rest) = s.strip_prefix(kw) {
                s = rest.trim_start();
            }
        }
        s.strip_prefix("fn ")
    }

    fn parse_impl_type(trimmed: &str) -> Option<String> {
        let rest = if let Some(r) = trimmed.strip_prefix("impl<") {
            // Skip balanced generic parameters `<...>`.
            let mut d = 1usize;
            let mut pos = None;
            for (idx, ch) in r.char_indices() {
                match ch {
                    '<' => d += 1,
                    '>' => {
                        d -= 1;
                        if d == 0 {
                            pos = Some(idx + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            r.get(pos?..)?
        } else {
            trimmed.strip_prefix("impl ")?
        };
        let rest = rest.trim_start();
        let target = if let Some((_, after_for)) = rest.split_once(" for ") {
            after_for.trim_start()
        } else {
            rest
        };
        let ty: String = target
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
            .next()
            .unwrap_or("")
            .rsplit("::")
            .next()
            .unwrap_or("")
            .to_string();
        (!ty.is_empty()).then_some(ty)
    }

    for line in lines {
        let trimmed = line.trim_start();
        let in_fn_body = pending_fn.as_ref().is_some_and(|p| p.4);

        if !in_fn_body && impl_stack.is_empty() && (trimmed.starts_with("impl ") || trimmed.starts_with("impl<")) {
            pending_impl = Some(parse_impl_type(trimmed));
        }
        if pending_fn.is_none() {
            let impl_ty = impl_stack.last().and_then(|(_, t)| t.clone());
            // Only parse top-level or impl-level functions (not nested helper fns inside fn bodies).
            let at_item_depth = impl_stack.is_empty() && brace_depth == 0
                || impl_stack.last().is_some_and(|(d, _)| *d == brace_depth);
            if at_item_depth {
                if let Some(rest) = strip_fn_prefix(trimmed) {
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        pending_fn = Some((name, impl_ty, brace_depth, String::new(), false));
                    }
                }
            }
        }

        for ch in line.chars() {
            match ch {
                '{' => {
                    brace_depth += 1;
                    if let Some(ty) = pending_impl.take() {
                        impl_stack.push((brace_depth, ty));
                    } else if let Some(ref mut pf) = pending_fn {
                        if !pf.4 {
                            pf.2 = brace_depth;
                            pf.4 = true;
                        } else {
                            pf.3.push(ch);
                        }
                    }
                }
                '}' => {
                    if impl_stack.last().is_some_and(|(d, _)| *d == brace_depth) {
                        impl_stack.pop();
                    }
                    if let Some(ref mut pf) = pending_fn {
                        if pf.4 && brace_depth == pf.2 {
                            if let Some((name, impl_ty, _, body, _)) = pending_fn.take() {
                                out.push((name, body, impl_ty));
                            }
                        } else if pf.4 {
                            pf.3.push(ch);
                        }
                    }
                    brace_depth = brace_depth.saturating_sub(1);
                }
                ';' => {
                    if pending_impl.is_some() {
                        pending_impl = None;
                    }
                    if pending_fn.as_ref().is_some_and(|p| !p.4) {
                        pending_fn = None;
                    } else if let Some(ref mut pf) = pending_fn {
                        pf.3.push(ch);
                    }
                }
                _ => {
                    if let Some(ref mut pf) = pending_fn {
                        if pf.4 {
                            pf.3.push(ch);
                        }
                    }
                }
            }
        }
        if let Some(ref mut pf) = pending_fn {
            if pf.4 {
                pf.3.push('\n');
            }
        }
    }
    out
}

/// Returns `true` if `ident` appears as a free-function call (`ident(` or `ident::<`) in `code`,
/// ignoring member accesses (`.ident(`), local variables, fields, and parameter names.
fn has_free_call(code: &str, ident: &str) -> bool {
    let b = code.as_bytes();
    let n = ident.as_bytes();
    if n.is_empty() || n.len() > b.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(rel) = code[start..].find(ident) {
        let idx = start + rel;
        let end = idx + n.len();
        let before_ok = idx == 0 || (!is_ident_byte(b[idx - 1]) && b[idx - 1] != b'.');
        let after_ok = end == b.len() || !is_ident_byte(b[end]);
        if before_ok && after_ok {
            let tail = code[end..].trim_start();
            if tail.starts_with('(') || tail.starts_with("::<") {
                return true;
            }
        }
        start = end;
    }
    false
}

/// Extracts all full `use <dep>::...;` statements (including multi-line brace trees) from `cleaned`.
fn extract_dep_use_stmts(cleaned: &str, dep: &str) -> String {
    let prefix = format!("{dep}::");
    let bytes = cleaned.as_bytes();
    let len = bytes.len();
    let mut out = String::new();
    let mut i = 0usize;
    while i < len {
        let at_word_start = i == 0 || !is_ident_byte(bytes[i - 1]);
        if at_word_start && cleaned[i..].starts_with("use") {
            let after_use = i + 3;
            if after_use < len && bytes[after_use].is_ascii_whitespace() {
                let end = scan_use_stmt_end(bytes, after_use);
                let stmt_raw = &cleaned[after_use..end];
                let norm = stmt_raw
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .replace(" :: ", "::")
                    .replace(":: ", "::")
                    .replace(" ::", "::");
                if norm.starts_with(&prefix) {
                    out.push_str("use ");
                    out.push_str(stmt_raw);
                    out.push_str(";\n");
                }
                i = (end + 1).min(len);
                continue;
            }
        }
        let ch = cleaned[i..].chars().next().unwrap_or(' ');
        i += ch.len_utf8();
    }
    out
}

fn fn_node_key(fn_name: &str, impl_ty: Option<&str>) -> String {
    match impl_ty {
        Some(ty) => format!("{ty}::{fn_name}"),
        None => fn_name.to_string(),
    }
}

/// Returns `true` if `ident` appears as a method/associated call (`.ident(` or `::ident(`) in `code`.
fn has_method_or_assoc_call(code: &str, ident: &str) -> bool {
    let b = code.as_bytes();
    let n = ident.as_bytes();
    if n.is_empty() || n.len() > b.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(rel) = code[start..].find(ident) {
        let idx = start + rel;
        let end = idx + n.len();
        let after_ok = end == b.len() || !is_ident_byte(b[end]);
        let before_dot = idx > 0 && b[idx - 1] == b'.';
        let before_colons = idx >= 2 && b[idx - 1] == b':' && b[idx - 2] == b':';
        if after_ok && (before_dot || before_colons) {
            let tail = code[end..].trim_start();
            if tail.starts_with('(') || tail.starts_with("::<") {
                return true;
            }
        }
        start = end;
    }
    false
}

/// Scans `crates/l2-c4-rules-core/src/` for `pub fn` items and verifies each is transitively
/// reachable from Layer-1 non-test `crates/l2-server/src/` code (excluding `game_server/bots/`)
/// through Layer-1 core crates and `pub use` re-exports (excluding bot crates,
/// `l2-c4-conformance`, and `l2-base-c4-verifier`).
pub fn scan_unwired_rules_core(repo_root: &Path) -> UnwiredRulesScanResult {
    let rules_crate = "l2_c4_rules_core";
    let rules_dir = repo_root.join("crates").join("l2-c4-rules-core").join("src");
    let server_dir = repo_root.join("crates").join("l2-server").join("src");
    let mut rule_files = Vec::new();
    let mut server_files = Vec::new();

    if let Err(err) = collect_rs_files(&rules_dir, true, &mut rule_files)
        .and_then(|()| collect_rs_files(&server_dir, true, &mut server_files))
    {
        return UnwiredRulesScanResult {
            ok: false,
            total_pub_fns: 0,
            wired_count: 0,
            unwired: Vec::new(),
            error: Some(err),
        };
    }

    let core_crates = match discover_layer1_core_crates(repo_root) {
        Ok(c) => c,
        Err(err) => {
            return UnwiredRulesScanResult {
                ok: false,
                total_pub_fns: 0,
                wired_count: 0,
                unwired: Vec::new(),
                error: Some(err),
            };
        }
    };
    let known_crates: HashSet<String> = core_crates.iter().map(|(c, _)| c.clone()).collect();

    // 1. Collect declared `pub fn` items in `l2-c4-rules-core/src/` and build corpus for `called_internally`.
    let mut rules_corpus = String::new();
    let mut declared: Vec<(String, String, usize)> = Vec::new();
    for path in &rule_files {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                return UnwiredRulesScanResult {
                    ok: false,
                    total_pub_fns: 0,
                    wired_count: 0,
                    unwired: Vec::new(),
                    error: Some(format!("Failed reading {}: {e}", path.display())),
                };
            }
        };
        let cleaned = strip_rust_comments_strings_and_tests(&raw);
        let rel = path
            .strip_prefix(repo_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        for (name, line) in extract_pub_fns(&cleaned) {
            declared.push((name, rel.clone(), line));
        }
        rules_corpus.push_str(&cleaned);
        rules_corpus.push('\n');
    }

    // 2. Index every Layer-1 core crate: definitions, `impl` methods by type, `pub use` re-exports, and file texts.
    struct CoreFileData {
        cleaned: String,
        fns: Vec<(String, String, Option<String>)>,
    }
    let mut crate_files_data: HashMap<String, Vec<CoreFileData>> = HashMap::new();
    let mut crate_defined_free_fns: HashMap<String, HashSet<String>> = HashMap::new();
    let mut crate_type_methods: HashMap<String, HashMap<String, HashSet<String>>> = HashMap::new();
    let mut reexport_edges: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
    let mut glob_reexports: HashMap<String, Vec<String>> = HashMap::new();

    for (crate_ident, src_dir) in &core_crates {
        let mut files = Vec::new();
        if let Err(err) = collect_rs_files(src_dir, true, &mut files) {
            return UnwiredRulesScanResult {
                ok: false,
                total_pub_fns: 0,
                wired_count: 0,
                unwired: Vec::new(),
                error: Some(err),
            };
        }
        let mut fdatas = Vec::with_capacity(files.len());
        let free_set = crate_defined_free_fns.entry(crate_ident.clone()).or_default();
        let tm_map = crate_type_methods.entry(crate_ident.clone()).or_default();
        for path in &files {
            let raw = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    return UnwiredRulesScanResult {
                        ok: false,
                        total_pub_fns: 0,
                        wired_count: 0,
                        unwired: Vec::new(),
                        error: Some(format!("Failed reading {}: {e}", path.display())),
                    };
                }
            };
            let cleaned = strip_rust_comments_strings_and_tests(&raw);
            let fns = extract_fn_defs_with_bodies(&cleaned);
            for (name, _, impl_ty) in &fns {
                if let Some(ty) = impl_ty {
                    tm_map.entry(ty.clone()).or_default().insert(name.clone());
                } else {
                    free_set.insert(name.clone());
                }
            }
            let reexports = extract_pub_use_reexports(&cleaned, &known_crates);
            for (dep, orig, exported) in &reexports {
                if dep == crate_ident {
                    continue;
                }
                if orig == "*" && exported == "*" {
                    let list = glob_reexports.entry(crate_ident.clone()).or_default();
                    if !list.contains(dep) {
                        list.push(dep.clone());
                    }
                } else {
                    reexport_edges
                        .entry((crate_ident.clone(), exported.clone()))
                        .or_default()
                        .push((dep.clone(), orig.clone()));
                }
            }
            fdatas.push(CoreFileData {
                cleaned,
                fns,
            });
        }
        crate_files_data.insert(crate_ident.clone(), fdatas);
    }

    // 3. Build call graph edges `(caller_crate, caller_key) -> (callee_crate, callee_key)`.
    // Free functions use `fn_name`; `impl` methods use `Type::method` so distinct types never collide.
    let mut call_edges: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
    for (crate_ident, fdatas) in &crate_files_data {
        let local_free_fns = crate_defined_free_fns.get(crate_ident);
        let local_type_methods = crate_type_methods.get(crate_ident);
        for fd in fdatas {
            let mut dep_refs_cache: Vec<(String, HashSet<String>, String)> = Vec::new();
            for dep in &known_crates {
                if dep == crate_ident {
                    continue;
                }
                let dep_pfx = format!("{dep}::");
                if !fd.cleaned.contains(&dep_pfx) {
                    continue;
                }
                let (refs, _non_use) = extract_crate_refs_with_code(&fd.cleaned, dep);
                if !refs.is_empty() {
                    let dep_use_stmts = extract_dep_use_stmts(&fd.cleaned, dep);
                    dep_refs_cache.push((dep.clone(), refs, dep_use_stmts));
                }
            }

            for (fn_name, body, caller_impl_ty) in &fd.fns {
                if body.is_empty() {
                    continue;
                }
                let caller = (
                    crate_ident.clone(),
                    fn_node_key(fn_name, caller_impl_ty.as_deref()),
                );
                let edges = call_edges.entry(caller).or_default();

                // Intra-crate calls: free-fn call syntax only for free functions; receiver-qualified
                // or same-`impl` method call syntax for `impl` methods.
                if let Some(defs) = local_free_fns {
                    for callee_name in defs {
                        if (caller_impl_ty.is_some() || callee_name != fn_name)
                            && has_free_call(body, callee_name)
                        {
                            edges.push((crate_ident.clone(), callee_name.clone()));
                        }
                    }
                }
                if let Some(tm_map) = local_type_methods {
                    for (ty, methods) in tm_map {
                        let same_impl = caller_impl_ty.as_deref() == Some(ty.as_str());
                        let ty_mentioned = same_impl || count_ident_occurrences(body, ty) > 0;
                        if !ty_mentioned {
                            continue;
                        }
                        for m in methods {
                            if same_impl && m == fn_name {
                                continue;
                            }
                            if has_method_or_assoc_call(body, m) {
                                edges.push((crate_ident.clone(), fn_node_key(m, Some(ty))));
                            }
                        }
                    }
                }

                // Cross-crate calls (free functions, multi-line aliased imports, glob imports, and impl methods).
                for (dep, refs, dep_use_stmts) in &dep_refs_cache {
                    let has_glob = refs.contains("*");
                    let dep_free = crate_defined_free_fns.get(dep);
                    for sym in refs {
                        if sym == "*" {
                            continue;
                        }
                        let direct_call = has_free_call(body, sym)
                            || has_method_or_assoc_call(body, sym)
                            || (dep_free.is_none_or(|d| !d.contains(sym))
                                && count_ident_occurrences(body, sym) > 0);
                        if direct_call {
                            edges.push((dep.clone(), sym.clone()));
                        } else if !dep_use_stmts.is_empty() {
                            let (body_refs, _) = extract_crate_refs_with_code(
                                &format!("{dep_use_stmts}\n{body}"),
                                dep,
                            );
                            if body_refs.contains(sym) {
                                edges.push((dep.clone(), sym.clone()));
                            }
                        }
                    }
                    if has_glob {
                        if let Some(defs) = dep_free {
                            for callee_name in defs {
                                if has_free_call(body, callee_name) {
                                    edges.push((dep.clone(), callee_name.clone()));
                                }
                            }
                        }
                    }
                    // Method/associated calls on types imported from `dep`.
                    if let Some(tm_map) = crate_type_methods.get(dep) {
                        for sym in refs {
                            if let Some(methods) = tm_map.get(sym) {
                                for m in methods {
                                    if has_method_or_assoc_call(body, m) {
                                        edges.push((dep.clone(), fn_node_key(m, Some(sym))));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. Seed BFS strictly from Layer-1 non-test `crates/l2-server/src/` (excluding `game_server/bots/`).
    let mut queue: std::collections::VecDeque<(String, String)> = std::collections::VecDeque::new();
    let mut visited: HashSet<(String, String)> = HashSet::new();
    let push_node = |node: (String, String),
                         q: &mut std::collections::VecDeque<(String, String)>,
                         v: &mut HashSet<(String, String)>| {
        if v.insert(node.clone()) {
            q.push_back(node);
        }
    };

    for path in &server_files {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                return UnwiredRulesScanResult {
                    ok: false,
                    total_pub_fns: 0,
                    wired_count: 0,
                    unwired: Vec::new(),
                    error: Some(format!("Failed reading {}: {e}", path.display())),
                };
            }
        };
        let cleaned = strip_rust_comments_strings_and_tests(&raw);
        for (crate_ident, _) in &core_crates {
            let pfx = format!("{crate_ident}::");
            if !cleaned.contains(&pfx) {
                continue;
            }
            let (file_refs, non_use_code) = extract_crate_refs_with_code(&cleaned, crate_ident);
            let has_glob = file_refs.contains("*");
            for sym in &file_refs {
                if sym != "*" {
                    push_node((crate_ident.clone(), sym.clone()), &mut queue, &mut visited);
                }
            }
            if has_glob {
                if let Some(defs) = crate_defined_free_fns.get(crate_ident) {
                    for d in defs {
                        if has_free_call(&non_use_code, d) {
                            push_node((crate_ident.clone(), d.clone()), &mut queue, &mut visited);
                        }
                    }
                }
                if let Some(gdeps) = glob_reexports.get(crate_ident) {
                    for gdep in gdeps {
                        if let Some(defs) = crate_defined_free_fns.get(gdep) {
                            for d in defs {
                                if has_free_call(&non_use_code, d) {
                                    push_node((gdep.clone(), d.clone()), &mut queue, &mut visited);
                                }
                            }
                        }
                    }
                }
            }
            // Method / associated calls on types imported from `crate_ident`.
            if let Some(tm_map) = crate_type_methods.get(crate_ident) {
                for sym in &file_refs {
                    if let Some(methods) = tm_map.get(sym) {
                        for m in methods {
                            if has_method_or_assoc_call(&non_use_code, m) {
                                push_node(
                                    (crate_ident.clone(), fn_node_key(m, Some(sym))),
                                    &mut queue,
                                    &mut visited,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    // 5. BFS closure over re-exports (including transitive glob re-exports) and call edges.
    while let Some(node) = queue.pop_front() {
        if let Some(targets) = reexport_edges.get(&node) {
            for target in targets {
                push_node(target.clone(), &mut queue, &mut visited);
            }
        }
        if let Some(gdeps) = glob_reexports.get(&node.0) {
            for gdep in gdeps {
                let target = (gdep.clone(), node.1.clone());
                if crate_defined_free_fns
                    .get(gdep)
                    .is_some_and(|s| s.contains(&node.1))
                    || reexport_edges.contains_key(&target)
                    || glob_reexports.contains_key(gdep)
                {
                    push_node(target, &mut queue, &mut visited);
                }
            }
        }
        if let Some(callees) = call_edges.get(&node) {
            for callee in callees {
                push_node(callee.clone(), &mut queue, &mut visited);
            }
        }
    }

    let mut wired_count = 0usize;
    let mut unwired = Vec::new();
    for (name, file, line) in declared {
        let is_wired = visited.contains(&(rules_crate.to_string(), name.clone()));
        if is_wired {
            wired_count += 1;
        } else {
            let called_internally = count_ident_occurrences(&rules_corpus, &name) > 1;
            unwired.push(UnwiredRuleFn {
                name,
                file,
                line,
                called_internally,
            });
        }
    }
    unwired.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.line.cmp(&b.line)).then_with(|| a.name.cmp(&b.name)));
    let total_pub_fns = wired_count + unwired.len();
    UnwiredRulesScanResult {
        ok: unwired.is_empty(),
        total_pub_fns,
        wired_count,
        unwired,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_crate_refs_distinguishes_used_and_unused_imports() {
        let src = r#"
            use l2_clan_core::lifecycle::{used_fn, unused_fn};
            use l2_clan_core::MyEnum as E;
            use l2_siege_core::seven_signs::{self as ssq_core};
            use l2_siege_core::tax::*;
            pub fn run() {
                let _ = used_fn();
                let _ = glob_called();
                let _ = E::Variant;
                let _ = ssq_core::aliased_fn();
                let _ = l2_clan_core::clan_hall::qualified_fn();
            }
        "#;
        let cleaned = strip_rust_comments_strings_and_tests(src);
        let (clan_refs, _) = extract_crate_refs_with_code(&cleaned, "l2_clan_core");
        assert!(clan_refs.contains("used_fn"));
        assert!(clan_refs.contains("qualified_fn"));
        assert!(!clan_refs.contains("unused_fn"));
        assert!(!clan_refs.contains("Variant"));

        let (siege_refs, non_use) = extract_crate_refs_with_code(&cleaned, "l2_siege_core");
        assert!(siege_refs.contains("*"));
        assert!(siege_refs.contains("aliased_fn"));
        assert!(!siege_refs.contains("self"));
        assert!(count_ident_occurrences(&non_use, "glob_called") > 0);
        assert_eq!(count_ident_occurrences(&non_use, "unused_fn"), 0);
    }

    #[test]
    fn parse_use_tree_handles_unmatched_braces_without_panicking() {
        let mut out = Vec::new();
        parse_use_tree_items("foo} bar::{alpha, beta}", &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, "alpha");
        assert_eq!(out[1].0, "beta");

        let mut malformed = Vec::new();
        parse_use_tree_items("foo} {bar", &mut malformed);
        assert!(malformed.is_empty());

        let src = r#"
            fn helper() { let _ = l2_clan_core::use_hint(); }
            use l2_clan_core::{a}
            pub fn after() { let _ = l2_clan_core::live_fn(); }
        "#;
        let (refs, _) = extract_crate_refs_with_code(src, "l2_clan_core");
        assert!(refs.contains("use_hint"));
        assert!(refs.contains("live_fn"));
    }
}
