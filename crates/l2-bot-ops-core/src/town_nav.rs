//! Pure-safe Rust kernels for town waypoint routing (`TownPathfinder`) and
//! NPC counter/open-air approach geometry (`TownNpcApproach`).

use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_min};

pub const GATE_APPROACH_REACHED: f64 = 140.0;
pub const GATE_PASSAGE_REACHED: f64 = 80.0;
pub const GATE_WAYPOINT_ARRIVAL_RADIUS: f64 = 48.0;
pub const WAYPOINT_AREA_ARRIVAL_RADIUS: f64 = 96.0;
pub const TOWN_WAY_ARRIVAL_RADIUS: f64 = 0.0;
pub const PROGRESSIVE_SEGMENT_DISTANCE: f64 = 1200.0;
pub const PROGRESSIVE_SEGMENT_MIN_REMAINDER: f64 = 700.0;

pub const STAGING_DISTANCE: f64 = 240.0;
pub const INTERACTION_DISTANCE: f64 = 72.0;
pub const STAGING_ARRIVAL_RADIUS: f64 = 64.0;
pub const INTERACTION_ARRIVAL_RADIUS: f64 = 16.0;
pub const STAGING_READY_RADIUS: f64 = 80.0;
pub const INTERACTION_READY_RADIUS: f64 = 48.0;
pub const OPEN_INTERACTION_READY_RADIUS: f64 = 144.0;
pub const OPEN_ARRIVAL_CHECK_RADIUS: f64 = 32.0;
pub const OPEN_APPROACH_SPREAD_STEPS: usize = 9;
pub const OPEN_APPROACH_SPREAD_ANGLE: f64 = std::f64::consts::PI / 12.0;
pub const MAX_INTERACTION_DISTANCE: f64 = 300.0;
pub const INTERACTION_SEARCH_DISTANCES: [f64; 3] = [INTERACTION_DISTANCE, 48.0, 32.0];
pub const COUNTER_SEARCH_DISTANCES: [f64; 5] = [INTERACTION_DISTANCE, 96.0, 120.0, 48.0, 32.0];
pub const INTERACTION_SEARCH_STEPS: usize = 32;
pub const FRONT_STEP: f64 = 24.0;
pub const FRONT_SIDE_STEPS: i32 = 4;
pub const TALK_POINT_GAP: f64 = 16.0;

pub const WAYPOINT_AREA_OFFSETS: [(f64, f64); 12] = [
    (0.0, -160.0),
    (112.0, -112.0),
    (160.0, 0.0),
    (112.0, 112.0),
    (0.0, 160.0),
    (-112.0, 112.0),
    (-160.0, 0.0),
    (-112.0, -112.0),
    (64.0, -144.0),
    (144.0, 64.0),
    (-64.0, 144.0),
    (-144.0, -64.0),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loc {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

impl Loc {
    pub const fn new(loc_x: f64, loc_y: f64, loc_z: f64) -> Self {
        Self {
            loc_x,
            loc_y,
            loc_z,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    pub inside: Loc,
    pub passage: Loc,
    pub outside: Loc,
}

#[derive(Debug, Clone, Copy)]
pub struct TownSpec {
    pub name: &'static str,
    pub center: Loc,
    pub polygon: &'static [[f64; 2]],
    pub nodes: &'static [Loc],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RouteStep {
    Target,
    GateInside,
    GatePassage,
    GateOutside,
    Point(Loc),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SegmentDecision {
    pub routed_to: Loc,
    pub base_waypoint: Loc,
    pub uses_town_route: bool,
    pub uses_waypoint_area: bool,
    pub uses_progressive_segment: bool,
    pub arrival_radius: Option<f64>,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CounterCandidates {
    pub pairs: Vec<(Loc, Loc)>,
    pub fallback_interaction: Loc,
    pub fallback_staging: Loc,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCandidates {
    pub preferred: Vec<Loc>,
    pub fallback: Loc,
    pub ring_slots: Vec<Loc>,
}

const TALKING_ISLAND_POLYGON: &[[f64; 2]] = &[
    [-83739.0, 245733.0], [-84049.0, 246087.0], [-84289.0, 246258.0], [-84556.0, 246243.0],
    [-84984.0, 245820.0], [-85336.0, 245426.0], [-85684.0, 245099.0], [-85969.0, 244770.0],
    [-86400.0, 244292.0], [-86664.0, 243997.0], [-86940.0, 243631.0], [-87517.0, 243034.0],
    [-87650.0, 242799.0], [-87613.0, 242572.0], [-87348.0, 242246.0], [-86956.0, 241942.0],
    [-86656.0, 241684.0], [-86343.0, 241365.0], [-85829.0, 240966.0], [-85544.0, 240765.0],
    [-85193.0, 240440.0], [-84865.0, 240185.0], [-84594.0, 239866.0], [-84284.0, 239666.0],
    [-84002.0, 239734.0], [-83822.0, 239922.0], [-83640.0, 240190.0], [-83295.0, 240492.0],
    [-82990.0, 240878.0], [-82635.0, 241208.0], [-82234.0, 241698.0], [-82027.0, 241985.0],
    [-81684.0, 242328.0], [-81421.0, 242741.0], [-81113.0, 243073.0], [-81011.0, 243228.0],
    [-81029.0, 243496.0], [-81340.0, 243797.0], [-81691.0, 244028.0], [-82292.0, 244585.0],
    [-82787.0, 244999.0], [-83726.0, 245721.0],
];

const TALKING_ISLAND_NODES: &[Loc] = &[
    Loc::new(-84108.0, 244604.0, -3729.0),
    Loc::new(-83990.0, 243336.0, -3700.0),
    Loc::new(-84512.0, 242679.0, -3700.0),
    Loc::new(-84623.0, 243193.0, -3700.0),
    Loc::new(-83761.0, 243620.0, -3700.0),
    Loc::new(-84903.0, 243489.0, -3700.0),
];

const GLUDIN_POLYGON: &[[f64; 2]] = &[
    [-84867.0, 149371.0], [-82581.0, 149364.0], [-82499.0, 149139.0], [-81593.0, 149177.0],
    [-81551.0, 149410.0], [-79270.0, 149392.0], [-79275.0, 150365.0], [-79055.0, 150368.0],
    [-78820.0, 150429.0], [-78644.0, 150595.0], [-78558.0, 150837.0], [-78567.0, 152410.0],
    [-78796.0, 152420.0], [-78803.0, 154319.0], [-77131.0, 155437.0], [-78190.0, 156459.0],
    [-79978.0, 156104.0], [-84876.0, 156106.0],
];

const GLUDIN_NODES: &[Loc] = &[
    Loc::new(-80752.0, 149776.0, -3044.0),
    Loc::new(-83520.0, 150560.0, -3000.0),
    Loc::new(-82464.0, 150848.0, -3000.0),
    Loc::new(-81787.0, 150780.0, -3000.0),
    Loc::new(-82035.0, 152647.0, -3000.0),
    Loc::new(-80053.0, 154348.0, -3000.0),
];

const GLUDIO_POLYGON: &[[f64; 2]] = &[
    [-14960.0, 121148.0], [-14875.0, 121120.0], [-14717.0, 121106.0], [-14394.0, 121109.0],
    [-14242.0, 121104.0], [-12659.0, 121098.0], [-12025.0, 121767.0], [-12024.0, 123944.0],
    [-12277.0, 124668.0], [-12648.0, 125573.0], [-12879.0, 126199.0], [-13855.0, 126470.0],
    [-14484.0, 126463.0], [-15236.0, 126178.0], [-16126.0, 125356.0], [-16531.0, 124493.0],
    [-16537.0, 123850.0], [-16492.0, 123330.0], [-16194.0, 123160.0], [-16057.0, 123101.0],
    [-15327.0, 122741.0], [-14958.0, 121150.0],
];

const GLUDIO_NODES: &[Loc] = &[
    Loc::new(-12736.0, 122816.0, -3114.0),
    Loc::new(-14288.0, 122752.0, -3000.0),
    Loc::new(-14592.0, 123232.0, -3000.0),
    Loc::new(-13904.0, 123456.0, -3000.0),
    Loc::new(-15314.0, 124131.0, -3000.0),
    Loc::new(-14279.0, 124446.0, -3000.0),
];

const DION_POLYGON: &[[f64; 2]] = &[
    [15264.0, 141764.0], [15434.0, 143574.0], [15760.0, 144707.0], [15846.0, 145302.0],
    [16134.0, 146850.0], [16715.0, 147153.0], [17844.0, 147640.0], [18139.0, 147138.0],
    [18541.0, 146758.0], [18782.0, 146598.0], [19069.0, 146521.0], [19430.0, 146485.0],
    [20363.0, 146421.0], [20722.0, 146319.0], [21415.0, 146319.0], [21402.0, 145011.0],
    [21381.0, 143675.0], [20696.0, 142841.0], [20380.0, 142492.0], [19060.0, 142463.0],
    [18821.0, 142512.0], [17885.0, 143046.0], [17447.0, 143348.0], [17019.0, 144028.0],
    [16780.0, 142908.0], [17344.0, 142847.0], [17327.0, 142650.0], [17483.0, 142634.0],
    [17396.0, 141776.0], [17238.0, 141792.0], [17218.0, 141574.0],
];

const DION_NODES: &[Loc] = &[
    Loc::new(15631.0, 142885.0, -2704.0),
    Loc::new(18769.0, 145629.0, -3108.0),
    Loc::new(18482.0, 145795.0, -3088.0),
    Loc::new(17763.0, 146746.0, -3114.0),
    Loc::new(17168.0, 145258.0, -3048.0),
    Loc::new(17639.0, 145415.0, -3068.0),
    Loc::new(19099.0, 143987.0, -3071.0),
];

const GIRAN_POLYGON: &[[f64; 2]] = &[
    [77170.0, 147420.0], [79200.0, 147420.0], [79200.0, 144780.0], [80310.0, 144780.0],
    [80310.0, 143630.0], [83120.0, 143630.0], [83120.0, 143505.0], [83700.0, 143505.0],
    [83700.0, 141500.0], [84070.0, 141500.0], [84070.0, 143505.0], [85040.0, 143505.0],
    [85040.0, 145760.0], [86115.0, 145760.0], [86115.0, 146910.0], [88425.0, 146910.0],
    [88425.0, 147175.0], [90430.0, 147175.0], [90430.0, 147540.0], [88425.0, 147540.0],
    [88425.0, 150050.0], [86495.0, 150050.0], [86495.0, 150250.0], [85995.0, 150250.0],
    [85995.0, 152250.0], [86780.0, 152250.0], [86780.0, 153600.0], [84850.0, 153600.0],
    [84850.0, 152250.0], [85625.0, 152250.0], [85265.0, 150250.0], [85085.0, 150250.0],
    [85085.0, 149875.0], [83680.0, 149875.0], [83680.0, 149920.0], [83500.0, 149920.0],
    [83500.0, 151270.0], [82705.0, 151270.0], [82705.0, 152820.0], [79195.0, 152820.0],
    [79195.0, 149805.0], [77170.0, 149805.0],
];

const GIRAN_NODES: &[Loc] = &[
    Loc::new(83396.0, 147904.0, -3404.0),
    Loc::new(82248.0, 148600.0, -3464.0),
    Loc::new(82072.0, 147560.0, -3464.0),
    Loc::new(82792.0, 147832.0, -3464.0),
    Loc::new(83320.0, 147976.0, -3400.0),
    Loc::new(84584.0, 148536.0, -3400.0),
    Loc::new(83384.0, 149256.0, -3400.0),
    Loc::new(87016.0, 148632.0, -3400.0),
    Loc::new(85816.0, 148872.0, -3400.0),
    Loc::new(85832.0, 153208.0, -3496.0),
    Loc::new(81384.0, 150040.0, -3528.0),
    Loc::new(79656.0, 150728.0, -3512.0),
    Loc::new(79272.0, 149544.0, -3528.0),
    Loc::new(80744.0, 146424.0, -3528.0),
];

const OREN_POLYGON: &[[f64; 2]] = &[
    [84014.0, 52245.0], [84138.0, 54683.0], [84143.0, 55029.0], [84001.0, 57029.0],
    [81773.0, 57023.0], [81795.0, 56237.0], [81239.0, 56236.0], [81282.0, 56892.0],
    [81187.0, 56904.0], [81105.0, 57179.0], [79195.0, 57167.0], [78986.0, 57076.0],
    [78844.0, 55218.0], [78843.0, 54882.0], [79148.0, 54560.0], [79660.0, 54556.0],
    [79662.0, 53994.0], [79002.0, 53990.0], [78963.0, 53359.0], [78959.0, 53070.0],
    [79027.0, 52125.0], [79628.0, 52070.0], [80547.0, 52068.0], [80835.0, 52116.0],
    [80733.0, 53068.0], [81306.0, 53070.0], [81369.0, 52310.0], [82605.0, 52244.0],
    [84010.0, 52250.0],
];

const OREN_NODES: &[Loc] = &[
    Loc::new(82960.0, 53177.0, -1497.0),
    Loc::new(80304.0, 56241.0, -1500.0),
    Loc::new(80594.0, 55837.0, -1500.0),
    Loc::new(79933.0, 55752.0, -1500.0),
    Loc::new(80334.0, 54400.0, -1500.0),
    Loc::new(82445.0, 56012.0, -1480.0),
    Loc::new(82880.0, 55390.0, -1480.0),
    Loc::new(82638.0, 53885.0, -1440.0),
    Loc::new(80054.0, 53209.0, -1500.0),
];

pub static TOWNS: &[TownSpec] = &[
    TownSpec {
        name: "Talking Island",
        center: Loc::new(-84108.0, 244604.0, -3729.0),
        polygon: TALKING_ISLAND_POLYGON,
        nodes: TALKING_ISLAND_NODES,
    },
    TownSpec {
        name: "Gludin",
        center: Loc::new(-80752.0, 149776.0, -3044.0),
        polygon: GLUDIN_POLYGON,
        nodes: GLUDIN_NODES,
    },
    TownSpec {
        name: "Gludio",
        center: Loc::new(-12736.0, 122816.0, -3114.0),
        polygon: GLUDIO_POLYGON,
        nodes: GLUDIO_NODES,
    },
    TownSpec {
        name: "Dion",
        center: Loc::new(15631.0, 142885.0, -2704.0),
        polygon: DION_POLYGON,
        nodes: DION_NODES,
    },
    TownSpec {
        name: "Giran",
        center: Loc::new(83396.0, 147904.0, -3404.0),
        polygon: GIRAN_POLYGON,
        nodes: GIRAN_NODES,
    },
    TownSpec {
        name: "Oren",
        center: Loc::new(82960.0, 53177.0, -1497.0),
        polygon: OREN_POLYGON,
        nodes: OREN_NODES,
    },
];

/// JS `Math.round(x)` semantics: rounds halves toward +Infinity (`-0.5 -> -0.0`, `-1.5 -> -1.0`).
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if (-0.5..0.0).contains(&x) {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// ECMAScript `ToInt32(x)` for JS bitwise shifts and XOR.
#[inline]
pub fn js_to_i32(x: f64) -> i32 {
    if !x.is_finite() || x == 0.0 {
        return 0;
    }
    let int = x.trunc();
    let two32 = 4_294_967_296.0_f64;
    let int32bit = int.rem_euclid(two32);
    if int32bit >= 2_147_483_648.0 {
        (int32bit - two32) as i64 as i32
    } else {
        int32bit as i64 as i32
    }
}

#[inline]
pub fn distance2d(a: Loc, b: Loc) -> f64 {
    let dx = a.loc_x - b.loc_x;
    let dy = a.loc_y - b.loc_y;
    (dx * dx + dy * dy).sqrt()
}

#[inline]
pub fn same_loc(a: Loc, b: Loc) -> bool {
    a.loc_x == b.loc_x && a.loc_y == b.loc_y && a.loc_z == b.loc_z
}

pub fn point_in_polygon(loc: Loc, polygon: &[[f64; 2]]) -> bool {
    if polygon.is_empty() {
        return false;
    }
    let mut inside = false;
    let mut j = polygon.len() - 1;
    for (i, pt_i) in polygon.iter().enumerate() {
        let xi = pt_i[0];
        let yi = pt_i[1];
        let xj = polygon[j][0];
        let yj = polygon[j][1];
        let dy = yj - yi;
        let denom = if dy == 0.0 { 1.0 } else { dy };
        let intersects = ((yi > loc.loc_y) != (yj > loc.loc_y))
            && (loc.loc_x < ((xj - xi) * (loc.loc_y - yi)) / denom + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn find_town_by_polygon_index(loc: Loc) -> Option<usize> {
    TOWNS
        .iter()
        .position(|town| point_in_polygon(loc, town.polygon))
}

pub fn closest_town_by_center_index(loc: Loc) -> Option<usize> {
    let mut best: Option<usize> = None;
    let mut best_distance = f64::INFINITY;
    for (idx, town) in TOWNS.iter().enumerate() {
        let dist = distance2d(loc, town.center);
        if dist < best_distance {
            best = Some(idx);
            best_distance = dist;
        }
    }
    if best_distance <= 1500.0 {
        best
    } else {
        None
    }
}

pub fn find_town_index(loc: Loc) -> Option<usize> {
    find_town_by_polygon_index(loc).or_else(|| closest_town_by_center_index(loc))
}

pub fn nearest_node(town: &TownSpec, loc: Loc) -> Loc {
    let mut best = town.center;
    let mut best_distance = f64::INFINITY;
    for &node in town.nodes {
        let dist = distance2d(node, loc);
        if dist < best_distance {
            best = node;
            best_distance = dist;
        }
    }
    best
}

pub fn boundary_node_toward(town: &TownSpec, loc: Loc) -> Loc {
    let dx = loc.loc_x - town.center.loc_x;
    let dy = loc.loc_y - town.center.loc_y;
    let len_raw = (dx * dx + dy * dy).sqrt();
    let len = if len_raw == 0.0 || len_raw.is_nan() {
        1.0
    } else {
        len_raw
    };
    let nx = dx / len;
    let ny = dy / len;

    let mut best = town.center;
    let mut best_projection = f64::NEG_INFINITY;
    for point in town.polygon {
        let projection =
            ((point[0] - town.center.loc_x) * nx) + ((point[1] - town.center.loc_y) * ny);
        if projection > best_projection {
            best_projection = projection;
            best = Loc::new(point[0], point[1], town.center.loc_z);
        }
    }
    best
}

pub fn choose_gate_step(gate: Gate, from: Loc, entering: bool) -> Option<RouteStep> {
    let approach = if entering { gate.outside } else { gate.inside };
    let departure = if entering { gate.inside } else { gate.outside };
    if distance2d(from, departure) <= GATE_APPROACH_REACHED {
        return if entering {
            None
        } else {
            Some(RouteStep::Target)
        };
    }
    if distance2d(from, gate.passage) <= GATE_PASSAGE_REACHED {
        return Some(if entering {
            RouteStep::GateInside
        } else {
            RouteStep::GateOutside
        });
    }
    if distance2d(from, approach) <= GATE_APPROACH_REACHED {
        return Some(RouteStep::GatePassage);
    }
    Some(if entering {
        RouteStep::GateOutside
    } else {
        RouteStep::GateInside
    })
}

pub fn choose_next_town_step(town: &TownSpec, from: Loc, final_target: Loc) -> RouteStep {
    let current_target_distance = distance2d(from, final_target);
    if current_target_distance <= 1500.0 {
        return RouteStep::Target;
    }

    let mut best_node: Option<Loc> = None;
    let mut best_score = f64::INFINITY;
    for &node in town.nodes {
        let from_distance = distance2d(from, node);
        let target_distance = distance2d(final_target, node);
        if from_distance <= 350.0 || target_distance <= 350.0 {
            continue;
        }
        if target_distance >= current_target_distance - 100.0 {
            continue;
        }
        let score = from_distance + target_distance;
        if score < best_score {
            best_node = Some(node);
            best_score = score;
        }
    }

    if let Some(node) = best_node {
        return RouteStep::Point(node);
    }

    if distance2d(from, town.center) > 700.0
        && distance2d(final_target, town.center) > 700.0
        && distance2d(town.center, final_target) < current_target_distance - 100.0
    {
        return RouteStep::Point(town.center);
    }

    RouteStep::Target
}

pub enum FastRouteStep {
    Target,
    Point(Loc),
    NeedExitGate(usize),
    NeedEntryGate(usize),
}

pub fn route_step_fast(from: Loc, to: Loc) -> FastRouteStep {
    let from_idx = find_town_by_polygon_index(from);
    let to_idx = find_town_by_polygon_index(to);
    match (from_idx, to_idx) {
        (None, None) => FastRouteStep::Target,
        (Some(fi), Some(ti)) if fi == ti => {
            if distance2d(from, to) <= 700.0 {
                FastRouteStep::Target
            } else {
                match choose_next_town_step(&TOWNS[fi], from, to) {
                    RouteStep::Point(pt) => FastRouteStep::Point(pt),
                    _ => FastRouteStep::Target,
                }
            }
        }
        (Some(fi), None) => FastRouteStep::NeedExitGate(fi),
        (None, Some(ti)) => FastRouteStep::NeedEntryGate(ti),
        (Some(_), Some(_)) => FastRouteStep::Target,
    }
}

pub fn route_step_with_towns(
    from: Loc,
    to: Loc,
    from_idx: Option<usize>,
    to_idx: Option<usize>,
    gate: Option<Gate>,
) -> RouteStep {
    let from_town = from_idx.and_then(|i| TOWNS.get(i));
    let to_town = to_idx.and_then(|i| TOWNS.get(i));

    match (from_town, to_town) {
        (None, None) => RouteStep::Target,
        (Some(ft), Some(tt)) if ft.name == tt.name => {
            if distance2d(from, to) <= 700.0 {
                RouteStep::Target
            } else {
                choose_next_town_step(ft, from, to)
            }
        }
        (Some(ft), None) => {
            if let Some(g) = gate {
                if let Some(step) = choose_gate_step(g, from, false) {
                    return step;
                }
            }
            let exit = boundary_node_toward(ft, to);
            let staging = nearest_node(ft, exit);
            if distance2d(from, exit) <= 350.0 {
                return RouteStep::Target;
            }
            if distance2d(from, staging) > 350.0 && distance2d(exit, staging) > 350.0 {
                return RouteStep::Point(staging);
            }
            if distance2d(from, exit) > 350.0 {
                return RouteStep::Point(exit);
            }
            RouteStep::Target
        }
        (None, Some(tt)) => {
            if let Some(g) = gate {
                if let Some(step) = choose_gate_step(g, from, true) {
                    return step;
                }
                return choose_next_town_step(tt, from, to);
            }
            let entry = boundary_node_toward(tt, from);
            if distance2d(from, entry) > 350.0 {
                return RouteStep::Point(entry);
            }
            choose_next_town_step(tt, from, to)
        }
        (Some(_), Some(_)) => RouteStep::Target,
    }
}

pub fn route_step(from: Loc, to: Loc, gate: Option<Gate>) -> RouteStep {
    let from_idx = find_town_by_polygon_index(from);
    let to_idx = find_town_by_polygon_index(to);
    route_step_with_towns(from, to, from_idx, to_idx, gate)
}

pub fn sticky_waypoint_valid(
    from: Loc,
    to: Loc,
    final_target: Loc,
    waypoint: Loc,
    created_at: f64,
    now: f64,
) -> bool {
    let target_shift = distance2d(final_target, to);
    let waypoint_distance = distance2d(from, waypoint);
    let expired = now - created_at > 30_000.0;
    !expired && target_shift <= 900.0 && waypoint_distance > 250.0
}

pub fn progressive_waypoint(from: Loc, final_target: Loc) -> Loc {
    let total_distance = distance2d(from, final_target);
    if total_distance <= PROGRESSIVE_SEGMENT_DISTANCE + PROGRESSIVE_SEGMENT_MIN_REMAINDER {
        return final_target;
    }
    let ratio = PROGRESSIVE_SEGMENT_DISTANCE / total_distance;
    Loc {
        loc_x: js_round(from.loc_x + (final_target.loc_x - from.loc_x) * ratio),
        loc_y: js_round(from.loc_y + (final_target.loc_y - from.loc_y) * ratio),
        loc_z: js_round(from.loc_z + (final_target.loc_z - from.loc_z) * ratio),
    }
}

#[inline]
pub fn actor_id_of(raw_actor_id: f64) -> f64 {
    if raw_actor_id.is_finite() {
        raw_actor_id.trunc().abs()
    } else {
        0.0
    }
}

pub fn route_hash(actor_id: f64, base: Loc, final_target: Loc, attempt: f64) -> u32 {
    let mut hash = js_to_i32(actor_id)
        ^ js_to_i32(base.loc_x.trunc())
        ^ js_to_i32(base.loc_y.trunc());
    hash = (hash ^ js_to_i32(final_target.loc_x.trunc())).wrapping_mul(0x45d9_f3b_i32);
    hash = (hash ^ js_to_i32(final_target.loc_y.trunc())).wrapping_mul(0x45d9_f3b_i32);
    let att = if attempt.is_finite() {
        attempt.trunc()
    } else {
        0.0
    };
    let att_pos = js_max(0.0, att);
    let sum = (hash as u32 as f64) + att_pos * 5.0;
    js_to_i32(sum) as u32
}

pub fn is_town_node(town_name: Option<&str>, point: Loc) -> bool {
    let Some(name) = town_name else {
        return false;
    };
    TOWNS
        .iter()
        .find(|t| t.name == name)
        .is_some_and(|t| t.nodes.iter().any(|&node| same_loc(node, point)))
}

pub fn varied_waypoint(
    town_name: Option<&str>,
    base: Loc,
    final_target: Loc,
    raw_actor_id: f64,
    failures: f64,
) -> Loc {
    let actor_id = actor_id_of(raw_actor_id);
    if actor_id == 0.0 {
        return base;
    }
    let town = town_name.and_then(|name| TOWNS.iter().find(|t| t.name == name));
    let start_index = (route_hash(actor_id, base, final_target, failures) as usize)
        % WAYPOINT_AREA_OFFSETS.len();
    for index in 0..WAYPOINT_AREA_OFFSETS.len() {
        let offset = WAYPOINT_AREA_OFFSETS[(start_index + index) % WAYPOINT_AREA_OFFSETS.len()];
        let candidate = Loc::new(base.loc_x + offset.0, base.loc_y + offset.1, base.loc_z);
        if town.is_none_or(|t| point_in_polygon(candidate, t.polygon)) {
            return candidate;
        }
    }
    base
}

#[allow(clippy::too_many_arguments)]
pub fn finalize_segment(
    from: Loc,
    mut base_routed_to: Loc,
    final_target: Loc,
    exact_gate_waypoint: bool,
    from_town: Option<&str>,
    to_town: Option<&str>,
    raw_actor_id: f64,
    failures: f64,
) -> SegmentDecision {
    let mut uses_progressive_segment = false;
    if !exact_gate_waypoint {
        let progressive = progressive_waypoint(from, base_routed_to);
        uses_progressive_segment = !same_loc(progressive, base_routed_to);
        if uses_progressive_segment {
            base_routed_to = progressive;
        }
    }
    let uses_town_route = !same_loc(base_routed_to, final_target);
    let route_town = if from_town == to_town {
        from_town
    } else {
        from_town.or(to_town)
    };
    let uses_waypoint_area = uses_town_route
        && !exact_gate_waypoint
        && (uses_progressive_segment || is_town_node(route_town, base_routed_to));
    let routed_to = if uses_waypoint_area {
        varied_waypoint(
            if uses_progressive_segment {
                None
            } else {
                route_town
            },
            base_routed_to,
            final_target,
            raw_actor_id,
            failures,
        )
    } else {
        base_routed_to
    };
    let arrival_radius = if exact_gate_waypoint {
        Some(GATE_WAYPOINT_ARRIVAL_RADIUS)
    } else if uses_waypoint_area {
        Some(WAYPOINT_AREA_ARRIVAL_RADIUS)
    } else {
        None
    };
    let reason = if uses_town_route {
        if uses_waypoint_area {
            "new_waypoint_area"
        } else {
            "new_waypoint"
        }
    } else {
        "direct"
    };
    SegmentDecision {
        routed_to,
        base_waypoint: base_routed_to,
        uses_town_route,
        uses_waypoint_area,
        uses_progressive_segment,
        arrival_radius,
        reason,
    }
}

// ---------------------------------------------------------------------------
// TownNpcApproach kernels
// ---------------------------------------------------------------------------

#[inline]
pub fn normalized_heading(head: Option<f64>) -> Option<f64> {
    let h = head?;
    if !h.is_finite() {
        return None;
    }
    let rem = ((h % 65536.0) + 65536.0) % 65536.0;
    Some(if rem == 0.0 { 0.0 } else { rem })
}

pub fn projected_point(
    target: Loc,
    head: Option<f64>,
    distance: f64,
    angle_offset: f64,
) -> Option<Loc> {
    let h = normalized_heading(head)?;
    let radians = (h / 65536.0) * std::f64::consts::PI * 2.0 + angle_offset;
    Some(Loc {
        loc_x: js_round(target.loc_x + radians.cos() * distance),
        loc_y: js_round(target.loc_y + radians.sin() * distance),
        loc_z: target.loc_z,
    })
}

#[inline]
pub fn radial_point(target: Loc, distance: f64, radians: f64) -> Loc {
    Loc {
        loc_x: js_round(target.loc_x + radians.cos() * distance),
        loc_y: js_round(target.loc_y + radians.sin() * distance),
        loc_z: target.loc_z,
    }
}

pub fn search_offsets() -> Vec<f64> {
    let half = INTERACTION_SEARCH_STEPS / 2;
    let mut offsets = Vec::with_capacity(INTERACTION_SEARCH_STEPS);
    offsets.push(0.0);
    for step in 1..=half {
        let angle = (std::f64::consts::PI * 2.0 * (step as f64)) / (INTERACTION_SEARCH_STEPS as f64);
        offsets.push(angle);
        if step < half {
            offsets.push(-angle);
        }
    }
    offsets
}

#[inline]
fn num_or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
fn fmt_js_num(v: f64) -> String {
    if v == 0.0 {
        "0".to_string()
    } else if v.is_finite() && v.fract() == 0.0 && v.abs() < 9.0e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

pub fn target_key(
    kind: Option<&str>,
    actor_id: f64,
    npc_self_id: f64,
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
    head: Option<f64>,
) -> String {
    let k = match kind {
        Some(s) if !s.is_empty() => s,
        _ => "town_npc",
    };
    let head_str = match normalized_heading(head) {
        Some(h) => fmt_js_num(h),
        None => "none".to_string(),
    };
    format!(
        "{k}:{}:{}:{}:{}:{}:{head_str}",
        fmt_js_num(num_or_zero(actor_id)),
        fmt_js_num(num_or_zero(npc_self_id)),
        fmt_js_num(js_round(num_or_zero(loc_x))),
        fmt_js_num(js_round(num_or_zero(loc_y))),
        fmt_js_num(js_round(num_or_zero(loc_z))),
    )
}

pub fn point_cache_key(
    nav_rev: f64,
    npc_self_id: f64,
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
    head: Option<f64>,
) -> String {
    let head_str = match normalized_heading(head) {
        Some(h) => fmt_js_num(h),
        None => "none".to_string(),
    };
    format!(
        "{}:{}:{}:{}:{}:{head_str}",
        fmt_js_num(num_or_zero(nav_rev)),
        fmt_js_num(num_or_zero(npc_self_id)),
        fmt_js_num(js_round(num_or_zero(loc_x))),
        fmt_js_num(js_round(num_or_zero(loc_y))),
        fmt_js_num(js_round(num_or_zero(loc_z))),
    )
}

pub fn counter_candidates(target: Loc, head: Option<f64>) -> Option<CounterCandidates> {
    normalized_heading(head)?;
    let offsets = search_offsets();
    let mut pairs = Vec::with_capacity(COUNTER_SEARCH_DISTANCES.len() * offsets.len());
    for &dist in &COUNTER_SEARCH_DISTANCES {
        for &angle_offset in &offsets {
            let interaction = projected_point(target, head, dist, angle_offset)?;
            let staging = projected_point(target, head, STAGING_DISTANCE, angle_offset)?;
            pairs.push((interaction, staging));
        }
    }
    let fallback_interaction = projected_point(target, head, INTERACTION_DISTANCE, 0.0)?;
    let fallback_staging = projected_point(target, head, STAGING_DISTANCE, 0.0)?;
    Some(CounterCandidates {
        pairs,
        fallback_interaction,
        fallback_staging,
    })
}

pub fn front_candidates(target: Loc, interaction: Loc) -> Vec<Loc> {
    let dx = interaction.loc_x - target.loc_x;
    let dy = interaction.loc_y - target.loc_y;
    let raw_len = (dx * dx + dy * dy).sqrt();
    let length = if raw_len == 0.0 || raw_len.is_nan() {
        1.0
    } else {
        raw_len
    };
    let mut out = Vec::with_capacity(17);
    for &extra in &[0.0_f64, FRONT_STEP] {
        for side in -FRONT_SIDE_STEPS..=FRONT_SIDE_STEPS {
            if extra == 0.0 && side == 0 {
                continue;
            }
            let scale = (length + extra) / length;
            let offset = (side as f64) * FRONT_STEP;
            out.push(Loc::new(
                js_round(target.loc_x + dx * scale - (dy / length) * offset),
                js_round(target.loc_y + dy * scale + (dx / length) * offset),
                target.loc_z,
            ));
        }
    }
    out
}

pub fn reachable_cells(interaction: Loc) -> Vec<Loc> {
    let cx = js_to_i32(interaction.loc_x) >> 4;
    let cy = js_to_i32(interaction.loc_y) >> 4;
    let mut out = Vec::with_capacity(9);
    for dx in -1..=1 {
        for dy in -1..=1 {
            let point = Loc::new(
                (((cx + dx) << 4) + 8) as f64,
                (((cy + dy) << 4) + 8) as f64,
                interaction.loc_z,
            );
            if distance2d(point, interaction) <= INTERACTION_ARRIVAL_RADIUS {
                out.push(point);
            }
        }
    }
    out
}

pub fn los_samples(from: Loc, to: Loc) -> Option<Vec<(f64, f64, f64, String)>> {
    let dist = distance2d(from, to);
    let dz = (from.loc_z - to.loc_z).abs();
    if !(dist <= 144.0) || !(dz <= 16.0) {
        return None;
    }
    let steps = js_max(1.0, (dist / 4.0).ceil()) as usize;
    let mut samples = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = (i as f64) / (steps as f64);
        let x = from.loc_x + (to.loc_x - from.loc_x) * t;
        let y = from.loc_y + (to.loc_y - from.loc_y) * t;
        let z = from.loc_z + (to.loc_z - from.loc_z) * t;
        let rx = (js_to_i32(x) >> 15) + 20;
        let ry = (js_to_i32(y) >> 15) + 18;
        samples.push((x, y, z, format!("{rx}_{ry}")));
    }
    Some(samples)
}

pub fn open_candidates(
    target: Loc,
    head: Option<f64>,
    bot: Loc,
    raw_actor_id: f64,
) -> OpenCandidates {
    let dx = bot.loc_x - num_or_zero(target.loc_x);
    let dy = bot.loc_y - num_or_zero(target.loc_y);
    let fallback_heading = normalized_heading(head);
    let base_angle = if (dx * dx + dy * dy).sqrt() > 1.0 {
        dy.atan2(dx)
    } else {
        fallback_heading.map_or(0.0, |h| (h / 65536.0) * std::f64::consts::PI * 2.0)
    };
    let actor_id = actor_id_of(raw_actor_id);
    let spread_slot =
        (actor_id % (OPEN_APPROACH_SPREAD_STEPS as f64)) - ((OPEN_APPROACH_SPREAD_STEPS / 2) as f64);
    let preferred_angle = base_angle + spread_slot * OPEN_APPROACH_SPREAD_ANGLE;

    let offsets = search_offsets();
    let mut preferred = Vec::with_capacity(INTERACTION_SEARCH_DISTANCES.len() * offsets.len());
    for &dist in &INTERACTION_SEARCH_DISTANCES {
        for &angle_offset in &offsets {
            preferred.push(radial_point(target, dist, preferred_angle + angle_offset));
        }
    }
    let fallback = radial_point(target, INTERACTION_DISTANCE, preferred_angle);
    let ring_slots = (0..8)
        .map(|step| {
            radial_point(
                target,
                INTERACTION_DISTANCE,
                (step as f64) * std::f64::consts::PI / 4.0,
            )
        })
        .collect();

    OpenCandidates {
        preferred,
        fallback,
        ring_slots,
    }
}

pub fn open_start(slots: &[Loc], preferred: Loc) -> usize {
    let mut best = 0usize;
    for i in 0..slots.len() {
        if distance2d(slots[i], preferred) < distance2d(slots[best], preferred) {
            best = i;
        }
    }
    best
}

pub fn free_point_index(points: &[Loc], start_index: f64, occupied: &[Loc]) -> Option<usize> {
    if points.is_empty() {
        return None;
    }
    let clean_start = if start_index.is_nan() {
        0.0
    } else if !start_index.is_finite() {
        return None;
    } else {
        start_index.trunc().abs()
    };
    let start = (clean_start % (points.len() as f64)) as usize;
    for i in 0..points.len() {
        let idx = (start + i) % points.len();
        if !occupied
            .iter()
            .any(|&body| distance2d(body, points[idx]) <= TALK_POINT_GAP)
        {
            return Some(idx);
        }
    }
    Some(start)
}

pub fn yields_point(bodies: &[(Loc, f64)], point: Loc, actor_id: f64) -> bool {
    bodies
        .iter()
        .any(|&(body, body_id)| distance2d(body, point) <= TALK_POINT_GAP && body_id < actor_id)
}

pub fn standing_front_index(bot_point: Loc, target: Loc, front: &[Loc]) -> Option<usize> {
    if distance2d(bot_point, target) > MAX_INTERACTION_DISTANCE {
        return None;
    }
    let mut candidates: Vec<(usize, f64)> = front
        .iter()
        .enumerate()
        .filter_map(|(idx, &pt)| {
            let d = distance2d(bot_point, pt);
            if d <= INTERACTION_READY_RADIUS {
                Some((idx, d))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by(|a, b| f64_cmp_asc(a.1, b.1).then_with(|| a.0.cmp(&b.0)));
    candidates.first().map(|c| c.0)
}

pub fn within_reach(a: Loc, b: Loc, max_dist: f64, max_z_diff: Option<f64>) -> bool {
    if !(distance2d(a, b) <= max_dist) {
        return false;
    }
    if let Some(mz) = max_z_diff {
        if !((a.loc_z - b.loc_z).abs() <= mz) {
            return false;
        }
    }
    true
}

/// Rank candidate points by descending score using strict total float ordering.
pub fn best_scored_index(scores: &[f64]) -> Option<usize> {
    let mut ranked: Vec<(usize, f64)> = scores
        .iter()
        .enumerate()
        .map(|(i, &s)| (i, js_min(s, s)))
        .collect();
    ranked.sort_by(|a, b| f64_cmp_desc(a.1, b.1).then_with(|| a.0.cmp(&b.0)));
    ranked.first().map(|r| r.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn towns_catalog_matches_expected_sizes() {
        assert_eq!(TOWNS.len(), 6);
        let expected = [
            ("Talking Island", 42usize, 6usize),
            ("Gludin", 18, 6),
            ("Gludio", 22, 6),
            ("Dion", 31, 7),
            ("Giran", 42, 14),
            ("Oren", 29, 9),
        ];
        for (town, (name, poly_len, node_len)) in TOWNS.iter().zip(expected.iter()) {
            assert_eq!(town.name, *name);
            assert_eq!(town.polygon.len(), *poly_len);
            assert_eq!(town.nodes.len(), *node_len);
        }
    }

    #[test]
    fn js_round_and_to_i32_parity() {
        assert_eq!(js_round(0.5), 1.0);
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(-0.5), 0.0);
        assert!(js_round(-0.5).is_sign_negative());
        assert_eq!(js_round(-1.5), -1.0);
        assert_eq!(js_round(-1.6), -2.0);
        assert!(js_round(f64::NAN).is_nan());

        assert_eq!(js_to_i32(0.0), 0);
        assert_eq!(js_to_i32(-1.9), -1);
        assert_eq!(js_to_i32(2_147_483_648.0), i32::MIN);
        assert_eq!(js_to_i32(f64::NAN), 0);
        assert_eq!(js_to_i32(f64::INFINITY), 0);
    }

    #[test]
    fn find_town_polygon_and_center_fallback() {
        let giran_center = Loc::new(83396.0, 147904.0, -3404.0);
        assert_eq!(find_town_index(giran_center).map(|i| TOWNS[i].name), Some("Giran"));

        let dion_center = Loc::new(15631.0, 142885.0, -2704.0);
        assert_eq!(find_town_index(dion_center).map(|i| TOWNS[i].name), Some("Dion"));

        // Just outside polygon but within 1500 of center
        let near_ti = Loc::new(-84108.0, 245000.0, -3729.0);
        assert_eq!(find_town_index(near_ti).map(|i| TOWNS[i].name), Some("Talking Island"));

        // Far field
        let field = Loc::new(0.0, 0.0, 0.0);
        assert_eq!(find_town_index(field), None);
        assert_eq!(find_town_index(Loc::new(f64::NAN, 0.0, 0.0)), None);
    }

    #[test]
    fn route_step_exit_and_entry_with_gate() {
        let giran_center = Loc::new(83396.0, 147904.0, -3404.0);
        let west_field = Loc::new(70000.0, 148700.0, -3600.0);
        let west_gate = Gate {
            inside: Loc::new(77336.0, 148724.0, -3592.0),
            passage: Loc::new(77144.0, 148714.0, -3592.0),
            outside: Loc::new(76952.0, 148704.0, -3600.0),
        };
        assert_eq!(
            route_step(giran_center, west_field, Some(west_gate)),
            RouteStep::GateInside
        );
        assert_eq!(
            route_step(west_gate.inside, west_field, Some(west_gate)),
            RouteStep::GatePassage
        );
        assert_eq!(
            route_step(west_gate.passage, west_field, Some(west_gate)),
            RouteStep::Target
        );

        assert_eq!(
            route_step(west_field, giran_center, Some(west_gate)),
            RouteStep::GateOutside
        );
        assert_eq!(
            route_step(west_gate.outside, giran_center, Some(west_gate)),
            RouteStep::GatePassage
        );
        assert_eq!(
            route_step(west_gate.passage, giran_center, Some(west_gate)),
            RouteStep::GateInside
        );
    }

    #[test]
    fn varied_waypoint_and_progressive_segment() {
        let west_giran_shop = Loc::new(80456.0, 147864.0, -3504.0);
        let giran_gk = Loc::new(83396.0, 148144.0, -3404.0);
        let base = match route_step(west_giran_shop, giran_gk, None) {
            RouteStep::Point(p) => p,
            other => panic!("expected town node, got {other:?}"),
        };
        let seg1 = finalize_segment(
            west_giran_shop,
            base,
            giran_gk,
            false,
            Some("Giran"),
            Some("Giran"),
            7101.0,
            0.0,
        );
        let seg2 = finalize_segment(
            west_giran_shop,
            base,
            giran_gk,
            false,
            Some("Giran"),
            Some("Giran"),
            7102.0,
            0.0,
        );
        assert_eq!(seg1.reason, "new_waypoint_area");
        assert_eq!(seg1.arrival_radius, Some(WAYPOINT_AREA_ARRIVAL_RADIUS));
        assert_ne!(seg1.routed_to, base);
        assert_ne!(seg1.routed_to, seg2.routed_to);

        let retry = finalize_segment(
            west_giran_shop,
            base,
            giran_gk,
            false,
            Some("Giran"),
            Some("Giran"),
            7101.0,
            1.0,
        );
        assert_ne!(retry.routed_to, seg1.routed_to);

        let g_start = Loc::new(0.0, 0.0, 0.0);
        let g_end = Loc::new(6000.0, 0.0, -300.0);
        let g_seg = finalize_segment(g_start, g_end, g_end, false, None, None, 7201.0, 0.0);
        assert!(g_seg.uses_progressive_segment);
        assert_eq!(g_seg.reason, "new_waypoint_area");
        assert!(distance2d(g_start, g_seg.routed_to) < 1500.0);
    }

    #[test]
    fn heading_and_projection_parity() {
        assert_eq!(normalized_heading(None), None);
        assert_eq!(normalized_heading(Some(f64::NAN)), None);
        assert_eq!(normalized_heading(Some(0.0)), Some(0.0));
        assert_eq!(normalized_heading(Some(-16384.0)), Some(49152.0));

        let npc = Loc::new(1000.0, 1000.0, -100.0);
        assert_eq!(
            projected_point(npc, Some(0.0), STAGING_DISTANCE, 0.0),
            Some(Loc::new(1240.0, 1000.0, -100.0))
        );
        assert_eq!(
            projected_point(npc, Some(16384.0), STAGING_DISTANCE, 0.0),
            Some(Loc::new(1000.0, 1240.0, -100.0))
        );
        assert_eq!(projected_point(npc, None, STAGING_DISTANCE, 0.0), None);
    }

    #[test]
    fn free_point_yields_and_standing_front() {
        let pts = vec![
            Loc::new(1072.0, 1000.0, -100.0),
            Loc::new(1072.0, 1024.0, -100.0),
            Loc::new(1072.0, 976.0, -100.0),
        ];
        assert_eq!(free_point_index(&pts, 0.0, &[]), Some(0));
        assert_eq!(free_point_index(&pts, 23.0, &[]), Some(2));
        assert_eq!(
            free_point_index(&pts, 0.0, &[Loc::new(1077.0, 1000.0, -100.0)]),
            Some(1)
        );
        assert_eq!(free_point_index(&pts, 0.0, &pts), Some(0));
        assert_eq!(free_point_index(&[], 0.0, &[]), None);

        assert!(yields_point(
            &[(Loc::new(1072.0, 1000.0, 0.0), 10.0)],
            pts[0],
            20.0
        ));
        assert!(!yields_point(
            &[(Loc::new(1072.0, 1000.0, 0.0), 30.0)],
            pts[0],
            20.0
        ));

        let target = Loc::new(1000.0, 1000.0, -100.0);
        assert_eq!(
            standing_front_index(Loc::new(1072.0, 1020.0, -100.0), target, &pts),
            Some(1)
        );
        assert_eq!(
            standing_front_index(Loc::new(2000.0, 1000.0, -100.0), target, &pts),
            None
        );
    }

    #[test]
    fn open_candidates_and_los_samples() {
        let target = Loc::new(1000.0, 1000.0, -100.0);
        let b1 = open_candidates(target, Some(0.0), Loc::new(500.0, 1000.0, -100.0), 101.0);
        let b2 = open_candidates(target, Some(0.0), Loc::new(500.0, 1000.0, -100.0), 102.0);
        assert_eq!(b1.preferred.len(), 96);
        assert_eq!(b1.ring_slots.len(), 8);
        assert_ne!(b1.fallback, b2.fallback);

        let s = los_samples(Loc::new(0.0, 0.0, 0.0), Loc::new(72.0, 0.0, 0.0)).unwrap();
        assert_eq!(s.len(), 19);
        assert_eq!(s[0].3, "20_18");
        assert!(los_samples(Loc::new(0.0, 0.0, 0.0), Loc::new(200.0, 0.0, 0.0)).is_none());
        assert!(los_samples(Loc::new(0.0, 0.0, 0.0), Loc::new(72.0, 0.0, 64.0)).is_none());
    }

    #[test]
    fn nan_safe_score_ranking() {
        assert_eq!(best_scored_index(&[f64::NAN, 3.0, 10.0, -0.0]), Some(2));
        assert_eq!(best_scored_index(&[]), None);
    }
}
