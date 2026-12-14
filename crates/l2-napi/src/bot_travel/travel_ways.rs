//! Worker-safe Node-API bindings for `l2_bot_travel_core::travel_ways`:
//! `TownWays`, `TravelRoutes`, `TownGateCatalog`, `TownNavigation`, and `TownTraffic`.

use std::collections::HashMap;

use l2_bot_travel_core::travel_ways::{
    self, AdaptPlan, TownNavCache, TownTrafficEngine, TownWayEngine, TravelRouteTable,
    GATEKEEPER_TOWNS, TOWNS, TOWN_GATES,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[inline]
fn exact_i32(v: f64) -> Option<i32> {
    if v.is_finite() && v.fract() == 0.0 && v >= i32::MIN as f64 && v <= i32::MAX as f64 {
        Some(v as i32)
    } else {
        None
    }
}

#[inline]
fn exact_u32(v: f64) -> Option<u32> {
    if v.is_finite() && v.fract() == 0.0 && v >= 0.0 && v <= u32::MAX as f64 {
        Some(v as u32)
    } else {
        None
    }
}

#[inline]
fn exact_u8(v: f64) -> Option<u8> {
    if v.is_finite() && v.fract() == 0.0 && v >= 0.0 && v <= u8::MAX as f64 {
        Some(v as u8)
    } else {
        None
    }
}

// ============================================================================
// 1. TownWays (`bot_travel_ways_*`)
// ============================================================================

#[napi]
pub struct BotTravelWaysEngine {
    inner: TownWayEngine,
}

#[napi]
pub fn bot_travel_ways_create() -> BotTravelWaysEngine {
    BotTravelWaysEngine {
        inner: TownWayEngine::new(),
    }
}

#[napi]
impl BotTravelWaysEngine {
    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn way_count(&self) -> u32 {
        self.inner.way_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn add_town_spur(
        &mut self,
        town_key: String,
        has_npc_id: bool,
        npc_id: f64,
        has_npc_at: bool,
        npc_x: f64,
        npc_y: f64,
        npc_z: f64,
        back_flat: Float64Array,
        into_mode: f64,
        into_flat: Float64Array,
    ) -> Result<()> {
        let npc_opt = if has_npc_id {
            let Some(id) = exact_i32(npc_id) else {
                return Err(Error::from_reason("npc_id must be a 32-bit integer"));
            };
            Some(id)
        } else {
            None
        };
        let Some(mode) = exact_u8(into_mode) else {
            return Err(Error::from_reason("into_mode must be 0, 1, or 2"));
        };
        let npc_at = if has_npc_at {
            Some([npc_x, npc_y, npc_z])
        } else {
            None
        };
        self.inner
            .add_town_spur(&town_key, npc_opt, npc_at, &back_flat, mode, &into_flat)
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn add_way(
        &mut self,
        spot_id: String,
        town_key: String,
        out_flat: Float64Array,
        has_explicit_back: bool,
        back_flat: Float64Array,
        spurs_flat: Float64Array,
        spur_lengths: Uint32Array,
    ) -> Result<u32> {
        self.inner
            .add_way(
                &spot_id,
                &town_key,
                &out_flat,
                has_explicit_back,
                &back_flat,
                &spurs_flat,
                &spur_lengths,
            )
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn lookup_way_idx(&self, spot_id: String) -> Option<u32> {
        self.inner.lookup_way_idx(&spot_id)
    }

    #[napi]
    pub fn way_into_idx(
        &self,
        way_idx: f64,
        has_to: bool,
        tx: f64,
        ty: f64,
        tz: f64,
    ) -> i32 {
        let Some(idx) = exact_u32(way_idx) else {
            return -1;
        };
        let to = if has_to { Some([tx, ty, tz]) } else { None };
        self.inner.way_into_idx(idx as usize, to)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn way_point_by_idx(
        &self,
        way_idx: f64,
        fx: f64,
        fy: f64,
        fz: f64,
        outward: bool,
        in_town: bool,
        has_to: bool,
        tx: f64,
        ty: f64,
        tz: f64,
    ) -> Option<Vec<f64>> {
        let idx = exact_u32(way_idx)? as usize;
        let to = if has_to { Some([tx, ty, tz]) } else { None };
        self.inner
            .way_point_by_idx(idx, fx, fy, fz, outward, in_town, to)
            .map(|p| vec![p[0], p[1], p[2]])
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn service_route(
        &self,
        town_key: String,
        fx: f64,
        fy: f64,
        fz: f64,
        npc_id: f64,
        npc_x: f64,
        npc_y: f64,
        npc_z: f64,
    ) -> Option<Float64Array> {
        let npc_id = exact_i32(npc_id)?;
        self.inner
            .service_route(&town_key, fx, fy, fz, npc_id, npc_x, npc_y, npc_z)
            .map(Float64Array::new)
    }
}

#[napi]
pub fn bot_travel_ways_reached_on(
    points_flat: Float64Array,
    fx: f64,
    fy: f64,
    fz: f64,
    first_reach: f64,
) -> Result<i32> {
    travel_ways::reached_on_flat(&points_flat, fx, fy, fz, first_reach).map_err(Error::from_reason)
}

#[napi]
pub fn bot_travel_ways_next(
    points_flat: Float64Array,
    fx: f64,
    fy: f64,
    fz: f64,
) -> Result<Option<Vec<f64>>> {
    travel_ways::next_on_flat(&points_flat, fx, fy, fz)
        .map(|opt| opt.map(|p| vec![p[0], p[1], p[2]]))
        .map_err(Error::from_reason)
}

#[napi]
pub fn bot_travel_ways_at_start(
    sx: f64,
    sy: f64,
    sz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
) -> bool {
    travel_ways::at_start(sx, sy, sz, tx, ty, tz)
}

#[napi]
pub fn bot_travel_ways_leads_closer(
    fx: f64,
    fy: f64,
    tx: f64,
    ty: f64,
    ex: f64,
    ey: f64,
) -> bool {
    travel_ways::leads_closer(fx, fy, tx, ty, ex, ey)
}

#[napi]
pub fn bot_travel_ways_pick_into_idx(
    npcs_flat: Float64Array,
    has_into: Uint8Array,
    tx: f64,
    ty: f64,
    tz: f64,
) -> Result<i32> {
    travel_ways::pick_into_idx(&npcs_flat, &has_into, tx, ty, tz).map_err(Error::from_reason)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_travel_ways_way_point_slice(
    points_flat: Float64Array,
    spurs_flat: Float64Array,
    spur_lengths: Uint32Array,
    fx: f64,
    fy: f64,
    fz: f64,
    outward: bool,
    in_town: bool,
) -> Result<Option<Vec<f64>>> {
    travel_ways::way_point_slice(
        &points_flat,
        &spurs_flat,
        &spur_lengths,
        fx,
        fy,
        fz,
        outward,
        in_town,
    )
    .map(|opt| opt.map(|p| vec![p[0], p[1], p[2]]))
    .map_err(Error::from_reason)
}

#[napi]
pub fn bot_travel_ways_town_name(town_key: String) -> Option<String> {
    travel_ways::town_idx_by_key(&town_key).map(|idx| TOWNS[idx].name.to_string())
}

#[napi]
pub fn bot_travel_ways_town_key(town_name: String) -> Option<String> {
    travel_ways::town_key_by_name(&town_name).map(str::to_string)
}

// ============================================================================
// 2. TravelRoutes (`bot_travel_routes_*`)
// ============================================================================

#[napi(object)]
pub struct JsTravelRouteStep {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub fee: u32,
    pub npc_id: u32,
    pub destination_id: u32,
}

#[napi(object)]
pub struct JsTravelRoute {
    pub fee: u32,
    pub hops: u32,
    pub steps: Vec<JsTravelRouteStep>,
}

#[napi(object)]
pub struct JsTeleportPoint {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub hops: HashMap<String, u32>,
}

#[napi(object)]
pub struct JsBetweenPlan {
    pub start_key: String,
    pub destination_key: String,
    pub gate_key: String,
}

#[napi]
pub fn bot_travel_routes_gatekeeper_towns() -> HashMap<String, String> {
    GATEKEEPER_TOWNS
        .iter()
        .map(|&(npc_id, town_key)| (npc_id.to_string(), town_key.to_string()))
        .collect()
}

#[napi]
pub fn bot_travel_routes_route(from_key: String, to_key: String) -> Option<JsTravelRoute> {
    let route = TravelRouteTable::global().route(&from_key, &to_key)?;
    Some(JsTravelRoute {
        fee: route.fee,
        hops: route.hops,
        steps: route
            .steps
            .iter()
            .map(|s| JsTravelRouteStep {
                loc_x: s.loc_x,
                loc_y: s.loc_y,
                loc_z: s.loc_z,
                fee: s.fee,
                npc_id: s.npc_id,
                destination_id: s.destination_id,
            })
            .collect(),
    })
}

#[napi]
pub fn bot_travel_routes_teleport_points() -> Vec<JsTeleportPoint> {
    TravelRouteTable::global()
        .teleport_points()
        .iter()
        .map(|p| JsTeleportPoint {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
            loc_z: p.loc_z,
            hops: p
                .hops
                .iter()
                .map(|&(k, h)| (k.to_string(), h))
                .collect(),
        })
        .collect()
}

#[napi]
pub fn bot_travel_routes_landing_town_key(x: f64, y: f64, z: f64) -> String {
    let idx = travel_ways::landing_town_idx(x, y, z);
    TOWNS[idx].key.to_string()
}

#[napi]
pub fn bot_travel_routes_between(
    fx: f64,
    fy: f64,
    fz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
) -> JsBetweenPlan {
    let plan = travel_ways::travel_routes_between(fx, fy, fz, tx, ty, tz);
    JsBetweenPlan {
        start_key: plan.start_key.to_string(),
        destination_key: plan.destination_key.to_string(),
        gate_key: plan.gate_key.to_string(),
    }
}

// ============================================================================
// 3. TownGateCatalog (`bot_town_gate_*`)
// ============================================================================

#[napi(object)]
pub struct JsGatePoint {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsTownGate {
    pub id: String,
    pub inside: JsGatePoint,
    pub passage: JsGatePoint,
    pub outside: JsGatePoint,
}

#[napi(object)]
pub struct JsTownGateGroup {
    pub town_name: String,
    pub gates: Vec<JsTownGate>,
}

fn gate_pt(p: [f64; 3]) -> JsGatePoint {
    JsGatePoint {
        loc_x: p[0],
        loc_y: p[1],
        loc_z: p[2],
    }
}

#[napi]
pub fn bot_town_gate_catalog() -> Vec<JsTownGateGroup> {
    TOWN_GATES
        .iter()
        .map(|group| JsTownGateGroup {
            town_name: group.town_name.to_string(),
            gates: group
                .gates
                .iter()
                .map(|g| JsTownGate {
                    id: g.id.to_string(),
                    inside: gate_pt(g.inside),
                    passage: gate_pt(g.passage),
                    outside: gate_pt(g.outside),
                })
                .collect(),
        })
        .collect()
}

#[napi]
pub fn bot_town_gate_best_idx(
    town_name: String,
    fx: f64,
    fy: f64,
    tx: f64,
    ty: f64,
    entering: bool,
) -> i32 {
    travel_ways::best_gate_idx(&town_name, fx, fy, tx, ty, entering)
}

#[napi]
pub fn bot_town_gate_is_gate_point(x: f64, y: f64, z: f64) -> bool {
    travel_ways::is_gate_point(x, y, z)
}

// ============================================================================
// 4. TownNavigation (`bot_town_nav_*`)
// ============================================================================

#[napi(object)]
pub struct JsNavPin {
    pub entry_gen: u32,
    pub pin_id: u32,
}

#[napi(object)]
pub struct JsAdaptPlan {
    pub status: u32,
    pub points_flat: Float64Array,
    pub check_join: bool,
    pub join_x: f64,
    pub join_y: f64,
    pub join_z: f64,
    pub check_end: bool,
    pub last_x: f64,
    pub last_y: f64,
    pub last_z: f64,
}

#[napi(object)]
pub struct JsNavMetrics {
    pub hits: u32,
    pub misses: u32,
    pub joined: u32,
    pub rejected_connectors: u32,
    pub evicted: u32,
    pub entries: u32,
    pub points: u32,
}

fn adapt_to_js(plan: AdaptPlan) -> JsAdaptPlan {
    JsAdaptPlan {
        status: plan.status as u32,
        points_flat: Float64Array::new(plan.points_flat),
        check_join: plan.check_join,
        join_x: plan.join_pt[0],
        join_y: plan.join_pt[1],
        join_z: plan.join_pt[2],
        check_end: plan.check_end,
        last_x: plan.last_pt[0],
        last_y: plan.last_pt[1],
        last_z: plan.last_pt[2],
    }
}

#[napi]
pub struct BotTownNavCache {
    inner: TownNavCache,
}

#[napi]
pub fn bot_town_nav_create() -> BotTownNavCache {
    BotTownNavCache {
        inner: TownNavCache::new(),
    }
}

#[napi]
impl BotTownNavCache {
    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn store(
        &mut self,
        key: String,
        path_flat: Float64Array,
        has_empty_path: bool,
        lanes_flat: Float64Array,
        lane_lengths: Uint32Array,
        has_orig_end: bool,
        orig_end_x: f64,
        orig_end_y: f64,
        orig_end_z: f64,
        now_ms: f64,
        track_metrics: bool,
    ) -> Result<()> {
        let orig_end = if has_orig_end {
            Some([orig_end_x, orig_end_y, orig_end_z])
        } else {
            None
        };
        let corridor = travel_ways::build_cached_corridor(
            &path_flat,
            has_empty_path,
            &lanes_flat,
            &lane_lengths,
            orig_end,
        )
        .map_err(Error::from_reason)?;
        self.inner.store(key, corridor, now_ms, track_metrics);
        Ok(())
    }

    #[napi]
    pub fn remove(&mut self, key: String, track_metrics: bool) -> bool {
        self.inner.remove(&key, track_metrics)
    }

    #[napi]
    pub fn has_fresh(&self, key: String, now_ms: f64) -> bool {
        self.inner.has_fresh(&key, now_ms)
    }

    #[napi]
    pub fn lookup_and_pin(
        &mut self,
        key: String,
        now_ms: f64,
        track_metrics: bool,
    ) -> Option<JsNavPin> {
        self.inner
            .lookup_and_pin(&key, now_ms, track_metrics)
            .map(|(entry_gen, pin_id)| JsNavPin { entry_gen, pin_id })
    }

    #[napi]
    pub fn release_pin(&mut self, pin_id: f64) {
        if let Some(id) = exact_u32(pin_id) {
            self.inner.release_pin(id);
        }
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn adapt_pinned(
        &mut self,
        pin_id: f64,
        actor_key: String,
        sx: f64,
        sy: f64,
        sz: f64,
        ex: f64,
        ey: f64,
        ez: f64,
        goal_radius: f64,
    ) -> Option<JsAdaptPlan> {
        let id = exact_u32(pin_id)?;
        self.inner
            .adapt_pinned(id, &actor_key, sx, sy, sz, ex, ey, ez, goal_radius)
            .map(adapt_to_js)
    }

    #[napi]
    pub fn touch_if_current(&mut self, key: String, expected_gen: f64) {
        if let Some(g) = exact_u32(expected_gen) {
            self.inner.touch_if_current(&key, g);
        }
    }

    #[napi]
    pub fn record_hit(&mut self, track_metrics: bool) {
        self.inner.record_hit(track_metrics);
    }

    #[napi]
    pub fn record_miss(&mut self, track_metrics: bool) {
        self.inner.record_miss(track_metrics);
    }

    #[napi]
    pub fn record_joined(&mut self, track_metrics: bool) {
        self.inner.record_joined(track_metrics);
    }

    #[napi]
    pub fn record_rejected_connector(&mut self, track_metrics: bool) {
        self.inner.record_rejected_connector(track_metrics);
    }

    #[napi]
    pub fn stats(&self) -> JsNavMetrics {
        let m = self.inner.stats();
        JsNavMetrics {
            hits: m.hits,
            misses: m.misses,
            joined: m.joined,
            rejected_connectors: m.rejected_connectors,
            evicted: m.evicted,
            entries: m.entries,
            points: m.points,
        }
    }
}

#[napi]
pub fn bot_town_nav_hash(value: String) -> u32 {
    travel_ways::nav_hash(&value)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_town_nav_key_of(
    exact: bool,
    town: Option<String>,
    priority: Option<f64>,
    rev: f64,
    sx: f64,
    sy: f64,
    sz: f64,
    ex: f64,
    ey: f64,
    ez: f64,
    goal_radius: f64,
    goal_z_tol: f64,
    max_nodes: Option<f64>,
) -> String {
    travel_ways::nav_key_of(
        exact,
        town.as_deref(),
        priority,
        rev,
        sx,
        sy,
        sz,
        ex,
        ey,
        ez,
        goal_radius,
        goal_z_tol,
        max_nodes,
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_town_nav_adapt_raw(
    path_flat: Float64Array,
    has_empty_path: bool,
    lanes_flat: Float64Array,
    lane_lengths: Uint32Array,
    has_orig_end: bool,
    orig_end_x: f64,
    orig_end_y: f64,
    orig_end_z: f64,
    actor_key: String,
    sx: f64,
    sy: f64,
    sz: f64,
    ex: f64,
    ey: f64,
    ez: f64,
    goal_radius: f64,
) -> Result<JsAdaptPlan> {
    let orig_end = if has_orig_end {
        Some([orig_end_x, orig_end_y, orig_end_z])
    } else {
        None
    };
    let corridor = travel_ways::build_cached_corridor(
        &path_flat,
        has_empty_path,
        &lanes_flat,
        &lane_lengths,
        orig_end,
    )
    .map_err(Error::from_reason)?;
    Ok(adapt_to_js(travel_ways::adapt_corridor(
        &corridor,
        &actor_key,
        sx,
        sy,
        sz,
        ex,
        ey,
        ez,
        goal_radius,
    )))
}

// ============================================================================
// 5. TownTraffic (`bot_town_traffic_*`)
// ============================================================================

#[napi(object)]
pub struct JsTrafficNeighbor {
    pub id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub cell: String,
    pub at: f64,
    pub vx: f64,
    pub vy: f64,
    pub distance: f64,
}

#[napi(object)]
pub struct JsSteerBegin {
    pub status: u32,
    pub next_steer_at: f64,
    pub candidates_xy: Float64Array,
    pub wait_ms: f64,
    pub spent_ms: f64,
}

#[napi(object)]
pub struct JsTrafficStats {
    pub queries: u32,
    pub candidates: u32,
    pub max_candidates: u32,
    pub detours: u32,
    pub yields: u32,
    pub deferred: u32,
    pub max_work_ms: f64,
    pub actors: u32,
    pub cells: u32,
}

#[napi]
pub struct BotTownTrafficEngine {
    inner: TownTrafficEngine,
}

#[napi]
pub fn bot_town_traffic_create() -> BotTownTrafficEngine {
    BotTownTrafficEngine {
        inner: TownTrafficEngine::new(),
    }
}

#[napi]
impl BotTownTrafficEngine {
    #[napi]
    pub fn remove(&mut self, id: f64) {
        self.inner.remove(id);
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        id: f64,
        px: f64,
        py: f64,
        pz: f64,
        tx: f64,
        ty: f64,
        speed: f64,
        now: f64,
    ) {
        self.inner.update(id, px, py, pz, tx, ty, speed, now);
    }

    #[napi]
    pub fn neighbors(
        &mut self,
        id: f64,
        px: f64,
        py: f64,
        pz: f64,
        now: f64,
        track_metrics: bool,
    ) -> Vec<JsTrafficNeighbor> {
        self.inner
            .neighbors(id, px, py, pz, now, track_metrics)
            .into_iter()
            .map(|n| JsTrafficNeighbor {
                id: n.id,
                loc_x: n.loc_x,
                loc_y: n.loc_y,
                loc_z: n.loc_z,
                cell: n.cell,
                at: n.at,
                vx: n.vx,
                vy: n.vy,
                distance: n.distance,
            })
            .collect()
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn steer_begin(
        &mut self,
        id: f64,
        speed: f64,
        steer_at: f64,
        px: f64,
        py: f64,
        pz: f64,
        tx: f64,
        ty: f64,
        nearest_player: f64,
        now: f64,
        started_ms: f64,
        track_metrics: bool,
    ) -> JsSteerBegin {
        let res = self.inner.steer_begin(
            id,
            speed,
            steer_at,
            px,
            py,
            pz,
            tx,
            ty,
            nearest_player,
            now,
            started_ms,
            track_metrics,
        );
        JsSteerBegin {
            status: res.status as u32,
            next_steer_at: res.next_steer_at,
            candidates_xy: Float64Array::new(res.candidates_xy),
            wait_ms: res.wait_ms,
            spent_ms: res.spent_ms,
        }
    }

    #[napi]
    pub fn steer_finish(&mut self, outcome: f64, work_ms: f64, track_metrics: bool) {
        let code = exact_u8(outcome).unwrap_or(0);
        self.inner.steer_finish(code, work_ms, track_metrics);
    }

    #[napi]
    pub fn stats(&self) -> JsTrafficStats {
        let s = self.inner.stats();
        JsTrafficStats {
            queries: s.queries,
            candidates: s.candidates,
            max_candidates: s.max_candidates,
            detours: s.detours,
            yields: s.yields,
            deferred: s.deferred,
            max_work_ms: s.max_work_ms,
            actors: s.actors,
            cells: s.cells,
        }
    }

    #[napi]
    pub fn get_window_at(&self) -> f64 {
        self.inner.window_at
    }

    #[napi]
    pub fn set_window_at(&mut self, v: f64) {
        self.inner.window_at = v;
    }

    #[napi]
    pub fn get_spent_ms(&self) -> f64 {
        self.inner.spent_ms
    }

    #[napi]
    pub fn set_spent_ms(&mut self, v: f64) {
        self.inner.spent_ms = v;
    }
}
