//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_population_core::pop_metrics_assembly`.

use l2_bot_population_core::pop_metrics_assembly::{
    self as core, ConfigOverrideEntry, DurationStats, MetricsSafetyStore, PopulationConfigData,
    PopulationCounters,
};
use napi_derive::napi;

// ============================================================================
// 1. PopulationConfig
// ============================================================================

#[napi(object)]
pub struct JsPopMaConfigEnvBinding {
    pub key: String,
    pub env_key: String,
}

#[napi(object)]
pub struct JsPopMaConfigOverrideEntry {
    pub key: String,
    pub is_null_or_empty: bool,
    pub bool_val: Option<bool>,
    pub num_val: Option<f64>,
    pub str_val: Option<String>,
}

#[napi(object)]
pub struct JsPopMaConfigData {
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

#[napi(object)]
pub struct JsPopMaConfigResolveResult {
    pub config: JsPopMaConfigData,
    pub defaults: JsPopMaConfigData,
}

fn map_config_data(c: PopulationConfigData) -> JsPopMaConfigData {
    JsPopMaConfigData {
        speech_language: c.speech_language,
        enabled: c.enabled,
        static_buyers_disabled: c.static_buyers_disabled,
        static_shots_disabled: c.static_shots_disabled,
        developer_diagnostics: c.developer_diagnostics,
        decision_trace: c.decision_trace,
        knowledge_errors_enabled: c.knowledge_errors_enabled,
        background_resolver_enabled: c.background_resolver_enabled,
        background_party_enabled: c.background_party_enabled,
        opportunistic_raids_enabled: c.opportunistic_raids_enabled,
        opportunistic_raid_interval_ms: c.opportunistic_raid_interval_ms,
        opportunistic_raid_member_cooldown_ms: c.opportunistic_raid_member_cooldown_ms,
        opportunistic_raid_max_parties: c.opportunistic_raid_max_parties,
        opportunistic_raid_alive_fraction: c.opportunistic_raid_alive_fraction,
        opportunistic_raid_max_fight_seconds: c.opportunistic_raid_max_fight_seconds,
        opportunistic_raid_shot_reserve: c.opportunistic_raid_shot_reserve,
        opportunistic_raid_expedition_ms: c.opportunistic_raid_expedition_ms,
        phase_policy_enabled: c.phase_policy_enabled,
        summary_interval_ms: c.summary_interval_ms,
        scheduler_interval_ms: c.scheduler_interval_ms,
        scheduler_slice_ms: c.scheduler_slice_ms,
        cold_owner_resolve_timeout_ms: c.cold_owner_resolve_timeout_ms,
        cold_worker_batch_size: c.cold_worker_batch_size,
        cold_worker_commit_batch_size: c.cold_worker_commit_batch_size,
        cold_worker_player_max_in_flight: c.cold_worker_player_max_in_flight,
        cold_worker_lag_max_in_flight: c.cold_worker_lag_max_in_flight,
        cold_worker_max_in_flight: c.cold_worker_max_in_flight,
        cold_worker_ordinary_flush_ms: c.cold_worker_ordinary_flush_ms,
        cold_worker_ordinary_hard_max_ms: c.cold_worker_ordinary_hard_max_ms,
        cold_worker_critical_flush_ms: c.cold_worker_critical_flush_ms,
        cold_worker_heartbeat_ms: c.cold_worker_heartbeat_ms,
        cold_worker_unhealthy_ms: c.cold_worker_unhealthy_ms,
        cold_worker_dead_ms: c.cold_worker_dead_ms,
        cold_worker_boot_ms: c.cold_worker_boot_ms,
        cold_worker_loop_interval_ms: c.cold_worker_loop_interval_ms,
        cold_worker_snapshot_refresh_ms: c.cold_worker_snapshot_refresh_ms,
        cold_worker_snapshot_page_size: c.cold_worker_snapshot_page_size,
        cold_worker_snapshot_player_page_size: c.cold_worker_snapshot_player_page_size,
        cold_worker_snapshot_max_deferral_ms: c.cold_worker_snapshot_max_deferral_ms,
        cold_worker_snapshot_lag_throttle_ms: c.cold_worker_snapshot_lag_throttle_ms,
        cold_worker_snapshot_lag_abort_ms: c.cold_worker_snapshot_lag_abort_ms,
        cold_worker_queue_max_entries: c.cold_worker_queue_max_entries,
        cold_worker_queue_max_bytes: c.cold_worker_queue_max_bytes,
        cold_worker_heap_mb: c.cold_worker_heap_mb,
        cold_worker_young_mb: c.cold_worker_young_mb,
        clan_worker_heap_mb: c.clan_worker_heap_mb,
        clan_worker_young_mb: c.clan_worker_young_mb,
        cold_worker_heap_snapshot: c.cold_worker_heap_snapshot,
        player_protection_grace_ms: c.player_protection_grace_ms,
        scheduler_lag_throttle_ms: c.scheduler_lag_throttle_ms,
        scheduler_lag_abort_ms: c.scheduler_lag_abort_ms,
        background_governor_enabled: c.background_governor_enabled,
        background_job_tick_ms: c.background_job_tick_ms,
        background_governor_window_ms: c.background_governor_window_ms,
        background_governor_idle_budget_ms: c.background_governor_idle_budget_ms,
        background_governor_player_budget_ms: c.background_governor_player_budget_ms,
        background_governor_idle_db_queue_max: c.background_governor_idle_db_queue_max,
        background_governor_player_db_queue_max: c.background_governor_player_db_queue_max,
        background_governor_lag_abort_ms: c.background_governor_lag_abort_ms,
        party_formation_idle_budget_ms: c.party_formation_idle_budget_ms,
        party_formation_player_budget_ms: c.party_formation_player_budget_ms,
        party_formation_slice_ms: c.party_formation_slice_ms,
        class_progression_migration_interval_ms: c.class_progression_migration_interval_ms,
        class_progression_migration_batch_size: c.class_progression_migration_batch_size,
        phase_policy_interval_ms: c.phase_policy_interval_ms,
        max_playing_population: c.max_playing_population,
        starter_bots_per_race: c.starter_bots_per_race,
        class_mix: c.class_mix,
        generated_cold_batch_size: c.generated_cold_batch_size,
        generated_cold_seed_delay_ms: c.generated_cold_seed_delay_ms,
        state_retention_enabled: c.state_retention_enabled,
        state_retention_start_delay_ms: c.state_retention_start_delay_ms,
        state_retention_interval_ms: c.state_retention_interval_ms,
        state_retention_pass_pause_ms: c.state_retention_pass_pause_ms,
        state_retention_idle_pause_ms: c.state_retention_idle_pause_ms,
        state_retention_batch_size: c.state_retention_batch_size,
        state_retention_budget_ms: c.state_retention_budget_ms,
        activity_journal_retention_ms: c.activity_journal_retention_ms,
        activity_journal_rows_per_pair: c.activity_journal_rows_per_pair,
        activity_journal_max_rows: c.activity_journal_max_rows,
        ai_audit_retention_ms: c.ai_audit_retention_ms,
        tool_outcome_max_rows: c.tool_outcome_max_rows,
        llm_turn_max_rows: c.llm_turn_max_rows,
        stale_llm_turn_ms: c.stale_llm_turn_ms,
        compacted_conversation_retention_ms: c.compacted_conversation_retention_ms,
        conversation_max_uncompacted_rows: c.conversation_max_uncompacted_rows,
        party_formation_batch_size: c.party_formation_batch_size,
        cold_competition_actions_enabled: c.cold_competition_actions_enabled,
        cold_competition_conflicts_enabled: c.cold_competition_conflicts_enabled,
        cold_competition_pvp_enabled: c.cold_competition_pvp_enabled,
        pvp_aggression: c.pvp_aggression,
        party_min_size: c.party_min_size,
        party_max_size: c.party_max_size,
        party_history_retention_ms: c.party_history_retention_ms,
        party_history_cleanup_batch_size: c.party_history_cleanup_batch_size,
        party_history_cleanup_interval_ms: c.party_history_cleanup_interval_ms,
        cooldown_grace_ms: c.cooldown_grace_ms,
        cooldown_batch_size: c.cooldown_batch_size,
        cooldown_radius: c.cooldown_radius,
        activation_radius: c.activation_radius,
        max_activations_per_scan: c.max_activations_per_scan,
        activation_placement_radius: c.activation_placement_radius,
        activation_min_player_distance: c.activation_min_player_distance,
        activation_placement_attempts: c.activation_placement_attempts,
        activation_floor_direct_z: c.activation_floor_direct_z,
        activation_floor_geo_checks_per_scan: c.activation_floor_geo_checks_per_scan,
        activation_floor_cache_ms: c.activation_floor_cache_ms,
        activation_floor_cache_limit: c.activation_floor_cache_limit,
        global_chat_enabled: c.global_chat_enabled,
        clan_chat_enabled: c.clan_chat_enabled,
        clan_chat_min_interval_ms: c.clan_chat_min_interval_ms,
        chat_reactions_enabled: c.chat_reactions_enabled,
        chat_reaction_chance: c.chat_reaction_chance,
        global_chat_chance: c.global_chat_chance,
        global_chat_important_chance: c.global_chat_important_chance,
        global_chat_min_interval_ms: c.global_chat_min_interval_ms,
        global_chat_topic_interval_ms: c.global_chat_topic_interval_ms,
        market_trade_chat_enabled: c.market_trade_chat_enabled,
        market_trade_chat_interval_ms: c.market_trade_chat_interval_ms,
        market_trade_chat_global_min_interval_ms: c.market_trade_chat_global_min_interval_ms,
        dev_log_player_chat: c.dev_log_player_chat,
        resolve_slow_ms: c.resolve_slow_ms,
        resolve_sample_limit: c.resolve_sample_limit,
        event_loop_sample_ms: c.event_loop_sample_ms,
        slow_event_loop_lag_ms: c.slow_event_loop_lag_ms,
    }
}

fn decode_override_entries(
    entries: Vec<JsPopMaConfigOverrideEntry>,
) -> Vec<ConfigOverrideEntry> {
    entries
        .into_iter()
        .map(|e| ConfigOverrideEntry {
            key: e.key,
            is_null_or_empty: e.is_null_or_empty,
            bool_val: e.bool_val,
            num_val: e.num_val,
            str_val: e.str_val,
        })
        .collect()
}

#[napi]
pub fn bot_pop_ma_config_env_keys() -> Vec<JsPopMaConfigEnvBinding> {
    core::CONFIG_ENV_BINDINGS
        .iter()
        .map(|&(key, env_key)| JsPopMaConfigEnvBinding {
            key: key.to_string(),
            env_key: env_key.to_string(),
        })
        .collect()
}

#[napi]
pub fn bot_pop_ma_config_resolve(
    file_entries: Vec<JsPopMaConfigOverrideEntry>,
    env_entries: Vec<JsPopMaConfigOverrideEntry>,
) -> JsPopMaConfigResolveResult {
    let f = decode_override_entries(file_entries);
    let e = decode_override_entries(env_entries);
    let (config, defaults) = core::resolve_population_config(&f, &e);
    JsPopMaConfigResolveResult {
        config: map_config_data(config),
        defaults: map_config_data(defaults),
    }
}

// ============================================================================
// 2. PopulationMetrics
// ============================================================================

#[napi(object)]
pub struct JsPopMaCountersInput {
    pub hot_ticks: Option<f64>,
    pub background_resolves: Option<f64>,
    pub party_resolves: Option<f64>,
    pub combat_actions: Option<f64>,
    pub skill_uses: Option<f64>,
    pub heals: Option<f64>,
    pub party_buff_casts: Option<f64>,
    pub party_recharges: Option<f64>,
    pub cold_pulls: Option<f64>,
    pub cold_pull_mobs: Option<f64>,
    pub cold_area_pull_hits: Option<f64>,
    pub cold_share_bound_resolves: Option<f64>,
    pub cold_share_cut_fights: Option<f64>,
    pub skipped_resolves: Option<f64>,
    pub activations: Option<f64>,
    pub activation_refusals: Option<f64>,
    pub late_in_view_activations: Option<f64>,
    pub late_in_view_walkers: Option<f64>,
    pub walker_road_step_backs: Option<f64>,
    pub spot_place_recoveries: Option<f64>,
    pub walker_start_town_placements: Option<f64>,
    pub town_departure_route_failures: Option<f64>,
    pub town_stuck_escapes: Option<f64>,
    pub cooldowns: Option<f64>,
    pub party_formations: Option<f64>,
    pub party_recruits: Option<f64>,
    pub party_dissolutions: Option<f64>,
    pub db_flushes: Option<f64>,
    pub party_formation_budget_stops: Option<f64>,
    pub slow_resolves: Option<f64>,
    pub background_deferrals: Option<f64>,
    pub party_formation_deferrals: Option<f64>,
    pub activation_floor_candidates: Option<f64>,
    pub activation_floor_accepted: Option<f64>,
    pub activation_floor_rejected: Option<f64>,
    pub activation_floor_geo_checks: Option<f64>,
    pub activation_floor_cache_hits: Option<f64>,
    pub activation_floor_budget_deferred: Option<f64>,
    pub cold_owner_committed: Option<f64>,
    pub cold_owner_rejected: Option<f64>,
    pub cold_owner_errors: Option<f64>,
    pub cold_owner_legacy_deferred: Option<f64>,
    pub cold_owner_db_busy: Option<f64>,
    pub cold_owner_handoffs: Option<f64>,
    pub missed_events_recovered: Option<f64>,
    pub cold_safety_state_repairs: Option<f64>,
    pub board_review_wakeups: Option<f64>,
    pub cold_safety_queue_repairs: Option<f64>,
    pub cold_safety_orphan_repairs: Option<f64>,
    pub party_safety_repairs: Option<f64>,
    pub legacy_ownership_conflicts: Option<f64>,
    pub state_retention_runs: Option<f64>,
    pub state_retention_rows: Option<f64>,
    pub state_retention_errors: Option<f64>,
    pub state_retention_overruns: Option<f64>,
}

#[napi(object)]
pub struct JsPopMaCounters {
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

fn decode_counters(c: JsPopMaCountersInput) -> PopulationCounters {
    PopulationCounters {
        hot_ticks: c.hot_ticks.unwrap_or(0.0),
        background_resolves: c.background_resolves.unwrap_or(0.0),
        party_resolves: c.party_resolves.unwrap_or(0.0),
        combat_actions: c.combat_actions.unwrap_or(0.0),
        skill_uses: c.skill_uses.unwrap_or(0.0),
        heals: c.heals.unwrap_or(0.0),
        party_buff_casts: c.party_buff_casts.unwrap_or(0.0),
        party_recharges: c.party_recharges.unwrap_or(0.0),
        cold_pulls: c.cold_pulls.unwrap_or(0.0),
        cold_pull_mobs: c.cold_pull_mobs.unwrap_or(0.0),
        cold_area_pull_hits: c.cold_area_pull_hits.unwrap_or(0.0),
        cold_share_bound_resolves: c.cold_share_bound_resolves.unwrap_or(0.0),
        cold_share_cut_fights: c.cold_share_cut_fights.unwrap_or(0.0),
        skipped_resolves: c.skipped_resolves.unwrap_or(0.0),
        activations: c.activations.unwrap_or(0.0),
        activation_refusals: c.activation_refusals.unwrap_or(0.0),
        late_in_view_activations: c.late_in_view_activations.unwrap_or(0.0),
        late_in_view_walkers: c.late_in_view_walkers.unwrap_or(0.0),
        walker_road_step_backs: c.walker_road_step_backs.unwrap_or(0.0),
        spot_place_recoveries: c.spot_place_recoveries.unwrap_or(0.0),
        walker_start_town_placements: c.walker_start_town_placements.unwrap_or(0.0),
        town_departure_route_failures: c.town_departure_route_failures.unwrap_or(0.0),
        town_stuck_escapes: c.town_stuck_escapes.unwrap_or(0.0),
        cooldowns: c.cooldowns.unwrap_or(0.0),
        party_formations: c.party_formations.unwrap_or(0.0),
        party_recruits: c.party_recruits.unwrap_or(0.0),
        party_dissolutions: c.party_dissolutions.unwrap_or(0.0),
        db_flushes: c.db_flushes.unwrap_or(0.0),
        party_formation_budget_stops: c.party_formation_budget_stops.unwrap_or(0.0),
        slow_resolves: c.slow_resolves.unwrap_or(0.0),
        background_deferrals: c.background_deferrals.unwrap_or(0.0),
        party_formation_deferrals: c.party_formation_deferrals.unwrap_or(0.0),
        activation_floor_candidates: c.activation_floor_candidates.unwrap_or(0.0),
        activation_floor_accepted: c.activation_floor_accepted.unwrap_or(0.0),
        activation_floor_rejected: c.activation_floor_rejected.unwrap_or(0.0),
        activation_floor_geo_checks: c.activation_floor_geo_checks.unwrap_or(0.0),
        activation_floor_cache_hits: c.activation_floor_cache_hits.unwrap_or(0.0),
        activation_floor_budget_deferred: c.activation_floor_budget_deferred.unwrap_or(0.0),
        cold_owner_committed: c.cold_owner_committed.unwrap_or(0.0),
        cold_owner_rejected: c.cold_owner_rejected.unwrap_or(0.0),
        cold_owner_errors: c.cold_owner_errors.unwrap_or(0.0),
        cold_owner_legacy_deferred: c.cold_owner_legacy_deferred.unwrap_or(0.0),
        cold_owner_db_busy: c.cold_owner_db_busy.unwrap_or(0.0),
        cold_owner_handoffs: c.cold_owner_handoffs.unwrap_or(0.0),
        missed_events_recovered: c.missed_events_recovered.unwrap_or(0.0),
        cold_safety_state_repairs: c.cold_safety_state_repairs.unwrap_or(0.0),
        board_review_wakeups: c.board_review_wakeups.unwrap_or(0.0),
        cold_safety_queue_repairs: c.cold_safety_queue_repairs.unwrap_or(0.0),
        cold_safety_orphan_repairs: c.cold_safety_orphan_repairs.unwrap_or(0.0),
        party_safety_repairs: c.party_safety_repairs.unwrap_or(0.0),
        legacy_ownership_conflicts: c.legacy_ownership_conflicts.unwrap_or(0.0),
        state_retention_runs: c.state_retention_runs.unwrap_or(0.0),
        state_retention_rows: c.state_retention_rows.unwrap_or(0.0),
        state_retention_errors: c.state_retention_errors.unwrap_or(0.0),
        state_retention_overruns: c.state_retention_overruns.unwrap_or(0.0),
    }
}

fn encode_counters(c: PopulationCounters) -> JsPopMaCounters {
    JsPopMaCounters {
        hot_ticks: c.hot_ticks,
        background_resolves: c.background_resolves,
        party_resolves: c.party_resolves,
        combat_actions: c.combat_actions,
        skill_uses: c.skill_uses,
        heals: c.heals,
        party_buff_casts: c.party_buff_casts,
        party_recharges: c.party_recharges,
        cold_pulls: c.cold_pulls,
        cold_pull_mobs: c.cold_pull_mobs,
        cold_area_pull_hits: c.cold_area_pull_hits,
        cold_share_bound_resolves: c.cold_share_bound_resolves,
        cold_share_cut_fights: c.cold_share_cut_fights,
        skipped_resolves: c.skipped_resolves,
        activations: c.activations,
        activation_refusals: c.activation_refusals,
        late_in_view_activations: c.late_in_view_activations,
        late_in_view_walkers: c.late_in_view_walkers,
        walker_road_step_backs: c.walker_road_step_backs,
        spot_place_recoveries: c.spot_place_recoveries,
        walker_start_town_placements: c.walker_start_town_placements,
        town_departure_route_failures: c.town_departure_route_failures,
        town_stuck_escapes: c.town_stuck_escapes,
        cooldowns: c.cooldowns,
        party_formations: c.party_formations,
        party_recruits: c.party_recruits,
        party_dissolutions: c.party_dissolutions,
        db_flushes: c.db_flushes,
        party_formation_budget_stops: c.party_formation_budget_stops,
        slow_resolves: c.slow_resolves,
        background_deferrals: c.background_deferrals,
        party_formation_deferrals: c.party_formation_deferrals,
        activation_floor_candidates: c.activation_floor_candidates,
        activation_floor_accepted: c.activation_floor_accepted,
        activation_floor_rejected: c.activation_floor_rejected,
        activation_floor_geo_checks: c.activation_floor_geo_checks,
        activation_floor_cache_hits: c.activation_floor_cache_hits,
        activation_floor_budget_deferred: c.activation_floor_budget_deferred,
        cold_owner_committed: c.cold_owner_committed,
        cold_owner_rejected: c.cold_owner_rejected,
        cold_owner_errors: c.cold_owner_errors,
        cold_owner_legacy_deferred: c.cold_owner_legacy_deferred,
        cold_owner_db_busy: c.cold_owner_db_busy,
        cold_owner_handoffs: c.cold_owner_handoffs,
        missed_events_recovered: c.missed_events_recovered,
        cold_safety_state_repairs: c.cold_safety_state_repairs,
        board_review_wakeups: c.board_review_wakeups,
        cold_safety_queue_repairs: c.cold_safety_queue_repairs,
        cold_safety_orphan_repairs: c.cold_safety_orphan_repairs,
        party_safety_repairs: c.party_safety_repairs,
        legacy_ownership_conflicts: c.legacy_ownership_conflicts,
        state_retention_runs: c.state_retention_runs,
        state_retention_rows: c.state_retention_rows,
        state_retention_errors: c.state_retention_errors,
        state_retention_overruns: c.state_retention_overruns,
    }
}

#[napi(object)]
pub struct JsPopMaDurationStats {
    pub count: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

fn encode_stats(s: DurationStats) -> JsPopMaDurationStats {
    JsPopMaDurationStats {
        count: s.count,
        avg_ms: s.avg_ms,
        p95_ms: s.p95_ms,
        max_ms: s.max_ms,
    }
}

#[napi(object)]
pub struct JsPopMaStageInput {
    pub stage: String,
    pub values: Vec<f64>,
}

#[napi(object)]
pub struct JsPopMaStageOut {
    pub stage: String,
    pub stats: JsPopMaDurationStats,
}

#[napi(object)]
pub struct JsPopMaSnapshotInput {
    pub counters: JsPopMaCountersInput,
    pub last_summary_counters: JsPopMaCountersInput,
    pub resolve_durations_ms: Vec<f64>,
    pub party_formation_durations_ms: Vec<f64>,
    pub actor_path_durations_ms: Vec<f64>,
    pub companion_path_durations_ms: Vec<f64>,
    pub activation_floor_durations_ms: Vec<f64>,
    pub activation_durations_ms: Vec<f64>,
    pub cooldown_durations_ms: Vec<f64>,
    pub cold_owner_commit_durations_ms: Vec<f64>,
    pub state_retention_durations_ms: Vec<f64>,
    pub party_formation_stages: Vec<JsPopMaStageInput>,
}

#[napi(object)]
pub struct JsPopMaSnapshotOut {
    pub delta: JsPopMaCounters,
    pub resolve: JsPopMaDurationStats,
    pub party_formation: JsPopMaDurationStats,
    pub actor_path: JsPopMaDurationStats,
    pub companion_path: JsPopMaDurationStats,
    pub activation_floor: JsPopMaDurationStats,
    pub activation: JsPopMaDurationStats,
    pub cooldown: JsPopMaDurationStats,
    pub cold_owner_commit: JsPopMaDurationStats,
    pub state_retention: JsPopMaDurationStats,
    pub party_formation_stages: Vec<JsPopMaStageOut>,
}

#[napi]
pub fn bot_pop_ma_empty_counters() -> JsPopMaCounters {
    encode_counters(PopulationCounters::default())
}

#[napi]
pub fn bot_pop_ma_metrics_snapshot(input: JsPopMaSnapshotInput) -> JsPopMaSnapshotOut {
    let cur = decode_counters(input.counters);
    let last = decode_counters(input.last_summary_counters);
    let stages = input
        .party_formation_stages
        .into_iter()
        .map(|s| JsPopMaStageOut {
            stage: s.stage,
            stats: encode_stats(core::compute_duration_stats(&s.values)),
        })
        .collect();
    JsPopMaSnapshotOut {
        delta: encode_counters(cur.delta_against(&last)),
        resolve: encode_stats(core::compute_duration_stats(&input.resolve_durations_ms)),
        party_formation: encode_stats(core::compute_duration_stats(
            &input.party_formation_durations_ms,
        )),
        actor_path: encode_stats(core::compute_duration_stats(&input.actor_path_durations_ms)),
        companion_path: encode_stats(core::compute_duration_stats(
            &input.companion_path_durations_ms,
        )),
        activation_floor: encode_stats(core::compute_duration_stats(
            &input.activation_floor_durations_ms,
        )),
        activation: encode_stats(core::compute_duration_stats(&input.activation_durations_ms)),
        cooldown: encode_stats(core::compute_duration_stats(&input.cooldown_durations_ms)),
        cold_owner_commit: encode_stats(core::compute_duration_stats(
            &input.cold_owner_commit_durations_ms,
        )),
        state_retention: encode_stats(core::compute_duration_stats(
            &input.state_retention_durations_ms,
        )),
        party_formation_stages: stages,
    }
}

#[napi(object)]
pub struct JsPopMaColdSafetySource {
    pub epoch: String,
    pub state_repairs: f64,
    pub coverage_repairs: f64,
    pub orphan_repairs: f64,
}

#[napi(object)]
pub struct JsPopMaColdSafetyOutcome {
    pub recovered: f64,
    pub delta_state: f64,
    pub delta_queue: f64,
    pub delta_orphan: f64,
    pub source: Option<JsPopMaColdSafetySource>,
}

#[napi]
pub struct BotPopMaMetricsStore {
    inner: MetricsSafetyStore,
}

impl Default for BotPopMaMetricsStore {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl BotPopMaMetricsStore {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: MetricsSafetyStore::new(),
        }
    }

    #[napi]
    pub fn cold_safety_source(&self) -> Option<JsPopMaColdSafetySource> {
        self.inner
            .cold_safety_source()
            .map(|s| JsPopMaColdSafetySource {
                epoch: s.epoch.clone(),
                state_repairs: s.state_repairs,
                coverage_repairs: s.coverage_repairs,
                orphan_repairs: s.orphan_repairs,
            })
    }

    #[napi]
    pub fn begin_cold_safety_epoch(&mut self, epoch: String) -> bool {
        self.inner.begin_cold_safety_epoch(&epoch)
    }

    #[napi]
    pub fn clear_cold_safety_epoch(&mut self, epoch: String) -> bool {
        self.inner.clear_cold_safety_epoch(&epoch)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn record_cold_safety_totals(
        &mut self,
        epoch: String,
        state_repairs: f64,
        coverage_repairs: f64,
        orphan_repairs: f64,
        cur_missed: f64,
        cur_state: f64,
        cur_queue: f64,
        cur_orphan: f64,
    ) -> JsPopMaColdSafetyOutcome {
        let out = self.inner.record_cold_safety_totals(
            &epoch,
            state_repairs,
            coverage_repairs,
            orphan_repairs,
            cur_missed,
            cur_state,
            cur_queue,
            cur_orphan,
        );
        JsPopMaColdSafetyOutcome {
            recovered: out.recovered,
            delta_state: out.delta_state,
            delta_queue: out.delta_queue,
            delta_orphan: out.delta_orphan,
            source: self.cold_safety_source(),
        }
    }
}

