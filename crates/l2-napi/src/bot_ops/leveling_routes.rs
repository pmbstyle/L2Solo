//! Thin Node-API adapters for `l2_bot_ops_core::leveling_routes`.

use l2_bot_ops_core::leveling_routes::{
    self, Point3D, ScoreSpotInput, TripStateInput, ROUTES, TOWNS,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// LevelingRoutes N-API bindings
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsLevelingRoute {
    pub id: String,
    pub name: String,
    pub min_level: i32,
    pub max_level: i32,
    pub modes: Vec<String>,
    pub roles: Vec<String>,
    pub required_skill: Option<u32>,
    pub required_tags: Option<Vec<String>>,
    pub preferred_tags: Option<Vec<String>>,
    pub avoid_tags: Option<Vec<String>>,
    pub preferred_roles: Option<Vec<String>>,
    pub reason: String,
}

#[napi(object)]
pub struct JsSpotTagsInput {
    pub id: Option<String>,
    pub name: Option<String>,
    pub npc_names: Option<Vec<String>>,
    pub min_level: Option<f64>,
    pub max_level: Option<f64>,
    pub tags_authoritative: Option<bool>,
    pub raw_tags: Option<Vec<String>>,
}

#[napi(object)]
pub struct JsRouteMatchOut {
    pub route_index: Option<u32>,
    pub route_score: f64,
}

#[napi(object)]
pub struct JsScoreSpotInput {
    pub spot_id: Option<String>,
    pub spot_level: f64,
    pub density: f64,
    pub explicit_capacity: f64,
    pub in_peace_zone: bool,
    pub local_until_level: f64,
    pub explicit_regions: Option<Vec<String>>,
    pub tags: Vec<String>,
    pub derived_starter_regions: Option<Vec<String>>,
    pub level: f64,
    pub mode: String,
    pub role: String,
    pub starter_region: Option<String>,
    pub actor_key: Option<String>,
    pub known_skills: Option<Vec<u32>>,
    pub hunting_ground_allowed: bool,
    pub has_economics: bool,
    pub value_hours: f64,
    pub matchup_penalty: f64,
    pub matchup_eligible: bool,
}

#[napi(object)]
pub struct JsScoreSpotOut {
    pub route_index: Option<u32>,
    pub route_score: f64,
    pub base_score: f64,
    pub level_gap: f64,
    pub capacity: f64,
    pub locality_penalty: f64,
    pub hunting_ground_penalty: f64,
    pub efficiency_adjustment: f64,
    pub variation: f64,
    pub score: f64,
}

fn opt_str_vec(slice: Option<&[&str]>) -> Option<Vec<String>> {
    slice.map(|items| items.iter().map(|s| (*s).to_string()).collect())
}

#[napi]
pub fn bot_routes_catalog() -> Vec<JsLevelingRoute> {
    ROUTES
        .iter()
        .map(|r| JsLevelingRoute {
            id: r.id.to_string(),
            name: r.name.to_string(),
            min_level: r.min_level,
            max_level: r.max_level,
            modes: r.modes.iter().map(|s| (*s).to_string()).collect(),
            roles: r.roles.iter().map(|s| (*s).to_string()).collect(),
            required_skill: r.required_skill,
            required_tags: opt_str_vec(r.required_tags),
            preferred_tags: opt_str_vec(r.preferred_tags),
            avoid_tags: opt_str_vec(r.avoid_tags),
            preferred_roles: opt_str_vec(r.preferred_roles),
            reason: r.reason.to_string(),
        })
        .collect()
}

#[napi]
pub fn bot_routes_derive_tags(input: JsSpotTagsInput) -> Vec<String> {
    leveling_routes::derive_tags(
        input.id.as_deref().unwrap_or(""),
        input.name.as_deref().unwrap_or(""),
        &input.npc_names.unwrap_or_default(),
        input.min_level.unwrap_or(0.0),
        input.max_level.unwrap_or(0.0),
        input.tags_authoritative.unwrap_or(false),
        &input.raw_tags.unwrap_or_default(),
    )
}

#[napi]
pub fn bot_routes_derive_starter_regions(loc_x: f64, loc_y: f64) -> Vec<String> {
    leveling_routes::derive_starter_regions(loc_x, loc_y)
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[napi]
pub fn bot_routes_capacity(explicit_capacity: f64, density: f64) -> f64 {
    leveling_routes::capacity_for_spot(explicit_capacity, density)
}

#[napi]
pub fn bot_routes_room(explicit_capacity: f64, density: f64) -> f64 {
    leveling_routes::room_for_spot(explicit_capacity, density)
}

#[napi]
pub fn bot_routes_locality_penalty(
    starter_region: String,
    level: f64,
    local_until_level: f64,
    explicit_regions: Vec<String>,
    tags: Vec<String>,
    derived_starter_regions: Vec<String>,
) -> f64 {
    leveling_routes::locality_penalty_for_spot(
        &starter_region,
        level,
        local_until_level,
        &explicit_regions,
        &tags,
        &derived_starter_regions,
    )
}

#[napi]
pub fn bot_routes_resolve_mode(
    explicit_mode: String,
    has_party_id: bool,
    route_mode: String,
    activity: String,
) -> String {
    leveling_routes::resolve_mode(&explicit_mode, has_party_id, &route_mode, &activity)
}

#[napi]
pub fn bot_routes_resolve_target_level(
    actual_level: f64,
    mode: String,
    recovery_penalty: f64,
    level_band: String,
) -> f64 {
    leveling_routes::resolve_target_level(actual_level, &mode, recovery_penalty, &level_band)
}

#[napi]
pub fn bot_routes_match_route(
    spot_level: f64,
    level: f64,
    mode: String,
    role: String,
    known_skills: Vec<u32>,
    tags: Vec<String>,
) -> JsRouteMatchOut {
    match leveling_routes::match_best_route(spot_level, level, &mode, &role, &known_skills, &tags) {
        Some((idx, score)) => JsRouteMatchOut {
            route_index: Some(idx as u32),
            route_score: score,
        },
        None => JsRouteMatchOut {
            route_index: None,
            route_score: 0.0,
        },
    }
}

#[napi]
pub fn bot_routes_score_spot(input: JsScoreSpotInput) -> JsScoreSpotOut {
    let core_in = ScoreSpotInput {
        spot_id: input.spot_id.unwrap_or_default(),
        spot_level: input.spot_level,
        density: input.density,
        explicit_capacity: input.explicit_capacity,
        in_peace_zone: input.in_peace_zone,
        local_until_level: input.local_until_level,
        explicit_regions: input.explicit_regions.unwrap_or_default(),
        tags: input.tags,
        derived_starter_regions: input.derived_starter_regions.unwrap_or_default(),
        level: input.level,
        mode: input.mode,
        role: input.role,
        starter_region: input.starter_region.unwrap_or_default(),
        actor_key: input.actor_key.unwrap_or_default(),
        known_skills: input.known_skills.unwrap_or_default(),
        hunting_ground_allowed: input.hunting_ground_allowed,
        has_economics: input.has_economics,
        value_hours: input.value_hours,
        matchup_penalty: input.matchup_penalty,
        matchup_eligible: input.matchup_eligible,
    };
    let out = leveling_routes::score_spot_core(&core_in);
    JsScoreSpotOut {
        route_index: out.route_index.map(|i| i as u32),
        route_score: out.route_score,
        base_score: out.base_score,
        level_gap: out.level_gap,
        capacity: out.capacity,
        locality_penalty: out.locality_penalty,
        hunting_ground_penalty: out.hunting_ground_penalty,
        efficiency_adjustment: out.efficiency_adjustment,
        variation: out.variation,
        score: out.score,
    }
}

#[napi]
pub fn bot_routes_rank_indices(scores: Float64Array) -> Uint32Array {
    Uint32Array::new(leveling_routes::rank_indices_desc(&scores))
}

// ---------------------------------------------------------------------------
// EconomicTrip N-API bindings
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsRegionalTownOut {
    pub key: String,
    pub name: String,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub respawn_town: Option<String>,
    pub edges: u32,
}

#[napi(object)]
pub struct JsReturnScanOut {
    pub best_ms: f64,
    pub min_tele: f64,
    pub edges: u32,
}

#[napi(object)]
pub struct JsTripDetailsOut {
    pub known: bool,
    pub hours: f64,
    pub fees: f64,
}

#[napi(object)]
pub struct JsPoint3D {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsTripStateInput {
    pub activity: Option<String>,
    pub current_region: Option<String>,
    pub loc: Option<JsPoint3D>,
    pub scroll_amount: Option<f64>,
    pub karma: Option<f64>,
    pub market_return_loc: Option<JsPoint3D>,
    pub has_travel: Option<bool>,
    pub travel_town_name: Option<String>,
    pub travel_spot_id: Option<String>,
    pub travel_arrival_activity: Option<String>,
    pub travel_to: Option<JsPoint3D>,
}

#[napi(object)]
pub struct JsTripFrameTravelOut {
    pub town_name: Option<String>,
    pub spot_id: Option<String>,
    pub arrival_activity: Option<String>,
    pub to: Option<JsPoint3D>,
}

#[napi(object)]
pub struct JsTripFrameOut {
    pub activity: String,
    pub current_region: Option<String>,
    pub loc: Option<JsPoint3D>,
    pub scroll_amount: f64,
    pub karma: f64,
    pub market_return_loc: Option<JsPoint3D>,
    pub travel: Option<JsTripFrameTravelOut>,
}

#[napi(object)]
pub struct JsTripRouteTravelOut {
    pub town_name: Option<String>,
    pub arrival_activity: String,
    pub to: Option<JsPoint3D>,
}

#[napi(object)]
pub struct JsTripRouteInputsOut {
    pub activity: String,
    pub current_region: Option<String>,
    pub loc: Option<JsPoint3D>,
    pub scroll_amount: f64,
    pub karma: f64,
    pub market_return_loc: Option<JsPoint3D>,
    pub travel: Option<JsTripRouteTravelOut>,
    pub key: String,
}

fn to_core_point(p: Option<JsPoint3D>) -> Option<Point3D> {
    p.map(|pt| Point3D {
        loc_x: pt.loc_x,
        loc_y: pt.loc_y,
        loc_z: pt.loc_z,
    })
}

fn to_js_point(p: Option<Point3D>) -> Option<JsPoint3D> {
    p.map(|pt| JsPoint3D {
        loc_x: pt.loc_x,
        loc_y: pt.loc_y,
        loc_z: pt.loc_z,
    })
}

fn to_core_trip_state(input: JsTripStateInput) -> TripStateInput {
    TripStateInput {
        activity: input.activity,
        current_region: input.current_region,
        loc: to_core_point(input.loc),
        scroll_amount: input.scroll_amount.unwrap_or(0.0),
        karma: input.karma.unwrap_or(0.0),
        market_return_loc: to_core_point(input.market_return_loc),
        has_travel: input.has_travel.unwrap_or(false),
        travel_town_name: input.travel_town_name,
        travel_spot_id: input.travel_spot_id,
        travel_arrival_activity: input.travel_arrival_activity,
        travel_to: to_core_point(input.travel_to),
    }
}

#[napi]
pub fn bot_econ_trip_towns() -> Vec<String> {
    TOWNS.iter().map(|t| t.name.to_string()).collect()
}

#[napi]
pub fn bot_econ_trip_regional_town(x: f64, y: f64, z: f64) -> JsRegionalTownOut {
    let out = leveling_routes::regional_town(x, y, z);
    JsRegionalTownOut {
        key: out.town.key.to_string(),
        name: out.town.name.to_string(),
        loc_x: out.town.loc_x,
        loc_y: out.town.loc_y,
        loc_z: out.town.loc_z,
        respawn_town: out.town.respawn_town.map(str::to_string),
        edges: out.edges,
    }
}

#[napi]
pub fn bot_econ_trip_valid_point(x: f64, y: f64) -> bool {
    leveling_routes::valid_point(x, y)
}

#[napi]
pub fn bot_econ_trip_run_ms(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    leveling_routes::run_ms(x1, y1, x2, y2)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_econ_trip_forward_duration(
    from_x: f64,
    from_y: f64,
    start_x: f64,
    start_y: f64,
    gate_x: f64,
    gate_y: f64,
    to_x: f64,
    to_y: f64,
    hops: f64,
    has_scroll: bool,
) -> f64 {
    leveling_routes::forward_duration_ms(
        from_x, from_y, start_x, start_y, gate_x, gate_y, to_x, to_y, hops, has_scroll,
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_econ_trip_return_scan(
    from_x: f64,
    from_y: f64,
    start_x: f64,
    start_y: f64,
    to_x: f64,
    to_y: f64,
    tp_x: Float64Array,
    tp_y: Float64Array,
    tp_hops: Int32Array,
) -> Result<JsReturnScanOut> {
    if tp_x.len() != tp_y.len() || tp_x.len() != tp_hops.len() {
        return Err(Error::from_reason(
            "bot_econ_trip_return_scan array length mismatch",
        ));
    }
    let out = leveling_routes::return_scan(
        from_x, from_y, start_x, start_y, to_x, to_y, &tp_x, &tp_y, &tp_hops,
    );
    Ok(JsReturnScanOut {
        best_ms: out.best_ms,
        min_tele: out.min_tele,
        edges: out.edges,
    })
}

#[napi]
pub fn bot_econ_trip_return_from_cached(
    from_x: f64,
    from_y: f64,
    start_x: f64,
    start_y: f64,
    to_x: f64,
    to_y: f64,
    cached_min_tele: f64,
) -> f64 {
    leveling_routes::return_from_cached(
        from_x,
        from_y,
        start_x,
        start_y,
        to_x,
        to_y,
        cached_min_tele,
    )
}

#[napi]
pub fn bot_econ_trip_finalize_details(
    duration_ms: f64,
    back_ms: f64,
    baseline_ms: f64,
    fee: f64,
) -> JsTripDetailsOut {
    let out = leveling_routes::finalize_details(duration_ms, back_ms, baseline_ms, fee);
    JsTripDetailsOut {
        known: out.known,
        hours: out.hours,
        fees: out.fees,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_econ_trip_key(
    activity: Option<String>,
    current_region: Option<String>,
    has_loc: bool,
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
    scroll_amount: f64,
    karma: f64,
    has_market_return: bool,
    mr_x: f64,
    mr_y: f64,
    mr_z: f64,
    has_travel: bool,
    travel_town_name: Option<String>,
    travel_arrival_activity: Option<String>,
    has_travel_to: bool,
    tr_x: f64,
    tr_y: f64,
    tr_z: f64,
) -> String {
    let input = TripStateInput {
        activity,
        current_region,
        loc: has_loc.then_some(Point3D {
            loc_x,
            loc_y,
            loc_z,
        }),
        scroll_amount,
        karma,
        market_return_loc: has_market_return.then_some(Point3D {
            loc_x: mr_x,
            loc_y: mr_y,
            loc_z: mr_z,
        }),
        has_travel,
        travel_town_name,
        travel_spot_id: None,
        travel_arrival_activity,
        travel_to: has_travel_to.then_some(Point3D {
            loc_x: tr_x,
            loc_y: tr_y,
            loc_z: tr_z,
        }),
    };
    leveling_routes::build_trip_key(&input)
}

#[napi]
pub fn bot_econ_trip_frame(input: JsTripStateInput) -> JsTripFrameOut {
    let f = leveling_routes::build_trip_frame(&to_core_trip_state(input));
    JsTripFrameOut {
        activity: f.activity,
        current_region: f.current_region,
        loc: to_js_point(f.loc),
        scroll_amount: f.scroll_amount,
        karma: f.karma,
        market_return_loc: to_js_point(f.market_return_loc),
        travel: f.travel.map(|tr| JsTripFrameTravelOut {
            town_name: tr.town_name,
            spot_id: tr.spot_id,
            arrival_activity: tr.arrival_activity,
            to: to_js_point(tr.to),
        }),
    }
}

#[napi]
pub fn bot_econ_trip_route_inputs(input: JsTripStateInput) -> JsTripRouteInputsOut {
    let r = leveling_routes::build_trip_route_inputs(&to_core_trip_state(input));
    JsTripRouteInputsOut {
        activity: r.activity,
        current_region: r.current_region,
        loc: to_js_point(r.loc),
        scroll_amount: r.scroll_amount,
        karma: r.karma,
        market_return_loc: to_js_point(r.market_return_loc),
        travel: r.travel.map(|tr| JsTripRouteTravelOut {
            town_name: tr.town_name,
            arrival_activity: tr.arrival_activity,
            to: to_js_point(tr.to),
        }),
        key: r.key,
    }
}

#[napi(object)]
pub struct JsTripContextOut {
    pub status: String,
    pub from: Option<JsPoint3D>,
    pub returning: Option<JsPoint3D>,
    pub continuing_visit: bool,
    pub closes_towns: bool,
    pub has_scroll: bool,
}

#[napi]
pub fn bot_econ_trip_resolve_context(
    has_state: bool,
    town_known: bool,
    target_town: String,
    input: JsTripStateInput,
    origin: Option<JsPoint3D>,
) -> JsTripContextOut {
    let out = leveling_routes::resolve_trip_context(
        has_state,
        town_known,
        &target_town,
        &to_core_trip_state(input),
        to_core_point(origin),
    );
    JsTripContextOut {
        status: out.status.to_string(),
        from: to_js_point(out.from),
        returning: to_js_point(out.returning),
        continuing_visit: out.continuing_visit,
        closes_towns: out.closes_towns,
        has_scroll: out.has_scroll,
    }
}
