//! Pure-safe Rust domain logic for clan simulation configuration, contracts,
//! membership reconciliation, and action scheduling.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, f64_key, js_clamp, js_max, js_min};

// ===========================================================================
// 1. ClanSimulationConfig
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct ClanSimulationConfig {
    pub enabled: bool,
    pub founder_min_level: f64,
    pub founder_quorum: f64,
    pub max_bot_clans: f64,
    pub max_bot_member_share: f64,
    pub founder_top_share: f64,
    pub founder_min_party_history: f64,
    pub existing_clan_suitability_threshold: f64,
    pub level_one_adena_base: f64,
    pub level_two_adena_base: f64,
    pub adena_rate_exponent: f64,
    pub personal_adena_reserve_multiplier: f64,
    pub contribution_max_fraction: f64,
    pub warehouse_deposit_batch_size: f64,
    pub blood_mark_max_price: f64,
    pub blood_mark_item_id: f64,
    pub blood_mark_source_npc_id: f64,
    pub operation_min_members: f64,
    pub operation_max_members: f64,
    pub operation_max_target_level_gap: f64,
    pub catastrophic_failure_threshold: f64,
    pub llm_goal_management_enabled: bool,
    pub strategic_management_enabled: bool,
    pub strategy_min_hold_ms: f64,
    pub strategy_stall_ms: f64,
    pub strategy_retry_ms: f64,
    pub llm_title_management_enabled: bool,
    pub goal_review_ms: f64,
    pub equipment_review_ms: f64,
    pub equipment_party_stall_ms: f64,
    pub equipment_hard_stall_ms: f64,
    pub equipment_max_expected_kills: f64,
    pub resolve_interval_ms: f64,
    pub resolve_batch_size: f64,
    pub resolve_budget_ms: f64,
    pub action_player_budget_ms: f64,
    pub founder_resolve_budget_ms: f64,
    pub founder_player_budget_ms: f64,
    pub action_batch_size: f64,
    pub action_lease_ms: f64,
    pub action_retry_ms: f64,
}

impl Default for ClanSimulationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            founder_min_level: 20.0,
            founder_quorum: 5.0,
            max_bot_clans: 40.0,
            max_bot_member_share: 0.70,
            founder_top_share: 0.05,
            founder_min_party_history: 1.0,
            existing_clan_suitability_threshold: 0.55,
            level_one_adena_base: 650_000.0,
            level_two_adena_base: 2_500_000.0,
            adena_rate_exponent: 0.0,
            personal_adena_reserve_multiplier: 1.0,
            contribution_max_fraction: 0.35,
            warehouse_deposit_batch_size: 8.0,
            blood_mark_max_price: 2_500_000.0,
            blood_mark_item_id: 1419.0,
            blood_mark_source_npc_id: 12079.0,
            operation_min_members: 3.0,
            operation_max_members: 9.0,
            operation_max_target_level_gap: 5.0,
            catastrophic_failure_threshold: 5.0,
            llm_goal_management_enabled: true,
            strategic_management_enabled: true,
            strategy_min_hold_ms: 30.0 * 60.0 * 1000.0,
            strategy_stall_ms: 6.0 * 60.0 * 60.0 * 1000.0,
            strategy_retry_ms: 5.0 * 60.0 * 1000.0,
            llm_title_management_enabled: false,
            goal_review_ms: 5.0 * 60.0 * 1000.0,
            equipment_review_ms: 15.0 * 60.0 * 1000.0,
            equipment_party_stall_ms: 15.0 * 60.0 * 1000.0,
            equipment_hard_stall_ms: 6.0 * 60.0 * 60.0 * 1000.0,
            equipment_max_expected_kills: 1500.0,
            resolve_interval_ms: 60_000.0,
            resolve_batch_size: 16.0,
            resolve_budget_ms: 80.0,
            action_player_budget_ms: 20.0,
            founder_resolve_budget_ms: 20.0,
            founder_player_budget_ms: 5.0,
            action_batch_size: 8.0,
            action_lease_ms: 120_000.0,
            action_retry_ms: 60_000.0,
        }
    }
}

pub const ENV_BINDINGS: &[(&str, &str)] = &[
    ("enabled", "CLAN_SIMULATION_ENABLED"),
    ("founderMinLevel", "CLAN_SIMULATION_FOUNDER_MIN_LEVEL"),
    ("founderQuorum", "CLAN_SIMULATION_FOUNDER_QUORUM"),
    ("maxBotClans", "CLAN_SIMULATION_MAX_BOT_CLANS"),
    ("maxBotMemberShare", "CLAN_SIMULATION_MAX_BOT_MEMBER_SHARE"),
    ("founderTopShare", "CLAN_SIMULATION_FOUNDER_TOP_SHARE"),
    (
        "founderMinPartyHistory",
        "CLAN_SIMULATION_FOUNDER_MIN_PARTY_HISTORY",
    ),
    (
        "existingClanSuitabilityThreshold",
        "CLAN_SIMULATION_EXISTING_CLAN_THRESHOLD",
    ),
    ("levelOneAdenaBase", "CLAN_SIMULATION_LEVEL_ONE_ADENA"),
    ("levelTwoAdenaBase", "CLAN_SIMULATION_LEVEL_TWO_ADENA"),
    ("adenaRateExponent", "CLAN_SIMULATION_ADENA_RATE_EXPONENT"),
    (
        "personalAdenaReserveMultiplier",
        "CLAN_SIMULATION_PERSONAL_ADENA_RESERVE_MULTIPLIER",
    ),
    (
        "contributionMaxFraction",
        "CLAN_SIMULATION_CONTRIBUTION_MAX_FRACTION",
    ),
    (
        "warehouseDepositBatchSize",
        "CLAN_SIMULATION_WAREHOUSE_DEPOSIT_BATCH_SIZE",
    ),
    ("bloodMarkMaxPrice", "CLAN_SIMULATION_BLOOD_MARK_MAX_PRICE"),
    ("bloodMarkItemId", "CLAN_SIMULATION_BLOOD_MARK_ITEM_ID"),
    (
        "bloodMarkSourceNpcId",
        "CLAN_SIMULATION_BLOOD_MARK_SOURCE_NPC_ID",
    ),
    (
        "operationMinMembers",
        "CLAN_SIMULATION_OPERATION_MIN_MEMBERS",
    ),
    (
        "operationMaxMembers",
        "CLAN_SIMULATION_OPERATION_MAX_MEMBERS",
    ),
    (
        "operationMaxTargetLevelGap",
        "CLAN_SIMULATION_OPERATION_MAX_TARGET_LEVEL_GAP",
    ),
    (
        "catastrophicFailureThreshold",
        "CLAN_SIMULATION_CATASTROPHIC_FAILURE_THRESHOLD",
    ),
    (
        "llmGoalManagementEnabled",
        "CLAN_SIMULATION_LLM_GOALS_ENABLED",
    ),
    (
        "strategicManagementEnabled",
        "CLAN_SIMULATION_STRATEGY_ENABLED",
    ),
    ("strategyMinHoldMs", "CLAN_SIMULATION_STRATEGY_MIN_HOLD_MS"),
    ("strategyStallMs", "CLAN_SIMULATION_STRATEGY_STALL_MS"),
    ("strategyRetryMs", "CLAN_SIMULATION_STRATEGY_RETRY_MS"),
    (
        "llmTitleManagementEnabled",
        "CLAN_SIMULATION_LLM_TITLES_ENABLED",
    ),
    ("goalReviewMs", "CLAN_SIMULATION_GOAL_REVIEW_MS"),
    ("equipmentReviewMs", "CLAN_SIMULATION_EQUIPMENT_REVIEW_MS"),
    (
        "equipmentPartyStallMs",
        "CLAN_SIMULATION_EQUIPMENT_PARTY_STALL_MS",
    ),
    (
        "equipmentHardStallMs",
        "CLAN_SIMULATION_EQUIPMENT_HARD_STALL_MS",
    ),
    (
        "equipmentMaxExpectedKills",
        "CLAN_SIMULATION_EQUIPMENT_MAX_EXPECTED_KILLS",
    ),
    ("resolveIntervalMs", "CLAN_SIMULATION_RESOLVE_INTERVAL_MS"),
    ("resolveBatchSize", "CLAN_SIMULATION_RESOLVE_BATCH_SIZE"),
    ("resolveBudgetMs", "CLAN_SIMULATION_RESOLVE_BUDGET_MS"),
    (
        "actionPlayerBudgetMs",
        "CLAN_SIMULATION_ACTION_PLAYER_BUDGET_MS",
    ),
    (
        "founderResolveBudgetMs",
        "CLAN_SIMULATION_FOUNDER_RESOLVE_BUDGET_MS",
    ),
    (
        "founderPlayerBudgetMs",
        "CLAN_SIMULATION_FOUNDER_PLAYER_BUDGET_MS",
    ),
    ("actionBatchSize", "CLAN_SIMULATION_ACTION_BATCH_SIZE"),
    ("actionLeaseMs", "CLAN_SIMULATION_ACTION_LEASE_MS"),
    ("actionRetryMs", "CLAN_SIMULATION_ACTION_RETRY_MS"),
];

#[derive(Debug, Clone)]
pub struct ConfigOverrideEntry {
    pub key: String,
    pub is_null_or_empty: bool,
    pub bool_val: Option<bool>,
    pub num_val: Option<f64>,
    pub str_val: Option<String>,
}

fn parse_bool(entry: &ConfigOverrideEntry, fallback: bool) -> bool {
    if entry.is_null_or_empty {
        return fallback;
    }
    if let Some(b) = entry.bool_val {
        return b;
    }
    if let Some(s) = entry.str_val.as_deref() {
        let normalized = s.trim().to_ascii_lowercase();
        return match normalized.as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            _ => fallback,
        };
    }
    fallback
}

fn parse_num(entry: &ConfigOverrideEntry, fallback: f64) -> f64 {
    if entry.is_null_or_empty {
        return fallback;
    }
    match entry.num_val {
        Some(n) if n.is_finite() => n,
        _ => fallback,
    }
}

fn apply_overrides(
    cfg: &mut ClanSimulationConfig,
    defaults: &ClanSimulationConfig,
    entries: &[ConfigOverrideEntry],
) {
    for entry in entries {
        match entry.key.as_str() {
            "enabled" => cfg.enabled = parse_bool(entry, defaults.enabled),
            "founderMinLevel" => {
                cfg.founder_min_level = parse_num(entry, defaults.founder_min_level);
            }
            "founderQuorum" => cfg.founder_quorum = parse_num(entry, defaults.founder_quorum),
            "maxBotClans" => cfg.max_bot_clans = parse_num(entry, defaults.max_bot_clans),
            "maxBotMemberShare" => {
                cfg.max_bot_member_share = parse_num(entry, defaults.max_bot_member_share);
            }
            "founderTopShare" => {
                cfg.founder_top_share = parse_num(entry, defaults.founder_top_share);
            }
            "founderMinPartyHistory" => {
                cfg.founder_min_party_history =
                    parse_num(entry, defaults.founder_min_party_history);
            }
            "existingClanSuitabilityThreshold" => {
                cfg.existing_clan_suitability_threshold =
                    parse_num(entry, defaults.existing_clan_suitability_threshold);
            }
            "levelOneAdenaBase" => {
                cfg.level_one_adena_base = parse_num(entry, defaults.level_one_adena_base);
            }
            "levelTwoAdenaBase" => {
                cfg.level_two_adena_base = parse_num(entry, defaults.level_two_adena_base);
            }
            "adenaRateExponent" => {
                cfg.adena_rate_exponent = parse_num(entry, defaults.adena_rate_exponent);
            }
            "personalAdenaReserveMultiplier" => {
                cfg.personal_adena_reserve_multiplier =
                    parse_num(entry, defaults.personal_adena_reserve_multiplier);
            }
            "contributionMaxFraction" => {
                cfg.contribution_max_fraction =
                    parse_num(entry, defaults.contribution_max_fraction);
            }
            "warehouseDepositBatchSize" => {
                cfg.warehouse_deposit_batch_size =
                    parse_num(entry, defaults.warehouse_deposit_batch_size);
            }
            "bloodMarkMaxPrice" => {
                cfg.blood_mark_max_price = parse_num(entry, defaults.blood_mark_max_price);
            }
            "bloodMarkItemId" => {
                cfg.blood_mark_item_id = parse_num(entry, defaults.blood_mark_item_id);
            }
            "bloodMarkSourceNpcId" => {
                cfg.blood_mark_source_npc_id = parse_num(entry, defaults.blood_mark_source_npc_id);
            }
            "operationMinMembers" => {
                cfg.operation_min_members = parse_num(entry, defaults.operation_min_members);
            }
            "operationMaxMembers" => {
                cfg.operation_max_members = parse_num(entry, defaults.operation_max_members);
            }
            "operationMaxTargetLevelGap" => {
                cfg.operation_max_target_level_gap =
                    parse_num(entry, defaults.operation_max_target_level_gap);
            }
            "catastrophicFailureThreshold" => {
                cfg.catastrophic_failure_threshold =
                    parse_num(entry, defaults.catastrophic_failure_threshold);
            }
            "llmGoalManagementEnabled" => {
                cfg.llm_goal_management_enabled =
                    parse_bool(entry, defaults.llm_goal_management_enabled);
            }
            "strategicManagementEnabled" => {
                cfg.strategic_management_enabled =
                    parse_bool(entry, defaults.strategic_management_enabled);
            }
            "strategyMinHoldMs" => {
                cfg.strategy_min_hold_ms = parse_num(entry, defaults.strategy_min_hold_ms);
            }
            "strategyStallMs" => {
                cfg.strategy_stall_ms = parse_num(entry, defaults.strategy_stall_ms);
            }
            "strategyRetryMs" => {
                cfg.strategy_retry_ms = parse_num(entry, defaults.strategy_retry_ms);
            }
            "llmTitleManagementEnabled" => {
                cfg.llm_title_management_enabled =
                    parse_bool(entry, defaults.llm_title_management_enabled);
            }
            "goalReviewMs" => cfg.goal_review_ms = parse_num(entry, defaults.goal_review_ms),
            "equipmentReviewMs" => {
                cfg.equipment_review_ms = parse_num(entry, defaults.equipment_review_ms);
            }
            "equipmentPartyStallMs" => {
                cfg.equipment_party_stall_ms = parse_num(entry, defaults.equipment_party_stall_ms);
            }
            "equipmentHardStallMs" => {
                cfg.equipment_hard_stall_ms = parse_num(entry, defaults.equipment_hard_stall_ms);
            }
            "equipmentMaxExpectedKills" => {
                cfg.equipment_max_expected_kills =
                    parse_num(entry, defaults.equipment_max_expected_kills);
            }
            "resolveIntervalMs" => {
                cfg.resolve_interval_ms = parse_num(entry, defaults.resolve_interval_ms);
            }
            "resolveBatchSize" => {
                cfg.resolve_batch_size = parse_num(entry, defaults.resolve_batch_size);
            }
            "resolveBudgetMs" => {
                cfg.resolve_budget_ms = parse_num(entry, defaults.resolve_budget_ms);
            }
            "actionPlayerBudgetMs" => {
                cfg.action_player_budget_ms = parse_num(entry, defaults.action_player_budget_ms);
            }
            "founderResolveBudgetMs" => {
                cfg.founder_resolve_budget_ms =
                    parse_num(entry, defaults.founder_resolve_budget_ms);
            }
            "founderPlayerBudgetMs" => {
                cfg.founder_player_budget_ms = parse_num(entry, defaults.founder_player_budget_ms);
            }
            "actionBatchSize" => {
                cfg.action_batch_size = parse_num(entry, defaults.action_batch_size);
            }
            "actionLeaseMs" => cfg.action_lease_ms = parse_num(entry, defaults.action_lease_ms),
            "actionRetryMs" => cfg.action_retry_ms = parse_num(entry, defaults.action_retry_ms),
            _ => {}
        }
    }
}

pub fn resolve_config(
    option_entries: &[ConfigOverrideEntry],
    env_entries: &[ConfigOverrideEntry],
) -> ClanSimulationConfig {
    let defaults = ClanSimulationConfig::default();
    let mut cfg = defaults.clone();
    apply_overrides(&mut cfg, &defaults, option_entries);
    apply_overrides(&mut cfg, &defaults, env_entries);

    cfg.founder_min_level = js_max(1.0, cfg.founder_min_level.floor());
    cfg.founder_quorum = js_max(5.0, cfg.founder_quorum.floor());
    let top_share = if cfg.founder_top_share != 0.0 && cfg.founder_top_share.is_finite() {
        cfg.founder_top_share
    } else {
        0.05
    };
    cfg.founder_top_share = js_clamp(top_share, 0.001, 1.0);
    cfg.max_bot_clans = js_max(0.0, cfg.max_bot_clans.floor());
    cfg.max_bot_member_share = js_clamp(cfg.max_bot_member_share, 0.0, 1.0);
    cfg.existing_clan_suitability_threshold =
        js_clamp(cfg.existing_clan_suitability_threshold, 0.0, 1.0);
    cfg.personal_adena_reserve_multiplier = js_max(0.0, cfg.personal_adena_reserve_multiplier);
    cfg.contribution_max_fraction = js_clamp(cfg.contribution_max_fraction, 0.0, 1.0);
    cfg.warehouse_deposit_batch_size = js_max(1.0, cfg.warehouse_deposit_batch_size.floor());
    cfg.blood_mark_max_price = js_max(1.0, cfg.blood_mark_max_price.floor());
    cfg.operation_min_members = js_clamp(cfg.operation_min_members.floor(), 2.0, 9.0);
    cfg.operation_max_members = js_clamp(
        cfg.operation_max_members.floor(),
        cfg.operation_min_members,
        9.0,
    );
    cfg.operation_max_target_level_gap = js_max(0.0, cfg.operation_max_target_level_gap.floor());
    cfg.catastrophic_failure_threshold = js_max(1.0, cfg.catastrophic_failure_threshold.floor());
    cfg.goal_review_ms = js_max(1000.0, cfg.goal_review_ms.floor());
    cfg.strategy_min_hold_ms = js_max(60_000.0, cfg.strategy_min_hold_ms.floor());
    cfg.strategy_stall_ms = js_max(cfg.strategy_min_hold_ms, cfg.strategy_stall_ms.floor());
    cfg.strategy_retry_ms = js_max(60_000.0, cfg.strategy_retry_ms.floor());
    cfg.equipment_review_ms = js_max(cfg.goal_review_ms, cfg.equipment_review_ms.floor());
    cfg.equipment_party_stall_ms =
        js_max(cfg.goal_review_ms, cfg.equipment_party_stall_ms.floor());
    cfg.equipment_hard_stall_ms = js_max(
        cfg.equipment_party_stall_ms,
        cfg.equipment_hard_stall_ms.floor(),
    );
    cfg.equipment_max_expected_kills = js_max(1.0, cfg.equipment_max_expected_kills.floor());
    cfg.resolve_interval_ms = js_max(1000.0, cfg.resolve_interval_ms.floor());
    cfg.resolve_batch_size = js_max(1.0, cfg.resolve_batch_size.floor());
    cfg.resolve_budget_ms = js_max(1.0, cfg.resolve_budget_ms.floor());
    cfg.action_player_budget_ms = js_clamp(
        cfg.action_player_budget_ms.floor(),
        1.0,
        cfg.resolve_budget_ms,
    );
    cfg.founder_resolve_budget_ms = js_max(1.0, cfg.founder_resolve_budget_ms.floor());
    cfg.founder_player_budget_ms = js_clamp(
        cfg.founder_player_budget_ms.floor(),
        1.0,
        cfg.founder_resolve_budget_ms,
    );
    cfg.action_batch_size = js_max(1.0, cfg.action_batch_size.floor());
    cfg.action_lease_ms = js_max(1000.0, cfg.action_lease_ms.floor());
    cfg.action_retry_ms = js_max(1000.0, cfg.action_retry_ms.floor());
    cfg
}

// ===========================================================================
// 2. ClanSimulationContracts
// ===========================================================================

pub const STATE_VERSION: u32 = 1;
pub const AUTOMATION_MODES: &[&str] = &["autonomous", "player_managed"];
pub const GOAL_STATUSES: &[&str] = &["planned", "preparing", "executing", "blocked", "completed"];
pub const GOAL_TYPES: &[&str] = &["adena", "item", "readiness", "equipment", "level"];
pub const EXECUTION_PLANS: &[&str] = &[
    "warehouse",
    "market",
    "craft",
    "farm",
    "prepare",
    "alliance_trial",
];

pub const REASON_CODES: &[(&str, &str)] = &[
    ("FOUNDER_LOW_LEVEL", "founder_low_level"),
    ("FOUNDER_NO_FIRST_PROFESSION", "founder_no_first_profession"),
    ("FOUNDER_ALREADY_IN_CLAN", "founder_already_in_clan"),
    ("FOUNDER_NO_QUORUM", "founder_no_quorum"),
    ("FOUNDER_TRAITS", "founder_traits"),
    ("FOUNDER_PARTY_HISTORY", "founder_party_history"),
    ("FOUNDER_EXISTING_CLAN", "founder_existing_clan"),
    ("FOUNDER_CLAN_LIMIT", "founder_clan_limit"),
    ("FOUNDER_POPULATION_LIMIT", "founder_population_limit"),
    ("NAME_POOL_EXHAUSTED", "name_pool_exhausted"),
    ("JOIN_CLAN_FULL", "join_clan_full"),
    ("JOIN_POPULATION_LIMIT", "join_population_limit"),
    ("JOIN_UNSUITABLE", "join_unsuitable"),
    (
        "JOIN_STATIC_SERVICE_CONFLICT",
        "join_static_service_conflict",
    ),
    (
        "CONTRIBUTION_NO_DISPOSABLE_ADENA",
        "contribution_no_disposable_adena",
    ),
    ("CONTRIBUTION_RESERVED", "contribution_reserved"),
    ("CONTRIBUTION_APPLIED", "contribution_applied"),
    ("CONTRIBUTION_LEVEL_READY", "contribution_level_ready"),
    ("CONTRIBUTION_LEVEL_UP", "contribution_level_up"),
    ("WAREHOUSE_ITEM_RESERVED", "warehouse_item_reserved"),
    ("WAREHOUSE_DUPLICATE_RECIPE", "warehouse_duplicate_recipe"),
    ("WAREHOUSE_NO_STOCK", "warehouse_no_stock"),
    (
        "WAREHOUSE_RESERVATION_EXISTS",
        "warehouse_reservation_exists",
    ),
    ("WAREHOUSE_TRANSFER_FAILED", "warehouse_transfer_failed"),
    ("MARKET_NO_OFFER", "market_no_offer"),
    ("MARKET_PRICE_UNACCEPTABLE", "market_price_unacceptable"),
    ("PARTY_NOT_READY", "party_not_ready"),
    ("PARTY_OPERATION_STARTED", "party_operation_started"),
    ("PARTY_OPERATION_SUCCEEDED", "party_operation_succeeded"),
    ("PARTY_OPERATION_FAILED", "party_operation_failed"),
    ("PARTY_OPERATION_ACTIVE", "party_operation_active"),
    (
        "PARTY_MEMBER_RESERVATION_CONFLICT",
        "party_member_reservation_conflict",
    ),
    ("PARTY_REWARD_APPLIED", "party_reward_applied"),
    ("PARTY_CATASTROPHIC_FAILURE", "party_catastrophic_failure"),
    ("GOAL_BLOCKED", "goal_blocked"),
    ("GOAL_REPLANNED", "goal_replanned"),
    ("GOAL_COMPLETED", "goal_completed"),
    ("OWNERSHIP_CONFLICT", "ownership_conflict"),
    ("STALE_SNAPSHOT", "stale_snapshot"),
    ("BUDGET_EXHAUSTED", "budget_exhausted"),
];

pub fn is_reason_code(code: &str) -> bool {
    let trimmed = code.trim();
    !trimmed.is_empty() && REASON_CODES.iter().any(|(_, v)| *v == trimmed)
}

#[derive(Debug, Clone)]
pub struct PlanInput {
    pub kind: String,
    pub source_id: f64,
    pub beneficiary_id: f64,
    pub selected_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedPlan {
    pub kind: String,
    pub source_id: Option<f64>,
    pub beneficiary_id: Option<f64>,
    pub selected_at: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct GoalInput {
    pub goal_type: String,
    pub required: f64,
    pub progress: f64,
    pub plan: Option<PlanInput>,
    pub assigned_member_ids: Vec<f64>,
    pub party_id: String,
    pub catastrophic_failures: f64,
    pub status: String,
    pub reason_codes: Vec<String>,
    pub created_at: f64,
    pub progress_at: f64,
    pub updated_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedGoal {
    pub goal_type: String,
    pub required: f64,
    pub progress: f64,
    pub plan: Option<NormalizedPlan>,
    pub assigned_member_ids: Vec<f64>,
    pub party_id: Option<String>,
    pub catastrophic_failures: f64,
    pub status: String,
    pub reason_codes: Vec<String>,
    pub created_at: f64,
    pub progress_at: f64,
    pub updated_at: f64,
}

#[derive(Debug, Clone)]
pub struct StateInput {
    pub mode: String,
    pub clan_id: f64,
    pub leader_id: f64,
    pub level: f64,
    pub member_ids: Vec<f64>,
    pub goal: Option<GoalInput>,
    pub contribution_ledger_version: f64,
    pub warehouse_revision: f64,
    pub updated_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedState {
    pub version: u32,
    pub mode: String,
    pub clan_id: f64,
    pub leader_id: Option<f64>,
    pub level: f64,
    pub member_ids: Vec<f64>,
    pub goal: Option<NormalizedGoal>,
    pub contribution_ledger_version: f64,
    pub warehouse_revision: f64,
    pub updated_at: f64,
}

fn positive_integer(v: f64) -> Option<f64> {
    if v.is_finite() && v.fract() == 0.0 && v > 0.0 {
        Some(v)
    } else {
        None
    }
}

fn non_negative_integer(v: f64, fallback: f64) -> f64 {
    if v.is_finite() && v.fract() == 0.0 && v >= 0.0 {
        v
    } else {
        fallback
    }
}

fn truthy_number_or(v: f64, fallback: f64) -> f64 {
    if v != 0.0 && !v.is_nan() {
        v
    } else {
        fallback
    }
}

fn normalize_ids(values: &[f64]) -> Vec<f64> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &raw in values {
        if let Some(id) = positive_integer(raw) {
            if seen.insert(f64_key(id)) {
                out.push(id);
            }
        }
    }
    out.sort_by(|a, b| f64_cmp_asc(*a, *b));
    out
}

fn normalize_reason_codes(values: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in values {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
            if out.len() >= 8 {
                break;
            }
        }
    }
    out
}

pub fn normalize_plan(plan: Option<&PlanInput>) -> Option<NormalizedPlan> {
    let p = plan?;
    let kind = p.kind.trim();
    if !EXECUTION_PLANS.contains(&kind) {
        return None;
    }
    let selected_at = if p.selected_at != 0.0 && !p.selected_at.is_nan() {
        Some(p.selected_at)
    } else {
        None
    };
    Some(NormalizedPlan {
        kind: kind.to_string(),
        source_id: positive_integer(p.source_id),
        beneficiary_id: positive_integer(p.beneficiary_id),
        selected_at,
    })
}

pub fn normalize_goal(goal: Option<&GoalInput>, timestamp: f64) -> Option<NormalizedGoal> {
    let g = goal?;
    let goal_type = g.goal_type.trim();
    if !GOAL_TYPES.contains(&goal_type) {
        return None;
    }
    let required = non_negative_integer(g.required, 0.0);
    if required <= 0.0 {
        return None;
    }
    let progress = js_min(required, non_negative_integer(g.progress, 0.0));
    let party_id_trimmed = g.party_id.trim();
    let party_id = if party_id_trimmed.is_empty() {
        None
    } else {
        Some(party_id_trimmed.to_string())
    };
    let status = if GOAL_STATUSES.contains(&g.status.as_str()) {
        g.status.clone()
    } else {
        "planned".to_string()
    };
    Some(NormalizedGoal {
        goal_type: goal_type.to_string(),
        required,
        progress,
        plan: normalize_plan(g.plan.as_ref()),
        assigned_member_ids: normalize_ids(&g.assigned_member_ids),
        party_id,
        catastrophic_failures: non_negative_integer(g.catastrophic_failures, 0.0),
        status,
        reason_codes: normalize_reason_codes(&g.reason_codes),
        created_at: truthy_number_or(g.created_at, timestamp),
        progress_at: truthy_number_or(g.progress_at, timestamp),
        updated_at: truthy_number_or(g.updated_at, timestamp),
    })
}

pub fn normalize_state(state: &StateInput, timestamp: f64) -> Option<NormalizedState> {
    let clan_id = positive_integer(state.clan_id)?;
    let mode_trimmed = state.mode.trim();
    let mode = if AUTOMATION_MODES.contains(&mode_trimmed) {
        mode_trimmed.to_string()
    } else {
        "autonomous".to_string()
    };
    Some(NormalizedState {
        version: STATE_VERSION,
        mode,
        clan_id,
        leader_id: positive_integer(state.leader_id),
        level: js_clamp(non_negative_integer(state.level, 0.0), 0.0, 3.0),
        member_ids: normalize_ids(&state.member_ids),
        goal: normalize_goal(state.goal.as_ref(), timestamp),
        contribution_ledger_version: non_negative_integer(state.contribution_ledger_version, 0.0),
        warehouse_revision: non_negative_integer(state.warehouse_revision, 0.0),
        updated_at: truthy_number_or(state.updated_at, timestamp),
    })
}

// ===========================================================================
// 3. ClanMembershipPolicy
// ===========================================================================

fn is_craft_travel_reason(reason: &str) -> bool {
    reason.starts_with("equipment_craft")
        || reason.starts_with("component_craft")
        || reason.starts_with("dual_sword_combine")
}

#[inline]
pub fn foreign_goal(plan_clan_id: f64, clan_id: f64) -> bool {
    plan_clan_id > 0.0 && plan_clan_id != clan_id
}

#[derive(Debug, Clone)]
pub struct ReconcileStateInput {
    pub activity: String,
    pub current_clan_id: f64,
    pub target_clan_id: f64,
    pub plan_clan_id: f64,
    pub request_clan_id: f64,
    pub has_objective: bool,
    pub objective_clan_id: f64,
    pub travel_reason: String,
    pub has_craft_shop: bool,
    pub has_craft_station: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReconcileStateDecision {
    pub changed: bool,
    pub next_activity: Option<String>,
    pub clear_equipment_plan: bool,
    pub clear_craft_return: bool,
    pub clear_clan_material_demand: bool,
    pub clear_travel: bool,
    pub clear_party_request: bool,
    pub clear_clan_party_objective: bool,
}

pub fn reconcile_state(inp: &ReconcileStateInput) -> ReconcileStateDecision {
    let foreign = foreign_goal(inp.plan_clan_id, inp.target_clan_id);
    let invalid_request = inp.request_clan_id > 0.0 && inp.request_clan_id != inp.target_clan_id;
    let invalid_objective = inp.has_objective && inp.objective_clan_id != inp.target_clan_id;

    if inp.current_clan_id == inp.target_clan_id
        && !foreign
        && !invalid_request
        && !invalid_objective
    {
        return ReconcileStateDecision {
            changed: false,
            next_activity: None,
            clear_equipment_plan: false,
            clear_craft_return: false,
            clear_clan_material_demand: false,
            clear_travel: false,
            clear_party_request: false,
            clear_clan_party_objective: false,
        };
    }

    let mut next_activity = inp.activity.clone();
    let mut clear_travel = false;
    if foreign {
        if is_craft_travel_reason(&inp.travel_reason) {
            clear_travel = true;
            if next_activity == "traveling" {
                next_activity = "hunting".to_string();
            }
        }
        if next_activity == "crafting" && !inp.has_craft_shop && !inp.has_craft_station {
            next_activity = "hunting".to_string();
        }
    }

    ReconcileStateDecision {
        changed: true,
        next_activity: if next_activity != inp.activity {
            Some(next_activity)
        } else {
            None
        },
        clear_equipment_plan: foreign,
        clear_craft_return: foreign,
        clear_clan_material_demand: foreign,
        clear_travel,
        clear_party_request: invalid_request,
        clear_clan_party_objective: invalid_objective,
    }
}

#[derive(Debug, Clone)]
pub struct GoalKeyInput {
    pub goal_key: String,
    pub status: String,
}

pub fn active_goal_keys(goals: &[GoalKeyInput]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for g in goals {
        if g.goal_key.is_empty() {
            continue;
        }
        if matches!(
            g.status.as_str(),
            "completed" | "cancelled" | "failed" | "abandoned"
        ) {
            continue;
        }
        if seen.insert(g.goal_key.clone()) {
            out.push(g.goal_key.clone());
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct RaidPartyKeyInput {
    pub status: String,
    pub source_kind: String,
    pub raid_boss: bool,
    pub raid_prep_status: String,
    pub raid_encounter_status: String,
    pub min_party_size: f64,
    pub member_count: u32,
    pub clan_goal_key: String,
}

pub fn active_raid_goal_keys(parties: &[RaidPartyKeyInput]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in parties {
        if p.status == "dissolved" || p.clan_goal_key.is_empty() {
            continue;
        }
        let is_raid = p.source_kind == "raid" || p.raid_boss;
        let prep_ready =
            matches!(p.raid_prep_status.as_str(), "preparing" | "ready")
                || p.raid_encounter_status == "active";
        if !is_raid || !prep_ready {
            continue;
        }
        if matches!(p.raid_encounter_status.as_str(), "defeated" | "failed") {
            continue;
        }
        let raw_min = if p.min_party_size != 0.0 && !p.min_party_size.is_nan() {
            p.min_party_size
        } else {
            7.0
        };
        let min_party_size = js_max(2.0, raw_min);
        if (p.member_count as f64) < min_party_size {
            continue;
        }
        if seen.insert(p.clan_goal_key.clone()) {
            out.push(p.clan_goal_key.clone());
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct ReconcileGoalsInput {
    pub activity: String,
    pub plan_goal_key: String,
    pub has_plan_clan_goal: bool,
    pub objective_goal_key: String,
    pub has_objective: bool,
    pub request_goal_key: String,
    pub has_request: bool,
    pub travel_reason: String,
    pub has_craft_shop: bool,
    pub has_craft_station: bool,
    pub has_party_id: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReconcileGoalsDecision {
    pub changed: bool,
    pub next_activity: Option<String>,
    pub clear_equipment_plan: bool,
    pub clear_craft_return: bool,
    pub clear_travel: bool,
    pub clear_clan_party_objective: bool,
    pub clear_party_request: bool,
    pub clear_clan_material_demand: bool,
}

pub fn reconcile_goals(inp: &ReconcileGoalsInput, active_keys: &[String]) -> ReconcileGoalsDecision {
    let keys: HashSet<&str> = active_keys.iter().map(String::as_str).collect();
    let stale_plan = !inp.plan_goal_key.is_empty() && !keys.contains(inp.plan_goal_key.as_str());
    let stale_objective =
        !inp.objective_goal_key.is_empty() && !keys.contains(inp.objective_goal_key.as_str());
    let stale_request =
        !inp.request_goal_key.is_empty() && !keys.contains(inp.request_goal_key.as_str());

    if !stale_plan && !stale_objective && !stale_request {
        return ReconcileGoalsDecision {
            changed: false,
            next_activity: None,
            clear_equipment_plan: false,
            clear_craft_return: false,
            clear_travel: false,
            clear_clan_party_objective: false,
            clear_party_request: false,
            clear_clan_material_demand: false,
        };
    }

    let mut next_activity = inp.activity.clone();
    let mut clear_travel = false;
    if stale_plan {
        if is_craft_travel_reason(&inp.travel_reason) {
            clear_travel = true;
            if next_activity == "traveling" {
                next_activity = "hunting".to_string();
            }
        }
        if next_activity == "crafting" && !inp.has_craft_shop && !inp.has_craft_station {
            next_activity = "hunting".to_string();
        }
    }

    let remaining_plan_clan_goal = inp.has_plan_clan_goal && !stale_plan;
    let remaining_objective = inp.has_objective && !stale_objective;
    let clear_clan_material_demand = !remaining_plan_clan_goal && !remaining_objective;

    let remaining_request = inp.has_request && !stale_request;
    if next_activity == "party_wait" && !remaining_request && !inp.has_party_id {
        next_activity = "hunting".to_string();
    }

    ReconcileGoalsDecision {
        changed: true,
        next_activity: if next_activity != inp.activity {
            Some(next_activity)
        } else {
            None
        },
        clear_equipment_plan: stale_plan,
        clear_craft_return: stale_plan,
        clear_travel,
        clear_clan_party_objective: stale_objective,
        clear_party_request: stale_request,
        clear_clan_material_demand,
    }
}

pub const INVALIDATION_KEYS: &[&str] = &[
    "clanGoalInvalidationVersion",
    "equipmentPlan",
    "craftReturn",
    "clanMaterialDemand",
    "clanPartyObjective",
    "partyRequest",
];

#[derive(Debug, Clone, PartialEq)]
pub struct PreserveInvalidationDecision {
    pub apply: bool,
    pub copy_keys: Vec<String>,
    pub clear_travel: bool,
    pub next_activity: Option<String>,
}

pub fn preserve_goal_invalidation(
    current_version: f64,
    state_version: f64,
    travel_reason: &str,
    current_has_truthy_equipment_plan: bool,
) -> PreserveInvalidationDecision {
    if current_version <= state_version {
        return PreserveInvalidationDecision {
            apply: false,
            copy_keys: Vec::new(),
            clear_travel: false,
            next_activity: None,
        };
    }
    let clear_travel =
        is_craft_travel_reason(travel_reason) && !current_has_truthy_equipment_plan;
    PreserveInvalidationDecision {
        apply: true,
        copy_keys: INVALIDATION_KEYS.iter().map(|s| (*s).to_string()).collect(),
        clear_travel,
        next_activity: if clear_travel {
            Some("hunting".to_string())
        } else {
            None
        },
    }
}

// ===========================================================================
// 4. ClanActionScheduler
// ===========================================================================

pub const SCHEDULER_KEY: &str = "clanActionScheduler:v1";

#[derive(Debug, Clone)]
pub struct SchedulerActionInput {
    pub id: f64,
    pub clan_id: f64,
    pub action_type: String,
    pub status: String,
    pub priority: f64,
    pub available_at: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SchedulerSavedInput {
    pub continuations: Vec<f64>,
    pub order: Vec<String>,
    pub resumed: HashMap<String, bool>,
    pub clan_orders: HashMap<String, Vec<f64>>,
    pub has_resumed_clans: bool,
    pub resumed_clans: HashMap<String, HashMap<String, bool>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerSnapshot {
    pub order: Vec<String>,
    pub resumed: HashMap<String, bool>,
    pub clan_orders: HashMap<String, Vec<f64>>,
    pub resumed_clans: HashMap<String, HashMap<String, bool>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerState {
    pub order: Vec<String>,
    pub clan_orders: HashMap<String, Vec<f64>>,
    pub resumed_clans: HashMap<String, HashMap<String, bool>>,
    pub continuations: Vec<f64>,
    pub resumed: HashMap<String, bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerSelection {
    pub action_id: Option<f64>,
    pub before: Option<SchedulerSnapshot>,
    pub state: Option<SchedulerState>,
}

fn action_score(action: &SchedulerActionInput, at: f64) -> f64 {
    action.priority + (js_max(0.0, at - action.available_at) / 60_000.0).floor()
}

fn compare_actions(
    left: &SchedulerActionInput,
    right: &SchedulerActionInput,
    at: f64,
) -> std::cmp::Ordering {
    f64_cmp_desc(action_score(left, at), action_score(right, at))
        .then_with(|| f64_cmp_asc(left.available_at, right.available_at))
        .then_with(|| f64_cmp_asc(left.id, right.id))
}

fn format_clan_id_key(clan_id: f64) -> String {
    if clan_id == 0.0 {
        "0".to_string()
    } else {
        format!("{clan_id}")
    }
}

pub fn scheduler_select(
    actions: &[SchedulerActionInput],
    saved: &SchedulerSavedInput,
    at: f64,
) -> SchedulerSelection {
    let active_ids: HashSet<u64> = actions.iter().map(|a| f64_key(a.id)).collect();
    let mut seen_cont = HashSet::new();
    let mut continuations = Vec::new();
    for &raw_id in &saved.continuations {
        let key = f64_key(raw_id);
        if active_ids.contains(&key) && seen_cont.insert(key) {
            continuations.push(raw_id);
        }
    }
    let continuing: HashSet<u64> = continuations.iter().map(|&id| f64_key(id)).collect();

    let mut group_order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<SchedulerActionInput>> = HashMap::new();
    for action in actions {
        if !groups.contains_key(&action.action_type) {
            group_order.push(action.action_type.clone());
            groups.insert(action.action_type.clone(), Vec::new());
        }
        if action.status == "pending" && action.available_at <= at {
            if let Some(bucket) = groups.get_mut(&action.action_type) {
                bucket.push(action.clone());
            }
        }
    }
    for bucket in groups.values_mut() {
        bucket.sort_by(|l, r| compare_actions(l, r, at));
    }

    let mut seen_order = HashSet::new();
    let mut order: Vec<String> = Vec::new();
    for t in &saved.order {
        if groups.contains_key(t) && seen_order.insert(t.clone()) {
            order.push(t.clone());
        }
    }
    let mut added: Vec<String> = group_order
        .iter()
        .filter(|t| !seen_order.contains(*t))
        .cloned()
        .collect();
    added.sort_by(|left, right| {
        let a = groups.get(left).and_then(|v| v.first());
        let b = groups.get(right).and_then(|v| v.first());
        match (a, b) {
            (Some(x), Some(y)) => compare_actions(x, y, at),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
    });
    order.extend(added);

    let mut resumed: HashMap<String, bool> = HashMap::new();
    for t in &order {
        resumed.insert(t.clone(), saved.resumed.get(t).copied().unwrap_or(false));
    }

    let Some(chosen_type) = order
        .iter()
        .find(|t| groups.get(*t).is_some_and(|v| !v.is_empty()))
        .cloned()
    else {
        return SchedulerSelection {
            action_id: None,
            before: None,
            state: None,
        };
    };

    let mut clan_orders: HashMap<String, Vec<f64>> = HashMap::new();
    let mut resumed_clans: HashMap<String, HashMap<String, bool>> = HashMap::new();
    for entry in &order {
        let mut active_clans_set = HashSet::new();
        let mut active_clans = Vec::new();
        for a in actions {
            if a.action_type == *entry && active_clans_set.insert(f64_key(a.clan_id)) {
                active_clans.push(a.clan_id);
            }
        }
        let mut added_clans_set = HashSet::new();
        let mut added_clans = Vec::new();
        if let Some(ready_list) = groups.get(entry) {
            for a in ready_list {
                if added_clans_set.insert(f64_key(a.clan_id)) {
                    added_clans.push(a.clan_id);
                }
            }
        }

        let mut merged_seen = HashSet::new();
        let mut merged_order = Vec::new();
        if let Some(saved_list) = saved.clan_orders.get(entry) {
            for &cid in saved_list {
                let key = f64_key(cid);
                if active_clans_set.contains(&key) && merged_seen.insert(key) {
                    merged_order.push(cid);
                }
            }
        }
        for cid in added_clans {
            let key = f64_key(cid);
            if active_clans_set.contains(&key) && merged_seen.insert(key) {
                merged_order.push(cid);
            }
        }
        for cid in &active_clans {
            let key = f64_key(*cid);
            if merged_seen.insert(key) {
                merged_order.push(*cid);
            }
        }
        clan_orders.insert(entry.clone(), merged_order);

        let fallback_resumed = if saved.has_resumed_clans {
            false
        } else {
            resumed.get(entry).copied().unwrap_or(false)
        };
        let saved_entry_clans = saved.resumed_clans.get(entry);
        let mut entry_resumed_map = HashMap::new();
        for cid in active_clans {
            let ckey = format_clan_id_key(cid);
            let val = saved_entry_clans
                .and_then(|m| m.get(&ckey))
                .copied()
                .unwrap_or(fallback_resumed);
            entry_resumed_map.insert(ckey, val);
        }
        resumed_clans.insert(entry.clone(), entry_resumed_map);
    }

    let chosen_group = groups.get(&chosen_type).expect("chosen_type exists");
    let ready_clans: HashSet<u64> = chosen_group.iter().map(|a| f64_key(a.clan_id)).collect();
    let chosen_clan_id = clan_orders
        .get(&chosen_type)
        .and_then(|list| list.iter().copied().find(|cid| ready_clans.contains(&f64_key(*cid))))
        .expect("at least one clan is ready");
    let chosen_clan_key = f64_key(chosen_clan_id);

    let ready: Vec<&SchedulerActionInput> = chosen_group
        .iter()
        .filter(|a| f64_key(a.clan_id) == chosen_clan_key)
        .collect();
    let ready_ids: HashSet<u64> = ready.iter().map(|a| f64_key(a.id)).collect();
    let continuation = continuations
        .iter()
        .copied()
        .find(|id| ready_ids.contains(&f64_key(*id)));
    let ordinary = ready
        .iter()
        .copied()
        .find(|a| !continuing.contains(&f64_key(a.id)));

    let clan_str_key = format_clan_id_key(chosen_clan_id);
    let clan_was_resumed = resumed_clans
        .get(&chosen_type)
        .and_then(|m| m.get(&clan_str_key))
        .copied()
        .unwrap_or(false);
    let resume = continuation.is_some() && (!clan_was_resumed || ordinary.is_none());
    let action_id = if resume {
        continuation.expect("continuation exists when resume is true")
    } else {
        ordinary.expect("ordinary exists when resume is false").id
    };

    let before = SchedulerSnapshot {
        order: order.clone(),
        resumed: resumed.clone(),
        clan_orders: clan_orders.clone(),
        resumed_clans: resumed_clans.clone(),
    };

    let mut next_order: Vec<String> = order
        .iter()
        .filter(|t| *t != &chosen_type)
        .cloned()
        .collect();
    next_order.push(chosen_type.clone());

    let mut next_clan_orders = clan_orders;
    if let Some(list) = next_clan_orders.get_mut(&chosen_type) {
        let mut rotated: Vec<f64> = list
            .iter()
            .copied()
            .filter(|cid| f64_key(*cid) != chosen_clan_key)
            .collect();
        rotated.push(chosen_clan_id);
        *list = rotated;
    }

    let mut next_resumed_clans = resumed_clans;
    if let Some(m) = next_resumed_clans.get_mut(&chosen_type) {
        m.insert(clan_str_key, resume);
    }

    let mut next_resumed = resumed;
    next_resumed.insert(chosen_type, resume);

    SchedulerSelection {
        action_id: Some(action_id),
        before: Some(before),
        state: Some(SchedulerState {
            order: next_order,
            clan_orders: next_clan_orders,
            resumed_clans: next_resumed_clans,
            continuations,
            resumed: next_resumed,
        }),
    }
}

pub fn should_refund_claim(
    receipt_id: f64,
    receipt_attempt: f64,
    receipt_lease_until: f64,
    action_id: f64,
    action_attempt: f64,
    action_lease_until: f64,
) -> bool {
    receipt_id == action_id
        && receipt_attempt == action_attempt
        && receipt_lease_until == action_lease_until
}

pub fn continue_action(continuations: &[f64], action_id: f64) -> Vec<f64> {
    let mut out: Vec<f64> = continuations
        .iter()
        .copied()
        .filter(|&entry| entry != action_id)
        .collect();
    out.push(action_id);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn override_num(key: &str, num: f64) -> ConfigOverrideEntry {
        ConfigOverrideEntry {
            key: key.to_string(),
            is_null_or_empty: false,
            bool_val: None,
            num_val: Some(num),
            str_val: Some(num.to_string()),
        }
    }

    fn override_str(key: &str, s: &str) -> ConfigOverrideEntry {
        ConfigOverrideEntry {
            key: key.to_string(),
            is_null_or_empty: s.is_empty(),
            bool_val: None,
            num_val: s.parse::<f64>().ok(),
            str_val: Some(s.to_string()),
        }
    }

    #[test]
    fn config_defaults_and_clamping() {
        let cfg = resolve_config(&[], &[]);
        assert!(cfg.enabled);
        assert_eq!(cfg.founder_min_level, 20.0);
        assert_eq!(cfg.founder_quorum, 5.0);
        assert_eq!(cfg.max_bot_clans, 40.0);
        assert_eq!(cfg.max_bot_member_share, 0.70);
        assert_eq!(cfg.founder_top_share, 0.05);
        assert_eq!(cfg.blood_mark_item_id, 1419.0);
        assert_eq!(cfg.blood_mark_source_npc_id, 12079.0);
        assert!(!cfg.llm_title_management_enabled);

        let opts = vec![
            override_str("llmGoalManagementEnabled", "false"),
            override_num("founderTopShare", 0.0),
            override_num("operationMinMembers", 6.0),
            override_num("operationMaxMembers", 4.0),
            override_num("resolveBudgetMs", 15.0),
            override_num("actionPlayerBudgetMs", 99.0),
        ];
        let env = vec![override_str("llmGoalManagementEnabled", "TRUE")];
        let resolved = resolve_config(&opts, &env);
        assert!(resolved.llm_goal_management_enabled);
        assert_eq!(resolved.founder_top_share, 0.05);
        assert_eq!(resolved.operation_min_members, 6.0);
        assert_eq!(resolved.operation_max_members, 6.0);
        assert_eq!(resolved.resolve_budget_ms, 15.0);
        assert_eq!(resolved.action_player_budget_ms, 15.0);
    }

    #[test]
    fn contracts_normalize_goal_and_state() {
        assert!(is_reason_code("founder_no_quorum"));
        assert!(!is_reason_code("not_a_clan_reason"));
        assert_eq!(REASON_CODES.len(), 40);

        let goal = normalize_goal(
            Some(&GoalInput {
                goal_type: "item".to_string(),
                required: 1.0,
                progress: 0.0,
                plan: Some(PlanInput {
                    kind: "farm".to_string(),
                    source_id: 12079.0,
                    beneficiary_id: f64::NAN,
                    selected_at: 0.0,
                }),
                assigned_member_ids: vec![12.0, 11.0, 12.0, 0.0, -5.0],
                party_id: "  ".to_string(),
                catastrophic_failures: 2.0,
                status: "executing".to_string(),
                reason_codes: vec![" party_not_ready ".to_string(), "party_not_ready".to_string()],
                created_at: 0.0,
                progress_at: 0.0,
                updated_at: 0.0,
            }),
            1234.0,
        )
        .expect("valid goal");
        assert_eq!(goal.assigned_member_ids, vec![11.0, 12.0]);
        assert_eq!(goal.party_id, None);
        assert_eq!(goal.plan.as_ref().unwrap().source_id, Some(12079.0));
        assert_eq!(goal.plan.as_ref().unwrap().beneficiary_id, None);
        assert_eq!(goal.plan.as_ref().unwrap().selected_at, None);
        assert_eq!(goal.created_at, 1234.0);
        assert_eq!(goal.reason_codes, vec!["party_not_ready".to_string()]);

        let st = normalize_state(
            &StateInput {
                mode: " player_managed ".to_string(),
                clan_id: 77.0,
                leader_id: 12.0,
                level: 4.0,
                member_ids: vec![12.0, 11.0, 12.0],
                goal: None,
                contribution_ledger_version: 3.0,
                warehouse_revision: 5.0,
                updated_at: 0.0,
            },
            1234.0,
        )
        .expect("valid state");
        assert_eq!(st.version, 1);
        assert_eq!(st.mode, "player_managed");
        assert_eq!(st.level, 3.0);
        assert_eq!(st.member_ids, vec![11.0, 12.0]);
    }

    #[test]
    fn membership_reconcile_and_raid_keys() {
        assert!(foreign_goal(7.0, 0.0));
        assert!(!foreign_goal(7.0, 7.0));
        assert!(!foreign_goal(0.0, 7.0));

        let no_change = reconcile_state(&ReconcileStateInput {
            activity: "crafting".to_string(),
            current_clan_id: 7.0,
            target_clan_id: 7.0,
            plan_clan_id: 0.0,
            request_clan_id: 0.0,
            has_objective: false,
            objective_clan_id: 0.0,
            travel_reason: String::new(),
            has_craft_shop: true,
            has_craft_station: false,
        });
        assert!(!no_change.changed);

        let left = reconcile_state(&ReconcileStateInput {
            activity: "traveling".to_string(),
            current_clan_id: 7.0,
            target_clan_id: 0.0,
            plan_clan_id: 7.0,
            request_clan_id: 7.0,
            has_objective: true,
            objective_clan_id: 7.0,
            travel_reason: "equipment_craft".to_string(),
            has_craft_shop: false,
            has_craft_station: false,
        });
        assert!(left.changed);
        assert_eq!(left.next_activity.as_deref(), Some("hunting"));
        assert!(left.clear_equipment_plan);
        assert!(left.clear_travel);
        assert!(left.clear_party_request);
        assert!(left.clear_clan_party_objective);

        let raid_keys = active_raid_goal_keys(&[RaidPartyKeyInput {
            status: "active".to_string(),
            source_kind: "raid".to_string(),
            raid_boss: false,
            raid_prep_status: "ready".to_string(),
            raid_encounter_status: "active".to_string(),
            min_party_size: 7.0,
            member_count: 7,
            clan_goal_key: "raid-goal".to_string(),
        }]);
        assert_eq!(raid_keys, vec!["raid-goal".to_string()]);

        let inv = preserve_goal_invalidation(2.0, 1.0, "component_craft", false);
        assert!(inv.apply);
        assert!(inv.clear_travel);
        assert_eq!(inv.next_activity.as_deref(), Some("hunting"));
    }

    #[test]
    fn scheduler_fairness_continuations_and_nan_safety() {
        let actions = vec![
            SchedulerActionInput {
                id: 1.0,
                clan_id: 1.0,
                action_type: "supplies".to_string(),
                status: "pending".to_string(),
                priority: 40.0,
                available_at: 1000.0,
            },
            SchedulerActionInput {
                id: 2.0,
                clan_id: 1.0,
                action_type: "supplies".to_string(),
                status: "pending".to_string(),
                priority: 40.0,
                available_at: 1000.0,
            },
            SchedulerActionInput {
                id: 3.0,
                clan_id: 2.0,
                action_type: "supplies".to_string(),
                status: "pending".to_string(),
                priority: 1.0,
                available_at: 1000.0,
            },
            SchedulerActionInput {
                id: 4.0,
                clan_id: 1.0,
                action_type: "goal_plan".to_string(),
                status: "pending".to_string(),
                priority: 75.0,
                available_at: 1000.0,
            },
        ];

        let sel1 = scheduler_select(&actions, &SchedulerSavedInput::default(), 1000.0);
        assert_eq!(sel1.action_id, Some(4.0));
        let st1 = sel1.state.unwrap();
        assert_eq!(st1.order, vec!["supplies".to_string(), "goal_plan".to_string()]);

        let mut saved2 = SchedulerSavedInput {
            continuations: continue_action(&[], 1.0),
            order: st1.order,
            resumed: st1.resumed,
            clan_orders: st1.clan_orders,
            has_resumed_clans: true,
            resumed_clans: st1.resumed_clans,
        };
        let sel2 = scheduler_select(&actions, &saved2, 1000.0);
        assert_eq!(sel2.action_id, Some(1.0));
        let st2 = sel2.state.unwrap();
        assert_eq!(
            st2.resumed_clans
                .get("supplies")
                .and_then(|m| m.get("1"))
                .copied(),
            Some(true)
        );
        // Next turn for clan 1 in supplies yields to ordinary work (id 2.0) after clan 2 gets its turn.
        saved2.order = st2.order;
        saved2.resumed = st2.resumed;
        saved2.clan_orders = st2.clan_orders;
        saved2.resumed_clans = st2.resumed_clans;
        // Skip goal_plan and clan 2 by removing them to test clan 1 alternation directly.
        let clan1_only: Vec<_> = actions.into_iter().take(2).collect();
        let sel3 = scheduler_select(&clan1_only, &saved2, 1000.0);
        assert_eq!(sel3.action_id, Some(2.0));

        assert!(should_refund_claim(1.0, 2.0, 3.0, 1.0, 2.0, 3.0));
        assert!(!should_refund_claim(1.0, 2.0, 3.0, 1.0, 3.0, 3.0));
    }
}
