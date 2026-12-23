//! Pure-safe Rust domain kernels and static C4 catalogs for:
//! - `TownWays` (`TownWayEngine`, `reached_on_flat`, `next_on_flat`, `way_point_slice`, `at_start`, `leads_closer`)
//! - `TravelRoutes` (C4 towns/regions, C4 gatekeeper teleports, Floyd-Warshall route table, `teleport_points`, `between`)
//! - `TownGateCatalog` (C4 physical town gates, `gates_for`, `is_gate_point`, `best_gate_idx`)
//! - `TownNavigation` (`nav_hash`, `nav_key_of`, `TownNavCache`, `adapt_raw`)
//! - `TownTraffic` (`TownTrafficEngine` spatial grid, neighbor scan, blocker steer planner, budget/metrics)

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

// ============================================================================
// 1. TownWays
// ============================================================================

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

#[inline]
pub fn at_start(sx: f64, sy: f64, sz: f64, tx: f64, ty: f64, tz: f64) -> bool {
    flat_dist(tx, ty, sx, sy) <= TOWN_WAY_ARRIVAL && on_floor(sz, tz)
}

#[inline]
pub fn leads_closer(fx: f64, fy: f64, tx: f64, ty: f64, ex: f64, ey: f64) -> bool {
    flat_dist(fx, fy, tx, ty) > flat_dist(ex, ey, tx, ty)
}

/// Virtual concatenation of two point slices (`out` + `spur[1..]`) with zero copy.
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

#[inline]
fn reached_on_route(route: RouteSlice<'_>, fx: f64, fy: f64, fz: f64, first_reach: f64) -> i32 {
    let n = route.len();
    for i in (0..n).rev() {
        let Some([px, py, pz]) = route.get(i) else {
            continue;
        };
        let reach = if i == 0 { first_reach } else { TOWN_WAY_ARRIVAL };
        if on_floor(pz, fz) && flat_dist(px, py, fx, fy) <= reach {
            return i as i32;
        }
    }
    -1
}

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
        let reach = if i == 0 { first_reach } else { TOWN_WAY_ARRIVAL };
        if on_floor(flat[base + 2], fz) && flat_dist(flat[base], flat[base + 1], fx, fy) <= reach {
            return Ok(i as i32);
        }
    }
    Ok(-1)
}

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

#[allow(clippy::manual_is_multiple_of)]
pub fn pick_into_idx(
    npcs_flat: &[f64],
    has_into: &[u8],
    tx: f64,
    ty: f64,
    tz: f64,
) -> Result<i32, &'static str> {
    if npcs_flat.len() % 3 != 0 {
        return Err("npcs_flat length must be a multiple of 3");
    }
    let n = npcs_flat.len() / 3;
    if has_into.len() != n {
        return Err("has_into length must match npcs count");
    }
    for i in 0..n {
        if has_into[i] == 0 {
            continue;
        }
        let base = i * 3;
        if flat_dist(npcs_flat[base], npcs_flat[base + 1], tx, ty) <= TOWN_WAY_SPUR_ENTRY
            && on_floor(npcs_flat[base + 2], tz)
        {
            return Ok(i as i32);
        }
    }
    Ok(-1)
}

#[allow(clippy::too_many_arguments)]
pub fn way_point_slice(
    points_flat: &[f64],
    spurs_flat: &[f64],
    spur_lengths: &[u32],
    fx: f64,
    fy: f64,
    fz: f64,
    outward: bool,
    in_town: bool,
) -> Result<Option<[f64; 3]>, &'static str> {
    let points = parse_flat_xyz_unbounded(points_flat)?;
    if points.is_empty() {
        return Ok(None);
    }
    let spurs = parse_packed_spurs(spurs_flat, spur_lengths)?;
    if reached_on_route(RouteSlice::single(&points), fx, fy, fz, TOWN_WAY_ARRIVAL) >= 0 {
        return Ok(next_on_route(RouteSlice::single(&points), fx, fy, fz));
    }
    let entry = if outward || in_town {
        TOWN_WAY_SPUR_ENTRY
    } else {
        -1.0
    };
    if outward {
        for spur in &spurs {
            if reached_on_route(RouteSlice::single(spur), fx, fy, fz, entry) == 0 {
                return Ok(spur
                    .get(1)
                    .copied()
                    .or_else(|| next_on_route(RouteSlice::single(&points), fx, fy, fz)));
            }
        }
    }
    for spur in &spurs {
        let reached = reached_on_route(RouteSlice::single(spur), fx, fy, fz, entry);
        if reached >= 0 {
            return Ok(spur
                .get((reached as usize) + 1)
                .copied()
                .or_else(|| next_on_route(RouteSlice::single(&points), fx, fy, fz)));
        }
    }
    Ok(next_on_route(RouteSlice::single(&points), fx, fy, fz))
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

#[derive(Debug, Clone, Default)]
pub struct TownWayEngine {
    town_ids: HashMap<String, u32>,
    town_spurs: Vec<Vec<TownSpurRecord>>,
    town_way_indices: Vec<Vec<usize>>,
    ways: Vec<WayRecord>,
    spot_to_way: HashMap<String, usize>,
}

#[allow(clippy::manual_is_multiple_of, clippy::chunks_exact_to_as_chunks)]
fn parse_flat_xyz_unbounded(flat: &[f64]) -> Result<Vec<[f64; 3]>, &'static str> {
    if flat.len() % 3 != 0 {
        return Err("flat XYZ buffer length must be a multiple of 3");
    }
    let count = flat.len() / 3;
    if count > MAX_POINTS_PER_ROUTE {
        return Err("route exceeds MAX_POINTS_PER_ROUTE");
    }
    let mut out = Vec::with_capacity(count);
    for chunk in flat.chunks_exact(3) {
        out.push([chunk[0], chunk[1], chunk[2]]);
    }
    Ok(out)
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

fn parse_packed_spurs(
    spurs_flat: &[f64],
    spur_lengths: &[u32],
) -> Result<Vec<Vec<[f64; 3]>>, &'static str> {
    let mut offset = 0usize;
    let mut out = Vec::with_capacity(spur_lengths.len());
    for &len in spur_lengths {
        let len_usize = len as usize;
        let end = offset
            .checked_add(len_usize)
            .ok_or("spur_lengths overflow")?;
        if end > spurs_flat.len() {
            return Err("spur_lengths exceeds spurs_flat length");
        }
        out.push(parse_flat_xyz_unbounded(&spurs_flat[offset..end])?);
        offset = end;
    }
    if offset != spurs_flat.len() {
        return Err("spur_lengths sum must equal spurs_flat length");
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
            None => back
                .first()
                .copied()
                .ok_or("town spur requires back points or npc_at")?,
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

    pub fn add_way(
        &mut self,
        spot_id: &str,
        town_key: &str,
        out_flat: &[f64],
        has_explicit_back: bool,
        back_flat: &[f64],
        spurs_flat: &[f64],
        spur_lengths: &[u32],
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
        let mut offset = 0usize;
        let mut spawn_spurs = Vec::with_capacity(spur_lengths.len());
        for &len in spur_lengths {
            let len_usize = len as usize;
            let end = offset
                .checked_add(len_usize)
                .ok_or("spur_lengths overflow")?;
            if end > spurs_flat.len() {
                return Err("spur_lengths exceeds spurs_flat length");
            }
            spawn_spurs.push(parse_flat_xyz(&spurs_flat[offset..end])?);
            offset = end;
        }
        if offset != spurs_flat.len() {
            return Err("spur_lengths sum must equal spurs_flat length");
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

    pub fn way_into_idx(&self, way_idx: usize, to: Option<[f64; 3]>) -> i32 {
        let Some(way) = self.ways.get(way_idx) else {
            return -1;
        };
        let Some([tx, ty, tz]) = to else {
            return -1;
        };
        let Some(spurs) = self.town_spurs.get(way.town_id as usize) else {
            return -1;
        };
        for (i, spur) in spurs.iter().enumerate() {
            if spur.into.is_some()
                && flat_dist(spur.npc_pos[0], spur.npc_pos[1], tx, ty) <= TOWN_WAY_SPUR_ENTRY
                && on_floor(spur.npc_pos[2], tz)
            {
                return i as i32;
            }
        }
        -1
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
        let mut best_route: Option<Option<usize>> = None;
        let mut best_start = 0usize;

        let mut consider = |pts: &[[f64; 3]], tag: Option<usize>| {
            for (i, &[px, py, pz]) in pts.iter().enumerate() {
                let dist = (px - fx).hypot(py - fy).hypot(pz - fz);
                if dist.is_finite() && dist < best {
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

// ============================================================================
// 2. TravelRoutes (static C4 towns, regions, gatekeeper teleports, Floyd-Warshall)
// ============================================================================

pub const TOWN_LANDING_RADIUS: f64 = 3000.0;

#[derive(Debug, Clone, Copy)]
pub struct TownSpec {
    pub key: &'static str,
    pub name: &'static str,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub respawn_idx: Option<usize>,
    pub walked_from_idx: Option<usize>,
}

// Order matches TownRespawn.js TOWNS object key insertion order.
pub const TOWNS: [TownSpec; 16] = [
    TownSpec { key: "aden_town", name: "Aden", loc_x: 146737.0, loc_y: 25807.0, loc_z: -2008.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "de_village", name: "Dark Elven Village", loc_x: 9670.0, loc_y: 15537.0, loc_z: -4576.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "dion_town", name: "Dion", loc_x: 15631.0, loc_y: 142885.0, loc_z: -2704.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "dwarven_village", name: "Dwarven Village", loc_x: 115072.0, loc_y: -178176.0, loc_z: -880.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "elven_village", name: "Elven Village", loc_x: 46926.0, loc_y: 51511.0, loc_z: -2976.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "floran_village", name: "Floran Village", loc_x: 17144.0, loc_y: 170156.0, loc_z: -3504.0, respawn_idx: Some(2), walked_from_idx: Some(2) },
    TownSpec { key: "giran_town", name: "Giran", loc_x: 83396.0, loc_y: 147904.0, loc_z: -3400.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "gludin_village", name: "Gludin", loc_x: -80752.0, loc_y: 149776.0, loc_z: -3040.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "gludio_town", name: "Gludio", loc_x: -12736.0, loc_y: 122816.0, loc_z: -3112.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "goddard_town", name: "Goddard", loc_x: 147966.0, loc_y: -55228.0, loc_z: -2728.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "hunters_village", name: "Hunter's Village", loc_x: 117129.0, loc_y: 76917.0, loc_z: -2688.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "innadril_town", name: "Heine", loc_x: 111386.0, loc_y: 219413.0, loc_z: -3544.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "orc_village", name: "Orc Village", loc_x: -45264.0, loc_y: -112512.0, loc_z: -256.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "oren_town", name: "Oren", loc_x: 82992.0, loc_y: 53171.0, loc_z: -1496.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "rune_town", name: "Rune", loc_x: 43824.0, loc_y: -47664.0, loc_z: -792.0, respawn_idx: None, walked_from_idx: None },
    TownSpec { key: "ti_village", name: "Talking Island", loc_x: -84108.0, loc_y: 244604.0, loc_z: -3728.0, respawn_idx: None, walked_from_idx: None },
];

pub fn town_idx_by_key(key: &str) -> Option<usize> {
    TOWNS.iter().position(|t| t.key == key)
}

pub fn town_key_by_name(name: &str) -> Option<&'static str> {
    TOWNS.iter().find(|t| t.name == name).map(|t| t.key)
}

const RESPAWN_ZONE_OREN: &[[f64; 2]] = &[
    [117258.0, -17696.0], [111573.0, -6727.0], [104357.0, -204.0],
    [98363.0, -186.0], [98372.0, -24720.0],
];
const RESPAWN_ZONE_GODDARD: &[[f64; 2]] = &[
    [97820.0, -33007.0], [130600.0, -33101.0], [131029.0, -19205.0],
    [114478.0, -17118.0], [113183.0, -18971.0], [97723.0, -24594.0],
];
const RESPAWN_ZONE_ADEN: &[[f64; 2]] = &[
    [130704.0, -21362.0], [130886.0, -209.0], [112747.0, -173.0],
    [108637.0, -3399.0], [115372.0, -13695.0],
];

// Order matches TownRespawn.js RESPAWN_ZONES.
const RESPAWN_ZONES: [(usize, &[[f64; 2]]); 3] = [
    (13, RESPAWN_ZONE_OREN),
    (9, RESPAWN_ZONE_GODDARD),
    (0, RESPAWN_ZONE_ADEN),
];

// (map_x, map_y, town_idx) matching TownRespawn.js REGION_GROUPS (note 19_16 appears in orc_village then rune_town;
// JS Object.fromEntries keeps the later rune_town entry).
const REGION_CELLS: &[(i32, i32, usize)] = &[
    // aden_town (0)
    (23, 18, 0), (24, 17, 0), (24, 18, 0), (25, 17, 0), (25, 18, 0), (25, 19, 0), (24, 19, 0),
    // de_village (1)
    (20, 18, 1), (19, 18, 1), (19, 19, 1), (18, 19, 1), (18, 18, 1), (18, 20, 1), (17, 19, 1),
    // dion_town (2)
    (18, 10, 2), (20, 21, 2), (20, 22, 2), (21, 21, 2), (21, 22, 2),
    // dwarven_village (3)
    (23, 10, 3), (23, 11, 3), (23, 12, 3), (24, 10, 3), (24, 11, 3), (24, 12, 3), (25, 10, 3), (25, 11, 3), (25, 12, 3),
    // elven_village (4)
    (21, 19, 4), (21, 20, 4), (20, 19, 4), (20, 20, 4),
    // floran_village (5)
    (20, 23, 5),
    // giran_town (6)
    (21, 23, 6), (22, 21, 6), (22, 22, 6), (23, 21, 6), (23, 22, 6), (24, 21, 6), (25, 21, 6), (20, 24, 6), (21, 24, 6), (21, 25, 6),
    // gludin_village (7)
    (16, 20, 7), (16, 21, 7), (16, 22, 7), (17, 20, 7), (17, 21, 7), (17, 22, 7), (17, 23, 7), (18, 22, 7), (18, 23, 7), (18, 24, 7), (19, 24, 7),
    // gludio_town (8)
    (19, 20, 8), (18, 21, 8), (19, 21, 8), (19, 22, 8), (19, 23, 8), (19, 26, 8), (20, 26, 8),
    // goddard_town (9)
    (23, 16, 9), (24, 14, 9), (24, 15, 9), (24, 16, 9), (25, 14, 9), (25, 15, 9), (25, 16, 9), (26, 14, 9),
    // hunters_village (10)
    (20, 10, 10), (23, 20, 10), (23, 19, 10), (24, 20, 10), (25, 20, 10),
    // innadril_town (11)
    (22, 23, 11), (22, 24, 11), (22, 25, 11), (23, 23, 11), (23, 24, 11), (23, 25, 11), (24, 23, 11),
    // orc_village (12) (19_16 overridden below by rune_town as in JS Object.fromEntries)
    (18, 14, 12), (19, 13, 12), (19, 14, 12), (19, 15, 12), (20, 13, 12), (20, 14, 12), (20, 15, 12), (16, 10, 12),
    // oren_town (13)
    (19, 10, 13), (21, 18, 13), (22, 20, 13), (22, 19, 13), (22, 18, 13), (22, 17, 13), (23, 17, 13),
    // rune_town (14)
    (21, 15, 14), (21, 16, 14), (21, 17, 14), (22, 15, 14), (22, 16, 14), (23, 15, 14), (16, 11, 14), (17, 10, 14), (17, 11, 14), (19, 17, 14), (20, 16, 14), (20, 17, 14), (19, 16, 14), (15, 10, 14), (15, 11, 14), (15, 12, 14),
    // ti_village (15)
    (15, 23, 15), (15, 24, 15), (15, 25, 15), (16, 23, 15), (16, 24, 15), (16, 25, 15), (17, 24, 15), (17, 25, 15), (18, 25, 15),
];

#[inline]
fn js_to_int32(x: f64) -> i32 {
    if !x.is_finite() || x == 0.0 {
        return 0;
    }
    let m = x.trunc().rem_euclid(4294967296.0);
    (m as u32) as i32
}

fn is_inside_polygon(loc_x: f64, loc_y: f64, points: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = points.len();
    if n == 0 {
        return false;
    }
    let mut prev = n - 1;
    for (idx, &[x, y]) in points.iter().enumerate() {
        let [px, py] = points[prev];
        let crosses = (y > loc_y) != (py > loc_y);
        if crosses && loc_x < ((px - x) * (loc_y - y)) / (py - y) + x {
            inside = !inside;
        }
        prev = idx;
    }
    inside
}

pub fn get_region_group(loc_x: f64, loc_y: f64, loc_z: f64) -> Option<usize> {
    let map_x = (js_to_int32(loc_x) >> 15) + 20;
    let map_y = (js_to_int32(loc_y) >> 15) + 18;
    // Dungeon override: Elven Ruins (21_25, belowZ: -3790 -> ti_village = 15)
    if map_x == 21 && map_y == 25 && loc_z.is_finite() && loc_z < -3790.0 {
        return Some(15);
    }
    for &(town_idx, poly) in &RESPAWN_ZONES {
        if is_inside_polygon(loc_x, loc_y, poly) {
            return Some(town_idx);
        }
    }
    for &(cx, cy, town_idx) in REGION_CELLS {
        if cx == map_x && cy == map_y {
            return Some(town_idx);
        }
    }
    None
}

pub fn get_closest_town_idx(loc_x: f64, loc_y: f64, loc_z: f64) -> usize {
    if let Some(idx) = get_region_group(loc_x, loc_y, loc_z) {
        return idx;
    }
    let mut best_idx = 0usize;
    let mut best_dist = (TOWNS[0].loc_x - loc_x).powi(2) + (TOWNS[0].loc_y - loc_y).powi(2);
    for (idx, town) in TOWNS.iter().enumerate().skip(1) {
        let d = (town.loc_x - loc_x).powi(2) + (town.loc_y - loc_y).powi(2);
        if d < best_dist {
            best_dist = d;
            best_idx = idx;
        }
    }
    best_idx
}

pub fn landing_town_idx(loc_x: f64, loc_y: f64, loc_z: f64) -> usize {
    let closest = get_closest_town_idx(loc_x, loc_y, loc_z);
    TOWNS[closest].respawn_idx.unwrap_or(closest)
}

pub const GATEKEEPER_TOWNS: &[(u32, &str)] = &[
    (7006, "ti_village"),
    (7059, "dion_town"),
    (7080, "giran_town"),
    (7134, "de_village"),
    (7146, "elven_village"),
    (7177, "oren_town"),
    (7233, "hunters_village"),
    (7256, "gludio_town"),
    (7320, "gludin_village"),
    (7540, "dwarven_village"),
    (7576, "orc_village"),
    (7848, "aden_town"),
    (7899, "innadril_town"),
    (8275, "goddard_town"),
    (8320, "rune_town"),
];

#[derive(Debug, Clone, Copy)]
struct GatekeeperDest {
    id: u32,
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
    price: u32,
}

const DESTINATIONS: &[GatekeeperDest] = &[
    GatekeeperDest { id: 1, loc_x: -80826.0, loc_y: 149775.0, loc_z: -3043.0, price: 6400 },
    GatekeeperDest { id: 2, loc_x: -12672.0, loc_y: 122776.0, loc_z: -3116.0, price: 3700 },
    GatekeeperDest { id: 3, loc_x: 46934.0, loc_y: 51467.0, loc_z: -2977.0, price: 3700 },
    GatekeeperDest { id: 4, loc_x: 9745.0, loc_y: 15606.0, loc_z: -4574.0, price: 3700 },
    GatekeeperDest { id: 5, loc_x: -80826.0, loc_y: 149775.0, loc_z: -3043.0, price: 2900 },
    GatekeeperDest { id: 6, loc_x: 15670.0, loc_y: 142983.0, loc_z: -2705.0, price: 4100 },
    GatekeeperDest { id: 7, loc_x: -44836.0, loc_y: -112524.0, loc_z: -235.0, price: 6000 },
    GatekeeperDest { id: 8, loc_x: 115113.0, loc_y: -178212.0, loc_z: -901.0, price: 6000 },
    GatekeeperDest { id: 9, loc_x: -84318.0, loc_y: 244579.0, loc_z: -3730.0, price: 18000 },
    GatekeeperDest { id: 10, loc_x: 46934.0, loc_y: 51467.0, loc_z: -2977.0, price: 6400 },
    GatekeeperDest { id: 11, loc_x: 9745.0, loc_y: 15606.0, loc_z: -4574.0, price: 6400 },
    GatekeeperDest { id: 12, loc_x: -12672.0, loc_y: 122776.0, loc_z: -3116.0, price: 2900 },
    GatekeeperDest { id: 13, loc_x: -16730.0, loc_y: 209417.0, loc_z: -3664.0, price: 2400 },
    GatekeeperDest { id: 14, loc_x: -12672.0, loc_y: 122776.0, loc_z: -3116.0, price: 4300 },
    GatekeeperDest { id: 15, loc_x: -80826.0, loc_y: 149775.0, loc_z: -3043.0, price: 18000 },
    GatekeeperDest { id: 16, loc_x: -80826.0, loc_y: 149775.0, loc_z: -3043.0, price: 3000 },
    GatekeeperDest { id: 17, loc_x: 169008.0, loc_y: -208272.0, loc_z: -3504.0, price: 700 },
    GatekeeperDest { id: 18, loc_x: -12672.0, loc_y: 122776.0, loc_z: -3116.0, price: 4100 },
    GatekeeperDest { id: 19, loc_x: 83400.0, loc_y: 147943.0, loc_z: -3404.0, price: 8100 },
    GatekeeperDest { id: 20, loc_x: 47942.0, loc_y: 186764.0, loc_z: -3485.0, price: 6500 },
    GatekeeperDest { id: 25, loc_x: 15670.0, loc_y: 142983.0, loc_z: -2705.0, price: 8100 },
    GatekeeperDest { id: 26, loc_x: 82956.0, loc_y: 53162.0, loc_z: -1495.0, price: 11000 },
    GatekeeperDest { id: 27, loc_x: 117088.0, loc_y: 76931.0, loc_z: -2696.0, price: 9400 },
    GatekeeperDest { id: 28, loc_x: 105918.0, loc_y: 109759.0, loc_z: -3207.0, price: 5300 },
    GatekeeperDest { id: 39, loc_x: 85348.0, loc_y: 16142.0, loc_z: -3699.0, price: 12000 },
    GatekeeperDest { id: 40, loc_x: 82956.0, loc_y: 53162.0, loc_z: -1495.0, price: 13000 },
    GatekeeperDest { id: 41, loc_x: 117088.0, loc_y: 76931.0, loc_z: -2696.0, price: 11000 },
    GatekeeperDest { id: 42, loc_x: 83400.0, loc_y: 147943.0, loc_z: -3404.0, price: 9400 },
    GatekeeperDest { id: 43, loc_x: 82956.0, loc_y: 53162.0, loc_z: -1495.0, price: 4900 },
    GatekeeperDest { id: 44, loc_x: 85348.0, loc_y: 16142.0, loc_z: -3699.0, price: 8200 },
    GatekeeperDest { id: 45, loc_x: 105918.0, loc_y: 109759.0, loc_z: -3207.0, price: 4100 },
    GatekeeperDest { id: 46, loc_x: 146783.0, loc_y: 25808.0, loc_z: -2008.0, price: 11000 },
    GatekeeperDest { id: 47, loc_x: 83400.0, loc_y: 147943.0, loc_z: -3404.0, price: 11000 },
    GatekeeperDest { id: 48, loc_x: 85348.0, loc_y: 16142.0, loc_z: -3699.0, price: 4400 },
    GatekeeperDest { id: 49, loc_x: 117088.0, loc_y: 76931.0, loc_z: -2696.0, price: 4900 },
    GatekeeperDest { id: 50, loc_x: 105918.0, loc_y: 109759.0, loc_z: -3207.0, price: 7300 },
    GatekeeperDest { id: 51, loc_x: 146783.0, loc_y: 25808.0, loc_z: -2008.0, price: 13000 },
    GatekeeperDest { id: 59, loc_x: 83400.0, loc_y: 147943.0, loc_z: -3404.0, price: 9200 },
    GatekeeperDest { id: 60, loc_x: 47942.0, loc_y: 186764.0, loc_z: -3485.0, price: 8500 },
    GatekeeperDest { id: 65, loc_x: 15670.0, loc_y: 142983.0, loc_z: -2705.0, price: 9800 },
    GatekeeperDest { id: 66, loc_x: 94021.0, loc_y: 179973.0, loc_z: -3019.0, price: 2400 },
    GatekeeperDest { id: 67, loc_x: 73350.0, loc_y: 221370.0, loc_z: -3556.0, price: 2400 },
    GatekeeperDest { id: 68, loc_x: 114481.0, loc_y: 193033.0, loc_z: -3759.0, price: 3500 },
    GatekeeperDest { id: 69, loc_x: 122881.0, loc_y: 110792.0, loc_z: -3722.0, price: 6400 },
    GatekeeperDest { id: 70, loc_x: 111409.0, loc_y: 219364.0, loc_z: -3545.0, price: 9200 },
    GatekeeperDest { id: 71, loc_x: -25472.0, loc_y: 77728.0, loc_z: -3440.0, price: 15500 },
    GatekeeperDest { id: 72, loc_x: -55385.0, loc_y: 78667.0, loc_z: -3012.0, price: 18600 },
    GatekeeperDest { id: 73, loc_x: 79296.0, loc_y: 209584.0, loc_z: -3704.0, price: 9800 },
    GatekeeperDest { id: 74, loc_x: -23165.0, loc_y: 13827.0, loc_z: -3172.0, price: 20400 },
    GatekeeperDest { id: 76, loc_x: 146440.0, loc_y: 46723.0, loc_z: -3432.0, price: 4100 },
    GatekeeperDest { id: 77, loc_x: -25472.0, loc_y: 77728.0, loc_z: -3440.0, price: 35000 },
    GatekeeperDest { id: 78, loc_x: -55385.0, loc_y: 78667.0, loc_z: -3012.0, price: 41000 },
    GatekeeperDest { id: 79, loc_x: 79296.0, loc_y: 209584.0, loc_z: -3704.0, price: 39000 },
    GatekeeperDest { id: 80, loc_x: -23165.0, loc_y: 13827.0, loc_z: -3172.0, price: 33000 },
    GatekeeperDest { id: 81, loc_x: 159455.0, loc_y: -12931.0, loc_z: -2872.0, price: 1400 },
    GatekeeperDest { id: 82, loc_x: 185319.0, loc_y: 20218.0, loc_z: -3264.0, price: 1400 },
    GatekeeperDest { id: 83, loc_x: 163341.0, loc_y: 91374.0, loc_z: -3320.0, price: 2400 },
    GatekeeperDest { id: 84, loc_x: 167285.0, loc_y: 37109.0, loc_z: -4008.0, price: 840 },
    GatekeeperDest { id: 85, loc_x: 111409.0, loc_y: 219364.0, loc_z: -3545.0, price: 9800 },
    GatekeeperDest { id: 86, loc_x: 46467.0, loc_y: 126885.0, loc_z: -3720.0, price: 1900 },
    GatekeeperDest { id: 87, loc_x: 20505.0, loc_y: 189036.0, loc_z: -3344.0, price: 2500 },
    GatekeeperDest { id: 88, loc_x: -23789.0, loc_y: 169683.0, loc_z: -3424.0, price: 1000 },
    GatekeeperDest { id: 89, loc_x: -16730.0, loc_y: 209417.0, loc_z: -3664.0, price: 2400 },
    GatekeeperDest { id: 90, loc_x: -46932.0, loc_y: 140883.0, loc_z: -2936.0, price: 900 },
    GatekeeperDest { id: 91, loc_x: -70387.0, loc_y: 115501.0, loc_z: -3472.0, price: 1000 },
    GatekeeperDest { id: 92, loc_x: -45210.0, loc_y: 202654.0, loc_z: -3592.0, price: 1700 },
    GatekeeperDest { id: 93, loc_x: -8804.0, loc_y: -114748.0, loc_z: -3088.0, price: 410 },
    GatekeeperDest { id: 94, loc_x: -4190.0, loc_y: -80040.0, loc_z: -2696.0, price: 620 },
    GatekeeperDest { id: 96, loc_x: 7603.0, loc_y: -138871.0, loc_z: -920.0, price: 720 },
    GatekeeperDest { id: 97, loc_x: 87252.0, loc_y: 85514.0, loc_z: -3056.0, price: 2700 },
    GatekeeperDest { id: 98, loc_x: 64328.0, loc_y: 26803.0, loc_z: -3768.0, price: 2700 },
    GatekeeperDest { id: 99, loc_x: 104426.0, loc_y: 33746.0, loc_z: -3800.0, price: 3700 },
    GatekeeperDest { id: 100, loc_x: 124904.0, loc_y: 61992.0, loc_z: -3920.0, price: 1400 },
    GatekeeperDest { id: 101, loc_x: 142065.0, loc_y: 81300.0, loc_z: -3000.0, price: 2100 },
    GatekeeperDest { id: 102, loc_x: 163341.0, loc_y: 91374.0, loc_z: -3320.0, price: 4000 },
    GatekeeperDest { id: 103, loc_x: -25472.0, loc_y: 77728.0, loc_z: -3446.0, price: 11900 },
    GatekeeperDest { id: 104, loc_x: -56064.0, loc_y: 78720.0, loc_z: -3011.0, price: 14500 },
    GatekeeperDest { id: 105, loc_x: 79296.0, loc_y: 209584.0, loc_z: -3709.0, price: 11500 },
    GatekeeperDest { id: 106, loc_x: -22480.0, loc_y: 13872.0, loc_z: -3174.0, price: 12800 },
    GatekeeperDest { id: 108, loc_x: 43799.0, loc_y: -47727.0, loc_z: -798.0, price: 20000 },
    GatekeeperDest { id: 109, loc_x: 125543.0, loc_y: -40953.0, loc_z: -3724.0, price: 950 },
    GatekeeperDest { id: 110, loc_x: 146954.0, loc_y: -67390.0, loc_z: -3660.0, price: 420 },
    GatekeeperDest { id: 111, loc_x: 169178.0, loc_y: -116244.0, loc_z: -2421.0, price: 2300 },
    GatekeeperDest { id: 112, loc_x: 115358.0, loc_y: 132811.0, loc_z: -3103.0, price: 38000 },
    GatekeeperDest { id: 113, loc_x: 137480.0, loc_y: 79641.0, loc_z: -3701.0, price: 27000 },
    GatekeeperDest { id: 114, loc_x: -55385.0, loc_y: 78667.0, loc_z: -3012.0, price: 48000 },
    GatekeeperDest { id: 115, loc_x: 110399.0, loc_y: 84041.0, loc_z: -4813.0, price: 29000 },
    GatekeeperDest { id: 116, loc_x: 79296.0, loc_y: 209584.0, loc_z: -3704.0, price: 54000 },
    GatekeeperDest { id: 117, loc_x: -23165.0, loc_y: 13827.0, loc_z: -3172.0, price: 36000 },
    GatekeeperDest { id: 118, loc_x: 168882.0, loc_y: -18057.0, loc_z: -3173.0, price: 8500 },
    GatekeeperDest { id: 119, loc_x: 147928.0, loc_y: -55273.0, loc_z: -2734.0, price: 12000 },
    GatekeeperDest { id: 120, loc_x: 83400.0, loc_y: 147943.0, loc_z: -3404.0, price: 23000 },
    GatekeeperDest { id: 121, loc_x: 146783.0, loc_y: 25808.0, loc_z: -2008.0, price: 15000 },
    GatekeeperDest { id: 122, loc_x: 38320.0, loc_y: -48092.0, loc_z: -1153.0, price: 150 },
    GatekeeperDest { id: 123, loc_x: 38275.0, loc_y: -48065.0, loc_z: 896.0, price: 150 },
    GatekeeperDest { id: 124, loc_x: 52112.0, loc_y: -53939.0, loc_z: -3159.0, price: 290 },
    GatekeeperDest { id: 125, loc_x: 70006.0, loc_y: -49902.0, loc_z: -3251.0, price: 710 },
    GatekeeperDest { id: 126, loc_x: 74379.0, loc_y: 78887.0, loc_z: -3397.0, price: 25000 },
    GatekeeperDest { id: 127, loc_x: -25472.0, loc_y: 77728.0, loc_z: -3440.0, price: 28000 },
    GatekeeperDest { id: 128, loc_x: 115358.0, loc_y: 132811.0, loc_z: -3103.0, price: 38000 },
    GatekeeperDest { id: 129, loc_x: 137480.0, loc_y: 79641.0, loc_z: -3701.0, price: 31000 },
    GatekeeperDest { id: 130, loc_x: -55385.0, loc_y: 78667.0, loc_z: -3012.0, price: 32000 },
    GatekeeperDest { id: 132, loc_x: 146783.0, loc_y: 25808.0, loc_z: -2008.0, price: 16000 },
    GatekeeperDest { id: 134, loc_x: 43799.0, loc_y: -47727.0, loc_z: -798.0, price: 25000 },
    GatekeeperDest { id: 135, loc_x: 147928.0, loc_y: -55273.0, loc_z: -2734.0, price: 16000 },
    GatekeeperDest { id: 136, loc_x: 47942.0, loc_y: 186764.0, loc_z: -3485.0, price: 6300 },
    GatekeeperDest { id: 418, loc_x: 139714.0, loc_y: -177456.0, loc_z: -1536.0, price: 290 },
    GatekeeperDest { id: 419, loc_x: 171946.0, loc_y: -173352.0, loc_z: 3440.0, price: 680 },
    GatekeeperDest { id: 462, loc_x: 49315.0, loc_y: 248452.0, loc_z: -5960.0, price: 2500 },
    GatekeeperDest { id: 464, loc_x: -22224.0, loc_y: 14168.0, loc_z: -3232.0, price: 380 },
    GatekeeperDest { id: 465, loc_x: -61095.0, loc_y: 75104.0, loc_z: -3383.0, price: 1800 },
    GatekeeperDest { id: 466, loc_x: -21966.0, loc_y: 40544.0, loc_z: -3192.0, price: 480 },
    GatekeeperDest { id: 467, loc_x: -10612.0, loc_y: 75881.0, loc_z: -3592.0, price: 760 },
    GatekeeperDest { id: 468, loc_x: 21362.0, loc_y: 51122.0, loc_z: -3688.0, price: 300 },
    GatekeeperDest { id: 469, loc_x: -10612.0, loc_y: 75881.0, loc_z: -3592.0, price: 740 },
    GatekeeperDest { id: 470, loc_x: 29294.0, loc_y: 74968.0, loc_z: -3776.0, price: 2500 },
    GatekeeperDest { id: 471, loc_x: 9340.0, loc_y: -112509.0, loc_z: -2536.0, price: 650 },
    GatekeeperDest { id: 1001, loc_x: -99678.0, loc_y: 237562.0, loc_z: -3567.0, price: 200 },
    GatekeeperDest { id: 1002, loc_x: -106696.0, loc_y: 214691.0, loc_z: -3424.0, price: 3000 },
    GatekeeperDest { id: 1004, loc_x: -107456.0, loc_y: 242669.0, loc_z: -3493.0, price: 2300 },
];

// Ascending integer NPC id order (matching JS Object.entries(LISTS)).
const GATEKEEPER_LISTS: &[(u32, usize, &[u32])] = &[
    (7006, 15, &[15, 1001, 1002, 462, 1004]),
    (7059, 2, &[18, 19, 20, 85, 86, 87]),
    (7080, 6, &[25, 26, 27, 136, 69, 28, 70, 71, 72, 73, 74]),
    (7134, 1, &[1, 14, 464, 465, 466, 467]),
    (7146, 4, &[1, 2, 468, 469, 470]),
    (7177, 13, &[47, 48, 49, 50, 51, 97, 98]),
    (7233, 10, &[42, 43, 44, 45, 46, 99, 100, 101, 102, 103, 104, 105, 106]),
    (7256, 8, &[3, 4, 5, 6, 7, 8, 88, 89]),
    (7320, 7, &[9, 10, 11, 12, 7, 8, 13, 90, 91, 92]),
    (7540, 3, &[16, 17, 418, 419]),
    (7576, 12, &[16, 93, 94, 96, 471]),
    (7848, 0, &[41, 40, 134, 135, 39, 76, 84, 82, 81, 83, 77, 78, 79, 80]),
    (7899, 11, &[59, 60, 65, 66, 67, 68]),
    (8275, 9, &[132, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118]),
    (8320, 14, &[119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130]),
];

#[derive(Debug, Clone, Copy)]
pub struct RouteStep {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub fee: u32,
    pub npc_id: u32,
    pub destination_id: u32,
}

#[derive(Debug, Clone)]
pub struct TownRoute {
    pub fee: u32,
    pub hops: u32,
    pub steps: Vec<RouteStep>,
}

#[derive(Debug, Clone)]
pub struct TeleportPoint {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub hops: Vec<(&'static str, u32)>,
}

#[derive(Debug, Clone, Copy)]
pub struct BetweenPlan {
    pub start_key: &'static str,
    pub destination_key: &'static str,
    pub gate_key: &'static str,
}

pub struct TravelRouteTable {
    routes: Vec<Vec<Option<TownRoute>>>,
    teleport_points: Vec<TeleportPoint>,
}

fn find_dest(id: u32) -> Option<GatekeeperDest> {
    DESTINATIONS.iter().find(|d| d.id == id).copied()
}

fn town_idx_at(loc_x: f64, loc_y: f64, loc_z: f64) -> Option<usize> {
    let idx = get_closest_town_idx(loc_x, loc_y, loc_z);
    let town = &TOWNS[idx];
    if flat_dist(town.loc_x, town.loc_y, loc_x, loc_y) <= TOWN_LANDING_RADIUS {
        Some(idx)
    } else {
        None
    }
}

impl TravelRouteTable {
    fn build() -> Self {
        let n = TOWNS.len();
        let mut routes: Vec<Vec<Option<TownRoute>>> = vec![vec![None; n]; n];
        for (i, row) in routes.iter_mut().enumerate() {
            row[i] = Some(TownRoute {
                fee: 0,
                hops: 0,
                steps: Vec::new(),
            });
        }

        // Preserve insertion order for points (matches JS Map insertion order).
        struct PointAcc {
            loc_x: f64,
            loc_y: f64,
            loc_z: f64,
            town_mask: u32,
        }
        let mut point_index: HashMap<(u64, u64, u64), usize> = HashMap::new();
        let mut points: Vec<PointAcc> = Vec::new();

        for &(npc_id, from_idx, dest_ids) in GATEKEEPER_LISTS {
            for &dest_id in dest_ids {
                let Some(dest) = find_dest(dest_id) else {
                    continue;
                };
                if let Some(to_idx) = town_idx_at(dest.loc_x, dest.loc_y, dest.loc_z) {
                    if to_idx != from_idx {
                        let replace = match &routes[from_idx][to_idx] {
                            None => true,
                            Some(cur) => dest.price < cur.fee,
                        };
                        if replace {
                            routes[from_idx][to_idx] = Some(TownRoute {
                                fee: dest.price,
                                hops: 1,
                                steps: vec![RouteStep {
                                    loc_x: dest.loc_x,
                                    loc_y: dest.loc_y,
                                    loc_z: dest.loc_z,
                                    fee: dest.price,
                                    npc_id,
                                    destination_id: dest_id,
                                }],
                            });
                        }
                    }
                }
                let key = (
                    crate::f64_key(dest.loc_x),
                    crate::f64_key(dest.loc_y),
                    crate::f64_key(dest.loc_z),
                );
                let p_idx = *point_index.entry(key).or_insert_with(|| {
                    let idx = points.len();
                    points.push(PointAcc {
                        loc_x: dest.loc_x,
                        loc_y: dest.loc_y,
                        loc_z: dest.loc_z,
                        town_mask: 0,
                    });
                    idx
                });
                points[p_idx].town_mask |= 1u32 << from_idx;
            }
        }

        // Floyd-Warshall: cheapest fee first, then fewest hops.
        for middle in 0..n {
            for from in 0..n {
                let Some(first) = routes[from][middle].clone() else {
                    continue;
                };
                for to in 0..n {
                    let Some(second) = routes[middle][to].as_ref() else {
                        continue;
                    };
                    let fee = first.fee + second.fee;
                    let hops = first.hops + second.hops;
                    let replace = match &routes[from][to] {
                        None => true,
                        Some(cur) => fee < cur.fee || (fee == cur.fee && hops < cur.hops),
                    };
                    if replace {
                        let mut steps = Vec::with_capacity(first.steps.len() + second.steps.len());
                        steps.extend_from_slice(&first.steps);
                        steps.extend_from_slice(&second.steps);
                        routes[from][to] = Some(TownRoute { fee, hops, steps });
                    }
                }
            }
        }

        let mut teleport_points = Vec::with_capacity(points.len() + n);
        for p in points {
            let mut hops = Vec::new();
            for (from, town) in TOWNS.iter().enumerate() {
                let mut best: Option<u32> = None;
                for (via, row) in routes[from].iter().enumerate() {
                    if (p.town_mask & (1u32 << via)) == 0 {
                        continue;
                    }
                    if let Some(r) = row {
                        let h = r.hops + 1;
                        best = Some(match best {
                            None => h,
                            Some(b) => b.min(h),
                        });
                    }
                }
                if let Some(b) = best {
                    hops.push((town.key, b));
                }
            }
            teleport_points.push(TeleportPoint {
                loc_x: p.loc_x,
                loc_y: p.loc_y,
                loc_z: p.loc_z,
                hops,
            });
        }

        for (to, town) in TOWNS.iter().enumerate() {
            let mut hops = Vec::new();
            for (from, from_town) in TOWNS.iter().enumerate() {
                if let Some(r) = &routes[from][to] {
                    hops.push((from_town.key, r.hops));
                }
            }
            teleport_points.push(TeleportPoint {
                loc_x: town.loc_x,
                loc_y: town.loc_y,
                loc_z: town.loc_z,
                hops,
            });
        }

        Self {
            routes,
            teleport_points,
        }
    }

    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<TravelRouteTable> = OnceLock::new();
        INSTANCE.get_or_init(Self::build)
    }

    pub fn route(&self, from_key: &str, to_key: &str) -> Option<&TownRoute> {
        let from_idx = town_idx_by_key(from_key)?;
        let to_idx = town_idx_by_key(to_key)?;
        self.routes[from_idx][to_idx].as_ref()
    }

    pub fn teleport_points(&self) -> &[TeleportPoint] {
        &self.teleport_points
    }
}

pub fn travel_routes_between(
    fx: f64,
    fy: f64,
    fz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
) -> BetweenPlan {
    let start_idx = landing_town_idx(fx, fy, fz);
    let dest_idx = get_closest_town_idx(tx, ty, tz);
    let gate_idx = TOWNS[dest_idx].walked_from_idx.unwrap_or(dest_idx);
    BetweenPlan {
        start_key: TOWNS[start_idx].key,
        destination_key: TOWNS[dest_idx].key,
        gate_key: TOWNS[gate_idx].key,
    }
}

// ============================================================================
// 3. TownGateCatalog
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct GateSpec {
    pub id: &'static str,
    pub inside: [f64; 3],
    pub passage: [f64; 3],
    pub outside: [f64; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct TownGateGroup {
    pub town_name: &'static str,
    pub gates: &'static [GateSpec],
}

const GATES_TI: &[GateSpec] = &[
    GateSpec { id: "east", inside: [-82647.0, 244713.0, -3728.0], passage: [-82455.0, 244722.0, -3728.0], outside: [-82263.0, 244731.0, -3728.0] },
    GateSpec { id: "west", inside: [-86082.0, 244424.0, -3728.0], passage: [-86274.0, 244435.0, -3720.0], outside: [-86466.0, 244446.0, -3720.0] },
    GateSpec { id: "southwest", inside: [-86188.0, 241432.0, -3728.0], passage: [-86184.0, 241240.0, -3728.0], outside: [-86180.0, 241048.0, -3728.0] },
    GateSpec { id: "southeast", inside: [-82530.0, 241526.0, -3728.0], passage: [-82513.0, 241335.0, -3728.0], outside: [-82496.0, 241144.0, -3728.0] },
];

const GATES_GLUDIN: &[GateSpec] = &[
    GateSpec { id: "east", inside: [-78968.0, 152600.0, -3168.0], passage: [-78776.0, 152600.0, -3168.0], outside: [-78584.0, 152600.0, -3160.0] },
    GateSpec { id: "northeast", inside: [-78102.0, 156132.0, -3176.0], passage: [-77982.0, 156282.0, -3184.0], outside: [-77862.0, 156432.0, -3192.0] },
    GateSpec { id: "southwest", inside: [-82879.0, 149537.0, -3120.0], passage: [-82935.0, 149353.0, -3112.0], outside: [-82991.0, 149169.0, -3112.0] },
];

const GATES_GLUDIO: &[GateSpec] = &[
    GateSpec { id: "east", inside: [-12184.0, 123421.0, -3096.0], passage: [-12024.0, 123528.0, -3088.0], outside: [-11864.0, 123635.0, -3080.0] },
    GateSpec { id: "north", inside: [-14184.0, 126279.0, -3136.0], passage: [-14185.0, 126471.0, -3144.0], outside: [-14186.0, 126663.0, -3152.0] },
    GateSpec { id: "west", inside: [-16349.0, 124284.0, -3112.0], passage: [-16538.0, 124317.0, -3120.0], outside: [-16727.0, 124350.0, -3112.0] },
    GateSpec { id: "southwest", inside: [-14524.0, 121244.0, -2984.0], passage: [-14647.0, 121097.0, -2992.0], outside: [-14770.0, 120950.0, -2984.0] },
];

const GATES_DION: &[GateSpec] = &[
    GateSpec { id: "east", inside: [21225.0, 145895.0, -3144.0], passage: [21417.0, 145906.0, -3144.0], outside: [21609.0, 145917.0, -3160.0] },
    GateSpec { id: "northwest", inside: [15693.0, 144324.0, -3048.0], passage: [15702.0, 144516.0, -3072.0], outside: [15711.0, 144708.0, -3080.0] },
    GateSpec { id: "west-inner", inside: [15507.0, 143514.0, -2744.0], passage: [15471.0, 143703.0, -2776.0], outside: [15435.0, 143892.0, -2824.0] },
    GateSpec { id: "south", inside: [15359.0, 142283.0, -2688.0], passage: [15292.0, 142103.0, -2688.0], outside: [15225.0, 141923.0, -2688.0] },
];

const GATES_GIRAN: &[GateSpec] = &[
    GateSpec { id: "northwest", inside: [81599.0, 152634.0, -3528.0], passage: [81599.0, 152826.0, -3528.0], outside: [81599.0, 153018.0, -3528.0] },
    GateSpec { id: "west", inside: [77336.0, 148724.0, -3592.0], passage: [77144.0, 148714.0, -3592.0], outside: [76952.0, 148704.0, -3600.0] },
    GateSpec { id: "southwest", inside: [81505.0, 143815.0, -3528.0], passage: [81500.0, 143623.0, -3528.0], outside: [81495.0, 143431.0, -3528.0] },
    GateSpec { id: "south", inside: [83735.0, 141683.0, -3528.0], passage: [83730.0, 141491.0, -3528.0], outside: [83725.0, 141299.0, -3520.0] },
    GateSpec { id: "east", inside: [90248.0, 147214.0, -3528.0], passage: [90440.0, 147209.0, -3528.0], outside: [90632.0, 147204.0, -3528.0] },
];

const GATES_OREN: &[GateSpec] = &[
    GateSpec { id: "south", inside: [81137.0, 53239.0, -1552.0], passage: [81120.0, 53048.0, -1560.0], outside: [81103.0, 52857.0, -1584.0] },
    GateSpec { id: "north", inside: [81678.0, 56062.0, -1520.0], passage: [81621.0, 56245.0, -1520.0], outside: [81564.0, 56428.0, -1544.0] },
    GateSpec { id: "west", inside: [79810.0, 54169.0, -1552.0], passage: [79632.0, 54240.0, -1560.0], outside: [79454.0, 54311.0, -1584.0] },
];

pub const TOWN_GATES: &[TownGateGroup] = &[
    TownGateGroup { town_name: "Talking Island", gates: GATES_TI },
    TownGateGroup { town_name: "Gludin", gates: GATES_GLUDIN },
    TownGateGroup { town_name: "Gludio", gates: GATES_GLUDIO },
    TownGateGroup { town_name: "Dion", gates: GATES_DION },
    TownGateGroup { town_name: "Giran", gates: GATES_GIRAN },
    TownGateGroup { town_name: "Oren", gates: GATES_OREN },
];

pub fn gates_for(town_name: &str) -> &'static [GateSpec] {
    let trimmed = town_name.trim();
    TOWN_GATES
        .iter()
        .find(|g| g.town_name == trimmed)
        .map(|g| g.gates)
        .unwrap_or(&[])
}

pub fn is_gate_point(x: f64, y: f64, z: f64) -> bool {
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return false;
    }
    TOWN_GATES.iter().any(|group| {
        group.gates.iter().any(|gate| {
            [gate.inside, gate.passage, gate.outside]
                .iter()
                .any(|pt| pt[0] == x && pt[1] == y && pt[2] == z)
        })
    })
}

pub fn best_gate_idx(
    town_name: &str,
    fx: f64,
    fy: f64,
    tx: f64,
    ty: f64,
    entering: bool,
) -> i32 {
    let mut selected: i32 = -1;
    let mut best_score = f64::INFINITY;
    for (idx, candidate) in gates_for(town_name).iter().enumerate() {
        let near = if entering { candidate.outside } else { candidate.inside };
        let far = if entering { candidate.inside } else { candidate.outside };
        let score = flat_dist(fx, fy, near[0], near[1]) + flat_dist(tx, ty, far[0], far[1]);
        if score.is_finite() && score < best_score {
            selected = idx as i32;
            best_score = score;
        }
    }
    selected
}

// ============================================================================
// 4. TownNavigation
// ============================================================================

pub const NAV_CACHE_LIMIT: usize = 256;
pub const NAV_POINT_LIMIT: usize = 32_768;
pub const NAV_CACHE_TTL_MS: f64 = 120_000.0;
pub const NAV_NEGATIVE_TTL_MS: f64 = 3_000.0;

#[inline]
pub fn nav_hash(value: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for ch in value.chars() {
        let code = ch as u32;
        let unit = if code > 0xFFFF {
            0xD800 + ((code - 0x10000) >> 10)
        } else {
            code
        };
        h = (h ^ unit).wrapping_mul(16777619);
    }
    h
}

#[inline]
fn format_js_f64(v: f64) -> String {
    if v == 0.0 {
        "0".to_string()
    } else if v.is_nan() {
        "NaN".to_string()
    } else if v.is_infinite() {
        if v.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        }
    } else if v.fract() == 0.0 && v.abs() < 1e16 {
        format!("{:.0}", v)
    } else {
        v.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn nav_key_of(
    exact: bool,
    town: Option<&str>,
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
    let xy = |n: f64| if exact { n } else { (n / 128.0).floor() };
    let mode = if exact { "exact" } else { "tile" };
    let town_s = town.unwrap_or("");
    let prio_s = priority.map(format_js_f64).unwrap_or_default();
    let max_s = max_nodes.map(format_js_f64).unwrap_or_default();
    format!(
        "{mode}:{town_s}:{prio_s}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{max_s}",
        format_js_f64(rev),
        format_js_f64(xy(sx)),
        format_js_f64(xy(sy)),
        format_js_f64(sz),
        format_js_f64(xy(ex)),
        format_js_f64(xy(ey)),
        format_js_f64(ez),
        format_js_f64(goal_radius),
        format_js_f64(goal_z_tol),
    )
}

#[derive(Debug, Clone)]
pub struct CachedCorridor {
    pub path: Vec<[f64; 3]>,
    pub has_empty_path: bool,
    pub lanes: Vec<Vec<[f64; 3]>>,
    pub orig_end: Option<[f64; 3]>,
    pub count: usize,
}

#[derive(Debug, Clone)]
pub struct AdaptPlan {
    /// `0` = null, `1` = empty `[]`, `2` = rejected (`undefined`), `3` = candidate path ready
    pub status: u8,
    pub points_flat: Vec<f64>,
    pub check_join: bool,
    pub join_pt: [f64; 3],
    pub check_end: bool,
    pub last_pt: [f64; 3],
}

impl AdaptPlan {
    fn of_status(status: u8) -> Self {
        Self {
            status,
            points_flat: Vec::new(),
            check_join: false,
            join_pt: [0.0; 3],
            check_end: false,
            last_pt: [0.0; 3],
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn adapt_corridor(
    corridor: &CachedCorridor,
    actor_key: &str,
    sx: f64,
    sy: f64,
    sz: f64,
    ex: f64,
    ey: f64,
    ez: f64,
    goal_radius: f64,
) -> AdaptPlan {
    if corridor.path.is_empty() {
        return AdaptPlan::of_status(if corridor.has_empty_path { 1 } else { 0 });
    }
    let chosen: &[[f64; 3]] = if corridor.lanes.is_empty() {
        &corridor.path
    } else {
        let idx = (nav_hash(actor_key) as usize) % corridor.lanes.len();
        &corridor.lanes[idx]
    };
    if chosen.is_empty() {
        return AdaptPlan::of_status(1);
    }

    let first = chosen[0];
    if !(flat_dist(sx, sy, first[0], first[1]) <= 192.0) || !((sz - first[2]).abs() <= 64.0) {
        return AdaptPlan::of_status(2);
    }
    let join = if chosen.len() > 1 && flat_dist(sx, sy, chosen[1][0], chosen[1][1]) <= 1000.0 {
        1
    } else {
        0
    };
    let join_pt = chosen[join];

    let mut adapted: Vec<[f64; 3]> = Vec::with_capacity(chosen.len() + 2 - join);
    adapted.push([sx, sy, sz]);
    adapted.extend_from_slice(&chosen[join..]);

    let last = *adapted.last().unwrap_or(&[sx, sy, sz]);
    if !(flat_dist(last[0], last[1], ex, ey) <= 256.0) || !((last[2] - ez).abs() <= 64.0) {
        return AdaptPlan::of_status(2);
    }

    let same_dest = matches!(
        corridor.orig_end,
        Some([ox, oy, oz]) if ox == ex && oy == ey && oz == ez
    );
    if !(flat_dist(last[0], last[1], ex, ey) <= goal_radius) {
        adapted.push([ex, ey, ez]);
    }

    let mut points_flat = Vec::with_capacity(adapted.len() * 3);
    for pt in &adapted {
        points_flat.extend_from_slice(pt);
    }

    AdaptPlan {
        status: 3,
        points_flat,
        check_join: true,
        join_pt,
        check_end: !same_dest,
        last_pt: last,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_cached_corridor(
    path_flat: &[f64],
    has_empty_path: bool,
    lanes_flat: &[f64],
    lane_lengths: &[u32],
    orig_end: Option<[f64; 3]>,
) -> Result<CachedCorridor, &'static str> {
    let path = parse_flat_xyz_unbounded(path_flat)?;
    let lanes = parse_packed_spurs(lanes_flat, lane_lengths)?;
    let lanes_points: usize = lanes.iter().map(|l| l.len()).sum();
    let count = path.len() + lanes_points;
    Ok(CachedCorridor {
        path,
        has_empty_path,
        lanes,
        orig_end,
        count,
    })
}

struct NavCacheEntry {
    generation: u32,
    until: f64,
    data: Arc<CachedCorridor>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NavMetrics {
    pub hits: u32,
    pub misses: u32,
    pub joined: u32,
    pub rejected_connectors: u32,
    pub evicted: u32,
    pub entries: u32,
    pub points: u32,
}

pub struct TownNavCache {
    entries: HashMap<String, NavCacheEntry>,
    lru: VecDeque<(String, u32)>,
    pins: HashMap<u32, Arc<CachedCorridor>>,
    points: usize,
    next_gen: u32,
    next_pin: u32,
    pub hits: u32,
    pub misses: u32,
    pub joined: u32,
    pub rejected_connectors: u32,
    pub evicted: u32,
}

impl Default for TownNavCache {
    fn default() -> Self {
        Self::new()
    }
}

impl TownNavCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            lru: VecDeque::new(),
            pins: HashMap::new(),
            points: 0,
            next_gen: 1,
            next_pin: 1,
            hits: 0,
            misses: 0,
            joined: 0,
            rejected_connectors: 0,
            evicted: 0,
        }
    }

    fn alloc_gen(&mut self) -> u32 {
        let g = self.next_gen;
        self.next_gen = if g == u32::MAX { 1 } else { g + 1 };
        g
    }

    fn alloc_pin(&mut self) -> u32 {
        loop {
            let p = self.next_pin;
            self.next_pin = if p == u32::MAX { 1 } else { p + 1 };
            if !self.pins.contains_key(&p) {
                return p;
            }
        }
    }

    fn compact_lru(&mut self) {
        if self.lru.len() > NAV_CACHE_LIMIT * 4 {
            self.lru
                .retain(|(k, g)| self.entries.get(k).map(|e| e.generation) == Some(*g));
        }
    }

    fn pop_oldest(&mut self, track: bool) {
        while let Some((key, generation)) = self.lru.pop_front() {
            if self.entries.get(&key).map(|e| e.generation) == Some(generation) {
                self.remove(&key, track);
                break;
            }
        }
        self.compact_lru();
    }

    pub fn remove(&mut self, key: &str, track: bool) -> bool {
        let Some(entry) = self.entries.remove(key) else {
            return false;
        };
        self.points = self.points.saturating_sub(entry.data.count);
        if track {
            self.evicted = self.evicted.saturating_add(1);
        }
        self.compact_lru();
        true
    }

    pub fn store(&mut self, key: String, corridor: CachedCorridor, now_ms: f64, track: bool) {
        let count = corridor.count;
        if count > NAV_POINT_LIMIT {
            return;
        }
        if self.entries.contains_key(&key) {
            self.remove(&key, track);
        }
        while self.entries.len() >= NAV_CACHE_LIMIT || self.points + count > NAV_POINT_LIMIT {
            if self.entries.is_empty() {
                break;
            }
            self.pop_oldest(track);
        }
        self.points += count;
        let ttl = if count > 0 {
            NAV_CACHE_TTL_MS
        } else {
            NAV_NEGATIVE_TTL_MS
        };
        let generation = self.alloc_gen();
        self.lru.push_back((key.clone(), generation));
        self.entries.insert(
            key,
            NavCacheEntry {
                generation,
                until: now_ms + ttl,
                data: Arc::new(corridor),
            },
        );
        self.compact_lru();
    }

    pub fn has_fresh(&self, key: &str, now_ms: f64) -> bool {
        self.entries
            .get(key)
            .map(|e| e.until > now_ms)
            .unwrap_or(false)
    }

    /// Returns `Some((generation, pin_id))` when present & fresh; removes and returns `None` when expired.
    pub fn lookup_and_pin(&mut self, key: &str, now_ms: f64, track: bool) -> Option<(u32, u32)> {
        let fresh = match self.entries.get(key) {
            None => return None,
            Some(e) => e.until > now_ms,
        };
        if !fresh {
            self.remove(key, track);
            return None;
        }
        let pin_id = self.alloc_pin();
        let entry = self.entries.get(key)?;
        self.pins.insert(pin_id, Arc::clone(&entry.data));
        Some((entry.generation, pin_id))
    }

    pub fn release_pin(&mut self, pin_id: u32) {
        self.pins.remove(&pin_id);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn adapt_pinned(
        &mut self,
        pin_id: u32,
        actor_key: &str,
        sx: f64,
        sy: f64,
        sz: f64,
        ex: f64,
        ey: f64,
        ez: f64,
        goal_radius: f64,
    ) -> Option<AdaptPlan> {
        let data = self.pins.remove(&pin_id)?;
        Some(adapt_corridor(
            &data,
            actor_key,
            sx,
            sy,
            sz,
            ex,
            ey,
            ez,
            goal_radius,
        ))
    }

    pub fn touch_if_current(&mut self, key: &str, expected_gen: u32) {
        if let Some(entry) = self.entries.get(key) {
            if entry.generation == expected_gen {
                let new_gen = self.alloc_gen();
                if let Some(entry_mut) = self.entries.get_mut(key) {
                    entry_mut.generation = new_gen;
                }
                self.lru.push_back((key.to_string(), new_gen));
                self.compact_lru();
            }
        }
    }

    pub fn record_hit(&mut self, track: bool) {
        if track {
            self.hits = self.hits.saturating_add(1);
        }
    }

    pub fn record_miss(&mut self, track: bool) {
        if track {
            self.misses = self.misses.saturating_add(1);
        }
    }

    pub fn record_joined(&mut self, track: bool) {
        if track {
            self.joined = self.joined.saturating_add(1);
        }
    }

    pub fn record_rejected_connector(&mut self, track: bool) {
        if track {
            self.rejected_connectors = self.rejected_connectors.saturating_add(1);
        }
    }

    pub fn stats(&self) -> NavMetrics {
        NavMetrics {
            hits: self.hits,
            misses: self.misses,
            joined: self.joined,
            rejected_connectors: self.rejected_connectors,
            evicted: self.evicted,
            entries: self.entries.len() as u32,
            points: self.points as u32,
        }
    }
}

// ============================================================================
// 5. TownTraffic
// ============================================================================

pub const TRAFFIC_CELL: f64 = 192.0;
pub const TRAFFIC_MAX_CANDIDATES: usize = 48;
pub const TRAFFIC_MAX_NEIGHBORS: usize = 8;
pub const TRAFFIC_MAX_ACTORS: usize = 2048;
pub const TRAFFIC_STALE_MS: f64 = 3500.0;
pub const TRAFFIC_WINDOW_MS: f64 = 50.0;
pub const TRAFFIC_BUDGET_MS: f64 = 1.0;

#[derive(Debug, Clone)]
pub struct TrafficActor {
    pub id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub cell: String,
    pub cell_x_key: u64,
    pub cell_y_key: u64,
    pub at: f64,
    pub vx: f64,
    pub vy: f64,
    seq: u64,
}

#[derive(Debug, Clone)]
pub struct TrafficNeighbor {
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

#[derive(Debug, Clone)]
pub struct SteerBeginResult {
    /// `0` = noop (early exit), `1` = deferred (over budget), `2` = no blocker / yielded to lower id,
    /// `3` = detour candidates or yield
    pub status: u8,
    pub next_steer_at: f64,
    pub candidates_xy: Vec<f64>,
    pub wait_ms: f64,
    pub spent_ms: f64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TrafficStats {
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

pub struct TownTrafficEngine {
    actors: HashMap<u64, TrafficActor>,
    order: BTreeMap<u64, u64>,
    cells: HashMap<(u64, u64), Vec<u64>>,
    next_seq: u64,
    pub window_at: f64,
    pub spent_ms: f64,
    pub queries: u32,
    pub candidates: u32,
    pub max_candidates: u32,
    pub detours: u32,
    pub yields: u32,
    pub deferred: u32,
    pub max_work_ms: f64,
}

impl Default for TownTrafficEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TownTrafficEngine {
    pub fn new() -> Self {
        Self {
            actors: HashMap::new(),
            order: BTreeMap::new(),
            cells: HashMap::new(),
            next_seq: 1,
            window_at: 0.0,
            spent_ms: 0.0,
            queries: 0,
            candidates: 0,
            max_candidates: 0,
            detours: 0,
            yields: 0,
            deferred: 0,
            max_work_ms: 0.0,
        }
    }

    pub fn remove(&mut self, id: f64) {
        let id_key = crate::f64_key(id);
        let Some(entry) = self.actors.remove(&id_key) else {
            return;
        };
        self.order.remove(&entry.seq);
        let ckey = (entry.cell_x_key, entry.cell_y_key);
        if let Some(bucket) = self.cells.get_mut(&ckey) {
            bucket.retain(|&k| k != id_key);
            if bucket.is_empty() {
                self.cells.remove(&ckey);
            }
        }
    }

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
        self.remove(id);
        for _ in 0..4 {
            let Some((&_seq, &oldest_key)) = self.order.iter().next() else {
                break;
            };
            let Some(oldest) = self.actors.get(&oldest_key) else {
                break;
            };
            if (now - oldest.at <= TRAFFIC_STALE_MS) && self.actors.len() < TRAFFIC_MAX_ACTORS {
                break;
            }
            let oldest_id = oldest.id;
            self.remove(oldest_id);
        }

        let cx = (px / TRAFFIC_CELL).floor();
        let cy = (py / TRAFFIC_CELL).floor();
        let ckey = (crate::f64_key(cx), crate::f64_key(cy));
        let raw_len = flat_dist(px, py, tx, ty);
        let length = if raw_len == 0.0 || raw_len.is_nan() {
            1.0
        } else {
            raw_len
        };
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        let id_key = crate::f64_key(id);
        let actor = TrafficActor {
            id,
            loc_x: px,
            loc_y: py,
            loc_z: pz,
            cell: format!("{}:{}", format_js_f64(cx), format_js_f64(cy)),
            cell_x_key: ckey.0,
            cell_y_key: ckey.1,
            at: now,
            vx: (tx - px) / length * speed,
            vy: (ty - py) / length * speed,
            seq,
        };
        self.cells.entry(ckey).or_default().push(id_key);
        self.order.insert(seq, id_key);
        self.actors.insert(id_key, actor);
    }

    pub fn neighbors(
        &mut self,
        id: f64,
        px: f64,
        py: f64,
        pz: f64,
        now: f64,
        track_metrics: bool,
    ) -> Vec<TrafficNeighbor> {
        const OFFSETS: [(f64, f64); 9] = [
            (0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0),
            (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0),
        ];
        let x = (px / TRAFFIC_CELL).floor();
        let y = (py / TRAFFIC_CELL).floor();
        let id_key = crate::f64_key(id);
        let mut found: Vec<TrafficNeighbor> = Vec::new();
        let mut inspected: usize = 0;

        'outer: for &(dx, dy) in &OFFSETS {
            let ckey = (crate::f64_key(x + dx), crate::f64_key(y + dy));
            let Some(bucket) = self.cells.get(&ckey) else {
                continue;
            };
            for &entry_key in bucket {
                inspected += 1;
                if inspected > TRAFFIC_MAX_CANDIDATES {
                    break 'outer;
                }
                let Some(entry) = self.actors.get(&entry_key) else {
                    continue;
                };
                if crate::f64_key(entry.id) == id_key
                    || now - entry.at > TRAFFIC_STALE_MS
                    || (entry.loc_z - pz).abs() > 48.0
                {
                    continue;
                }
                let distance = flat_dist(px, py, entry.loc_x, entry.loc_y);
                if distance < TRAFFIC_CELL {
                    found.push(TrafficNeighbor {
                        id: entry.id,
                        loc_x: entry.loc_x,
                        loc_y: entry.loc_y,
                        loc_z: entry.loc_z,
                        cell: entry.cell.clone(),
                        at: entry.at,
                        vx: entry.vx,
                        vy: entry.vy,
                        distance,
                    });
                }
            }
        }

        let capped = inspected.min(TRAFFIC_MAX_CANDIDATES) as u32;
        if track_metrics {
            self.candidates = self.candidates.saturating_add(capped);
            self.max_candidates = self.max_candidates.max(capped);
        }
        found.sort_by(|a, b| crate::f64_cmp_asc(a.distance, b.distance));
        found.truncate(TRAFFIC_MAX_NEIGHBORS);
        found
    }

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
    ) -> SteerBeginResult {
        let length = flat_dist(px, py, tx, ty);
        if nearest_player > 1500.0 || now < steer_at || length < 100.0 {
            return SteerBeginResult {
                status: 0,
                next_steer_at: steer_at,
                candidates_xy: Vec::new(),
                wait_ms: 0.0,
                spent_ms: self.spent_ms,
            };
        }
        let next_500 = now + 500.0;
        if started_ms - self.window_at >= TRAFFIC_WINDOW_MS {
            self.window_at = started_ms;
            self.spent_ms = 0.0;
        }
        if self.spent_ms >= TRAFFIC_BUDGET_MS {
            if track_metrics {
                self.deferred = self.deferred.saturating_add(1);
            }
            return SteerBeginResult {
                status: 1,
                next_steer_at: next_500,
                candidates_xy: Vec::new(),
                wait_ms: 0.0,
                spent_ms: self.spent_ms,
            };
        }

        if track_metrics {
            self.queries = self.queries.saturating_add(1);
        }
        let ux = (tx - px) / length;
        let uy = (ty - py) / length;
        let neighbors = self.neighbors(id, px, py, pz, now, track_metrics);
        let blocker = neighbors.iter().find(|other| {
            let dx = other.loc_x - px;
            let dy = other.loc_y - py;
            let ahead = dx * ux + dy * uy;
            if ahead < 0.0 || ahead > 170.0 || ahead.is_nan() {
                return false;
            }
            let fx = dx + (other.vx - ux * speed) * 0.7;
            let fy = dy + (other.vy - uy * speed) * 0.7;
            (dx * uy - dy * ux).abs() < 40.0
                && (fx.hypot(fy) < 64.0 || other.distance < 72.0)
        });

        let Some(blocker) = blocker else {
            return SteerBeginResult {
                status: 2,
                next_steer_at: next_500,
                candidates_xy: Vec::new(),
                wait_ms: 0.0,
                spent_ms: self.spent_ms,
            };
        };
        if id < blocker.id {
            return SteerBeginResult {
                status: 2,
                next_steer_at: next_500,
                candidates_xy: Vec::new(),
                wait_ms: 0.0,
                spent_ms: self.spent_ms,
            };
        }

        let next_4000 = now + 4000.0;
        let mut candidates_xy = Vec::with_capacity(4);
        if length <= 1000.0 {
            let ahead = crate::js_min(160.0, length * 0.6);
            for sign in [1.0, -1.0] {
                let cx = crate::js_round(px + ux * ahead - uy * 64.0 * sign);
                let cy = crate::js_round(py + uy * ahead + ux * 64.0 * sign);
                if neighbors.iter().any(|n| flat_dist(n.loc_x, n.loc_y, cx, cy) < 48.0) {
                    continue;
                }
                candidates_xy.push(cx);
                candidates_xy.push(cy);
            }
        }
        SteerBeginResult {
            status: 3,
            next_steer_at: next_4000,
            candidates_xy,
            wait_ms: 350.0 + (id % 250.0),
            spent_ms: self.spent_ms,
        }
    }

    pub fn steer_finish(&mut self, outcome: u8, work_ms: f64, track_metrics: bool) {
        if outcome == 1 && track_metrics {
            self.detours = self.detours.saturating_add(1);
        } else if outcome == 2 && track_metrics {
            self.yields = self.yields.saturating_add(1);
        }
        self.spent_ms += work_ms;
        if track_metrics {
            self.max_work_ms = crate::js_max(self.max_work_ms, work_ms);
        }
    }

    pub fn stats(&self) -> TrafficStats {
        TrafficStats {
            queries: self.queries,
            candidates: self.candidates,
            max_candidates: self.max_candidates,
            detours: self.detours,
            yields: self.yields,
            deferred: self.deferred,
            max_work_ms: self.max_work_ms,
            actors: self.actors.len() as u32,
            cells: self.cells.len() as u32,
        }
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_pts(pts: &[[f64; 3]]) -> Vec<f64> {
        pts.iter().flat_map(|p| p.iter().copied()).collect()
    }

    #[test]
    fn town_ways_reached_next_hairpin_and_nan_safety() {
        let out = vec![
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
        let f = flat_pts(&out);
        assert_eq!(next_on_flat(&f, 1900.0, -900.0, 0.0).unwrap(), Some([2000.0, 0.0, 0.0]));
        assert_eq!(next_on_flat(&f, 1900.0, -900.0, 300.0).unwrap(), None);
        assert_eq!(next_on_flat(&f, 9000.0, -9000.0, 0.0).unwrap(), None);
        assert_eq!(next_on_flat(&f, 1000.0, 90.0, 0.0).unwrap(), Some([500.0, 900.0, 0.0]));
        assert_eq!(next_on_flat(&f, 0.0, 1400.0, 0.0).unwrap(), None);
        assert_eq!(reached_on_flat(&f, f64::NAN, 0.0, 0.0, TOWN_WAY_ARRIVAL).unwrap(), -1);
        assert_eq!(next_on_flat(&f, 0.0, f64::NAN, 0.0).unwrap(), None);
        assert!(at_start(0.0, 0.0, 0.0, 100.0, 100.0, 0.0));
        assert!(!at_start(0.0, 0.0, 0.0, f64::NAN, 0.0, 0.0));
        assert!(!leads_closer(f64::NAN, 0.0, 10.0, 0.0, 5.0, 0.0));
    }

    #[test]
    fn town_ways_engine_spurs_and_service_route() {
        let mut eng = TownWayEngine::new();
        let out = flat_pts(&[[0.0, 0.0, 0.0], [500.0, 0.0, 0.0], [0.0, 1400.0, 0.0]]);
        let spawn = flat_pts(&[[-3000.0, -800.0, 0.0], [-1500.0, -400.0, 0.0], [0.0, 0.0, 0.0]]);
        let npc_spur = flat_pts(&[[0.0, 6400.0, 0.0], [0.0, 5900.0, 0.0], [0.0, 1400.0, 0.0]]);
        eng.add_town_spur("hunters_village", Some(7301), None, &npc_spur, 0, &[]).unwrap();
        let idx = eng
            .add_way("a", "hunters_village", &out, false, &[], &spawn, &[spawn.len() as u32])
            .unwrap() as usize;
        assert_eq!(
            eng.way_point_by_idx(idx, 0.0, 6680.0, 0.0, false, true, None),
            Some([0.0, 5900.0, 0.0])
        );
        assert_eq!(
            eng.way_point_by_idx(idx, 0.0, 1400.0, 0.0, true, false, Some([100.0, 6450.0, 0.0])),
            Some([0.0, 5900.0, 0.0])
        );
        assert_eq!(eng.way_into_idx(idx, Some([100.0, 6450.0, 0.0])), 0);
        assert_eq!(eng.way_into_idx(idx, Some([900.0, 6450.0, 0.0])), -1);
        assert!(eng.service_route("hunters_village", 0.0, 0.0, 0.0, 7301, 0.0, 6400.0, 0.0).is_some());
        assert!(eng.service_route("hunters_village", f64::NAN, 0.0, 0.0, 7301, 0.0, 6400.0, 0.0).is_none());
    }

    #[test]
    fn travel_routes_c4_parity() {
        let tbl = TravelRouteTable::global();
        let dion_dion = tbl.route("dion_town", "dion_town").unwrap();
        assert_eq!((dion_dion.fee, dion_dion.hops), (0, 0));
        let dion_giran = tbl.route("dion_town", "giran_town").unwrap();
        assert_eq!((dion_giran.fee, dion_giran.hops), (8100, 1));
        let giran_dion = tbl.route("giran_town", "dion_town").unwrap();
        assert_eq!((giran_dion.fee, giran_dion.hops), (8100, 1));
        let dion_elven = tbl.route("dion_town", "elven_village").unwrap();
        assert_eq!((dion_elven.fee, dion_elven.hops), (7800, 2));
        let ti_giran = tbl.route("ti_village", "giran_town").unwrap();
        assert_eq!((ti_giran.fee, ti_giran.hops), (33100, 4));
        assert_eq!(ti_giran.steps.len(), 4);
        assert_eq!(ti_giran.steps.iter().map(|s| s.fee).sum::<u32>(), 33100);
        let heine_giran = tbl.route("innadril_town", "giran_town").unwrap();
        assert_eq!((heine_giran.fee, heine_giran.hops), (9200, 1));
        assert!(tbl.route("dion_town", "floran_village").is_none());
        assert!(tbl.route("floran_village", "dion_town").is_none());

        let floran = travel_routes_between(17144.0, 170156.0, -3504.0, 17144.0, 170156.0, -3504.0);
        assert_eq!(floran.start_key, "dion_town");
        assert_eq!(floran.destination_key, "floran_village");
        assert_eq!(floran.gate_key, "dion_town");

        let pts = tbl.teleport_points();
        assert!(pts.len() > 80 && pts.len() < 120);
        let dv = pts.iter().find(|p| p.loc_x == 122881.0 && p.loc_y == 110792.0).unwrap();
        assert!(dv.hops.contains(&("giran_town", 1)));
        assert!(dv.hops.contains(&("dion_town", 2)));
    }

    #[test]
    fn town_gates_parity() {
        assert_eq!(gates_for("Giran").len(), 5);
        assert!(is_gate_point(77336.0, 148724.0, -3592.0));
        assert!(!is_gate_point(f64::NAN, 148724.0, -3592.0));
        let idx = best_gate_idx("Giran", 83396.0, 147904.0, 70000.0, 148700.0, false);
        assert_eq!(gates_for("Giran")[idx as usize].id, "west");
        assert_eq!(best_gate_idx("Unknown", 0.0, 0.0, 100.0, 100.0, true), -1);
    }

    #[test]
    fn town_nav_cache_and_adapt() {
        assert_eq!(nav_hash("bot:1"), nav_hash("bot:1"));
        let mut cache = TownNavCache::new();
        let path = flat_pts(&[[0.0, 0.0, 0.0], [500.0, 0.0, 0.0]]);
        for i in 0..300 {
            let c = build_cached_corridor(&path, false, &[], &[], Some([500.0, 0.0, 0.0])).unwrap();
            cache.store(format!("k:{i}"), c, 1000.0, true);
        }
        let st = cache.stats();
        assert!(st.entries as usize <= NAV_CACHE_LIMIT);
        assert!(st.points as usize <= NAV_POINT_LIMIT);

        let (_gen, pin) = cache.lookup_and_pin("k:299", 2000.0, true).unwrap();
        let plan = cache
            .adapt_pinned(pin, "bot:1", 10.0, 0.0, 0.0, 500.0, 0.0, 0.0, 32.0)
            .unwrap();
        assert_eq!(plan.status, 3);
        assert!(!plan.check_end);

        let (_gen2, pin2) = cache.lookup_and_pin("k:299", 2000.0, true).unwrap();
        let rej = cache
            .adapt_pinned(pin2, "bot:1", 5000.0, 0.0, 0.0, 500.0, 0.0, 0.0, 32.0)
            .unwrap();
        assert_eq!(rej.status, 2);

        let mut overwrite_cache = TownNavCache::new();
        for i in 0..2000 {
            let c = build_cached_corridor(&path, false, &[], &[], Some([500.0, 0.0, 0.0])).unwrap();
            overwrite_cache.store("same-key".to_string(), c, 1000.0 + i as f64, false);
        }
        assert!(overwrite_cache.lru.len() <= NAV_CACHE_LIMIT * 4);
        assert_eq!(overwrite_cache.entries.len(), 1);
    }

    #[test]
    fn town_traffic_dense_budget_and_nan() {
        let mut t = TownTrafficEngine::new();
        t.update(10.0, 60.0, 0.0, 0.0, 400.0, 0.0, 0.0, 1000.0);
        let res = t.steer_begin(20.0, 120.0, 0.0, 0.0, 0.0, 0.0, 400.0, 0.0, 100.0, 1000.0, 50.0, true);
        assert_eq!(res.status, 3);
        assert_eq!(res.candidates_xy.len(), 4);
        assert_eq!(res.spent_ms, 0.0);
        t.steer_finish(1, 0.2, true);
        assert_eq!(t.stats().detours, 1);

        let nbs_cell = t.neighbors(20.0, 0.0, 0.0, 0.0, 1000.0, false);
        assert_eq!(nbs_cell.len(), 1);
        assert_eq!(nbs_cell[0].cell, "0:0");

        // Dense cap
        for id in 0..3000 {
            t.update(id as f64, (id % 40) as f64, (id % 30) as f64, 0.0, 400.0, 0.0, 0.0, 2000.0);
        }
        assert!(t.stats().actors as usize <= TRAFFIC_MAX_ACTORS);
        let nbs = t.neighbors(9999.0, 0.0, 0.0, 0.0, 2000.0, true);
        assert!(nbs.len() <= TRAFFIC_MAX_NEIGHBORS);
        assert!(t.stats().max_candidates as usize <= TRAFFIC_MAX_CANDIDATES);
        // Stale eviction on query
        assert!(t.neighbors(9999.0, 0.0, 0.0, 0.0, 10000.0, true).is_empty());
        // NaN id works cleanly via f64_key
        t.update(f64::NAN, 0.0, 0.0, 0.0, 100.0, 0.0, 0.0, 1000.0);
        t.remove(f64::NAN);
    }
}
