//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_population_core::pop_activation_occ`.

use l2_bot_population_core::pop_activation_occ::{
    activation_post_gate, activation_pre_gate, ActivationPostGateInput, ActivationPreGateInput,
    EdgeKind, PreGateAction, PresenceReceipt, PulseBeginOutcome, RequestOkOutcome, ReviewCandidate,
    SafetyCheckpoint, SafetySweepMachine, UncoveredKind,
};
use napi_derive::napi;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SWEEP_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

// ============================================================================
// 1. HotActivation Bindings
// ============================================================================

#[napi(object)]
pub struct JsActivationPreGateIn {
    pub reason: String,
    pub now: f64,
    pub phase: String,
    pub activity: String,
    pub has_account_name: bool,
    pub reserved_siege: bool,
    pub cleanup_reason_trade_meeting: bool,
    pub player_invite_pending: bool,
    pub has_party: bool,
    pub has_encounter: bool,
    pub encounter_pending: bool,
    pub cold_pvp_combat: bool,
    pub cold_pvp_until: f64,
    pub const_party_session: bool,
    pub has_travel_run: bool,
    pub travel_arrival_activity: Option<String>,
    pub travel_method_gatekeeper: bool,
    pub has_mammon_return: bool,
    pub has_craft_shop: bool,
    pub activation_pending: bool,
    pub clan_leader_invite: bool,
    pub const_party: bool,
    pub interrupt_background_activity: bool,
    pub pk_encounter: bool,
    pub has_siege_rally_placement: bool,
}

#[napi(object)]
pub struct JsActivationPreGateOut {
    pub action: String,
    pub reason: String,
    pub use_reserved: bool,
    pub include_state: bool,
    pub solo_only: bool,
    pub player_invite: bool,
    pub walker: bool,
    pub leaves_trip: bool,
    pub rallying: bool,
    pub mammon_visit: bool,
    pub need_craft_shop: bool,
    pub road_from_landing: bool,
}

#[napi]
pub fn bot_pop_ao_activation_pre_gate(input: JsActivationPreGateIn) -> JsActivationPreGateOut {
    let out = activation_pre_gate(&ActivationPreGateInput {
        reason: input.reason,
        now: input.now,
        phase: input.phase,
        activity: input.activity,
        has_account_name: input.has_account_name,
        reserved_siege: input.reserved_siege,
        cleanup_reason_trade_meeting: input.cleanup_reason_trade_meeting,
        player_invite_pending: input.player_invite_pending,
        has_party: input.has_party,
        has_encounter: input.has_encounter,
        encounter_pending: input.encounter_pending,
        cold_pvp_combat: input.cold_pvp_combat,
        cold_pvp_until: input.cold_pvp_until,
        const_party_session: input.const_party_session,
        has_travel_run: input.has_travel_run,
        travel_arrival_activity: input.travel_arrival_activity,
        travel_method_gatekeeper: input.travel_method_gatekeeper,
        has_mammon_return: input.has_mammon_return,
        has_craft_shop: input.has_craft_shop,
        activation_pending: input.activation_pending,
        clan_leader_invite: input.clan_leader_invite,
        const_party: input.const_party,
        interrupt_background_activity: input.interrupt_background_activity,
        pk_encounter: input.pk_encounter,
        has_siege_rally_placement: input.has_siege_rally_placement,
    });
    JsActivationPreGateOut {
        action: match out.action {
            PreGateAction::Proceed => "proceed",
            PreGateAction::Refuse => "refuse",
            PreGateAction::Fail => "fail",
            PreGateAction::DelegatePvp => "delegate_pvp",
            PreGateAction::DelegateParty => "delegate_party",
        }
        .to_string(),
        reason: out.reason.to_string(),
        use_reserved: out.use_reserved,
        include_state: out.include_state,
        solo_only: out.solo_only,
        player_invite: out.player_invite,
        walker: out.walker,
        leaves_trip: out.leaves_trip,
        rallying: out.rallying,
        mammon_visit: out.mammon_visit,
        need_craft_shop: out.need_craft_shop,
        road_from_landing: out.road_from_landing,
    }
}

#[napi(object)]
pub struct JsActivationPostGateIn {
    pub reason: String,
    pub now: f64,
    pub current_activity: String,
    pub reserved_siege: bool,
    pub cleanup_reason_trade_meeting: bool,
    pub has_party: bool,
    pub solo_only: bool,
    pub player_invite: bool,
    pub has_encounter: bool,
    pub encounter_pending: bool,
    pub cold_pvp_combat: bool,
    pub cold_pvp_until: f64,
    pub has_travel_run: bool,
    pub travel_arrival_activity: Option<String>,
    pub walker: bool,
    pub leaves_trip: bool,
    pub rallying: bool,
    pub mammon_visit: bool,
    pub has_craft_shop: bool,
    pub has_mammon_return: bool,
    pub has_siege_supply_prep: bool,
    pub interrupt_background_activity: bool,
    pub recover_on_activation: bool,
    pub ready_on_activation: bool,
    pub force_near_player: bool,
}

#[napi(object)]
pub struct JsActivationPostGateOut {
    pub ok: bool,
    pub refusal_reason: Option<String>,
    pub party_refusal: bool,
    pub build_walk_to: bool,
    pub check_economy_decision: bool,
    pub clear_siege_supply: bool,
    pub reset_travel_to_hunting: bool,
    pub plan: String,
    pub ready_on_activation: bool,
    pub keep_store_location: bool,
    pub population_location_policy: String,
}

#[napi]
pub fn bot_pop_ao_activation_post_gate(input: JsActivationPostGateIn) -> JsActivationPostGateOut {
    let out = activation_post_gate(&ActivationPostGateInput {
        reason: input.reason,
        now: input.now,
        current_activity: input.current_activity,
        reserved_siege: input.reserved_siege,
        cleanup_reason_trade_meeting: input.cleanup_reason_trade_meeting,
        has_party: input.has_party,
        solo_only: input.solo_only,
        player_invite: input.player_invite,
        has_encounter: input.has_encounter,
        encounter_pending: input.encounter_pending,
        cold_pvp_combat: input.cold_pvp_combat,
        cold_pvp_until: input.cold_pvp_until,
        has_travel_run: input.has_travel_run,
        travel_arrival_activity: input.travel_arrival_activity,
        walker: input.walker,
        leaves_trip: input.leaves_trip,
        rallying: input.rallying,
        mammon_visit: input.mammon_visit,
        has_craft_shop: input.has_craft_shop,
        has_mammon_return: input.has_mammon_return,
        has_siege_supply_prep: input.has_siege_supply_prep,
        interrupt_background_activity: input.interrupt_background_activity,
        recover_on_activation: input.recover_on_activation,
        ready_on_activation: input.ready_on_activation,
        force_near_player: input.force_near_player,
    });
    JsActivationPostGateOut {
        ok: out.ok,
        refusal_reason: out.refusal_reason.map(|s| s.to_string()),
        party_refusal: out.party_refusal,
        build_walk_to: out.build_walk_to,
        check_economy_decision: out.check_economy_decision,
        clear_siege_supply: out.clear_siege_supply,
        reset_travel_to_hunting: out.reset_travel_to_hunting,
        plan: out.plan.to_string(),
        ready_on_activation: out.ready_on_activation,
        keep_store_location: out.keep_store_location,
        population_location_policy: out.population_location_policy.to_string(),
    }
}

// ============================================================================
// 2. LifecycleSafetySweep Bindings
// ============================================================================

#[inline]
fn opt_f64_to_i64(v: Option<f64>) -> Option<i64> {
    v.filter(|x| x.is_finite()).map(|x| x as i64)
}

#[inline]
fn f64_to_i64(v: f64) -> i64 {
    if v.is_finite() {
        v as i64
    } else {
        -1
    }
}

#[inline]
fn f64_to_gen(v: f64) -> u64 {
    if v.is_finite() && v >= 0.0 {
        v as u64
    } else {
        0
    }
}

#[napi(object)]
#[derive(Clone)]
pub struct JsSafetyCheckpoint {
    pub character_id: Option<f64>,
    pub phase: Option<String>,
    pub activity: Option<String>,
    pub simulation_revision: Option<f64>,
    pub activity_started_at: Option<f64>,
    pub next_resolve_at: Option<f64>,
    pub last_resolved_at: Option<f64>,
    pub last_hot_at: Option<f64>,
    pub updated_at: Option<f64>,
}

fn to_core_checkpoint(c: JsSafetyCheckpoint) -> SafetyCheckpoint {
    SafetyCheckpoint {
        character_id: opt_f64_to_i64(c.character_id),
        phase: c.phase,
        activity: c.activity,
        simulation_revision: opt_f64_to_i64(c.simulation_revision),
        activity_started_at: opt_f64_to_i64(c.activity_started_at),
        next_resolve_at: opt_f64_to_i64(c.next_resolve_at),
        last_resolved_at: opt_f64_to_i64(c.last_resolved_at),
        last_hot_at: opt_f64_to_i64(c.last_hot_at),
        updated_at: opt_f64_to_i64(c.updated_at),
    }
}

fn to_js_checkpoint(c: SafetyCheckpoint) -> JsSafetyCheckpoint {
    JsSafetyCheckpoint {
        character_id: c.character_id.map(|v| v as f64),
        phase: c.phase,
        activity: c.activity,
        simulation_revision: c.simulation_revision.map(|v| v as f64),
        activity_started_at: c.activity_started_at.map(|v| v as f64),
        next_resolve_at: c.next_resolve_at.map(|v| v as f64),
        last_resolved_at: c.last_resolved_at.map(|v| v as f64),
        last_hot_at: c.last_hot_at.map(|v| v as f64),
        updated_at: c.updated_at.map(|v| v as f64),
    }
}

#[napi(object)]
pub struct JsSweepMetricsOut {
    pub completed_cycles: f64,
    pub pages: f64,
    pub inspected: f64,
    pub deferred: f64,
    pub state_repair_attempts: f64,
    pub errors: f64,
}

#[napi(object)]
pub struct JsSafetyCursorOut {
    pub after_id: f64,
    pub high_water_id: Option<f64>,
}

#[napi(object)]
pub struct JsPulseBeginOut {
    pub action: String,
    pub generation: f64,
    pub budget_ms: f64,
}

#[napi(object)]
pub struct JsPresenceReceiptIn {
    pub character_id: f64,
    pub checkpoint: JsSafetyCheckpoint,
    pub worker_version: f64,
    pub uncovered_reason: Option<String>,
}

#[napi(object)]
pub struct JsReviewCandidateIn {
    pub row_index: u32,
    pub checkpoint: Option<JsSafetyCheckpoint>,
}

#[napi(object)]
pub struct JsReviewActionOut {
    pub row_index: u32,
    pub kind: String,
    pub expected_worker_version: f64,
    pub checkpoint: JsSafetyCheckpoint,
}

#[napi(object)]
pub struct JsFinishPageOut {
    pub done: bool,
    pub deltas: Option<Vec<f64>>,
    pub next_at: Option<f64>,
}

#[napi(object)]
pub struct JsSweepSnapshotOut {
    pub running: bool,
    pub next_at: Option<f64>,
    pub cursor: Option<JsSafetyCursorOut>,
    pub phase: Option<String>,
    pub waiting: bool,
    pub metrics: JsSweepMetricsOut,
}

#[napi]
pub struct BotPopAoSafetySweep {
    inner: SafetySweepMachine,
}

#[napi]
impl BotPopAoSafetySweep {
    #[napi(constructor)]
    pub fn new(
        retry_ms: f64,
        budget_ms: f64,
        page_bytes: f64,
        instance_id: Option<String>,
    ) -> Self {
        let inst = instance_id
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                format!(
                    "napi-{}",
                    NEXT_SWEEP_INSTANCE_ID.fetch_add(1, Ordering::Relaxed)
                )
            });
        Self {
            inner: SafetySweepMachine::new(retry_ms, budget_ms, page_bytes, inst),
        }
    }

    #[napi]
    pub fn is_running(&self) -> bool {
        self.inner.is_running()
    }

    #[napi]
    pub fn metrics(&self) -> JsSweepMetricsOut {
        let m = self.inner.metrics();
        JsSweepMetricsOut {
            completed_cycles: m.completed_cycles as f64,
            pages: m.pages as f64,
            inspected: m.inspected as f64,
            deferred: m.deferred as f64,
            state_repair_attempts: m.state_repair_attempts as f64,
            errors: m.errors as f64,
        }
    }

    #[napi]
    pub fn start(&mut self, now: f64) -> bool {
        self.inner.start(now)
    }

    #[napi]
    pub fn rollback_start(&mut self) {
        self.inner.rollback_start();
    }

    #[napi]
    pub fn stop(&mut self) -> bool {
        self.inner.stop()
    }

    #[napi]
    pub fn is_current(&self, cycle_gen: f64, active: bool, registry_started: bool) -> bool {
        self.inner
            .is_current(f64_to_gen(cycle_gen), active, registry_started)
    }

    #[napi]
    pub fn pulse_begin(
        &mut self,
        timestamp: f64,
        active: bool,
        registry_started: bool,
        in_flight: bool,
        totals_at_start: Vec<f64>,
    ) -> JsPulseBeginOut {
        let totals = [
            totals_at_start.first().copied().unwrap_or(0.0),
            totals_at_start.get(1).copied().unwrap_or(0.0),
            totals_at_start.get(2).copied().unwrap_or(0.0),
        ];
        match self.inner.pulse_begin(
            timestamp,
            active,
            registry_started,
            in_flight,
            totals,
        ) {
            PulseBeginOutcome::Noop => JsPulseBeginOut {
                action: "noop".to_string(),
                generation: 0.0,
                budget_ms: 0.0,
            },
            PulseBeginOutcome::Stop => JsPulseBeginOut {
                action: "stop".to_string(),
                generation: 0.0,
                budget_ms: 0.0,
            },
            PulseBeginOutcome::Admit {
                generation,
                budget_ms,
            } => JsPulseBeginOut {
                action: "admit".to_string(),
                generation: generation as f64,
                budget_ms,
            },
        }
    }

    #[napi]
    pub fn on_step_error(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        now: f64,
        diag: bool,
    ) -> bool {
        self.inner
            .on_step_error(f64_to_gen(cycle_gen), active, registry_started, now, diag)
    }

    #[napi]
    pub fn step_phase(
        &self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
    ) -> Option<String> {
        self.inner
            .step_phase(f64_to_gen(cycle_gen), active, registry_started)
            .map(|s| s.to_string())
    }

    #[napi]
    pub fn read_cursor(
        &self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
    ) -> Option<JsSafetyCursorOut> {
        self.inner
            .read_cursor(f64_to_gen(cycle_gen), active, registry_started)
            .map(|c| JsSafetyCursorOut {
                after_id: c.after_id,
                high_water_id: c.high_water_id,
            })
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn on_page_read(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        rows_len: u32,
        after_id: f64,
        high_water_id: Option<f64>,
        done: bool,
        diag: bool,
    ) -> bool {
        self.inner.on_page_read(
            f64_to_gen(cycle_gen),
            active,
            registry_started,
            rows_len as usize,
            after_id,
            high_water_id,
            done,
            diag,
        )
    }

    #[napi]
    pub fn on_probe(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        deferred_count: u32,
        diag: bool,
    ) -> bool {
        self.inner.on_probe(
            f64_to_gen(cycle_gen),
            active,
            registry_started,
            deferred_count as u64,
            diag,
        )
    }

    #[napi]
    pub fn reset_to_probe(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
    ) -> bool {
        self.inner
            .reset_to_probe(f64_to_gen(cycle_gen), active, registry_started)
    }

    #[napi]
    pub fn begin_request(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        worker_epoch: String,
    ) -> bool {
        self.inner.begin_request(
            f64_to_gen(cycle_gen),
            active,
            registry_started,
            worker_epoch,
        )
    }

    #[napi]
    pub fn end_request(&mut self, cycle_gen: f64, active: bool, registry_started: bool) -> bool {
        self.inner
            .end_request(f64_to_gen(cycle_gen), active, registry_started)
    }

    #[napi]
    pub fn on_request_ok(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        worker_matches: bool,
        reply_ok: bool,
        now: f64,
    ) -> String {
        match self.inner.on_request_ok(
            f64_to_gen(cycle_gen),
            active,
            registry_started,
            worker_matches,
            reply_ok,
            now,
        ) {
            RequestOkOutcome::Ignore => "ignore",
            RequestOkOutcome::Retry => "retry",
            RequestOkOutcome::Accepted => "accepted",
        }
        .to_string()
    }

    #[napi]
    pub fn on_request_error(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        now: f64,
        diag: bool,
    ) -> bool {
        self.inner
            .on_request_error(f64_to_gen(cycle_gen), active, registry_started, now, diag)
    }

    #[napi]
    pub fn on_presence_reply(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        worker_epoch: String,
        base_bytes: f64,
        receipts: Vec<JsPresenceReceiptIn>,
    ) -> bool {
        let mapped: Vec<PresenceReceipt> = receipts
            .into_iter()
            .map(|r| {
                let uncovered = match r.uncovered_reason.as_deref() {
                    Some("local_coverage_missing") => UncoveredKind::LocalCoverageMissing,
                    Some("missing_state") => UncoveredKind::MissingState,
                    _ => UncoveredKind::None,
                };
                PresenceReceipt {
                    character_id: f64_to_i64(r.character_id),
                    checkpoint: to_core_checkpoint(r.checkpoint),
                    worker_version: f64_to_i64(r.worker_version),
                    uncovered,
                }
            })
            .collect();
        self.inner.on_presence_reply(
            f64_to_gen(cycle_gen),
            active,
            registry_started,
            worker_epoch,
            base_bytes,
            mapped,
        )
    }

    #[napi]
    pub fn review_index(&self, cycle_gen: f64, active: bool, registry_started: bool) -> u32 {
        self.inner
            .review_index(f64_to_gen(cycle_gen), active, registry_started) as u32
    }

    #[napi]
    pub fn review_batch(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        candidates: Vec<JsReviewCandidateIn>,
    ) -> Option<Vec<JsReviewActionOut>> {
        let mapped: Vec<ReviewCandidate> = candidates
            .into_iter()
            .map(|c| ReviewCandidate {
                row_index: c.row_index as usize,
                checkpoint: c.checkpoint.map(to_core_checkpoint),
            })
            .collect();
        self.inner
            .review_batch(f64_to_gen(cycle_gen), active, registry_started, &mapped)
            .map(|actions| {
                actions
                    .into_iter()
                    .map(|a| JsReviewActionOut {
                        row_index: a.row_index as u32,
                        kind: match a.kind {
                            EdgeKind::Orphan => "orphan",
                            EdgeKind::State => "state",
                        }
                        .to_string(),
                        expected_worker_version: a.expected_worker_version as f64,
                        checkpoint: to_js_checkpoint(a.checkpoint),
                    })
                    .collect()
            })
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn commit_review_edge(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        kind: String,
        checkpoint: JsSafetyCheckpoint,
        expected_worker_version: f64,
        base_edge_bytes: f64,
        diag: bool,
    ) -> Option<String> {
        let edge_kind = match kind.as_str() {
            "state" => EdgeKind::State,
            "orphan" => EdgeKind::Orphan,
            _ => return None,
        };
        let core_cp = to_core_checkpoint(checkpoint);
        self.inner.commit_review_edge(
            f64_to_gen(cycle_gen),
            active,
            registry_started,
            edge_kind,
            &core_cp,
            f64_to_i64(expected_worker_version),
            base_edge_bytes,
            diag,
        )
    }

    #[napi]
    pub fn end_review_slice(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        next_review_index: u32,
    ) -> bool {
        self.inner.end_review_slice(
            f64_to_gen(cycle_gen),
            active,
            registry_started,
            next_review_index as usize,
        )
    }

    #[napi]
    pub fn record_deferred(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        diag: bool,
    ) {
        self.inner
            .record_deferred(f64_to_gen(cycle_gen), active, registry_started, diag);
    }

    #[napi]
    pub fn record_state_repair_attempt(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        diag: bool,
    ) {
        self.inner.record_state_repair_attempt(
            f64_to_gen(cycle_gen),
            active,
            registry_started,
            diag,
        );
    }

    #[napi]
    pub fn finish_page(
        &mut self,
        cycle_gen: f64,
        active: bool,
        registry_started: bool,
        totals: Vec<f64>,
        diag: bool,
    ) -> Option<JsFinishPageOut> {
        let arr = [
            totals.first().copied().unwrap_or(0.0),
            totals.get(1).copied().unwrap_or(0.0),
            totals.get(2).copied().unwrap_or(0.0),
        ];
        self.inner
            .finish_page(
                f64_to_gen(cycle_gen),
                active,
                registry_started,
                arr,
                diag,
            )
            .map(|out| JsFinishPageOut {
                done: out.deltas.is_some(),
                deltas: out.deltas.map(|d| d.to_vec()),
                next_at: out.next_at,
            })
    }

    #[napi]
    pub fn snapshot(&self) -> JsSweepSnapshotOut {
        let s = self.inner.snapshot();
        JsSweepSnapshotOut {
            running: s.running,
            next_at: s.next_at,
            cursor: s.cursor.map(|c| JsSafetyCursorOut {
                after_id: c.after_id,
                high_water_id: c.high_water_id,
            }),
            phase: s.phase.map(|p| p.to_string()),
            waiting: s.waiting,
            metrics: JsSweepMetricsOut {
                completed_cycles: s.metrics.completed_cycles as f64,
                pages: s.metrics.pages as f64,
                inspected: s.metrics.inspected as f64,
                deferred: s.metrics.deferred as f64,
                state_repair_attempts: s.metrics.state_repair_attempts as f64,
                errors: s.metrics.errors as f64,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_safety_checkpoint_preserves_none_and_non_finite_without_minus_one() {
        let js_in = JsSafetyCheckpoint {
            character_id: Some(42.0),
            phase: Some("cold".to_string()),
            activity: Some("hunting".to_string()),
            simulation_revision: Some(f64::NAN),
            activity_started_at: None,
            next_resolve_at: Some(f64::INFINITY),
            last_resolved_at: Some(0.0),
            last_hot_at: Some(123.0),
            updated_at: Some(456.0),
        };
        let core_cp = to_core_checkpoint(js_in);
        assert_eq!(core_cp.character_id, Some(42));
        assert_eq!(core_cp.simulation_revision, None);
        assert_eq!(core_cp.activity_started_at, None);
        assert_eq!(core_cp.next_resolve_at, None);
        assert_eq!(core_cp.last_resolved_at, Some(0));

        let js_out = to_js_checkpoint(core_cp);
        assert_eq!(js_out.character_id, Some(42.0));
        assert_eq!(js_out.simulation_revision, None);
        assert_eq!(js_out.activity_started_at, None);
        assert_eq!(js_out.next_resolve_at, None);
        assert_eq!(js_out.last_resolved_at, Some(0.0));
        assert_eq!(js_out.last_hot_at, Some(123.0));
        assert_eq!(js_out.updated_at, Some(456.0));
    }
}
