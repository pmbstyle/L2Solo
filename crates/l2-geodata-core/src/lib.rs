#![forbid(unsafe_code)]

//! Pure-Rust, zero-`napi-rs` L2 C4 geodata, barrier, obstacle, line-of-sight,
//! straight-walk, and A* pathfinding engine mirroring `GeodataEngine.js`,
//! `Siege/Barriers.js`, `GardenOfEvaBarriers.js`, and `VirtualObstacles/index.js`.
//!
//! Uses Aeneas-verified integer primitives from `l2-geodata-verified` for L2J
//! cell decoding, step rules, region/cell indexing, vertical A* heuristics,
//! and line-of-sight vertical clearance.

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

use l2_geodata_verified::{
    block_index_in_region, cell_in_block, cell_step_allowed, decode_cell_nswe, decode_cell_z,
    see_over_clear, vertical_heuristic_units, MAX_LAYER_STEP,
};

pub const REGION_OFFSET_X: i32 = 20;
pub const REGION_OFFSET_Y: i32 = 18;
pub const MAX_CELL_LAYERS: usize = 256;
pub const SEE_OVER_NEAR_POINTS: i32 = 2;

pub const EAST: u8 = 1;
pub const WEST: u8 = 2;
pub const SOUTH: u8 = 4;
pub const NORTH: u8 = 8;

const NEIGHBOURS: [(i32, i32, u8); 4] = [
    (0, -1, NORTH),
    (0, 1, SOUTH),
    (1, 0, EAST),
    (-1, 0, WEST),
];

pub const MAX_REGIONS: usize = 512;
pub const MAX_REGION_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_CASTLES: usize = 32;
pub const MAX_DOORS_PER_CASTLE: usize = 32;
pub const MAX_GOE_DOORS: usize = 256;
/// Default Garden of Eva automatic door open/close phase duration (ms).
pub const GARDEN_OF_EVA_CYCLE_MS: u64 = 420_000;

/// Lifecycle state for the Garden of Eva timed door barrier group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GardenDoorState {
    Inactive = 0,
    Closed = 1,
    Open = 2,
}

impl GardenDoorState {
    pub const ALL: [Self; 3] = [Self::Inactive, Self::Closed, Self::Open];

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::Closed => "closed",
            Self::Open => "open",
        }
    }
}

/// Periodic open/close state machine shared by Garden of Eva doors (`geodata.barrier_garden_of_eva`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GardenDoorCycle {
    state: GardenDoorState,
    auto_open_ms: u64,
    auto_close_ms: u64,
    next_transition_at_ms: u64,
}

impl Default for GardenDoorCycle {
    fn default() -> Self {
        Self::inactive()
    }
}

impl GardenDoorCycle {
    #[inline]
    pub const fn inactive() -> Self {
        Self {
            state: GardenDoorState::Inactive,
            auto_open_ms: GARDEN_OF_EVA_CYCLE_MS,
            auto_close_ms: GARDEN_OF_EVA_CYCLE_MS,
            next_transition_at_ms: u64::MAX,
        }
    }

    #[inline]
    pub fn new(initial_open: bool, auto_open_ms: u64, auto_close_ms: u64, now_ms: u64) -> Self {
        let open_ms = auto_open_ms.max(1);
        let close_ms = auto_close_ms.max(1);
        let (state, delay) = if initial_open {
            (GardenDoorState::Open, close_ms)
        } else {
            (GardenDoorState::Closed, open_ms)
        };
        Self {
            state,
            auto_open_ms: open_ms,
            auto_close_ms: close_ms,
            next_transition_at_ms: now_ms.saturating_add(delay),
        }
    }

    #[inline]
    pub const fn state(&self) -> GardenDoorState {
        self.state
    }

    #[inline]
    pub const fn is_closed(&self) -> bool {
        matches!(self.state, GardenDoorState::Closed)
    }

    /// Advances the door cycle; returns `Some(new_state)` only when a transition occurred.
    #[inline]
    pub fn tick(&mut self, now_ms: u64) -> Option<GardenDoorState> {
        if self.state == GardenDoorState::Inactive || now_ms < self.next_transition_at_ms {
            return None;
        }
        let (next_state, delay) = match self.state {
            GardenDoorState::Open => (GardenDoorState::Closed, self.auto_open_ms),
            GardenDoorState::Closed => (GardenDoorState::Open, self.auto_close_ms),
            GardenDoorState::Inactive => return None,
        };
        self.state = next_state;
        self.next_transition_at_ms = now_ms.saturating_add(delay);
        Some(next_state)
    }
}

/// Counts zero-width axis-aligned Garden of Eva door planes (`minX == maxX` or `minY == maxY`).
#[inline]
pub fn garden_of_eva_zero_width_walls(doors: &[[f64; 6]]) -> usize {
    doors
        .iter()
        .filter(|b| (b[3] - b[0]).abs() < 1e-9 || (b[4] - b[1]).abs() < 1e-9)
        .count()
}
pub const MAX_OBSTACLES_PER_REGION: usize = 4096;
pub const MAX_POLYGON_POINTS: usize = 256;
pub const MAX_ASTAR_NODES_CAP: u32 = 2_000_000;

/// Selects the nearest multilayer geodata Z layer (tie goes to the earlier index).
pub fn select_nearest_layer(layers: &[i32], query_z: i32) -> Option<(usize, i32)> {
    let mut best: Option<(usize, i32, i64)> = None;
    for (idx, &z) in layers.iter().enumerate() {
        let dist = (i64::from(z) - i64::from(query_z)).abs();
        if best.is_none_or(|(_, _, bd)| dist < bd) {
            best = Some((idx, z, dist));
        }
    }
    best.map(|(i, z, _)| (i, z))
}

/// Fallback `(z, nswe)` when a geodata region/block is missing (`15`) or blocked (`0`).
#[inline]
pub const fn fallback_cell(input_z: i32, blocked: bool) -> (i32, u8) {
    (input_z, if blocked { 0 } else { 15 })
}

/// Evaluates pure LOS branch rules (`geodata.los`) matching `GeodataEngine.canSee`.
#[inline]
pub fn los_same_cell_clear(has_data: bool, z: i32, tz: i32) -> bool {
    !has_data || z == tz
}

/// Pure near-2D LOS check (`distance < 64` requires `|z - tz| <= 64`).
#[inline]
pub fn los_near_2d_clear(distance: f64, z: i32, tz: i32) -> bool {
    if !distance.is_finite() {
        return false;
    }
    if distance < 64.0 {
        (i64::from(z) - i64::from(tz)).abs() <= 64
    } else {
        true
    }
}

/// Fast non-cryptographic FxHasher for internal integer coordinate maps (zero external deps).
#[derive(Default)]
struct FxHasher {
    hash: u64,
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        const K: u64 = 0x517cc1b727220a95;
        for &b in bytes {
            self.hash = (self.hash.rotate_left(5) ^ (b as u64)).wrapping_mul(K);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        const K: u64 = 0x517cc1b727220a95;
        self.hash = (self.hash.rotate_left(5) ^ (i as u64)).wrapping_mul(K);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.write_u32(i as u32);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        const K: u64 = 0x517cc1b727220a95;
        self.hash = (self.hash.rotate_left(5) ^ i).wrapping_mul(K);
    }
}

type FxHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

#[inline]
fn js_to_i32(v: f64) -> i32 {
    if !v.is_finite() || v == 0.0 {
        return 0;
    }
    let t = v.trunc();
    // Matches ECMA-262 ToInt32 (modulo 2^32, signed).
    let rem = t.rem_euclid(4294967296.0) as u32;
    rem as i32
}

#[inline]
fn js_round_i32(v: f64) -> i32 {
    // Exact ECMAScript Math.round semantics (including 0.5 - 2^-54 -> 0 and -0.5 -> 0).
    let f = v.floor();
    if v - f >= 0.5 {
        (f + 1.0) as i32
    } else {
        f as i32
    }
}

#[inline]
fn canon_f64_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
pub fn region_x_of(x: i32) -> i32 {
    (x >> 15) + REGION_OFFSET_X
}

#[inline]
pub fn region_y_of(y: i32) -> i32 {
    (y >> 15) + REGION_OFFSET_Y
}

#[inline]
pub fn pack_region_key(rx: i32, ry: i32) -> u64 {
    (((rx as u32) as u64) << 32) | ((ry as u32) as u64)
}

#[derive(Clone, Debug)]
pub struct CellSlot {
    pub n: usize,
    pub closed: bool,
    pub z: [i32; MAX_CELL_LAYERS],
    pub nswe: [u8; MAX_CELL_LAYERS],
}

impl Default for CellSlot {
    fn default() -> Self {
        Self::new()
    }
}

impl CellSlot {
    pub fn new() -> Self {
        Self {
            n: 0,
            closed: false,
            z: [0; MAX_CELL_LAYERS],
            nswe: [0; MAX_CELL_LAYERS],
        }
    }

    #[inline]
    fn has_data(&self) -> bool {
        self.n > 0 || self.closed
    }

    #[inline]
    fn nearest_layer(&self, z: f64) -> Option<usize> {
        if self.n == 0 {
            return None;
        }
        if z.fract() == 0.0 && z >= (i32::MIN as f64) && z <= (i32::MAX as f64) {
            return select_nearest_layer(&self.z[..self.n], z as i32).map(|(i, _)| i);
        }
        let mut best: Option<usize> = None;
        let mut best_diff = f64::INFINITY;
        for l in 0..self.n {
            let diff = ((self.z[l] as f64) - z).abs();
            if diff < best_diff {
                best_diff = diff;
                best = Some(l);
            }
        }
        best
    }

    #[inline]
    fn nearest_z(&self, z: f64) -> f64 {
        match self.nearest_layer(z) {
            Some(l) => self.z[l] as f64,
            None => z,
        }
    }

    #[inline]
    fn opens_toward(&self, z: f64, sides: u8) -> bool {
        if self.closed {
            return false;
        }
        if self.n == 0 {
            return true;
        }
        match self.nearest_layer(z) {
            Some(l) => (self.nswe[l] & sides) == sides,
            None => false,
        }
    }

    #[inline]
    fn next_higher_z(&self, z: f64) -> f64 {
        if self.closed || self.n == 0 {
            return z;
        }
        let mut higher = f64::INFINITY;
        for l in 0..self.n {
            let lz = self.z[l] as f64;
            if lz == z {
                return z;
            }
            if lz > z && lz < higher {
                higher = lz;
            }
        }
        if higher.is_infinite() {
            z
        } else {
            higher
        }
    }
}

#[derive(Clone, Debug)]
pub enum ObstacleShape {
    Circle {
        x: f64,
        y: f64,
        r_sq: f64,
    },
    Polygon {
        points: Vec<(f64, f64)>,
        min_x: f64,
        max_x: f64,
        min_y: f64,
        max_y: f64,
    },
    /// `door_wall`: `0` = none, `1` = N, `2` = S, `3` = W, `4` = E.
    BoxDoor {
        min_x: f64,
        max_x: f64,
        min_y: f64,
        max_y: f64,
        door_wall: u8,
        door_min: f64,
        door_max: f64,
    },
    HorizWall {
        y: f64,
        min_x: f64,
        max_x: f64,
        gate_x: f64,
        half_gate: f64,
    },
    VertWall {
        x: f64,
        min_y: f64,
        max_y: f64,
        gate_y: f64,
        half_gate: f64,
    },
}

#[inline]
fn point_in_polygon(x: f64, y: f64, points: &[(f64, f64)]) -> bool {
    let len = points.len();
    if len < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = len - 1;
    for i in 0..len {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        let dy = yj - yi;
        let denom = if dy != 0.0 { dy } else { 1.0 };
        let intersects = ((yi > y) != (yj > y)) && (x < ((xj - xi) * (y - yi)) / denom + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[inline]
fn check_obstacles_slice(shapes: &[ObstacleShape], x: f64, y: f64) -> bool {
    for shape in shapes {
        match shape {
            ObstacleShape::Circle { x: bx, y: by, r_sq } => {
                let dx = x - bx;
                let dy = y - by;
                if dx * dx + dy * dy < *r_sq {
                    return true;
                }
            }
            ObstacleShape::Polygon {
                points,
                min_x,
                max_x,
                min_y,
                max_y,
            } => {
                if x >= *min_x && x <= *max_x && y >= *min_y && y <= *max_y
                    && point_in_polygon(x, y, points)
                {
                    return true;
                }
            }
            ObstacleShape::BoxDoor {
                min_x,
                max_x,
                min_y,
                max_y,
                door_wall,
                door_min,
                door_max,
            } => {
                if (y - min_y).abs() < 64.0 && x >= *min_x && x <= *max_x {
                    if *door_wall == 1 && x >= *door_min && x <= *door_max {
                        continue;
                    }
                    return true;
                }
                if (y - max_y).abs() < 64.0 && x >= *min_x && x <= *max_x {
                    if *door_wall == 2 && x >= *door_min && x <= *door_max {
                        continue;
                    }
                    return true;
                }
                if (x - min_x).abs() < 64.0 && y >= *min_y && y <= *max_y {
                    if *door_wall == 3 && y >= *door_min && y <= *door_max {
                        continue;
                    }
                    return true;
                }
                if (x - max_x).abs() < 64.0 && y >= *min_y && y <= *max_y {
                    if *door_wall == 4 && y >= *door_min && y <= *door_max {
                        continue;
                    }
                    return true;
                }
            }
            ObstacleShape::HorizWall {
                y: wy,
                min_x,
                max_x,
                gate_x,
                half_gate,
            } => {
                if (y - wy).abs() < 80.0
                    && x >= *min_x
                    && x <= *max_x
                    && (x - gate_x).abs() > *half_gate
                {
                    return true;
                }
            }
            ObstacleShape::VertWall {
                x: wx,
                min_y,
                max_y,
                gate_y,
                half_gate,
            } => {
                if (x - wx).abs() < 80.0
                    && y >= *min_y
                    && y <= *max_y
                    && (y - gate_y).abs() > *half_gate
                {
                    return true;
                }
            }
        }
    }
    false
}

#[derive(Clone, Copy, Debug)]
pub struct CastleDoorPlane {
    pub pos_x: f64,
    pub pos_y: f64,
    pub pos_z: f64,
    pub tx: f64,
    pub ty: f64,
    pub nx: f64,
    pub ny: f64,
    pub min_z: f64,
    pub max_z: f64,
    pub min_along: f64,
    pub max_along: f64,
    pub plane: f64,
}

#[derive(Clone, Debug)]
pub struct CastleBarriers {
    pub bounds: [f64; 6], // [minX, minY, minZ, maxX, maxY, maxZ]
    pub doors: Vec<CastleDoorPlane>,
}

/// Builds a `CastleDoorPlane` matching `Siege/Barriers.js` `footprintFor`:
/// compares only edges `(0, 1)` and `(1, 2)`, centers `plane` across the
/// footprint corners, and pads non-wall gate leaves by `1.0` world unit to
/// close the C4 double-gate seam.
pub fn castle_door_plane_from_geometry(
    pos_x: f64,
    pos_y: f64,
    pos_z: f64,
    bounds: [f64; 6],
    footprint: Option<[f64; 8]>,
    is_wall: bool,
) -> Option<CastleDoorPlane> {
    let [min_x, min_y, min_z, max_x, max_y, max_z] = bounds;
    let corners: [[f64; 2]; 4] = match footprint {
        Some([x0, y0, x1, y1, x2, y2, x3, y3]) => [[x0, y0], [x1, y1], [x2, y2], [x3, y3]],
        None => [
            [min_x, min_y],
            [max_x, min_y],
            [max_x, max_y],
            [min_x, max_y],
        ],
    };
    let e0 = (corners[1][0] - corners[0][0], corners[1][1] - corners[0][1]);
    let e1 = (corners[2][0] - corners[1][0], corners[2][1] - corners[1][1]);
    let len0 = e0.0.hypot(e0.1);
    let len1 = e1.0.hypot(e1.1);
    let (dx, dy, len) = if len1 > len0 {
        (e1.0, e1.1, len1)
    } else {
        (e0.0, e0.1, len0)
    };
    if !len.is_finite() || len <= 1e-9 {
        return None;
    }
    let tx = dx / len;
    let ty = dy / len;
    let nx = -ty;
    let ny = tx;
    let mut min_along = f64::INFINITY;
    let mut max_along = f64::NEG_INFINITY;
    let mut min_across = f64::INFINITY;
    let mut max_across = f64::NEG_INFINITY;
    for &[cx, cy] in &corners {
        let along = cx * tx + cy * ty;
        let across = cx * nx + cy * ny;
        min_along = min_along.min(along);
        max_along = max_along.max(along);
        min_across = min_across.min(across);
        max_across = max_across.max(across);
    }
    let padding = if is_wall { 0.0 } else { 1.0 };
    let min_along = min_along - padding;
    let max_along = max_along + padding;
    let plane = (min_across + max_across) * 0.5;
    if !min_along.is_finite() || !max_along.is_finite() || !plane.is_finite() {
        return None;
    }
    Some(CastleDoorPlane {
        pos_x,
        pos_y,
        pos_z,
        tx,
        ty,
        nx,
        ny,
        min_z,
        max_z,
        min_along,
        max_along,
        plane,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct DynamicBarriers<'a> {
    pub garden_closed: bool,
    pub siege_masks: &'a [i32],
    pub clan_hall_closed_mask: u64,
}

#[inline]
fn box_overlaps(b: &[f64; 6], x: f64, y: f64, z: f64, tx: f64, ty: f64, tz: f64) -> bool {
    x.max(tx) >= b[0]
        && x.min(tx) <= b[3]
        && y.max(ty) >= b[1]
        && y.min(ty) <= b[4]
        && z.max(tz) >= b[2]
        && z.min(tz) <= b[5]
}

/// Number of 8x8-cell blocks in one standard L2J region (`256 * 256`).
pub const L2J_REGION_BLOCKS: usize = 65536;

/// Builds the 65536-entry block byte-offset index for a raw `.l2j` region buffer.
pub fn build_l2j_offset_index(bytes: &[u8]) -> Vec<i32> {
    let mut index = vec![0i32; L2J_REGION_BLOCKS];
    let mut offset = 0usize;
    let mut block = 0usize;
    while offset < bytes.len() && block < L2J_REGION_BLOCKS {
        index[block] = i32::try_from(offset).unwrap_or(i32::MAX);
        let kind = bytes[offset];
        offset += 1;
        match kind {
            0 => offset += 2,
            1 => offset += 128,
            2 => {
                for _ in 0..64 {
                    let Some(&layers) = bytes.get(offset) else {
                        break;
                    };
                    offset += 1 + usize::from(layers) * 2;
                }
            }
            _ => {
                // Unknown block type: stop scanning after recording its offset.
                break;
            }
        }
        block += 1;
    }
    index
}

/// Immutable L2J region payload shareable across worker threads via `Arc<RegionData>`.
#[derive(Debug)]
pub struct RegionData {
    missing: bool,
    index: Vec<i32>,
    bytes: Vec<u8>,
}

impl RegionData {
    pub fn new(index: Vec<i32>, bytes: Vec<u8>) -> Result<Self, &'static str> {
        if index.len() != L2J_REGION_BLOCKS {
            return Err("region index must have 65536 entries");
        }
        if bytes.len() > MAX_REGION_BYTES {
            return Err("region bytes exceed limit");
        }
        Ok(Self {
            missing: false,
            index,
            bytes,
        })
    }

    /// Parses a raw `.l2j` region byte buffer into an indexed [`RegionData`].
    pub fn from_l2j_bytes(bytes: Vec<u8>) -> Result<Self, &'static str> {
        if bytes.len() > MAX_REGION_BYTES {
            return Err("region bytes exceed limit");
        }
        let index = build_l2j_offset_index(&bytes);
        Self::new(index, bytes)
    }

    pub fn missing_region() -> Self {
        Self {
            missing: true,
            index: Vec::new(),
            bytes: Vec::new(),
        }
    }

    #[inline]
    pub fn is_missing(&self) -> bool {
        self.missing
    }

    #[inline]
    pub fn index(&self) -> &[i32] {
        &self.index
    }

    #[inline]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Clone, Copy, Debug)]
struct AStarNode {
    cx: i32,
    cy: i32,
    cz: f64,
    g: i32,
    parent: u32, // u32::MAX = root
}

#[derive(Clone, Copy, Debug)]
struct HeapEntry {
    f: f64,
    h: f64,
    order: u32,
    node_idx: u32,
}

impl PartialEq for HeapEntry {
    fn eq(&self, other: &Self) -> bool {
        self.f.total_cmp(&other.f) == Ordering::Equal
            && self.h.total_cmp(&other.h) == Ordering::Equal
            && self.order == other.order
    }
}

impl Eq for HeapEntry {}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapEntry {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.f
            .total_cmp(&other.f)
            .then_with(|| self.h.total_cmp(&other.h))
            .then_with(|| self.order.cmp(&other.order))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FindPathOptions {
    pub max_nodes: u32,
    pub goal_radius: f64,
    pub goal_z_tolerance: f64,
    pub heuristic_weight: f64,
    pub preserve_turns: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WalkStraightOutcome {
    Result {
        reached: bool,
        stop_cx: i32,
        stop_cy: i32,
        stop_cz: f64,
    },
    NeedRegion(i32, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LosOutcome {
    Result(bool),
    NeedRegion(i32, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FindPathOutcome {
    Found {
        points: Vec<(f64, f64, f64)>,
        nodes_expanded: u32,
    },
    NotFound {
        exhausted: bool,
        target_found: bool,
        nodes_expanded: u32,
    },
    NeedRegion(i32, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum NearbyPostsOutcome {
    Found(Vec<(f64, f64, f64)>),
    NeedRegion(i32, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum StepFindPathOutcome {
    Yielded,
    SessionInvalidated,
    Found {
        points: Vec<(f64, f64, f64)>,
        nodes_expanded: u32,
    },
    NotFound {
        exhausted: bool,
        target_found: bool,
        nodes_expanded: u32,
    },
    NeedRegion(i32, i32),
}

#[derive(Clone, Debug)]
struct AstarSession {
    start_x: f64,
    start_y: f64,
    start_z: f64,
    end_x: f64,
    end_y: f64,
    end_z: f64,
    end_cx: i32,
    end_cy: i32,
    end_cell_z: f64,
    has_layer_data: bool,
    preserve_turns: bool,
    goal_radius: f64,
    goal_z_tolerance: f64,
    heuristic_weight: f64,
    max_nodes: u32,
    use_exact_arrival: bool,
    insert_order: u32,
    nodes_expanded: u32,
    target_idx: Option<u32>,
}

/// Data-owning geodata & barrier world with reusable A* scratch buffers.
pub struct GeodataWorld {
    region_slots: Vec<Arc<RegionData>>,
    region_map: FxHashMap<u64, usize>,
    obstacles_by_region: FxHashMap<u64, Vec<ObstacleShape>>,
    siege_castles: Vec<CastleBarriers>,
    clan_hall_barriers: Vec<CastleBarriers>,
    goe_has_bounds: bool,
    goe_bounds: [f64; 6],
    goe_doors: Vec<[f64; 6]>,
    // Reusable A* scratch arena (avoids per-call allocations).
    nodes: Vec<AStarNode>,
    best_costs: FxHashMap<(i32, i32, u64), i32>,
    open: BinaryHeap<Reverse<HeapEntry>>,
    active_search: Option<AstarSession>,
}

impl Default for GeodataWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl GeodataWorld {
    pub fn new() -> Self {
        Self {
            region_slots: Vec::new(),
            region_map: FxHashMap::default(),
            obstacles_by_region: FxHashMap::default(),
            siege_castles: Vec::new(),
            clan_hall_barriers: Vec::new(),
            goe_has_bounds: false,
            goe_bounds: [0.0; 6],
            goe_doors: Vec::new(),
            nodes: Vec::with_capacity(4096),
            best_costs: FxHashMap::default(),
            open: BinaryHeap::with_capacity(4096),
            active_search: None,
        }
    }

    fn shrink_search_buffers(&mut self) {
        const HIGH_WATER: usize = 131_072;
        const BASELINE: usize = 16_384;
        self.nodes.clear();
        self.best_costs.clear();
        self.open.clear();
        if self.nodes.capacity() > HIGH_WATER {
            self.nodes.shrink_to(BASELINE);
        }
        if self.best_costs.capacity() > HIGH_WATER {
            self.best_costs.shrink_to(BASELINE);
        }
        if self.open.capacity() > HIGH_WATER {
            self.open.shrink_to(BASELINE);
        }
    }

    pub fn cancel_find_path(&mut self) {
        self.active_search = None;
        self.shrink_search_buffers();
    }

    pub fn clear_regions(&mut self) {
        self.active_search = None;
        self.shrink_search_buffers();
        self.region_slots.clear();
        self.region_map.clear();
    }

    pub fn register_shared_region(
        &mut self,
        rx: i32,
        ry: i32,
        region: Arc<RegionData>,
    ) -> Result<(), &'static str> {
        let key = pack_region_key(rx, ry);
        if let Some(&slot) = self.region_map.get(&key) {
            self.region_slots[slot] = region;
            return Ok(());
        }
        if self.region_slots.len() >= MAX_REGIONS {
            return Err("too many regions");
        }
        let slot = self.region_slots.len();
        self.region_slots.push(region);
        self.region_map.insert(key, slot);
        Ok(())
    }

    pub fn register_region(
        &mut self,
        rx: i32,
        ry: i32,
        index: Vec<i32>,
        bytes: Vec<u8>,
    ) -> Result<(), &'static str> {
        let region = Arc::new(RegionData::new(index, bytes)?);
        self.register_shared_region(rx, ry, region)
    }

    pub fn register_missing_region(&mut self, rx: i32, ry: i32) -> Result<(), &'static str> {
        let region = Arc::new(RegionData::missing_region());
        self.register_shared_region(rx, ry, region)
    }

    pub fn has_region_entry(&self, rx: i32, ry: i32) -> bool {
        self.region_map.contains_key(&pack_region_key(rx, ry))
    }

    /// Returns `true` iff the geodata region covering world `(x, y)` is
    /// registered and is not a missing-region sentinel.
    pub fn has_loaded_region(&self, x: i32, y: i32) -> bool {
        let rx = region_x_of(x);
        let ry = region_y_of(y);
        let key = pack_region_key(rx, ry);
        self.region_map
            .get(&key)
            .is_some_and(|&slot| !self.region_slots[slot].missing)
    }

    /// Returns the nearest geodata floor Z at world `(x, y, z)`, or `None` when
    /// the region is unloaded, marked missing, or the cell has no layers.
    pub fn floor_z(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        let rx = region_x_of(x);
        let ry = region_y_of(y);
        let mut memo = (u64::MAX, usize::MAX);
        let r_idx = self.resolve_region(rx, ry, &mut memo).ok()?;
        let region = &self.region_slots[r_idx];
        if region.missing {
            return None;
        }
        let local_x = x - ((rx - REGION_OFFSET_X) << 15);
        let local_y = y - ((ry - REGION_OFFSET_Y) << 15);
        let mut slot = CellSlot::new();
        Self::decode_cell_from_region(region, local_x, local_y, &mut slot);
        slot.nearest_layer(f64::from(z)).map(|l| slot.z[l])
    }

    /// Returns `true` when world `(x, y)` lies inside any virtual obstacle
    /// registered for its region without forcing any disk load.
    #[inline]
    pub fn is_in_virtual_obstacle(&self, x: i32, y: i32) -> bool {
        let key = pack_region_key(region_x_of(x), region_y_of(y));
        self.check_virtual_obstacles(f64::from(x), f64::from(y), key)
    }

    /// Checks whether world `(x, y, z)` is a valid walkable stand point:
    /// - Returns `Some(false)` immediately if `(x, y)` lies inside any virtual
    ///   obstacle registered for its region.
    /// - Returns `None` if the region is unloaded or marked missing (no geodata).
    /// - If the cell has 0 decoded layers (explicit empty / unindexed / truncated
    ///   block), returns `Some(true)` matching `get_cell_data_f64` (`nswe = 15`).
    /// - Otherwise verifies `|floor_z - z| <= max_z_diff` (overflow-safe
    ///   `abs_diff`) and `nswe != 0`.
    pub fn stand_point_walkable(&self, x: i32, y: i32, z: i32, max_z_diff: u32) -> Option<bool> {
        let rx = region_x_of(x);
        let ry = region_y_of(y);
        let key = pack_region_key(rx, ry);
        if self.check_virtual_obstacles(f64::from(x), f64::from(y), key) {
            return Some(false);
        }
        let mut memo = (u64::MAX, usize::MAX);
        let r_idx = self.resolve_region(rx, ry, &mut memo).ok()?;
        let region = &self.region_slots[r_idx];
        if region.missing {
            return None;
        }
        let local_x = x - ((rx - REGION_OFFSET_X) << 15);
        let local_y = y - ((ry - REGION_OFFSET_Y) << 15);
        let mut slot = CellSlot::new();
        Self::decode_cell_from_region(region, local_x, local_y, &mut slot);
        let Some(layer) = slot.nearest_layer(f64::from(z)) else {
            return Some(true);
        };
        if slot.z[layer].abs_diff(z) > max_z_diff {
            return Some(false);
        }
        Some(slot.nswe[layer] != 0)
    }

    pub fn clear_obstacles(&mut self) {
        self.active_search = None;
        self.obstacles_by_region.clear();
    }

    pub fn set_region_obstacles(
        &mut self,
        rx: i32,
        ry: i32,
        shapes: Vec<ObstacleShape>,
    ) -> Result<(), &'static str> {
        if shapes.len() > MAX_OBSTACLES_PER_REGION {
            return Err("too many obstacles in region");
        }
        for s in &shapes {
            if let ObstacleShape::Polygon { points, .. } = s {
                if points.len() > MAX_POLYGON_POINTS {
                    return Err("polygon has too many vertices");
                }
            }
        }
        let key = pack_region_key(rx, ry);
        if shapes.is_empty() {
            self.obstacles_by_region.remove(&key);
        } else {
            self.obstacles_by_region.insert(key, shapes);
        }
        Ok(())
    }

    pub fn set_siege_castles(&mut self, castles: Vec<CastleBarriers>) -> Result<(), &'static str> {
        if castles.len() > MAX_CASTLES {
            return Err("too many castles");
        }
        for c in &castles {
            if c.doors.len() > MAX_DOORS_PER_CASTLE {
                return Err("too many doors in castle");
            }
        }
        self.siege_castles = castles;
        Ok(())
    }

    pub fn set_clan_hall_barriers(&mut self, halls: Vec<CastleBarriers>) -> Result<(), &'static str> {
        if halls.len() > 64 {
            return Err("too many clan hall barrier groups");
        }
        for h in &halls {
            if h.doors.len() > MAX_DOORS_PER_CASTLE {
                return Err("too many doors in clan hall");
            }
        }
        self.clan_hall_barriers = halls;
        Ok(())
    }

    pub fn set_garden_of_eva_doors(&mut self, doors: Vec<[f64; 6]>) -> Result<(), &'static str> {
        if doors.len() > MAX_GOE_DOORS {
            return Err("too many Garden of Eva doors");
        }
        if doors.is_empty() {
            self.goe_has_bounds = false;
            self.goe_doors.clear();
            return Ok(());
        }
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for d in &doors {
            bounds[0] = bounds[0].min(d[0]);
            bounds[1] = bounds[1].min(d[1]);
            bounds[2] = bounds[2].min(d[2]);
            bounds[3] = bounds[3].max(d[3]);
            bounds[4] = bounds[4].max(d[4]);
            bounds[5] = bounds[5].max(d[5]);
        }
        self.goe_has_bounds = true;
        self.goe_bounds = bounds;
        self.goe_doors = doors;
        Ok(())
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn door_group_blocks(
        group: &CastleBarriers,
        mask: i32,
        x: f64,
        y: f64,
        z: f64,
        tx: f64,
        ty: f64,
        tz: f64,
        dx: f64,
        dy: f64,
        dz: f64,
        allow_door_target: bool,
    ) -> bool {
        if mask == 0 || !box_overlaps(&group.bounds, x, y, z, tx, ty, tz) {
            return false;
        }
        for (bit, door) in group.doors.iter().enumerate() {
            if (mask & (1i32 << bit)) == 0 {
                continue;
            }
            if allow_door_target
                && ((tx == door.pos_x && ty == door.pos_y && tz == door.pos_z)
                    || (x == door.pos_x && y == door.pos_y && z == door.pos_z))
            {
                continue;
            }
            let delta = dx * door.nx + dy * door.ny;
            if delta == 0.0 {
                continue;
            }
            let ratio = (door.plane - (x * door.nx + y * door.ny)) / delta;
            if !(0.0..=1.0).contains(&ratio) {
                continue;
            }
            let height = z + ratio * dz;
            let along = (x + ratio * dx) * door.tx + (y + ratio * dy) * door.ty;
            if height >= door.min_z
                && height <= door.max_z
                && along >= door.min_along
                && along <= door.max_along
            {
                return true;
            }
        }
        false
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn siege_blocks(
        &self,
        masks: &[i32],
        x: f64,
        y: f64,
        z: f64,
        tx: f64,
        ty: f64,
        tz: f64,
        allow_door_target: bool,
    ) -> bool {
        let dx = tx - x;
        let dy = ty - y;
        let dz = tz - z;
        let n = self.siege_castles.len().min(masks.len());
        for idx in 0..n {
            if Self::door_group_blocks(
                &self.siege_castles[idx],
                masks[idx],
                x,
                y,
                z,
                tx,
                ty,
                tz,
                dx,
                dy,
                dz,
                allow_door_target,
            ) {
                return true;
            }
        }
        false
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn clan_hall_blocks(
        &self,
        closed_mask: u64,
        x: f64,
        y: f64,
        z: f64,
        tx: f64,
        ty: f64,
        tz: f64,
    ) -> bool {
        if closed_mask == 0 || self.clan_hall_barriers.is_empty() {
            return false;
        }
        let dx = tx - x;
        let dy = ty - y;
        let dz = tz - z;
        let mut bits = closed_mask;
        while bits != 0 {
            let idx = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if let Some(group) = self.clan_hall_barriers.get(idx)
                && Self::door_group_blocks(group, !0i32, x, y, z, tx, ty, tz, dx, dy, dz, false)
            {
                return true;
            }
        }
        false
    }

    #[inline]
    fn garden_blocks(
        &self,
        garden_closed: bool,
        x: f64,
        y: f64,
        z: f64,
        tx: f64,
        ty: f64,
        tz: f64,
    ) -> bool {
        if !garden_closed || !self.goe_has_bounds || !box_overlaps(&self.goe_bounds, x, y, z, tx, ty, tz)
        {
            return false;
        }
        let dx = tx - x;
        let dy = ty - y;
        let dz = tz - z;
        for b in &self.goe_doors {
            if !box_overlaps(b, x, y, z, tx, ty, tz) {
                continue;
            }
            let a = b[4] - b[1]; // maxY - minY
            let bb = b[0] - b[3]; // minX - maxX
            let denom = a * dx + bb * dy;
            if denom == 0.0 {
                continue;
            }
            let ratio = -(a * (x - b[0]) + bb * (y - b[1])) / denom;
            if ratio <= 0.0 || ratio > 1.0 {
                continue;
            }
            let px = x + dx * ratio;
            let py = y + dy * ratio;
            let pz = z + dz * ratio;
            if px >= b[0]
                && px <= b[3]
                && py >= b[1]
                && py <= b[4]
                && pz >= b[2]
                && pz <= b[5]
            {
                return true;
            }
        }
        false
    }

    #[inline]
    fn check_virtual_obstacles(&self, x: f64, y: f64, region_key: u64) -> bool {
        if let Some(shapes) = self.obstacles_by_region.get(&region_key) {
            check_obstacles_slice(shapes, x, y)
        } else {
            false
        }
    }

    #[inline]
    fn decode_cell_from_region(
        region: &RegionData,
        local_x: i32,
        local_y: i32,
        slot: &mut CellSlot,
    ) {
        slot.n = 0;
        if region.missing || region.index.len() != 65536 {
            return;
        }
        let block_id = block_index_in_region(local_x as u32, local_y as u32) as usize;
        let raw_off = region.index[block_id];
        if raw_off < 0 {
            return;
        }
        let block_offset = raw_off as usize;
        let buf = &region.bytes;
        if block_offset >= buf.len() {
            return;
        }
        let btype = buf[block_offset];
        if btype == 0 {
            if block_offset + 3 > buf.len() {
                return;
            }
            slot.n = 1;
            slot.z[0] = i16::from_le_bytes([buf[block_offset + 1], buf[block_offset + 2]]) as i32;
            slot.nswe[0] = 15;
            return;
        }
        let cell_id = cell_in_block(local_x as u32, local_y as u32) as usize;
        if btype == 1 {
            let pos = block_offset + 1 + cell_id * 2;
            if pos + 2 > buf.len() {
                return;
            }
            let raw = u16::from_le_bytes([buf[pos], buf[pos + 1]]);
            slot.n = 1;
            slot.z[0] = decode_cell_z(raw);
            slot.nswe[0] = decode_cell_nswe(raw);
            return;
        }
        if btype != 2 {
            return;
        }
        let mut offset = block_offset + 1;
        for _ in 0..cell_id {
            if offset >= buf.len() {
                return;
            }
            let cnt = buf[offset] as usize;
            offset += 1 + cnt * 2;
        }
        if offset >= buf.len() {
            return;
        }
        let layers = buf[offset] as usize;
        offset += 1;
        if offset + layers * 2 > buf.len() {
            return;
        }
        for l in 0..layers {
            let pos = offset + l * 2;
            let raw = u16::from_le_bytes([buf[pos], buf[pos + 1]]);
            slot.z[l] = decode_cell_z(raw);
            slot.nswe[l] = decode_cell_nswe(raw);
        }
        slot.n = layers;
    }

    /// Look up region slot with 1-entry caller memo; returns `Err((rx, ry))` if region has not yet been registered.
    #[inline]
    fn resolve_region(&self, rx: i32, ry: i32, memo: &mut (u64, usize)) -> Result<usize, (i32, i32)> {
        let key = pack_region_key(rx, ry);
        if memo.0 == key && memo.1 != usize::MAX {
            return Ok(memo.1);
        }
        match self.region_map.get(&key) {
            Some(&slot) => {
                *memo = (key, slot);
                Ok(slot)
            }
            None => Err((rx, ry)),
        }
    }

    /// Pure in-memory `hasGeo` mirror: never triggers a disk load if a prior
    /// virtual-obstacle early return skipped `resolve_region`.
    #[inline]
    fn has_geo_with_hint(&self, x: i32, y: i32, unloaded_hint: bool) -> bool {
        let rx = region_x_of(x);
        let ry = region_y_of(y);
        let key = pack_region_key(rx, ry);
        match self.region_map.get(&key) {
            Some(&slot) => !self.region_slots[slot].missing,
            None => unloaded_hint,
        }
    }

    /// Exact mirror of `GeodataEngine.getCellData`, preserving fractional `f64` Z
    /// when a region is missing, empty, or covered by a virtual obstacle.
    #[inline]
    fn get_cell_data_f64(
        &self,
        x: i32,
        y: i32,
        z: f64,
        memo: &mut (u64, usize),
        slot_buf: &mut CellSlot,
    ) -> Result<(f64, u8), (i32, i32)> {
        let rx = region_x_of(x);
        let ry = region_y_of(y);
        let rkey = pack_region_key(rx, ry);
        if self.check_virtual_obstacles(x as f64, y as f64, rkey) {
            return Ok((z, fallback_cell(0, true).1));
        }
        let r_idx = self.resolve_region(rx, ry, memo)?;
        let region = &self.region_slots[r_idx];
        if region.missing {
            return Ok((z, fallback_cell(0, false).1));
        }
        let local_x = x - ((rx - REGION_OFFSET_X) << 15);
        let local_y = y - ((ry - REGION_OFFSET_Y) << 15);
        Self::decode_cell_from_region(region, local_x, local_y, slot_buf);
        match slot_buf.nearest_layer(z) {
            Some(l) => Ok((slot_buf.z[l] as f64, slot_buf.nswe[l])),
            None => Ok((z, fallback_cell(0, false).1)),
        }
    }

    #[inline]
    fn read_cell_full(
        &self,
        cell_x: i32,
        cell_y: i32,
        slot: &mut CellSlot,
        memo: &mut (u64, usize),
    ) -> Result<(), (i32, i32)> {
        let x = (cell_x << 4) + 8;
        let y = (cell_y << 4) + 8;
        let rx = region_x_of(x);
        let ry = region_y_of(y);
        let rkey = pack_region_key(rx, ry);
        let r_idx = self.resolve_region(rx, ry, memo)?;
        slot.closed = self.check_virtual_obstacles(x as f64, y as f64, rkey);
        slot.n = 0;
        let region = &self.region_slots[r_idx];
        if region.missing {
            return Ok(());
        }
        let local_x = x - ((rx - REGION_OFFSET_X) << 15);
        let local_y = y - ((ry - REGION_OFFSET_Y) << 15);
        Self::decode_cell_from_region(region, local_x, local_y, slot);
        Ok(())
    }

    #[inline]
    fn step_allowed_f64(from_nswe: u8, exit: u8, to_nswe: u8, from_z: f64, to_z: f64) -> bool {
        if from_z.fract() == 0.0
            && to_z.fract() == 0.0
            && from_z >= (i32::MIN as f64)
            && from_z <= (i32::MAX as f64)
            && to_z >= (i32::MIN as f64)
            && to_z <= (i32::MAX as f64)
        {
            cell_step_allowed(from_nswe, exit, to_nswe, from_z as i32, to_z as i32)
        } else {
            (from_nswe & exit) != 0 && to_nswe != 0 && (to_z - from_z) <= (MAX_LAYER_STEP as f64)
        }
    }

    #[inline]
    fn step_to_f64(
        &self,
        from_z: f64,
        from_nswe: u8,
        cell_x: i32,
        cell_y: i32,
        exit: u8,
        memo: &mut (u64, usize),
        slot_buf: &mut CellSlot,
    ) -> Result<Option<(f64, u8)>, (i32, i32)> {
        if (from_nswe & exit) == 0 {
            return Ok(None);
        }
        let (to_z, to_nswe) =
            self.get_cell_data_f64((cell_x << 4) + 8, (cell_y << 4) + 8, from_z, memo, slot_buf)?;
        if Self::step_allowed_f64(from_nswe, exit, to_nswe, from_z, to_z) {
            Ok(Some((to_z, to_nswe)))
        } else {
            Ok(None)
        }
    }

    /// Exact mirror of `GeodataEngine.walkStraight`.
    pub fn walk_straight(
        &self,
        from_x: f64,
        from_y: f64,
        from_z: f64,
        to_x: f64,
        to_y: f64,
        to_z: f64,
        barriers: DynamicBarriers<'_>,
    ) -> WalkStraightOutcome {
        let mut slot_buf = CellSlot::new();
        self.walk_straight_with(
            from_x,
            from_y,
            from_z,
            to_x,
            to_y,
            to_z,
            barriers,
            false,
            false,
            &mut slot_buf,
        )
    }

    /// Zero-stack-zeroing `walk_straight` using caller-owned reusable `CellSlot`.
    #[allow(clippy::too_many_arguments)]
    pub fn walk_straight_with(
        &self,
        from_x: f64,
        from_y: f64,
        from_z: f64,
        to_x: f64,
        to_y: f64,
        to_z: f64,
        barriers: DynamicBarriers<'_>,
        has_geo_from_hint: bool,
        has_geo_to_hint: bool,
        slot_buf: &mut CellSlot,
    ) -> WalkStraightOutcome {
        let mut memo = (u64::MAX, usize::MAX);
        let fx_i = js_to_i32(from_x);
        let fy_i = js_to_i32(from_y);
        let tx_i = js_to_i32(to_x);
        let ty_i = js_to_i32(to_y);

        if self.garden_blocks(barriers.garden_closed, from_x, from_y, from_z, to_x, to_y, to_z)
            || self.siege_blocks(
                barriers.siege_masks,
                from_x,
                from_y,
                from_z,
                to_x,
                to_y,
                to_z,
                false,
            )
            || self.clan_hall_blocks(
                barriers.clan_hall_closed_mask,
                from_x,
                from_y,
                from_z,
                to_x,
                to_y,
                to_z,
            )
        {
            let scx = fx_i >> 4;
            let scy = fy_i >> 4;
            let scz = match self.get_cell_data_f64(
                (scx << 4) + 8,
                (scy << 4) + 8,
                from_z,
                &mut memo,
                slot_buf,
            ) {
                Ok((z, _)) => z,
                Err((rx, ry)) => return WalkStraightOutcome::NeedRegion(rx, ry),
            };
            return WalkStraightOutcome::Result {
                reached: false,
                stop_cx: scx,
                stop_cy: scy,
                stop_cz: scz,
            };
        }

        let mut cx = fx_i >> 4;
        let mut cy = fy_i >> 4;
        let target_cx = tx_i >> 4;
        let target_cy = ty_i >> 4;

        let start_cell = match self.get_cell_data_f64(
            (cx << 4) + 8,
            (cy << 4) + 8,
            from_z,
            &mut memo,
            slot_buf,
        ) {
            Ok(v) => v,
            Err((rx, ry)) => return WalkStraightOutcome::NeedRegion(rx, ry),
        };
        let target_cell = match self.get_cell_data_f64(
            (target_cx << 4) + 8,
            (target_cy << 4) + 8,
            to_z,
            &mut memo,
            slot_buf,
        ) {
            Ok(v) => v,
            Err((rx, ry)) => return WalkStraightOutcome::NeedRegion(rx, ry),
        };
        let has_geo_from = self.has_geo_with_hint(fx_i, fy_i, has_geo_from_hint);
        let has_geo_to = self.has_geo_with_hint(tx_i, ty_i, has_geo_to_hint);
        let has_layer_data = has_geo_from && has_geo_to;

        let (mut cz, mut c_nswe) = start_cell;

        if cx == target_cx && cy == target_cy {
            return WalkStraightOutcome::Result {
                reached: !has_layer_data || start_cell.0 == target_cell.0,
                stop_cx: cx,
                stop_cy: cy,
                stop_cz: cz,
            };
        }

        let dx = target_cx - cx;
        let dy = target_cy - cy;
        let steps = dx.abs().max(dy.abs());
        let x_inc = (dx as f64) / (steps as f64);
        let y_inc = (dy as f64) / (steps as f64);

        let mut float_cx = cx as f64;
        let mut float_cy = cy as f64;
        let mut blocked = false;

        for _ in 0..steps {
            let next_cx = js_round_i32(float_cx + x_inc);
            let next_cy = js_round_i32(float_cy + y_inc);
            let x_exit = if next_cx > cx { EAST } else { WEST };
            let y_exit = if next_cy > cy { SOUTH } else { NORTH };

            let next = if next_cx != cx && next_cy != cy {
                let side = match self.step_to_f64(
                    cz,
                    c_nswe,
                    next_cx,
                    cy,
                    x_exit,
                    &mut memo,
                    slot_buf,
                ) {
                    Ok(v) => v,
                    Err((rx, ry)) => return WalkStraightOutcome::NeedRegion(rx, ry),
                };
                let via_x = match side {
                    Some((sz, sn)) => match self.step_to_f64(
                        sz,
                        sn,
                        next_cx,
                        next_cy,
                        y_exit,
                        &mut memo,
                        slot_buf,
                    ) {
                        Ok(v) => v,
                        Err((rx, ry)) => return WalkStraightOutcome::NeedRegion(rx, ry),
                    },
                    None => None,
                };
                if via_x.is_some() {
                    via_x
                } else {
                    let other = match self.step_to_f64(
                        cz,
                        c_nswe,
                        cx,
                        next_cy,
                        y_exit,
                        &mut memo,
                        slot_buf,
                    ) {
                        Ok(v) => v,
                        Err((rx, ry)) => return WalkStraightOutcome::NeedRegion(rx, ry),
                    };
                    match other {
                        Some((oz, on)) => match self.step_to_f64(
                            oz,
                            on,
                            next_cx,
                            next_cy,
                            x_exit,
                            &mut memo,
                            slot_buf,
                        ) {
                            Ok(v) => v,
                            Err((rx, ry)) => return WalkStraightOutcome::NeedRegion(rx, ry),
                        },
                        None => None,
                    }
                }
            } else {
                let exit = if next_cx != cx { x_exit } else { y_exit };
                match self.step_to_f64(cz, c_nswe, next_cx, next_cy, exit, &mut memo, slot_buf)
                {
                    Ok(v) => v,
                    Err((rx, ry)) => return WalkStraightOutcome::NeedRegion(rx, ry),
                }
            };

            let Some((nz, nn)) = next else {
                blocked = true;
                break;
            };
            cz = nz;
            c_nswe = nn;
            cx = next_cx;
            cy = next_cy;
            float_cx += x_inc;
            float_cy += y_inc;
        }

        let reached = !blocked && (!has_layer_data || (cz - target_cell.0).abs() <= (MAX_LAYER_STEP as f64));
        WalkStraightOutcome::Result {
            reached,
            stop_cx: cx,
            stop_cy: cy,
            stop_cz: cz,
        }
    }

    /// Exact mirror of `GeodataEngine.hasLineOfSight`.
    pub fn has_line_of_sight(
        &self,
        from_x: f64,
        from_y: f64,
        from_z: f64,
        to_x: f64,
        to_y: f64,
        to_z: f64,
        barriers: DynamicBarriers<'_>,
    ) -> LosOutcome {
        let mut slots = [
            CellSlot::new(),
            CellSlot::new(),
            CellSlot::new(),
            CellSlot::new(),
        ];
        self.has_line_of_sight_with(from_x, from_y, from_z, to_x, to_y, to_z, barriers, &mut slots)
    }

    /// Zero-stack-zeroing `has_line_of_sight` using 4 caller-owned reusable `CellSlot`s.
    #[allow(clippy::too_many_arguments)]
    pub fn has_line_of_sight_with(
        &self,
        from_x: f64,
        from_y: f64,
        from_z: f64,
        to_x: f64,
        to_y: f64,
        to_z: f64,
        barriers: DynamicBarriers<'_>,
        slots: &mut [CellSlot; 4],
    ) -> LosOutcome {
        if self.siege_blocks(
            barriers.siege_masks,
            from_x,
            from_y,
            from_z,
            to_x,
            to_y,
            to_z,
            true,
        ) || self.clan_hall_blocks(
            barriers.clan_hall_closed_mask,
            from_x,
            from_y,
            from_z,
            to_x,
            to_y,
            to_z,
        ) {
            return LosOutcome::Result(false);
        }
        let mut memo = (u64::MAX, usize::MAX);
        let mut x = from_x;
        let mut y = from_y;
        let mut tx = to_x;
        let mut ty = to_y;
        let mut gx = js_to_i32(x) >> 4;
        let mut gy = js_to_i32(y) >> 4;
        let mut tgx = js_to_i32(tx) >> 4;
        let mut tgy = js_to_i32(ty) >> 4;

        if let Err((rx, ry)) = self.read_cell_full(gx, gy, &mut slots[0], &mut memo) {
            return LosOutcome::NeedRegion(rx, ry);
        }
        if let Err((rx, ry)) = self.read_cell_full(tgx, tgy, &mut slots[1], &mut memo) {
            return LosOutcome::NeedRegion(rx, ry);
        }
        if slots[0].closed || slots[1].closed {
            return LosOutcome::Result(false);
        }

        let mut z = slots[0].nearest_z(from_z);
        let mut tz = slots[1].nearest_z(to_z);
        let swapped = tz > z || (tz == z && (tgx < gx || (tgx == gx && tgy < gy)));
        if swapped {
            std::mem::swap(&mut gx, &mut tgx);
            std::mem::swap(&mut gy, &mut tgy);
            std::mem::swap(&mut z, &mut tz);
            std::mem::swap(&mut x, &mut tx);
            std::mem::swap(&mut y, &mut ty);
        }
        let (mut prev_idx, mut cur_idx) = if swapped { (1usize, 0usize) } else { (0usize, 1usize) };

        if self.garden_blocks(barriers.garden_closed, x, y, z, tx, ty, tz) {
            return LosOutcome::Result(false);
        }
        if gx == tgx && gy == tgy {
            let clear = if z.fract() == 0.0
                && tz.fract() == 0.0
                && z >= (i32::MIN as f64)
                && z <= (i32::MAX as f64)
                && tz >= (i32::MIN as f64)
                && tz <= (i32::MAX as f64)
            {
                los_same_cell_clear(slots[cur_idx].has_data(), z as i32, tz as i32)
            } else {
                !slots[cur_idx].has_data() || z == tz
            };
            return LosOutcome::Result(clear);
        }
        let dx = x - tx;
        let dy = y - ty;
        let dist_sq = (dx * dx) + (dy * dy);
        if dist_sq < 4096.0 && slots[prev_idx].has_data() && slots[cur_idx].has_data() {
            let clear = if z.fract() == 0.0
                && tz.fract() == 0.0
                && z >= (i32::MIN as f64)
                && z <= (i32::MAX as f64)
                && tz >= (i32::MIN as f64)
                && tz <= (i32::MAX as f64)
            {
                los_near_2d_clear(0.0, z as i32, tz as i32)
            } else {
                (z - tz).abs() <= (MAX_LAYER_STEP as f64)
            };
            return LosOutcome::Result(clear);
        }

        let cells_x = (tgx - gx).abs() as f64;
        let cells_y = (tgy - gy).abs() as f64;
        let height_z = (tz - z).abs();
        let step_x: i32 = if gx < tgx { 1 } else { -1 };
        let step_y: i32 = if gy < tgy { 1 } else { -1 };
        let step_z: f64 = if z < tz { 1.0 } else { -1.0 };
        let major: u8 = if cells_x >= cells_y && cells_x >= height_z {
            0
        } else if cells_y >= height_z {
            1
        } else {
            2
        };
        let major_len = if major == 0 {
            cells_x
        } else if major == 1 {
            cells_y
        } else {
            height_z
        };
        let mut error1 = (js_to_i32(major_len) >> 1) as f64;
        let mut error2 = error1;

        let mut sx = gx;
        let mut sy = gy;
        let mut sz = z;
        let mut px = gx;
        let mut py = gy;
        let mut prev_geo_z = z;
        let mut point: i32 = 0;

        // Safety cap against non-integer tz infinite loops when major == 2.
        let mut guard: u32 = 0;
        loop {
            guard += 1;
            if guard > 2_000_000 {
                return LosOutcome::Result(false);
            }
            if major == 0 {
                if sx == tgx {
                    break;
                }
                sx += step_x;
                error1 += cells_y;
                if error1 >= cells_x {
                    sy += step_y;
                    error1 -= cells_x;
                }
                error2 += height_z;
                if error2 >= cells_x {
                    sz += step_z;
                    error2 -= cells_x;
                }
            } else if major == 1 {
                if sy == tgy {
                    break;
                }
                sy += step_y;
                error1 += cells_x;
                if error1 >= cells_y {
                    sx += step_x;
                    error1 -= cells_y;
                }
                error2 += height_z;
                if error2 >= cells_y {
                    sz += step_z;
                    error2 -= cells_y;
                }
            } else {
                if sz == tz {
                    break;
                }
                sz += step_z;
                error1 += cells_x;
                if error1 >= height_z {
                    sx += step_x;
                    error1 -= height_z;
                }
                error2 += cells_y;
                if error2 >= height_z {
                    sy += step_y;
                    error2 -= height_z;
                }
            }

            if sx == px && sy == py {
                continue;
            }
            if let Err((rx, ry)) = self.read_cell_full(sx, sy, &mut slots[cur_idx], &mut memo) {
                return LosOutcome::NeedRegion(rx, ry);
            }
            let mut cur_geo_z = prev_geo_z;
            if slots[cur_idx].has_data() {
                if slots[cur_idx].closed {
                    return LosOutcome::Result(false);
                }
                let ew = if sx > px {
                    EAST
                } else if sx < px {
                    WEST
                } else {
                    0
                };
                let ns = if sy > py {
                    SOUTH
                } else if sy < py {
                    NORTH
                } else {
                    0
                };
                let ref_z = if point < SEE_OVER_NEAR_POINTS { z } else { sz };
                let clear = |val: f64| -> bool {
                    if val.fract() == 0.0
                        && ref_z.fract() == 0.0
                        && val >= (i32::MIN as f64)
                        && val <= (i32::MAX as f64)
                        && ref_z >= (i32::MIN as f64)
                        && ref_z <= (i32::MAX as f64)
                    {
                        see_over_clear(val as i32, ref_z as i32)
                    } else {
                        val <= ref_z + (MAX_LAYER_STEP as f64)
                    }
                };

                if ns != 0 && ew != 0 {
                    let ns_y = if ns == NORTH { py - 1 } else { py + 1 };
                    let ew_x = if ew == EAST { px + 1 } else { px - 1 };
                    if let Err((rx, ry)) = self.read_cell_full(px, ns_y, &mut slots[2], &mut memo) {
                        return LosOutcome::NeedRegion(rx, ry);
                    }
                    if let Err((rx, ry)) = self.read_cell_full(ew_x, py, &mut slots[3], &mut memo) {
                        return LosOutcome::NeedRegion(rx, ry);
                    }
                    let open = slots[2].opens_toward(prev_geo_z, ew)
                        && slots[3].opens_toward(prev_geo_z, ns)
                        && slots[prev_idx].opens_toward(prev_geo_z, ns | ew);
                    cur_geo_z = if open {
                        slots[cur_idx].nearest_z(prev_geo_z)
                    } else {
                        slots[cur_idx].next_higher_z(prev_geo_z)
                    };
                    if !clear(cur_geo_z) {
                        return LosOutcome::Result(false);
                    }
                    let ns_geo_z = if slots[prev_idx].opens_toward(prev_geo_z, ns) {
                        slots[2].nearest_z(prev_geo_z)
                    } else {
                        slots[2].next_higher_z(prev_geo_z)
                    };
                    let ew_geo_z = if slots[prev_idx].opens_toward(prev_geo_z, ew) {
                        slots[3].nearest_z(prev_geo_z)
                    } else {
                        slots[3].next_higher_z(prev_geo_z)
                    };
                    if !clear(ns_geo_z)
                        || !clear(ew_geo_z)
                        || ns_geo_z > slots[2].nearest_z(sz)
                        || ew_geo_z > slots[3].nearest_z(sz)
                    {
                        return LosOutcome::Result(false);
                    }
                } else {
                    cur_geo_z = if slots[prev_idx].opens_toward(prev_geo_z, ns | ew) {
                        slots[cur_idx].nearest_z(prev_geo_z)
                    } else {
                        slots[cur_idx].next_higher_z(prev_geo_z)
                    };
                    if !clear(cur_geo_z) {
                        return LosOutcome::Result(false);
                    }
                }
            }
            std::mem::swap(&mut prev_idx, &mut cur_idx);
            px = sx;
            py = sy;
            prev_geo_z = cur_geo_z;
            point += 1;
        }
        LosOutcome::Result(true)
    }

    #[inline]
    fn session_heuristic(s: &AstarSession, cx: i32, cy: i32, cz: f64) -> f64 {
        let h_steps = ((s.end_cx as i64 - cx as i64).abs() + (s.end_cy as i64 - cy as i64).abs()) as f64;
        let h_dist = if s.goal_radius > 0.0 {
            (h_steps * 16.0 - s.goal_radius * std::f64::consts::SQRT_2).max(0.0)
        } else {
            h_steps * 16.0
        };
        let v_dist = if s.has_layer_data {
            if cz.fract() == 0.0
                && s.end_cell_z.fract() == 0.0
                && cz >= (i32::MIN as f64)
                && cz <= (i32::MAX as f64)
                && s.end_cell_z >= (i32::MIN as f64)
                && s.end_cell_z <= (i32::MAX as f64)
            {
                vertical_heuristic_units(cz as i32, s.end_cell_z as i32) as f64
            } else {
                ((s.end_cell_z - cz).abs() / (MAX_LAYER_STEP as f64)).ceil() * 16.0
            }
        } else {
            0.0
        };
        h_dist.max(v_dist)
    }

    #[inline]
    fn session_at_goal_cell(s: &AstarSession, cx: i32, cy: i32, cz: f64) -> bool {
        cx == s.end_cx && cy == s.end_cy && (!s.has_layer_data || cz == s.end_cell_z)
    }

    #[inline]
    fn session_reached_goal(s: &AstarSession, cx: i32, cy: i32, cz: f64) -> bool {
        if s.goal_radius <= 0.0 {
            return Self::session_at_goal_cell(s, cx, cy, cz);
        }
        if s.use_exact_arrival && Self::session_at_goal_cell(s, cx, cy, cz) {
            return true;
        }
        let dx = (((cx << 4) + 8) as f64) - s.end_x;
        let dy = (((cy << 4) + 8) as f64) - s.end_y;
        let dz = if s.preserve_turns { cz - s.end_z } else { 0.0 };
        (dx * dx + dy * dy + dz * dz).sqrt() <= s.goal_radius
            && (!s.has_layer_data || (cz - s.end_cell_z).abs() <= s.goal_z_tolerance)
    }

    /// Initialize a resumable A* search session (powers both `find_path` and chunked `findPathSteps`).
    #[allow(clippy::too_many_arguments)]
    pub fn start_find_path(
        &mut self,
        start_x: f64,
        start_y: f64,
        start_z: f64,
        end_x: f64,
        end_y: f64,
        end_z: f64,
        opts: FindPathOptions,
        barriers: DynamicBarriers<'_>,
        has_geo_start_hint: bool,
        has_geo_end_hint: bool,
    ) -> StepFindPathOutcome {
        self.active_search = None;
        let mut memo = (u64::MAX, usize::MAX);
        let mut slot_buf = CellSlot::new();

        let sx_i = js_to_i32(start_x);
        let sy_i = js_to_i32(start_y);
        let ex_i = js_to_i32(end_x);
        let ey_i = js_to_i32(end_y);

        let start_cx = sx_i >> 4;
        let start_cy = sy_i >> 4;
        let end_cx = ex_i >> 4;
        let end_cy = ey_i >> 4;
        let end_center_x = (end_cx << 4) + 8;
        let end_center_y = (end_cy << 4) + 8;

        let (start_cell_z, _start_nswe) = match self.get_cell_data_f64(
            (start_cx << 4) + 8,
            (start_cy << 4) + 8,
            start_z,
            &mut memo,
            &mut slot_buf,
        ) {
            Ok(c) => c,
            Err((rx, ry)) => return StepFindPathOutcome::NeedRegion(rx, ry),
        };
        let (end_cell_z, _end_nswe) = match self.get_cell_data_f64(
            end_center_x,
            end_center_y,
            end_z,
            &mut memo,
            &mut slot_buf,
        ) {
            Ok(c) => c,
            Err((rx, ry)) => return StepFindPathOutcome::NeedRegion(rx, ry),
        };
        let has_geo_start = self.has_geo_with_hint(sx_i, sy_i, has_geo_start_hint);
        let has_geo_end = self.has_geo_with_hint(ex_i, ey_i, has_geo_end_hint);
        let has_layer_data = has_geo_start && has_geo_end;

        let preserve_turns = opts.preserve_turns;
        let goal_radius = if opts.goal_radius.is_finite() {
            opts.goal_radius.max(0.0)
        } else {
            0.0
        };
        let goal_z_tolerance = if goal_radius > 0.0 {
            let tol = if opts.goal_z_tolerance.is_finite() && opts.goal_z_tolerance != 0.0 {
                opts.goal_z_tolerance
            } else {
                MAX_LAYER_STEP as f64
            };
            tol.max(MAX_LAYER_STEP as f64)
        } else {
            0.0
        };
        let heuristic_weight = if opts.heuristic_weight.is_finite() && opts.heuristic_weight > 1.0 {
            opts.heuristic_weight
        } else {
            1.0
        };
        let max_nodes = opts.max_nodes.min(MAX_ASTAR_NODES_CAP);

        let use_exact_arrival = if preserve_turns
            && goal_radius > 0.0
            && (end_cell_z - end_z).abs() <= goal_radius
            && {
                let ddx = (end_center_x as f64) - end_x;
                let ddy = (end_center_y as f64) - end_y;
                let ddz = end_cell_z - end_z;
                (ddx * ddx + ddy * ddy + ddz * ddz).sqrt() > goal_radius
            } {
            match self.walk_straight_with(
                end_center_x as f64,
                end_center_y as f64,
                end_cell_z,
                end_x,
                end_y,
                end_cell_z,
                barriers,
                has_geo_end,
                has_geo_end,
                &mut slot_buf,
            ) {
                WalkStraightOutcome::Result { reached, .. } => reached,
                WalkStraightOutcome::NeedRegion(rx, ry) => {
                    return StepFindPathOutcome::NeedRegion(rx, ry);
                }
            }
        } else {
            false
        };

        let session = AstarSession {
            start_x,
            start_y,
            start_z,
            end_x,
            end_y,
            end_z,
            end_cx,
            end_cy,
            end_cell_z,
            has_layer_data,
            preserve_turns,
            goal_radius,
            goal_z_tolerance,
            heuristic_weight,
            max_nodes,
            use_exact_arrival,
            insert_order: 1,
            nodes_expanded: 0,
            target_idx: None,
        };

        let already_at_goal = if preserve_turns && goal_radius > 0.0 {
            let dx = start_x - end_x;
            let dy = start_y - end_y;
            let dz = start_z - end_z;
            (dx * dx + dy * dy + dz * dz).sqrt() <= goal_radius
                && (!has_layer_data || (start_cell_z - end_cell_z).abs() <= goal_z_tolerance)
        } else {
            Self::session_reached_goal(&session, start_cx, start_cy, start_cell_z)
        };

        if already_at_goal {
            if self.garden_blocks(
                barriers.garden_closed,
                start_x,
                start_y,
                start_z,
                end_x,
                end_y,
                end_z,
            ) || self.siege_blocks(
                barriers.siege_masks,
                start_x,
                start_y,
                start_z,
                end_x,
                end_y,
                end_z,
                false,
            ) || self.clan_hall_blocks(
                barriers.clan_hall_closed_mask,
                start_x,
                start_y,
                start_z,
                end_x,
                end_y,
                end_z,
            ) {
                return StepFindPathOutcome::NotFound {
                    exhausted: false,
                    target_found: false,
                    nodes_expanded: 0,
                };
            }
            if goal_radius > 0.0 {
                return StepFindPathOutcome::Found {
                    points: vec![(start_x, start_y, start_z)],
                    nodes_expanded: 0,
                };
            }
            return StepFindPathOutcome::Found {
                points: vec![(end_x, end_y, end_z)],
                nodes_expanded: 0,
            };
        }

        // Reuse arena buffers cleanly and release peak RSS after oversized searches.
        self.shrink_search_buffers();

        let start_h = Self::session_heuristic(&session, start_cx, start_cy, start_cell_z);
        let start_f = heuristic_weight * start_h;
        self.nodes.push(AStarNode {
            cx: start_cx,
            cy: start_cy,
            cz: start_cell_z,
            g: 0,
            parent: u32::MAX,
        });
        self.best_costs
            .insert((start_cx, start_cy, canon_f64_bits(start_cell_z)), 0);
        self.open.push(Reverse(HeapEntry {
            f: start_f,
            h: start_h,
            order: 0,
            node_idx: 0,
        }));
        self.active_search = Some(session);
        StepFindPathOutcome::Yielded
    }

    /// Advance the active A* session by up to `chunk_nodes` expanded nodes.
    /// Returns `Yielded` when the chunk budget is reached, `NeedRegion` losslessly
    /// (preserving all A* progress), `SessionInvalidated` if cleared across yields,
    /// or terminal `Found`/`NotFound`.
    pub fn step_find_path(
        &mut self,
        chunk_nodes: u32,
        barriers: DynamicBarriers<'_>,
    ) -> StepFindPathOutcome {
        let Some(mut session) = self.active_search.take() else {
            return StepFindPathOutcome::SessionInvalidated;
        };

        let mut memo = (u64::MAX, usize::MAX);
        let mut slot_buf = CellSlot::new();
        let budget = chunk_nodes.max(1);

        if session.target_idx.is_none() {
            let mut chunk_expanded: u32 = 0;
            while let Some(Reverse(entry)) = self.open.pop() {
                let cur = self.nodes[entry.node_idx as usize];
                if self
                    .best_costs
                    .get(&(cur.cx, cur.cy, canon_f64_bits(cur.cz)))
                    != Some(&cur.g)
                {
                    continue;
                }

                // Resolve current + candidate neighbor cells BEFORE mutating search state
                // so a `NeedRegion` boundary miss pauses and resumes losslessly.
                let next_expanded = session.nodes_expanded + 1;
                if next_expanded > session.max_nodes {
                    session.nodes_expanded = next_expanded;
                    break;
                }

                if Self::session_reached_goal(&session, cur.cx, cur.cy, cur.cz) {
                    session.nodes_expanded = next_expanded;
                    session.target_idx = Some(entry.node_idx);
                    break;
                }

                let cur_wx = (cur.cx << 4) + 8;
                let cur_wy = (cur.cy << 4) + 8;
                let (cur_cell_z, cur_cell_nswe) = match self.get_cell_data_f64(
                    cur_wx,
                    cur_wy,
                    cur.cz,
                    &mut memo,
                    &mut slot_buf,
                ) {
                    Ok(c) => c,
                    Err((rx, ry)) => {
                        self.open.push(Reverse(entry));
                        self.active_search = Some(session);
                        return StepFindPathOutcome::NeedRegion(rx, ry);
                    }
                };

                let mut resolved_neighbors: [Option<(i32, i32, i32, i32, f64)>; 4] = [None; 4];
                for (ni, &(ddx, ddy, exit)) in NEIGHBOURS.iter().enumerate() {
                    if (cur_cell_nswe & exit) == 0 {
                        continue;
                    }
                    let n_cx = cur.cx + ddx;
                    let n_cy = cur.cy + ddy;
                    let n_wx = (n_cx << 4) + 8;
                    let n_wy = (n_cy << 4) + 8;
                    let (n_cell_z, n_cell_nswe) = match self.get_cell_data_f64(
                        n_wx,
                        n_wy,
                        cur_cell_z,
                        &mut memo,
                        &mut slot_buf,
                    ) {
                        Ok(c) => c,
                        Err((rx, ry)) => {
                            self.open.push(Reverse(entry));
                            self.active_search = Some(session);
                            return StepFindPathOutcome::NeedRegion(rx, ry);
                        }
                    };
                    if Self::step_allowed_f64(
                        cur_cell_nswe,
                        exit,
                        n_cell_nswe,
                        cur_cell_z,
                        n_cell_z,
                    ) {
                        resolved_neighbors[ni] = Some((n_cx, n_cy, n_wx, n_wy, n_cell_z));
                    }
                }

                // All regions for this expansion are present; commit the expansion.
                session.nodes_expanded = next_expanded;
                chunk_expanded += 1;

                let cur_wx_f = cur_wx as f64;
                let cur_wy_f = cur_wy as f64;
                let cur_cz_f = cur.cz;

                for maybe_n in resolved_neighbors.into_iter().flatten() {
                    let (n_cx, n_cy, n_wx, n_wy, n_cell_z) = maybe_n;
                    let n_wx_f = n_wx as f64;
                    let n_wy_f = n_wy as f64;

                    if self.garden_blocks(
                        barriers.garden_closed,
                        cur_wx_f,
                        cur_wy_f,
                        cur_cz_f,
                        n_wx_f,
                        n_wy_f,
                        n_cell_z,
                    ) {
                        continue;
                    }
                    if self.siege_blocks(
                        barriers.siege_masks,
                        cur_wx_f,
                        cur_wy_f,
                        cur_cz_f,
                        n_wx_f,
                        n_wy_f,
                        n_cell_z,
                        false,
                    ) || self.clan_hall_blocks(
                        barriers.clan_hall_closed_mask,
                        cur_wx_f,
                        cur_wy_f,
                        cur_cz_f,
                        n_wx_f,
                        n_wy_f,
                        n_cell_z,
                    ) {
                        continue;
                    }

                    let g = cur.g + 16;
                    let key = (n_cx, n_cy, canon_f64_bits(n_cell_z));
                    if let Some(&prev_g) = self.best_costs.get(&key) {
                        if prev_g <= g {
                            continue;
                        }
                    }
                    let h = Self::session_heuristic(&session, n_cx, n_cy, n_cell_z);
                    let f = (g as f64) + session.heuristic_weight * h;

                    let new_idx = self.nodes.len() as u32;
                    self.nodes.push(AStarNode {
                        cx: n_cx,
                        cy: n_cy,
                        cz: n_cell_z,
                        g,
                        parent: entry.node_idx,
                    });
                    self.best_costs.insert(key, g);
                    self.open.push(Reverse(HeapEntry {
                        f,
                        h,
                        order: session.insert_order,
                        node_idx: new_idx,
                    }));
                    session.insert_order = session.insert_order.wrapping_add(1);
                }

                if chunk_expanded >= budget && !self.open.is_empty() {
                    self.active_search = Some(session);
                    return StepFindPathOutcome::Yielded;
                }
            }
        }

        let Some(t_idx) = session.target_idx else {
            let exhausted = self.open.is_empty() && session.nodes_expanded <= session.max_nodes;
            self.shrink_search_buffers();
            return StepFindPathOutcome::NotFound {
                exhausted,
                target_found: false,
                nodes_expanded: session.nodes_expanded,
            };
        };

        let target_node = self.nodes[t_idx as usize];
        let mut raw_points: Vec<(f64, f64, f64)> = Vec::new();
        let mut cur_idx = t_idx;
        while cur_idx != u32::MAX {
            let n = self.nodes[cur_idx as usize];
            raw_points.push((((n.cx << 4) + 8) as f64, ((n.cy << 4) + 8) as f64, n.cz));
            cur_idx = n.parent;
        }
        raw_points.reverse();

        let mut path: Vec<(f64, f64, f64)> = Vec::with_capacity(raw_points.len() + 2);
        path.push(raw_points[0]);

        if session.preserve_turns {
            if raw_points.len() > 2 {
                for i in 1..(raw_points.len() - 1) {
                    let before = raw_points[i - 1];
                    let point = raw_points[i];
                    let after = raw_points[i + 1];
                    if before.2 != point.2
                        || point.2 != after.2
                        || before.0 + after.0 != 2.0 * point.0
                        || before.1 + after.1 != 2.0 * point.1
                    {
                        path.push(point);
                    }
                }
            }
            if raw_points.len() == 1 {
                path.insert(0, (session.start_x, session.start_y, session.start_z));
            } else if let Some(&last) = raw_points.last() {
                path.push(last);
            }
        } else {
            let mut current_idx = 0usize;
            while current_idx + 1 < raw_points.len() {
                let mut check_idx = raw_points.len() - 1;
                let start_pt = raw_points[current_idx];
                while check_idx > current_idx + 1 {
                    let end_pt = raw_points[check_idx];
                    match self.walk_straight_with(
                        start_pt.0,
                        start_pt.1,
                        start_pt.2,
                        end_pt.0,
                        end_pt.1,
                        end_pt.2,
                        barriers,
                        false,
                        false,
                        &mut slot_buf,
                    ) {
                        WalkStraightOutcome::Result { reached: true, .. } => break,
                        WalkStraightOutcome::Result { reached: false, .. } => check_idx -= 1,
                        WalkStraightOutcome::NeedRegion(rx, ry) => {
                            self.active_search = Some(session);
                            return StepFindPathOutcome::NeedRegion(rx, ry);
                        }
                    }
                }
                path.push(raw_points[check_idx]);
                current_idx = check_idx;
            }
        }

        if session.goal_radius <= 0.0
            || (session.use_exact_arrival
                && Self::session_at_goal_cell(
                    &session,
                    target_node.cx,
                    target_node.cy,
                    target_node.cz,
                ))
        {
            if !session.preserve_turns {
                if let Some(last) = path.last_mut() {
                    *last = (session.end_x, session.end_y, session.end_z);
                }
            } else if let Some(&last) = path.last() {
                if session.end_x != last.0 || session.end_y != last.1 {
                    path.push((session.end_x, session.end_y, session.end_cell_z));
                }
            }
        }

        let mut previous = (session.start_x, session.start_y, session.start_z);
        for &pt in &path {
            if self.garden_blocks(
                barriers.garden_closed,
                previous.0,
                previous.1,
                previous.2,
                pt.0,
                pt.1,
                pt.2,
            ) || self.siege_blocks(
                barriers.siege_masks,
                previous.0,
                previous.1,
                previous.2,
                pt.0,
                pt.1,
                pt.2,
                false,
            ) || self.clan_hall_blocks(
                barriers.clan_hall_closed_mask,
                previous.0,
                previous.1,
                previous.2,
                pt.0,
                pt.1,
                pt.2,
            ) {
                self.shrink_search_buffers();
                return StepFindPathOutcome::NotFound {
                    exhausted: false,
                    target_found: true,
                    nodes_expanded: session.nodes_expanded,
                };
            }
            previous = pt;
        }

        self.shrink_search_buffers();
        StepFindPathOutcome::Found {
            points: path,
            nodes_expanded: session.nodes_expanded,
        }
    }

    /// Exact one-shot mirror of `GeodataEngine.findPath` (A* + smoothing + exact endpoint barrier checks).
    #[allow(clippy::too_many_arguments)]
    pub fn find_path(
        &mut self,
        start_x: f64,
        start_y: f64,
        start_z: f64,
        end_x: f64,
        end_y: f64,
        end_z: f64,
        opts: FindPathOptions,
        barriers: DynamicBarriers<'_>,
    ) -> FindPathOutcome {
        match self.start_find_path(
            start_x, start_y, start_z, end_x, end_y, end_z, opts, barriers, false, false,
        ) {
            StepFindPathOutcome::Yielded => {}
            StepFindPathOutcome::Found {
                points,
                nodes_expanded,
            } => {
                return FindPathOutcome::Found {
                    points,
                    nodes_expanded,
                };
            }
            StepFindPathOutcome::NotFound {
                exhausted,
                target_found,
                nodes_expanded,
            } => {
                return FindPathOutcome::NotFound {
                    exhausted,
                    target_found,
                    nodes_expanded,
                };
            }
            StepFindPathOutcome::NeedRegion(rx, ry) => {
                return FindPathOutcome::NeedRegion(rx, ry);
            }
            StepFindPathOutcome::SessionInvalidated => {
                return FindPathOutcome::NotFound {
                    exhausted: false,
                    target_found: false,
                    nodes_expanded: 0,
                };
            }
        }
        match self.step_find_path(u32::MAX, barriers) {
            StepFindPathOutcome::Found {
                points,
                nodes_expanded,
            } => FindPathOutcome::Found {
                points,
                nodes_expanded,
            },
            StepFindPathOutcome::NotFound {
                exhausted,
                target_found,
                nodes_expanded,
            } => FindPathOutcome::NotFound {
                exhausted,
                target_found,
                nodes_expanded,
            },
            StepFindPathOutcome::NeedRegion(rx, ry) => {
                self.active_search = None;
                FindPathOutcome::NeedRegion(rx, ry)
            }
            StepFindPathOutcome::Yielded | StepFindPathOutcome::SessionInvalidated => {
                self.active_search = None;
                FindPathOutcome::NotFound {
                    exhausted: false,
                    target_found: false,
                    nodes_expanded: 0,
                }
            }
        }
    }

    /// Coarse-grained BFS siege field-post flood-fill directly over `GeodataWorld` cells
    /// and dynamic siege barriers (exact mirror of `BotSiegeMovement.nearbyFieldPosts`).
    #[allow(clippy::too_many_arguments)]
    pub fn find_nearby_field_posts(
        &self,
        center_x: f64,
        center_y: f64,
        center_z: f64,
        step: f64,
        max_radius: f64,
        areas: &[l2_spatial_core::ZoneArea],
        barriers: DynamicBarriers<'_>,
        max_visited: usize,
    ) -> NearbyPostsOutcome {
        if !center_x.is_finite()
            || !center_y.is_finite()
            || !center_z.is_finite()
            || !step.is_finite()
            || step <= 0.0
            || !max_radius.is_finite()
            || max_radius < 0.0
            || areas.is_empty()
            || max_visited == 0
        {
            return NearbyPostsOutcome::Found(Vec::new());
        }

        let mut posts: Vec<(f64, f64, f64)> = Vec::with_capacity(64);
        posts.push((center_x, center_y, center_z));
        let mut seen: std::collections::HashSet<(u64, u64)> = std::collections::HashSet::with_capacity(128);
        seen.insert((canon_f64_bits(center_x), canon_f64_bits(center_y)));
        let mut yielded: Vec<(f64, f64, f64)> = Vec::new();
        let mut memo = (u64::MAX, usize::MAX);
        let mut slot_buf = CellSlot::new();
        let cap = max_visited.min(16_384);
        let dirs = [(step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)];

        let mut idx = 0usize;
        while idx < posts.len() && posts.len() < cap {
            let (fx, fy, fz) = posts[idx];
            idx += 1;
            for (dx, dy) in dirs {
                let lx = fx + dx;
                let ly = fy + dy;
                if !lx.is_finite() || !ly.is_finite() {
                    continue;
                }
                let key = (canon_f64_bits(lx), canon_f64_bits(ly));
                if seen.contains(&key) || (lx - center_x).hypot(ly - center_y) > max_radius {
                    continue;
                }
                let (lz, nswe) = match self.get_cell_data_f64(
                    js_to_i32(lx),
                    js_to_i32(ly),
                    fz,
                    &mut memo,
                    &mut slot_buf,
                ) {
                    Ok(cell) => cell,
                    Err((rx, ry)) => return NearbyPostsOutcome::NeedRegion(rx, ry),
                };
                if nswe == 0
                    || (lz - fz).abs() > 64.0
                    || (lz - center_z).abs() > 192.0
                    || !l2_spatial_core::contains_zone(areas, lx, ly, lz)
                {
                    continue;
                }
                match self.walk_straight_with(fx, fy, fz, lx, ly, lz, barriers, false, false, &mut slot_buf) {
                    WalkStraightOutcome::NeedRegion(rx, ry) => return NearbyPostsOutcome::NeedRegion(rx, ry),
                    WalkStraightOutcome::Result { reached, .. } if !reached => continue,
                    WalkStraightOutcome::Result { .. } => {}
                }
                match self.walk_straight_with(lx, ly, lz, fx, fy, fz, barriers, false, false, &mut slot_buf) {
                    WalkStraightOutcome::NeedRegion(rx, ry) => return NearbyPostsOutcome::NeedRegion(rx, ry),
                    WalkStraightOutcome::Result { reached, .. } if !reached => continue,
                    WalkStraightOutcome::Result { .. } => {}
                }
                seen.insert(key);
                posts.push((lx, ly, lz));
                if step >= 48.0
                    || (((lx - center_x) % 48.0) == 0.0 && ((ly - center_y) % 48.0) == 0.0)
                {
                    yielded.push((lx, ly, lz));
                }
                if posts.len() >= cap {
                    break;
                }
            }
        }
        NearbyPostsOutcome::Found(yielded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_region(z: i16) -> (Vec<i32>, Vec<u8>) {
        // 65536 blocks all pointing to offset 0 (single flat block at z).
        let index = vec![0i32; 65536];
        let zb = z.to_le_bytes();
        let bytes = vec![0u8, zb[0], zb[1]];
        (index, bytes)
    }

    #[test]
    fn flat_region_astar_and_siege_barrier() {
        let mut world = GeodataWorld::new();
        let (idx, bytes) = flat_region(-3000);
        // x=0, y=0 -> region (20, 18)
        world.register_region(20, 18, idx, bytes).unwrap();

        let opts = FindPathOptions {
            max_nodes: 2000,
            goal_radius: 0.0,
            goal_z_tolerance: 0.0,
            heuristic_weight: 1.0,
            preserve_turns: false,
        };
        let empty_b = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[0],
            clan_hall_closed_mask: 0,
        };

        let res = world.find_path(1000.0, 1000.0, -3000.0, 1160.0, 1000.0, -3000.0, opts, empty_b);
        match res {
            FindPathOutcome::Found { points, .. } => {
                assert_eq!(points.len(), 2);
                assert_eq!(points[1], (1160.0, 1000.0, -3000.0));
            }
            other => panic!("expected Found, got {other:?}"),
        }

        // Now add a closed castle gate across x = 1080 blocking y in [900, 1100], z in [-3200, -2800].
        world
            .set_siege_castles(vec![CastleBarriers {
                bounds: [1070.0, 900.0, -3200.0, 1090.0, 1100.0, -2800.0],
                doors: vec![CastleDoorPlane {
                    pos_x: 1080.0,
                    pos_y: 1000.0,
                    pos_z: -3000.0,
                    tx: 0.0,
                    ty: 1.0,
                    nx: -1.0,
                    ny: 0.0,
                    min_z: -3200.0,
                    max_z: -2800.0,
                    min_along: 900.0,
                    max_along: 1100.0,
                    plane: -1080.0,
                }],
            }])
            .unwrap();

        let closed_b = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[1],
            clan_hall_closed_mask: 0,
        };
        // Straight walk is blocked by closed gate!
        match world.walk_straight(1000.0, 1000.0, -3000.0, 1160.0, 1000.0, -3000.0, closed_b) {
            WalkStraightOutcome::Result { reached, .. } => assert!(!reached),
            other => panic!("unexpected {other:?}"),
        }
        // A* routes around y < 900 or y > 1100!
        match world.find_path(1000.0, 1000.0, -3000.0, 1160.0, 1000.0, -3000.0, opts, closed_b) {
            FindPathOutcome::Found { points, .. } => {
                assert!(points.len() >= 3, "must route around closed gate: {points:?}");
            }
            other => panic!("expected detour Found, got {other:?}"),
        }

        // Door plane builder matches Siege/Barriers.js: edge(0,1)/edge(1,2), centered plane, non-wall pad=1.
        let axis_plane = castle_door_plane_from_geometry(
            1080.0, 1000.0, -3000.0,
            [1075.0, 900.0, -3200.0, 1085.0, 1100.0, -2800.0],
            None,
            false,
        ).expect("axis-aligned gate door plane");
        assert!((axis_plane.tx.abs()) < 1e-9 && (axis_plane.ty.abs() - 1.0).abs() < 1e-9);
        assert!((axis_plane.max_along - axis_plane.min_along - 202.0).abs() < 1e-6, "non-wall leaf padded +/-1");
        let wall_plane = castle_door_plane_from_geometry(
            1080.0, 1000.0, -3000.0,
            [1075.0, 900.0, -3200.0, 1085.0, 1100.0, -2800.0],
            None,
            true,
        ).expect("wall door plane");
        assert!((wall_plane.max_along - wall_plane.min_along - 200.0).abs() < 1e-6, "wall unpadded");
        // Goddard wall 24160022: edge(3,0) is longer than edge(0,1), but reference compares only (0,1) and (1,2).
        let g22 = castle_door_plane_from_geometry(
            144791.0, -47484.0, -2560.0,
            [144296.0, -47957.0, -2572.0, 145286.0, -47011.0, -2112.0],
            Some([144296.0, -47803.0, 145059.0, -47957.0, 145286.0, -47357.0, 144600.0, -47011.0]),
            true,
        ).expect("Goddard wall 24160022");
        let e0x = 145059.0_f64 - 144296.0;
        let e0y = -47957.0_f64 - (-47803.0);
        let e0l = e0x.hypot(e0y);
        assert!((g22.tx - e0x / e0l).abs() < 1e-9 && (g22.ty - e0y / e0l).abs() < 1e-9);
        let anchor_across = 144791.0 * g22.nx + (-47484.0) * g22.ny;
        assert!((g22.plane - anchor_across).abs() > 1.0, "plane must center on footprint, not anchor");
        assert!(castle_door_plane_from_geometry(0.0, 0.0, 0.0, [0.0; 6], None, false).is_none());

    }

    #[test]
    fn enforces_bounds_and_requests_missing_region() {
        let mut world = GeodataWorld::new();
        assert!(world.register_region(20, 18, vec![0; 10], vec![0; 3]).is_err());
        let empty_b = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        match world.walk_straight(100.0, 100.0, 0.0, 200.0, 100.0, 0.0, empty_b) {
            WalkStraightOutcome::NeedRegion(20, 18) => {}
            other => panic!("expected NeedRegion(20, 18), got {other:?}"),
        }
    }

    #[test]
    fn chunked_stepping_matches_oneshot_and_supports_cancel() {
        let mut world = GeodataWorld::new();
        let (idx, bytes) = flat_region(-3000);
        world.register_region(20, 18, idx, bytes).unwrap();
        let opts = FindPathOptions {
            max_nodes: 2000,
            goal_radius: 0.0,
            goal_z_tolerance: 0.0,
            heuristic_weight: 1.0,
            preserve_turns: true,
        };
        let empty_b = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        let expected = world.find_path(1000.0, 1000.0, -3000.0, 1320.0, 1160.0, -3000.0, opts, empty_b);

        assert_eq!(
            world.start_find_path(
                1000.0, 1000.0, -3000.0, 1320.0, 1160.0, -3000.0, opts, empty_b, false, false
            ),
            StepFindPathOutcome::Yielded
        );
        let mut yields = 0usize;
        let final_out = loop {
            match world.step_find_path(4, empty_b) {
                StepFindPathOutcome::Yielded => {
                    yields += 1;
                    assert!(yields < 500, "chunked search must terminate");
                }
                done => break done,
            }
        };
        assert!(yields >= 2, "chunked search must yield multiple times for small chunk_nodes");
        match (expected, final_out) {
            (
                FindPathOutcome::Found { points: p1, nodes_expanded: n1 },
                StepFindPathOutcome::Found { points: p2, nodes_expanded: n2 },
            ) => {
                assert_eq!(p1, p2);
                assert_eq!(n1, n2);
            }
            (a, b) => panic!("mismatch: {a:?} vs {b:?}"),
        }

        // Cancel mid-search yields `SessionInvalidated` on subsequent step.
        assert_eq!(
            world.start_find_path(
                1000.0, 1000.0, -3000.0, 1320.0, 1160.0, -3000.0, opts, empty_b, false, false
            ),
            StepFindPathOutcome::Yielded
        );
        assert_eq!(world.step_find_path(2, empty_b), StepFindPathOutcome::Yielded);
        world.cancel_find_path();
        assert_eq!(
            world.step_find_path(2, empty_b),
            StepFindPathOutcome::SessionInvalidated
        );
    }

    #[test]
    fn js_round_matches_ecmascript_and_walk_straight_near_half() {
        assert_eq!(js_round_i32(0.49999999999999994), 0);
        assert_eq!(js_round_i32(0.5), 1);
        assert_eq!(js_round_i32(-0.5), 0);
        assert_eq!(js_round_i32(-1.5), -1);

        // Complex block at (0,0) of region 20_18 with cell (1,6) closed (nswe=0).
        let mut bytes = Vec::with_capacity(1 + 128);
        bytes.push(1u8); // ComplexBlock
        for cx in 0..8 {
            for cy in 0..8 {
                let nswe: u16 = if cx == 1 && cy == 6 { 0 } else { 15 };
                bytes.extend_from_slice(&nswe.to_le_bytes());
            }
        }
        let mut index = vec![0i32; 65536];
        index[0] = 0;
        let mut world = GeodataWorld::new();
        world.register_region(20, 18, index, bytes).unwrap();
        let empty_b = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        // Step i=5 has floatCx + xInc == 0.49999999999999994 -> must round to 0, avoiding closed cell (1,6).
        match world.walk_straight(8.0, 8.0, 0.0, 24.0, 200.0, 0.0, empty_b) {
            WalkStraightOutcome::Result {
                reached,
                stop_cx,
                stop_cy,
                stop_cz,
            } => {
                assert!(reached, "walk must pass through (0,6) and avoid closed (1,6)");
                assert_eq!((stop_cx, stop_cy, stop_cz), (1, 12, 0.0));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn missing_region_preserves_fractional_z_and_exact_arrival() {
        let mut world = GeodataWorld::new();
        world.register_missing_region(99, 99).unwrap();
        let mx = 2588772.0;
        let my = 2654308.0;
        let empty_b = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        let opts = FindPathOptions {
            max_nodes: 200,
            goal_radius: 0.25,
            goal_z_tolerance: 64.0,
            heuristic_weight: 1.0,
            preserve_turns: true,
        };
        match world.find_path(mx, my, -3400.5, mx + 64.0, my, -3400.5, opts, empty_b) {
            FindPathOutcome::Found { points, .. } => {
                assert_eq!(points[0].2, -3400.5);
                assert_eq!(points.last().unwrap().2, -3400.5);
            }
            other => panic!("expected fractional-Z Found path, got {other:?}"),
        }
    }

    #[test]
    fn unloaded_virtual_obstacle_does_not_force_disk_load_and_u64_key_no_alias() {
        let mut world = GeodataWorld::new();
        // Put a circle obstacle in unloaded region 17_25 at (-84200, 243000).
        world
            .set_region_obstacles(
                17,
                25,
                vec![ObstacleShape::Circle {
                    x: -84200.0,
                    y: 243000.0,
                    r_sq: 10000.0,
                }],
            )
            .unwrap();
        let empty_b = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        // Region 17_25 is NOT registered; hint=false mirrors pure JS hasGeo === false without NeedRegion.
        let mut slot = CellSlot::new();
        match world.walk_straight_with(
            -84200.0, -243000.0 + 486000.0, -3700.0, -84200.0, 243000.0, -3500.0, empty_b, false,
            false, &mut slot,
        ) {
            WalkStraightOutcome::Result { reached, .. } => assert!(reached),
            other => panic!("must not trigger NeedRegion on unloaded obstacle cell: {other:?}"),
        }

        // Verify u64 region keys do not alias 65555_18 onto 19_18.
        let (idx, bytes) = flat_region(1000);
        world.register_region(19, 18, idx, bytes).unwrap();
        world.register_missing_region(65555, 18).unwrap();
        match world.walk_straight(2147483647.0, 100.0, -5000.0, 2147483647.0, 100.0, -5000.0, empty_b) {
            WalkStraightOutcome::Result { stop_cz, .. } => assert_eq!(stop_cz, -5000.0),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn shrink_search_buffers_releases_oversized_capacity() {
        let mut world = GeodataWorld::new();
        world.nodes.reserve(200_000);
        world.open.reserve(200_000);
        world.best_costs.reserve(200_000);
        assert!(world.nodes.capacity() > 131_072);
        world.cancel_find_path();
        assert!(world.nodes.capacity() <= 131_072);
        assert!(world.open.capacity() <= 131_072);
        assert!(world.best_costs.capacity() <= 131_072);
    }

    #[test]
    fn find_nearby_field_posts_respects_bounds_and_need_region() {
        let mut world = GeodataWorld::new();
        let empty_b = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        let zone = l2_spatial_core::ZoneArea {
            min_x: 700.0,
            min_y: 700.0,
            min_z: -500.0,
            max_x: 1300.0,
            max_y: 1300.0,
            max_z: 500.0,
            points: Vec::new(),
        };
        // Unloaded region must signal NeedRegion(20, 18) for (1000, 1000).
        match world.find_nearby_field_posts(1000.0, 1000.0, 100.0, 56.0, 200.0, std::slice::from_ref(&zone), empty_b, 4096) {
            NearbyPostsOutcome::NeedRegion(rx, ry) => assert_eq!((rx, ry), (20, 18)),
            other => panic!("expected NeedRegion, got {other:?}"),
        }
        let (idx, bytes) = flat_region(100);
        world.register_region(20, 18, idx, bytes).unwrap();
        match world.find_nearby_field_posts(1000.0, 1000.0, 100.0, 56.0, 200.0, std::slice::from_ref(&zone), empty_b, 4096) {
            NearbyPostsOutcome::Found(posts) => {
                assert!(!posts.is_empty(), "flat zone must yield reachable field posts");
                assert!(posts.iter().all(|&(x, y, z)| zone.contains(x, y, z) && (x - 1000.0).hypot(y - 1000.0) <= 200.0));
            }
            other => panic!("expected Found, got {other:?}"),
        }
    }

    #[test]
    fn has_loaded_region_and_floor_z_handle_loaded_missing_and_negative_coords() {
        let mut world = GeodataWorld::new();
        assert!(!world.has_loaded_region(100, 100));
        assert_eq!(world.floor_z(100, 100, 0), None);

        // Missing-region sentinel is registered in region_map but must return false/None.
        world.register_missing_region(20, 18).unwrap();
        assert!(!world.has_loaded_region(100, 100));
        assert_eq!(world.floor_z(100, 100, 0), None);

        // Replace with a real flat region at z = -300.
        let (idx, bytes) = flat_region(-300);
        world.register_region(20, 18, idx, bytes).unwrap();
        assert!(world.has_loaded_region(100, 100));
        assert_eq!(world.floor_z(100, 100, 0), Some(-300));

        // Negative coords map to region (19, 17).
        let (nidx, nbytes) = flat_region(150);
        world.register_region(19, 17, nidx, nbytes).unwrap();
        assert!(world.has_loaded_region(-1, -1));
        assert_eq!(world.floor_z(-1, -1, 100), Some(150));
    }

    #[test]
    fn has_line_of_sight_treats_registered_missing_region_as_clear() {
        let mut world = GeodataWorld::new();
        let barriers = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        let rx = region_x_of(83_400);
        let ry = region_y_of(147_943);
        world.register_missing_region(rx, ry).unwrap();
        assert_eq!(
            world.has_line_of_sight(83_400.0, 147_943.0, -3_400.0, 83_600.0, 147_943.0, -3_400.0, barriers),
            LosOutcome::Result(true),
            "LOS matches canonical geodata.los missing-region-treated-clear vector"
        );
    }

    fn multilayer_cell_bytes(layers: &[(i16, u8)]) -> Vec<u8> {
        let mut out = vec![layers.len() as u8];
        for &(z, nswe) in layers {
            let shifted = ((z / 8) as i16) << 4;
            let raw = (shifted as u16 & 0xFFF0) | u16::from(nswe & 0x0F);
            out.extend_from_slice(&raw.to_le_bytes());
        }
        out
    }

    #[test]
    fn diagonal_los_checks_matching_ns_and_ew_edges_and_slope_64_threshold() {
        let mut index = vec![0i32; 65_536];
        let mut bytes = vec![0u8, 0x00, 0x00]; // flat z=0

        // Multilayer block at (0, 0) covering world x/y 0..127.
        let multi_off = bytes.len() as i32;
        bytes.push(2u8);
        for cx in 0..8 {
            for cy in 0..8 {
                let layers: &[(i16, u8)] = match (cx, cy) {
                    // Start cell (0,0): SOUTH open (4), EAST closed (not 1) -> nswe = 6 (W|S).
                    // Moving SE into (1,1): ns neighbor (0,1) is reached via SOUTH (open),
                    // ew neighbor (1,0) is reached via EAST (closed).
                    (0, 0) => &[(-3584, 6), (-3192, 6)],
                    (0, 1) => &[(-3584, 15), (-3208, 6)],
                    (1, 0) => &[(-3176, 6)],
                    (1, 1) => &[(-3584, 6), (-3192, 6)],
                    _ => &[(-3584, 15), (-3192, 15)],
                };
                bytes.extend_from_slice(&multilayer_cell_bytes(layers));
            }
        }
        index[0] = multi_off;
        // Slope threshold 64 vs 72 on block (1, 0) -> world x=128..255, y=0..127.
        let slope_off = bytes.len() as i32;
        bytes.push(1u8);
        for cx in 0..8 {
            for cy in 0..8 {
                let z: i16 = if cx == 2 && cy == 0 {
                    64
                } else if cx == 2 && cy == 3 {
                    72
                } else {
                    0
                };
                let shifted = ((z / 8) as i16) << 4;
                let raw = (shifted as u16 & 0xFFF0) | 15u16;
                bytes.extend_from_slice(&raw.to_le_bytes());
            }
        }
        index[256] = slope_off;

        let mut world = GeodataWorld::new();
        world.register_region(20, 18, index, bytes).unwrap();
        let barriers = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        let mut slots = [CellSlot::new(), CellSlot::new(), CellSlot::new(), CellSlot::new()];
        assert_eq!(
            world.has_line_of_sight_with(136.0, 8.0, 0.0, 216.0, 8.0, 0.0, barriers, &mut slots),
            LosOutcome::Result(true),
            "crest at +64 must remain clear"
        );
        assert_eq!(
            world.has_line_of_sight_with(136.0, 56.0, 0.0, 216.0, 56.0, 0.0, barriers, &mut slots),
            LosOutcome::Result(false),
            "crest at +72 (>64) must block LOS"
        );
        assert_eq!(
            world.has_line_of_sight_with(8.0, 8.0, -3192.0, 72.0, 72.0, -3192.0, barriers, &mut slots),
            LosOutcome::Result(true),
            "open SOUTH edge in multilayer diagonal step must not be rejected by closed EAST edge"
        );

        let mut idx2 = vec![0i32; 65_536];
        let mut bytes2 = vec![0u8, 0x00, 0x00];
        let m2_off = bytes2.len() as i32;
        bytes2.push(2u8);
        for cx in 0..8 {
            for cy in 0..8 {
                let layers: &[(i16, u8)] = match (cx, cy) {
                    // SOUTH closed (not 4), EAST open (1) -> nswe = 1.
                    // NS neighbor (0,1) has a raised wall layer at -3000 (> -3192 + 64).
                    // Previously ns_geo_z checked EAST (open) and returned false-clear.
                    (0, 0) => &[(-3584, 1), (-3192, 1)],
                    (0, 1) => &[(-3200, 15), (-3000, 15)],
                    _ => &[(-3192, 15)],
                };
                bytes2.extend_from_slice(&multilayer_cell_bytes(layers));
            }
        }
        idx2[0] = m2_off;
        let mut world2 = GeodataWorld::new();
        world2.register_region(20, 18, idx2, bytes2).unwrap();
        assert_eq!(
            world2.has_line_of_sight_with(8.0, 8.0, -3192.0, 72.0, 72.0, -3192.0, barriers, &mut slots),
            LosOutcome::Result(false),
            "closed SOUTH edge with raised NS wall layer must block diagonal LOS"
        );
    }

    #[test]
    fn garden_of_eva_cycle_and_zero_width_wall_count() {
        assert_eq!(
            GardenDoorState::ALL.map(GardenDoorState::as_str),
            ["inactive", "closed", "open"]
        );
        let mut inactive = GardenDoorCycle::inactive();
        assert_eq!(inactive.state(), GardenDoorState::Inactive);
        assert!(!inactive.is_closed());
        assert_eq!(inactive.tick(u64::MAX), None);

        let mut cycle = GardenDoorCycle::new(true, GARDEN_OF_EVA_CYCLE_MS, GARDEN_OF_EVA_CYCLE_MS, 1_000);
        assert_eq!(cycle.state(), GardenDoorState::Open);
        assert!(!cycle.is_closed());
        assert_eq!(cycle.tick(420_999), None);
        assert_eq!(cycle.tick(421_000), Some(GardenDoorState::Closed));
        assert!(cycle.is_closed());
        assert_eq!(cycle.tick(840_999), None);
        assert_eq!(cycle.tick(841_000), Some(GardenDoorState::Open));
        assert!(!cycle.is_closed());

        // Zero-width wall detection: positive (flat Y plane) + negative (thick box).
        let walls = [
            [10.0, 20.0, -5.0, 30.0, 20.0, 5.0],
            [10.0, 20.0, -5.0, 30.0, 25.0, 5.0],
        ];
        assert_eq!(garden_of_eva_zero_width_walls(&walls), 1);
    }
}
