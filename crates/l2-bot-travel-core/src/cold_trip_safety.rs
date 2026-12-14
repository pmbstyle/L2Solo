//! Pure-safe Rust domain kernels for:
//! - `ColdTrip` (trip timing, town/spot routing math, teleport scan, road interpolation)
//! - `ColdSafetyTransport` (bounded request/ACK correlation state machine & receipt verification)
//! - `FloorAwareActivationPolicy` (floor-aware Z/geodata gating & bounded visibility cache)
//! - `ColdClock` (cold simulation time-line, step alignment, regen vitals, rest seat/rise)

use std::collections::{HashMap, HashSet, VecDeque};

use crate::{f64_key, js_max, js_min, js_round};

// ===========================================================================
// 1. ColdTrip (`trip_*`, `ColdTeleportTable`)
// ===========================================================================

pub const FALLBACK_TRIP_MS: f64 = 25000.0;
pub const RUN_SPEED: f64 = 120.0;
pub const TOWN_RADIUS: f64 = 6000.0;
pub const HOP_MS: f64 = 5000.0;

#[inline]
pub fn trip_run_ms(from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> f64 {
    let dist = (from_x - to_x).hypot(from_y - to_y);
    (dist / RUN_SPEED * 1000.0).ceil()
}

#[inline]
pub fn trip_arrival_at(timestamp: f64, duration_ms: f64) -> f64 {
    let dur = if duration_ms == 0.0 || duration_ms.is_nan() {
        FALLBACK_TRIP_MS
    } else {
        duration_ms
    };
    timestamp + js_max(1000.0, dur)
}

#[derive(Debug, Clone, PartialEq)]
pub struct TownPlanOut {
    pub karma_walk: bool,
    pub scroll: bool,
    pub method: &'static str,
    pub duration_ms: f64,
    pub here: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn trip_town_plan(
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
) -> Option<TownPlanOut> {
    let dist_start = (from_x - start_x).hypot(from_y - start_y);
    let in_start = dist_start <= TOWN_RADIUS;
    let here = in_start && has_start && has_dest && same_town_key;

    if closes_towns {
        if !dest_is_karma_town {
            return None;
        }
        return Some(TownPlanOut {
            karma_walk: true,
            scroll: false,
            method: "walk",
            duration_ms: trip_run_ms(from_x, from_y, to_x, to_y),
            here,
        });
    }

    if !has_route {
        return None;
    }

    let scroll = !in_start && has_scroll;
    let method = if !in_start && !scroll {
        "walk_gatekeeper"
    } else {
        "soe_gatekeeper"
    };
    let lead_ms = if scroll {
        scroll_cast_ms
    } else {
        trip_run_ms(from_x, from_y, start_x, start_y)
    };
    let duration_ms = lead_ms + route_hops * HOP_MS + trip_run_ms(gate_x, gate_y, to_x, to_y);

    Some(TownPlanOut {
        karma_walk: false,
        scroll,
        method,
        duration_ms,
        here,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotPlanOut {
    pub method: &'static str,
    pub duration_ms: f64,
    pub start_ms: f64,
    pub teleport_index: i32,
}

#[derive(Debug, Clone)]
pub struct ColdTeleportTable {
    coords: Vec<(f64, f64)>,
    town_edges: HashMap<String, Vec<(usize, i32)>>,
}

impl ColdTeleportTable {
    /// Builds an immutable teleport table from flat `[x0, y0, x1, y1, ...]` coordinates,
    /// `town_keys`, and flat `[town_idx, point_idx, hops, ...]` edge triples.
    pub fn new(
        coords_flat: &[f64],
        town_keys: &[String],
        flat_edges: &[i32],
    ) -> Result<Self, &'static str> {
        if coords_flat.len() % 2 != 0 {
            return Err("invalid_teleport_coords");
        }
        if flat_edges.len() % 3 != 0 {
            return Err("invalid_teleport_edges");
        }
        let point_count = coords_flat.len() / 2;
        if point_count > i32::MAX as usize {
            return Err("too_many_teleport_points");
        }
        let mut coords = Vec::with_capacity(point_count);
        for pair in coords_flat.chunks_exact(2) {
            coords.push((pair[0], pair[1]));
        }

        let mut town_edges: HashMap<String, Vec<(usize, i32)>> =
            HashMap::with_capacity(town_keys.len());
        for key in town_keys {
            town_edges.entry(key.clone()).or_default();
        }

        for triple in flat_edges.chunks_exact(3) {
            let t_idx = triple[0];
            let p_idx = triple[1];
            let hops = triple[2];
            if t_idx < 0 || p_idx < 0 || hops < 0 {
                return Err("negative_teleport_edge_index");
            }
            let t_u = t_idx as usize;
            let p_u = p_idx as usize;
            if t_u >= town_keys.len() || p_u >= point_count {
                return Err("teleport_edge_out_of_bounds");
            }
            if let Some(list) = town_edges.get_mut(&town_keys[t_u]) {
                list.push((p_u, hops));
            }
        }

        Ok(Self { coords, town_edges })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spot_plan(
        &self,
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
        closes_towns: bool,
        start_x: f64,
        start_y: f64,
        start_key: Option<&str>,
        scroll_cast_ms: f64,
    ) -> SpotPlanOut {
        let mut best_duration_ms = trip_run_ms(from_x, from_y, to_x, to_y);
        let mut best_start_ms = 0.0;
        let mut best_index: i32 = -1;

        if closes_towns {
            return SpotPlanOut {
                method: "walk",
                duration_ms: best_duration_ms,
                start_ms: best_start_ms,
                teleport_index: best_index,
            };
        }

        let dist_start = (from_x - start_x).hypot(from_y - start_y);
        let lead = if dist_start <= TOWN_RADIUS {
            trip_run_ms(from_x, from_y, start_x, start_y)
        } else {
            scroll_cast_ms
        };

        if let Some(edges) = start_key.and_then(|k| self.town_edges.get(k)) {
            for &(point_idx, hops) in edges {
                let (pt_x, pt_y) = self.coords[point_idx];
                let start_ms = lead + f64::from(hops) * HOP_MS;
                let duration_ms = start_ms + trip_run_ms(pt_x, pt_y, to_x, to_y);
                if duration_ms < best_duration_ms {
                    best_duration_ms = duration_ms;
                    best_start_ms = start_ms;
                    best_index = point_idx as i32;
                }
            }
        }

        SpotPlanOut {
            method: if best_index >= 0 {
                "gatekeeper_spot"
            } else {
                "walk"
            },
            duration_ms: best_duration_ms,
            start_ms: best_start_ms,
            teleport_index: best_index,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToSpotTimingOut {
    pub arrival_at: f64,
    pub run_start_at: f64,
    pub run_end_at: f64,
    pub duration_ms: f64,
}

#[inline]
pub fn trip_to_spot_timing(
    timestamp: f64,
    plan_duration_ms: f64,
    plan_start_ms: f64,
) -> ToSpotTimingOut {
    let arrival_at = timestamp + js_max(1000.0, plan_duration_ms);
    let run_start_at = js_min(arrival_at, timestamp + plan_start_ms);
    ToSpotTimingOut {
        arrival_at,
        run_start_at,
        run_end_at: arrival_at,
        duration_ms: arrival_at - timestamp,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResumeRunTimingOut {
    pub duration_ms: f64,
    pub arrival_at: f64,
}

#[inline]
pub fn trip_resume_run_timing(
    from_x: f64,
    from_y: f64,
    to_x: f64,
    to_y: f64,
    timestamp: f64,
) -> ResumeRunTimingOut {
    let duration_ms = js_max(1000.0, trip_run_ms(from_x, from_y, to_x, to_y));
    ResumeRunTimingOut {
        duration_ms,
        arrival_at: timestamp + duration_ms,
    }
}

/// `mode`: `0` = `travel.to`, `1` = `travel.from || state.loc`, `2` = interpolated `(loc_x, loc_y, loc_z)`.
#[derive(Debug, Clone, PartialEq)]
pub struct TripPositionOut {
    pub mode: u8,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn trip_position_at(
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
) -> TripPositionOut {
    if !has_run || timestamp < run_start_at {
        return TripPositionOut {
            mode: if timestamp >= arrival_at { 0 } else { 1 },
            loc_x: 0.0,
            loc_y: 0.0,
            loc_z: 0.0,
        };
    }
    let denom = js_max(1.0, run_end_at - run_start_at);
    let progress = js_min(1.0, (timestamp - run_start_at) / denom);
    TripPositionOut {
        mode: 2,
        loc_x: js_round(run_from_x + (run_to_x - run_from_x) * progress),
        loc_y: js_round(run_from_y + (run_to_y - run_from_y) * progress),
        loc_z: js_round(run_from_z + (run_to_z - run_from_z) * progress),
    }
}

// ===========================================================================
// 2. ColdSafetyTransport (`safety_*`, `ColdSafetyState`)
// ===========================================================================

pub const SAFETY_MAX_BATCH: usize = 64;
pub const SAFETY_MAX_EPOCH_LEN: usize = 160;
const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;

#[inline]
fn is_safe_nonneg_int(v: f64) -> Option<i64> {
    if v.is_finite() && v.fract() == 0.0 && (0.0..=MAX_SAFE_INT_F64).contains(&v) {
        Some(v as i64)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyKind {
    Presence,
    Repair,
}

impl SafetyKind {
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "presence" => Some(Self::Presence),
            "repair" => Some(Self::Repair),
            _ => None,
        }
    }

    pub fn request_wire_type(self) -> &'static str {
        match self {
            Self::Presence => "worker_presence_request",
            Self::Repair => "worker_repair_request",
        }
    }

    pub fn ack_wire_type(self) -> &'static str {
        match self {
            Self::Presence => "worker_presence_ack",
            Self::Repair => "worker_repair_ack",
        }
    }
}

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

impl SafetyCheckpoint {
    #[allow(clippy::too_many_arguments)]
    pub fn from_raw(
        character_id: f64,
        phase: Option<&str>,
        activity: Option<&str>,
        simulation_revision: f64,
        activity_started_at: f64,
        next_resolve_at: f64,
        last_resolved_at: f64,
        last_hot_at: f64,
        updated_at: f64,
    ) -> Option<Self> {
        let cid = is_safe_nonneg_int(character_id)?;
        if cid <= 0 {
            return None;
        }
        let ph = phase.filter(|s| !s.is_empty())?;
        let act = activity.filter(|s| !s.is_empty())?;
        Some(Self {
            character_id: cid,
            phase: ph.to_owned(),
            activity: act.to_owned(),
            simulation_revision: is_safe_nonneg_int(simulation_revision)?,
            activity_started_at: is_safe_nonneg_int(activity_started_at)?,
            next_resolve_at: is_safe_nonneg_int(next_resolve_at)?,
            last_resolved_at: is_safe_nonneg_int(last_resolved_at)?,
            last_hot_at: is_safe_nonneg_int(last_hot_at)?,
            updated_at: is_safe_nonneg_int(updated_at)?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct SafetyRequestRowIn {
    pub raw_character_id: f64,
    pub checkpoint: Option<SafetyCheckpoint>,
    pub edge_id: Option<String>,
    pub repair_kind: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SafetyAckResultIn {
    pub character_id: f64,
    pub worker_version: f64,
    pub checkpoint: Option<SafetyCheckpoint>,
    pub observed_is_null: bool,
    pub observed_checkpoint: Option<SafetyCheckpoint>,
    pub normal_status: Option<String>,
    pub normal_reason_is_string: bool,
    pub edge_id: Option<String>,
    pub repair_kind: Option<String>,
    pub status: Option<String>,
    pub reason_is_string: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct SafetyTotalsIn {
    pub state_repairs: f64,
    pub coverage_repairs: f64,
    pub orphan_repairs: f64,
}

#[derive(Debug, Clone)]
struct ExpectedSafetyRow {
    checkpoint: SafetyCheckpoint,
    edge_id: Option<String>,
    repair_kind: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingSafetyRequest {
    kind: SafetyKind,
    msg_id: String,
    deadline: f64,
    expected: HashMap<i64, ExpectedSafetyRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyPrepareOut {
    pub ok: bool,
    pub reason: Option<&'static str>,
    pub stale_pending: bool,
    pub msg_id: Option<String>,
    pub wire_type: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetyHeaderAction {
    Ignore,
    Refuse(&'static str),
    CheckAck,
}

pub fn safety_validate_config(
    epoch_is_string: bool,
    epoch: &str,
    timeout_ms: f64,
) -> Option<&'static str> {
    if !epoch_is_string || epoch.is_empty() || epoch.encode_utf16().count() > SAFETY_MAX_EPOCH_LEN {
        return Some("invalid_safety_epoch");
    }
    if !timeout_ms.is_finite() || timeout_ms <= 0.0 {
        return Some("invalid_safety_timeout");
    }
    None
}

#[derive(Debug)]
pub struct ColdSafetyState {
    epoch: String,
    request_prefix: String,
    timeout_ms: f64,
    sequence: u64,
    disposed: bool,
    pending: Option<PendingSafetyRequest>,
}

impl ColdSafetyState {
    pub fn new(
        epoch: String,
        request_prefix: String,
        timeout_ms: f64,
    ) -> Result<Self, &'static str> {
        if let Some(err) = safety_validate_config(true, &epoch, timeout_ms) {
            return Err(err);
        }
        Ok(Self {
            epoch,
            request_prefix,
            timeout_ms,
            sequence: 0,
            disposed: false,
            pending: None,
        })
    }

    pub fn prepare_request(
        &mut self,
        kind_str: &str,
        rows_is_array: bool,
        rows_len: f64,
        current_ok: bool,
    ) -> SafetyPrepareOut {
        if self.disposed {
            return SafetyPrepareOut {
                ok: false,
                reason: Some("disposed"),
                stale_pending: false,
                msg_id: None,
                wire_type: None,
            };
        }
        if !current_ok {
            let had_pending = self.pending.take().is_some();
            return SafetyPrepareOut {
                ok: false,
                reason: Some("stale"),
                stale_pending: had_pending,
                msg_id: None,
                wire_type: None,
            };
        }
        if self.pending.is_some() {
            return SafetyPrepareOut {
                ok: false,
                reason: Some("busy"),
                stale_pending: false,
                msg_id: None,
                wire_type: None,
            };
        }
        let kind = match SafetyKind::parse(kind_str) {
            Some(k) => k,
            None => {
                return SafetyPrepareOut {
                    ok: false,
                    reason: Some("invalid_request"),
                    stale_pending: false,
                    msg_id: None,
                    wire_type: None,
                };
            }
        };
        if !rows_is_array
            || !rows_len.is_finite()
            || rows_len < 0.0
            || rows_len > SAFETY_MAX_BATCH as f64
        {
            return SafetyPrepareOut {
                ok: false,
                reason: Some("invalid_request"),
                stale_pending: false,
                msg_id: None,
                wire_type: None,
            };
        }

        self.sequence += 1;
        let msg_id = format!("{}:{}", self.request_prefix, self.sequence);
        SafetyPrepareOut {
            ok: true,
            reason: None,
            stale_pending: false,
            msg_id: Some(msg_id),
            wire_type: Some(kind.request_wire_type()),
        }
    }

    pub fn commit_request(
        &mut self,
        msg_id: String,
        kind_str: &str,
        rows: Vec<SafetyRequestRowIn>,
        now_ok: bool,
        timestamp: f64,
    ) -> Option<&'static str> {
        if self.disposed {
            return Some("disposed");
        }
        if self.pending.is_some() {
            return Some("busy");
        }
        let kind = match SafetyKind::parse(kind_str) {
            Some(k) => k,
            None => return Some("invalid_request"),
        };
        if rows.len() > SAFETY_MAX_BATCH {
            return Some("invalid_request");
        }

        let mut expected = HashMap::with_capacity(rows.len());
        for row in rows {
            let cid = match is_safe_nonneg_int(row.raw_character_id) {
                Some(id) if id > 0 => id,
                _ => return Some("invalid_rows"),
            };
            if expected.contains_key(&cid) {
                return Some("invalid_rows");
            }
            let cp = match row.checkpoint {
                Some(c) if c.character_id == cid => c,
                _ => return Some("invalid_rows"),
            };
            expected.insert(
                cid,
                ExpectedSafetyRow {
                    checkpoint: cp,
                    edge_id: row.edge_id,
                    repair_kind: row.repair_kind,
                },
            );
        }

        if !now_ok || !timestamp.is_finite() {
            return Some("invalid_clock");
        }
        let deadline = timestamp + self.timeout_ms;
        if !deadline.is_finite() {
            return Some("invalid_clock");
        }

        self.pending = Some(PendingSafetyRequest {
            kind,
            msg_id,
            deadline,
            expected,
        });
        None
    }

    pub fn check_post(&mut self, msg_id: &str, post_ok: bool) -> bool {
        if post_ok {
            return false;
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.msg_id == msg_id)
        {
            self.pending = None;
            return true;
        }
        false
    }

    pub fn on_message_header(
        &mut self,
        msg_type: Option<&str>,
        worker_epoch: Option<&str>,
        msg_id: Option<&str>,
        fault_msg_id: Option<&str>,
        current_ok: bool,
    ) -> SafetyHeaderAction {
        let Some(pending) = self.pending.as_ref() else {
            return SafetyHeaderAction::Ignore;
        };
        if !current_ok {
            self.pending = None;
            return SafetyHeaderAction::Refuse("stale");
        }
        if msg_type == Some("fault")
            && worker_epoch == Some(self.epoch.as_str())
            && fault_msg_id == Some(pending.msg_id.as_str())
        {
            self.pending = None;
            return SafetyHeaderAction::Refuse("worker_refused");
        }
        if worker_epoch != Some(self.epoch.as_str())
            || msg_id != Some(pending.msg_id.as_str())
            || msg_type != Some(pending.kind.ack_wire_type())
        {
            return SafetyHeaderAction::Ignore;
        }
        SafetyHeaderAction::CheckAck
    }

    pub fn verify_ack(
        &mut self,
        msg_id: &str,
        now_ok: bool,
        timestamp: f64,
        envelope_ok: bool,
        results_is_array: bool,
        results: &[SafetyAckResultIn],
        totals_valid_obj: bool,
        totals: &SafetyTotalsIn,
    ) -> &'static str {
        let Some(pending) = self.pending.as_ref() else {
            return "none";
        };
        if pending.msg_id != msg_id {
            return "none";
        }
        if !now_ok || !timestamp.is_finite() {
            self.pending = None;
            return "invalid_clock";
        }
        if timestamp >= pending.deadline {
            self.pending = None;
            return "timeout";
        }
        let payload_ok = envelope_ok
            && Self::exact_results_ok(pending, results_is_array, results)
            && totals_valid_obj
            && is_safe_nonneg_int(totals.state_repairs).is_some()
            && is_safe_nonneg_int(totals.coverage_repairs).is_some()
            && is_safe_nonneg_int(totals.orphan_repairs).is_some();
        if !payload_ok {
            self.pending = None;
            return "invalid_ack";
        }
        "ok"
    }

    fn exact_results_ok(
        pending: &PendingSafetyRequest,
        results_is_array: bool,
        results: &[SafetyAckResultIn],
    ) -> bool {
        if !results_is_array
            || results.len() != pending.expected.len()
            || results.len() > SAFETY_MAX_BATCH
        {
            return false;
        }
        let mut seen = HashSet::with_capacity(results.len());
        for r in results {
            let cid = match is_safe_nonneg_int(r.character_id) {
                Some(id) if id > 0 => id,
                _ => return false,
            };
            let Some(requested) = pending.expected.get(&cid) else {
                return false;
            };
            if !seen.insert(cid) {
                return false;
            }
            if is_safe_nonneg_int(r.worker_version).is_none() {
                return false;
            }
            let Some(ref cp) = r.checkpoint else {
                return false;
            };
            if *cp != requested.checkpoint {
                return false;
            }
            if !r.observed_is_null && r.observed_checkpoint.is_none() {
                return false;
            }
            match pending.kind {
                SafetyKind::Presence => {
                    let ok_status = matches!(
                        r.normal_status.as_deref(),
                        Some("covered" | "deferred" | "ineligible" | "uncovered")
                    );
                    if !ok_status || !r.normal_reason_is_string {
                        return false;
                    }
                }
                SafetyKind::Repair => {
                    if r.edge_id != requested.edge_id || r.repair_kind != requested.repair_kind {
                        return false;
                    }
                    let ok_status = matches!(
                        r.status.as_deref(),
                        Some("accepted" | "covered" | "deferred" | "stale" | "ineligible")
                    );
                    if !ok_status || !r.reason_is_string {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn fail_pending(&mut self, msg_id: &str) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.msg_id == msg_id)
        {
            self.pending = None;
            return true;
        }
        false
    }

    pub fn complete_pending(&mut self, msg_id: &str) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.msg_id == msg_id)
        {
            self.pending = None;
            return true;
        }
        false
    }

    pub fn pulse(&mut self, timestamp: f64, current_ok: bool) -> Option<&'static str> {
        let pending = self.pending.as_ref()?;
        if !current_ok {
            self.pending = None;
            return Some("stale");
        }
        if timestamp.is_finite() && timestamp >= pending.deadline {
            self.pending = None;
            return Some("timeout");
        }
        None
    }

    pub fn dispose(&mut self) -> bool {
        if self.disposed {
            return false;
        }
        self.disposed = true;
        self.pending.take().is_some()
    }
}

// ===========================================================================
// 3. FloorAwareActivationPolicy (`floor_*`, `FloorVisibilityCache`)
// ===========================================================================

#[inline]
pub fn js_to_int32(v: f64) -> i32 {
    if !v.is_finite() || v == 0.0 {
        return 0;
    }
    let int = v.trunc();
    let two32 = 4_294_967_296.0_f64;
    let rem = int.rem_euclid(two32);
    if rem >= 2_147_483_648.0 {
        (rem - two32) as i32
    } else {
        rem as i32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FloorQuantizedKey {
    pub px: i32,
    pub py: i32,
    pub pz_bits: u64,
    pub cx: i32,
    pub cy: i32,
    pub cz_bits: u64,
}

impl FloorQuantizedKey {
    #[inline]
    pub fn from_coords(px: f64, py: f64, pz: f64, cx: f64, cy: f64, cz: f64) -> Self {
        Self {
            px: js_to_int32(px) >> 4,
            py: js_to_int32(py) >> 4,
            pz_bits: f64_key(js_round(pz / 64.0)),
            cx: js_to_int32(cx) >> 4,
            cy: js_to_int32(cy) >> 4,
            cz_bits: f64_key(js_round(cz / 64.0)),
        }
    }

    pub fn format_js_key(px: f64, py: f64, pz: f64, cx: f64, cy: f64, cz: f64) -> String {
        let qpx = js_to_int32(px) >> 4;
        let qpy = js_to_int32(py) >> 4;
        let qpz = js_round(pz / 64.0);
        let qcx = js_to_int32(cx) >> 4;
        let qcy = js_to_int32(cy) >> 4;
        let qcz = js_round(cz / 64.0);
        let pz_norm = if qpz == 0.0 { 0.0 } else { qpz };
        let cz_norm = if qcz == 0.0 { 0.0 } else { qcz };
        format!("{qpx}:{qpy}:{pz_norm}>{qcx}:{qcy}:{cz_norm}")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloorDecision {
    pub accepted: bool,
    pub reason: &'static str,
    pub delta_z: Option<f64>,
    pub distance: Option<f64>,
    pub cached: bool,
}

#[derive(Debug, Clone)]
struct FloorCacheEntry {
    expires_at: f64,
    accepted: bool,
    delta_z: f64,
    distance: f64,
}

#[derive(Debug, Default)]
pub struct FloorVisibilityCache {
    order: VecDeque<FloorQuantizedKey>,
    map: HashMap<FloorQuantizedKey, FloorCacheEntry>,
}

impl FloorVisibilityCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.map.clear();
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn get(&self, key: &FloorQuantizedKey, timestamp: f64) -> Option<FloorDecision> {
        let entry = self.map.get(key)?;
        if !(entry.expires_at > timestamp) {
            return None;
        }
        Some(FloorDecision {
            accepted: entry.accepted,
            reason: if entry.accepted {
                "visible_slope"
            } else {
                "blocked_or_floor"
            },
            delta_z: Some(entry.delta_z),
            distance: Some(entry.distance),
            cached: true,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_and_prune(
        &mut self,
        key: FloorQuantizedKey,
        visible: bool,
        delta_z: f64,
        distance: f64,
        timestamp: f64,
        cache_ms: f64,
        cache_limit: f64,
    ) -> FloorDecision {
        let ms = js_max(0.0, if cache_ms.is_nan() { 0.0 } else { cache_ms });
        let lim_raw = if cache_limit == 0.0 || cache_limit.is_nan() {
            2048.0
        } else {
            cache_limit
        };
        let lim_f = js_max(1.0, lim_raw);
        let limit = if !lim_f.is_finite() || lim_f >= (usize::MAX as f64) {
            usize::MAX
        } else {
            (lim_f as usize).max(1)
        };

        let entry = FloorCacheEntry {
            expires_at: timestamp + ms,
            accepted: visible,
            delta_z,
            distance,
        };
        if let Some(existing) = self.map.get_mut(&key) {
            *existing = entry;
        } else {
            self.map.insert(key, entry);
            self.order.push_back(key);
        }

        // Exact JS Map insertion-order pruning:
        // for (const [k, e] of map) { if (e.expiresAt > timestamp && map.size <= limit) break; map.delete(k); }
        while let Some(front_key) = self.order.front().copied() {
            let keep = match self.map.get(&front_key) {
                Some(e) => e.expires_at > timestamp && self.map.len() <= limit,
                None => false,
            };
            if keep {
                break;
            }
            self.order.pop_front();
            self.map.remove(&front_key);
        }

        FloorDecision {
            accepted: visible,
            reason: if visible {
                "visible_slope"
            } else {
                "blocked_or_floor"
            },
            delta_z: Some(delta_z),
            distance: Some(distance),
            cached: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloorPreCheckOut {
    pub resolved: bool,
    pub accepted: bool,
    pub reason: &'static str,
    pub delta_z: Option<f64>,
    pub distance: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
pub fn floor_pre_check(
    is_exception: bool,
    px: f64,
    py: f64,
    pz: f64,
    cx: f64,
    cy: f64,
    cz: f64,
    direct_z: f64,
) -> FloorPreCheckOut {
    if is_exception {
        return FloorPreCheckOut {
            resolved: true,
            accepted: true,
            reason: "gameplay_exception",
            delta_z: None,
            distance: None,
        };
    }

    if !px.is_finite()
        || !py.is_finite()
        || !pz.is_finite()
        || !cx.is_finite()
        || !cy.is_finite()
        || !cz.is_finite()
    {
        return FloorPreCheckOut {
            resolved: true,
            accepted: true,
            reason: "missing_location",
            delta_z: None,
            distance: None,
        };
    }

    let delta_z = (cz - pz).abs();
    let distance = (cx - px).hypot(cy - py);
    let dz_raw = if direct_z == 0.0 || direct_z.is_nan() {
        1200.0
    } else {
        direct_z
    };
    let direct_limit = js_max(0.0, dz_raw);
    if delta_z <= direct_limit {
        return FloorPreCheckOut {
            resolved: true,
            accepted: true,
            reason: "near_height",
            delta_z: Some(delta_z),
            distance: Some(distance),
        };
    }

    FloorPreCheckOut {
        resolved: false,
        accepted: false,
        reason: "",
        delta_z: Some(delta_z),
        distance: Some(distance),
    }
}

// ===========================================================================
// 4. ColdClock (`clock_*`)
// ===========================================================================

pub const FIRST_STEP_MS: f64 = 60000.0;

#[inline]
fn or_zero(v: f64) -> f64 {
    if v == 0.0 || v.is_nan() {
        0.0
    } else {
        v
    }
}

#[inline]
pub fn clock_own(last_resolved_at: f64, hunted_through: f64) -> f64 {
    js_max(or_zero(last_resolved_at), or_zero(hunted_through))
}

#[inline]
pub fn clock_done_at(done_at: f64) -> Option<f64> {
    if done_at > 0.0 {
        Some(done_at.ceil())
    } else {
        None
    }
}

#[inline]
pub fn clock_since(
    has_event_wait: bool,
    last_resolved_at: f64,
    hunted_through: f64,
    timestamp: f64,
) -> f64 {
    if has_event_wait {
        return timestamp;
    }
    let owned = clock_own(last_resolved_at, hunted_through);
    if owned != 0.0 && !owned.is_nan() {
        owned
    } else {
        timestamp - FIRST_STEP_MS
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColdStepOut {
    pub timestamp: f64,
    pub elapsed_ms: f64,
}

#[inline]
pub fn clock_step(
    has_event_wait: bool,
    last_resolved_at: f64,
    hunted_through: f64,
    now: f64,
) -> ColdStepOut {
    let owned = clock_own(last_resolved_at, hunted_through);
    let timestamp = js_max(or_zero(now), owned).ceil();
    let start = clock_since(has_event_wait, last_resolved_at, hunted_through, timestamp);
    ColdStepOut {
        timestamp,
        elapsed_ms: js_max(0.0, timestamp - start),
    }
}

#[inline]
pub fn clock_handed_at(at: f64, last_resolved_at: f64) -> f64 {
    js_max(at, or_zero(last_resolved_at))
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColdVitalsOut {
    pub hp: f64,
    pub mp: f64,
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn clock_fill_vitals(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    rate_hp: f64,
    rate_mp: f64,
    ms: f64,
    regen_tick_ms: f64,
) -> ColdVitalsOut {
    let ticks = js_max(0.0, or_zero(ms)) / regen_tick_ms;
    ColdVitalsOut {
        hp: js_min(max_hp, hp + rate_hp * ticks),
        mp: js_min(max_mp, mp + rate_mp * ticks),
    }
}

#[inline]
pub fn clock_pet_heal_hp(
    hp: f64,
    max_hp: f64,
    rev_hp: f64,
    ms: f64,
    regen_tick_ms: f64,
) -> f64 {
    js_min(
        max_hp,
        hp + or_zero(rev_hp) * js_max(0.0, ms) / regen_tick_ms,
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColdSeatRiseOut {
    pub sat: f64,
    pub new_at: f64,
    pub new_seated_ms: f64,
    pub up: bool,
    pub rest_until: Option<f64>,
}

#[inline]
pub fn clock_seat_rise(
    clock_at: f64,
    clock_seated_ms: f64,
    need_ms: f64,
    bound: f64,
) -> ColdSeatRiseOut {
    let end = clock_at + need_ms;
    let sat = js_max(0.0, js_min(end, bound) - clock_at);
    let new_seated_ms = clock_seated_ms + sat;
    if end > bound {
        ColdSeatRiseOut {
            sat,
            new_at: clock_at,
            new_seated_ms,
            up: false,
            rest_until: Some(end.ceil()),
        }
    } else {
        ColdSeatRiseOut {
            sat,
            new_at: end,
            new_seated_ms,
            up: true,
            rest_until: None,
        }
    }
}

#[inline]
pub fn clock_end(clock_at: f64, bound: f64) -> f64 {
    js_max(bound, clock_at)
}

// ===========================================================================
// Unit Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_cp(cid: i64, updated_at: i64) -> SafetyCheckpoint {
        SafetyCheckpoint {
            character_id: cid,
            phase: "cold".to_owned(),
            activity: "hunting".to_owned(),
            simulation_revision: 1,
            activity_started_at: 100,
            next_resolve_at: 900_000,
            last_resolved_at: 0,
            last_hot_at: 0,
            updated_at,
        }
    }

    #[test]
    fn test_trip_run_ms_and_arrival_at() {
        assert_eq!(trip_run_ms(0.0, 0.0, 2400.0, 0.0), 20000.0);
        assert_eq!(trip_run_ms(0.0, 0.0, 0.0, 0.0), 0.0);
        assert_eq!(trip_arrival_at(1000.0, 0.0), 26000.0);
        assert_eq!(trip_arrival_at(1000.0, f64::NAN), 26000.0);
        assert_eq!(trip_arrival_at(1000.0, 200.0), 2000.0);
        assert_eq!(trip_arrival_at(1000.0, 5000.0), 6000.0);
    }

    #[test]
    fn test_trip_town_plan_karma_and_scroll() {
        let karma_refused = trip_town_plan(
            22000.0, 140000.0, 83396.0, 147904.0, true, 15631.0, 142885.0, true, false, false,
            83396.0, 147904.0, true, 1.0, true, true, 20000.0,
        );
        assert!(karma_refused.is_none());

        let karma_floran = trip_town_plan(
            22000.0, 140000.0, 17144.0, 170156.0, true, 15631.0, 142885.0, true, false, true,
            15631.0, 142885.0, true, 0.0, true, true, 20000.0,
        )
        .unwrap();
        assert!(karma_floran.karma_walk);
        assert_eq!(karma_floran.method, "walk");
        assert!(!karma_floran.scroll);

        let soe = trip_town_plan(
            22000.0, 140000.0, 83396.0, 147904.0, true, 15631.0, 142885.0, true, false, false,
            83396.0, 147904.0, true, 1.0, false, true, 20000.0,
        )
        .unwrap();
        assert_eq!(soe.method, "soe_gatekeeper");
        assert!(soe.scroll);
        assert_eq!(soe.duration_ms, 25000.0);

        // NaN coordinates must fail closed on in_start
        let nan_from = trip_town_plan(
            f64::NAN, 0.0, 0.0, 0.0, true, 0.0, 0.0, true, true, false, 0.0, 0.0, true, 0.0,
            false, true, 20000.0,
        )
        .unwrap();
        assert!(!nan_from.here);
    }

    #[test]
    fn test_teleport_table_spot_plan() {
        let coords = [122881.0, 110792.0, 15631.0, 142885.0];
        let towns = vec!["dion_town".to_owned()];
        let edges = [0, 0, 2, 0, 1, 0];
        let table = ColdTeleportTable::new(&coords, &towns, &edges).unwrap();

        let far = table.spot_plan(
            22000.0,
            140000.0,
            123381.0,
            110792.0,
            false,
            15631.0,
            142885.0,
            Some("dion_town"),
            20000.0,
        );
        assert_eq!(far.method, "gatekeeper_spot");
        assert_eq!(far.teleport_index, 0);
        assert_eq!(far.start_ms, 30000.0);
        assert_eq!(far.duration_ms, 30000.0 + trip_run_ms(122881.0, 110792.0, 123381.0, 110792.0));

        let karma = table.spot_plan(
            22000.0,
            140000.0,
            123381.0,
            110792.0,
            true,
            15631.0,
            142885.0,
            Some("dion_town"),
            20000.0,
        );
        assert_eq!(karma.method, "walk");
        assert_eq!(karma.teleport_index, -1);
    }

    #[test]
    fn test_position_at_interpolation_and_nan() {
        let before = trip_position_at(
            true, 1000.0, 3000.0, 3000.0, 0.0, 0.0, 0.0, 100.0, 200.0, -50.0, 500.0,
        );
        assert_eq!(before.mode, 1);

        let mid = trip_position_at(
            true, 1000.0, 3000.0, 3000.0, 0.0, 0.0, 0.0, 100.0, 200.0, -50.0, 2000.0,
        );
        assert_eq!(mid.mode, 2);
        assert_eq!((mid.loc_x, mid.loc_y, mid.loc_z), (50.0, 100.0, -25.0));

        let after_no_run = trip_position_at(
            false, 1000.0, 3000.0, 3000.0, 0.0, 0.0, 0.0, 100.0, 200.0, -50.0, 3000.0,
        );
        assert_eq!(after_no_run.mode, 0);

        let nan_ts = trip_position_at(
            true, 1000.0, 3000.0, 3000.0, 0.0, 0.0, 0.0, 100.0, 200.0, -50.0, f64::NAN,
        );
        assert_eq!(nan_ts.mode, 2);
        assert!(nan_ts.loc_x.is_nan());
    }

    #[test]
    fn test_safety_state_lifecycle_and_validation() {
        assert_eq!(
            safety_validate_config(true, "", 50.0),
            Some("invalid_safety_epoch")
        );
        assert_eq!(
            safety_validate_config(true, "ok", f64::NAN),
            Some("invalid_safety_timeout")
        );
        // 81 Cyrillic chars = 162 UTF-8 bytes, but 81 UTF-16 code units (<= 160)
        assert_eq!(safety_validate_config(true, &"а".repeat(81), 50.0), None);
        assert_eq!(
            safety_validate_config(true, &"а".repeat(161), 50.0),
            Some("invalid_safety_epoch")
        );

        let mut st = ColdSafetyState::new("epoch-1".to_owned(), "safety:uuid".to_owned(), 50.0)
            .expect("valid");

        let prep = st.prepare_request("presence", true, 1.0, true);
        assert!(prep.ok);
        let msg_id = prep.msg_id.unwrap();
        assert_eq!(msg_id, "safety:uuid:1");

        let rows = vec![SafetyRequestRowIn {
            raw_character_id: 1.0,
            checkpoint: Some(mk_cp(1, 1000)),
            edge_id: None,
            repair_kind: None,
        }];
        assert_eq!(st.commit_request(msg_id.clone(), "presence", rows, true, 1000.0), None);

        // Busy while pending
        let busy = st.prepare_request("presence", true, 1.0, true);
        assert_eq!(busy.reason, Some("busy"));

        // Mismatched ACK ignored
        assert_eq!(
            st.on_message_header(
                Some("worker_presence_ack"),
                Some("other-epoch"),
                Some(&msg_id),
                None,
                true,
            ),
            SafetyHeaderAction::Ignore
        );

        // Matched ACK verified & completed
        assert_eq!(
            st.on_message_header(
                Some("worker_presence_ack"),
                Some("epoch-1"),
                Some(&msg_id),
                None,
                true,
            ),
            SafetyHeaderAction::CheckAck
        );
        let bad_results = vec![SafetyAckResultIn {
            character_id: 1.0,
            worker_version: 0.0,
            checkpoint: Some(mk_cp(1, 1001)), // mutated!
            observed_is_null: true,
            observed_checkpoint: None,
            normal_status: Some("uncovered".to_owned()),
            normal_reason_is_string: true,
            edge_id: None,
            repair_kind: None,
            status: None,
            reason_is_string: false,
        }];
        let totals = SafetyTotalsIn {
            state_repairs: 0.0,
            coverage_repairs: 0.0,
            orphan_repairs: 0.0,
        };
        assert_eq!(
            st.verify_ack(&msg_id, true, 1049.0, true, true, &bad_results, true, &totals),
            "invalid_ack"
        );
        assert_eq!(st.pulse(2000.0, true), None); // cleared on bad payload

        // Timeout via pulse
        let p2 = st.prepare_request("repair", true, 1.0, true);
        let id2 = p2.msg_id.unwrap();
        let rows2 = vec![SafetyRequestRowIn {
            raw_character_id: 2.0,
            checkpoint: Some(mk_cp(2, 1000)),
            edge_id: Some("edge-a".to_owned()),
            repair_kind: Some("orphan".to_owned()),
        }];
        assert_eq!(st.commit_request(id2.clone(), "repair", rows2, true, 1000.0), None);
        assert_eq!(st.pulse(1049.0, true), None);
        assert_eq!(st.pulse(1050.0, true), Some("timeout"));
        assert!(st.dispose() == false); // nothing pending when disposed
        assert_eq!(st.prepare_request("presence", true, 1.0, true).reason, Some("disposed"));
    }

    #[test]
    fn test_floor_pre_check_and_cache() {
        let ex = floor_pre_check(true, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1200.0);
        assert!(ex.resolved && ex.accepted && ex.reason == "gameplay_exception");

        let miss = floor_pre_check(false, f64::NAN, 0.0, 0.0, 1.0, 1.0, 1.0, 1200.0);
        assert!(miss.resolved && miss.accepted && miss.reason == "missing_location");

        let near = floor_pre_check(false, 0.0, 0.0, 0.0, 300.0, 400.0, 600.0, 1200.0);
        assert!(near.resolved && near.accepted && near.reason == "near_height");
        assert_eq!(near.distance, Some(500.0));

        let mut cache = FloorVisibilityCache::new();
        let k1 = FloorQuantizedKey::from_coords(100.0, 200.0, -3000.0, 150.0, 250.0, -5000.0);
        let k2 = FloorQuantizedKey::from_coords(1000.0, 200.0, -3000.0, 150.0, 250.0, -5000.0);
        cache.set_and_prune(k1, false, 2000.0, 70.0, 1000.0, 100.0, 1.0);
        assert!(cache.get(&k1, 1050.0).is_some());
        assert!(cache.get(&k1, 1100.0).is_none()); // expired at exact boundary
        cache.set_and_prune(k2, true, 2000.0, 850.0, 1050.0, 100.0, 1.0);
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&k1, 1050.0).is_none());
        assert!(cache.get(&k2, 1050.0).is_some());
    }

    #[test]
    fn test_cold_clock_functions() {
        assert_eq!(clock_own(100.0, 50.0), 100.0);
        assert_eq!(clock_own(f64::NAN, 50.0), 50.0);
        assert_eq!(clock_done_at(0.0), None);
        assert_eq!(clock_done_at(100.1), Some(101.0));

        let s = clock_step(false, 0.0, 0.0, 100_000.0);
        assert_eq!(s.timestamp, 100_000.0);
        assert_eq!(s.elapsed_ms, FIRST_STEP_MS);

        let w = clock_step(true, 10_000.0, 0.0, 100_000.0);
        assert_eq!(w.elapsed_ms, 0.0);

        let v = clock_fill_vitals(10.0, 100.0, 5.0, 50.0, 3.0, 1.5, 6000.0, 3000.0);
        assert_eq!(v.hp, 16.0);
        assert_eq!(v.mp, 8.0);

        let rise_up = clock_seat_rise(1000.0, 0.0, 500.0, 2000.0);
        assert!(rise_up.up);
        assert_eq!(rise_up.sat, 500.0);
        assert_eq!(rise_up.new_at, 1500.0);
        assert_eq!(rise_up.rest_until, None);

        let rise_past = clock_seat_rise(1000.0, 0.0, 1500.0, 2000.0);
        assert!(!rise_past.up);
        assert_eq!(rise_past.sat, 1000.0);
        assert_eq!(rise_past.new_at, 1000.0);
        assert_eq!(rise_past.rest_until, Some(2500.0));
    }
}
