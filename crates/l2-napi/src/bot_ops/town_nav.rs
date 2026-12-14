//! Thin Node-API adapters for `l2_bot_ops_core::town_nav`
//! (`TownPathfinder` and `TownNpcApproach`).

use l2_bot_ops_core::town_nav::{
    self, FastRouteStep, Gate, Loc, RouteStep, TOWNS,
};
use napi_derive::napi;

#[napi(object)]
pub struct JsLoc {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsLocInput {
    pub loc_x: Option<f64>,
    pub loc_y: Option<f64>,
    pub loc_z: Option<f64>,
}

#[napi(object)]
pub struct JsGateInput {
    pub inside: JsLocInput,
    pub passage: JsLocInput,
    pub outside: JsLocInput,
}

#[napi(object)]
pub struct JsTown {
    pub name: String,
    pub center: JsLoc,
    pub polygon: Vec<Vec<f64>>,
    pub nodes: Vec<JsLoc>,
}

#[napi(object)]
pub struct JsFastRouteStep {
    pub kind: String,
    pub loc: Option<JsLoc>,
    pub town_name: Option<String>,
    pub town_idx: Option<u32>,
}

#[napi(object)]
pub struct JsRouteStep {
    pub kind: String,
    pub loc: Option<JsLoc>,
}

#[napi(object)]
pub struct JsSegmentDecision {
    pub routed_to: JsLoc,
    pub base_waypoint: JsLoc,
    pub uses_town_route: bool,
    pub uses_waypoint_area: bool,
    pub uses_progressive_segment: bool,
    pub arrival_radius: Option<f64>,
    pub reason: String,
}

#[napi(object)]
pub struct JsCounterPair {
    pub interaction: JsLoc,
    pub staging: JsLoc,
}

#[napi(object)]
pub struct JsCounterCandidates {
    pub pairs: Vec<JsCounterPair>,
    pub fallback_interaction: JsLoc,
    pub fallback_staging: JsLoc,
}

#[napi(object)]
pub struct JsLosSample {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub region: String,
}

#[napi(object)]
pub struct JsOpenCandidates {
    pub preferred: Vec<JsLoc>,
    pub fallback: JsLoc,
    pub ring_slots: Vec<JsLoc>,
}

#[napi(object)]
pub struct JsBodyInput {
    pub loc_x: Option<f64>,
    pub loc_y: Option<f64>,
    pub loc_z: Option<f64>,
    pub actor_id: Option<f64>,
}

#[inline]
fn encode_loc(loc: Loc) -> JsLoc {
    JsLoc {
        loc_x: loc.loc_x,
        loc_y: loc.loc_y,
        loc_z: loc.loc_z,
    }
}

#[inline]
fn decode_loc(inp: &JsLocInput) -> Loc {
    Loc::new(
        inp.loc_x.unwrap_or(f64::NAN),
        inp.loc_y.unwrap_or(f64::NAN),
        inp.loc_z.unwrap_or(f64::NAN),
    )
}

#[inline]
fn decode_loc_or_zero(inp: &JsLocInput) -> Loc {
    let x = inp.loc_x.unwrap_or(0.0);
    let y = inp.loc_y.unwrap_or(0.0);
    let z = inp.loc_z.unwrap_or(0.0);
    Loc::new(
        if x.is_nan() { 0.0 } else { x },
        if y.is_nan() { 0.0 } else { y },
        if z.is_nan() { 0.0 } else { z },
    )
}

#[inline]
fn decode_gate(inp: &JsGateInput) -> Gate {
    Gate {
        inside: decode_loc(&inp.inside),
        passage: decode_loc(&inp.passage),
        outside: decode_loc(&inp.outside),
    }
}

// ---------------------------------------------------------------------------
// TownPathfinder N-API exports
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_town_path_towns() -> Vec<JsTown> {
    TOWNS
        .iter()
        .map(|town| JsTown {
            name: town.name.to_string(),
            center: encode_loc(town.center),
            polygon: town.polygon.iter().map(|pt| vec![pt[0], pt[1]]).collect(),
            nodes: town.nodes.iter().copied().map(encode_loc).collect(),
        })
        .collect()
}

#[napi]
pub fn bot_town_path_find_town_index(loc_x: f64, loc_y: f64) -> Option<u32> {
    town_nav::find_town_index(Loc::new(loc_x, loc_y, 0.0)).map(|idx| idx as u32)
}

#[napi]
pub fn bot_town_path_route_fast(
    fx: f64,
    fy: f64,
    fz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
) -> JsFastRouteStep {
    match town_nav::route_step_fast(Loc::new(fx, fy, fz), Loc::new(tx, ty, tz)) {
        FastRouteStep::Target => JsFastRouteStep {
            kind: "target".to_string(),
            loc: None,
            town_name: None,
            town_idx: None,
        },
        FastRouteStep::Point(pt) => JsFastRouteStep {
            kind: "loc".to_string(),
            loc: Some(encode_loc(pt)),
            town_name: None,
            town_idx: None,
        },
        FastRouteStep::NeedExitGate(idx) => JsFastRouteStep {
            kind: "need_exit_gate".to_string(),
            loc: None,
            town_name: Some(TOWNS[idx].name.to_string()),
            town_idx: Some(idx as u32),
        },
        FastRouteStep::NeedEntryGate(idx) => JsFastRouteStep {
            kind: "need_entry_gate".to_string(),
            loc: None,
            town_name: Some(TOWNS[idx].name.to_string()),
            town_idx: Some(idx as u32),
        },
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_town_path_route_with_gate(
    fx: f64,
    fy: f64,
    fz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
    from_idx: Option<u32>,
    to_idx: Option<u32>,
    gate: Option<JsGateInput>,
) -> JsRouteStep {
    let decoded_gate = gate.as_ref().map(decode_gate);
    match town_nav::route_step_with_towns(
        Loc::new(fx, fy, fz),
        Loc::new(tx, ty, tz),
        from_idx.map(|i| i as usize),
        to_idx.map(|i| i as usize),
        decoded_gate,
    ) {
        RouteStep::Target => JsRouteStep {
            kind: "target".to_string(),
            loc: None,
        },
        RouteStep::GateInside => JsRouteStep {
            kind: "gate_inside".to_string(),
            loc: None,
        },
        RouteStep::GatePassage => JsRouteStep {
            kind: "gate_passage".to_string(),
            loc: None,
        },
        RouteStep::GateOutside => JsRouteStep {
            kind: "gate_outside".to_string(),
            loc: None,
        },
        RouteStep::Point(pt) => JsRouteStep {
            kind: "loc".to_string(),
            loc: Some(encode_loc(pt)),
        },
    }
}

#[napi]
pub fn bot_town_path_sticky_valid(
    from: JsLocInput,
    to: JsLocInput,
    final_target: JsLocInput,
    waypoint: JsLocInput,
    created_at: f64,
    now: f64,
) -> bool {
    town_nav::sticky_waypoint_valid(
        decode_loc(&from),
        decode_loc(&to),
        decode_loc(&final_target),
        decode_loc(&waypoint),
        created_at,
        now,
    )
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_town_path_finalize_segment(
    from: JsLocInput,
    base_routed_to: JsLocInput,
    final_target: JsLocInput,
    exact_gate_waypoint: bool,
    from_town: Option<String>,
    to_town: Option<String>,
    actor_id: f64,
    failures: f64,
) -> JsSegmentDecision {
    let decision = town_nav::finalize_segment(
        decode_loc(&from),
        decode_loc(&base_routed_to),
        decode_loc(&final_target),
        exact_gate_waypoint,
        from_town.as_deref(),
        to_town.as_deref(),
        actor_id,
        failures,
    );
    JsSegmentDecision {
        routed_to: encode_loc(decision.routed_to),
        base_waypoint: encode_loc(decision.base_waypoint),
        uses_town_route: decision.uses_town_route,
        uses_waypoint_area: decision.uses_waypoint_area,
        uses_progressive_segment: decision.uses_progressive_segment,
        arrival_radius: decision.arrival_radius,
        reason: decision.reason.to_string(),
    }
}

// ---------------------------------------------------------------------------
// TownNpcApproach N-API exports
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_npc_approach_normalized_heading(head: Option<f64>) -> Option<f64> {
    town_nav::normalized_heading(head)
}

#[napi]
pub fn bot_npc_approach_projected_point(
    target: JsLocInput,
    head: Option<f64>,
    distance: f64,
    angle_offset: Option<f64>,
) -> Option<JsLoc> {
    town_nav::projected_point(decode_loc(&target), head, distance, angle_offset.unwrap_or(0.0))
        .map(encode_loc)
}

#[napi]
pub fn bot_npc_approach_target_key(
    kind: Option<String>,
    actor_id: f64,
    npc_self_id: f64,
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
    head: Option<f64>,
) -> String {
    town_nav::target_key(
        kind.as_deref(),
        actor_id,
        npc_self_id,
        loc_x,
        loc_y,
        loc_z,
        head,
    )
}

#[napi]
pub fn bot_npc_approach_point_cache_key(
    nav_rev: f64,
    npc_self_id: f64,
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
    head: Option<f64>,
) -> String {
    town_nav::point_cache_key(nav_rev, npc_self_id, loc_x, loc_y, loc_z, head)
}

#[napi]
pub fn bot_npc_approach_counter_candidates(
    target: JsLocInput,
    head: Option<f64>,
) -> Option<JsCounterCandidates> {
    let out = town_nav::counter_candidates(decode_loc(&target), head)?;
    Some(JsCounterCandidates {
        pairs: out
            .pairs
            .into_iter()
            .map(|(interaction, staging)| JsCounterPair {
                interaction: encode_loc(interaction),
                staging: encode_loc(staging),
            })
            .collect(),
        fallback_interaction: encode_loc(out.fallback_interaction),
        fallback_staging: encode_loc(out.fallback_staging),
    })
}

#[napi]
pub fn bot_npc_approach_front_candidates(
    target: JsLocInput,
    interaction: JsLocInput,
) -> Vec<JsLoc> {
    town_nav::front_candidates(decode_loc(&target), decode_loc(&interaction))
        .into_iter()
        .map(encode_loc)
        .collect()
}

#[napi]
pub fn bot_npc_approach_reachable_cells(interaction: JsLocInput) -> Vec<JsLoc> {
    town_nav::reachable_cells(decode_loc(&interaction))
        .into_iter()
        .map(encode_loc)
        .collect()
}

#[napi]
pub fn bot_npc_approach_los_samples(
    from: JsLocInput,
    to: JsLocInput,
) -> Option<Vec<JsLosSample>> {
    town_nav::los_samples(decode_loc(&from), decode_loc(&to)).map(|samples| {
        samples
            .into_iter()
            .map(|(x, y, z, region)| JsLosSample { x, y, z, region })
            .collect()
    })
}

#[napi]
pub fn bot_npc_approach_open_candidates(
    target: JsLocInput,
    head: Option<f64>,
    bot: JsLocInput,
    actor_id: f64,
) -> JsOpenCandidates {
    let out = town_nav::open_candidates(decode_loc(&target), head, decode_loc(&bot), actor_id);
    JsOpenCandidates {
        preferred: out.preferred.into_iter().map(encode_loc).collect(),
        fallback: encode_loc(out.fallback),
        ring_slots: out.ring_slots.into_iter().map(encode_loc).collect(),
    }
}

#[napi]
pub fn bot_npc_approach_open_start(slots: Vec<JsLocInput>, preferred: JsLocInput) -> u32 {
    let decoded: Vec<Loc> = slots.iter().map(decode_loc).collect();
    town_nav::open_start(&decoded, decode_loc(&preferred)) as u32
}

#[napi]
pub fn bot_npc_approach_free_point_index(
    points: Vec<JsLocInput>,
    start_index: f64,
    occupied: Vec<JsLocInput>,
) -> Option<u32> {
    let decoded_pts: Vec<Loc> = points.iter().map(decode_loc_or_zero).collect();
    let decoded_occ: Vec<Loc> = occupied.iter().map(decode_loc_or_zero).collect();
    town_nav::free_point_index(&decoded_pts, start_index, &decoded_occ).map(|idx| idx as u32)
}

#[napi]
pub fn bot_npc_approach_yields_point(
    bodies: Vec<JsBodyInput>,
    point: JsLocInput,
    actor_id: f64,
) -> bool {
    let decoded: Vec<(Loc, f64)> = bodies
        .iter()
        .map(|b| {
            let loc = Loc::new(
                b.loc_x.filter(|v| !v.is_nan()).unwrap_or(0.0),
                b.loc_y.filter(|v| !v.is_nan()).unwrap_or(0.0),
                b.loc_z.filter(|v| !v.is_nan()).unwrap_or(0.0),
            );
            (loc, b.actor_id.unwrap_or(f64::NAN))
        })
        .collect();
    town_nav::yields_point(&decoded, decode_loc_or_zero(&point), actor_id)
}

#[napi]
pub fn bot_npc_approach_standing_front_index(
    bot_point: JsLocInput,
    target: JsLocInput,
    front: Vec<JsLocInput>,
) -> Option<u32> {
    let decoded: Vec<Loc> = front.iter().map(decode_loc).collect();
    town_nav::standing_front_index(decode_loc(&bot_point), decode_loc(&target), &decoded)
        .map(|idx| idx as u32)
}

#[napi]
pub fn bot_npc_approach_within_reach(
    a: JsLocInput,
    b: JsLocInput,
    max_dist: f64,
    max_z_diff: Option<f64>,
) -> bool {
    town_nav::within_reach(decode_loc(&a), decode_loc(&b), max_dist, max_z_diff)
}
