use std::collections::HashMap;

/// Exact constants matching `src/GameServer/Bot/Travel/TownWays.js`.
pub const TOWN_WAY_ARRIVAL: f64 = 250.0;
pub const TOWN_WAY_JOIN: f64 = 4500.0;
pub const TOWN_WAY_FLOOR: f64 = 256.0;
pub const TOWN_WAY_SPUR_ENTRY: f64 = 300.0;

pub const MAX_TOWN_WAYS: usize = 32_768;
pub const MAX_POINTS_PER_ROUTE: usize = 16_384;

#[inline]
pub fn flat_dist(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    (ax - bx).hypot(ay - by)
}

#[inline]
pub fn on_floor(pz: f64, fz: f64) -> bool {
    (pz - fz).abs() <= TOWN_WAY_FLOOR
}

/// Virtual concatenation of two point slices (`out` + `spur[1..]`) with zero memory copy.
#[derive(Clone, Copy)]
struct RouteSlice<'a> {
    head: &'a [[f64; 3]],
    tail: &'a [[f64; 3]],
}

impl<'a> RouteSlice<'a> {
    #[inline]
    fn single(pts: &'a [[f64; 3]]) -> Self {
        Self { head: pts, tail: &[] }
    }

    #[inline]
    fn joined(head: &'a [[f64; 3]], tail: &'a [[f64; 3]]) -> Self {
        Self { head, tail }
    }

    #[inline]
    fn len(&self) -> usize {
        self.head.len() + self.tail.len()
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.head.is_empty() && self.tail.is_empty()
    }

    #[inline]
    fn get(&self, idx: usize) -> Option<[f64; 3]> {
        if idx < self.head.len() {
            Some(self.head[idx])
        } else {
            self.tail.get(idx - self.head.len()).copied()
        }
    }
}

/// Exact `TownWays.reachedOn(points, from, firstReach)`:
/// highest index on `from`'s floor within reach (`first_reach` for index 0, `ARRIVAL` otherwise), or `-1`.
#[inline]
fn reached_on_route(route: RouteSlice<'_>, fx: f64, fy: f64, fz: f64, first_reach: f64) -> i32 {
    let n = route.len();
    for i in (0..n).rev() {
        let Some([px, py, pz]) = route.get(i) else {
            continue;
        };
        let reach = if i == 0 {
            first_reach
        } else {
            TOWN_WAY_ARRIVAL
        };
        if on_floor(pz, fz) && flat_dist(px, py, fx, fy) <= reach {
            return i as i32;
        }
    }
    -1
}

/// Exact `TownWays.next(points, from)`:
/// next point after farthest reached point, or nearest point on floor within `JOIN`.
#[inline]
fn next_on_route(route: RouteSlice<'_>, fx: f64, fy: f64, fz: f64) -> Option<[f64; 3]> {
    let reached = reached_on_route(route, fx, fy, fz, TOWN_WAY_ARRIVAL);
    if reached >= 0 {
        return route.get((reached as usize) + 1);
    }
    let mut nearest: Option<[f64; 3]> = None;
    let mut best = TOWN_WAY_JOIN;
    for i in 0..route.len() {
        let Some(pt) = route.get(i) else {
            continue;
        };
        let d = flat_dist(pt[0], pt[1], fx, fy);
        if d <= best && on_floor(pt[2], fz) {
            best = d;
            nearest = Some(pt);
        }
    }
    nearest
}

pub fn reached_on_points(pts: &[[f64; 3]], fx: f64, fy: f64, fz: f64, first_reach: f64) -> i32 {
    reached_on_route(RouteSlice::single(pts), fx, fy, fz, first_reach)
}

pub fn next_on_points(pts: &[[f64; 3]], fx: f64, fy: f64, fz: f64) -> Option<[f64; 3]> {
    next_on_route(RouteSlice::single(pts), fx, fy, fz)
}

/// Zero-allocation flat-slice variant of `reached_on_points` with strict bounds checks.
#[allow(clippy::manual_is_multiple_of)]
pub fn reached_on_flat(
    flat: &[f64],
    fx: f64,
    fy: f64,
    fz: f64,
    first_reach: f64,
) -> Result<i32, &'static str> {
    if flat.len() % 3 != 0 {
        return Err("points_flat length must be a multiple of 3");
    }
    let n = flat.len() / 3;
    if n > MAX_POINTS_PER_ROUTE {
        return Err("route exceeds MAX_POINTS_PER_ROUTE");
    }
    for i in (0..n).rev() {
        let base = i * 3;
        let reach = if i == 0 {
            first_reach
        } else {
            TOWN_WAY_ARRIVAL
        };
        if on_floor(flat[base + 2], fz) && flat_dist(flat[base], flat[base + 1], fx, fy) <= reach {
            return Ok(i as i32);
        }
    }
    Ok(-1)
}

/// Zero-allocation flat-slice variant of `next_on_points` with strict bounds checks.
#[allow(clippy::manual_is_multiple_of)]
pub fn next_on_flat(
    flat: &[f64],
    fx: f64,
    fy: f64,
    fz: f64,
) -> Result<Option<[f64; 3]>, &'static str> {
    let reached = reached_on_flat(flat, fx, fy, fz, TOWN_WAY_ARRIVAL)?;
    let n = flat.len() / 3;
    if reached >= 0 {
        let next_idx = (reached as usize) + 1;
        if next_idx < n {
            let base = next_idx * 3;
            return Ok(Some([flat[base], flat[base + 1], flat[base + 2]]));
        }
        return Ok(None);
    }
    let mut nearest: Option<[f64; 3]> = None;
    let mut best = TOWN_WAY_JOIN;
    for i in 0..n {
        let base = i * 3;
        let d = flat_dist(flat[base], flat[base + 1], fx, fy);
        if d <= best && on_floor(flat[base + 2], fz) {
            best = d;
            nearest = Some([flat[base], flat[base + 1], flat[base + 2]]);
        }
    }
    Ok(nearest)
}

#[derive(Debug, Clone)]
struct TownSpurRecord {
    npc_id: Option<i32>,
    npc_pos: [f64; 3],
    back: Vec<[f64; 3]>,
    into: Option<Vec<[f64; 3]>>,
}

#[derive(Debug, Clone)]
struct WayRecord {
    town_id: u32,
    out: Vec<[f64; 3]>,
    back: Vec<[f64; 3]>,
    spawn_spurs: Vec<Vec<[f64; 3]>>,
}

/// Flat-buffer Rust town-way routing table (mirrors `TownWays.js` without JS heap bloat).
#[derive(Debug, Clone, Default)]
pub struct TownWayEngine {
    town_ids: HashMap<String, u32>,
    town_spurs: Vec<Vec<TownSpurRecord>>,
    town_way_indices: Vec<Vec<usize>>,
    ways: Vec<WayRecord>,
    spot_to_way: HashMap<String, usize>,
}

#[allow(clippy::manual_is_multiple_of, clippy::chunks_exact_to_as_chunks)]
fn parse_flat_xyz(flat: &[f64]) -> Result<Vec<[f64; 3]>, &'static str> {
    if flat.len() % 3 != 0 {
        return Err("flat XYZ buffer length must be a multiple of 3");
    }
    let count = flat.len() / 3;
    if count > MAX_POINTS_PER_ROUTE {
        return Err("route exceeds MAX_POINTS_PER_ROUTE");
    }
    let mut out = Vec::with_capacity(count);
    for chunk in flat.chunks_exact(3) {
        if !chunk[0].is_finite() || !chunk[1].is_finite() || !chunk[2].is_finite() {
            return Err("route coordinates must be finite");
        }
        out.push([chunk[0], chunk[1], chunk[2]]);
    }
    Ok(out)
}

impl TownWayEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.town_ids.clear();
        self.town_spurs.clear();
        self.town_way_indices.clear();
        self.ways.clear();
        self.spot_to_way.clear();
    }

    pub fn way_count(&self) -> usize {
        self.ways.len()
    }

    fn intern_town(&mut self, town_key: &str) -> u32 {
        if let Some(&id) = self.town_ids.get(town_key) {
            return id;
        }
        let id = self.town_spurs.len() as u32;
        self.town_ids.insert(town_key.to_string(), id);
        self.town_spurs.push(Vec::new());
        self.town_way_indices.push(Vec::new());
        id
    }

    /// Register one town service-NPC spur.
    ///
    /// - `into_mode`: `0` = reverse of `back`, `1` = explicit `into_flat`, `2` = none (`null`).
    pub fn add_town_spur(
        &mut self,
        town_key: &str,
        npc_id: Option<i32>,
        npc_at: Option<[f64; 3]>,
        back_flat: &[f64],
        into_mode: u8,
        into_flat: &[f64],
    ) -> Result<(), &'static str> {
        let back = parse_flat_xyz(back_flat)?;
        let into = match into_mode {
            0 => {
                let mut rev = back.clone();
                rev.reverse();
                Some(rev)
            }
            1 => {
                let pts = parse_flat_xyz(into_flat)?;
                if pts.is_empty() { None } else { Some(pts) }
            }
            2 => None,
            _ => return Err("invalid into_mode"),
        };
        let npc_pos = match npc_at {
            Some([x, y, z]) if x.is_finite() && y.is_finite() && z.is_finite() => [x, y, z],
            Some(_) => return Err("npc_at coordinates must be finite"),
            None => back.first().copied().ok_or("town spur requires back points or npc_at")?,
        };
        let tid = self.intern_town(town_key);
        self.town_spurs[tid as usize].push(TownSpurRecord {
            npc_id,
            npc_pos,
            back,
            into,
        });
        Ok(())
    }

    /// Register one hunting-spot way (outward, optional explicit back, and spawn spurs).
    /// Returns the dense `way_idx` handle for O(1) `way_point_by_idx` queries.
    ///
    /// - `has_explicit_back`: if `false`, `back` is derived as `out.reverse()`; if `true`,
    ///   `back_flat` is used verbatim (allowing empty `[]` for one-way spots).
    pub fn add_way(
        &mut self,
        spot_id: &str,
        town_key: &str,
        out_flat: &[f64],
        has_explicit_back: bool,
        back_flat: &[f64],
        spawn_spurs_flat: &[&[f64]],
    ) -> Result<u32, &'static str> {
        if self.ways.len() >= MAX_TOWN_WAYS {
            return Err("TownWayEngine exceeds MAX_TOWN_WAYS");
        }
        let out = parse_flat_xyz(out_flat)?;
        if out.len() < 2 {
            return Err("way out route requires at least 2 points");
        }
        let back = if has_explicit_back {
            parse_flat_xyz(back_flat)?
        } else {
            let mut rev = out.clone();
            rev.reverse();
            rev
        };
        let mut spawn_spurs = Vec::with_capacity(spawn_spurs_flat.len());
        for spur in spawn_spurs_flat {
            spawn_spurs.push(parse_flat_xyz(spur)?);
        }
        let tid = self.intern_town(town_key);
        let idx = self.ways.len();
        self.ways.push(WayRecord {
            town_id: tid,
            out,
            back,
            spawn_spurs,
        });
        self.town_way_indices[tid as usize].push(idx);
        self.spot_to_way.insert(spot_id.to_string(), idx);
        Ok(idx as u32)
    }

    pub fn lookup_way_idx(&self, spot_id: &str) -> Option<u32> {
        self.spot_to_way.get(spot_id).map(|&idx| idx as u32)
    }

    fn resolve_into_route<'a>(&'a self, way: &'a WayRecord, to: Option<[f64; 3]>) -> RouteSlice<'a> {
        if let Some([tx, ty, tz]) = to {
            if let Some(spurs) = self.town_spurs.get(way.town_id as usize) {
                for spur in spurs {
                    if let Some(into) = &spur.into {
                        if flat_dist(spur.npc_pos[0], spur.npc_pos[1], tx, ty) <= TOWN_WAY_SPUR_ENTRY
                            && on_floor(spur.npc_pos[2], tz)
                        {
                            let tail = if into.len() > 1 { &into[1..] } else { &[] };
                            return RouteSlice::joined(&way.out, tail);
                        }
                    }
                }
            }
        }
        RouteSlice::single(&way.out)
    }

    /// Exact `TownWays.wayPoint(way, from, outward, inTown, to)` by dense `way_idx`.
    #[allow(clippy::too_many_arguments)]
    pub fn way_point_by_idx(
        &self,
        way_idx: usize,
        fx: f64,
        fy: f64,
        fz: f64,
        outward: bool,
        in_town: bool,
        to: Option<[f64; 3]>,
    ) -> Option<[f64; 3]> {
        let way = self.ways.get(way_idx)?;
        let points = if outward {
            self.resolve_into_route(way, to)
        } else {
            RouteSlice::single(&way.back)
        };
        if points.is_empty() {
            return None;
        }
        if reached_on_route(points, fx, fy, fz, TOWN_WAY_ARRIVAL) >= 0 {
            return next_on_route(points, fx, fy, fz);
        }
        let entry = if outward || in_town {
            TOWN_WAY_SPUR_ENTRY
        } else {
            -1.0
        };
        if outward {
            for spur in &way.spawn_spurs {
                if reached_on_route(RouteSlice::single(spur), fx, fy, fz, entry) == 0 {
                    return spur.get(1).copied().or_else(|| next_on_route(points, fx, fy, fz));
                }
            }
            for spur in &way.spawn_spurs {
                let reached = reached_on_route(RouteSlice::single(spur), fx, fy, fz, entry);
                if reached >= 0 {
                    return spur
                        .get((reached as usize) + 1)
                        .copied()
                        .or_else(|| next_on_route(points, fx, fy, fz));
                }
            }
        } else if let Some(spurs) = self.town_spurs.get(way.town_id as usize) {
            for spur in spurs {
                let reached = reached_on_route(RouteSlice::single(&spur.back), fx, fy, fz, entry);
                if reached >= 0 {
                    return spur
                        .back
                        .get((reached as usize) + 1)
                        .copied()
                        .or_else(|| next_on_route(points, fx, fy, fz));
                }
            }
        }
        next_on_route(points, fx, fy, fz)
    }

    /// Exact `TownWays.serviceRoute(townName, from, npc)` over flat Rust waypoint slices.
    #[allow(clippy::too_many_arguments)]
    pub fn service_route(
        &self,
        town_key: &str,
        fx: f64,
        fy: f64,
        fz: f64,
        npc_id: i32,
        npc_x: f64,
        npc_y: f64,
        npc_z: f64,
    ) -> Option<Vec<f64>> {
        if !fx.is_finite()
            || !fy.is_finite()
            || !fz.is_finite()
            || !npc_x.is_finite()
            || !npc_y.is_finite()
            || !npc_z.is_finite()
        {
            return None;
        }
        let &tid = self.town_ids.get(town_key)?;
        let spurs = self.town_spurs.get(tid as usize)?;
        let spur = spurs.iter().find(|row| {
            row.npc_id == Some(npc_id)
                && row.into.is_some()
                && flat_dist(row.npc_pos[0], row.npc_pos[1], npc_x, npc_y) <= TOWN_WAY_SPUR_ENTRY
                && on_floor(row.npc_pos[2], npc_z)
        })?;
        let into = spur.into.as_deref()?;

        let mut best = f64::INFINITY;
        // None => spur.into itself; Some(way_idx) => self.ways[way_idx].out
        let mut best_route: Option<Option<usize>> = None;
        let mut best_start = 0usize;

        let mut consider = |pts: &[[f64; 3]], tag: Option<usize>| {
            for (i, &[px, py, pz]) in pts.iter().enumerate() {
                let dx = px - fx;
                let dy = py - fy;
                let dz = pz - fz;
                let dist = dx.hypot(dy).hypot(dz);
                if dist < best {
                    best = dist;
                    best_route = Some(tag);
                    best_start = i;
                }
            }
        };

        consider(into, None);
        if let Some(way_indices) = self.town_way_indices.get(tid as usize) {
            for &way_idx in way_indices {
                let out = &self.ways[way_idx].out;
                if out.len() >= 2 {
                    consider(out, Some(way_idx));
                }
            }
        }

        let chosen = best_route?;
        let mut result = Vec::new();
        match chosen {
            None => {
                result.reserve((into.len() - best_start) * 3);
                for pt in &into[best_start..] {
                    result.extend_from_slice(pt);
                }
            }
            Some(way_idx) => {
                let out = &self.ways[way_idx].out;
                let tail = if into.len() > 1 { &into[1..] } else { &[] };
                result.reserve(((out.len() - best_start) + tail.len()) * 3);
                for pt in &out[best_start..] {
                    result.extend_from_slice(pt);
                }
                for pt in tail {
                    result.extend_from_slice(pt);
                }
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(pts: &[[f64; 3]]) -> Vec<f64> {
        let mut out = Vec::with_capacity(pts.len() * 3);
        for p in pts {
            out.extend_from_slice(p);
        }
        out
    }

    #[test]
    fn town_way_engine_matches_hairpin_spurs_and_service_route() {
        let out = [
            [0.0, 0.0, 0.0],
            [500.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [1500.0, 0.0, 0.0],
            [2000.0, 0.0, 0.0],
            [2000.0, 500.0, 0.0],
            [1500.0, 500.0, 0.0],
            [1000.0, 90.0, 0.0],
            [500.0, 900.0, 0.0],
            [0.0, 1400.0, 0.0],
        ];
        let npc_spur = [[0.0, 6400.0, 0.0], [0.0, 5900.0, 0.0], [0.0, 1400.0, 0.0]];
        let spawn_spur = [[-3000.0, -800.0, 0.0], [-1500.0, -400.0, 0.0], [0.0, 0.0, 0.0]];
        let second_spur = [[-1500.0, -300.0, 0.0], [-1000.0, -100.0, 0.0], [0.0, 0.0, 0.0]];

        let mut engine = TownWayEngine::new();
        engine
            .add_town_spur("hunters_village", Some(7301), None, &flat(&npc_spur), 0, &[])
            .unwrap();
        let out_f = flat(&out);
        let sp1 = flat(&spawn_spur);
        let sp2 = flat(&second_spur);
        let way_a = engine
            .add_way("a", "hunters_village", &out_f, false, &[], &[&sp1])
            .unwrap() as usize;
        let way_d = engine
            .add_way("d", "hunters_village", &out_f, false, &[], &[&sp1, &sp2])
            .unwrap() as usize;
        let way_e = engine
            .add_way("e", "hunters_village", &out_f, true, &[], &[])
            .unwrap() as usize;

        // Hairpin: at point 7 (1000, 90) goes forward to point 8 (500, 900), never back to 3.
        assert_eq!(next_on_points(&out, 1000.0, 90.0, 0.0), Some([500.0, 900.0, 0.0]));
        // Town NPC spur back: taken in town, ignored outside town.
        assert_eq!(engine.way_point_by_idx(way_a, 0.0, 6680.0, 0.0, false, true, None), Some([0.0, 5900.0, 0.0]));
        assert_eq!(engine.way_point_by_idx(way_a, 0.0, 6680.0, 0.0, false, false, None), None);
        // Walk in to NPC continues along inbound spur.
        assert_eq!(
            engine.way_point_by_idx(way_a, 0.0, 1400.0, 0.0, true, false, Some([100.0, 6450.0, 0.0])),
            Some([0.0, 5900.0, 0.0])
        );
        // Spawn spur start priority.
        assert_eq!(engine.way_point_by_idx(way_d, -1500.0, -300.0, 0.0, true, false, None), Some([-1000.0, -100.0, 0.0]));
        assert_eq!(engine.way_point_by_idx(way_d, -1600.0, -600.0, 0.0, true, false, None), Some([0.0, 0.0, 0.0]));
        // One-way spot (empty back) yields None on walk back.
        assert_eq!(engine.way_point_by_idx(way_e, 0.0, 6680.0, 0.0, false, true, None), None);
        // Service route joins closest point on way and continues along inbound spur.
        let sr = engine
            .service_route("hunters_village", 1500.0, 10.0, 0.0, 7301, 0.0, 6400.0, 0.0)
            .expect("service route found");
        assert_eq!(&sr[0..3], &[1500.0, 0.0, 0.0]);
        assert_eq!(&sr[sr.len() - 3..], &[0.0, 6400.0, 0.0]);
    }
}
