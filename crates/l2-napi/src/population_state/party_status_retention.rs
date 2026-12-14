//! Thin `worker_threads`-safe Node-API bindings for
//! `l2_population_state_core::party_status_retention`.

use l2_population_state_core::party_status_retention::{
    self, DbOpStatEntry, DecisionTextInput, DoorEntry, FarmSpotSample, GoalTextInput,
    GovernorJobEntry, KvNum, LinkEntry, LodSubsystemEntry, NearTextInput, NpcHateInput,
    OverBudgetOpEntry, PacketRefusedInput, PartyIndexState, PartyTraceSnapshot, PathPoolInput,
    PreparePartyInput, QueueHeadInput, RetentionDbResult, RetentionOptionsInput,
    RetentionPlanner, RetentionStepResult, SituationsSideInput, SoloWindowInput,
    SummaryBuildInput, WorkerBusyInput, WorkerCachesInput,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ===========================================================================
// 1. BackgroundPartyState N-API Types & Bindings
// ===========================================================================

#[napi(object)]
pub struct PopStPsrMembership {
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
}

#[napi]
pub fn pop_st_psr_normalize_membership(
    leader_id: f64,
    member_ids: Vec<f64>,
) -> PopStPsrMembership {
    let res = party_status_retention::normalize_membership(leader_id, &member_ids);
    PopStPsrMembership {
        leader_id: res.leader_id,
        member_ids: res.member_ids,
    }
}

#[napi(object)]
pub struct PopStPsrPreparePartyInput {
    pub party_id: String,
    pub status: Option<String>,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub party_min_size: f64,
    pub started_at: f64,
    pub next_resolve_at: f64,
    pub cohesion: Option<f64>,
    pub risk: Option<f64>,
    pub now_ms: f64,
    pub current_goal_ver: f64,
    pub next_goal_ver: f64,
}

#[napi(object)]
pub struct PopStPsrPreparedParty {
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub status: String,
    pub started_at: f64,
    pub next_resolve_at: Option<f64>,
    pub row_cohesion: f64,
    pub snapshot_cohesion: f64,
    pub row_risk: f64,
    pub snapshot_risk: f64,
    pub updated_at: f64,
    pub merge_current_goal: bool,
}

#[napi]
pub fn pop_st_psr_prepare_party_commit(
    input: PopStPsrPreparePartyInput,
) -> Option<PopStPsrPreparedParty> {
    let core_in = PreparePartyInput {
        party_id: input.party_id,
        status: input.status.unwrap_or_default(),
        leader_id: input.leader_id,
        member_ids: input.member_ids,
        party_min_size: input.party_min_size,
        started_at: input.started_at,
        next_resolve_at: input.next_resolve_at,
        cohesion: input.cohesion,
        risk: input.risk,
        now_ms: input.now_ms,
        current_goal_ver: input.current_goal_ver,
        next_goal_ver: input.next_goal_ver,
    };
    party_status_retention::prepare_party_commit(&core_in).map(|out| PopStPsrPreparedParty {
        leader_id: out.leader_id,
        member_ids: out.member_ids,
        status: out.status,
        started_at: out.started_at,
        next_resolve_at: out.next_resolve_at,
        row_cohesion: out.row_cohesion,
        snapshot_cohesion: out.snapshot_cohesion,
        row_risk: out.row_risk,
        snapshot_risk: out.snapshot_risk,
        updated_at: out.updated_at,
        merge_current_goal: out.merge_current_goal,
    })
}

#[napi(object)]
pub struct PopStPsrPartyTraceSnapshot {
    pub party_id: String,
    pub status: String,
    pub revision: f64,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub spot_id: Option<String>,
    pub objective_reason: Option<String>,
    pub party_break_reason: Option<String>,
    pub raid_encounter_status: Option<String>,
    pub raid_boss_npc_id: f64,
}

#[napi(object)]
pub struct PopStPsrTraceEvent {
    pub kind: String,
    pub bot: f64,
    pub party: String,
    pub phase: String,
    pub members: Option<u32>,
    pub reason: Option<String>,
    pub spot: Option<String>,
    pub outcome: Option<String>,
    pub npc_id: Option<f64>,
}

fn to_core_trace_snap(s: PopStPsrPartyTraceSnapshot) -> PartyTraceSnapshot {
    PartyTraceSnapshot {
        party_id: s.party_id,
        status: s.status,
        revision: s.revision,
        leader_id: s.leader_id,
        member_ids: s.member_ids,
        spot_id: s.spot_id,
        objective_reason: s.objective_reason,
        party_break_reason: s.party_break_reason,
        raid_encounter_status: s.raid_encounter_status,
        raid_boss_npc_id: s.raid_boss_npc_id,
    }
}

#[napi]
pub fn pop_st_psr_party_trace_events(
    current: Option<PopStPsrPartyTraceSnapshot>,
    next: PopStPsrPartyTraceSnapshot,
) -> Vec<PopStPsrTraceEvent> {
    let cur_core = current.map(to_core_trace_snap);
    let next_core = to_core_trace_snap(next);
    party_status_retention::compute_party_trace_events(cur_core.as_ref(), &next_core)
        .into_iter()
        .map(|ev| PopStPsrTraceEvent {
            kind: ev.kind,
            bot: ev.bot,
            party: ev.party,
            phase: ev.phase,
            members: ev.members,
            reason: ev.reason,
            spot: ev.spot,
            outcome: ev.outcome,
            npc_id: ev.npc_id,
        })
        .collect()
}

#[napi(object)]
pub struct PopStPsrAcceptOutcome {
    pub unchanged: bool,
    pub raid_boss_changed: bool,
    pub boss_key: f64,
    pub live_status: bool,
}

#[napi]
pub struct PopStPsrPartyIndex {
    inner: PartyIndexState,
}

impl Default for PopStPsrPartyIndex {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl PopStPsrPartyIndex {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: PartyIndexState::new(),
        }
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn accept(
        &mut self,
        party_id: String,
        status: String,
        leader_id: f64,
        clan_id: f64,
        goal_key: String,
        raid_boss_key: f64,
        stamp: u32,
        has_current: bool,
    ) -> PopStPsrAcceptOutcome {
        let out = self.inner.accept(
            party_id,
            &status,
            leader_id,
            clan_id,
            goal_key,
            raid_boss_key,
            stamp,
            has_current,
        );
        PopStPsrAcceptOutcome {
            unchanged: out.unchanged,
            raid_boss_changed: out.raid_boss_changed,
            boss_key: out.boss_key,
            live_status: out.live_status,
        }
    }

    #[napi]
    pub fn update_stamp(&mut self, party_id: String, stamp: u32) {
        self.inner.update_stamp(party_id, stamp);
    }

    #[napi]
    pub fn active_by_leaders(&self, leader_ids: Float64Array) -> Vec<String> {
        self.inner.active_by_leaders(leader_ids.as_ref())
    }

    #[napi]
    pub fn active_by_objective_clan(&self, clan_id: f64) -> Vec<String> {
        self.inner.active_by_objective_clan(clan_id)
    }

    #[napi]
    pub fn active_by_goal_key(&self, goal_key: String) -> Vec<String> {
        self.inner.active_by_goal_key(&goal_key)
    }

    #[napi]
    pub fn active_by_ids(&self, party_ids: Vec<String>) -> Vec<String> {
        self.inner.active_by_ids(&party_ids)
    }

    #[napi]
    pub fn raid_competitors(
        &self,
        boss_key: f64,
        status: String,
        except_party_id: Option<String>,
    ) -> Vec<String> {
        self.inner
            .raid_competitors(boss_key, &status, except_party_id.as_deref())
    }

    #[napi]
    pub fn raid_boss_keys(&self) -> Vec<f64> {
        self.inner.raid_boss_keys()
    }

    #[napi]
    pub fn record_skipped_write(&mut self, reason: String, now_ms: f64) -> Option<String> {
        self.inner.record_skipped_write(reason, now_ms)
    }
}

// ===========================================================================
// 2. PersistentStateRetention N-API Types & Bindings
// ===========================================================================

#[napi(object)]
pub struct PopStPsrRetentionDefaults {
    pub batch_size: f64,
    pub activity_retention_ms: f64,
    pub activity_rows_per_pair: f64,
    pub activity_max_rows: f64,
    pub audit_retention_ms: f64,
    pub tool_outcome_max_rows: f64,
    pub llm_turn_max_rows: f64,
    pub stale_llm_turn_ms: f64,
    pub compacted_conversation_retention_ms: f64,
    pub conversation_max_uncompacted_rows: f64,
}

#[napi(object)]
pub struct PopStPsrRetentionConstants {
    pub day_ms: f64,
    pub walk_rows: u32,
    pub group_window_rows: u32,
    pub defaults: PopStPsrRetentionDefaults,
}

#[napi]
pub fn pop_st_psr_retention_constants() -> PopStPsrRetentionConstants {
    PopStPsrRetentionConstants {
        day_ms: party_status_retention::DAY_MS,
        walk_rows: party_status_retention::WALK_ROWS,
        group_window_rows: party_status_retention::GROUP_WINDOW_ROWS,
        defaults: PopStPsrRetentionDefaults {
            batch_size: party_status_retention::DEFAULT_BATCH_SIZE,
            activity_retention_ms: party_status_retention::DEFAULT_ACTIVITY_RETENTION_MS,
            activity_rows_per_pair: party_status_retention::DEFAULT_ACTIVITY_ROWS_PER_PAIR,
            activity_max_rows: party_status_retention::DEFAULT_ACTIVITY_MAX_ROWS,
            audit_retention_ms: party_status_retention::DEFAULT_AUDIT_RETENTION_MS,
            tool_outcome_max_rows: party_status_retention::DEFAULT_TOOL_OUTCOME_MAX_ROWS,
            llm_turn_max_rows: party_status_retention::DEFAULT_LLM_TURN_MAX_ROWS,
            stale_llm_turn_ms: party_status_retention::DEFAULT_STALE_LLM_TURN_MS,
            compacted_conversation_retention_ms:
                party_status_retention::DEFAULT_COMPACTED_CONVERSATION_RETENTION_MS,
            conversation_max_uncompacted_rows:
                party_status_retention::DEFAULT_CONVERSATION_MAX_UNCOMPACTED_ROWS,
        },
    }
}

#[napi(object)]
pub struct PopStPsrRetentionOptionsInput {
    pub default_now: f64,
    pub timestamp: Option<f64>,
    pub batch_size: Option<f64>,
    pub activity_retention_ms: Option<f64>,
    pub activity_rows_per_pair: Option<f64>,
    pub activity_max_rows: Option<f64>,
    pub audit_retention_ms: Option<f64>,
    pub tool_outcome_max_rows: Option<f64>,
    pub llm_turn_max_rows: Option<f64>,
    pub stale_llm_turn_ms: Option<f64>,
    pub compacted_conversation_retention_ms: Option<f64>,
    pub conversation_max_uncompacted_rows: Option<f64>,
}

#[napi(object)]
pub struct PopStPsrRetentionDbResult {
    pub affected_rows: Option<f64>,
    pub seen: Option<f64>,
    pub low_key: Option<f64>,
    pub high_key: Option<f64>,
    pub last_sub: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub low_id: Option<f64>,
    pub hits: Option<f64>,
}

#[napi(object)]
pub struct PopStPsrRetentionStep {
    pub kind: String,
    pub token: Option<u32>,
    pub policy: String,
    pub sql: Option<String>,
    pub params: Option<Vec<f64>>,
    pub read: Option<bool>,
    pub tag: Option<String>,
    pub rows_removed: Option<f64>,
    pub more: Option<bool>,
}

#[napi(object)]
pub struct PopStPsrBatchOutcome {
    pub policy: String,
    pub rows_removed: f64,
    pub cycle_complete: bool,
    pub next_policy: String,
}

fn to_core_retention_options(
    input: Option<PopStPsrRetentionOptionsInput>,
) -> party_status_retention::RetentionOptions {
    let default_now = input.as_ref().map(|i| i.default_now).unwrap_or(0.0);
    let mapped = input.map(|i| RetentionOptionsInput {
        timestamp: i.timestamp.unwrap_or(f64::NAN),
        batch_size: i.batch_size.unwrap_or(f64::NAN),
        activity_retention_ms: i.activity_retention_ms.unwrap_or(f64::NAN),
        activity_rows_per_pair: i.activity_rows_per_pair.unwrap_or(f64::NAN),
        activity_max_rows: i.activity_max_rows.unwrap_or(f64::NAN),
        audit_retention_ms: i.audit_retention_ms.unwrap_or(f64::NAN),
        tool_outcome_max_rows: i.tool_outcome_max_rows.unwrap_or(f64::NAN),
        llm_turn_max_rows: i.llm_turn_max_rows.unwrap_or(f64::NAN),
        stale_llm_turn_ms: i.stale_llm_turn_ms.unwrap_or(f64::NAN),
        compacted_conversation_retention_ms: i
            .compacted_conversation_retention_ms
            .unwrap_or(f64::NAN),
        conversation_max_uncompacted_rows: i
            .conversation_max_uncompacted_rows
            .unwrap_or(f64::NAN),
    });
    party_status_retention::normalize_retention_options(mapped.as_ref(), default_now)
}

fn map_step_result(res: RetentionStepResult) -> PopStPsrRetentionStep {
    match res {
        RetentionStepResult::Query {
            token,
            policy,
            sql,
            params,
            read,
            tag,
        } => PopStPsrRetentionStep {
            kind: "query".to_string(),
            token: Some(token),
            policy,
            sql: Some(sql),
            params: Some(params),
            read: Some(read),
            tag: Some(tag),
            rows_removed: None,
            more: None,
        },
        RetentionStepResult::Done {
            policy,
            rows_removed,
            more,
        } => PopStPsrRetentionStep {
            kind: "done".to_string(),
            token: None,
            policy,
            sql: None,
            params: None,
            read: None,
            tag: None,
            rows_removed: Some(rows_removed),
            more: Some(more),
        },
    }
}

#[napi]
pub struct PopStPsrRetentionPlanner {
    inner: RetentionPlanner,
}

#[napi]
impl PopStPsrRetentionPlanner {
    #[napi(constructor)]
    pub fn new(combat_event_types: Vec<String>) -> Self {
        Self {
            inner: RetentionPlanner::new(&combat_event_types),
        }
    }

    #[napi]
    pub fn policy_names(&self) -> Vec<String> {
        self.inner.policy_names()
    }

    #[napi]
    pub fn policy_index(&self) -> u32 {
        self.inner.policy_index() as u32
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }

    #[napi]
    pub fn begin_policy(
        &mut self,
        name: String,
        input: Option<PopStPsrRetentionOptionsInput>,
    ) -> Result<PopStPsrRetentionStep> {
        let opts = to_core_retention_options(input);
        self.inner
            .begin_policy(&name, opts)
            .map(map_step_result)
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn begin_next_batch(
        &mut self,
        input: Option<PopStPsrRetentionOptionsInput>,
    ) -> PopStPsrRetentionStep {
        let opts = to_core_retention_options(input);
        map_step_result(self.inner.begin_next_batch(opts))
    }

    #[napi]
    pub fn advance(
        &mut self,
        token: u32,
        probe: PopStPsrRetentionDbResult,
    ) -> Result<PopStPsrRetentionStep> {
        let core_res = RetentionDbResult {
            affected_rows: probe.affected_rows.unwrap_or(0.0),
            seen: probe.seen.unwrap_or(0.0),
            low_key: probe.low_key.unwrap_or(0.0),
            high_key: probe.high_key.unwrap_or(0.0),
            last_sub: probe.last_sub,
            low: probe.low.unwrap_or(0.0),
            high: probe.high.unwrap_or(0.0),
            low_id: probe.low_id.unwrap_or(0.0),
            hits: probe.hits.unwrap_or(0.0),
        };
        self.inner
            .advance(token, core_res)
            .map(map_step_result)
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn finish_next_batch(&mut self, rows_removed: f64, more: bool) -> PopStPsrBatchOutcome {
        let out = self.inner.finish_next_batch(rows_removed, more);
        PopStPsrBatchOutcome {
            policy: out.policy,
            rows_removed: out.rows_removed,
            cycle_complete: out.cycle_complete,
            next_policy: out.next_policy,
        }
    }
}

// ===========================================================================
// 3. PopulationStatus N-API Types & Bindings
// ===========================================================================

#[napi(object)]
pub struct PopStPsrKv {
    pub key: String,
    pub val: f64,
}

#[napi(object)]
pub struct PopStPsrDoorEntry {
    pub caller: String,
    pub row: Vec<f64>,
}

#[napi(object)]
pub struct PopStPsrLinkEntry {
    pub link: String,
    pub rebuilt: f64,
    pub kept: f64,
    pub mask_only: Option<f64>,
    pub key_only: Option<f64>,
    pub unjudged: f64,
}

#[napi(object)]
pub struct PopStPsrSoloWindowInput {
    pub hunt_ms: f64,
    pub steps: f64,
    pub rounds: f64,
    pub ended: Vec<PopStPsrKv>,
}

#[napi(object)]
pub struct PopStPsrSituationsSideInput {
    pub raised: Vec<PopStPsrKv>,
    pub woke: Vec<PopStPsrKv>,
    pub decided: Vec<PopStPsrDoorEntry>,
    pub unwoken: Vec<PopStPsrKv>,
    pub overflow: f64,
    pub search_present: bool,
    pub search_count: f64,
    pub search_ms: f64,
}

#[napi(object)]
pub struct PopStPsrDecisionTextInput {
    pub has_links: bool,
    pub links: Vec<PopStPsrLinkEntry>,
    pub node_cap_builds: Option<f64>,
    pub asks_past_depth: f64,
    pub source_shot_flips: f64,
    pub quiet_gear_builds: f64,
    pub has_doors: bool,
    pub build_doors: Vec<PopStPsrDoorEntry>,
    pub rejections: Vec<PopStPsrKv>,
    pub has_worker_situations: bool,
    pub worker_situations: PopStPsrSituationsSideInput,
    pub main_situations: PopStPsrSituationsSideInput,
    pub solo_window: Option<PopStPsrSoloWindowInput>,
}

#[napi(object)]
pub struct PopStPsrWorkerBusyInput {
    pub active_ms: f64,
    pub idle_ms: f64,
    pub max_elu: f64,
    pub lag_ms: f64,
    pub has_due: bool,
    pub due_p50_ms: f64,
    pub due_p99_ms: f64,
    pub due_max_ms: f64,
    pub due_max_bot_id: f64,
}

#[napi(object)]
pub struct PopStPsrPathPoolInput {
    pub started: bool,
    pub workers: f64,
    pub size: f64,
    pub crashes: f64,
    pub respawns: f64,
}

#[napi(object)]
pub struct PopStPsrPacketRefusedInput {
    pub inbound: f64,
    pub outbound: f64,
    pub unterminated: f64,
}

#[napi(object)]
pub struct PopStPsrNpcHateInput {
    pub out_of_reach: f64,
    pub no_path: f64,
    pub idle_with_hate: f64,
    pub attack_timeout: f64,
    pub unseen: f64,
    pub blocked: f64,
    pub kept_swings: f64,
    pub lost_view: f64,
    pub spoil_no_list: f64,
}

#[napi(object)]
pub struct PopStPsrNearTextInput {
    pub near_facts: Vec<PopStPsrKv>,
    pub accepted: f64,
    pub refused: f64,
    pub dropped: f64,
    pub lines_stale: f64,
    pub near_overflow: f64,
}

#[napi(object)]
pub struct PopStPsrGoalTextInput {
    pub queue_overdue: f64,
    pub queue_due: f64,
    pub queue_oldest_age_ms: f64,
    pub checkpoints_refused: f64,
    pub steps_refused: f64,
    pub fault_backoff: f64,
    pub fault_quarantined: f64,
    pub worker_faults: f64,
    pub swallowed_counts: Vec<f64>,
    pub command_db_errors: f64,
    pub path_pool: PopStPsrPathPoolInput,
    pub packet_refused: PopStPsrPacketRefusedInput,
    pub clan_restarts: f64,
    pub worker_busy: PopStPsrWorkerBusyInput,
    pub main_elu_utilization: f64,
    pub worker_heap_after_gc: f64,
    pub worker_heap_after_gc_max10: f64,
    pub step_lead_ms: f64,
    pub pvp_live: f64,
    pub pvp_steps: f64,
    pub pvp_ms: f64,
    pub pvp_left: f64,
    pub geo_loaded_bytes: f64,
    pub geo_loaded_regions: f64,
    pub geo_attached_bytes: f64,
    pub worker_geo_attached_bytes: f64,
    pub geo_raw_regions: f64,
    pub geo_index_only_regions: f64,
    pub geo_height_file_reads: f64,
    pub worker_geo_height_file_reads: f64,
    pub npc_hate: PopStPsrNpcHateInput,
    pub decision: PopStPsrDecisionTextInput,
}

#[napi(object)]
pub struct PopStPsrFarmSpotSample {
    pub spot_id: String,
    pub present: f64,
    pub capacity: f64,
}

#[napi(object)]
pub struct PopStPsrOverBudgetOpEntry {
    pub operation: String,
    pub count: f64,
    pub max_ms: f64,
}

#[napi(object)]
pub struct PopStPsrDbOpStatEntry {
    pub operation: String,
    pub failures: f64,
    pub refusals: f64,
}

#[napi(object)]
pub struct PopStPsrGovernorJobEntry {
    pub job: String,
    pub admitted: f64,
    pub deferred: f64,
    pub completed: f64,
    pub overruns: f64,
    pub granted_ms: f64,
    pub actual_ms: f64,
}

#[napi(object)]
pub struct PopStPsrLodSubsystemEntry {
    pub name: String,
    pub count: f64,
    pub p95_ms: f64,
    pub items: f64,
}

#[napi(object)]
pub struct PopStPsrQueueHeadInput {
    pub present: bool,
    pub kind: String,
    pub current: bool,
    pub overdue: bool,
    pub age_ms: f64,
}

#[napi(object)]
pub struct PopStPsrWorkerCachesInput {
    pub present: bool,
    pub memo: f64,
    pub best: f64,
    pub income: f64,
    pub bases: f64,
    pub cells: f64,
    pub memo_hits: f64,
    pub memo_misses: f64,
    pub memo_evictions: f64,
    pub income_evictions: f64,
    pub base_evictions: f64,
    pub resets: f64,
    pub best_hits: f64,
    pub best_misses: f64,
    pub income_hits: f64,
    pub income_misses: f64,
    pub kit_profiles: f64,
}

#[napi(object)]
pub struct PopStPsrSummaryInput {
    pub hot: f64,
    pub warm: f64,
    pub cold: f64,
    pub parties: f64,
    pub persisted: f64,
    pub merchants: f64,
    pub cold_due_overdue: f64,
    pub cold_due_all: f64,
    pub cold_due_high_level: f64,
    pub cold_due_replans: f64,
    pub cold_due_oldest_age_ms: f64,
    pub party_req_total: f64,
    pub party_req_required: f64,
    pub party_req_preferred: f64,
    pub party_req_blocked: f64,
    pub party_req_max_age_ms: f64,
    pub party_required_reasons: Vec<PopStPsrKv>,
    pub listings_opened: f64,
    pub speculative_listings: f64,
    pub buy_stores_opened: f64,
    pub purchases: f64,
    pub items_sold: f64,
    pub adena_traded: f64,
    pub dynamic_buyer_sales: f64,
    pub dynamic_buyer_items: f64,
    pub dynamic_buyer_adena: f64,
    pub static_buyer_sales: f64,
    pub static_buyer_items: f64,
    pub static_buyer_adena: f64,
    pub market_no_offer: f64,
    pub market_funding_short: f64,
    pub market_sold_out: f64,
    pub market_expired: f64,
    pub market_demand_closed: f64,
    pub market_demand_pruned_items: f64,
    pub hot_ticks: f64,
    pub background_resolves: f64,
    pub party_resolves: f64,
    pub combat_actions: f64,
    pub skill_uses: f64,
    pub heals: f64,
    pub skipped_resolves: f64,
    pub skip_reasons: Vec<PopStPsrKv>,
    pub activations: f64,
    pub activation_refusals: f64,
    pub late_in_view_activations: f64,
    pub late_in_view_walkers: f64,
    pub refusal_reasons: Vec<PopStPsrKv>,
    pub cooldowns: f64,
    pub party_formations: f64,
    pub party_recruits: f64,
    pub party_dissolutions: f64,
    pub party_form_p95_ms: f64,
    pub assembly_events: f64,
    pub assembly_attempts: f64,
    pub assembly_meeting_cut: f64,
    pub party_form_budget_stops: f64,
    pub party_form_deferrals: f64,
    pub party_form_stages: Vec<PopStPsrKv>,
    pub db_flushes: f64,
    pub resolve_avg_ms: f64,
    pub resolve_p95_ms: f64,
    pub scheduler_mode: String,
    pub player_mode: String,
    pub real_players: f64,
    pub connecting_players: f64,
    pub companions: f64,
    pub scheduler_lag_ms: f64,
    pub background_deferrals: f64,
    pub slow_resolves: f64,
    pub actor_path_count: f64,
    pub actor_path_p95_ms: f64,
    pub actor_path_max_ms: f64,
    pub companion_path_count: f64,
    pub companion_path_p95_ms: f64,
    pub companion_path_max_ms: f64,
    pub path_workers: PopStPsrPathPoolInput,
    pub path_busy: f64,
    pub path_queue: f64,
    pub path_max_queue: f64,
    pub path_completed: f64,
    pub path_errors: f64,
    pub path_rejected: f64,
    pub path_stale: f64,
    pub path_companion_busy: f64,
    pub path_companion_queue: f64,
    pub packet_refused: PopStPsrPacketRefusedInput,
    pub swallowed_counts: Vec<f64>,
    pub raid_engagements: f64,
    pub raid_minions_alerted: f64,
    pub raid_refills: f64,
    pub raid_group_visits: f64,
    pub raid_removal_feeds: f64,
    pub raid_bosses: f64,
    pub raid_minions: f64,
    pub raid_rebuilds: f64,
    pub raid_objects_scanned: f64,
    pub npc_decay_scheduled: f64,
    pub npc_decay_expired: f64,
    pub npc_decay_retries: f64,
    pub npc_decay_discarded: f64,
    pub npc_hate: PopStPsrNpcHateInput,
    pub heap_used_bytes: f64,
    pub lag_ms: f64,
    pub sustained_lag_ms: f64,
    pub max_lag_ms: f64,
    pub money_packet_missing_total: f64,
    pub last_money_packet_missing: f64,
    pub cold_buff_offers: f64,
    pub cold_buff_sold: f64,
    pub cold_buff_dropped: f64,
    pub improvement_deferred: f64,
    pub improvement_retired: f64,
    pub plan_deferred: f64,
    pub floor_candidates: f64,
    pub floor_accepted: f64,
    pub floor_rejected: f64,
    pub floor_geo_checks: f64,
    pub floor_cache_hits: f64,
    pub floor_budget_deferred: f64,
    pub floor_p95_ms: f64,
    pub floor_reasons: Vec<PopStPsrKv>,
    pub lod_full: f64,
    pub lod_visible: f64,
    pub lod_preload: f64,
    pub lod_full_ticks: f64,
    pub lod_visible_ticks: f64,
    pub lod_preload_ticks: f64,
    pub lod_deferrals: f64,
    pub lod_promotions: f64,
    pub lod_tick_p95_ms: f64,
    pub lod_status_p95_ms: f64,
    pub lod_packet_broadcasts: f64,
    pub lod_packet_skips: f64,
    pub lod_packet_recipients: f64,
    pub lod_subsystems: Vec<PopStPsrLodSubsystemEntry>,
    pub clan_finance_ms: f64,
    pub safety_repairs: Vec<f64>,
    pub board_review_wakeups: f64,
    pub hot_dispatch_depth: f64,
    pub hot_dispatch_urgent_depth: f64,
    pub hot_dispatch_max_depth: f64,
    pub hot_dispatch_enqueued: f64,
    pub hot_dispatch_completed: f64,
    pub hot_dispatch_coalesced: f64,
    pub hot_dispatch_canceled: f64,
    pub hot_dispatch_errors: f64,
    pub hot_dispatch_wait_p95_ms: f64,
    pub hot_dispatch_wait_max_ms: f64,
    pub hot_dispatch_run_p95_ms: f64,
    pub hot_dispatch_run_max_ms: f64,
    pub cold_owner_committed: f64,
    pub cold_owner_rejected: f64,
    pub cold_owner_errors: f64,
    pub cold_owner_legacy_deferred: f64,
    pub legacy_ownership_conflicts: f64,
    pub cold_owner_legacy_reasons: Vec<PopStPsrKv>,
    pub cold_owner_reject_reasons: Vec<PopStPsrKv>,
    pub cold_owner_commit_p95_ms: f64,
    pub cold_owner_handoffs: f64,
    pub farm_spots: Vec<PopStPsrFarmSpotSample>,
    pub db_pending: f64,
    pub db_max_pending: f64,
    pub db_snapshots: f64,
    pub db_failures: f64,
    pub db_refusals: f64,
    pub db_ops: Vec<PopStPsrDbOpStatEntry>,
    pub db_over_budget: Vec<PopStPsrOverBudgetOpEntry>,
    pub cold_owner_db_busy: f64,
    pub checkpoint_ready: bool,
    pub checkpoint_started: bool,
    pub checkpoint_in_flight: bool,
    pub checkpoint_completed: f64,
    pub checkpoint_skipped: f64,
    pub checkpoint_busy: f64,
    pub checkpoint_errors: f64,
    pub checkpoint_p95_ms: f64,
    pub checkpoint_frames: f64,
    pub checkpoint_log_frames: f64,
    pub checkpoint_checkpointed_frames: f64,
    pub checkpoint_after_bytes: f64,
    pub checkpoint_resets: f64,
    pub checkpoint_reset_busy: f64,
    pub checkpoint_reset_errors: f64,
    pub checkpoint_restarts: f64,
    pub state_retention_runs: f64,
    pub state_retention_rows: f64,
    pub state_retention_policy: String,
    pub state_retention_next_policy: String,
    pub state_retention_p95_ms: f64,
    pub state_retention_policy_rows: Vec<PopStPsrKv>,
    pub maintenance_refusals: Vec<PopStPsrKv>,
    pub state_retention_errors: f64,
    pub state_retention_overruns: f64,
    pub clan_founder_created: f64,
    pub clan_existing_joins: f64,
    pub clan_founder_blocked: f64,
    pub clan_actions_claimed: f64,
    pub clan_actions_succeeded: f64,
    pub clan_actions_failed: f64,
    pub clan_actions_queue_age_avg_ms: f64,
    pub clan_actions_resolved: f64,
    pub clan_actions_released_unstarted: f64,
    pub clan_actions_deferred: f64,
    pub clan_actions_queue_pending: f64,
    pub clan_actions_queue_ready: f64,
    pub clan_actions_queue_running: f64,
    pub clan_actions_queue_oldest_ready_age_ms: f64,
    pub clan_actions_lease_recoveries: f64,
    pub clan_actions_release_conflicts: f64,
    pub clan_actions_budget_overruns: f64,
    pub clan_action_stages: Vec<PopStPsrKv>,
    pub clan_action_type_stages: Vec<PopStPsrKv>,
    pub clan_action_defer_p95_ms: f64,
    pub clan_founder_stages: Vec<PopStPsrKv>,
    pub clan_founder_budget_stops: f64,
    pub clan_founder_budget_overruns: f64,
    pub clan_level_ups: f64,
    pub clan_deposits_applied: f64,
    pub clan_active_goals: f64,
    pub clan_goal_replans: f64,
    pub clan_llm_requested: f64,
    pub clan_llm_selected: f64,
    pub clan_llm_fallback: f64,
    pub clan_llm_pending_entries: f64,
    pub clan_llm_prompt_tokens: f64,
    pub clan_llm_completion_tokens: f64,
    pub clan_context_builds: f64,
    pub clan_context_token_avg: f64,
    pub clan_candidates_cache_hits: f64,
    pub clan_titles_applied_clans: f64,
    pub clan_titles_applied_titles: f64,
    pub clan_title_llm_requested: f64,
    pub clan_title_llm_pending_entries: f64,
    pub clan_title_llm_prompt_tokens: f64,
    pub clan_title_llm_completion_tokens: f64,
    pub clan_market_purchases: f64,
    pub clan_market_deposited: f64,
    pub clan_party_started: f64,
    pub clan_party_succeeded: f64,
    pub clan_party_failed: f64,
    pub governor_mode: String,
    pub governor_used_ms: f64,
    pub governor_cap_ms: f64,
    pub governor_resources_count: f64,
    pub governor_admitted: f64,
    pub governor_deferred: f64,
    pub governor_completed: f64,
    pub governor_overruns: f64,
    pub governor_deferrals: Vec<PopStPsrKv>,
    pub governor_jobs: Vec<PopStPsrGovernorJobEntry>,
    pub clan_worker_running: bool,
    pub clan_worker_pending: f64,
    pub clan_worker_completed: f64,
    pub clan_worker_failures: f64,
    pub clan_worker_max_run_ms: f64,
    pub loop_delay_p95_ms: f64,
    pub loop_delay_p99_ms: f64,
    pub loop_delay_max_ms: f64,
    pub loop_delay_window_ms: f64,
    pub bg_jobs_registered: f64,
    pub bg_jobs_in_flight: f64,
    pub bg_jobs_tick_ms: f64,
    pub bg_jobs_due: f64,
    pub bg_jobs_started: f64,
    pub bg_jobs_completed: f64,
    pub bg_jobs_skipped: f64,
    pub bg_jobs_deferred: f64,
    pub bg_jobs_coalesced: f64,
    pub bg_jobs_errors: f64,
    pub heaps_text: String,
    pub commit_stages: Vec<PopStPsrKv>,
    pub after_commit_steps: Vec<PopStPsrKv>,
    pub commit_triggers: Vec<PopStPsrKv>,
    pub commit_window_flushes: f64,
    pub commit_window_denied: f64,
    pub cold_worker_ready: bool,
    pub cold_worker_started: bool,
    pub cold_worker_heartbeat_age_ms: f64,
    pub worker_paused: bool,
    pub worker_stopping: bool,
    pub worker_heap_code: f64,
    pub worker_max_in_flight: f64,
    pub worker_selected: f64,
    pub worker_resolved: f64,
    pub worker_proposals: f64,
    pub worker_queue_head: PopStPsrQueueHeadInput,
    pub worker_in_flight: f64,
    pub worker_dirty: f64,
    pub worker_commanding: f64,
    pub worker_commanding_age_ms: f64,
    pub worker_in_flight_age_ms: f64,
    pub worker_party_capacity_bursts: f64,
    pub worker_party_capacity_deferrals: f64,
    pub worker_flushes: f64,
    pub worker_flush_rows: f64,
    pub worker_last_flush_rows: f64,
    pub worker_max_flush_rows: f64,
    pub worker_flush_reasons: Vec<PopStPsrKv>,
    pub worker_stall_recoveries: f64,
    pub worker_orphan_recoveries: f64,
    pub worker_near_held: f64,
    pub cold_worker_held_acks: f64,
    pub worker_late_acks: f64,
    pub cold_worker_ack_with: f64,
    pub cold_worker_ack_without: f64,
    pub worker_ack_unbuilt: f64,
    pub worker_proposal_compactions: f64,
    pub worker_proposal_oversize: f64,
    pub worker_proposal_oversize_rejected: f64,
    pub worker_event_loop_lag_p95_ms: f64,
    pub worker_event_loop_lag_max_ms: f64,
    pub worker_busy: PopStPsrWorkerBusyInput,
    pub commit_refused: Vec<PopStPsrKv>,
    pub stale_command: f64,
    pub reviews_sent: f64,
    pub reviews_ok: f64,
    pub review_refused: Vec<PopStPsrKv>,
    pub reviews_skipped: f64,
    pub reviews_plan: f64,
    pub reviews_buff: f64,
    pub reviews_training: f64,
    pub worker_heap_used_bytes: f64,
    pub worker_heap_after_gc: f64,
    pub worker_heap_after_gc_max10: f64,
    pub worker_restarts: f64,
    pub economy_hits: f64,
    pub economy_misses: f64,
    pub economy_held: f64,
    pub ipc_in: f64,
    pub ipc_out: f64,
    pub ipc_invalid: f64,
    pub ipc_duplicate: f64,
    pub ipc_rejects: Vec<PopStPsrKv>,
    pub commit_queue_depth: f64,
    pub commit_queue_p0: f64,
    pub commit_queue_p1: f64,
    pub commit_queue_p2: f64,
    pub commit_flow_committed: f64,
    pub commit_flow_stale: f64,
    pub commit_flow_rejected: f64,
    pub commit_lag_p95_ms: f64,
    pub commit_lag_oldest_ms: f64,
    pub commit_p95_ms: f64,
    pub commit_busy: f64,
    pub commit_retries: f64,
    pub worker_caches: PopStPsrWorkerCachesInput,
    pub main_kits: f64,
    pub snapshots_dirty: f64,
    pub snapshots_critical: f64,
    pub snapshots_in_flight: bool,
    pub last_snapshot_mode: String,
    pub last_snapshot_rows: f64,
    pub last_snapshot_pages: f64,
    pub last_snapshot_duration_ms: f64,
    pub snapshots_full_runs: f64,
    pub snapshots_dirty_runs: f64,
    pub snapshots_critical_runs: f64,
    pub snapshots_deferrals: f64,
    pub snapshots_yields: f64,
    pub near: PopStPsrNearTextInput,
    pub decision: PopStPsrDecisionTextInput,
}

#[napi(object)]
pub struct PopStPsrSummaryOutput {
    pub line: String,
    pub money_packet_missing: f64,
    pub money_packet_missing_total: f64,
    pub safety_repairs: String,
}

fn to_kv_vec(v: Vec<PopStPsrKv>) -> Vec<KvNum> {
    v.into_iter()
        .map(|e| KvNum {
            key: e.key,
            val: e.val,
        })
        .collect()
}

fn to_door_vec(v: Vec<PopStPsrDoorEntry>) -> Vec<DoorEntry> {
    v.into_iter()
        .map(|e| DoorEntry {
            caller: e.caller,
            row: e.row,
        })
        .collect()
}

fn to_situations_side(s: PopStPsrSituationsSideInput) -> SituationsSideInput {
    SituationsSideInput {
        raised: to_kv_vec(s.raised),
        woke: to_kv_vec(s.woke),
        decided: to_door_vec(s.decided),
        unwoken: to_kv_vec(s.unwoken),
        overflow: s.overflow,
        search_present: s.search_present,
        search_count: s.search_count,
        search_ms: s.search_ms,
    }
}

fn to_decision_input(d: PopStPsrDecisionTextInput) -> DecisionTextInput {
    DecisionTextInput {
        has_links: d.has_links,
        links: d
            .links
            .into_iter()
            .map(|l| LinkEntry {
                link: l.link,
                rebuilt: l.rebuilt,
                kept: l.kept,
                mask_only: l.mask_only,
                key_only: l.key_only,
                unjudged: l.unjudged,
            })
            .collect(),
        node_cap_builds: d.node_cap_builds,
        asks_past_depth: d.asks_past_depth,
        source_shot_flips: d.source_shot_flips,
        quiet_gear_builds: d.quiet_gear_builds,
        has_doors: d.has_doors,
        build_doors: to_door_vec(d.build_doors),
        rejections: to_kv_vec(d.rejections),
        has_worker_situations: d.has_worker_situations,
        worker_situations: to_situations_side(d.worker_situations),
        main_situations: to_situations_side(d.main_situations),
        solo_window: d.solo_window.map(|w| SoloWindowInput {
            hunt_ms: w.hunt_ms,
            steps: w.steps,
            rounds: w.rounds,
            ended: to_kv_vec(w.ended),
        }),
    }
}

fn to_worker_busy(b: PopStPsrWorkerBusyInput) -> WorkerBusyInput {
    WorkerBusyInput {
        active_ms: b.active_ms,
        idle_ms: b.idle_ms,
        max_elu: b.max_elu,
        lag_ms: b.lag_ms,
        has_due: b.has_due,
        due_p50_ms: b.due_p50_ms,
        due_p99_ms: b.due_p99_ms,
        due_max_ms: b.due_max_ms,
        due_max_bot_id: b.due_max_bot_id,
    }
}

fn to_path_pool(p: PopStPsrPathPoolInput) -> PathPoolInput {
    PathPoolInput {
        started: p.started,
        workers: p.workers,
        size: p.size,
        crashes: p.crashes,
        respawns: p.respawns,
    }
}

fn to_packet_refused(r: PopStPsrPacketRefusedInput) -> PacketRefusedInput {
    PacketRefusedInput {
        inbound: r.inbound,
        outbound: r.outbound,
        unterminated: r.unterminated,
    }
}

fn to_npc_hate(h: PopStPsrNpcHateInput) -> NpcHateInput {
    NpcHateInput {
        out_of_reach: h.out_of_reach,
        no_path: h.no_path,
        idle_with_hate: h.idle_with_hate,
        attack_timeout: h.attack_timeout,
        unseen: h.unseen,
        blocked: h.blocked,
        kept_swings: h.kept_swings,
        lost_view: h.lost_view,
        spoil_no_list: h.spoil_no_list,
    }
}

fn to_near_input(n: PopStPsrNearTextInput) -> NearTextInput {
    NearTextInput {
        near_facts: to_kv_vec(n.near_facts),
        accepted: n.accepted,
        refused: n.refused,
        dropped: n.dropped,
        lines_stale: n.lines_stale,
        near_overflow: n.near_overflow,
    }
}

#[napi]
pub fn pop_st_psr_format_near_text(input: PopStPsrNearTextInput) -> String {
    party_status_retention::format_near_text(&to_near_input(input))
}

#[napi]
pub fn pop_st_psr_format_worker_busy_text(input: PopStPsrWorkerBusyInput) -> String {
    party_status_retention::format_worker_busy_text(&to_worker_busy(input))
}

#[napi]
pub fn pop_st_psr_format_situations_text(
    has_worker: bool,
    worker: PopStPsrSituationsSideInput,
    main: PopStPsrSituationsSideInput,
) -> String {
    party_status_retention::format_situations_text(
        has_worker,
        &to_situations_side(worker),
        &to_situations_side(main),
    )
}

#[napi]
pub fn pop_st_psr_format_decision_text(input: PopStPsrDecisionTextInput) -> String {
    party_status_retention::format_decision_text(&to_decision_input(input))
}

#[napi]
pub fn pop_st_psr_format_goal_text(input: PopStPsrGoalTextInput) -> String {
    let core_in = GoalTextInput {
        queue_overdue: input.queue_overdue,
        queue_due: input.queue_due,
        queue_oldest_age_ms: input.queue_oldest_age_ms,
        checkpoints_refused: input.checkpoints_refused,
        steps_refused: input.steps_refused,
        fault_backoff: input.fault_backoff,
        fault_quarantined: input.fault_quarantined,
        worker_faults: input.worker_faults,
        swallowed_counts: input.swallowed_counts,
        command_db_errors: input.command_db_errors,
        path_pool: to_path_pool(input.path_pool),
        packet_refused: to_packet_refused(input.packet_refused),
        clan_restarts: input.clan_restarts,
        worker_busy: to_worker_busy(input.worker_busy),
        main_elu_utilization: input.main_elu_utilization,
        worker_heap_after_gc: input.worker_heap_after_gc,
        worker_heap_after_gc_max10: input.worker_heap_after_gc_max10,
        step_lead_ms: input.step_lead_ms,
        pvp_live: input.pvp_live,
        pvp_steps: input.pvp_steps,
        pvp_ms: input.pvp_ms,
        pvp_left: input.pvp_left,
        geo_loaded_bytes: input.geo_loaded_bytes,
        geo_loaded_regions: input.geo_loaded_regions,
        geo_attached_bytes: input.geo_attached_bytes,
        worker_geo_attached_bytes: input.worker_geo_attached_bytes,
        geo_raw_regions: input.geo_raw_regions,
        geo_index_only_regions: input.geo_index_only_regions,
        geo_height_file_reads: input.geo_height_file_reads,
        worker_geo_height_file_reads: input.worker_geo_height_file_reads,
        npc_hate: to_npc_hate(input.npc_hate),
        decision: to_decision_input(input.decision),
    };
    party_status_retention::format_goal_text(&core_in)
}

#[napi]
pub fn pop_st_psr_build_summary(input: PopStPsrSummaryInput) -> PopStPsrSummaryOutput {
    let core_in = SummaryBuildInput {
        hot: input.hot,
        warm: input.warm,
        cold: input.cold,
        parties: input.parties,
        persisted: input.persisted,
        merchants: input.merchants,
        cold_due_overdue: input.cold_due_overdue,
        cold_due_all: input.cold_due_all,
        cold_due_high_level: input.cold_due_high_level,
        cold_due_replans: input.cold_due_replans,
        cold_due_oldest_age_ms: input.cold_due_oldest_age_ms,
        party_req_total: input.party_req_total,
        party_req_required: input.party_req_required,
        party_req_preferred: input.party_req_preferred,
        party_req_blocked: input.party_req_blocked,
        party_req_max_age_ms: input.party_req_max_age_ms,
        party_required_reasons: to_kv_vec(input.party_required_reasons),
        listings_opened: input.listings_opened,
        speculative_listings: input.speculative_listings,
        buy_stores_opened: input.buy_stores_opened,
        purchases: input.purchases,
        items_sold: input.items_sold,
        adena_traded: input.adena_traded,
        dynamic_buyer_sales: input.dynamic_buyer_sales,
        dynamic_buyer_items: input.dynamic_buyer_items,
        dynamic_buyer_adena: input.dynamic_buyer_adena,
        static_buyer_sales: input.static_buyer_sales,
        static_buyer_items: input.static_buyer_items,
        static_buyer_adena: input.static_buyer_adena,
        market_no_offer: input.market_no_offer,
        market_funding_short: input.market_funding_short,
        market_sold_out: input.market_sold_out,
        market_expired: input.market_expired,
        market_demand_closed: input.market_demand_closed,
        market_demand_pruned_items: input.market_demand_pruned_items,
        hot_ticks: input.hot_ticks,
        background_resolves: input.background_resolves,
        party_resolves: input.party_resolves,
        combat_actions: input.combat_actions,
        skill_uses: input.skill_uses,
        heals: input.heals,
        skipped_resolves: input.skipped_resolves,
        skip_reasons: to_kv_vec(input.skip_reasons),
        activations: input.activations,
        activation_refusals: input.activation_refusals,
        late_in_view_activations: input.late_in_view_activations,
        late_in_view_walkers: input.late_in_view_walkers,
        refusal_reasons: to_kv_vec(input.refusal_reasons),
        cooldowns: input.cooldowns,
        party_formations: input.party_formations,
        party_recruits: input.party_recruits,
        party_dissolutions: input.party_dissolutions,
        party_form_p95_ms: input.party_form_p95_ms,
        assembly_events: input.assembly_events,
        assembly_attempts: input.assembly_attempts,
        assembly_meeting_cut: input.assembly_meeting_cut,
        party_form_budget_stops: input.party_form_budget_stops,
        party_form_deferrals: input.party_form_deferrals,
        party_form_stages: to_kv_vec(input.party_form_stages),
        db_flushes: input.db_flushes,
        resolve_avg_ms: input.resolve_avg_ms,
        resolve_p95_ms: input.resolve_p95_ms,
        scheduler_mode: input.scheduler_mode,
        player_mode: input.player_mode,
        real_players: input.real_players,
        connecting_players: input.connecting_players,
        companions: input.companions,
        scheduler_lag_ms: input.scheduler_lag_ms,
        background_deferrals: input.background_deferrals,
        slow_resolves: input.slow_resolves,
        actor_path_count: input.actor_path_count,
        actor_path_p95_ms: input.actor_path_p95_ms,
        actor_path_max_ms: input.actor_path_max_ms,
        companion_path_count: input.companion_path_count,
        companion_path_p95_ms: input.companion_path_p95_ms,
        companion_path_max_ms: input.companion_path_max_ms,
        path_workers: to_path_pool(input.path_workers),
        path_busy: input.path_busy,
        path_queue: input.path_queue,
        path_max_queue: input.path_max_queue,
        path_completed: input.path_completed,
        path_errors: input.path_errors,
        path_rejected: input.path_rejected,
        path_stale: input.path_stale,
        path_companion_busy: input.path_companion_busy,
        path_companion_queue: input.path_companion_queue,
        packet_refused: to_packet_refused(input.packet_refused),
        swallowed_counts: input.swallowed_counts,
        raid_engagements: input.raid_engagements,
        raid_minions_alerted: input.raid_minions_alerted,
        raid_refills: input.raid_refills,
        raid_group_visits: input.raid_group_visits,
        raid_removal_feeds: input.raid_removal_feeds,
        raid_bosses: input.raid_bosses,
        raid_minions: input.raid_minions,
        raid_rebuilds: input.raid_rebuilds,
        raid_objects_scanned: input.raid_objects_scanned,
        npc_decay_scheduled: input.npc_decay_scheduled,
        npc_decay_expired: input.npc_decay_expired,
        npc_decay_retries: input.npc_decay_retries,
        npc_decay_discarded: input.npc_decay_discarded,
        npc_hate: to_npc_hate(input.npc_hate),
        heap_used_bytes: input.heap_used_bytes,
        lag_ms: input.lag_ms,
        sustained_lag_ms: input.sustained_lag_ms,
        max_lag_ms: input.max_lag_ms,
        money_packet_missing_total: input.money_packet_missing_total,
        last_money_packet_missing: input.last_money_packet_missing,
        cold_buff_offers: input.cold_buff_offers,
        cold_buff_sold: input.cold_buff_sold,
        cold_buff_dropped: input.cold_buff_dropped,
        improvement_deferred: input.improvement_deferred,
        improvement_retired: input.improvement_retired,
        plan_deferred: input.plan_deferred,
        floor_candidates: input.floor_candidates,
        floor_accepted: input.floor_accepted,
        floor_rejected: input.floor_rejected,
        floor_geo_checks: input.floor_geo_checks,
        floor_cache_hits: input.floor_cache_hits,
        floor_budget_deferred: input.floor_budget_deferred,
        floor_p95_ms: input.floor_p95_ms,
        floor_reasons: to_kv_vec(input.floor_reasons),
        lod_full: input.lod_full,
        lod_visible: input.lod_visible,
        lod_preload: input.lod_preload,
        lod_full_ticks: input.lod_full_ticks,
        lod_visible_ticks: input.lod_visible_ticks,
        lod_preload_ticks: input.lod_preload_ticks,
        lod_deferrals: input.lod_deferrals,
        lod_promotions: input.lod_promotions,
        lod_tick_p95_ms: input.lod_tick_p95_ms,
        lod_status_p95_ms: input.lod_status_p95_ms,
        lod_packet_broadcasts: input.lod_packet_broadcasts,
        lod_packet_skips: input.lod_packet_skips,
        lod_packet_recipients: input.lod_packet_recipients,
        lod_subsystems: input
            .lod_subsystems
            .into_iter()
            .map(|s| LodSubsystemEntry {
                name: s.name,
                count: s.count,
                p95_ms: s.p95_ms,
                items: s.items,
            })
            .collect(),
        clan_finance_ms: input.clan_finance_ms,
        safety_repairs: input.safety_repairs,
        board_review_wakeups: input.board_review_wakeups,
        hot_dispatch_depth: input.hot_dispatch_depth,
        hot_dispatch_urgent_depth: input.hot_dispatch_urgent_depth,
        hot_dispatch_max_depth: input.hot_dispatch_max_depth,
        hot_dispatch_enqueued: input.hot_dispatch_enqueued,
        hot_dispatch_completed: input.hot_dispatch_completed,
        hot_dispatch_coalesced: input.hot_dispatch_coalesced,
        hot_dispatch_canceled: input.hot_dispatch_canceled,
        hot_dispatch_errors: input.hot_dispatch_errors,
        hot_dispatch_wait_p95_ms: input.hot_dispatch_wait_p95_ms,
        hot_dispatch_wait_max_ms: input.hot_dispatch_wait_max_ms,
        hot_dispatch_run_p95_ms: input.hot_dispatch_run_p95_ms,
        hot_dispatch_run_max_ms: input.hot_dispatch_run_max_ms,
        cold_owner_committed: input.cold_owner_committed,
        cold_owner_rejected: input.cold_owner_rejected,
        cold_owner_errors: input.cold_owner_errors,
        cold_owner_legacy_deferred: input.cold_owner_legacy_deferred,
        legacy_ownership_conflicts: input.legacy_ownership_conflicts,
        cold_owner_legacy_reasons: to_kv_vec(input.cold_owner_legacy_reasons),
        cold_owner_reject_reasons: to_kv_vec(input.cold_owner_reject_reasons),
        cold_owner_commit_p95_ms: input.cold_owner_commit_p95_ms,
        cold_owner_handoffs: input.cold_owner_handoffs,
        farm_spots: input
            .farm_spots
            .into_iter()
            .map(|f| FarmSpotSample {
                spot_id: f.spot_id,
                present: f.present,
                capacity: f.capacity,
            })
            .collect(),
        db_pending: input.db_pending,
        db_max_pending: input.db_max_pending,
        db_snapshots: input.db_snapshots,
        db_failures: input.db_failures,
        db_refusals: input.db_refusals,
        db_ops: input
            .db_ops
            .into_iter()
            .map(|op| DbOpStatEntry {
                operation: op.operation,
                failures: op.failures,
                refusals: op.refusals,
            })
            .collect(),
        db_over_budget: input
            .db_over_budget
            .into_iter()
            .map(|ob| OverBudgetOpEntry {
                operation: ob.operation,
                count: ob.count,
                max_ms: ob.max_ms,
            })
            .collect(),
        cold_owner_db_busy: input.cold_owner_db_busy,
        checkpoint_ready: input.checkpoint_ready,
        checkpoint_started: input.checkpoint_started,
        checkpoint_in_flight: input.checkpoint_in_flight,
        checkpoint_completed: input.checkpoint_completed,
        checkpoint_skipped: input.checkpoint_skipped,
        checkpoint_busy: input.checkpoint_busy,
        checkpoint_errors: input.checkpoint_errors,
        checkpoint_p95_ms: input.checkpoint_p95_ms,
        checkpoint_frames: input.checkpoint_frames,
        checkpoint_log_frames: input.checkpoint_log_frames,
        checkpoint_checkpointed_frames: input.checkpoint_checkpointed_frames,
        checkpoint_after_bytes: input.checkpoint_after_bytes,
        checkpoint_resets: input.checkpoint_resets,
        checkpoint_reset_busy: input.checkpoint_reset_busy,
        checkpoint_reset_errors: input.checkpoint_reset_errors,
        checkpoint_restarts: input.checkpoint_restarts,
        state_retention_runs: input.state_retention_runs,
        state_retention_rows: input.state_retention_rows,
        state_retention_policy: input.state_retention_policy,
        state_retention_next_policy: input.state_retention_next_policy,
        state_retention_p95_ms: input.state_retention_p95_ms,
        state_retention_policy_rows: to_kv_vec(input.state_retention_policy_rows),
        maintenance_refusals: to_kv_vec(input.maintenance_refusals),
        state_retention_errors: input.state_retention_errors,
        state_retention_overruns: input.state_retention_overruns,
        clan_founder_created: input.clan_founder_created,
        clan_existing_joins: input.clan_existing_joins,
        clan_founder_blocked: input.clan_founder_blocked,
        clan_actions_claimed: input.clan_actions_claimed,
        clan_actions_succeeded: input.clan_actions_succeeded,
        clan_actions_failed: input.clan_actions_failed,
        clan_actions_queue_age_avg_ms: input.clan_actions_queue_age_avg_ms,
        clan_actions_resolved: input.clan_actions_resolved,
        clan_actions_released_unstarted: input.clan_actions_released_unstarted,
        clan_actions_deferred: input.clan_actions_deferred,
        clan_actions_queue_pending: input.clan_actions_queue_pending,
        clan_actions_queue_ready: input.clan_actions_queue_ready,
        clan_actions_queue_running: input.clan_actions_queue_running,
        clan_actions_queue_oldest_ready_age_ms: input.clan_actions_queue_oldest_ready_age_ms,
        clan_actions_lease_recoveries: input.clan_actions_lease_recoveries,
        clan_actions_release_conflicts: input.clan_actions_release_conflicts,
        clan_actions_budget_overruns: input.clan_actions_budget_overruns,
        clan_action_stages: to_kv_vec(input.clan_action_stages),
        clan_action_type_stages: to_kv_vec(input.clan_action_type_stages),
        clan_action_defer_p95_ms: input.clan_action_defer_p95_ms,
        clan_founder_stages: to_kv_vec(input.clan_founder_stages),
        clan_founder_budget_stops: input.clan_founder_budget_stops,
        clan_founder_budget_overruns: input.clan_founder_budget_overruns,
        clan_level_ups: input.clan_level_ups,
        clan_deposits_applied: input.clan_deposits_applied,
        clan_active_goals: input.clan_active_goals,
        clan_goal_replans: input.clan_goal_replans,
        clan_llm_requested: input.clan_llm_requested,
        clan_llm_selected: input.clan_llm_selected,
        clan_llm_fallback: input.clan_llm_fallback,
        clan_llm_pending_entries: input.clan_llm_pending_entries,
        clan_llm_prompt_tokens: input.clan_llm_prompt_tokens,
        clan_llm_completion_tokens: input.clan_llm_completion_tokens,
        clan_context_builds: input.clan_context_builds,
        clan_context_token_avg: input.clan_context_token_avg,
        clan_candidates_cache_hits: input.clan_candidates_cache_hits,
        clan_titles_applied_clans: input.clan_titles_applied_clans,
        clan_titles_applied_titles: input.clan_titles_applied_titles,
        clan_title_llm_requested: input.clan_title_llm_requested,
        clan_title_llm_pending_entries: input.clan_title_llm_pending_entries,
        clan_title_llm_prompt_tokens: input.clan_title_llm_prompt_tokens,
        clan_title_llm_completion_tokens: input.clan_title_llm_completion_tokens,
        clan_market_purchases: input.clan_market_purchases,
        clan_market_deposited: input.clan_market_deposited,
        clan_party_started: input.clan_party_started,
        clan_party_succeeded: input.clan_party_succeeded,
        clan_party_failed: input.clan_party_failed,
        governor_mode: input.governor_mode,
        governor_used_ms: input.governor_used_ms,
        governor_cap_ms: input.governor_cap_ms,
        governor_resources_count: input.governor_resources_count,
        governor_admitted: input.governor_admitted,
        governor_deferred: input.governor_deferred,
        governor_completed: input.governor_completed,
        governor_overruns: input.governor_overruns,
        governor_deferrals: to_kv_vec(input.governor_deferrals),
        governor_jobs: input
            .governor_jobs
            .into_iter()
            .map(|j| GovernorJobEntry {
                job: j.job,
                admitted: j.admitted,
                deferred: j.deferred,
                completed: j.completed,
                overruns: j.overruns,
                granted_ms: j.granted_ms,
                actual_ms: j.actual_ms,
            })
            .collect(),
        clan_worker_running: input.clan_worker_running,
        clan_worker_pending: input.clan_worker_pending,
        clan_worker_completed: input.clan_worker_completed,
        clan_worker_failures: input.clan_worker_failures,
        clan_worker_max_run_ms: input.clan_worker_max_run_ms,
        loop_delay_p95_ms: input.loop_delay_p95_ms,
        loop_delay_p99_ms: input.loop_delay_p99_ms,
        loop_delay_max_ms: input.loop_delay_max_ms,
        loop_delay_window_ms: input.loop_delay_window_ms,
        bg_jobs_registered: input.bg_jobs_registered,
        bg_jobs_in_flight: input.bg_jobs_in_flight,
        bg_jobs_tick_ms: input.bg_jobs_tick_ms,
        bg_jobs_due: input.bg_jobs_due,
        bg_jobs_started: input.bg_jobs_started,
        bg_jobs_completed: input.bg_jobs_completed,
        bg_jobs_skipped: input.bg_jobs_skipped,
        bg_jobs_deferred: input.bg_jobs_deferred,
        bg_jobs_coalesced: input.bg_jobs_coalesced,
        bg_jobs_errors: input.bg_jobs_errors,
        heaps_text: input.heaps_text,
        commit_stages: to_kv_vec(input.commit_stages),
        after_commit_steps: to_kv_vec(input.after_commit_steps),
        commit_triggers: to_kv_vec(input.commit_triggers),
        commit_window_flushes: input.commit_window_flushes,
        commit_window_denied: input.commit_window_denied,
        cold_worker_ready: input.cold_worker_ready,
        cold_worker_started: input.cold_worker_started,
        cold_worker_heartbeat_age_ms: input.cold_worker_heartbeat_age_ms,
        worker_paused: input.worker_paused,
        worker_stopping: input.worker_stopping,
        worker_heap_code: input.worker_heap_code,
        worker_max_in_flight: input.worker_max_in_flight,
        worker_selected: input.worker_selected,
        worker_resolved: input.worker_resolved,
        worker_proposals: input.worker_proposals,
        worker_queue_head: QueueHeadInput {
            present: input.worker_queue_head.present,
            kind: input.worker_queue_head.kind,
            current: input.worker_queue_head.current,
            overdue: input.worker_queue_head.overdue,
            age_ms: input.worker_queue_head.age_ms,
        },
        worker_in_flight: input.worker_in_flight,
        worker_dirty: input.worker_dirty,
        worker_commanding: input.worker_commanding,
        worker_commanding_age_ms: input.worker_commanding_age_ms,
        worker_in_flight_age_ms: input.worker_in_flight_age_ms,
        worker_party_capacity_bursts: input.worker_party_capacity_bursts,
        worker_party_capacity_deferrals: input.worker_party_capacity_deferrals,
        worker_flushes: input.worker_flushes,
        worker_flush_rows: input.worker_flush_rows,
        worker_last_flush_rows: input.worker_last_flush_rows,
        worker_max_flush_rows: input.worker_max_flush_rows,
        worker_flush_reasons: to_kv_vec(input.worker_flush_reasons),
        worker_stall_recoveries: input.worker_stall_recoveries,
        worker_orphan_recoveries: input.worker_orphan_recoveries,
        worker_near_held: input.worker_near_held,
        cold_worker_held_acks: input.cold_worker_held_acks,
        worker_late_acks: input.worker_late_acks,
        cold_worker_ack_with: input.cold_worker_ack_with,
        cold_worker_ack_without: input.cold_worker_ack_without,
        worker_ack_unbuilt: input.worker_ack_unbuilt,
        worker_proposal_compactions: input.worker_proposal_compactions,
        worker_proposal_oversize: input.worker_proposal_oversize,
        worker_proposal_oversize_rejected: input.worker_proposal_oversize_rejected,
        worker_event_loop_lag_p95_ms: input.worker_event_loop_lag_p95_ms,
        worker_event_loop_lag_max_ms: input.worker_event_loop_lag_max_ms,
        worker_busy: to_worker_busy(input.worker_busy),
        commit_refused: to_kv_vec(input.commit_refused),
        stale_command: input.stale_command,
        reviews_sent: input.reviews_sent,
        reviews_ok: input.reviews_ok,
        review_refused: to_kv_vec(input.review_refused),
        reviews_skipped: input.reviews_skipped,
        reviews_plan: input.reviews_plan,
        reviews_buff: input.reviews_buff,
        reviews_training: input.reviews_training,
        worker_heap_used_bytes: input.worker_heap_used_bytes,
        worker_heap_after_gc: input.worker_heap_after_gc,
        worker_heap_after_gc_max10: input.worker_heap_after_gc_max10,
        worker_restarts: input.worker_restarts,
        economy_hits: input.economy_hits,
        economy_misses: input.economy_misses,
        economy_held: input.economy_held,
        ipc_in: input.ipc_in,
        ipc_out: input.ipc_out,
        ipc_invalid: input.ipc_invalid,
        ipc_duplicate: input.ipc_duplicate,
        ipc_rejects: to_kv_vec(input.ipc_rejects),
        commit_queue_depth: input.commit_queue_depth,
        commit_queue_p0: input.commit_queue_p0,
        commit_queue_p1: input.commit_queue_p1,
        commit_queue_p2: input.commit_queue_p2,
        commit_flow_committed: input.commit_flow_committed,
        commit_flow_stale: input.commit_flow_stale,
        commit_flow_rejected: input.commit_flow_rejected,
        commit_lag_p95_ms: input.commit_lag_p95_ms,
        commit_lag_oldest_ms: input.commit_lag_oldest_ms,
        commit_p95_ms: input.commit_p95_ms,
        commit_busy: input.commit_busy,
        commit_retries: input.commit_retries,
        worker_caches: WorkerCachesInput {
            present: input.worker_caches.present,
            memo: input.worker_caches.memo,
            best: input.worker_caches.best,
            income: input.worker_caches.income,
            bases: input.worker_caches.bases,
            cells: input.worker_caches.cells,
            memo_hits: input.worker_caches.memo_hits,
            memo_misses: input.worker_caches.memo_misses,
            memo_evictions: input.worker_caches.memo_evictions,
            income_evictions: input.worker_caches.income_evictions,
            base_evictions: input.worker_caches.base_evictions,
            resets: input.worker_caches.resets,
            best_hits: input.worker_caches.best_hits,
            best_misses: input.worker_caches.best_misses,
            income_hits: input.worker_caches.income_hits,
            income_misses: input.worker_caches.income_misses,
            kit_profiles: input.worker_caches.kit_profiles,
        },
        main_kits: input.main_kits,
        snapshots_dirty: input.snapshots_dirty,
        snapshots_critical: input.snapshots_critical,
        snapshots_in_flight: input.snapshots_in_flight,
        last_snapshot_mode: input.last_snapshot_mode,
        last_snapshot_rows: input.last_snapshot_rows,
        last_snapshot_pages: input.last_snapshot_pages,
        last_snapshot_duration_ms: input.last_snapshot_duration_ms,
        snapshots_full_runs: input.snapshots_full_runs,
        snapshots_dirty_runs: input.snapshots_dirty_runs,
        snapshots_critical_runs: input.snapshots_critical_runs,
        snapshots_deferrals: input.snapshots_deferrals,
        snapshots_yields: input.snapshots_yields,
        near: to_near_input(input.near),
        decision: to_decision_input(input.decision),
    };
    let out = party_status_retention::build_summary(&core_in);
    PopStPsrSummaryOutput {
        line: out.line,
        money_packet_missing: out.money_packet_missing,
        money_packet_missing_total: out.money_packet_missing_total,
        safety_repairs: out.safety_repairs,
    }
}
