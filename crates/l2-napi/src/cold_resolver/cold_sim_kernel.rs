//! Thin, `worker_threads`-safe Node-API bindings for `l2_cold_resolver_core::cold_sim_kernel`.

use l2_cold_resolver_core::cold_sim_kernel::{
    self, CommandCompletionIn, CommitAckIn, ComputeDueAtIn, DueHeapCore, DuePartyIn,
    DuePartyMemberIn, FlushPackItemIn, KernelEngineCore, PartyCandidateIn, PartyMemberSlotIn,
    PartyTransitionIn, PartyTravelPhaseIn, PriorityForResultIn, SnapshotDueEntryIn,
    StalledEntryIn,
};
use napi_derive::napi;

// ============================================================================
// 1. ColdResSkDueHeap
// ============================================================================

#[napi]
pub struct ColdResSkDueHeap {
    inner: DueHeapCore,
}

impl Default for ColdResSkDueHeap {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl ColdResSkDueHeap {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: DueHeapCore::new(),
        }
    }

    #[napi]
    pub fn push(
        &mut self,
        due_at: f64,
        character_id: f64,
        for_player: bool,
        meeting_travel: bool,
        lead: bool,
    ) -> u32 {
        self.inner
            .push(due_at, character_id, for_player, meeting_travel, lead)
    }

    #[napi]
    pub fn remove(&mut self, slot: u32) -> bool {
        self.inner.remove(slot)
    }

    #[napi]
    pub fn pop(&mut self) -> Option<u32> {
        self.inner.pop()
    }

    #[napi]
    pub fn peek(&self) -> Option<u32> {
        self.inner.peek()
    }

    #[napi]
    pub fn peek_player(&self) -> Option<u32> {
        self.inner.peek_player()
    }

    #[napi]
    pub fn peek_meeting(&self) -> Option<u32> {
        self.inner.peek_meeting()
    }

    #[napi]
    pub fn peek_lead(&self) -> Option<u32> {
        self.inner.peek_lead()
    }

    #[napi]
    pub fn peek_due_at(&self) -> Option<f64> {
        self.inner.peek_due_at()
    }

    #[napi]
    pub fn len(&self) -> u32 {
        self.inner.len()
    }

    #[napi]
    pub fn next_start_at(&self, step_lead_ms: f64) -> f64 {
        self.inner.next_start_at(step_lead_ms)
    }

    #[napi]
    pub fn pop_due(&mut self, now: f64, limit: u32) -> Vec<u32> {
        self.inner.pop_due(now, limit)
    }

    #[napi]
    pub fn begin_due_scan(&mut self) {
        self.inner.begin_due_scan();
    }

    #[napi]
    pub fn next_due_candidate(
        &mut self,
        timestamp: f64,
        step_lead_ms: f64,
        allow_meeting: bool,
    ) -> Option<u32> {
        self.inner
            .next_due_candidate(timestamp, step_lead_ms, allow_meeting)
    }

    #[napi]
    pub fn finish_due_scan(&mut self) {
        self.inner.finish_due_scan();
    }
}

// ============================================================================
// 2. ColdResSkEngine
// ============================================================================

#[napi(object)]
pub struct JsFaultOutcome {
    pub hold_until: f64,
    pub should_log: bool,
    pub quarantined_now: bool,
    pub count: u32,
    pub quarantine_ms: f64,
}

#[napi(object)]
pub struct JsFaultEntry {
    pub count: u32,
    pub hold_until: f64,
    pub logged: Vec<String>,
}

#[napi(object)]
pub struct JsFaultCounts {
    pub fault_backoff: u32,
    pub fault_quarantined: u32,
}

#[napi(object)]
pub struct JsStageCount {
    pub stage: String,
    pub count: u32,
}

#[napi(object)]
pub struct JsFailuresSnapshot {
    pub worker_faults: u32,
    pub faults_by_stage: Vec<JsStageCount>,
    pub fault_backoff: u32,
    pub fault_quarantined: u32,
}

#[napi(object)]
pub struct JsScheduleParams {
    pub due_at: f64,
    pub lead: bool,
}

#[napi(object)]
pub struct JsStepLateMax {
    pub max_ms: f64,
    pub character_id: f64,
    pub event_wait_ms: f64,
}

#[napi(object)]
pub struct JsFlushDueDecision {
    pub should_flush: bool,
    pub force: bool,
    pub reason: String,
    pub limit: u32,
}

#[napi(object)]
pub struct JsFlushPackItemIn {
    pub idx: u32,
    pub character_id: f64,
    pub priority_rank: u32,
    pub enqueued_at: f64,
    pub atomic_group_id: Option<String>,
    pub atomic_group_member_count: u32,
    pub byte_size: f64,
}

#[napi(object)]
pub struct JsFlushGroupPlan {
    pub member_indices: Vec<u32>,
    pub atomic_group_member_count: u32,
}

#[napi(object)]
pub struct JsFlushBatchPlanOut {
    pub ordered_groups: Vec<JsFlushGroupPlan>,
    pub needs_slow_path: bool,
    pub fast_admitted_indices: Vec<u32>,
    pub fast_proposal_bytes: Vec<f64>,
    pub fast_item_bytes: f64,
}

#[napi(object)]
pub struct JsCommitAckIn {
    pub character_id: f64,
    pub ok: bool,
    pub has_committed: bool,
    pub started_at: f64,
    pub late_from: f64,
    pub raw_event_wait_ms: f64,
    pub party_id: String,
    pub review_steps: Vec<String>,
    pub has_economy_plan: bool,
    pub has_buff_offer: bool,
    pub is_stale_refusal: bool,
    pub checkpoint_ok: bool,
    pub already_commanding: bool,
}

#[napi(object)]
pub struct JsCommitAckAction {
    pub idx: u32,
    pub mode: String,
    pub forget_sent_plan: bool,
    pub start_review: bool,
    pub review_plan: bool,
    pub review_buff: bool,
    pub review_training: bool,
    pub refuse_checkpoint: bool,
    pub reviews_skipped: bool,
}

#[napi(object)]
pub struct JsCommitAckBatchOut {
    pub actions: Vec<JsCommitAckAction>,
    pub stale_delta: u32,
    pub steps_refused_delta: u32,
    pub ack_unbuilt_delta: u32,
    pub reviews_skipped_delta: u32,
}

#[napi(object)]
pub struct JsSoloWindowStats {
    pub steps: u32,
    pub rounds: u32,
    pub hunt_ms: f64,
    pub ended: Vec<JsStageCount>,
}

#[napi]
pub struct ColdResSkEngine {
    inner: KernelEngineCore,
}

#[napi]
impl ColdResSkEngine {
    #[napi(constructor)]
    pub fn new(
        max_batch: f64,
        max_in_flight: f64,
        flush_target_ms: f64,
        flush_hard_ms: f64,
        party_min_size: f64,
        max_atomic_party_size: f64,
    ) -> Self {
        Self {
            inner: KernelEngineCore::new(
                max_batch,
                max_in_flight,
                flush_target_ms,
                flush_hard_ms,
                party_min_size,
                max_atomic_party_size,
            ),
        }
    }

    #[napi]
    pub fn set_max_in_flight(&mut self, value: f64) -> u32 {
        self.inner.set_max_in_flight(value)
    }

    #[napi]
    pub fn set_pressure(&mut self, max_in_flight: f64, player: bool) -> u32 {
        self.inner.set_pressure(max_in_flight, player)
    }

    #[napi]
    pub fn set_stopping(&mut self, stopping: bool) {
        self.inner.stopping = stopping;
    }

    #[napi]
    pub fn refuse_checkpoint(&mut self, id: f64) -> bool {
        self.inner.refuse_checkpoint(id)
    }

    #[napi]
    pub fn has_checkpoint_error(&self, id: f64) -> bool {
        self.inner.has_checkpoint_error(id)
    }

    #[napi]
    pub fn record_fault(
        &mut self,
        key: String,
        message: String,
        stage: String,
        now: f64,
    ) -> JsFaultOutcome {
        let out = self.inner.record_fault(key, message, stage, now);
        JsFaultOutcome {
            hold_until: out.hold_until,
            should_log: out.should_log,
            quarantined_now: out.quarantined_now,
            count: out.count,
            quarantine_ms: out.quarantine_ms,
        }
    }

    #[napi]
    pub fn clear_fault(&mut self, key: String) -> bool {
        self.inner.clear_fault(&key)
    }

    #[napi]
    pub fn fault_hold_until(&self, key: String) -> f64 {
        self.inner.fault_hold_until(&key)
    }

    #[napi]
    pub fn get_fault(&self, key: String) -> Option<JsFaultEntry> {
        self.inner.get_fault(&key).map(|entry| JsFaultEntry {
            count: entry.count,
            hold_until: entry.hold_until,
            logged: entry.logged.clone(),
        })
    }

    #[napi]
    pub fn fault_size(&self) -> u32 {
        self.inner.fault_size()
    }

    #[napi]
    pub fn fault_counts(&self) -> JsFaultCounts {
        let counts = self.inner.fault_counts();
        JsFaultCounts {
            fault_backoff: counts.fault_backoff,
            fault_quarantined: counts.fault_quarantined,
        }
    }

    #[napi]
    pub fn failures_snapshot(&self) -> JsFailuresSnapshot {
        let snap = self.inner.failures_snapshot();
        JsFailuresSnapshot {
            worker_faults: snap.worker_faults,
            faults_by_stage: snap
                .faults_by_stage
                .into_iter()
                .map(|(stage, count)| JsStageCount { stage, count })
                .collect(),
            fault_backoff: snap.fault_backoff,
            fault_quarantined: snap.fault_quarantined,
        }
    }

    #[napi]
    pub fn compute_schedule_params(
        &self,
        bot_key: String,
        due_at: f64,
        now: f64,
        lead: bool,
    ) -> JsScheduleParams {
        let out = self.inner.compute_schedule_params(&bot_key, due_at, now, lead);
        JsScheduleParams {
            due_at: out.due_at,
            lead: out.lead,
        }
    }

    #[napi]
    pub fn note_step_late(
        &mut self,
        now: f64,
        from: f64,
        character_id: f64,
        event_wait_ms: f64,
    ) {
        self.inner
            .note_step_late(now, from, character_id, event_wait_ms);
    }

    #[napi]
    pub fn take_step_late_max(&mut self) -> JsStepLateMax {
        let out = self.inner.take_step_late_max();
        JsStepLateMax {
            max_ms: out.max_ms,
            character_id: out.character_id,
            event_wait_ms: out.event_wait_ms,
        }
    }

    #[napi]
    pub fn measure_step_lead(&mut self, sample_ms: f64) {
        self.inner.measure_step_lead(sample_ms);
    }

    #[napi]
    pub fn step_lead_ms(&self) -> f64 {
        self.inner.step_lead_ms
    }

    #[napi]
    pub fn step_late(&self) -> Vec<u32> {
        self.inner.step_late()
    }

    #[napi]
    pub fn record_solo_window_step(
        &mut self,
        hunting_round: bool,
        in_party: bool,
        rounds: u32,
        next_resolve_at: f64,
        first_timestamp: f64,
        ended: Option<String>,
    ) {
        self.inner.record_solo_window_step(
            hunting_round,
            in_party,
            rounds,
            next_resolve_at,
            first_timestamp,
            ended,
        );
    }

    #[napi]
    pub fn solo_window_snapshot(&self) -> JsSoloWindowStats {
        let (steps, rounds, hunt_ms, ended) = self.inner.solo_window_snapshot();
        JsSoloWindowStats {
            steps,
            rounds,
            hunt_ms,
            ended: ended
                .into_iter()
                .map(|(stage, count)| JsStageCount { stage, count })
                .collect(),
        }
    }

    #[napi]
    pub fn decide_flush_due(
        &self,
        now: f64,
        dirty_count: u32,
        oldest_enqueued_at: f64,
        in_flight_count: u32,
        commanding_count: u32,
        party_capacity_blocked: bool,
    ) -> JsFlushDueDecision {
        let out = self.inner.decide_flush_due(
            now,
            dirty_count,
            oldest_enqueued_at,
            in_flight_count,
            commanding_count,
            party_capacity_blocked,
        );
        JsFlushDueDecision {
            should_flush: out.should_flush,
            force: out.force,
            reason: out.reason,
            limit: out.limit,
        }
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn pack_flush_batch(
        &self,
        items: Vec<JsFlushPackItemIn>,
        timestamp: f64,
        limit: u32,
        filter_priority_rank: i32,
        force: bool,
        max_expedition_members: u32,
        protocol_max_batch: u32,
        empty_payload_bytes: f64,
        payload_limit_bytes: f64,
        dev_diag: bool,
    ) -> JsFlushBatchPlanOut {
        let core_items: Vec<FlushPackItemIn> = items
            .into_iter()
            .map(|item| FlushPackItemIn {
                idx: item.idx,
                character_id: item.character_id,
                priority_rank: item.priority_rank,
                enqueued_at: item.enqueued_at,
                atomic_group_id: item.atomic_group_id,
                atomic_group_member_count: item.atomic_group_member_count,
                byte_size: item.byte_size,
            })
            .collect();
        let out = self.inner.pack_flush_batch(
            &core_items,
            timestamp,
            limit,
            filter_priority_rank,
            force,
            max_expedition_members,
            protocol_max_batch,
            empty_payload_bytes,
            payload_limit_bytes,
            dev_diag,
        );
        JsFlushBatchPlanOut {
            ordered_groups: out
                .ordered_groups
                .into_iter()
                .map(|g| JsFlushGroupPlan {
                    member_indices: g.member_indices,
                    atomic_group_member_count: g.atomic_group_member_count,
                })
                .collect(),
            needs_slow_path: out.needs_slow_path,
            fast_admitted_indices: out.fast_admitted_indices,
            fast_proposal_bytes: out.fast_proposal_bytes,
            fast_item_bytes: out.fast_item_bytes,
        }
    }

    #[napi]
    pub fn process_commit_acks(
        &mut self,
        acks: Vec<JsCommitAckIn>,
        now: f64,
        occupied_slots: u32,
        dev_diag: bool,
    ) -> JsCommitAckBatchOut {
        let core_acks: Vec<CommitAckIn> = acks
            .into_iter()
            .map(|ack| CommitAckIn {
                character_id: ack.character_id,
                ok: ack.ok,
                has_committed: ack.has_committed,
                started_at: ack.started_at,
                late_from: ack.late_from,
                raw_event_wait_ms: ack.raw_event_wait_ms,
                party_id: ack.party_id,
                review_steps: ack.review_steps,
                has_economy_plan: ack.has_economy_plan,
                has_buff_offer: ack.has_buff_offer,
                is_stale_refusal: ack.is_stale_refusal,
                checkpoint_ok: ack.checkpoint_ok,
                already_commanding: ack.already_commanding,
            })
            .collect();
        let out = self
            .inner
            .process_commit_acks(&core_acks, now, occupied_slots, dev_diag);
        JsCommitAckBatchOut {
            actions: out
                .actions
                .into_iter()
                .map(|a| JsCommitAckAction {
                    idx: a.idx,
                    mode: a.mode,
                    forget_sent_plan: a.forget_sent_plan,
                    start_review: a.start_review,
                    review_plan: a.review_plan,
                    review_buff: a.review_buff,
                    review_training: a.review_training,
                    refuse_checkpoint: a.refuse_checkpoint,
                    reviews_skipped: a.reviews_skipped,
                })
                .collect(),
            stale_delta: out.stale_delta,
            steps_refused_delta: out.steps_refused_delta,
            ack_unbuilt_delta: out.ack_unbuilt_delta,
            reviews_skipped_delta: out.reviews_skipped_delta,
        }
    }
}

// ============================================================================
// 3. Top-level Coarse-Grained Policy & Transition Functions
// ============================================================================

#[napi(object)]
pub struct JsDuePartyMemberIn {
    pub activity: String,
    pub party_id: String,
    pub trade_meeting: bool,
    pub travel_arrival_at: f64,
    pub rest_until: f64,
    pub next_resolve_at: f64,
    pub updated_at: f64,
}

#[napi(object)]
pub struct JsDuePartyIn {
    pub party_id: String,
    pub next_resolve_at: f64,
    pub raid_defeated: bool,
    pub member_ids: Vec<f64>,
    pub members: Vec<JsDuePartyMemberIn>,
}

#[napi(object)]
pub struct JsComputeDueAtIn {
    pub activity: String,
    pub updated_at: f64,
    pub next_resolve_at: f64,
    pub trade_meeting: bool,
    pub travel_arrival_at: f64,
    pub rest_until: f64,
    pub timestamp: f64,
    pub party_min_size: f64,
    pub leader_party: Option<JsDuePartyIn>,
}

#[napi]
pub fn cold_res_sk_compute_due_at(input: JsComputeDueAtIn) -> f64 {
    let leader_party = input.leader_party.map(|p| DuePartyIn {
        party_id: p.party_id,
        next_resolve_at: p.next_resolve_at,
        raid_defeated: p.raid_defeated,
        member_ids: p.member_ids,
        members: p
            .members
            .into_iter()
            .map(|m| DuePartyMemberIn {
                activity: m.activity,
                party_id: m.party_id,
                trade_meeting: m.trade_meeting,
                travel_arrival_at: m.travel_arrival_at,
                rest_until: m.rest_until,
                next_resolve_at: m.next_resolve_at,
                updated_at: m.updated_at,
            })
            .collect(),
    });
    cold_sim_kernel::compute_due_at(&ComputeDueAtIn {
        activity: input.activity,
        updated_at: input.updated_at,
        next_resolve_at: input.next_resolve_at,
        trade_meeting: input.trade_meeting,
        travel_arrival_at: input.travel_arrival_at,
        rest_until: input.rest_until,
        timestamp: input.timestamp,
        party_min_size: input.party_min_size,
        leader_party,
    })
}

#[napi(object)]
pub struct JsPartyMemberSlotIn {
    pub character_id: f64,
    pub present: bool,
    pub party_id: String,
    pub has_pvp_encounter: bool,
    pub in_flight: bool,
}

#[napi(object)]
pub struct JsPartyCandidateIn {
    pub leader_id: f64,
    pub party_id: String,
    pub party_present: bool,
    pub party_hold_until: f64,
    pub timestamp: f64,
    pub declared_member_ids: Vec<f64>,
    pub members: Vec<JsPartyMemberSlotIn>,
    pub reserved: bool,
    pub party_min_size: u32,
    pub max_atomic_party_size: u32,
    pub full_roster_valid: bool,
    pub full_roster_len: u32,
    pub max_in_flight: u32,
    pub max_batch: u32,
    pub protocol_max_batch: u32,
    pub occupied_ownership: u32,
    pub remaining_limit: u32,
}

#[napi(object)]
pub struct JsPartyCandidateOut {
    pub action: String,
    pub requeue_at: f64,
    pub invalid_reason: Option<String>,
    pub candidate_member_ids: Vec<f64>,
    pub atomic_capacity_burst: bool,
    pub party_capacity_blocked: bool,
    pub capacity_deferral: bool,
}

#[napi]
pub fn cold_res_sk_eval_party_candidate(input: JsPartyCandidateIn) -> JsPartyCandidateOut {
    let out = cold_sim_kernel::eval_party_candidate(&PartyCandidateIn {
        leader_id: input.leader_id,
        party_id: input.party_id,
        party_present: input.party_present,
        party_hold_until: input.party_hold_until,
        timestamp: input.timestamp,
        declared_member_ids: input.declared_member_ids,
        members: input
            .members
            .into_iter()
            .map(|m| PartyMemberSlotIn {
                character_id: m.character_id,
                present: m.present,
                party_id: m.party_id,
                has_pvp_encounter: m.has_pvp_encounter,
                in_flight: m.in_flight,
            })
            .collect(),
        reserved: input.reserved,
        party_min_size: input.party_min_size,
        max_atomic_party_size: input.max_atomic_party_size,
        full_roster_valid: input.full_roster_valid,
        full_roster_len: input.full_roster_len,
        max_in_flight: input.max_in_flight,
        max_batch: input.max_batch,
        protocol_max_batch: input.protocol_max_batch,
        occupied_ownership: input.occupied_ownership,
        remaining_limit: input.remaining_limit,
    });
    JsPartyCandidateOut {
        action: out.action,
        requeue_at: out.requeue_at,
        invalid_reason: out.invalid_reason,
        candidate_member_ids: out.candidate_member_ids,
        atomic_capacity_burst: out.atomic_capacity_burst,
        party_capacity_blocked: out.party_capacity_blocked,
        capacity_deferral: out.capacity_deferral,
    }
}

#[napi(object)]
pub struct JsPartyTransitionIn {
    pub party_id: String,
    pub requested_leader_id: f64,
    pub member_ids: Vec<f64>,
    pub timestamp: f64,
    pub enqueued_at: f64,
    pub prev_party_updated_at: f64,
    pub activity: String,
    pub fence: bool,
    pub has_war_operation: bool,
    pub is_craft_material_objective: bool,
}

#[napi(object)]
pub struct JsPartyTransitionOut {
    pub resolution_member_id: f64,
    pub atomic_group_id: String,
    pub atomic_group_member_ids: Vec<f64>,
    pub should_fence_party: bool,
    pub next_party_updated_at: f64,
}

#[napi]
pub fn cold_res_sk_party_transition_plan(input: JsPartyTransitionIn) -> JsPartyTransitionOut {
    let out = cold_sim_kernel::party_transition_plan(&PartyTransitionIn {
        party_id: input.party_id,
        requested_leader_id: input.requested_leader_id,
        member_ids: input.member_ids,
        timestamp: input.timestamp,
        enqueued_at: input.enqueued_at,
        prev_party_updated_at: input.prev_party_updated_at,
        activity: input.activity,
        fence: input.fence,
        has_war_operation: input.has_war_operation,
        is_craft_material_objective: input.is_craft_material_objective,
    });
    JsPartyTransitionOut {
        resolution_member_id: out.resolution_member_id,
        atomic_group_id: out.atomic_group_id,
        atomic_group_member_ids: out.atomic_group_member_ids,
        should_fence_party: out.should_fence_party,
        next_party_updated_at: out.next_party_updated_at,
    }
}

#[napi(object)]
pub struct JsPartyTravelPhaseIn {
    pub meeting_pending: bool,
    pub party_travel_reason: Option<String>,
    pub party_travel_arrival_at: f64,
    pub member_replan_arrivals: Vec<f64>,
    pub started_at: f64,
    pub route_needed: bool,
    pub route_travel_ms: f64,
    pub fight_holds_trip: bool,
}

#[napi(object)]
pub struct JsPartyTravelPhaseOut {
    pub action: String,
    pub arrival_at: f64,
}

#[napi]
pub fn cold_res_sk_eval_party_travel_phase(input: JsPartyTravelPhaseIn) -> JsPartyTravelPhaseOut {
    let out = cold_sim_kernel::eval_party_travel_phase(&PartyTravelPhaseIn {
        meeting_pending: input.meeting_pending,
        party_travel_reason: input.party_travel_reason,
        party_travel_arrival_at: input.party_travel_arrival_at,
        member_replan_arrivals: input.member_replan_arrivals,
        started_at: input.started_at,
        route_needed: input.route_needed,
        route_travel_ms: input.route_travel_ms,
        fight_holds_trip: input.fight_holds_trip,
    });
    JsPartyTravelPhaseOut {
        action: out.action,
        arrival_at: out.arrival_at,
    }
}

#[napi(object)]
pub struct JsPriorityForResultIn {
    pub state_activity: String,
    pub patch_activity: Option<String>,
    pub event_types: Vec<String>,
    pub trade_meeting: bool,
    pub non_adena_nonzero_item: bool,
}

#[napi]
pub fn cold_res_sk_priority_for_result(input: JsPriorityForResultIn) -> String {
    cold_sim_kernel::priority_for_result(&PriorityForResultIn {
        state_activity: input.state_activity,
        patch_activity: input.patch_activity,
        event_types: input.event_types,
        trade_meeting: input.trade_meeting,
        non_adena_nonzero_item: input.non_adena_nonzero_item,
    })
    .to_string()
}

#[napi(object)]
pub struct JsCommandCompletionIn {
    pub ok: bool,
    pub payload_waiting: bool,
    pub is_review: bool,
    pub has_economy_plan: bool,
    pub ride_matches_command: bool,
    pub has_output: bool,
    pub output_valid: bool,
    pub output_revision: f64,
    pub output_updated_at: f64,
    pub latest_revision: f64,
    pub latest_updated_at: f64,
    pub same_latest_attempt: bool,
    pub same_output_latest: bool,
    pub retry_after_ms: f64,
    pub has_schedule_token: bool,
    pub scheduled_due_at: f64,
    pub retry_at: f64,
}

#[napi(object)]
pub struct JsCommandCompletionOut {
    pub waiting: bool,
    pub card_commit_mode: String,
    pub forget_sent_plan: bool,
    pub clear_fault: bool,
    pub answer_wake: bool,
    pub own_output: Option<String>,
    pub keep_current_output: bool,
    pub should_unschedule: bool,
    pub should_requeue: bool,
    pub requeue_due_at: f64,
}

#[napi]
pub fn cold_res_sk_eval_command_completion(
    input: JsCommandCompletionIn,
) -> JsCommandCompletionOut {
    let out = cold_sim_kernel::eval_command_completion(&CommandCompletionIn {
        ok: input.ok,
        payload_waiting: input.payload_waiting,
        is_review: input.is_review,
        has_economy_plan: input.has_economy_plan,
        ride_matches_command: input.ride_matches_command,
        has_output: input.has_output,
        output_valid: input.output_valid,
        output_revision: input.output_revision,
        output_updated_at: input.output_updated_at,
        latest_revision: input.latest_revision,
        latest_updated_at: input.latest_updated_at,
        same_latest_attempt: input.same_latest_attempt,
        same_output_latest: input.same_output_latest,
        retry_after_ms: input.retry_after_ms,
        has_schedule_token: input.has_schedule_token,
        scheduled_due_at: input.scheduled_due_at,
        retry_at: input.retry_at,
    });
    JsCommandCompletionOut {
        waiting: out.waiting,
        card_commit_mode: out.card_commit_mode,
        forget_sent_plan: out.forget_sent_plan,
        clear_fault: out.clear_fault,
        answer_wake: out.answer_wake,
        own_output: out.own_output,
        keep_current_output: out.keep_current_output,
        should_unschedule: out.should_unschedule,
        should_requeue: out.should_requeue,
        requeue_due_at: out.requeue_due_at,
    }
}

#[napi(object)]
pub struct JsPartyResolvePlanOut {
    pub recruit_mode: String,
    pub delete_pending_recruits: bool,
    pub atomic_party: bool,
    pub needs_memory_group: bool,
    pub memory_group_id: String,
    pub next_party_updated_at: f64,
    pub raid_expected_revision: f64,
    pub raid_next_revision: f64,
    pub raid_status: String,
    pub replan_clear: bool,
    pub replan_active: bool,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn cold_res_sk_eval_party_resolve_plan(
    has_pending_recruits: bool,
    any_recruit_busy: bool,
    meeting_pending: bool,
    dissolved: bool,
    raid: bool,
    paid_help: bool,
    material_hunt: bool,
    resolution_atomic: bool,
    any_member_memory_events: bool,
    leader_id: f64,
    run_started_at: f64,
    resolve_started_at: f64,
    prev_party_updated_at: f64,
    raid_world_available: bool,
    raid_authority_revision: f64,
    native_expedition: bool,
    has_requirement_progress: bool,
    all_members_in_progress: bool,
) -> JsPartyResolvePlanOut {
    let out = cold_sim_kernel::eval_party_resolve_plan(
        has_pending_recruits,
        any_recruit_busy,
        meeting_pending,
        dissolved,
        raid,
        paid_help,
        material_hunt,
        resolution_atomic,
        any_member_memory_events,
        leader_id,
        run_started_at,
        resolve_started_at,
        prev_party_updated_at,
        raid_world_available,
        raid_authority_revision,
        native_expedition,
        has_requirement_progress,
        all_members_in_progress,
    );
    JsPartyResolvePlanOut {
        recruit_mode: out.recruit_mode,
        delete_pending_recruits: out.delete_pending_recruits,
        atomic_party: out.atomic_party,
        needs_memory_group: out.needs_memory_group,
        memory_group_id: out.memory_group_id,
        next_party_updated_at: out.next_party_updated_at,
        raid_expected_revision: out.raid_expected_revision,
        raid_next_revision: out.raid_next_revision,
        raid_status: out.raid_status,
        replan_clear: out.replan_clear,
        replan_active: out.replan_active,
    }
}

#[napi(object)]
pub struct JsStalledEntryIn {
    pub character_id: f64,
    pub started_at: f64,
    pub party_id: String,
    pub has_pending_commit: bool,
}

#[napi(object)]
pub struct JsStalledRecoveryItem {
    pub member_ids: Vec<f64>,
    pub party_id: Option<String>,
    pub requeue_bot_id: Option<f64>,
}

#[napi]
pub fn cold_res_sk_eval_stalled_steps(
    entries: Vec<JsStalledEntryIn>,
    timestamp: f64,
) -> Vec<JsStalledRecoveryItem> {
    let core: Vec<StalledEntryIn> = entries
        .into_iter()
        .map(|e| StalledEntryIn {
            character_id: e.character_id,
            started_at: e.started_at,
            party_id: e.party_id,
            has_pending_commit: e.has_pending_commit,
        })
        .collect();
    cold_sim_kernel::eval_stalled_steps(&core, timestamp)
        .into_iter()
        .map(|item| JsStalledRecoveryItem {
            member_ids: item.member_ids,
            party_id: item.party_id,
            requeue_bot_id: item.requeue_bot_id,
        })
        .collect()
}

#[napi(object)]
pub struct JsSnapshotDueEntryIn {
    pub due_at: f64,
    pub in_flight: bool,
    pub commanding: bool,
    pub scheduled: bool,
}

#[napi(object)]
pub struct JsSnapshotDueOut {
    pub due: u32,
    pub due_age_ms: f64,
    pub scheduled: u32,
    pub in_flight: u32,
    pub commanding: u32,
    pub orphaned: u32,
}

#[napi]
pub fn cold_res_sk_eval_snapshot_due(
    entries: Vec<JsSnapshotDueEntryIn>,
    now: f64,
) -> JsSnapshotDueOut {
    let core: Vec<SnapshotDueEntryIn> = entries
        .into_iter()
        .map(|e| SnapshotDueEntryIn {
            due_at: e.due_at,
            in_flight: e.in_flight,
            commanding: e.commanding,
            scheduled: e.scheduled,
        })
        .collect();
    let out = cold_sim_kernel::eval_snapshot_due(&core, now);
    JsSnapshotDueOut {
        due: out.due,
        due_age_ms: out.due_age_ms,
        scheduled: out.scheduled,
        in_flight: out.in_flight,
        commanding: out.commanding,
        orphaned: out.orphaned,
    }
}

#[napi(object)]
pub struct JsEmptyTickOut {
    pub empty_reason: String,
    pub gap_bucket: Option<String>,
}

#[napi]
pub fn cold_res_sk_classify_empty_tick(
    due_picked: u32,
    heap_size: u32,
    next_start_at: f64,
    timestamp: f64,
) -> JsEmptyTickOut {
    let out = cold_sim_kernel::classify_empty_tick(due_picked, heap_size, next_start_at, timestamp);
    JsEmptyTickOut {
        empty_reason: out.empty_reason,
        gap_bucket: out.gap_bucket,
    }
}
