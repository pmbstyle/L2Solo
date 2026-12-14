//! Thin, worker-safe Node-API bindings for `l2_bot_travel_core::cold_trip_safety`.

use l2_bot_travel_core::cold_trip_safety::{
    self, ColdSafetyState, ColdTeleportTable, FloorQuantizedKey, FloorVisibilityCache,
    SafetyAckResultIn, SafetyCheckpoint, SafetyHeaderAction, SafetyRequestRowIn, SafetyTotalsIn,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ===========================================================================
// 1. ColdTrip (`bot_cold_trip_*`, `BotColdTeleportTable`)
// ===========================================================================

#[napi]
pub struct BotColdTeleportTable {
    inner: ColdTeleportTable,
}

#[napi]
impl BotColdTeleportTable {
    #[napi(constructor)]
    pub fn new(
        coords_flat: Float64Array,
        town_keys: Vec<String>,
        flat_edges: Int32Array,
    ) -> Result<Self> {
        let inner = ColdTeleportTable::new(coords_flat.as_ref(), &town_keys, flat_edges.as_ref())
            .map_err(|msg| Error::new(Status::InvalidArg, msg))?;
        Ok(Self { inner })
    }
}

#[napi(object)]
pub struct JsTownPlanOut {
    pub karma_walk: bool,
    pub scroll: bool,
    pub method: String,
    pub duration_ms: f64,
    pub here: bool,
}

#[napi(object)]
pub struct JsSpotPlanOut {
    pub method: String,
    pub duration_ms: f64,
    pub start_ms: f64,
    pub teleport_index: i32,
}

#[napi(object)]
pub struct JsToSpotTimingOut {
    pub arrival_at: f64,
    pub run_start_at: f64,
    pub run_end_at: f64,
    pub duration_ms: f64,
}

#[napi(object)]
pub struct JsResumeRunTimingOut {
    pub duration_ms: f64,
    pub arrival_at: f64,
}

#[napi(object)]
pub struct JsTripPositionOut {
    pub mode: u32,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi]
pub fn bot_cold_trip_run_ms(from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> f64 {
    cold_trip_safety::trip_run_ms(from_x, from_y, to_x, to_y)
}

#[napi]
pub fn bot_cold_trip_arrival_at(timestamp: f64, duration_ms: f64) -> f64 {
    cold_trip_safety::trip_arrival_at(timestamp, duration_ms)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_cold_trip_town_plan(
    from_x: f64,
    from_y: f64,
    to_x: f64,
    to_y: f64,
    has_start: bool,
    start_x: f64,
    start_y: f64,
    has_dest: bool,
    same_town_key: bool,
    dest_is_karma_town: bool,
    gate_x: f64,
    gate_y: f64,
    has_route: bool,
    route_hops: f64,
    closes_towns: bool,
    has_scroll: bool,
    scroll_cast_ms: f64,
) -> Option<JsTownPlanOut> {
    cold_trip_safety::trip_town_plan(
        from_x,
        from_y,
        to_x,
        to_y,
        has_start,
        start_x,
        start_y,
        has_dest,
        same_town_key,
        dest_is_karma_town,
        gate_x,
        gate_y,
        has_route,
        route_hops,
        closes_towns,
        has_scroll,
        scroll_cast_ms,
    )
    .map(|p| JsTownPlanOut {
        karma_walk: p.karma_walk,
        scroll: p.scroll,
        method: p.method.to_owned(),
        duration_ms: p.duration_ms,
        here: p.here,
    })
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_cold_trip_spot_plan(
    table: &BotColdTeleportTable,
    from_x: f64,
    from_y: f64,
    to_x: f64,
    to_y: f64,
    closes_towns: bool,
    start_x: f64,
    start_y: f64,
    start_key: Option<String>,
    scroll_cast_ms: f64,
) -> JsSpotPlanOut {
    let p = table.inner.spot_plan(
        from_x,
        from_y,
        to_x,
        to_y,
        closes_towns,
        start_x,
        start_y,
        start_key.as_deref(),
        scroll_cast_ms,
    );
    JsSpotPlanOut {
        method: p.method.to_owned(),
        duration_ms: p.duration_ms,
        start_ms: p.start_ms,
        teleport_index: p.teleport_index,
    }
}

#[napi]
pub fn bot_cold_trip_to_spot_timing(
    timestamp: f64,
    plan_duration_ms: f64,
    plan_start_ms: f64,
) -> JsToSpotTimingOut {
    let t = cold_trip_safety::trip_to_spot_timing(timestamp, plan_duration_ms, plan_start_ms);
    JsToSpotTimingOut {
        arrival_at: t.arrival_at,
        run_start_at: t.run_start_at,
        run_end_at: t.run_end_at,
        duration_ms: t.duration_ms,
    }
}

#[napi]
pub fn bot_cold_trip_resume_run_timing(
    from_x: f64,
    from_y: f64,
    to_x: f64,
    to_y: f64,
    timestamp: f64,
) -> JsResumeRunTimingOut {
    let t = cold_trip_safety::trip_resume_run_timing(from_x, from_y, to_x, to_y, timestamp);
    JsResumeRunTimingOut {
        duration_ms: t.duration_ms,
        arrival_at: t.arrival_at,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_cold_trip_position_at(
    has_run: bool,
    run_start_at: f64,
    run_end_at: f64,
    arrival_at: f64,
    run_from_x: f64,
    run_from_y: f64,
    run_from_z: f64,
    run_to_x: f64,
    run_to_y: f64,
    run_to_z: f64,
    timestamp: f64,
) -> JsTripPositionOut {
    let p = cold_trip_safety::trip_position_at(
        has_run,
        run_start_at,
        run_end_at,
        arrival_at,
        run_from_x,
        run_from_y,
        run_from_z,
        run_to_x,
        run_to_y,
        run_to_z,
        timestamp,
    );
    JsTripPositionOut {
        mode: u32::from(p.mode),
        loc_x: p.loc_x,
        loc_y: p.loc_y,
        loc_z: p.loc_z,
    }
}

// ===========================================================================
// 2. ColdSafetyTransport (`bot_cold_safety_*`, `BotColdSafetyState`)
// ===========================================================================

#[napi(object)]
pub struct JsSafetyCheckpointIn {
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

fn convert_checkpoint(cp: Option<&JsSafetyCheckpointIn>) -> Option<SafetyCheckpoint> {
    let cp = cp?;
    SafetyCheckpoint::from_raw(
        cp.character_id.unwrap_or(f64::NAN),
        cp.phase.as_deref(),
        cp.activity.as_deref(),
        cp.simulation_revision.unwrap_or(0.0),
        cp.activity_started_at.unwrap_or(0.0),
        cp.next_resolve_at.unwrap_or(0.0),
        cp.last_resolved_at.unwrap_or(0.0),
        cp.last_hot_at.unwrap_or(0.0),
        cp.updated_at.unwrap_or(0.0),
    )
}

#[napi(object)]
pub struct JsSafetyRowIn {
    pub raw_character_id: Option<f64>,
    pub checkpoint: Option<JsSafetyCheckpointIn>,
    pub edge_id: Option<String>,
    pub repair_kind: Option<String>,
}

#[napi(object)]
pub struct JsSafetyAckResultIn {
    pub character_id: Option<f64>,
    pub worker_version: Option<f64>,
    pub checkpoint: Option<JsSafetyCheckpointIn>,
    pub observed_is_null: bool,
    pub observed_checkpoint: Option<JsSafetyCheckpointIn>,
    pub normal_status: Option<String>,
    pub normal_reason_is_string: bool,
    pub edge_id: Option<String>,
    pub repair_kind: Option<String>,
    pub status: Option<String>,
    pub reason_is_string: bool,
}

#[napi(object)]
pub struct JsSafetyTotalsIn {
    pub state_repairs: Option<f64>,
    pub coverage_repairs: Option<f64>,
    pub orphan_repairs: Option<f64>,
}

#[napi(object)]
pub struct JsSafetyPrepareOut {
    pub ok: bool,
    pub reason: Option<String>,
    pub stale_pending: bool,
    pub msg_id: Option<String>,
    pub wire_type: Option<String>,
}

#[napi(object)]
pub struct JsSafetyHeaderActionOut {
    pub action: String,
    pub reason: Option<String>,
}

#[napi]
pub fn bot_cold_safety_validate_config(
    epoch_is_string: bool,
    epoch: String,
    timeout_ms: f64,
) -> Option<String> {
    cold_trip_safety::safety_validate_config(epoch_is_string, &epoch, timeout_ms).map(str::to_owned)
}

#[napi]
pub struct BotColdSafetyState {
    inner: ColdSafetyState,
}

#[napi]
impl BotColdSafetyState {
    #[napi(constructor)]
    pub fn new(epoch: String, request_prefix: String, timeout_ms: f64) -> Result<Self> {
        let inner = ColdSafetyState::new(epoch, request_prefix, timeout_ms)
            .map_err(|msg| Error::new(Status::InvalidArg, msg))?;
        Ok(Self { inner })
    }

    #[napi]
    pub fn prepare_request(
        &mut self,
        kind: String,
        rows_is_array: bool,
        rows_len: f64,
        current_ok: bool,
    ) -> JsSafetyPrepareOut {
        let out = self
            .inner
            .prepare_request(&kind, rows_is_array, rows_len, current_ok);
        JsSafetyPrepareOut {
            ok: out.ok,
            reason: out.reason.map(str::to_owned),
            stale_pending: out.stale_pending,
            msg_id: out.msg_id,
            wire_type: out.wire_type.map(str::to_owned),
        }
    }

    #[napi]
    pub fn commit_request(
        &mut self,
        msg_id: String,
        kind: String,
        rows: Vec<JsSafetyRowIn>,
        now_ok: bool,
        timestamp: f64,
    ) -> Option<String> {
        let core_rows: Vec<SafetyRequestRowIn> = rows
            .into_iter()
            .map(|r| SafetyRequestRowIn {
                raw_character_id: r.raw_character_id.unwrap_or(f64::NAN),
                checkpoint: convert_checkpoint(r.checkpoint.as_ref()),
                edge_id: r.edge_id,
                repair_kind: r.repair_kind,
            })
            .collect();
        self.inner
            .commit_request(msg_id, &kind, core_rows, now_ok, timestamp)
            .map(str::to_owned)
    }

    #[napi]
    pub fn check_post(&mut self, msg_id: String, post_ok: bool) -> bool {
        self.inner.check_post(&msg_id, post_ok)
    }

    #[napi]
    pub fn on_message_header(
        &mut self,
        msg_type: Option<String>,
        worker_epoch: Option<String>,
        msg_id: Option<String>,
        fault_msg_id: Option<String>,
        current_ok: bool,
    ) -> JsSafetyHeaderActionOut {
        match self.inner.on_message_header(
            msg_type.as_deref(),
            worker_epoch.as_deref(),
            msg_id.as_deref(),
            fault_msg_id.as_deref(),
            current_ok,
        ) {
            SafetyHeaderAction::Ignore => JsSafetyHeaderActionOut {
                action: "ignore".to_owned(),
                reason: None,
            },
            SafetyHeaderAction::Refuse(reason) => JsSafetyHeaderActionOut {
                action: "refuse".to_owned(),
                reason: Some(reason.to_owned()),
            },
            SafetyHeaderAction::CheckAck => JsSafetyHeaderActionOut {
                action: "check_ack".to_owned(),
                reason: None,
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn verify_ack(
        &mut self,
        msg_id: String,
        now_ok: bool,
        timestamp: f64,
        envelope_ok: bool,
        results_is_array: bool,
        results: Vec<JsSafetyAckResultIn>,
        totals_valid_obj: bool,
        totals: JsSafetyTotalsIn,
    ) -> String {
        let core_results: Vec<SafetyAckResultIn> = results
            .into_iter()
            .map(|r| SafetyAckResultIn {
                character_id: r.character_id.unwrap_or(f64::NAN),
                worker_version: r.worker_version.unwrap_or(f64::NAN),
                checkpoint: convert_checkpoint(r.checkpoint.as_ref()),
                observed_is_null: r.observed_is_null,
                observed_checkpoint: convert_checkpoint(r.observed_checkpoint.as_ref()),
                normal_status: r.normal_status,
                normal_reason_is_string: r.normal_reason_is_string,
                edge_id: r.edge_id,
                repair_kind: r.repair_kind,
                status: r.status,
                reason_is_string: r.reason_is_string,
            })
            .collect();
        let core_totals = SafetyTotalsIn {
            state_repairs: totals.state_repairs.unwrap_or(f64::NAN),
            coverage_repairs: totals.coverage_repairs.unwrap_or(f64::NAN),
            orphan_repairs: totals.orphan_repairs.unwrap_or(f64::NAN),
        };
        self.inner
            .verify_ack(
                &msg_id,
                now_ok,
                timestamp,
                envelope_ok,
                results_is_array,
                &core_results,
                totals_valid_obj,
                &core_totals,
            )
            .to_owned()
    }

    #[napi]
    pub fn fail_pending(&mut self, msg_id: String) -> bool {
        self.inner.fail_pending(&msg_id)
    }

    #[napi]
    pub fn complete_pending(&mut self, msg_id: String) -> bool {
        self.inner.complete_pending(&msg_id)
    }

    #[napi]
    pub fn pulse(&mut self, timestamp: f64, current_ok: bool) -> Option<String> {
        self.inner.pulse(timestamp, current_ok).map(str::to_owned)
    }

    #[napi]
    pub fn dispose(&mut self) -> bool {
        self.inner.dispose()
    }
}

// ===========================================================================
// 3. FloorAwareActivationPolicy (`bot_floor_activation_*`, `BotFloorVisibilityCache`)
// ===========================================================================

#[napi]
pub struct BotFloorVisibilityCache {
    inner: FloorVisibilityCache,
}

impl Default for BotFloorVisibilityCache {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl BotFloorVisibilityCache {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: FloorVisibilityCache::new(),
        }
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }
}

#[napi(object)]
pub struct JsFloorPreCheckOut {
    pub resolved: bool,
    pub accepted: bool,
    pub reason: String,
    pub delta_z: Option<f64>,
    pub distance: Option<f64>,
}

#[napi(object)]
pub struct JsFloorDecisionOut {
    pub accepted: bool,
    pub reason: String,
    pub delta_z: Option<f64>,
    pub distance: Option<f64>,
    pub cached: Option<bool>,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_floor_activation_pre_check(
    is_exception: bool,
    px: f64,
    py: f64,
    pz: f64,
    cx: f64,
    cy: f64,
    cz: f64,
    direct_z: f64,
) -> JsFloorPreCheckOut {
    let out = cold_trip_safety::floor_pre_check(is_exception, px, py, pz, cx, cy, cz, direct_z);
    JsFloorPreCheckOut {
        resolved: out.resolved,
        accepted: out.accepted,
        reason: out.reason.to_owned(),
        delta_z: out.delta_z,
        distance: out.distance,
    }
}

#[napi]
pub fn bot_floor_activation_quantized_key(
    px: f64,
    py: f64,
    pz: f64,
    cx: f64,
    cy: f64,
    cz: f64,
) -> String {
    FloorQuantizedKey::format_js_key(px, py, pz, cx, cy, cz)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_floor_activation_cache_get(
    cache: &BotFloorVisibilityCache,
    px: f64,
    py: f64,
    pz: f64,
    cx: f64,
    cy: f64,
    cz: f64,
    timestamp: f64,
) -> Option<JsFloorDecisionOut> {
    let key = FloorQuantizedKey::from_coords(px, py, pz, cx, cy, cz);
    cache.inner.get(&key, timestamp).map(|d| JsFloorDecisionOut {
        accepted: d.accepted,
        reason: d.reason.to_owned(),
        delta_z: d.delta_z,
        distance: d.distance,
        cached: if d.cached { Some(true) } else { None },
    })
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_floor_activation_cache_put(
    cache: &mut BotFloorVisibilityCache,
    px: f64,
    py: f64,
    pz: f64,
    cx: f64,
    cy: f64,
    cz: f64,
    visible: bool,
    delta_z: f64,
    distance: f64,
    timestamp: f64,
    cache_ms: f64,
    cache_limit: f64,
) -> JsFloorDecisionOut {
    let key = FloorQuantizedKey::from_coords(px, py, pz, cx, cy, cz);
    let d = cache.inner.set_and_prune(
        key,
        visible,
        delta_z,
        distance,
        timestamp,
        cache_ms,
        cache_limit,
    );
    JsFloorDecisionOut {
        accepted: d.accepted,
        reason: d.reason.to_owned(),
        delta_z: d.delta_z,
        distance: d.distance,
        cached: None,
    }
}

// ===========================================================================
// 4. ColdClock (`bot_cold_clock_*`)
// ===========================================================================

#[napi(object)]
pub struct JsColdStepOut {
    pub timestamp: f64,
    pub elapsed_ms: f64,
}

#[napi(object)]
pub struct JsColdVitalsOut {
    pub hp: f64,
    pub mp: f64,
}

#[napi(object)]
pub struct JsColdSeatRiseOut {
    pub sat: f64,
    pub new_at: f64,
    pub new_seated_ms: f64,
    pub up: bool,
    pub rest_until: Option<f64>,
}

#[napi]
pub fn bot_cold_clock_own(last_resolved_at: f64, hunted_through: f64) -> f64 {
    cold_trip_safety::clock_own(last_resolved_at, hunted_through)
}

#[napi]
pub fn bot_cold_clock_done_at(done_at: f64) -> Option<f64> {
    cold_trip_safety::clock_done_at(done_at)
}

#[napi]
pub fn bot_cold_clock_since(
    has_event_wait: bool,
    last_resolved_at: f64,
    hunted_through: f64,
    timestamp: f64,
) -> f64 {
    cold_trip_safety::clock_since(has_event_wait, last_resolved_at, hunted_through, timestamp)
}

#[napi]
pub fn bot_cold_clock_step(
    has_event_wait: bool,
    last_resolved_at: f64,
    hunted_through: f64,
    now: f64,
) -> JsColdStepOut {
    let out = cold_trip_safety::clock_step(has_event_wait, last_resolved_at, hunted_through, now);
    JsColdStepOut {
        timestamp: out.timestamp,
        elapsed_ms: out.elapsed_ms,
    }
}

#[napi]
pub fn bot_cold_clock_handed_at(at: f64, last_resolved_at: f64) -> f64 {
    cold_trip_safety::clock_handed_at(at, last_resolved_at)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_cold_clock_fill_vitals(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    rate_hp: f64,
    rate_mp: f64,
    ms: f64,
    regen_tick_ms: f64,
) -> JsColdVitalsOut {
    let out = cold_trip_safety::clock_fill_vitals(
        hp,
        max_hp,
        mp,
        max_mp,
        rate_hp,
        rate_mp,
        ms,
        regen_tick_ms,
    );
    JsColdVitalsOut {
        hp: out.hp,
        mp: out.mp,
    }
}

#[napi]
pub fn bot_cold_clock_pet_heal_hp(
    hp: f64,
    max_hp: f64,
    rev_hp: f64,
    ms: f64,
    regen_tick_ms: f64,
) -> f64 {
    cold_trip_safety::clock_pet_heal_hp(hp, max_hp, rev_hp, ms, regen_tick_ms)
}

#[napi]
pub fn bot_cold_clock_seat_rise(
    clock_at: f64,
    clock_seated_ms: f64,
    need_ms: f64,
    bound: f64,
) -> JsColdSeatRiseOut {
    let out = cold_trip_safety::clock_seat_rise(clock_at, clock_seated_ms, need_ms, bound);
    JsColdSeatRiseOut {
        sat: out.sat,
        new_at: out.new_at,
        new_seated_ms: out.new_seated_ms,
        up: out.up,
        rest_until: out.rest_until,
    }
}

#[napi]
pub fn bot_cold_clock_end(clock_at: f64, bound: f64) -> f64 {
    cold_trip_safety::clock_end(clock_at, bound)
}
