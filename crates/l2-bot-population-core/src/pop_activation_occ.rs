//! Pure domain kernels for `HotActivation` and `LifecycleSafetySweep`.
//!
//! Zero external dependencies, zero `napi` dependencies, `#![forbid(unsafe_code)]`,
//! deterministic across platforms, and safe for `worker_threads`.

use std::collections::HashMap;

// ============================================================================
// 1. HotActivation Domain Kernels
// ============================================================================

#[derive(Debug, Clone)]
pub struct ActivationPreGateInput {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreGateAction {
    Proceed,
    Refuse,
    Fail,
    DelegatePvp,
    DelegateParty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationPreGateOutput {
    pub action: PreGateAction,
    pub reason: &'static str,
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

#[derive(Debug, Clone)]
pub struct ActivationPostGateInput {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationPostGateOutput {
    pub ok: bool,
    pub refusal_reason: Option<&'static str>,
    pub party_refusal: bool,
    pub build_walk_to: bool,
    pub check_economy_decision: bool,
    pub clear_siege_supply: bool,
    pub reset_travel_to_hunting: bool,
    pub plan: &'static str,
    pub ready_on_activation: bool,
    pub keep_store_location: bool,
    pub population_location_policy: &'static str,
}

#[inline]
fn is_on_road(activity: &str, has_travel_run: bool, travel_arrival_activity: Option<&str>) -> bool {
    if activity != "traveling" || !has_travel_run {
        return false;
    }
    match travel_arrival_activity {
        Some(s) if !s.is_empty() => s == "hunting",
        _ => true,
    }
}

pub fn activation_plan(
    activity: Option<&str>,
    mammon_return: bool,
    recover_on_activation: bool,
    ready_on_activation: bool,
) -> &'static str {
    let act = match activity {
        Some(s) if !s.is_empty() => s,
        _ => "hunting",
    };
    if recover_on_activation || (ready_on_activation && (act == "dead" || act == "resting")) {
        return "hunting";
    }
    if act == "dead" || act == "resting" {
        return "resting";
    }
    if act == "crafting" && mammon_return {
        return "shopping";
    }
    if act == "crafting" {
        return "merchant";
    }
    match act {
        "hunting" => "hunting",
        "resting" => "resting",
        "shopping" => "shopping",
        "merchant" => "merchant",
        "pk_hunting" => "pk_hunting",
        _ => "hunting",
    }
}

pub fn activation_pre_gate(input: &ActivationPreGateInput) -> ActivationPreGateOutput {
    let refuse = |reason: &'static str, use_reserved: bool| ActivationPreGateOutput {
        action: PreGateAction::Refuse,
        reason,
        use_reserved,
        include_state: true,
        solo_only: false,
        player_invite: false,
        walker: false,
        leaves_trip: false,
        rallying: false,
        mammon_visit: false,
        need_craft_shop: false,
        road_from_landing: false,
    };
    let fail = |reason: &'static str, include_state: bool| ActivationPreGateOutput {
        action: PreGateAction::Fail,
        reason,
        use_reserved: false,
        include_state,
        solo_only: false,
        player_invite: false,
        walker: false,
        leaves_trip: false,
        rallying: false,
        mammon_visit: false,
        need_craft_shop: false,
        road_from_landing: false,
    };

    if input.reason != "castle_siege" && input.reserved_siege {
        return refuse("siege_supply_reserved", true);
    }
    if input.cleanup_reason_trade_meeting {
        return refuse("party_meeting_trip", false);
    }
    if input.player_invite_pending && !input.clan_leader_invite {
        return fail("player_invite_pending", true);
    }

    let player_invite = input.reason == "remote_invite" || input.reason == "party_invite";
    let solo_only = player_invite || input.reason == "clan_ambition";
    if solo_only && input.has_party {
        return fail("already_grouped", true);
    }

    if input.has_encounter {
        if input.reason == "clan_ambition" {
            let reason = if input.encounter_pending {
                "encounter_transition_pending"
            } else {
                "encounter_not_ready"
            };
            return fail(reason, true);
        }
        return ActivationPreGateOutput {
            action: PreGateAction::DelegatePvp,
            reason: "",
            use_reserved: false,
            include_state: false,
            solo_only,
            player_invite,
            walker: false,
            leaves_trip: false,
            rallying: false,
            mammon_visit: false,
            need_craft_shop: false,
            road_from_landing: false,
        };
    }

    if input.cold_pvp_combat && input.cold_pvp_until > input.now {
        return fail("cold_pvp_settling", false);
    }

    if input.phase == "hot"
        && !input.clan_leader_invite
        && !(input.const_party && input.const_party_session)
    {
        return fail("already_hot", true);
    }

    if input.has_party && !input.interrupt_background_activity && !solo_only {
        return ActivationPreGateOutput {
            action: PreGateAction::DelegateParty,
            reason: "",
            use_reserved: false,
            include_state: false,
            solo_only,
            player_invite,
            walker: false,
            leaves_trip: false,
            rallying: false,
            mammon_visit: false,
            need_craft_shop: false,
            road_from_landing: false,
        };
    }

    if input.activity == "pk_hunting"
        && !input.pk_encounter
        && !input.interrupt_background_activity
    {
        return fail("pk_encounter_only", true);
    }

    let on_road = is_on_road(
        &input.activity,
        input.has_travel_run,
        input.travel_arrival_activity.as_deref(),
    );
    let walker = input.reason == "near_player" && on_road;
    let invite_breaks_trip = matches!(
        input.reason.as_str(),
        "remote_invite" | "party_invite" | "remote_chat_come"
    ) && input.activity == "traveling";
    let leaves_trip = walker || input.interrupt_background_activity || invite_breaks_trip;

    if input.activity == "traveling" && !leaves_trip {
        return refuse("in_transit", false);
    }
    if !input.has_account_name {
        return fail("missing_account", true);
    }
    if input.activation_pending {
        return fail("activation_pending", true);
    }

    let rallying = input.reason == "castle_siege" && input.has_siege_rally_placement;
    let mammon_visit = !rallying && input.activity == "crafting" && input.has_mammon_return;
    let need_craft_shop =
        !rallying && input.activity == "crafting" && !mammon_visit && input.has_craft_shop;
    let road_from_landing = walker && input.travel_method_gatekeeper;

    ActivationPreGateOutput {
        action: PreGateAction::Proceed,
        reason: "",
        use_reserved: false,
        include_state: false,
        solo_only,
        player_invite,
        walker,
        leaves_trip,
        rallying,
        mammon_visit,
        need_craft_shop,
        road_from_landing,
    }
}

pub fn activation_post_gate(input: &ActivationPostGateInput) -> ActivationPostGateOutput {
    let fail = |reason: &'static str, party_refusal: bool| ActivationPostGateOutput {
        ok: false,
        refusal_reason: Some(reason),
        party_refusal,
        build_walk_to: false,
        check_economy_decision: false,
        clear_siege_supply: false,
        reset_travel_to_hunting: false,
        plan: "hunting",
        ready_on_activation: false,
        keep_store_location: false,
        population_location_policy: "return",
    };

    if input.reason != "castle_siege" && input.reserved_siege {
        return fail("siege_supply_reserved", false);
    }
    if input.cleanup_reason_trade_meeting {
        return fail("party_meeting_trip", false);
    }
    if input.solo_only && input.has_party {
        return fail("already_grouped", true);
    }
    if input.reason == "clan_ambition" {
        if input.has_encounter {
            let reason = if input.encounter_pending {
                "encounter_transition_pending"
            } else {
                "encounter_not_ready"
            };
            return fail(reason, false);
        }
        if input.cold_pvp_combat && input.cold_pvp_until > input.now {
            return fail("cold_pvp_settling", false);
        }
    }

    let on_road = is_on_road(
        &input.current_activity,
        input.has_travel_run,
        input.travel_arrival_activity.as_deref(),
    );
    if input.current_activity == "traveling"
        && if input.walker {
            !on_road
        } else {
            !input.leaves_trip
        }
    {
        return fail("in_transit", false);
    }

    let build_walk_to = input.walker && on_road;
    let check_economy_decision =
        !input.leaves_trip && !input.player_invite && !input.interrupt_background_activity;
    let clear_siege_supply = input.rallying && input.has_siege_supply_prep;
    let reset_travel_to_hunting = input.leaves_trip
        && (matches!(input.current_activity.as_str(), "traveling" | "pk_hunting")
            || (input.rallying
                && matches!(
                    input.current_activity.as_str(),
                    "crafting" | "merchant" | "shopping"
                )));
    let effective_activity = if reset_travel_to_hunting {
        "hunting"
    } else {
        input.current_activity.as_str()
    };
    let plan = activation_plan(
        Some(effective_activity),
        input.has_mammon_return,
        input.recover_on_activation,
        input.ready_on_activation,
    );
    let ready_on_activation =
        !input.has_craft_shop && (input.ready_on_activation || input.recover_on_activation);
    let keep_store_location = input.has_craft_shop || input.mammon_visit;
    let population_location_policy = if input.reason == "near_player" && !input.force_near_player {
        "physical"
    } else {
        "return"
    };

    ActivationPostGateOutput {
        ok: true,
        refusal_reason: None,
        party_refusal: false,
        build_walk_to,
        check_economy_decision,
        clear_siege_supply,
        reset_travel_to_hunting,
        plan,
        ready_on_activation,
        keep_store_location,
        population_location_policy,
    }
}

// ============================================================================
// 2. LifecycleSafetySweep State Machine & Policy Kernel
// ============================================================================

pub const SAFETY_INTERVAL_MS: f64 = 30.0 * 60_000.0;
pub const SAFETY_PAGE_LIMIT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyCheckpoint {
    pub character_id: i64,
    pub phase: String,
    pub activity: String,
    pub simulation_revision: i64,
    pub activity_started_at: i64,
    pub next_resolve_at: i64,
    pub last_resolved_at: i64,
    pub last_hot_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepPhase {
    Read,
    Probe,
    Presence,
    Review,
    Repair,
}

impl SweepPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            SweepPhase::Read => "read",
            SweepPhase::Probe => "probe",
            SweepPhase::Presence => "presence",
            SweepPhase::Review => "review",
            SweepPhase::Repair => "repair",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    Orphan,
    State,
}

impl EdgeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EdgeKind::Orphan => "orphan",
            EdgeKind::State => "state",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UncoveredKind {
    None,
    LocalCoverageMissing,
    MissingState,
}

#[derive(Debug, Clone)]
pub struct PresenceReceipt {
    pub character_id: i64,
    pub checkpoint: SafetyCheckpoint,
    pub worker_version: i64,
    pub uncovered: UncoveredKind,
}

#[derive(Debug, Clone)]
struct EdgeIdentity {
    id: String,
    kind: EdgeKind,
    checkpoint: SafetyCheckpoint,
    epoch: String,
    worker_version: i64,
}

#[derive(Debug, Clone, Default)]
pub struct SweepMetrics {
    pub completed_cycles: u64,
    pub pages: u64,
    pub inspected: u64,
    pub deferred: u64,
    pub state_repair_attempts: u64,
    pub errors: u64,
}

#[derive(Debug, Clone)]
pub struct SafetyCursor {
    pub after_id: f64,
    pub high_water_id: Option<f64>,
}

#[derive(Debug, Clone)]
struct SweepCycle {
    generation: u64,
    started_at: f64,
    after_id: f64,
    high_water_id: Option<f64>,
    phase: SweepPhase,
    waiting: bool,
    retry_at: f64,
    totals_at_start: [f64; 3],
    worker_epoch: Option<String>,
    base_bytes: f64,
    review_index: usize,
    page_len: usize,
    page_next_after_id: f64,
    page_next_high_water_id: Option<f64>,
    page_done: bool,
    edge_identities: HashMap<i64, EdgeIdentity>,
    receipts: HashMap<i64, PresenceReceipt>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PulseBeginOutcome {
    Noop,
    Stop,
    Admit { generation: u64, budget_ms: f64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestOkOutcome {
    Ignore,
    Retry,
    Accepted,
}

#[derive(Debug, Clone)]
pub struct ReviewCandidate {
    pub row_index: usize,
    pub checkpoint: Option<SafetyCheckpoint>,
}

#[derive(Debug, Clone)]
pub struct ReviewAction {
    pub row_index: usize,
    pub kind: EdgeKind,
    pub edge_id: String,
    pub expected_worker_version: i64,
    pub checkpoint: SafetyCheckpoint,
}

#[derive(Debug, Clone)]
pub struct SweepSnapshot {
    pub running: bool,
    pub next_at: Option<f64>,
    pub cursor: Option<SafetyCursor>,
    pub phase: Option<&'static str>,
    pub waiting: bool,
    pub metrics: SweepMetrics,
}

#[derive(Debug, Clone)]
pub struct SafetySweepMachine {
    retry_ms: f64,
    budget_ms: f64,
    page_bytes: f64,
    running: bool,
    generation: u64,
    next_at: Option<f64>,
    next_edge_seq: u64,
    metrics: SweepMetrics,
    cycle: Option<SweepCycle>,
}

impl SafetySweepMachine {
    pub fn new(retry_ms: f64, budget_ms: f64, page_bytes: f64) -> Self {
        let retry_ms = if retry_ms.is_nan() || retry_ms == 0.0 {
            1000.0
        } else {
            crate::js_max(50.0, retry_ms)
        };
        let budget_ms = if budget_ms.is_nan() || budget_ms == 0.0 {
            12.0
        } else {
            crate::js_max(1.0, budget_ms)
        };
        let page_bytes = if page_bytes.is_finite() && page_bytes > 0.0 {
            page_bytes
        } else {
            240.0 * 1024.0
        };
        Self {
            retry_ms,
            budget_ms,
            page_bytes,
            running: false,
            generation: 0,
            next_at: None,
            next_edge_seq: 0,
            metrics: SweepMetrics::default(),
            cycle: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn metrics(&self) -> &SweepMetrics {
        &self.metrics
    }

    pub fn start(&mut self, now: f64) -> bool {
        if self.running {
            return false;
        }
        self.running = true;
        self.generation += 1;
        self.next_at = Some(now + SAFETY_INTERVAL_MS);
        true
    }

    pub fn rollback_start(&mut self) {
        self.running = false;
        self.generation += 1;
    }

    pub fn stop(&mut self) -> bool {
        if !self.running {
            return false;
        }
        self.running = false;
        self.generation += 1;
        self.cycle = None;
        true
    }

    pub fn is_current(&self, cycle_gen: u64, active: bool, registry_started: bool) -> bool {
        self.running
            && active
            && registry_started
            && cycle_gen == self.generation
            && self
                .cycle
                .as_ref()
                .is_some_and(|c| c.generation == cycle_gen)
    }

    pub fn pulse_begin(
        &mut self,
        timestamp: f64,
        active: bool,
        registry_started: bool,
        in_flight: bool,
        totals_at_start: [f64; 3],
    ) -> PulseBeginOutcome {
        if !self.running {
            return PulseBeginOutcome::Noop;
        }
        if !active || !registry_started {
            self.stop();
            return PulseBeginOutcome::Stop;
        }
        if in_flight {
            return PulseBeginOutcome::Noop;
        }
        if let Some(ref c) = self.cycle {
            if c.waiting || timestamp < c.retry_at {
                return PulseBeginOutcome::Noop;
            }
            return PulseBeginOutcome::Admit {
                generation: c.generation,
                budget_ms: self.budget_ms,
            };
        }
        if self.next_at.is_some_and(|next| timestamp < next) {
            return PulseBeginOutcome::Noop;
        }
        let gen = self.generation;
        self.cycle = Some(SweepCycle {
            generation: gen,
            started_at: timestamp,
            after_id: 0.0,
            high_water_id: None,
            phase: SweepPhase::Read,
            waiting: false,
            retry_at: 0.0,
            totals_at_start,
            worker_epoch: None,
            base_bytes: 0.0,
            review_index: 0,
            page_len: 0,
            page_next_after_id: 0.0,
            page_next_high_water_id: None,
            page_done: false,
            edge_identities: HashMap::new(),
            receipts: HashMap::new(),
        });
        PulseBeginOutcome::Admit {
            generation: gen,
            budget_ms: self.budget_ms,
        }
    }

    pub fn on_step_error(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        now: f64,
        diag: bool,
    ) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) {
            return false;
        }
        if diag {
            self.metrics.errors += 1;
        }
        if let Some(ref mut c) = self.cycle {
            c.retry_at = now + self.retry_ms;
        }
        true
    }

    pub fn step_phase(
        &self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
    ) -> Option<&'static str> {
        if !self.is_current(cycle_gen, active, registry_started) {
            return None;
        }
        self.cycle.as_ref().map(|c| c.phase.as_str())
    }

    pub fn read_cursor(
        &self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
    ) -> Option<SafetyCursor> {
        if !self.is_current(cycle_gen, active, registry_started) {
            return None;
        }
        self.cycle.as_ref().map(|c| SafetyCursor {
            after_id: c.after_id,
            high_water_id: c.high_water_id,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_page_read(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        rows_len: usize,
        after_id: f64,
        high_water_id: Option<f64>,
        done: bool,
        diag: bool,
    ) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) || rows_len > SAFETY_PAGE_LIMIT {
            return false;
        }
        if let Some(ref mut c) = self.cycle {
            c.page_len = rows_len;
            c.page_next_after_id = after_id;
            c.page_next_high_water_id = high_water_id;
            c.page_done = done;
            c.phase = SweepPhase::Probe;
        }
        if diag {
            self.metrics.pages += 1;
            self.metrics.inspected += rows_len as u64;
        }
        true
    }

    pub fn on_probe(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        deferred_count: u64,
        diag: bool,
    ) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) {
            return false;
        }
        if diag {
            self.metrics.deferred += deferred_count;
        }
        if let Some(ref mut c) = self.cycle {
            c.phase = SweepPhase::Presence;
        }
        true
    }

    pub fn reset_to_probe(&mut self, cycle_gen: u64, active: bool, registry_started: bool) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) {
            return false;
        }
        if let Some(ref mut c) = self.cycle {
            c.phase = SweepPhase::Probe;
        }
        true
    }

    pub fn begin_request(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        worker_epoch: String,
    ) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) {
            return false;
        }
        if let Some(ref mut c) = self.cycle {
            c.worker_epoch = Some(worker_epoch);
            c.waiting = true;
        }
        true
    }

    pub fn end_request(&mut self, cycle_gen: u64, active: bool, registry_started: bool) {
        if self.is_current(cycle_gen, active, registry_started) {
            if let Some(ref mut c) = self.cycle {
                c.waiting = false;
            }
        }
    }

    pub fn on_request_ok(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        worker_matches: bool,
        reply_ok: bool,
        now: f64,
    ) -> RequestOkOutcome {
        if !self.is_current(cycle_gen, active, registry_started) {
            return RequestOkOutcome::Ignore;
        }
        if !worker_matches || !reply_ok {
            if let Some(ref mut c) = self.cycle {
                c.phase = SweepPhase::Probe;
                c.retry_at = now + self.retry_ms;
            }
            return RequestOkOutcome::Retry;
        }
        RequestOkOutcome::Accepted
    }

    pub fn on_request_error(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        now: f64,
        diag: bool,
    ) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) {
            return false;
        }
        if let Some(ref mut c) = self.cycle {
            c.phase = SweepPhase::Probe;
            c.retry_at = now + self.retry_ms;
        }
        if diag {
            self.metrics.errors += 1;
        }
        true
    }

    pub fn on_presence_reply(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        worker_epoch: String,
        base_bytes: f64,
        receipts: Vec<PresenceReceipt>,
    ) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) {
            return false;
        }
        if let Some(ref mut c) = self.cycle {
            c.receipts.clear();
            for receipt in receipts {
                c.receipts.insert(receipt.character_id, receipt);
            }
            c.worker_epoch = Some(worker_epoch);
            c.base_bytes = base_bytes;
            c.review_index = 0;
            c.phase = SweepPhase::Review;
        }
        true
    }

    pub fn review_index(&self, cycle_gen: u64, active: bool, registry_started: bool) -> usize {
        if !self.is_current(cycle_gen, active, registry_started) {
            return 0;
        }
        self.cycle.as_ref().map_or(0, |c| c.review_index)
    }

    fn edge_identity(
        cycle: &mut SweepCycle,
        next_seq: &mut u64,
        kind: EdgeKind,
        checkpoint: &SafetyCheckpoint,
        worker_version: i64,
    ) -> String {
        let epoch = cycle.worker_epoch.as_deref().unwrap_or("");
        if let Some(prev) = cycle.edge_identities.get(&checkpoint.character_id) {
            if prev.kind == kind
                && prev.epoch == epoch
                && prev.worker_version == worker_version
                && prev.checkpoint == *checkpoint
            {
                return prev.id.clone();
            }
        }
        *next_seq += 1;
        let id = format!("sweep:{}:{}:{}", cycle.generation, checkpoint.character_id, *next_seq);
        cycle.edge_identities.insert(
            checkpoint.character_id,
            EdgeIdentity {
                id: id.clone(),
                kind,
                checkpoint: checkpoint.clone(),
                epoch: epoch.to_string(),
                worker_version,
            },
        );
        id
    }

    pub fn review_batch(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        candidates: &[ReviewCandidate],
    ) -> Option<Vec<ReviewAction>> {
        if !self.is_current(cycle_gen, active, registry_started) {
            return None;
        }
        let next_seq = &mut self.next_edge_seq;
        let cycle = self.cycle.as_mut()?;
        let mut actions = Vec::new();
        for cand in candidates {
            let Some(ref cp) = cand.checkpoint else {
                continue;
            };
            if cp.phase != "cold" {
                continue;
            }
            let Some(receipt) = cycle.receipts.get(&cp.character_id).cloned() else {
                continue;
            };
            if receipt.checkpoint != *cp || receipt.worker_version < 0 {
                continue;
            }
            match receipt.uncovered {
                UncoveredKind::LocalCoverageMissing => {
                    let edge_id = Self::edge_identity(
                        cycle,
                        next_seq,
                        EdgeKind::Orphan,
                        cp,
                        receipt.worker_version,
                    );
                    actions.push(ReviewAction {
                        row_index: cand.row_index,
                        kind: EdgeKind::Orphan,
                        edge_id,
                        expected_worker_version: receipt.worker_version,
                        checkpoint: cp.clone(),
                    });
                }
                UncoveredKind::MissingState => {
                    let edge_id = Self::edge_identity(
                        cycle,
                        next_seq,
                        EdgeKind::State,
                        cp,
                        receipt.worker_version,
                    );
                    actions.push(ReviewAction {
                        row_index: cand.row_index,
                        kind: EdgeKind::State,
                        edge_id,
                        expected_worker_version: receipt.worker_version,
                        checkpoint: cp.clone(),
                    });
                }
                UncoveredKind::None => {}
            }
        }
        if actions.is_empty() {
            cycle.review_index = cycle.page_len;
            cycle.phase = SweepPhase::Repair;
        }
        Some(actions)
    }

    pub fn try_append_edge(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        byte_size: f64,
        diag: bool,
    ) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) {
            return false;
        }
        let base_bytes = self.cycle.as_ref().map_or(0.0, |c| c.base_bytes);
        if !byte_size.is_finite() || base_bytes + byte_size > self.page_bytes {
            if diag {
                self.metrics.deferred += 1;
            }
            return false;
        }
        true
    }

    pub fn end_review_slice(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        next_review_index: usize,
    ) -> bool {
        if !self.is_current(cycle_gen, active, registry_started) {
            return false;
        }
        if let Some(ref mut c) = self.cycle {
            c.review_index = next_review_index;
            if next_review_index >= c.page_len {
                c.phase = SweepPhase::Repair;
            }
        }
        true
    }

    pub fn record_deferred(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        diag: bool,
    ) {
        if diag && self.is_current(cycle_gen, active, registry_started) {
            self.metrics.deferred += 1;
        }
    }

    pub fn record_state_repair_attempt(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        diag: bool,
    ) {
        if diag && self.is_current(cycle_gen, active, registry_started) {
            self.metrics.state_repair_attempts += 1;
        }
    }

    pub fn finish_page(
        &mut self,
        cycle_gen: u64,
        active: bool,
        registry_started: bool,
        totals: [f64; 3],
        diag: bool,
    ) -> Option<Option<[f64; 3]>> {
        if !self.is_current(cycle_gen, active, registry_started) {
            return None;
        }
        let (done, deltas, started_at) = {
            let c = self.cycle.as_mut()?;
            c.after_id = c.page_next_after_id;
            c.high_water_id = c.page_next_high_water_id;
            if c.page_done {
                let deltas = [
                    crate::js_max(0.0, totals[0] - c.totals_at_start[0]),
                    crate::js_max(0.0, totals[1] - c.totals_at_start[1]),
                    crate::js_max(0.0, totals[2] - c.totals_at_start[2]),
                ];
                (true, Some(deltas), c.started_at)
            } else {
                c.phase = SweepPhase::Read;
                c.receipts.clear();
                c.edge_identities.clear();
                c.review_index = 0;
                (false, None, 0.0)
            }
        };
        if done {
            if diag {
                self.metrics.completed_cycles += 1;
            }
            self.next_at = Some(started_at + SAFETY_INTERVAL_MS);
            self.cycle = None;
        }
        Some(deltas)
    }

    pub fn snapshot(&self) -> SweepSnapshot {
        let (cursor, phase, waiting) = match self.cycle {
            Some(ref c) => (
                Some(SafetyCursor {
                    after_id: c.after_id,
                    high_water_id: c.high_water_id,
                }),
                Some(c.phase.as_str()),
                c.waiting,
            ),
            None => (None, None, false),
        };
        SweepSnapshot {
            running: self.running,
            next_at: self.next_at,
            cursor,
            phase,
            waiting,
            metrics: self.metrics.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_pre_input() -> ActivationPreGateInput {
        ActivationPreGateInput {
            reason: "near_player".to_string(),
            now: 1_000_000.0,
            phase: "cold".to_string(),
            activity: "hunting".to_string(),
            has_account_name: true,
            reserved_siege: false,
            cleanup_reason_trade_meeting: false,
            player_invite_pending: false,
            has_party: false,
            has_encounter: false,
            encounter_pending: false,
            cold_pvp_combat: false,
            cold_pvp_until: f64::NAN,
            const_party_session: false,
            has_travel_run: false,
            travel_arrival_activity: None,
            travel_method_gatekeeper: false,
            has_mammon_return: false,
            has_craft_shop: false,
            activation_pending: false,
            clan_leader_invite: false,
            const_party: false,
            interrupt_background_activity: false,
            pk_encounter: false,
            has_siege_rally_placement: false,
        }
    }

    fn base_post_input() -> ActivationPostGateInput {
        ActivationPostGateInput {
            reason: "near_player".to_string(),
            now: 1_000_000.0,
            current_activity: "hunting".to_string(),
            reserved_siege: false,
            cleanup_reason_trade_meeting: false,
            has_party: false,
            solo_only: false,
            player_invite: false,
            has_encounter: false,
            encounter_pending: false,
            cold_pvp_combat: false,
            cold_pvp_until: f64::NAN,
            has_travel_run: false,
            travel_arrival_activity: None,
            walker: false,
            leaves_trip: false,
            rallying: false,
            mammon_visit: false,
            has_craft_shop: false,
            has_mammon_return: false,
            has_siege_supply_prep: false,
            interrupt_background_activity: false,
            recover_on_activation: false,
            ready_on_activation: false,
            force_near_player: false,
        }
    }

    fn cp(id: i64, phase: &str) -> SafetyCheckpoint {
        SafetyCheckpoint {
            character_id: id,
            phase: phase.to_string(),
            activity: "resting".to_string(),
            simulation_revision: 1,
            activity_started_at: 10,
            next_resolve_at: 5000,
            last_resolved_at: 50,
            last_hot_at: 0,
            updated_at: 100,
        }
    }

    #[test]
    fn test_activation_plan_precedence() {
        assert_eq!(activation_plan(Some("dead"), false, true, false), "hunting");
        assert_eq!(activation_plan(Some("resting"), false, false, true), "hunting");
        assert_eq!(activation_plan(Some("dead"), false, false, false), "resting");
        assert_eq!(activation_plan(Some("crafting"), true, false, false), "shopping");
        assert_eq!(activation_plan(Some("crafting"), false, false, false), "merchant");
        assert_eq!(activation_plan(Some("pk_hunting"), false, false, false), "pk_hunting");
        assert_eq!(activation_plan(Some("traveling"), false, false, false), "hunting");
        assert_eq!(activation_plan(None, false, false, false), "hunting");
    }

    #[test]
    fn test_activation_pre_gate_precedence_and_walker() {
        let mut inp = base_pre_input();
        inp.reserved_siege = true;
        let out = activation_pre_gate(&inp);
        assert_eq!(out.action, PreGateAction::Refuse);
        assert_eq!(out.reason, "siege_supply_reserved");
        assert!(out.use_reserved);

        // castle_siege bypasses siege reserve
        inp.reason = "castle_siege".to_string();
        assert_eq!(activation_pre_gate(&inp).action, PreGateAction::Proceed);

        // walker on road near player
        let mut w = base_pre_input();
        w.activity = "traveling".to_string();
        w.has_travel_run = true;
        w.travel_arrival_activity = Some("hunting".to_string());
        w.travel_method_gatekeeper = true;
        let w_out = activation_pre_gate(&w);
        assert_eq!(w_out.action, PreGateAction::Proceed);
        assert!(w_out.walker);
        assert!(w_out.leaves_trip);
        assert!(w_out.road_from_landing);

        // walker bound for non-hunting stays cold
        w.travel_arrival_activity = Some("meeting".to_string());
        let non_hunt = activation_pre_gate(&w);
        assert_eq!(non_hunt.action, PreGateAction::Refuse);
        assert_eq!(non_hunt.reason, "in_transit");
    }

    #[test]
    fn test_activation_post_gate_transitions() {
        let mut post = base_post_input();
        post.reason = "castle_siege".to_string();
        post.current_activity = "crafting".to_string();
        post.leaves_trip = true;
        post.rallying = true;
        post.has_siege_supply_prep = true;
        let out = activation_post_gate(&post);
        assert!(out.ok);
        assert!(out.clear_siege_supply);
        assert!(out.reset_travel_to_hunting);
        assert_eq!(out.plan, "hunting");
        assert_eq!(out.population_location_policy, "return");

        // clan_ambition cold pvp settling post-fence
        let mut pvp = base_post_input();
        pvp.reason = "clan_ambition".to_string();
        pvp.cold_pvp_combat = true;
        pvp.cold_pvp_until = 1_000_500.0;
        let pvp_out = activation_post_gate(&pvp);
        assert!(!pvp_out.ok);
        assert_eq!(pvp_out.refusal_reason, Some("cold_pvp_settling"));
    }

    #[test]
    fn test_safety_sweep_full_cycle_and_edge_identity_reuse() {
        let mut sweep = SafetySweepMachine::new(1000.0, 12.0, 240.0 * 1024.0);
        assert!(!sweep.is_running());
        assert!(sweep.start(100.0));
        assert!(!sweep.start(100.0));

        // Before nextAt -> Noop
        assert_eq!(
            sweep.pulse_begin(100.0 + SAFETY_INTERVAL_MS - 1.0, true, true, false, [0.0; 3]),
            PulseBeginOutcome::Noop
        );

        // At nextAt -> Admit gen 1
        let gen = match sweep.pulse_begin(
            100.0 + SAFETY_INTERVAL_MS,
            true,
            true,
            false,
            [1.0, 2.0, 3.0],
        ) {
            PulseBeginOutcome::Admit { generation, .. } => generation,
            other => panic!("expected admit, got {:?}", other),
        };
        assert_eq!(sweep.step_phase(gen, true, true), Some("read"));

        // Page read -> Probe
        assert!(sweep.on_page_read(gen, true, true, 2, 2.0, Some(2.0), true, true));
        assert_eq!(sweep.step_phase(gen, true, true), Some("probe"));
        assert!(sweep.on_probe(gen, true, true, 0, true));
        assert_eq!(sweep.step_phase(gen, true, true), Some("presence"));

        // Presence reply -> Review with one orphan and one state missing
        let receipts = vec![
            PresenceReceipt {
                character_id: 1,
                checkpoint: cp(1, "cold"),
                worker_version: 5,
                uncovered: UncoveredKind::LocalCoverageMissing,
            },
            PresenceReceipt {
                character_id: 2,
                checkpoint: cp(2, "cold"),
                worker_version: 5,
                uncovered: UncoveredKind::MissingState,
            },
        ];
        assert!(sweep.on_presence_reply(gen, true, true, "epoch-1".to_string(), 300.0, receipts));
        let cands = vec![
            ReviewCandidate {
                row_index: 0,
                checkpoint: Some(cp(1, "cold")),
            },
            ReviewCandidate {
                row_index: 1,
                checkpoint: Some(cp(2, "cold")),
            },
        ];
        let actions1 = sweep.review_batch(gen, true, true, &cands).unwrap();
        assert_eq!(actions1.len(), 2);
        assert_eq!(actions1[0].kind, EdgeKind::Orphan);
        assert_eq!(actions1[1].kind, EdgeKind::State);

        // Re-running review_batch on same worker version/checkpoint reuses edge_id
        let actions2 = sweep.review_batch(gen, true, true, &cands).unwrap();
        assert_eq!(actions1[0].edge_id, actions2[0].edge_id);
        assert_eq!(actions1[1].edge_id, actions2[1].edge_id);

        // Oversized edge is deferred
        assert!(!sweep.try_append_edge(gen, true, true, 240.0 * 1024.0, true));
        assert_eq!(sweep.metrics().deferred, 1);

        // Normal edge succeeds
        assert!(sweep.try_append_edge(gen, true, true, 128.0, true));
        assert!(sweep.end_review_slice(gen, true, true, 2));
        assert_eq!(sweep.step_phase(gen, true, true), Some("repair"));

        // Finish page computes deltas and clears cycle
        let deltas = sweep
            .finish_page(gen, true, true, [2.0, 2.0, 4.0], true)
            .unwrap()
            .unwrap();
        assert_eq!(deltas, [1.0, 0.0, 1.0]);
        assert_eq!(sweep.metrics().completed_cycles, 1);
        assert!(sweep.snapshot().cursor.is_none());
    }

    #[test]
    fn test_safety_sweep_generation_fencing_on_stop() {
        let mut sweep = SafetySweepMachine::new(0.0, 0.0, 0.0);
        assert!(sweep.start(0.0));
        let gen = match sweep.pulse_begin(SAFETY_INTERVAL_MS, true, true, false, [0.0; 3]) {
            PulseBeginOutcome::Admit { generation, .. } => generation,
            _ => panic!("expected admit"),
        };
        assert!(sweep.stop());
        // Late response from retired generation is ignored
        assert!(!sweep.is_current(gen, true, true));
        assert_eq!(
            sweep.on_request_ok(gen, true, true, true, true, 999.0),
            RequestOkOutcome::Ignore
        );
        assert!(!sweep.on_step_error(gen, true, true, 999.0, true));
        assert_eq!(sweep.metrics().errors, 0);
    }
}
