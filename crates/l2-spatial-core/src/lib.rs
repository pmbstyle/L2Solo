#![forbid(unsafe_code)]

//! Pure-safe Rust spatial & 2.5D siege flow-field engine for L2Solo.
//!
//! Zero external dependencies. Provides:
//! - `SpatialGrid2D`: incremental O(1) insert/move/swap-pop-remove 2D spatial hash grid
//!   with integer cell keys and exact squared-distance radius queries.
//! - `AdaptiveSpatialIndex`: dual-mode world spatial index using L2-resident flat CSR
//!   below `MORTON_ACTIVATION_THRESHOLD` (`16_000`) and Morton Z-order counting sort with
//!   contiguous coordinate shadow slices above it, covering the full C4 world map.
//! - `FlowField25D`: deterministic multi-layer 2.5D `NSWE + Z` BFS flow field with
//!   dynamic gate/barrier updates and O(1) steering lookup for mass siege crowds.
//! - `ZoneArea` / `contains_zone`: exact 3D AABB + 2D ray-cast polygon containment
//!   matching C4 siege battlefield boundaries.

use std::collections::{HashMap, VecDeque};

// ============================================================================
// 1. Incremental SpatialGrid2D (O(1) upsert / remove / exact squared radius)
// ============================================================================

#[derive(Clone, Copy, Debug)]
struct GridEntry {
    x: f64,
    y: f64,
    cell_key: u64,
    slot_idx: usize,
}

/// Incremental 2D spatial grid with integer-packed cell keys and O(1) swap-pop mutations.
#[derive(Clone, Debug)]
pub struct SpatialGrid2D {
    cell_size: f64,
    inv_cell_size: f64,
    cells: HashMap<u64, Vec<u32>>,
    entries: HashMap<u32, GridEntry>,
}

#[inline]
fn pack_cell_key(gx: i32, gy: i32) -> u64 {
    ((gx as u32 as u64) << 32) | (gy as u32 as u64)
}

#[inline]
fn floor_cell_i32(coord: f64, inv_cell_size: f64) -> Option<i32> {
    if !coord.is_finite() {
        return None;
    }
    let v = (coord * inv_cell_size).floor();
    if !v.is_finite() || v < (i32::MIN as f64) || v > (i32::MAX as f64) {
        return None;
    }
    Some(v as i32)
}

#[inline]
fn within_radius(dx: f64, dy: f64, radius: f64, radius_sq: f64) -> bool {
    if radius_sq.is_finite() {
        dx * dx + dy * dy <= radius_sq
    } else {
        dx.hypot(dy) <= radius
    }
}

impl SpatialGrid2D {
    pub fn new(cell_size: f64) -> Result<Self, &'static str> {
        if !cell_size.is_finite() || cell_size <= 0.0 {
            return Err("cell_size must be finite and positive");
        }
        let inv_cell_size = 1.0 / cell_size;
        if !inv_cell_size.is_finite() || inv_cell_size <= 0.0 {
            return Err("cell_size reciprocal must be finite and positive");
        }
        Ok(Self {
            cell_size,
            inv_cell_size,
            cells: HashMap::new(),
            entries: HashMap::new(),
        })
    }

    #[inline]
    pub fn cell_size(&self) -> f64 {
        self.cell_size
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.cells.clear();
        self.entries.clear();
    }

    /// Insert or update `id` at `(x, y)` in O(1). Returns `false` if coordinates are invalid.
    pub fn upsert(&mut self, id: u32, x: f64, y: f64) -> bool {
        let (Some(gx), Some(gy)) = (
            floor_cell_i32(x, self.inv_cell_size),
            floor_cell_i32(y, self.inv_cell_size),
        ) else {
            return false;
        };
        let new_key = pack_cell_key(gx, gy);
        if let Some(existing) = self.entries.get_mut(&id) {
            existing.x = x;
            existing.y = y;
            if existing.cell_key == new_key {
                return true;
            }
            let old_key = existing.cell_key;
            let old_idx = existing.slot_idx;
            self.detach_from_cell(old_key, old_idx);
            let bucket = self.cells.entry(new_key).or_default();
            let new_idx = bucket.len();
            bucket.push(id);
            if let Some(entry) = self.entries.get_mut(&id) {
                entry.cell_key = new_key;
                entry.slot_idx = new_idx;
            }
            return true;
        }
        let bucket = self.cells.entry(new_key).or_default();
        let slot_idx = bucket.len();
        bucket.push(id);
        self.entries.insert(
            id,
            GridEntry {
                x,
                y,
                cell_key: new_key,
                slot_idx,
            },
        );
        true
    }

    /// Remove `id` in O(1) via swap-pop, pruning empty buckets.
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(entry) = self.entries.remove(&id) else {
            return false;
        };
        self.detach_from_cell(entry.cell_key, entry.slot_idx);
        true
    }

    fn detach_from_cell(&mut self, cell_key: u64, slot_idx: usize) {
        let mut remove_bucket = false;
        if let Some(bucket) = self.cells.get_mut(&cell_key) {
            if slot_idx < bucket.len() {
                let last_idx = bucket.len() - 1;
                bucket.swap_remove(slot_idx);
                if slot_idx < last_idx {
                    let moved_id = bucket[slot_idx];
                    if let Some(moved_entry) = self.entries.get_mut(&moved_id) {
                        moved_entry.slot_idx = slot_idx;
                    }
                }
            }
            remove_bucket = bucket.is_empty();
        }
        if remove_bucket {
            self.cells.remove(&cell_key);
        }
    }

    /// Query all entity IDs within `radius` (inclusive) of `(x, y)` using exact squared distance.
    /// Scans all cells overlapping `[x - radius, x + radius] x [y - radius, y + radius]`.
    pub fn query_radius(&self, x: f64, y: f64, radius: f64) -> Vec<u32> {
        let mut out = Vec::new();
        self.query_radius_into(x, y, radius, &mut out);
        out
    }

    pub fn query_radius_into(&self, x: f64, y: f64, radius: f64, out: &mut Vec<u32>) {
        out.clear();
        if !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius < 0.0 || self.entries.is_empty() {
            return;
        }
        let radius_sq = radius * radius;
        let cell_bounds = match (
            floor_cell_i32(x - radius, self.inv_cell_size),
            floor_cell_i32(x + radius, self.inv_cell_size),
            floor_cell_i32(y - radius, self.inv_cell_size),
            floor_cell_i32(y + radius, self.inv_cell_size),
        ) {
            (Some(min_gx), Some(max_gx), Some(min_gy), Some(max_gy)) => {
                let span_x = (max_gx as i64 - min_gx as i64).saturating_add(1);
                let span_y = (max_gy as i64 - min_gy as i64).saturating_add(1);
                if span_x.saturating_mul(span_y) <= (self.entries.len() as i64).saturating_mul(4).max(256) {
                    Some((min_gx, max_gx, min_gy, max_gy))
                } else {
                    None
                }
            }
            _ => None,
        };

        // If the query box overflows i32 cell bounds or spans far more empty cells
        // than live entries, iterate entries directly.
        let Some((min_gx, max_gx, min_gy, max_gy)) = cell_bounds else {
            for (&id, entry) in &self.entries {
                if within_radius(entry.x - x, entry.y - y, radius, radius_sq) {
                    out.push(id);
                }
            }
            out.sort_unstable();
            return;
        };

        for gx in min_gx..=max_gx {
            for gy in min_gy..=max_gy {
                if let Some(bucket) = self.cells.get(&pack_cell_key(gx, gy)) {
                    for &id in bucket {
                        if let Some(entry) = self.entries.get(&id) {
                            if within_radius(entry.x - x, entry.y - y, radius, radius_sq) {
                                out.push(id);
                            }
                        }
                    }
                }
            }
        }
        out.sort_unstable();
    }

    /// Return all candidate entity IDs stored in the 3x3 cell neighborhood around `(x, y)`.
    pub fn query_3x3_ids(&self, x: f64, y: f64) -> Vec<u32> {
        let mut out = Vec::new();
        let (Some(bgx), Some(bgy)) = (
            floor_cell_i32(x, self.inv_cell_size),
            floor_cell_i32(y, self.inv_cell_size),
        ) else {
            return out;
        };
        for dx in -1..=1 {
            for dy in -1..=1 {
                let (Some(gx), Some(gy)) = (bgx.checked_add(dx), bgy.checked_add(dy)) else {
                    continue;
                };
                if let Some(bucket) = self.cells.get(&pack_cell_key(gx, gy)) {
                    out.extend_from_slice(bucket);
                }
            }
        }
        out
    }
}

// ============================================================================
// 2. AdaptiveSpatialIndex (L2-resident CSR < 16k; Morton Z-order >= 16k)
// ============================================================================

/// 4096 world units per cell over 128x128 grid = 524,288 x 524,288 world units,
/// covering 100% of the C4 map (`X in [-131_072, 393_216)`, `Y in [-262_144, 262_144)`).
pub const ADAPTIVE_CELL_SHIFT: i32 = 12;
pub const ADAPTIVE_CELL_SIZE: i64 = 1i64 << ADAPTIVE_CELL_SHIFT;
pub const ADAPTIVE_GRID_W: usize = 128;
pub const ADAPTIVE_NUM_CELLS: usize = ADAPTIVE_GRID_W * ADAPTIVE_GRID_W;
pub const ADAPTIVE_ORIGIN_X: i64 = -131_072;
pub const ADAPTIVE_ORIGIN_Y: i64 = -262_144;
pub const MORTON_ACTIVATION_THRESHOLD: usize = 16_000;

#[inline(always)]
pub fn morton_encode_7bit(cx: usize, cy: usize) -> usize {
    #[inline(always)]
    fn spread(v: usize) -> usize {
        let mut x = v & 0x7F;
        x = (x | (x << 4)) & 0x0F0F;
        x = (x | (x << 2)) & 0x3333;
        x = (x | (x << 1)) & 0x5555;
        x
    }
    spread(cx) | (spread(cy) << 1)
}

#[inline(always)]
fn adaptive_coord_to_cell(coord: f64, origin: i64) -> usize {
    let clamped = coord.clamp(origin as f64, (origin + (ADAPTIVE_GRID_W as i64) * ADAPTIVE_CELL_SIZE - 1) as f64);
    let delta = (clamped.floor() as i64).saturating_sub(origin);
    (delta >> ADAPTIVE_CELL_SHIFT).clamp(0, (ADAPTIVE_GRID_W - 1) as i64) as usize
}

/// Dual-mode batch spatial index for large hot worlds & mass sieges.
///
/// - Below `MORTON_ACTIVATION_THRESHOLD`: L2-resident flat CSR grid.
/// - At/above `MORTON_ACTIVATION_THRESHOLD`: Morton Z-order counting sort into contiguous
///   coordinate shadow arrays (`sx`, `sy`, `s_id`) for cache-linear radius scans.
#[derive(Clone, Debug)]
pub struct AdaptiveSpatialIndex {
    count: usize,
    use_morton: bool,
    counts: Vec<u32>,
    cell_starts: Vec<u32>,
    offsets: Vec<u32>,
    cell_keys: Vec<u16>,
    sx: Vec<f64>,
    sy: Vec<f64>,
    s_id: Vec<u32>,
}

impl AdaptiveSpatialIndex {
    pub fn new() -> Self {
        Self {
            count: 0,
            use_morton: false,
            counts: vec![0; ADAPTIVE_NUM_CELLS],
            cell_starts: vec![0; ADAPTIVE_NUM_CELLS + 1],
            offsets: vec![0; ADAPTIVE_NUM_CELLS],
            cell_keys: Vec::new(),
            sx: Vec::new(),
            sy: Vec::new(),
            s_id: Vec::new(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.count
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline]
    pub fn uses_morton(&self) -> bool {
        self.use_morton
    }

    /// Rebuild index from parallel slices `(ids, xs, ys)` in O(N).
    /// Non-finite coordinates are skipped safely.
    pub fn rebuild(&mut self, ids: &[u32], xs: &[f64], ys: &[f64]) -> Result<usize, &'static str> {
        if ids.len() != xs.len() || ids.len() != ys.len() {
            return Err("ids, xs, and ys must have identical lengths");
        }
        let n = ids.len();
        self.use_morton = n >= MORTON_ACTIVATION_THRESHOLD;
        self.counts.fill(0);
        self.cell_keys.clear();
        self.cell_keys.reserve(n);

        let mut valid = 0usize;
        for i in 0..n {
            let (x, y) = (xs[i], ys[i]);
            if !x.is_finite() || !y.is_finite() {
                self.cell_keys.push(u16::MAX);
                continue;
            }
            let cx = adaptive_coord_to_cell(x, ADAPTIVE_ORIGIN_X);
            let cy = adaptive_coord_to_cell(y, ADAPTIVE_ORIGIN_Y);
            let cell = if self.use_morton {
                morton_encode_7bit(cx, cy)
            } else {
                cy * ADAPTIVE_GRID_W + cx
            };
            self.cell_keys.push(cell as u16);
            self.counts[cell] += 1;
            valid += 1;
        }

        let mut acc = 0u32;
        for c in 0..ADAPTIVE_NUM_CELLS {
            self.cell_starts[c] = acc;
            self.offsets[c] = acc;
            acc += self.counts[c];
        }
        self.cell_starts[ADAPTIVE_NUM_CELLS] = acc;

        self.sx.resize(valid, 0.0);
        self.sy.resize(valid, 0.0);
        self.s_id.resize(valid, 0);
        self.count = valid;

        for i in 0..n {
            let cell = self.cell_keys[i] as usize;
            if cell >= ADAPTIVE_NUM_CELLS {
                continue;
            }
            let pos = self.offsets[cell] as usize;
            self.offsets[cell] = (pos + 1) as u32;
            self.sx[pos] = xs[i];
            self.sy[pos] = ys[i];
            self.s_id[pos] = ids[i];
        }

        Ok(valid)
    }

    /// Exact squared-distance radius query returning matching entity IDs (sorted ascending).
    pub fn query_radius_into(&self, x: f64, y: f64, radius: f64, out: &mut Vec<u32>) {
        out.clear();
        if self.count == 0 || !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius < 0.0 {
            return;
        }
        let cx0 = adaptive_coord_to_cell(x - radius, ADAPTIVE_ORIGIN_X);
        let cx1 = adaptive_coord_to_cell(x + radius, ADAPTIVE_ORIGIN_X);
        let cy0 = adaptive_coord_to_cell(y - radius, ADAPTIVE_ORIGIN_Y);
        let cy1 = adaptive_coord_to_cell(y + radius, ADAPTIVE_ORIGIN_Y);
        let r_sq = radius * radius;

        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                let cell = if self.use_morton {
                    morton_encode_7bit(cx, cy)
                } else {
                    cy * ADAPTIVE_GRID_W + cx
                };
                let start = self.cell_starts[cell] as usize;
                let end = self.cell_starts[cell + 1] as usize;
                for i in start..end {
                    if within_radius(self.sx[i] - x, self.sy[i] - y, radius, r_sq) {
                        out.push(self.s_id[i]);
                    }
                }
            }
        }
        out.sort_unstable();
    }

    /// Exact nearest entity within `max_radius` (ties broken by smallest `id`).
    pub fn query_nearest(&self, x: f64, y: f64, max_radius: f64) -> Option<(u32, f64)> {
        if self.count == 0 || !x.is_finite() || !y.is_finite() || !max_radius.is_finite() || max_radius < 0.0 {
            return None;
        }
        let cx0 = adaptive_coord_to_cell(x - max_radius, ADAPTIVE_ORIGIN_X);
        let cx1 = adaptive_coord_to_cell(x + max_radius, ADAPTIVE_ORIGIN_X);
        let cy0 = adaptive_coord_to_cell(y - max_radius, ADAPTIVE_ORIGIN_Y);
        let cy1 = adaptive_coord_to_cell(y + max_radius, ADAPTIVE_ORIGIN_Y);
        let max_sq = max_radius * max_radius;
        let use_sq = max_sq.is_finite();
        let mut best_metric = if use_sq { max_sq } else { max_radius };
        let mut best_id: Option<u32> = None;

        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                let cell = if self.use_morton {
                    morton_encode_7bit(cx, cy)
                } else {
                    cy * ADAPTIVE_GRID_W + cx
                };
                let start = self.cell_starts[cell] as usize;
                let end = self.cell_starts[cell + 1] as usize;
                for i in start..end {
                    let dx = self.sx[i] - x;
                    let dy = self.sy[i] - y;
                    let metric = if use_sq { dx * dx + dy * dy } else { dx.hypot(dy) };
                    let id = self.s_id[i];
                    if metric < best_metric || (metric == best_metric && best_id.is_none_or(|b| id < b)) {
                        best_metric = metric;
                        best_id = Some(id);
                    }
                }
            }
        }
        best_id.map(|id| (id, if use_sq { best_metric.sqrt() } else { best_metric }))
    }
}

impl Default for AdaptiveSpatialIndex {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// 3. FlowField25D (Multi-Layer 2.5D Siege Crowd Steering over NSWE + Z)
// ============================================================================

pub const FF_NORTH: u8 = 1 << 0; // y - 1
pub const FF_SOUTH: u8 = 1 << 1; // y + 1
pub const FF_EAST: u8 = 1 << 2;  // x + 1
pub const FF_WEST: u8 = 1 << 3;  // x - 1
pub const FF_RAMP_UP: u8 = 1 << 4;   // layer + 1
pub const FF_RAMP_DOWN: u8 = 1 << 5; // layer - 1

pub const FLOW_UNREACHABLE: u32 = u32::MAX;
pub const MAX_FLOW_CELLS: usize = 262_144;

/// Multi-layer 2.5D BFS flow field supporting dynamic siege gates & rampart layers.
#[derive(Clone, Debug)]
pub struct FlowField25D {
    width: usize,
    height: usize,
    layers: usize,
    nswe: Vec<u8>,
    blocked: Vec<bool>,
    dist: Vec<u32>,
    next_step: Vec<(i8, i8, i8)>,
    goal: Option<(usize, usize, usize)>,
}

impl FlowField25D {
    pub fn new(width: usize, height: usize, layers: usize, nswe: Vec<u8>) -> Result<Self, &'static str> {
        if width == 0 || height == 0 || layers == 0 {
            return Err("FlowField25D dimensions must be positive");
        }
        let total = width
            .checked_mul(height)
            .and_then(|v| v.checked_mul(layers))
            .ok_or("FlowField25D dimensions overflow")?;
        if total > MAX_FLOW_CELLS {
            return Err("FlowField25D exceeds MAX_FLOW_CELLS");
        }
        if nswe.len() != total {
            return Err("nswe slice length must equal width * height * layers");
        }
        Ok(Self {
            width,
            height,
            layers,
            nswe,
            blocked: vec![false; total],
            dist: vec![FLOW_UNREACHABLE; total],
            next_step: vec![(0, 0, 0); total],
            goal: None,
        })
    }

    #[inline]
    pub fn width(&self) -> usize {
        self.width
    }

    #[inline]
    pub fn height(&self) -> usize {
        self.height
    }

    #[inline]
    pub fn layers(&self) -> usize {
        self.layers
    }

    #[inline]
    pub fn cell_index(&self, layer: usize, x: usize, y: usize) -> Option<usize> {
        if layer >= self.layers || x >= self.width || y >= self.height {
            return None;
        }
        Some((layer * self.height + y) * self.width + x)
    }

    /// Toggle dynamic gate/barrier passability on a single cell.
    pub fn set_blocked(&mut self, layer: usize, x: usize, y: usize, is_blocked: bool) -> bool {
        let Some(idx) = self.cell_index(layer, x, y) else {
            return false;
        };
        self.blocked[idx] = is_blocked;
        true
    }

    /// Recompute shortest-path 2.5D flow field from `(goal_layer, goal_x, goal_y)` using BFS.
    /// Returns the number of reachable cells.
    pub fn recompute(&mut self, goal_layer: usize, goal_x: usize, goal_y: usize) -> Result<usize, &'static str> {
        let goal_idx = self
            .cell_index(goal_layer, goal_x, goal_y)
            .ok_or("goal cell out of bounds")?;
        self.dist.fill(FLOW_UNREACHABLE);
        self.next_step.fill((0, 0, 0));
        self.goal = Some((goal_layer, goal_x, goal_y));

        if self.blocked[goal_idx] || self.nswe[goal_idx] == 0 {
            return Ok(0);
        }

        let mut queue = VecDeque::new();
        self.dist[goal_idx] = 0;
        queue.push_back((goal_layer, goal_x, goal_y, goal_idx));
        let mut reachable = 1usize;

        while let Some((l, x, y, cur_idx)) = queue.pop_front() {
            let next_dist = self.dist[cur_idx].saturating_add(1);
            // Reverse-BFS: find every neighbor `n` that can legally step INTO `(l, x, y)`.
            // If neighbor is at `(l, x, y - 1)` (North of cur), moving from neighbor to cur goes South (`FF_SOUTH`), so `step = (0, +1, 0)`.
            let candidates = [
                (y.checked_sub(1).map(|ny| (l, x, ny)), FF_SOUTH, (0i8, 1i8, 0i8)),
                ((y + 1 < self.height).then_some((l, x, y + 1)), FF_NORTH, (0, -1, 0)),
                (x.checked_sub(1).map(|nx| (l, nx, y)), FF_EAST, (1, 0, 0)),
                ((x + 1 < self.width).then_some((l, x + 1, y)), FF_WEST, (-1, 0, 0)),
                (l.checked_sub(1).map(|nl| (nl, x, y)), FF_RAMP_UP, (0, 0, 1)),
                ((l + 1 < self.layers).then_some((l + 1, x, y)), FF_RAMP_DOWN, (0, 0, -1)),
            ];
            for (opt_pos, req_flag, step_to_cur) in candidates {
                let Some((nl, nx, ny)) = opt_pos else {
                    continue;
                };
                let n_idx = (nl * self.height + ny) * self.width + nx;
                if self.dist[n_idx] != FLOW_UNREACHABLE || self.blocked[n_idx] {
                    continue;
                }
                if (self.nswe[n_idx] & req_flag) == 0 {
                    continue;
                }
                self.dist[n_idx] = next_dist;
                self.next_step[n_idx] = step_to_cur;
                reachable += 1;
                queue.push_back((nl, nx, ny, n_idx));
            }
        }
        Ok(reachable)
    }

    /// Sample O(1) steering step `(dx, dy, dlayer, distance_to_goal)` for cell `(layer, x, y)`.
    pub fn sample(&self, layer: usize, x: usize, y: usize) -> Option<(i8, i8, i8, u32)> {
        let idx = self.cell_index(layer, x, y)?;
        let d = self.dist[idx];
        if d == FLOW_UNREACHABLE {
            return None;
        }
        let (dx, dy, dl) = self.next_step[idx];
        Some((dx, dy, dl, d))
    }
}

// ============================================================================
// 4. Zone Containment (3D AABB + 2D Ray-Cast Polygon, matching Siege/Rules.js)
// ============================================================================

#[derive(Clone, Debug)]
pub struct ZoneArea {
    pub min_x: f64,
    pub min_y: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub max_z: f64,
    pub points: Vec<[f64; 2]>,
}

impl ZoneArea {
    #[inline]
    pub fn contains(&self, x: f64, y: f64, z: f64) -> bool {
        if !(x >= self.min_x
            && x <= self.max_x
            && y >= self.min_y
            && y <= self.max_y
            && z >= self.min_z
            && z <= self.max_z)
        {
            return false;
        }
        if self.points.is_empty() {
            return true;
        }
        let mut inside = false;
        let len = self.points.len();
        let mut j = len - 1;
        for i in 0..len {
            let [ax, ay] = self.points[j];
            let [bx, by] = self.points[i];
            if (ay > y) != (by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay) {
                inside = !inside;
            }
            j = i;
        }
        inside
    }
}

#[inline]
pub fn contains_zone(areas: &[ZoneArea], x: f64, y: f64, z: f64) -> bool {
    areas.iter().any(|area| area.contains(x, y, z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_grid_upsert_move_remove_and_radius() {
        let mut grid = SpatialGrid2D::new(6000.0).unwrap();
        assert!(grid.upsert(1, 100.0, 100.0));
        assert!(grid.upsert(2, 500.0, 100.0));
        assert!(grid.upsert(3, 15000.0, 15000.0));
        assert!(!grid.upsert(4, f64::NAN, 0.0));
        assert_eq!(grid.len(), 3);

        assert_eq!(grid.query_radius(100.0, 100.0, 400.0), vec![1, 2]);
        assert_eq!(grid.query_radius(100.0, 100.0, 399.9), vec![1]);

        // Move entity 3 next to entity 1 across cells.
        assert!(grid.upsert(3, 120.0, 100.0));
        assert_eq!(grid.query_radius(100.0, 100.0, 50.0), vec![1, 3]);

        // Remove entity 1 (tests swap-pop updating moved slot_idx cleanly).
        assert!(grid.remove(1));
        assert!(!grid.remove(1));
        assert_eq!(grid.query_radius(100.0, 100.0, 50.0), vec![3]);
        assert!(grid.remove(3));
        assert!(grid.remove(2));
        assert!(grid.is_empty());
    }

    #[test]
    fn adaptive_spatial_index_csr_and_morton_exact_parity() {
        // Small (CSR mode < 16k)
        let mut small = AdaptiveSpatialIndex::new();
        let ids = vec![10, 20, 30, 40];
        let xs = vec![-120_000.0, 0.0, 500.0, 200_000.0];
        let ys = vec![-250_000.0, 0.0, 0.0, 250_000.0];
        assert_eq!(small.rebuild(&ids, &xs, &ys).unwrap(), 4);
        assert!(!small.uses_morton());
        let mut out = Vec::new();
        small.query_radius_into(0.0, 0.0, 500.0, &mut out);
        assert_eq!(out, vec![20, 30]);
        assert_eq!(small.query_nearest(200.0, 0.0, 1000.0), Some((20, 200.0)));

        // Large (Morton mode >= 16k)
        let n = MORTON_ACTIVATION_THRESHOLD + 64;
        let big_ids: Vec<u32> = (1..=n as u32).collect();
        let big_xs: Vec<f64> = (0..n).map(|i| -100_000.0 + ((i * 73) % 250_000) as f64).collect();
        let big_ys: Vec<f64> = (0..n).map(|i| -200_000.0 + ((i * 137) % 400_000) as f64).collect();
        let mut big = AdaptiveSpatialIndex::new();
        assert_eq!(big.rebuild(&big_ids, &big_xs, &big_ys).unwrap(), n);
        assert!(big.uses_morton());

        let qx = 12_345.0;
        let qy = -45_678.0;
        let qr = 5_500.0;
        big.query_radius_into(qx, qy, qr, &mut out);
        let mut brute: Vec<u32> = (0..n)
            .filter(|&i| {
                let dx = big_xs[i] - qx;
                let dy = big_ys[i] - qy;
                dx * dx + dy * dy <= qr * qr
            })
            .map(|i| big_ids[i])
            .collect();
        brute.sort_unstable();
        assert_eq!(out, brute, "Morton mode must match exact brute-force radius set");
    }

    #[test]
    fn flow_field_25d_respects_dynamic_gates_and_ramps() {
        // 5x3 grid, 2 layers: wall at x=2 on layer 0 with gate at (0, 2, 1), ramp up at (0, 1, 2) -> (1, 1, 2) bridge -> (1, 3, 2) -> (0, 3, 2).
        let (w, h, l) = (5, 3, 2);
        let all_2d = FF_NORTH | FF_SOUTH | FF_EAST | FF_WEST;
        let mut nswe = vec![0u8; w * h * l];
        for y in 0..h {
            for x in 0..w {
                if x == 2 && y != 1 {
                    continue; // solid wall on layer 0 except gate at (2, 1)
                }
                nswe[y * w + x] = all_2d;
            }
        }
        // Ramp bridge on layer 1 along y=2 from x=1..=3.
        nswe[2 * w + 1] |= FF_RAMP_UP;
        nswe[(h + 2) * w + 1] = FF_EAST | FF_RAMP_DOWN;
        nswe[(h + 2) * w + 2] = FF_EAST | FF_WEST;
        nswe[(h + 2) * w + 3] = FF_WEST | FF_RAMP_DOWN;
        nswe[2 * w + 3] |= FF_RAMP_UP;

        let mut ff = FlowField25D::new(w, h, l, nswe).unwrap();
        // Gate OPEN: shortest path from (0, 0, 1) -> (0, 4, 1) goes straight through gate (dist=4).
        ff.recompute(0, 4, 1).unwrap();
        assert_eq!(ff.sample(0, 0, 1), Some((1, 0, 0, 4)));

        // Close gate at (0, 2, 1): path must route over layer-1 rampart bridge!
        assert!(ff.set_blocked(0, 2, 1, true));
        ff.recompute(0, 4, 1).unwrap();
        assert_eq!(ff.sample(0, 2, 1), None);
        let (_, _, _, detoured_dist) = ff.sample(0, 0, 1).expect("bridge provides alternate path");
        assert!(detoured_dist > 4, "closed gate forces longer 2.5D rampart route (got {detoured_dist})");
        assert_eq!(ff.sample(0, 1, 2).map(|(_, _, dl, _)| dl), Some(1), "ramp cell steers up to layer 1");
    }

    #[test]
    fn zone_area_polygon_containment() {
        let poly = ZoneArea {
            min_x: 0.0,
            min_y: 0.0,
            min_z: -100.0,
            max_x: 100.0,
            max_y: 100.0,
            max_z: 100.0,
            points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]],
        };
        assert!(contains_zone(std::slice::from_ref(&poly), 80.0, 20.0, 0.0));
        assert!(!contains_zone(std::slice::from_ref(&poly), 20.0, 80.0, 0.0));
        assert!(!contains_zone(&[poly], 80.0, 20.0, 150.0));
    }

    #[test]
    fn spatial_grid_handles_huge_radius_and_extreme_coords_and_subnormal_cell() {
        assert!(SpatialGrid2D::new(f64::MIN_POSITIVE / 1e10).is_err());

        let mut grid = SpatialGrid2D::new(1.0).unwrap();
        assert!(grid.upsert(1, 0.0, 0.0));
        assert!(grid.upsert(2, 100.0, 0.0));
        // Radius overflowing i32 cell bounds must fall back to entry scan instead of returning empty.
        assert_eq!(grid.query_radius(0.0, 0.0, 3.0e9), vec![1, 2]);

        // Extreme coordinates where r^2 overflows f64::INFINITY must use hypot, avoiding INF <= INF false positives.
        let mut wide = SpatialGrid2D::new(1.0e195).unwrap();
        assert!(wide.upsert(1, 0.0, 0.0));
        assert!(wide.upsert(2, 1.0e200, 0.0));
        assert_eq!(wide.query_radius(0.0, 0.0, 1.0e160), vec![1]);

        let mut adaptive = AdaptiveSpatialIndex::new();
        assert_eq!(adaptive.rebuild(&[1, 2], &[0.0, 1.0e200], &[0.0, 0.0]).unwrap(), 2);
        let mut out = Vec::new();
        adaptive.query_radius_into(0.0, 0.0, 1.0e160, &mut out);
        assert_eq!(out, vec![1]);
        assert_eq!(adaptive.query_nearest(1.0e200, 0.0, 1.0e160), Some((2, 0.0)));
        assert_eq!(adaptive.query_nearest(0.0, 0.0, 1.0e160), Some((1, 0.0)));
    }
}
