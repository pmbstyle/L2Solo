//! Pure-safe Rust domain kernels for:
//! 1. `PopulationConfig`: defaults, env key bindings, override coercion, and bounds normalization.
//! 2. `PopulationMetrics`: counter schema, duration percentile stats (`stats`), snapshot delta
//!    aggregation, and cold safety epoch watermark state machine.

use crate::{f64_cmp_asc, js_round};

pub const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;

// ============================================================================
// 1. PopulationConfig
// ============================================================================

pub const CONFIG_ENV_BINDINGS: &[(&str, &str)] = &[
    ("developerDiagnostics", "BOT_DEVELOPER_DIAGNOSTICS"),
    ("staticBuyersDisabled", "BOT_STATIC_BUYERS_DISABLED"),
    ("staticShotsDisabled", "BOT_STATIC_SHOTS_DISABLED"),
    ("knowledgeErrorsEnabled", "BOT_KNOWLEDGE_ERRORS_ENABLED"),
    ("pvpAggression", "BOT_PVP_AGGRESSION"),
    ("enabled", "BOT_POPULATION_ENABLED"),
    ("backgroundResolverEnabled", "BOT_BACKGROUND_RESOLVER_ENABLED"),
    ("backgroundPartyEnabled", "BOT_BACKGROUND_PARTY_ENABLED"),
    ("phasePolicyEnabled", "BOT_POPULATION_PHASE_POLICY_ENABLED"),
    ("maxPlayingPopulation", "BOT_POPULATION_MAX_PLAYING"),
    ("starterBotsPerRace", "BOT_POPULATION_STARTER_BOTS_PER_RACE"),
    ("generatedColdBatchSize", "BOT_POPULATION_BATCH_SIZE"),
    ("generatedColdSeedDelayMs", "BOT_POPULATION_SEED_DELAY_MS"),
    ("cooldownGraceMs", "BOT_COOLDOWN_GRACE_MS"),
    ("cooldownRadius", "BOT_COOLDOWN_RADIUS"),
    ("activationRadius", "BOT_ACTIVATION_RADIUS"),
    ("maxActivationsPerScan", "BOT_MAX_ACTIVATIONS_PER_SCAN"),
    ("activationFloorDirectZ", "BOT_ACTIVATION_FLOOR_DIRECT_Z"),
    ("activationFloorGeoChecksPerScan", "BOT_ACTIVATION_FLOOR_GEO_CHECKS_PER_SCAN"),
    ("activationFloorCacheMs", "BOT_ACTIVATION_FLOOR_CACHE_MS"),
    ("activationFloorCacheLimit", "BOT_ACTIVATION_FLOOR_CACHE_LIMIT"),
    ("schedulerSliceMs", "BOT_POPULATION_SCHEDULER_SLICE_MS"),
    ("coldOwnerResolveTimeoutMs", "BOT_POPULATION_COLD_OWNER_TIMEOUT_MS"),
    ("coldWorkerBatchSize", "BOT_POPULATION_COLD_WORKER_BATCH_SIZE"),
    ("coldWorkerCommitBatchSize", "BOT_POPULATION_COLD_WORKER_COMMIT_BATCH_SIZE"),
    ("coldWorkerMaxInFlight", "BOT_POPULATION_COLD_WORKER_MAX_IN_FLIGHT"),
    ("coldWorkerOrdinaryFlushMs", "BOT_POPULATION_COLD_WORKER_FLUSH_MS"),
    ("coldWorkerOrdinaryHardMaxMs", "BOT_POPULATION_COLD_WORKER_HARD_MAX_MS"),
    ("coldWorkerCriticalFlushMs", "BOT_POPULATION_COLD_WORKER_CRITICAL_MS"),
    ("coldWorkerHeartbeatMs", "BOT_POPULATION_COLD_WORKER_HEARTBEAT_MS"),
    ("coldWorkerUnhealthyMs", "BOT_POPULATION_COLD_WORKER_UNHEALTHY_MS"),
    ("coldWorkerDeadMs", "BOT_POPULATION_COLD_WORKER_DEAD_MS"),
    ("coldWorkerBootMs", "BOT_POPULATION_COLD_WORKER_BOOT_MS"),
    ("coldWorkerLoopIntervalMs", "BOT_POPULATION_COLD_WORKER_LOOP_MS"),
    ("coldWorkerSnapshotRefreshMs", "BOT_POPULATION_COLD_WORKER_SNAPSHOT_MS"),
    ("coldWorkerSnapshotPageSize", "BOT_POPULATION_COLD_WORKER_SNAPSHOT_PAGE_SIZE"),
    ("coldWorkerSnapshotPlayerPageSize", "BOT_POPULATION_COLD_WORKER_SNAPSHOT_PLAYER_PAGE_SIZE"),
    ("coldWorkerSnapshotMaxDeferralMs", "BOT_POPULATION_COLD_WORKER_SNAPSHOT_MAX_DEFERRAL_MS"),
    ("coldWorkerSnapshotLagThrottleMs", "BOT_POPULATION_COLD_WORKER_SNAPSHOT_LAG_THROTTLE_MS"),
    ("coldWorkerSnapshotLagAbortMs", "BOT_POPULATION_COLD_WORKER_SNAPSHOT_LAG_ABORT_MS"),
    ("coldWorkerQueueMaxEntries", "BOT_POPULATION_COLD_WORKER_QUEUE_ENTRIES"),
    ("coldWorkerQueueMaxBytes", "BOT_POPULATION_COLD_WORKER_QUEUE_BYTES"),
    ("coldWorkerHeapMb", "BOT_POPULATION_COLD_WORKER_HEAP_MB"),
    ("coldWorkerYoungMb", "BOT_POPULATION_COLD_WORKER_YOUNG_MB"),
    ("clanWorkerHeapMb", "BOT_POPULATION_CLAN_WORKER_HEAP_MB"),
    ("clanWorkerYoungMb", "BOT_POPULATION_CLAN_WORKER_YOUNG_MB"),
    ("coldWorkerHeapSnapshot", "BOT_POPULATION_COLD_WORKER_HEAP_SNAPSHOT"),
    ("playerProtectionGraceMs", "BOT_POPULATION_PLAYER_PROTECTION_GRACE_MS"),
    ("schedulerLagThrottleMs", "BOT_POPULATION_SCHEDULER_LAG_THROTTLE_MS"),
    ("schedulerLagAbortMs", "BOT_POPULATION_SCHEDULER_LAG_ABORT_MS"),
    ("backgroundGovernorEnabled", "BOT_BACKGROUND_GOVERNOR_ENABLED"),
    ("backgroundJobTickMs", "BOT_BACKGROUND_JOB_TICK_MS"),
    ("backgroundGovernorWindowMs", "BOT_BACKGROUND_GOVERNOR_WINDOW_MS"),
    ("backgroundGovernorIdleBudgetMs", "BOT_BACKGROUND_GOVERNOR_IDLE_BUDGET_MS"),
    ("backgroundGovernorPlayerBudgetMs", "BOT_BACKGROUND_GOVERNOR_PLAYER_BUDGET_MS"),
    ("backgroundGovernorIdleDbQueueMax", "BOT_BACKGROUND_GOVERNOR_IDLE_DB_QUEUE_MAX"),
    ("backgroundGovernorPlayerDbQueueMax", "BOT_BACKGROUND_GOVERNOR_PLAYER_DB_QUEUE_MAX"),
    ("backgroundGovernorLagAbortMs", "BOT_BACKGROUND_GOVERNOR_LAG_ABORT_MS"),
    ("partyFormationIdleBudgetMs", "BOT_POPULATION_PARTY_FORMATION_IDLE_BUDGET_MS"),
    ("partyFormationPlayerBudgetMs", "BOT_POPULATION_PARTY_FORMATION_PLAYER_BUDGET_MS"),
    ("marketTradeChatEnabled", "BOT_MARKET_TRADE_CHAT_ENABLED"),
    ("marketTradeChatIntervalMs", "BOT_MARKET_TRADE_CHAT_INTERVAL_MS"),
    ("marketTradeChatGlobalMinIntervalMs", "BOT_MARKET_TRADE_CHAT_GLOBAL_MIN_INTERVAL_MS"),
    ("partyHistoryRetentionMs", "BOT_PARTY_HISTORY_RETENTION_MS"),
    ("partyHistoryCleanupBatchSize", "BOT_PARTY_HISTORY_CLEANUP_BATCH_SIZE"),
    ("partyHistoryCleanupIntervalMs", "BOT_PARTY_HISTORY_CLEANUP_INTERVAL_MS"),
    ("stateRetentionEnabled", "BOT_STATE_RETENTION_ENABLED"),
    ("stateRetentionStartDelayMs", "BOT_STATE_RETENTION_START_DELAY_MS"),
    ("stateRetentionIntervalMs", "BOT_STATE_RETENTION_INTERVAL_MS"),
    ("stateRetentionPassPauseMs", "BOT_STATE_RETENTION_PASS_PAUSE_MS"),
    ("stateRetentionIdlePauseMs", "BOT_STATE_RETENTION_IDLE_PAUSE_MS"),
    ("stateRetentionBatchSize", "BOT_STATE_RETENTION_BATCH_SIZE"),
    ("stateRetentionBudgetMs", "BOT_STATE_RETENTION_BUDGET_MS"),
    ("activityJournalRetentionMs", "BOT_ACTIVITY_JOURNAL_RETENTION_MS"),
    ("activityJournalRowsPerPair", "BOT_ACTIVITY_JOURNAL_ROWS_PER_PAIR"),
    ("activityJournalMaxRows", "BOT_ACTIVITY_JOURNAL_MAX_ROWS"),
    ("aiAuditRetentionMs", "BOT_AI_AUDIT_RETENTION_MS"),
    ("toolOutcomeMaxRows", "BOT_TOOL_OUTCOME_MAX_ROWS"),
    ("llmTurnMaxRows", "BOT_LLM_TURN_MAX_ROWS"),
    ("staleLlmTurnMs", "BOT_STALE_LLM_TURN_MS"),
    ("compactedConversationRetentionMs", "BOT_COMPACTED_CONVERSATION_RETENTION_MS"),
    ("conversationMaxUncompactedRows", "BOT_CONVERSATION_MAX_UNCOMPACTED_ROWS"),
    ("devLogPlayerChat", "BOT_DEV_LOG_PLAYER_CHAT"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct PopulationConfigData {
    pub speech_language: String,
    pub enabled: bool,
    pub static_buyers_disabled: bool,
    pub static_shots_disabled: bool,
    pub developer_diagnostics: bool,
    pub decision_trace: bool,
    pub knowledge_errors_enabled: bool,
    pub background_resolver_enabled: bool,
    pub background_party_enabled: bool,
    pub opportunistic_raids_enabled: bool,
    pub opportunistic_raid_interval_ms: f64,
    pub opportunistic_raid_member_cooldown_ms: f64,
    pub opportunistic_raid_max_parties: f64,
    pub opportunistic_raid_alive_fraction: f64,
    pub opportunistic_raid_max_fight_seconds: f64,
    pub opportunistic_raid_shot_reserve: f64,
    pub opportunistic_raid_expedition_ms: f64,
    pub phase_policy_enabled: bool,
    pub summary_interval_ms: f64,
    pub scheduler_interval_ms: f64,
    pub scheduler_slice_ms: f64,
    pub cold_owner_resolve_timeout_ms: f64,
    pub cold_worker_batch_size: f64,
    pub cold_worker_commit_batch_size: f64,
    pub cold_worker_player_max_in_flight: f64,
    pub cold_worker_lag_max_in_flight: f64,
    pub cold_worker_max_in_flight: f64,
    pub cold_worker_ordinary_flush_ms: f64,
    pub cold_worker_ordinary_hard_max_ms: f64,
    pub cold_worker_critical_flush_ms: f64,
    pub cold_worker_heartbeat_ms: f64,
    pub cold_worker_unhealthy_ms: f64,
    pub cold_worker_dead_ms: f64,
    pub cold_worker_boot_ms: f64,
    pub cold_worker_loop_interval_ms: f64,
    pub cold_worker_snapshot_refresh_ms: f64,
    pub cold_worker_snapshot_page_size: f64,
    pub cold_worker_snapshot_player_page_size: f64,
    pub cold_worker_snapshot_max_deferral_ms: f64,
    pub cold_worker_snapshot_lag_throttle_ms: f64,
    pub cold_worker_snapshot_lag_abort_ms: f64,
    pub cold_worker_queue_max_entries: f64,
    pub cold_worker_queue_max_bytes: f64,
    pub cold_worker_heap_mb: f64,
    pub cold_worker_young_mb: f64,
    pub clan_worker_heap_mb: f64,
    pub clan_worker_young_mb: f64,
    pub cold_worker_heap_snapshot: bool,
    pub player_protection_grace_ms: f64,
    pub scheduler_lag_throttle_ms: f64,
    pub scheduler_lag_abort_ms: f64,
    pub background_governor_enabled: bool,
    pub background_job_tick_ms: f64,
    pub background_governor_window_ms: f64,
    pub background_governor_idle_budget_ms: f64,
    pub background_governor_player_budget_ms: f64,
    pub background_governor_idle_db_queue_max: f64,
    pub background_governor_player_db_queue_max: f64,
    pub background_governor_lag_abort_ms: f64,
    pub party_formation_idle_budget_ms: f64,
    pub party_formation_player_budget_ms: f64,
    pub party_formation_slice_ms: f64,
    pub class_progression_migration_interval_ms: f64,
    pub class_progression_migration_batch_size: f64,
    pub phase_policy_interval_ms: f64,
    pub max_playing_population: f64,
    pub starter_bots_per_race: f64,
    pub class_mix: String,
    pub generated_cold_batch_size: f64,
    pub generated_cold_seed_delay_ms: f64,
    pub state_retention_enabled: bool,
    pub state_retention_start_delay_ms: f64,
    pub state_retention_interval_ms: f64,
    pub state_retention_pass_pause_ms: f64,
    pub state_retention_idle_pause_ms: f64,
    pub state_retention_batch_size: f64,
    pub state_retention_budget_ms: f64,
    pub activity_journal_retention_ms: f64,
    pub activity_journal_rows_per_pair: f64,
    pub activity_journal_max_rows: f64,
    pub ai_audit_retention_ms: f64,
    pub tool_outcome_max_rows: f64,
    pub llm_turn_max_rows: f64,
    pub stale_llm_turn_ms: f64,
    pub compacted_conversation_retention_ms: f64,
    pub conversation_max_uncompacted_rows: f64,
    pub party_formation_batch_size: f64,
    pub cold_competition_actions_enabled: bool,
    pub cold_competition_conflicts_enabled: bool,
    pub cold_competition_pvp_enabled: bool,
    pub pvp_aggression: f64,
    pub party_min_size: f64,
    pub party_max_size: f64,
    pub party_history_retention_ms: f64,
    pub party_history_cleanup_batch_size: f64,
    pub party_history_cleanup_interval_ms: f64,
    pub cooldown_grace_ms: f64,
    pub cooldown_batch_size: f64,
    pub cooldown_radius: f64,
    pub activation_radius: f64,
    pub max_activations_per_scan: f64,
    pub activation_placement_radius: f64,
    pub activation_min_player_distance: f64,
    pub activation_placement_attempts: f64,
    pub activation_floor_direct_z: f64,
    pub activation_floor_geo_checks_per_scan: f64,
    pub activation_floor_cache_ms: f64,
    pub activation_floor_cache_limit: f64,
    pub global_chat_enabled: bool,
    pub clan_chat_enabled: bool,
    pub clan_chat_min_interval_ms: f64,
    pub chat_reactions_enabled: bool,
    pub chat_reaction_chance: f64,
    pub global_chat_chance: f64,
    pub global_chat_important_chance: f64,
    pub global_chat_min_interval_ms: f64,
    pub global_chat_topic_interval_ms: f64,
    pub market_trade_chat_enabled: bool,
    pub market_trade_chat_interval_ms: f64,
    pub market_trade_chat_global_min_interval_ms: f64,
    pub dev_log_player_chat: bool,
    pub resolve_slow_ms: f64,
    pub resolve_sample_limit: f64,
    pub event_loop_sample_ms: f64,
    pub slow_event_loop_lag_ms: f64,
}

impl Default for PopulationConfigData {
    fn default() -> Self {
        Self {
            speech_language: "en".to_string(),
            enabled: true,
            static_buyers_disabled: false,
            static_shots_disabled: false,
            developer_diagnostics: false,
            decision_trace: false,
            knowledge_errors_enabled: true,
            background_resolver_enabled: true,
            background_party_enabled: true,
            opportunistic_raids_enabled: true,
            opportunistic_raid_interval_ms: 15.0 * 60_000.0,
            opportunistic_raid_member_cooldown_ms: 30.0 * 60_000.0,
            opportunistic_raid_max_parties: 2.0,
            opportunistic_raid_alive_fraction: 0.5,
            opportunistic_raid_max_fight_seconds: 720.0,
            opportunistic_raid_shot_reserve: 1.3,
            opportunistic_raid_expedition_ms: 45.0 * 60_000.0,
            phase_policy_enabled: true,
            summary_interval_ms: 30_000.0,
            scheduler_interval_ms: 5000.0,
            scheduler_slice_ms: 12.0,
            cold_owner_resolve_timeout_ms: 10_000.0,
            cold_worker_batch_size: 64.0,
            cold_worker_commit_batch_size: 32.0,
            cold_worker_player_max_in_flight: 16.0,
            cold_worker_lag_max_in_flight: 2.0,
            cold_worker_max_in_flight: 32.0,
            cold_worker_ordinary_flush_ms: 2000.0,
            cold_worker_ordinary_hard_max_ms: 5000.0,
            cold_worker_critical_flush_ms: 100.0,
            cold_worker_heartbeat_ms: 1000.0,
            cold_worker_unhealthy_ms: 5000.0,
            cold_worker_dead_ms: 10_000.0,
            cold_worker_boot_ms: 60_000.0,
            cold_worker_loop_interval_ms: 20.0,
            cold_worker_snapshot_refresh_ms: 10_000.0,
            cold_worker_snapshot_page_size: 48.0,
            cold_worker_snapshot_player_page_size: 32.0,
            cold_worker_snapshot_max_deferral_ms: 5000.0,
            cold_worker_snapshot_lag_throttle_ms: 40.0,
            cold_worker_snapshot_lag_abort_ms: 120.0,
            cold_worker_queue_max_entries: 1024.0,
            cold_worker_queue_max_bytes: (4 * 1024 * 1024) as f64,
            cold_worker_heap_mb: 512.0,
            cold_worker_young_mb: 192.0,
            clan_worker_heap_mb: 256.0,
            clan_worker_young_mb: 48.0,
            cold_worker_heap_snapshot: false,
            player_protection_grace_ms: 30_000.0,
            scheduler_lag_throttle_ms: 40.0,
            scheduler_lag_abort_ms: 120.0,
            background_governor_enabled: true,
            background_job_tick_ms: 250.0,
            background_governor_window_ms: 1000.0,
            background_governor_idle_budget_ms: 250.0,
            background_governor_player_budget_ms: 80.0,
            background_governor_idle_db_queue_max: 8.0,
            background_governor_player_db_queue_max: 8.0,
            background_governor_lag_abort_ms: 120.0,
            party_formation_idle_budget_ms: 3000.0,
            party_formation_player_budget_ms: 25.0,
            party_formation_slice_ms: 12.0,
            class_progression_migration_interval_ms: 10_000.0,
            class_progression_migration_batch_size: 5.0,
            phase_policy_interval_ms: 10_000.0,
            max_playing_population: 1700.0,
            starter_bots_per_race: 30.0,
            class_mix: "humanFighter:18,humanMystic:4,elfFighter:16,elfMystic:6,darkFighter:17,darkMystic:6,orcFighter:16,orcMystic:5,dwarf:12".to_string(),
            generated_cold_batch_size: 50.0,
            generated_cold_seed_delay_ms: 45_000.0,
            state_retention_enabled: true,
            state_retention_start_delay_ms: 90_000.0,
            state_retention_interval_ms: 1000.0,
            state_retention_pass_pause_ms: 60_000.0,
            state_retention_idle_pause_ms: 10.0 * 60.0 * 1000.0,
            state_retention_batch_size: 64.0,
            state_retention_budget_ms: 12.0,
            activity_journal_retention_ms: 30.0 * 24.0 * 60.0 * 60.0 * 1000.0,
            activity_journal_rows_per_pair: 128.0,
            activity_journal_max_rows: 100_000.0,
            ai_audit_retention_ms: 30.0 * 24.0 * 60.0 * 60.0 * 1000.0,
            tool_outcome_max_rows: 50_000.0,
            llm_turn_max_rows: 50_000.0,
            stale_llm_turn_ms: 7.0 * 24.0 * 60.0 * 60.0 * 1000.0,
            compacted_conversation_retention_ms: 24.0 * 60.0 * 60.0 * 1000.0,
            conversation_max_uncompacted_rows: 512.0,
            party_formation_batch_size: 6.0,
            cold_competition_actions_enabled: true,
            cold_competition_conflicts_enabled: true,
            cold_competition_pvp_enabled: true,
            pvp_aggression: 0.5,
            party_min_size: 2.0,
            party_max_size: 5.0,
            party_history_retention_ms: 24.0 * 60.0 * 60.0 * 1000.0,
            party_history_cleanup_batch_size: 1000.0,
            party_history_cleanup_interval_ms: 60.0 * 60.0 * 1000.0,
            cooldown_grace_ms: 120_000.0,
            cooldown_batch_size: 20.0,
            cooldown_radius: 9000.0,
            activation_radius: 7600.0,
            max_activations_per_scan: 6.0,
            activation_placement_radius: 1400.0,
            activation_min_player_distance: 450.0,
            activation_placement_attempts: 8.0,
            activation_floor_direct_z: 1200.0,
            activation_floor_geo_checks_per_scan: 24.0,
            activation_floor_cache_ms: 30_000.0,
            activation_floor_cache_limit: 2048.0,
            global_chat_enabled: true,
            clan_chat_enabled: true,
            clan_chat_min_interval_ms: 15_000.0,
            chat_reactions_enabled: true,
            chat_reaction_chance: 0.45,
            global_chat_chance: 0.015,
            global_chat_important_chance: 0.25,
            global_chat_min_interval_ms: 18_000.0,
            global_chat_topic_interval_ms: 120_000.0,
            market_trade_chat_enabled: true,
            market_trade_chat_interval_ms: 8.0 * 60.0 * 1000.0,
            market_trade_chat_global_min_interval_ms: 100_000.0,
            dev_log_player_chat: true,
            resolve_slow_ms: 250.0,
            resolve_sample_limit: 200.0,
            event_loop_sample_ms: 1000.0,
            slow_event_loop_lag_ms: 75.0,
        }
    }
}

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

fn parse_str(entry: &ConfigOverrideEntry, fallback: &str) -> String {
    if entry.is_null_or_empty {
        return fallback.to_string();
    }
    match entry.str_val.as_deref() {
        Some(s) => s.to_string(),
        None => fallback.to_string(),
    }
}

fn apply_config_overrides(cfg: &mut PopulationConfigData, entries: &[ConfigOverrideEntry]) {
    for entry in entries {
        match entry.key.as_str() {
            "speechLanguage" => cfg.speech_language = parse_str(entry, &cfg.speech_language),
            "enabled" => cfg.enabled = parse_bool(entry, cfg.enabled),
            "staticBuyersDisabled" => {
                cfg.static_buyers_disabled = parse_bool(entry, cfg.static_buyers_disabled);
            }
            "staticShotsDisabled" => {
                cfg.static_shots_disabled = parse_bool(entry, cfg.static_shots_disabled);
            }
            "developerDiagnostics" => {
                cfg.developer_diagnostics = parse_bool(entry, cfg.developer_diagnostics);
            }
            "decisionTrace" => cfg.decision_trace = parse_bool(entry, cfg.decision_trace),
            "knowledgeErrorsEnabled" => {
                cfg.knowledge_errors_enabled = parse_bool(entry, cfg.knowledge_errors_enabled);
            }
            "backgroundResolverEnabled" => {
                cfg.background_resolver_enabled =
                    parse_bool(entry, cfg.background_resolver_enabled);
            }
            "backgroundPartyEnabled" => {
                cfg.background_party_enabled = parse_bool(entry, cfg.background_party_enabled);
            }
            "opportunisticRaidsEnabled" => {
                cfg.opportunistic_raids_enabled =
                    parse_bool(entry, cfg.opportunistic_raids_enabled);
            }
            "opportunisticRaidIntervalMs" => {
                cfg.opportunistic_raid_interval_ms =
                    parse_num(entry, cfg.opportunistic_raid_interval_ms);
            }
            "opportunisticRaidMemberCooldownMs" => {
                cfg.opportunistic_raid_member_cooldown_ms =
                    parse_num(entry, cfg.opportunistic_raid_member_cooldown_ms);
            }
            "opportunisticRaidMaxParties" => {
                cfg.opportunistic_raid_max_parties =
                    parse_num(entry, cfg.opportunistic_raid_max_parties);
            }
            "opportunisticRaidAliveFraction" => {
                cfg.opportunistic_raid_alive_fraction =
                    parse_num(entry, cfg.opportunistic_raid_alive_fraction);
            }
            "opportunisticRaidMaxFightSeconds" => {
                cfg.opportunistic_raid_max_fight_seconds =
                    parse_num(entry, cfg.opportunistic_raid_max_fight_seconds);
            }
            "opportunisticRaidShotReserve" => {
                cfg.opportunistic_raid_shot_reserve =
                    parse_num(entry, cfg.opportunistic_raid_shot_reserve);
            }
            "opportunisticRaidExpeditionMs" => {
                cfg.opportunistic_raid_expedition_ms =
                    parse_num(entry, cfg.opportunistic_raid_expedition_ms);
            }
            "phasePolicyEnabled" => {
                cfg.phase_policy_enabled = parse_bool(entry, cfg.phase_policy_enabled);
            }
            "summaryIntervalMs" => {
                cfg.summary_interval_ms = parse_num(entry, cfg.summary_interval_ms);
            }
            "schedulerIntervalMs" => {
                cfg.scheduler_interval_ms = parse_num(entry, cfg.scheduler_interval_ms);
            }
            "schedulerSliceMs" => {
                cfg.scheduler_slice_ms = parse_num(entry, cfg.scheduler_slice_ms);
            }
            "coldOwnerResolveTimeoutMs" => {
                cfg.cold_owner_resolve_timeout_ms =
                    parse_num(entry, cfg.cold_owner_resolve_timeout_ms);
            }
            "coldWorkerBatchSize" => {
                cfg.cold_worker_batch_size = parse_num(entry, cfg.cold_worker_batch_size);
            }
            "coldWorkerCommitBatchSize" => {
                cfg.cold_worker_commit_batch_size =
                    parse_num(entry, cfg.cold_worker_commit_batch_size);
            }
            "coldWorkerPlayerMaxInFlight" => {
                cfg.cold_worker_player_max_in_flight =
                    parse_num(entry, cfg.cold_worker_player_max_in_flight);
            }
            "coldWorkerLagMaxInFlight" => {
                cfg.cold_worker_lag_max_in_flight =
                    parse_num(entry, cfg.cold_worker_lag_max_in_flight);
            }
            "coldWorkerMaxInFlight" => {
                cfg.cold_worker_max_in_flight = parse_num(entry, cfg.cold_worker_max_in_flight);
            }
            "coldWorkerOrdinaryFlushMs" => {
                cfg.cold_worker_ordinary_flush_ms =
                    parse_num(entry, cfg.cold_worker_ordinary_flush_ms);
            }
            "coldWorkerOrdinaryHardMaxMs" => {
                cfg.cold_worker_ordinary_hard_max_ms =
                    parse_num(entry, cfg.cold_worker_ordinary_hard_max_ms);
            }
            "coldWorkerCriticalFlushMs" => {
                cfg.cold_worker_critical_flush_ms =
                    parse_num(entry, cfg.cold_worker_critical_flush_ms);
            }
            "coldWorkerHeartbeatMs" => {
                cfg.cold_worker_heartbeat_ms = parse_num(entry, cfg.cold_worker_heartbeat_ms);
            }
            "coldWorkerUnhealthyMs" => {
                cfg.cold_worker_unhealthy_ms = parse_num(entry, cfg.cold_worker_unhealthy_ms);
            }
            "coldWorkerDeadMs" => {
                cfg.cold_worker_dead_ms = parse_num(entry, cfg.cold_worker_dead_ms);
            }
            "coldWorkerBootMs" => {
                cfg.cold_worker_boot_ms = parse_num(entry, cfg.cold_worker_boot_ms);
            }
            "coldWorkerLoopIntervalMs" => {
                cfg.cold_worker_loop_interval_ms =
                    parse_num(entry, cfg.cold_worker_loop_interval_ms);
            }
            "coldWorkerSnapshotRefreshMs" => {
                cfg.cold_worker_snapshot_refresh_ms =
                    parse_num(entry, cfg.cold_worker_snapshot_refresh_ms);
            }
            "coldWorkerSnapshotPageSize" => {
                cfg.cold_worker_snapshot_page_size =
                    parse_num(entry, cfg.cold_worker_snapshot_page_size);
            }
            "coldWorkerSnapshotPlayerPageSize" => {
                cfg.cold_worker_snapshot_player_page_size =
                    parse_num(entry, cfg.cold_worker_snapshot_player_page_size);
            }
            "coldWorkerSnapshotMaxDeferralMs" => {
                cfg.cold_worker_snapshot_max_deferral_ms =
                    parse_num(entry, cfg.cold_worker_snapshot_max_deferral_ms);
            }
            "coldWorkerSnapshotLagThrottleMs" => {
                cfg.cold_worker_snapshot_lag_throttle_ms =
                    parse_num(entry, cfg.cold_worker_snapshot_lag_throttle_ms);
            }
            "coldWorkerSnapshotLagAbortMs" => {
                cfg.cold_worker_snapshot_lag_abort_ms =
                    parse_num(entry, cfg.cold_worker_snapshot_lag_abort_ms);
            }
            "coldWorkerQueueMaxEntries" => {
                cfg.cold_worker_queue_max_entries =
                    parse_num(entry, cfg.cold_worker_queue_max_entries);
            }
            "coldWorkerQueueMaxBytes" => {
                cfg.cold_worker_queue_max_bytes = parse_num(entry, cfg.cold_worker_queue_max_bytes);
            }
            "coldWorkerHeapMb" => {
                cfg.cold_worker_heap_mb = parse_num(entry, cfg.cold_worker_heap_mb);
            }
            "coldWorkerYoungMb" => {
                cfg.cold_worker_young_mb = parse_num(entry, cfg.cold_worker_young_mb);
            }
            "clanWorkerHeapMb" => {
                cfg.clan_worker_heap_mb = parse_num(entry, cfg.clan_worker_heap_mb);
            }
            "clanWorkerYoungMb" => {
                cfg.clan_worker_young_mb = parse_num(entry, cfg.clan_worker_young_mb);
            }
            "coldWorkerHeapSnapshot" => {
                cfg.cold_worker_heap_snapshot = parse_bool(entry, cfg.cold_worker_heap_snapshot);
            }
            "playerProtectionGraceMs" => {
                cfg.player_protection_grace_ms = parse_num(entry, cfg.player_protection_grace_ms);
            }
            "schedulerLagThrottleMs" => {
                cfg.scheduler_lag_throttle_ms = parse_num(entry, cfg.scheduler_lag_throttle_ms);
            }
            "schedulerLagAbortMs" => {
                cfg.scheduler_lag_abort_ms = parse_num(entry, cfg.scheduler_lag_abort_ms);
            }
            "backgroundGovernorEnabled" => {
                cfg.background_governor_enabled =
                    parse_bool(entry, cfg.background_governor_enabled);
            }
            "backgroundJobTickMs" => {
                cfg.background_job_tick_ms = parse_num(entry, cfg.background_job_tick_ms);
            }
            "backgroundGovernorWindowMs" => {
                cfg.background_governor_window_ms =
                    parse_num(entry, cfg.background_governor_window_ms);
            }
            "backgroundGovernorIdleBudgetMs" => {
                cfg.background_governor_idle_budget_ms =
                    parse_num(entry, cfg.background_governor_idle_budget_ms);
            }
            "backgroundGovernorPlayerBudgetMs" => {
                cfg.background_governor_player_budget_ms =
                    parse_num(entry, cfg.background_governor_player_budget_ms);
            }
            "backgroundGovernorIdleDbQueueMax" => {
                cfg.background_governor_idle_db_queue_max =
                    parse_num(entry, cfg.background_governor_idle_db_queue_max);
            }
            "backgroundGovernorPlayerDbQueueMax" => {
                cfg.background_governor_player_db_queue_max =
                    parse_num(entry, cfg.background_governor_player_db_queue_max);
            }
            "backgroundGovernorLagAbortMs" => {
                cfg.background_governor_lag_abort_ms =
                    parse_num(entry, cfg.background_governor_lag_abort_ms);
            }
            "partyFormationIdleBudgetMs" => {
                cfg.party_formation_idle_budget_ms =
                    parse_num(entry, cfg.party_formation_idle_budget_ms);
            }
            "partyFormationPlayerBudgetMs" => {
                cfg.party_formation_player_budget_ms =
                    parse_num(entry, cfg.party_formation_player_budget_ms);
            }
            "partyFormationSliceMs" => {
                cfg.party_formation_slice_ms = parse_num(entry, cfg.party_formation_slice_ms);
            }
            "classProgressionMigrationIntervalMs" => {
                cfg.class_progression_migration_interval_ms =
                    parse_num(entry, cfg.class_progression_migration_interval_ms);
            }
            "classProgressionMigrationBatchSize" => {
                cfg.class_progression_migration_batch_size =
                    parse_num(entry, cfg.class_progression_migration_batch_size);
            }
            "phasePolicyIntervalMs" => {
                cfg.phase_policy_interval_ms = parse_num(entry, cfg.phase_policy_interval_ms);
            }
            "maxPlayingPopulation" => {
                cfg.max_playing_population = parse_num(entry, cfg.max_playing_population);
            }
            "starterBotsPerRace" => {
                cfg.starter_bots_per_race = parse_num(entry, cfg.starter_bots_per_race);
            }
            "classMix" => cfg.class_mix = parse_str(entry, &cfg.class_mix),
            "generatedColdBatchSize" => {
                cfg.generated_cold_batch_size = parse_num(entry, cfg.generated_cold_batch_size);
            }
            "generatedColdSeedDelayMs" => {
                cfg.generated_cold_seed_delay_ms =
                    parse_num(entry, cfg.generated_cold_seed_delay_ms);
            }
            "stateRetentionEnabled" => {
                cfg.state_retention_enabled = parse_bool(entry, cfg.state_retention_enabled);
            }
            "stateRetentionStartDelayMs" => {
                cfg.state_retention_start_delay_ms =
                    parse_num(entry, cfg.state_retention_start_delay_ms);
            }
            "stateRetentionIntervalMs" => {
                cfg.state_retention_interval_ms = parse_num(entry, cfg.state_retention_interval_ms);
            }
            "stateRetentionPassPauseMs" => {
                cfg.state_retention_pass_pause_ms =
                    parse_num(entry, cfg.state_retention_pass_pause_ms);
            }
            "stateRetentionIdlePauseMs" => {
                cfg.state_retention_idle_pause_ms =
                    parse_num(entry, cfg.state_retention_idle_pause_ms);
            }
            "stateRetentionBatchSize" => {
                cfg.state_retention_batch_size = parse_num(entry, cfg.state_retention_batch_size);
            }
            "stateRetentionBudgetMs" => {
                cfg.state_retention_budget_ms = parse_num(entry, cfg.state_retention_budget_ms);
            }
            "activityJournalRetentionMs" => {
                cfg.activity_journal_retention_ms =
                    parse_num(entry, cfg.activity_journal_retention_ms);
            }
            "activityJournalRowsPerPair" => {
                cfg.activity_journal_rows_per_pair =
                    parse_num(entry, cfg.activity_journal_rows_per_pair);
            }
            "activityJournalMaxRows" => {
                cfg.activity_journal_max_rows = parse_num(entry, cfg.activity_journal_max_rows);
            }
            "aiAuditRetentionMs" => {
                cfg.ai_audit_retention_ms = parse_num(entry, cfg.ai_audit_retention_ms);
            }
            "toolOutcomeMaxRows" => {
                cfg.tool_outcome_max_rows = parse_num(entry, cfg.tool_outcome_max_rows);
            }
            "llmTurnMaxRows" => cfg.llm_turn_max_rows = parse_num(entry, cfg.llm_turn_max_rows),
            "staleLlmTurnMs" => cfg.stale_llm_turn_ms = parse_num(entry, cfg.stale_llm_turn_ms),
            "compactedConversationRetentionMs" => {
                cfg.compacted_conversation_retention_ms =
                    parse_num(entry, cfg.compacted_conversation_retention_ms);
            }
            "conversationMaxUncompactedRows" => {
                cfg.conversation_max_uncompacted_rows =
                    parse_num(entry, cfg.conversation_max_uncompacted_rows);
            }
            "partyFormationBatchSize" => {
                cfg.party_formation_batch_size = parse_num(entry, cfg.party_formation_batch_size);
            }
            "coldCompetitionActionsEnabled" => {
                cfg.cold_competition_actions_enabled =
                    parse_bool(entry, cfg.cold_competition_actions_enabled);
            }
            "coldCompetitionConflictsEnabled" => {
                cfg.cold_competition_conflicts_enabled =
                    parse_bool(entry, cfg.cold_competition_conflicts_enabled);
            }
            "coldCompetitionPvpEnabled" => {
                cfg.cold_competition_pvp_enabled =
                    parse_bool(entry, cfg.cold_competition_pvp_enabled);
            }
            "pvpAggression" => cfg.pvp_aggression = parse_num(entry, cfg.pvp_aggression),
            "partyMinSize" => cfg.party_min_size = parse_num(entry, cfg.party_min_size),
            "partyMaxSize" => cfg.party_max_size = parse_num(entry, cfg.party_max_size),
            "partyHistoryRetentionMs" => {
                cfg.party_history_retention_ms = parse_num(entry, cfg.party_history_retention_ms);
            }
            "partyHistoryCleanupBatchSize" => {
                cfg.party_history_cleanup_batch_size =
                    parse_num(entry, cfg.party_history_cleanup_batch_size);
            }
            "partyHistoryCleanupIntervalMs" => {
                cfg.party_history_cleanup_interval_ms =
                    parse_num(entry, cfg.party_history_cleanup_interval_ms);
            }
            "cooldownGraceMs" => cfg.cooldown_grace_ms = parse_num(entry, cfg.cooldown_grace_ms),
            "cooldownBatchSize" => {
                cfg.cooldown_batch_size = parse_num(entry, cfg.cooldown_batch_size);
            }
            "cooldownRadius" => cfg.cooldown_radius = parse_num(entry, cfg.cooldown_radius),
            "activationRadius" => cfg.activation_radius = parse_num(entry, cfg.activation_radius),
            "maxActivationsPerScan" => {
                cfg.max_activations_per_scan = parse_num(entry, cfg.max_activations_per_scan);
            }
            "activationPlacementRadius" => {
                cfg.activation_placement_radius =
                    parse_num(entry, cfg.activation_placement_radius);
            }
            "activationMinPlayerDistance" => {
                cfg.activation_min_player_distance =
                    parse_num(entry, cfg.activation_min_player_distance);
            }
            "activationPlacementAttempts" => {
                cfg.activation_placement_attempts =
                    parse_num(entry, cfg.activation_placement_attempts);
            }
            "activationFloorDirectZ" => {
                cfg.activation_floor_direct_z = parse_num(entry, cfg.activation_floor_direct_z);
            }
            "activationFloorGeoChecksPerScan" => {
                cfg.activation_floor_geo_checks_per_scan =
                    parse_num(entry, cfg.activation_floor_geo_checks_per_scan);
            }
            "activationFloorCacheMs" => {
                cfg.activation_floor_cache_ms = parse_num(entry, cfg.activation_floor_cache_ms);
            }
            "activationFloorCacheLimit" => {
                cfg.activation_floor_cache_limit =
                    parse_num(entry, cfg.activation_floor_cache_limit);
            }
            "globalChatEnabled" => {
                cfg.global_chat_enabled = parse_bool(entry, cfg.global_chat_enabled);
            }
            "clanChatEnabled" => cfg.clan_chat_enabled = parse_bool(entry, cfg.clan_chat_enabled),
            "clanChatMinIntervalMs" => {
                cfg.clan_chat_min_interval_ms = parse_num(entry, cfg.clan_chat_min_interval_ms);
            }
            "chatReactionsEnabled" => {
                cfg.chat_reactions_enabled = parse_bool(entry, cfg.chat_reactions_enabled);
            }
            "chatReactionChance" => {
                cfg.chat_reaction_chance = parse_num(entry, cfg.chat_reaction_chance);
            }
            "globalChatChance" => cfg.global_chat_chance = parse_num(entry, cfg.global_chat_chance),
            "globalChatImportantChance" => {
                cfg.global_chat_important_chance =
                    parse_num(entry, cfg.global_chat_important_chance);
            }
            "globalChatMinIntervalMs" => {
                cfg.global_chat_min_interval_ms = parse_num(entry, cfg.global_chat_min_interval_ms);
            }
            "globalChatTopicIntervalMs" => {
                cfg.global_chat_topic_interval_ms =
                    parse_num(entry, cfg.global_chat_topic_interval_ms);
            }
            "marketTradeChatEnabled" => {
                cfg.market_trade_chat_enabled = parse_bool(entry, cfg.market_trade_chat_enabled);
            }
            "marketTradeChatIntervalMs" => {
                cfg.market_trade_chat_interval_ms =
                    parse_num(entry, cfg.market_trade_chat_interval_ms);
            }
            "marketTradeChatGlobalMinIntervalMs" => {
                cfg.market_trade_chat_global_min_interval_ms =
                    parse_num(entry, cfg.market_trade_chat_global_min_interval_ms);
            }
            "devLogPlayerChat" => {
                cfg.dev_log_player_chat = parse_bool(entry, cfg.dev_log_player_chat);
            }
            "resolveSlowMs" => cfg.resolve_slow_ms = parse_num(entry, cfg.resolve_slow_ms),
            "resolveSampleLimit" => {
                cfg.resolve_sample_limit = parse_num(entry, cfg.resolve_sample_limit);
            }
            "eventLoopSampleMs" => {
                cfg.event_loop_sample_ms = parse_num(entry, cfg.event_loop_sample_ms);
            }
            "slowEventLoopLagMs" => {
                cfg.slow_event_loop_lag_ms = parse_num(entry, cfg.slow_event_loop_lag_ms);
            }
            _ => {}
        }
    }
}

pub fn resolve_population_config(
    file_entries: &[ConfigOverrideEntry],
    env_entries: &[ConfigOverrideEntry],
) -> (PopulationConfigData, PopulationConfigData) {
    let defaults = PopulationConfigData::default();
    let mut cfg = defaults.clone();
    apply_config_overrides(&mut cfg, file_entries);
    apply_config_overrides(&mut cfg, env_entries);

    let max_pop = cfg.max_playing_population;
    cfg.max_playing_population = if max_pop.is_nan() || max_pop == 0.0 {
        0.0
    } else {
        let f = max_pop.floor();
        if f >= 2000.0 {
            2000.0
        } else if f <= 0.0 {
            0.0
        } else {
            f
        }
    };

    cfg.pvp_aggression = if cfg.pvp_aggression.is_finite() {
        cfg.pvp_aggression.clamp(0.0, 1.0)
    } else {
        0.5
    };

    (cfg, defaults)
}

// ============================================================================
// 2. PopulationMetrics
// ============================================================================

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PopulationCounters {
    pub hot_ticks: f64,
    pub background_resolves: f64,
    pub party_resolves: f64,
    pub combat_actions: f64,
    pub skill_uses: f64,
    pub heals: f64,
    pub party_buff_casts: f64,
    pub party_recharges: f64,
    pub cold_pulls: f64,
    pub cold_pull_mobs: f64,
    pub cold_area_pull_hits: f64,
    pub cold_share_bound_resolves: f64,
    pub cold_share_cut_fights: f64,
    pub skipped_resolves: f64,
    pub activations: f64,
    pub activation_refusals: f64,
    pub late_in_view_activations: f64,
    pub late_in_view_walkers: f64,
    pub walker_road_step_backs: f64,
    pub spot_place_recoveries: f64,
    pub walker_start_town_placements: f64,
    pub town_departure_route_failures: f64,
    pub town_stuck_escapes: f64,
    pub cooldowns: f64,
    pub party_formations: f64,
    pub party_recruits: f64,
    pub party_dissolutions: f64,
    pub db_flushes: f64,
    pub party_formation_budget_stops: f64,
    pub slow_resolves: f64,
    pub background_deferrals: f64,
    pub party_formation_deferrals: f64,
    pub activation_floor_candidates: f64,
    pub activation_floor_accepted: f64,
    pub activation_floor_rejected: f64,
    pub activation_floor_geo_checks: f64,
    pub activation_floor_cache_hits: f64,
    pub activation_floor_budget_deferred: f64,
    pub cold_owner_committed: f64,
    pub cold_owner_rejected: f64,
    pub cold_owner_errors: f64,
    pub cold_owner_legacy_deferred: f64,
    pub cold_owner_db_busy: f64,
    pub cold_owner_handoffs: f64,
    pub missed_events_recovered: f64,
    pub cold_safety_state_repairs: f64,
    pub board_review_wakeups: f64,
    pub cold_safety_queue_repairs: f64,
    pub cold_safety_orphan_repairs: f64,
    pub party_safety_repairs: f64,
    pub legacy_ownership_conflicts: f64,
    pub state_retention_runs: f64,
    pub state_retention_rows: f64,
    pub state_retention_errors: f64,
    pub state_retention_overruns: f64,
}

impl PopulationCounters {
    pub fn delta_against(&self, last: &Self) -> Self {
        Self {
            hot_ticks: self.hot_ticks - last.hot_ticks,
            background_resolves: self.background_resolves - last.background_resolves,
            party_resolves: self.party_resolves - last.party_resolves,
            combat_actions: self.combat_actions - last.combat_actions,
            skill_uses: self.skill_uses - last.skill_uses,
            heals: self.heals - last.heals,
            party_buff_casts: self.party_buff_casts - last.party_buff_casts,
            party_recharges: self.party_recharges - last.party_recharges,
            cold_pulls: self.cold_pulls - last.cold_pulls,
            cold_pull_mobs: self.cold_pull_mobs - last.cold_pull_mobs,
            cold_area_pull_hits: self.cold_area_pull_hits - last.cold_area_pull_hits,
            cold_share_bound_resolves: self.cold_share_bound_resolves
                - last.cold_share_bound_resolves,
            cold_share_cut_fights: self.cold_share_cut_fights - last.cold_share_cut_fights,
            skipped_resolves: self.skipped_resolves - last.skipped_resolves,
            activations: self.activations - last.activations,
            activation_refusals: self.activation_refusals - last.activation_refusals,
            late_in_view_activations: self.late_in_view_activations - last.late_in_view_activations,
            late_in_view_walkers: self.late_in_view_walkers - last.late_in_view_walkers,
            walker_road_step_backs: self.walker_road_step_backs - last.walker_road_step_backs,
            spot_place_recoveries: self.spot_place_recoveries - last.spot_place_recoveries,
            walker_start_town_placements: self.walker_start_town_placements
                - last.walker_start_town_placements,
            town_departure_route_failures: self.town_departure_route_failures
                - last.town_departure_route_failures,
            town_stuck_escapes: self.town_stuck_escapes - last.town_stuck_escapes,
            cooldowns: self.cooldowns - last.cooldowns,
            party_formations: self.party_formations - last.party_formations,
            party_recruits: self.party_recruits - last.party_recruits,
            party_dissolutions: self.party_dissolutions - last.party_dissolutions,
            db_flushes: self.db_flushes - last.db_flushes,
            party_formation_budget_stops: self.party_formation_budget_stops
                - last.party_formation_budget_stops,
            slow_resolves: self.slow_resolves - last.slow_resolves,
            background_deferrals: self.background_deferrals - last.background_deferrals,
            party_formation_deferrals: self.party_formation_deferrals
                - last.party_formation_deferrals,
            activation_floor_candidates: self.activation_floor_candidates
                - last.activation_floor_candidates,
            activation_floor_accepted: self.activation_floor_accepted
                - last.activation_floor_accepted,
            activation_floor_rejected: self.activation_floor_rejected
                - last.activation_floor_rejected,
            activation_floor_geo_checks: self.activation_floor_geo_checks
                - last.activation_floor_geo_checks,
            activation_floor_cache_hits: self.activation_floor_cache_hits
                - last.activation_floor_cache_hits,
            activation_floor_budget_deferred: self.activation_floor_budget_deferred
                - last.activation_floor_budget_deferred,
            cold_owner_committed: self.cold_owner_committed - last.cold_owner_committed,
            cold_owner_rejected: self.cold_owner_rejected - last.cold_owner_rejected,
            cold_owner_errors: self.cold_owner_errors - last.cold_owner_errors,
            cold_owner_legacy_deferred: self.cold_owner_legacy_deferred
                - last.cold_owner_legacy_deferred,
            cold_owner_db_busy: self.cold_owner_db_busy - last.cold_owner_db_busy,
            cold_owner_handoffs: self.cold_owner_handoffs - last.cold_owner_handoffs,
            missed_events_recovered: self.missed_events_recovered - last.missed_events_recovered,
            cold_safety_state_repairs: self.cold_safety_state_repairs
                - last.cold_safety_state_repairs,
            board_review_wakeups: self.board_review_wakeups - last.board_review_wakeups,
            cold_safety_queue_repairs: self.cold_safety_queue_repairs
                - last.cold_safety_queue_repairs,
            cold_safety_orphan_repairs: self.cold_safety_orphan_repairs
                - last.cold_safety_orphan_repairs,
            party_safety_repairs: self.party_safety_repairs - last.party_safety_repairs,
            legacy_ownership_conflicts: self.legacy_ownership_conflicts
                - last.legacy_ownership_conflicts,
            state_retention_runs: self.state_retention_runs - last.state_retention_runs,
            state_retention_rows: self.state_retention_rows - last.state_retention_rows,
            state_retention_errors: self.state_retention_errors - last.state_retention_errors,
            state_retention_overruns: self.state_retention_overruns - last.state_retention_overruns,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DurationStats {
    pub count: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

pub fn compute_duration_stats(values: &[f64]) -> DurationStats {
    if values.is_empty() {
        return DurationStats {
            count: 0,
            avg_ms: 0.0,
            p95_ms: 0.0,
            max_ms: 0.0,
        };
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|&a, &b| f64_cmp_asc(a, b));
    let sum: f64 = sorted.iter().copied().sum();
    let len = sorted.len();
    let p95_idx = (((len as f64) * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(len - 1);
    DurationStats {
        count: len as u32,
        avg_ms: js_round(sum / (len as f64)),
        p95_ms: js_round(sorted[p95_idx]),
        max_ms: js_round(sorted[len - 1]),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColdSafetySource {
    pub epoch: String,
    pub state_repairs: f64,
    pub coverage_repairs: f64,
    pub orphan_repairs: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColdSafetyRecordOutcome {
    pub recovered: f64,
    pub delta_state: f64,
    pub delta_queue: f64,
    pub delta_orphan: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BeginColdSafetyEpochOutcome {
    pub ok: bool,
    pub source: Option<ColdSafetySource>,
}

#[inline]
fn is_safe_int(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v.abs() <= MAX_SAFE_INT_F64
}

#[inline]
fn is_nonneg_safe_int(v: f64) -> bool {
    v >= 0.0 && is_safe_int(v)
}

pub fn begin_cold_safety_epoch(
    current_epoch: Option<&str>,
    epoch: &str,
) -> BeginColdSafetyEpochOutcome {
    if epoch.is_empty() || epoch.encode_utf16().count() > 160 {
        return BeginColdSafetyEpochOutcome {
            ok: false,
            source: None,
        };
    }
    let source = if current_epoch != Some(epoch) {
        Some(ColdSafetySource {
            epoch: epoch.to_string(),
            state_repairs: 0.0,
            coverage_repairs: 0.0,
            orphan_repairs: 0.0,
        })
    } else {
        None
    };
    BeginColdSafetyEpochOutcome { ok: true, source }
}

pub fn clear_cold_safety_epoch(current_epoch: Option<&str>, epoch: &str) -> bool {
    current_epoch == Some(epoch)
}

#[allow(clippy::too_many_arguments)]
pub fn record_cold_safety_totals(
    source: &mut ColdSafetySource,
    epoch: &str,
    state_repairs: f64,
    coverage_repairs: f64,
    orphan_repairs: f64,
    cur_missed: f64,
    cur_state: f64,
    cur_queue: f64,
    cur_orphan: f64,
) -> ColdSafetyRecordOutcome {
    let zero = ColdSafetyRecordOutcome {
        recovered: 0.0,
        delta_state: 0.0,
        delta_queue: 0.0,
        delta_orphan: 0.0,
    };
    if source.epoch != epoch {
        return zero;
    }
    if !is_nonneg_safe_int(state_repairs)
        || !is_nonneg_safe_int(coverage_repairs)
        || !is_nonneg_safe_int(orphan_repairs)
    {
        return zero;
    }
    let d_state = crate::js_max(0.0, state_repairs - source.state_repairs);
    let d_queue = crate::js_max(0.0, coverage_repairs - source.coverage_repairs);
    let d_orphan = crate::js_max(0.0, orphan_repairs - source.orphan_repairs);
    let recovered = d_state + d_queue + d_orphan;

    if !is_safe_int(cur_missed + recovered)
        || !is_safe_int(cur_state + d_state)
        || !is_safe_int(cur_queue + d_queue)
        || !is_safe_int(cur_orphan + d_orphan)
    {
        return zero;
    }

    source.state_repairs += d_state;
    source.coverage_repairs += d_queue;
    source.orphan_repairs += d_orphan;
    ColdSafetyRecordOutcome {
        recovered,
        delta_state: d_state,
        delta_queue: d_queue,
        delta_orphan: d_orphan,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn ov_bool(key: &str, b: bool) -> ConfigOverrideEntry {
        ConfigOverrideEntry {
            key: key.to_string(),
            is_null_or_empty: false,
            bool_val: Some(b),
            num_val: None,
            str_val: None,
        }
    }

    fn ov_str(key: &str, s: &str) -> ConfigOverrideEntry {
        ConfigOverrideEntry {
            key: key.to_string(),
            is_null_or_empty: s.is_empty(),
            bool_val: None,
            num_val: s.parse::<f64>().ok(),
            str_val: Some(s.to_string()),
        }
    }

    fn ov_num(key: &str, n: f64) -> ConfigOverrideEntry {
        ConfigOverrideEntry {
            key: key.to_string(),
            is_null_or_empty: false,
            bool_val: None,
            num_val: Some(n),
            str_val: Some(n.to_string()),
        }
    }

    #[test]
    fn config_resolve_clamps_and_respects_file_fallback_on_empty_env() {
        let file = vec![
            ov_bool("enabled", false),
            ov_num("maxPlayingPopulation", 9999.7),
            ov_num("pvpAggression", 2.5),
            ov_str("speechLanguage", "ru"),
        ];
        let env = vec![ov_str("enabled", "")];
        let (cfg, defaults) = resolve_population_config(&file, &env);
        assert!(defaults.enabled);
        assert!(!cfg.enabled);
        assert_eq!(cfg.max_playing_population, 2000.0);
        assert_eq!(cfg.pvp_aggression, 1.0);
        assert_eq!(cfg.speech_language, "ru");

        let (neg_cfg, _) = resolve_population_config(&[ov_num("maxPlayingPopulation", -5.0)], &[]);
        assert_eq!(neg_cfg.max_playing_population, 0.0);
    }

    #[test]
    fn duration_stats_handles_empty_and_nan_safely() {
        let empty = compute_duration_stats(&[]);
        assert_eq!(empty.count, 0);
        assert_eq!(empty.avg_ms, 0.0);
        assert_eq!(empty.p95_ms, 0.0);
        assert_eq!(empty.max_ms, 0.0);

        let vals = [10.0, 20.0, 30.0, 40.0, 100.0];
        let st = compute_duration_stats(&vals);
        assert_eq!(st.count, 5);
        assert_eq!(st.avg_ms, 40.0);
        assert_eq!(st.p95_ms, 100.0);
        assert_eq!(st.max_ms, 100.0);

        // NaN sorts last without panicking
        let with_nan = [5.0, f64::NAN, 15.0];
        let st_nan = compute_duration_stats(&with_nan);
        assert_eq!(st_nan.count, 3);
    }

    #[test]
    fn safety_transitions_enforce_utf16_epoch_and_stateless_monotonic_deltas() {
        assert!(!begin_cold_safety_epoch(None, "").ok);

        // 100-char Cyrillic epoch: 200 UTF-8 bytes, 100 UTF-16 code units -> accepted
        let cyrillic_100 = "э".repeat(100);
        let cyr_begin = begin_cold_safety_epoch(None, &cyrillic_100);
        assert!(cyr_begin.ok);
        assert_eq!(cyr_begin.source.as_ref().unwrap().epoch, cyrillic_100);

        // 161-char Cyrillic epoch -> rejected
        let cyrillic_161 = "э".repeat(161);
        assert!(!begin_cold_safety_epoch(None, &cyrillic_161).ok);

        // Surrogate-pair emoji: 80 * 2 = 160 UTF-16 units accepted, 81 * 2 = 162 rejected
        assert!(begin_cold_safety_epoch(None, &"😀".repeat(80)).ok);
        assert!(!begin_cold_safety_epoch(None, &"😀".repeat(81)).ok);

        // Begin same epoch preserves existing custom source (returns source: None)
        let b1 = begin_cold_safety_epoch(None, "epoch-1");
        assert!(b1.ok);
        let mut source = b1.source.unwrap();
        let b_same = begin_cold_safety_epoch(Some(&source.epoch), "epoch-1");
        assert!(b_same.ok);
        assert!(b_same.source.is_none());

        let out1 = record_cold_safety_totals(&mut source, "epoch-1", 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(out1.recovered, 3.0);
        assert_eq!(out1.delta_state, 2.0);
        assert_eq!(out1.delta_queue, 1.0);
        assert_eq!(source.state_repairs, 2.0);
        assert_eq!(source.coverage_repairs, 1.0);

        // Wrong epoch rejected without mutating source
        let wrong = record_cold_safety_totals(&mut source, "epoch-2", 5.0, 5.0, 5.0, 3.0, 2.0, 1.0, 0.0);
        assert_eq!(wrong.recovered, 0.0);
        assert_eq!(source.state_repairs, 2.0);

        // Non-integer rejected
        let non_int = record_cold_safety_totals(&mut source, "epoch-1", 3.5, 1.0, 0.0, 3.0, 2.0, 1.0, 0.0);
        assert_eq!(non_int.recovered, 0.0);

        // NaN on custom source field rejected (not suppressed to 0.0)
        let mut bad_source = ColdSafetySource {
            epoch: "epoch-1".to_string(),
            state_repairs: f64::NAN,
            coverage_repairs: 0.0,
            orphan_repairs: 0.0,
        };
        let nan_out = record_cold_safety_totals(&mut bad_source, "epoch-1", 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(nan_out.recovered, 0.0);

        assert!(!clear_cold_safety_epoch(None, "epoch-1"));
        assert!(!clear_cold_safety_epoch(Some("epoch-2"), "epoch-1"));
        assert!(clear_cold_safety_epoch(Some("epoch-1"), "epoch-1"));
    }

}
