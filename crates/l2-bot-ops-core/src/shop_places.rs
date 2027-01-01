//! Pure-safe town plaza polygons, stall geometry, uniform/center-outward ordering,
//! min-heap free-place index, and owner occupancy / spacing blocking.
//!
//! Zero external dependencies, zero `napi` dependencies, `#![forbid(unsafe_code)]`
//! inherited from `l2-bot-ops-core`.

use std::collections::HashMap;

use crate::f64_cmp_asc;

pub const SPACING: i32 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlazaHole {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub clearance: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlazaBox {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlazaPoint {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlazaPointF64 {
    pub loc_x: f64,
    pub loc_y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loc3 {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

pub struct PlazaSpec {
    pub name: &'static str,
    pub boundary: &'static [[i32; 2]],
    pub boundary_heights: Option<&'static [i32]>,
    pub margin: i32,
    pub distribution: Option<&'static str>,
    pub holes: &'static [PlazaHole],
    pub square: Option<PlazaBox>,
    pub center: Option<PlazaPoint>,
    pub travel_center: Option<PlazaPoint>,
    pub loc_z: i32,
    pub bot_shops: Option<bool>,
}

const fn rect_boundary(min_x: i32, max_x: i32, min_y: i32, max_y: i32) -> [[i32; 2]; 4] {
    [[min_x, min_y], [max_x, min_y], [max_x, max_y], [min_x, max_y]]
}

static GIRAN_BOUNDARY: [[i32; 2]; 4] = rect_boundary(80911, 82947, 147662, 149550);
static GIRAN_HOLES: [PlazaHole; 1] = [PlazaHole {
    min_x: 81667,
    max_x: 82174,
    min_y: 148354,
    max_y: 148857,
    clearance: 80,
}];
static GLUDIO_BOUNDARY: [[i32; 2]; 4] = rect_boundary(-14710, -14200, 122620, 123820);
static DION_BOUNDARY: [[i32; 2]; 8] = [
    [15575, 143050], [16665, 144618], [17082, 145399], [18101, 146231],
    [18564, 145810], [17813, 145422], [17129, 144877], [16364, 142984],
];
static TI_BOUNDARY: [[i32; 2]; 6] = [
    [-84242, 245018], [-83965, 244591], [-84553, 243951],
    [-84801, 244105], [-85256, 243540], [-85494, 243762],
];
static ELVEN_BOUNDARY: [[i32; 2]; 5] = [
    [46644, 50600], [47041, 49427], [46867, 48783],
    [46384, 49055], [46230, 50247],
];
static DARK_ELVEN_BOUNDARY: [[i32; 2]; 4] = [
    [12112, 16364], [13160, 16121], [13286, 16756], [12230, 17001],
];
static ORC_BOUNDARY: [[i32; 2]; 4] = [
    [-45219, -112854], [-45219, -111851], [-44647, -111993], [-43825, -112855],
];
static FLORAN_BOUNDARY: [[i32; 2]; 9] = [
    [16933, 169872], [16777, 170253], [17382, 170559],
    [18255, 170501], [18309, 170202], [17899, 170030],
    [17672, 170355], [17402, 170300], [17518, 169837],
];
static FLORAN_HEIGHTS: [i32; 9] = [-3495, -3498, -3502, -3499, -3496, -3499, -3508, -3507, -3501];
static DWARVEN_BOUNDARY: [[i32; 2]; 4] = [
    [115570, -178085], [115871, -179190], [115235, -179361], [115099, -177873],
];
static OREN_BOUNDARY: [[i32; 2]; 6] = [
    [82942, 53245], [82946, 54161], [82181, 54163],
    [82175, 53746], [81669, 53745], [81665, 53287],
];
static HUNTERS_BOUNDARY: [[i32; 2]; 5] = [
    [117437, 76275], [116628, 75417], [116157, 75751],
    [115910, 76188], [116395, 76915],
];
static ADEN_BOUNDARY: [[i32; 2]; 4] = [
    [146732, 26595], [146738, 27305], [148167, 27309], [148173, 26594],
];
static RUNE_BOUNDARY: [[i32; 2]; 4] = [
    [43248, -47812], [43329, -48311], [44978, -48312], [45006, -47721],
];
static GODDARD_BOUNDARY: [[i32; 2]; 10] = [
    [148750, -55483], [148257, -55709], [147976, -56081],
    [147411, -56052], [147174, -55712], [146704, -55743],
    [146855, -56198], [147622, -56624], [147789, -56569], [148642, -56101],
];
static GLUDIN_BOUNDARY: [[i32; 2]; 4] = rect_boundary(-81000, -80300, 149840, 150260);
static HEINE_BOUNDARY: [[i32; 2]; 4] = rect_boundary(110980, 111820, 218880, 219200);

pub static PLAZAS: &[PlazaSpec] = &[
    PlazaSpec {
        name: "Giran",
        boundary: &GIRAN_BOUNDARY,
        boundary_heights: None,
        margin: 60,
        distribution: Some("uniform"),
        holes: &GIRAN_HOLES,
        square: Some(PlazaBox { min_x: 80911, max_x: 83750, min_y: 147662, max_y: 149550 }),
        center: None,
        travel_center: None,
        loc_z: -3466,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Gludio",
        boundary: &GLUDIO_BOUNDARY,
        boundary_heights: None,
        margin: 60,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: None,
        loc_z: -3117,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Dion",
        boundary: &DION_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: None,
        loc_z: -2900,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Talking Island",
        boundary: &TI_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: Some(PlazaPoint { loc_x: -84700, loc_y: 244200, loc_z: None }),
        loc_z: -3730,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Elven Village",
        boundary: &ELVEN_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: Some(PlazaPoint { loc_x: 46600, loc_y: 49700, loc_z: None }),
        loc_z: -3060,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Dark Elven Village",
        boundary: &DARK_ELVEN_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: Some(PlazaPoint { loc_x: 12700, loc_y: 16600, loc_z: None }),
        loc_z: -4585,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Orc Village",
        boundary: &ORC_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: Some(PlazaPoint { loc_x: -44600, loc_y: -112400, loc_z: Some(-240) }),
        loc_z: -240,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Floran Village",
        boundary: &FLORAN_BOUNDARY,
        boundary_heights: Some(&FLORAN_HEIGHTS),
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: Some(PlazaPoint { loc_x: 17368, loc_y: 170200, loc_z: Some(-3504) }),
        travel_center: None,
        loc_z: -3501,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Dwarven Village",
        boundary: &DWARVEN_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: Some(PlazaPoint { loc_x: 115440, loc_y: -178580, loc_z: Some(-920) }),
        loc_z: -920,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Oren",
        boundary: &OREN_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: None,
        loc_z: -1496,
        bot_shops: Some(true),
    },
    PlazaSpec {
        name: "Hunter's Village",
        boundary: &HUNTERS_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: Some(PlazaPoint { loc_x: 116505, loc_y: 76109, loc_z: Some(-2717) }),
        travel_center: None,
        loc_z: -2717,
        bot_shops: Some(true),
    },
    PlazaSpec {
        name: "Aden",
        boundary: &ADEN_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: Some(PlazaPoint { loc_x: 147453, loc_y: 26951, loc_z: Some(-2205) }),
        travel_center: None,
        loc_z: -2205,
        bot_shops: Some(true),
    },
    PlazaSpec {
        name: "Rune",
        boundary: &RUNE_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: Some(PlazaPoint { loc_x: 44140, loc_y: -48039, loc_z: Some(-797) }),
        travel_center: None,
        loc_z: -797,
        bot_shops: Some(true),
    },
    PlazaSpec {
        name: "Goddard",
        boundary: &GODDARD_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: None,
        travel_center: None,
        loc_z: -2781,
        bot_shops: Some(true),
    },
    PlazaSpec {
        name: "Gludin",
        boundary: &GLUDIN_BOUNDARY,
        boundary_heights: None,
        margin: 60,
        distribution: None,
        holes: &[],
        square: None,
        center: Some(PlazaPoint { loc_x: -80752, loc_y: 149776, loc_z: None }),
        travel_center: None,
        loc_z: -3040,
        bot_shops: None,
    },
    PlazaSpec {
        name: "Heine",
        boundary: &HEINE_BOUNDARY,
        boundary_heights: None,
        margin: 55,
        distribution: None,
        holes: &[],
        square: None,
        center: Some(PlazaPoint { loc_x: 111386, loc_y: 219413, loc_z: None }),
        travel_center: None,
        loc_z: -3544,
        bot_shops: None,
    },
];

pub fn find_plaza(town: &str) -> Option<&'static PlazaSpec> {
    PLAZAS.iter().find(|p| p.name == town)
}

pub fn has_plaza(town: &str) -> bool {
    find_plaza(town).is_some()
}

fn bounds_of(boundary: &[[i32; 2]]) -> PlazaBox {
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for &[x, y] in boundary {
        if x < min_x {
            min_x = x;
        }
        if x > max_x {
            max_x = x;
        }
        if y < min_y {
            min_y = y;
        }
        if y > max_y {
            max_y = y;
        }
    }
    PlazaBox { min_x, max_x, min_y, max_y }
}

pub fn inside_polygon(x: f64, y: f64, boundary: &[[i32; 2]]) -> bool {
    if boundary.is_empty() {
        return false;
    }
    let mut inside = false;
    let mut j = boundary.len() - 1;
    for (i, &[xi_i, yi_i]) in boundary.iter().enumerate() {
        let xi = xi_i as f64;
        let yi = yi_i as f64;
        let xj = boundary[j][0] as f64;
        let yj = boundary[j][1] as f64;
        if (yi > y) != (yj > y) && x < ((xj - xi) * (y - yi) / (yj - yi)) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn edge_distance(x: f64, y: f64, boundary: &[[i32; 2]]) -> f64 {
    if boundary.is_empty() {
        return f64::INFINITY;
    }
    let mut best = f64::INFINITY;
    let mut j = boundary.len() - 1;
    for (i, &[bx_i, by_i]) in boundary.iter().enumerate() {
        let ax = boundary[j][0] as f64;
        let ay = boundary[j][1] as f64;
        let bx = bx_i as f64;
        let by = by_i as f64;
        let dx = bx - ax;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let raw_t = ((x - ax) * dx + (y - ay) * dy) / len_sq;
        let t = crate::js_clamp(raw_t, 0.0, 1.0);
        let dist = f64::hypot(x - (ax + t * dx), y - (ay + t * dy));
        if dist < best {
            best = dist;
        }
        j = i;
    }
    best
}

pub fn in_hole(x: f64, y: f64, hole: &PlazaHole) -> bool {
    x >= (hole.min_x - hole.clearance) as f64
        && x <= (hole.max_x + hole.clearance) as f64
        && y >= (hole.min_y - hole.clearance) as f64
        && y <= (hole.max_y + hole.clearance) as f64
}

pub fn is_on_square_at(row: &PlazaSpec, x: f64, y: f64) -> bool {
    if let Some(sq) = row.square {
        return x >= sq.min_x as f64
            && x <= sq.max_x as f64
            && y >= sq.min_y as f64
            && y <= sq.max_y as f64;
    }
    inside_polygon(x, y, row.boundary)
}

pub fn is_on_square_by_index(index: usize, x: f64, y: f64) -> bool {
    PLAZAS
        .get(index)
        .is_some_and(|row| is_on_square_at(row, x, y))
}

pub fn is_on_square(town: &str, x: f64, y: f64) -> bool {
    find_plaza(town).is_some_and(|row| is_on_square_at(row, x, y))
}

pub fn is_stall_area_at(row: &PlazaSpec, x: f64, y: f64) -> bool {
    if !x.is_finite() || !y.is_finite() {
        return false;
    }
    if !inside_polygon(x, y, row.boundary) || edge_distance(x, y, row.boundary) < row.margin as f64
    {
        return false;
    }
    !row.holes.iter().any(|hole| in_hole(x, y, hole))
}

pub fn is_stall_area_by_index(index: usize, x: f64, y: f64) -> bool {
    PLAZAS
        .get(index)
        .is_some_and(|row| is_stall_area_at(row, x, y))
}

pub fn is_stall_area(town: &str, x: f64, y: f64) -> bool {
    find_plaza(town).is_some_and(|row| is_stall_area_at(row, x, y))
}

pub fn stall_bounds(town: &str) -> Option<PlazaBox> {
    let row = find_plaza(town)?;
    let b = bounds_of(row.boundary);
    Some(PlazaBox {
        min_x: b.min_x + row.margin,
        max_x: b.max_x - row.margin,
        min_y: b.min_y + row.margin,
        max_y: b.max_y - row.margin,
    })
}

fn centroid(boundary: &[[i32; 2]]) -> PlazaPointF64 {
    let mut area = 0.0_f64;
    let mut cx = 0.0_f64;
    let mut cy = 0.0_f64;
    if boundary.is_empty() {
        return PlazaPointF64 { loc_x: f64::NAN, loc_y: f64::NAN };
    }
    let mut j = boundary.len() - 1;
    for (i, &[x1_i, y1_i]) in boundary.iter().enumerate() {
        let x0 = boundary[j][0] as f64;
        let y0 = boundary[j][1] as f64;
        let x1 = x1_i as f64;
        let y1 = y1_i as f64;
        let cross = x0 * y1 - x1 * y0;
        area += cross;
        cx += (x0 + x1) * cross;
        cy += (y0 + y1) * cross;
        j = i;
    }
    PlazaPointF64 {
        loc_x: cx / (3.0 * area),
        loc_y: cy / (3.0 * area),
    }
}

pub fn fill_center(town: &str) -> Option<PlazaPointF64> {
    let row = find_plaza(town)?;
    if let Some(hole) = row.holes.first() {
        return Some(PlazaPointF64 {
            loc_x: (hole.min_x + hole.max_x) as f64 / 2.0,
            loc_y: (hole.min_y + hole.max_y) as f64 / 2.0,
        });
    }
    Some(centroid(row.boundary))
}

pub fn candidates_for_town(town: &str) -> Vec<i32> {
    let Some(bounds) = stall_bounds(town) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut loc_x = bounds.min_x;
    while loc_x <= bounds.max_x {
        let mut loc_y = bounds.min_y;
        while loc_y <= bounds.max_y {
            if is_stall_area(town, loc_x as f64, loc_y as f64) {
                out.push(loc_x);
                out.push(loc_y);
            }
            loc_y += SPACING;
        }
        loc_x += SPACING;
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct Candidate {
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    distance: f64,
}

fn spread_places(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let n = candidates.len();
    let mut nearest = vec![f64::INFINITY; n];
    let mut ordered = Vec::with_capacity(n);
    let mut next = 0usize;
    while ordered.len() < n {
        let selected = candidates[next];
        ordered.push(selected);
        nearest[next] = -1.0;
        let mut farthest = -1.0_f64;
        for (i, cand) in candidates.iter().enumerate() {
            if nearest[i] < 0.0 {
                continue;
            }
            let dx = cand.loc_x as f64 - selected.loc_x as f64;
            let dy = cand.loc_y as f64 - selected.loc_y as f64;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq < nearest[i] {
                nearest[i] = dist_sq;
            }
            if nearest[i] > farthest {
                farthest = nearest[i];
                next = i;
            }
        }
    }
    ordered
}

fn heap_push(heap: &mut Vec<usize>, value: usize) {
    heap.push(value);
    let mut index = heap.len() - 1;
    while index > 0 {
        let parent = (index - 1) >> 1;
        if heap[parent] <= value {
            break;
        }
        heap[index] = heap[parent];
        index = parent;
    }
    heap[index] = value;
}

fn heap_pop(heap: &mut Vec<usize>) -> Option<usize> {
    if heap.is_empty() {
        return None;
    }
    let top = heap[0];
    let last = heap.pop().unwrap();
    if !heap.is_empty() {
        let mut index = 0usize;
        loop {
            let left = index * 2 + 1;
            if left >= heap.len() {
                break;
            }
            let right = left + 1;
            let child = if right < heap.len() && heap[right] < heap[left] {
                right
            } else {
                left
            };
            if heap[child] >= last {
                break;
            }
            heap[index] = heap[child];
            index = child;
        }
        heap[index] = last;
    }
    Some(top)
}

#[derive(Debug, Clone)]
struct TownGrid {
    origin_x: i32,
    origin_y: i32,
    cols: usize,
    rows: usize,
    cell_place: Vec<i32>,
    xs: Vec<i32>,
    ys: Vec<i32>,
    zs: Vec<i32>,
    blockers: Vec<u32>,
    in_heap: Vec<u8>,
    heap: Vec<usize>,
}

impl TownGrid {
    fn places_near(&self, x: f64, y: f64) -> Vec<usize> {
        let mut found = Vec::new();
        if self.cols == 0 || self.rows == 0 {
            return found;
        }
        let sp = SPACING as f64;
        let ox = self.origin_x as f64;
        let oy = self.origin_y as f64;
        let from_col_f = ((x - ox - sp) / sp).ceil().max(0.0);
        let to_col_f = ((x - ox + sp) / sp).floor().min((self.cols - 1) as f64);
        let from_row_f = ((y - oy - sp) / sp).ceil().max(0.0);
        let to_row_f = ((y - oy + sp) / sp).floor().min((self.rows - 1) as f64);
        if from_col_f > to_col_f || from_row_f > to_row_f {
            return found;
        }
        let from_col = from_col_f as usize;
        let to_col = to_col_f as usize;
        let from_row = from_row_f as usize;
        let to_row = to_row_f as usize;
        let sp_sq = sp * sp;
        for line in from_row..=to_row {
            for col in from_col..=to_col {
                let place = self.cell_place[line * self.cols + col];
                if place < 0 {
                    continue;
                }
                let idx = place as usize;
                let dx = self.xs[idx] as f64 - x;
                let dy = self.ys[idx] as f64 - y;
                if dx * dx + dy * dy < sp_sq {
                    found.push(idx);
                }
            }
        }
        found
    }
}

#[derive(Debug, Clone)]
struct OccupantRecord {
    town: String,
    loc_x: f64,
    loc_y: f64,
    places: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct ShopPlacesRegistry {
    towns: HashMap<String, TownGrid>,
    occupants: HashMap<String, OccupantRecord>,
}

impl ShopPlacesRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_town_built(&self, town: &str) -> bool {
        self.towns.contains_key(town)
    }

    pub fn init_town(&mut self, town: &str, candidates_xyz: &[i32]) -> Result<(), &'static str> {
        if candidates_xyz.len() % 3 != 0 {
            return Err("candidates_xyz length must be a multiple of 3");
        }
        let row = find_plaza(town).ok_or("unknown plaza town")?;
        let bounds = stall_bounds(town).ok_or("unknown plaza town")?;
        let center = fill_center(town).ok_or("unknown plaza town")?;

        let mut candidates = Vec::with_capacity(candidates_xyz.len() / 3);
        for chunk in candidates_xyz.chunks_exact(3) {
            let loc_x = chunk[0];
            let loc_y = chunk[1];
            let loc_z = chunk[2];
            let distance = f64::hypot(loc_x as f64 - center.loc_x, loc_y as f64 - center.loc_y);
            candidates.push(Candidate { loc_x, loc_y, loc_z, distance });
        }

        candidates.sort_by(|a, b| {
            f64_cmp_asc(a.distance, b.distance)
                .then_with(|| a.loc_y.cmp(&b.loc_y))
                .then_with(|| a.loc_x.cmp(&b.loc_x))
        });

        if row.distribution == Some("uniform") {
            candidates = spread_places(candidates);
        }

        let count = candidates.len();
        let cols = (((bounds.max_x - bounds.min_x) / SPACING) + 1).max(0) as usize;
        let rows = (((bounds.max_y - bounds.min_y) / SPACING) + 1).max(0) as usize;
        let mut grid = TownGrid {
            origin_x: bounds.min_x,
            origin_y: bounds.min_y,
            cols,
            rows,
            cell_place: vec![-1; cols.saturating_mul(rows)],
            xs: vec![0; count],
            ys: vec![0; count],
            zs: vec![0; count],
            blockers: vec![0; count],
            in_heap: vec![0; count],
            heap: (0..count).collect(),
        };

        for (index, loc) in candidates.iter().enumerate() {
            grid.xs[index] = loc.loc_x;
            grid.ys[index] = loc.loc_y;
            grid.zs[index] = loc.loc_z;
            grid.in_heap[index] = 1;
            let col_i = (i64::from(loc.loc_x) - i64::from(bounds.min_x)) / i64::from(SPACING);
            let row_i = (i64::from(loc.loc_y) - i64::from(bounds.min_y)) / i64::from(SPACING);
            if col_i >= 0 && row_i >= 0 {
                let col = col_i as usize;
                let line = row_i as usize;
                if col < cols && line < rows {
                    grid.cell_place[line * cols + col] = index as i32;
                }
            }
        }

        // Owners recorded before the build block now.
        for record in self.occupants.values_mut() {
            if record.town == town {
                record.places = grid.places_near(record.loc_x, record.loc_y);
                for &place in &record.places {
                    grid.blockers[place] = grid.blockers[place].saturating_add(1);
                }
            }
        }

        self.towns.insert(town.to_string(), grid);
        Ok(())
    }

    pub fn release(&mut self, owner: &str) {
        let Some(record) = self.occupants.remove(owner) else {
            return;
        };
        if let Some(grid) = self.towns.get_mut(&record.town) {
            for place in record.places {
                if grid.blockers[place] > 0 {
                    grid.blockers[place] -= 1;
                }
                if grid.blockers[place] == 0 && grid.in_heap[place] == 0 {
                    grid.in_heap[place] = 1;
                    heap_push(&mut grid.heap, place);
                }
            }
        }
    }

    pub fn occupy(&mut self, owner: &str, town: &str, loc_x: f64, loc_y: f64) {
        self.release(owner);
        if !has_plaza(town) || !loc_x.is_finite() || !loc_y.is_finite() {
            return;
        }
        let mut places = Vec::new();
        if let Some(grid) = self.towns.get_mut(town) {
            places = grid.places_near(loc_x, loc_y);
            for &place in &places {
                grid.blockers[place] = grid.blockers[place].saturating_add(1);
            }
        }
        self.occupants.insert(
            owner.to_string(),
            OccupantRecord {
                town: town.to_string(),
                loc_x,
                loc_y,
                places,
            },
        );
    }

    pub fn release_states(&mut self) {
        let state_owners: Vec<String> = self
            .occupants
            .keys()
            .filter(|k| k.starts_with("state:"))
            .cloned()
            .collect();
        for owner in state_owners {
            self.release(&owner);
        }
    }

    pub fn sync_state(&mut self, owner: &str, town: Option<&str>, loc_x: f64, loc_y: f64) {
        let Some(town_name) = town else {
            if self.occupants.contains_key(owner) {
                self.release(owner);
            }
            return;
        };
        if let Some(record) = self.occupants.get(owner) {
            if record.town == town_name && record.loc_x == loc_x && record.loc_y == loc_y {
                return;
            }
        }
        self.occupy(owner, town_name, loc_x, loc_y);
    }

    /// Project an authored city shop onto the nearest walkable, unoccupied
    /// plaza slot. Only used on placement, never for the regular market tick.
    pub fn take_nearest(&mut self, town: &str, owner: &str, x: i32, y: i32) -> Option<Loc3> {
        self.towns.get(town)?;
        self.release(owner);
        let grid = self.towns.get(town)?;
        let i = (0..grid.xs.len())
            .filter(|&i| grid.blockers[i] == 0)
            .min_by_key(|&i| {
                let dx = i128::from(grid.xs[i]) - i128::from(x);
                let dy = i128::from(grid.ys[i]) - i128::from(y);
                dx * dx + dy * dy
            })?;
        let loc = Loc3 {
            loc_x: grid.xs[i],
            loc_y: grid.ys[i],
            loc_z: grid.zs[i],
        };
        self.occupy(owner, town, loc.loc_x.into(), loc.loc_y.into());
        Some(loc)
    }

    pub fn take(&mut self, town: &str, owner: &str) -> Option<Loc3> {
        if !self.towns.contains_key(town) {
            return None;
        }
        self.release(owner);
        let mut chosen: Option<Loc3> = None;
        if let Some(grid) = self.towns.get_mut(town) {
            while let Some(place) = heap_pop(&mut grid.heap) {
                grid.in_heap[place] = 0;
                if grid.blockers[place] != 0 {
                    continue;
                }
                chosen = Some(Loc3 {
                    loc_x: grid.xs[place],
                    loc_y: grid.ys[place],
                    loc_z: grid.zs[place],
                });
                break;
            }
        }
        if let Some(loc) = chosen {
            self.occupy(owner, town, loc.loc_x as f64, loc.loc_y as f64);
        }
        chosen
    }

    pub fn places(&self, town: &str) -> Vec<Loc3> {
        let Some(grid) = self.towns.get(town) else {
            return Vec::new();
        };
        (0..grid.xs.len())
            .map(|i| Loc3 {
                loc_x: grid.xs[i],
                loc_y: grid.ys[i],
                loc_z: grid.zs[i],
            })
            .collect()
    }

    pub fn free_count(&self, town: &str) -> usize {
        let Some(grid) = self.towns.get(town) else {
            return 0;
        };
        grid.blockers.iter().filter(|&&b| b == 0).count()
    }

    pub fn reset(&mut self) {
        self.occupants.clear();
        self.towns.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_flat_town(reg: &mut ShopPlacesRegistry, town: &str) {
        let raw = candidates_for_town(town);
        let z = find_plaza(town).unwrap().loc_z;
        let mut xyz = Vec::with_capacity((raw.len() / 2) * 3);
        for pair in raw.chunks_exact(2) {
            xyz.push(pair[0]);
            xyz.push(pair[1]);
            xyz.push(z);
        }
        reg.init_town(town, &xyz).unwrap();
    }

    #[test]
    fn all_16_plazas_present_and_geometry_valid() {
        assert_eq!(PLAZAS.len(), 16);
        assert!(has_plaza("Giran"));
        assert!(!has_plaza("NonExistent"));
        assert!(!has_plaza(""));
        assert!(is_stall_area("Aden", 147450.0, 26950.0));
        assert!(!is_stall_area("Aden", 147450.0, 25807.0));
        assert!(!is_stall_area("Aden", f64::NAN, 26950.0));
        assert!(!is_stall_area("Giran", 81900.0, 148600.0)); // inside central column hole
        assert!(is_on_square("Giran", 83550.0, 148093.0)); // terrace
        assert!(!is_stall_area("Giran", 83550.0, 148093.0)); // outside stall boundary
    }

    #[test]
    fn giran_uniform_distribution_and_heap_reuse() {
        let mut reg = ShopPlacesRegistry::new();
        build_flat_town(&mut reg, "Giran");
        let all = reg.places("Giran");
        assert!(all.len() > 200);
        let initial_free = reg.free_count("Giran");
        assert_eq!(initial_free, all.len());

        let p0 = reg.take("Giran", "bot:0").unwrap();
        let p1 = reg.take("Giran", "bot:1").unwrap();
        let d = f64::hypot((p0.loc_x - p1.loc_x) as f64, (p0.loc_y - p1.loc_y) as f64);
        assert!(d >= 100.0);

        reg.release("bot:0");
        let p0_again = reg.take("Giran", "bot:replacement").unwrap();
        assert_eq!(p0_again, p0);

        // Re-taking by same owner releases previous slot before re-allocating the lowest free slot
        let p2 = reg.take("Giran", "bot:1").unwrap();
        assert_eq!(p2, p1);
        assert_eq!(reg.free_count("Giran") + 2, all.len());

        reg.reset();
        assert!(!reg.is_town_built("Giran"));
    }

    #[test]
    fn pre_build_occupants_block_on_init_and_sync_state() {
        let mut reg = ShopPlacesRegistry::new();
        reg.sync_state("state:10", Some("Gludio"), -14455.0, 123220.0);
        reg.sync_state("state:10", Some("Gludio"), -14455.0, 123220.0); // no-op
        build_flat_town(&mut reg, "Gludio");
        let total = reg.places("Gludio").len();
        let free_before = reg.free_count("Gludio");
        assert!(free_before < total);

        let stall = reg.take("Gludio", "test:1").unwrap();
        let d = f64::hypot(stall.loc_x as f64 - (-14455.0), stall.loc_y as f64 - 123220.0);
        assert!(d >= SPACING as f64);

        reg.release_states();
        // Only test:1 remains
        assert!(reg.free_count("Gludio") > free_before - 1);
    }

    #[test]
    fn full_plaza_returns_none_and_large_coords_safe() {
        let mut reg = ShopPlacesRegistry::new();
        build_flat_town(&mut reg, "Gludio");
        reg.occupy("far:1", "Gludio", 1e18, -1e18);
        let bounds = stall_bounds("Gludio").unwrap();
        let mut idx = 0;
        let mut x = bounds.min_x;
        while x <= bounds.max_x {
            let mut y = bounds.min_y;
            while y <= bounds.max_y {
                reg.occupy(&format!("fill:{idx}"), "Gludio", x as f64, y as f64);
                idx += 1;
                y += 20;
            }
            x += 20;
        }
        assert_eq!(reg.free_count("Gludio"), 0);
        assert_eq!(reg.take("Gludio", "overflow"), None);
    }
}
