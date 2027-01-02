//! Safe L2J geodata loader built on `l2-geodata-core`.
//!
//! The JS server reads `data/Geodata/<rx>_<ry>.l2j` into shared buffers and
//! builds a 256x256 block offset index. This module does the same per region
//! on demand and feeds `GeodataWorld::register_region` so the living world can
//! path siege attackers across real terrain instead of straight lines.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{fence, AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use l2_c4_protocol::door_packets::{encode_door_info, encode_door_status_update};
use l2_c4_protocol::game_responses::encode_delete_ob;
use l2_geodata_core::{
    castle_door_plane_from_geometry, CastleBarriers, CastleDoorPlane, DynamicBarriers,
    FindPathOutcome, FindPathOptions, GardenDoorCycle, GardenDoorState, GeodataWorld,
    ObstacleShape, RegionData,
};
use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};

use crate::data_loader::{ClanHallDoorDef, LoadedWorldData};

use super::npc_world::NpcWorld;
use super::perf::{elapsed_us, SharedPerfCollector};
use super::{queue_send, ConnPhase, OutboundCmd, WorldState};

#[cfg(test)]
const BLOCKS: usize = l2_geodata_core::L2J_REGION_BLOCKS;

/// Shared zero-copy `.l2j` region cache used across `WorldState.geodata` and
/// the off-tick `l2-geodata` worker thread so regions are parsed only once.
pub(super) type SharedRegionCache = Arc<Mutex<HashMap<(i32, i32), Arc<RegionData>>>>;

/// Talking Island Center Obelisk (solid) polygon captured around the physical
/// collision edge in region `17_25`, matching `VirtualObstacles/TalkingIsland.js`.
const TALKING_ISLAND_OBELISK: &[(f64, f64)] = &[
    (-83947.0, 243037.0),
    (-84031.0, 243018.0),
    (-84059.0, 242923.0),
    (-84141.0, 242814.0),
    (-84244.0, 242781.0),
    (-84339.0, 242801.0),
    (-84450.0, 242886.0),
    (-84480.0, 242977.0),
    (-84464.0, 243076.0),
    (-84380.0, 243187.0),
    (-84287.0, 243224.0),
    (-84187.0, 243208.0),
    (-84079.0, 243124.0),
];

fn talking_island_obelisk_shape() -> ObstacleShape {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &(px, py) in TALKING_ISLAND_OBELISK {
        min_x = min_x.min(px);
        max_x = max_x.max(px);
        min_y = min_y.min(py);
        max_y = max_y.max(py);
    }
    ObstacleShape::Polygon {
        points: TALKING_ISLAND_OBELISK.to_vec(),
        min_x,
        max_x,
        min_y,
        max_y,
    }
}

#[cfg_attr(not(feature = "bots"), allow(dead_code))]
pub(super) fn register_default_virtual_obstacles(world: &mut GeodataWorld) {
    // Static single 13-vertex polygon cannot exceed GeodataWorld's obstacle limits.
    let _ = world.set_region_obstacles(17, 25, vec![talking_island_obelisk_shape()]);
}

pub(super) const SIEGE_CASTLE_COUNT: usize = 7;
const INITIAL_GOE_DOOR_OBJECT_ID: u32 = 800_000;
const MAX_GOE_DOOR_OBJECT_ID: u32 = 899_999;

/// Live runtime state for one Garden of Eva timed door (`800_000..=899_999`).
#[derive(Clone, Debug)]
pub(super) struct GardenOfEvaDoorState {
    pub object_id: u32,
    pub door_id: u32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub max_hp: i64,
    pub open: bool,
}

/// Lock-free dynamic barrier masks shared between main-thread `WorldState.geodata`,
/// the off-tick `l2-geodata` worker thread, and living-world segment checks.
/// The 128-bit `clan_hall_closed_mask` is stored as two `AtomicU64` words guarded
/// by an even/odd sequence counter (writers serialized by `clan_hall_mask_write`)
/// so readers stay lock-free without observing torn low/high snapshots.
#[derive(Debug)]
pub(super) struct SharedDynamicBarriers {
    garden_closed: AtomicBool,
    garden_doors: OnceLock<Vec<[f64; 6]>>,
    siege_masks: [AtomicI32; SIEGE_CASTLE_COUNT],
    clan_hall_mask_write: Mutex<()>,
    clan_hall_mask_seq: AtomicU64,
    clan_hall_closed_lo: AtomicU64,
    clan_hall_closed_hi: AtomicU64,
    clan_hall_barriers: OnceLock<Vec<CastleBarriers>>,
}

impl SharedDynamicBarriers {
    pub(super) fn from_defaults(default_masks: [i32; SIEGE_CASTLE_COUNT]) -> Self {
        Self {
            garden_closed: AtomicBool::new(false),
            garden_doors: OnceLock::new(),
            siege_masks: std::array::from_fn(|i| AtomicI32::new(default_masks[i])),
            clan_hall_mask_write: Mutex::new(()),
            clan_hall_mask_seq: AtomicU64::new(0),
            clan_hall_closed_lo: AtomicU64::new(0),
            clan_hall_closed_hi: AtomicU64::new(0),
            clan_hall_barriers: OnceLock::new(),
        }
    }

    pub(super) fn set_garden_closed(&self, closed: bool) {
        self.garden_closed.store(closed, Ordering::Release);
    }

    pub(super) fn set_garden_doors(&self, doors: Vec<[f64; 6]>) {
        let _ = self.garden_doors.set(doors);
    }

    pub(super) fn garden_doors(&self) -> Option<&[[f64; 6]]> {
        self.garden_doors.get().map(Vec::as_slice)
    }

    pub(super) fn set_siege_mask(&self, castle_id: u32, mask: i32) {
        if let Some(slot) = castle_id
            .checked_sub(1)
            .and_then(|i| self.siege_masks.get(i as usize))
        {
            slot.store(mask, Ordering::Release);
        }
    }

    pub(super) fn set_clan_hall_barriers(&self, halls: Vec<CastleBarriers>) {
        let _ = self.clan_hall_barriers.set(halls);
    }

    pub(super) fn clan_hall_barriers(&self) -> Option<&[CastleBarriers]> {
        self.clan_hall_barriers.get().map(Vec::as_slice)
    }

    #[inline]
    fn write_clan_hall_mask_locked(&self, lo: u64, hi: u64) {
        let seq = self.clan_hall_mask_seq.load(Ordering::Relaxed);
        self.clan_hall_mask_seq
            .store(seq.wrapping_add(1), Ordering::Relaxed);
        self.clan_hall_closed_lo.store(lo, Ordering::Release);
        self.clan_hall_closed_hi.store(hi, Ordering::Release);
        self.clan_hall_mask_seq
            .store(seq.wrapping_add(2), Ordering::Release);
    }

    pub(super) fn set_clan_hall_closed_mask(&self, mask: u128) {
        let _guard = self
            .clan_hall_mask_write
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let lo = mask as u64;
        let hi = (mask >> 64) as u64;
        if self.clan_hall_closed_lo.load(Ordering::Relaxed) == lo
            && self.clan_hall_closed_hi.load(Ordering::Relaxed) == hi
        {
            return;
        }
        self.write_clan_hall_mask_locked(lo, hi);
    }

    pub(super) fn set_clan_hall_bit(&self, bit: u8, closed: bool) {
        if bit >= 128 {
            return;
        }
        let _guard = self
            .clan_hall_mask_write
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let cur_lo = self.clan_hall_closed_lo.load(Ordering::Relaxed);
        let cur_hi = self.clan_hall_closed_hi.load(Ordering::Relaxed);
        let (new_lo, new_hi) = if bit < 64 {
            let flag = 1u64 << bit;
            let lo = if closed { cur_lo | flag } else { cur_lo & !flag };
            (lo, cur_hi)
        } else {
            let flag = 1u64 << (bit - 64);
            let hi = if closed { cur_hi | flag } else { cur_hi & !flag };
            (cur_lo, hi)
        };
        if new_lo == cur_lo && new_hi == cur_hi {
            return;
        }
        self.write_clan_hall_mask_locked(new_lo, new_hi);
    }

    #[inline]
    fn load_clan_hall_closed_mask(&self) -> u128 {
        loop {
            let s1 = self.clan_hall_mask_seq.load(Ordering::Acquire);
            if (s1 & 1) != 0 {
                std::hint::spin_loop();
                continue;
            }
            let lo = self.clan_hall_closed_lo.load(Ordering::Relaxed);
            let hi = self.clan_hall_closed_hi.load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            let s2 = self.clan_hall_mask_seq.load(Ordering::Relaxed);
            if s1 == s2 {
                return u128::from(lo) | (u128::from(hi) << 64);
            }
        }
    }

    #[inline]
    pub(super) fn snapshot(&self) -> (bool, [i32; SIEGE_CASTLE_COUNT], u128) {
        (
            self.garden_closed.load(Ordering::Acquire),
            std::array::from_fn(|i| self.siege_masks[i].load(Ordering::Acquire)),
            self.load_clan_hall_closed_mask(),
        )
    }
}

pub(super) type SharedDynamicBarriersHandle = Arc<SharedDynamicBarriers>;

pub(super) fn build_siege_castle_barriers() -> (Vec<CastleBarriers>, [i32; SIEGE_CASTLE_COUNT]) {
    let mut castles = Vec::with_capacity(SIEGE_CASTLE_COUNT);
    let mut default_masks = [0i32; SIEGE_CASTLE_COUNT];
    let defs = [
        GLUDIO_DEF.doors,
        CASTLE_DEFS[0].doors,
        CASTLE_DEFS[1].doors,
        CASTLE_DEFS[2].doors,
        CASTLE_DEFS[3].doors,
        CASTLE_DEFS[4].doors,
        CASTLE_DEFS[5].doors,
    ];
    for (idx, door_defs) in defs.iter().enumerate() {
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut doors = Vec::with_capacity(door_defs.len());
        let mut mask = 0i32;
        for (bit, def) in door_defs.iter().enumerate() {
            // Match Siege/Barriers.js: expand castle AABB X/Y by +/-1 to seal gate-leaf seams.
            bounds[0] = bounds[0].min(def.bounds[0] - 1.0);
            bounds[1] = bounds[1].min(def.bounds[1] - 1.0);
            // Inner gates span a stepped threshold. At Gludio a walk can
            // cross the bottom cell at -2560, 13 units under the leaf AABB.
            // Cover the threshold on both the tick and worker instances.
            let mut door_bounds = def.bounds;
            if def.group == "inner" {
                door_bounds[2] -= 32.0;
            }
            bounds[2] = bounds[2].min(door_bounds[2]);
            bounds[3] = bounds[3].max(def.bounds[3] + 1.0);
            bounds[4] = bounds[4].max(def.bounds[4] + 1.0);
            bounds[5] = bounds[5].max(def.bounds[5]);
            let plane = castle_door_plane_from_geometry(
                def.position.loc_x,
                def.position.loc_y,
                def.position.loc_z,
                door_bounds,
                def.footprint,
                def.group == "wall",
            )
            .unwrap_or(CastleDoorPlane {
                pos_x: def.position.loc_x,
                pos_y: def.position.loc_y,
                pos_z: def.position.loc_z,
                tx: 1.0,
                ty: 0.0,
                nx: 0.0,
                ny: 1.0,
                min_z: door_bounds[2],
                max_z: def.bounds[5],
                min_along: 0.0,
                max_along: 0.0,
                plane: def.position.loc_y,
            });
            doors.push(plane);
            if !def.default_open && bit < 31 {
                mask |= 1i32 << bit;
            }
        }
        if door_defs.is_empty() {
            bounds = [0.0; 6];
        }
        castles.push(CastleBarriers { bounds, doors });
        default_masks[idx] = mask;
    }
    (castles, default_masks)
}

/// Builds a door plane across two world endpoints `(x0, y0)..(x1, y1)`,
/// extending `pad` world units along the tangent into the flanking jamb walls.
fn segment_door_plane(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    min_z: f64,
    max_z: f64,
    pad: f64,
) -> Option<CastleDoorPlane> {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = dx.hypot(dy);
    if !len.is_finite() || len <= 1e-9 {
        return None;
    }
    let tx = dx / len;
    let ty = dy / len;
    let nx = -ty;
    let ny = tx;
    let a0 = x0 * tx + y0 * ty;
    let a1 = x1 * tx + y1 * ty;
    let min_along = a0.min(a1) - pad;
    let max_along = a0.max(a1) + pad;
    let plane = ((x0 * nx + y0 * ny) + (x1 * nx + y1 * ny)) * 0.5;
    Some(CastleDoorPlane {
        pos_x: (x0 + x1) * 0.5,
        pos_y: (y0 + y1) * 0.5,
        pos_z: (min_z + max_z) * 0.5,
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

/// Verified `22_22.l2j` doorway spans for the 5 Giran clan halls whose
/// `data/ClanHalls/doors.json` records a single shared jamb point per pair.
fn giran_ch_door_span(hall_id: i64) -> Option<(f64, f64, f64, f64, f64, f64)> {
    match hall_id {
        42 => Some((78_512.0, 148_320.0, 78_608.0, 148_320.0, -3_650.0, -3_300.0)),
        43 => Some((81_824.0, 145_264.0, 81_824.0, 145_360.0, -3_600.0, -3_250.0)),
        44 => Some((83_600.0, 145_280.0, 83_600.0, 145_376.0, -3_472.0, -3_100.0)),
        45 => Some((81_184.0, 151_552.0, 81_184.0, 151_648.0, -3_590.0, -3_260.0)),
        46 => Some((81_872.0, 151_840.0, 81_872.0, 151_936.0, -3_590.0, -3_260.0)),
        _ => None,
    }
}

/// Builds dynamic `CastleBarriers` groups and a deterministic `hall_id -> bit`
/// map for all clan hall doorways without modifying the pinned door catalog.
pub(super) fn build_clan_hall_barriers(
    defs: &[ClanHallDoorDef],
) -> (Vec<CastleBarriers>, HashMap<i64, u8>) {
    let mut by_hall: BTreeMap<i64, Vec<&ClanHallDoorDef>> = BTreeMap::new();
    for def in defs {
        by_hall.entry(def.hall_id).or_default().push(def);
    }
    let mut groups = Vec::new();
    let mut bit_by_hall = HashMap::new();
    for (hall_id, hall_doors) in by_hall {
        let Ok(bit) = u8::try_from(groups.len()) else {
            break;
        };
        if bit >= 128 {
            eprintln!("geodata: clan hall barrier mask saturated at hall {hall_id}");
            break;
        }
        let mut planes = Vec::new();
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut push_span = |x0: f64, y0: f64, x1: f64, y1: f64, min_z: f64, max_z: f64, pad: f64| {
            if let Some(plane) = segment_door_plane(x0, y0, x1, y1, min_z, max_z, pad) {
                let min_x = x0.min(x1) - pad;
                let max_x = x0.max(x1) + pad;
                let min_y = y0.min(y1) - pad;
                let max_y = y0.max(y1) + pad;
                bounds[0] = bounds[0].min(min_x);
                bounds[1] = bounds[1].min(min_y);
                bounds[2] = bounds[2].min(min_z);
                bounds[3] = bounds[3].max(max_x);
                bounds[4] = bounds[4].max(max_y);
                bounds[5] = bounds[5].max(max_z);
                planes.push(plane);
            }
        };
        if let Some((x0, y0, x1, y1, min_z, max_z)) = giran_ch_door_span(hall_id) {
            push_span(x0, y0, x1, y1, min_z, max_z, 8.0);
        } else {
            let mut used = vec![false; hall_doors.len()];
            for i in 0..hall_doors.len() {
                if used[i] {
                    continue;
                }
                used[i] = true;
                let a = hall_doors[i];
                let mut best_j = None;
                let mut best_dist = f64::INFINITY;
                for (j, b) in hall_doors.iter().enumerate().skip(i + 1) {
                    if used[j] {
                        continue;
                    }
                    let d = (f64::from(a.loc_x) - f64::from(b.loc_x))
                        .hypot(f64::from(a.loc_y) - f64::from(b.loc_y));
                    if d < best_dist {
                        best_dist = d;
                        best_j = Some(j);
                    }
                }
                if let Some(j) = best_j
                    && best_dist >= 1.0
                {
                    used[j] = true;
                    let b = hall_doors[j];
                    let min_z = f64::from(a.loc_z.min(b.loc_z)) - 80.0;
                    let max_z = f64::from(a.loc_z.max(b.loc_z)) + 260.0;
                    push_span(
                        f64::from(a.loc_x),
                        f64::from(a.loc_y),
                        f64::from(b.loc_x),
                        f64::from(b.loc_y),
                        min_z,
                        max_z,
                        20.0,
                    );
                }
            }
        }
        if !planes.is_empty() {
            bit_by_hall.insert(hall_id, bit);
            groups.push(CastleBarriers { bounds, doors: planes });
        }
    }
    (groups, bit_by_hall)
}

/// Builds a blocking plane and padded AABB for a cataloged world door.
/// Diagonal doors use their verified jamb-to-jamb diagonal from the region
/// geometry rather than an axis-aligned midline so closed leaves cannot leak
/// diagonal segments or leave a center-seam gap.
fn world_door_plane(def: &crate::data_loader::WorldDoorDef) -> Option<(CastleDoorPlane, [f64; 6])> {
    let b = def.bounds?;
    let (x0, y0, x1, y1, pad) = match def.id {
        // NW -> SE diagonals (paired leaves sharing a jamb or wall-to-wall opening).
        21_240_001 | 23_170_001 | 23_180_001 | 23_180_002 | 23_180_005 | 23_180_006
        | 24_210_006 => (b[0], b[1], b[3], b[4], 1.0),
        22_170_001 | 22_170_002 | 24_140_001 | 24_140_002 | 24_140_005 | 24_140_006 => {
            (b[0], b[1], b[3], b[4], 2.0)
        }
        // SW -> NE diagonals (paired leaves sharing a jamb or wall-to-wall opening).
        23_180_003 | 23_180_004 | 24_170_001 | 24_210_005 => (b[0], b[4], b[3], b[1], 1.0),
        24_140_003 | 24_140_004 | 24_140_007 | 24_140_008 => (b[0], b[4], b[3], b[1], 2.0),
        _ => {
            let dx = (b[3] - b[0]).abs();
            let dy = (b[4] - b[1]).abs();
            if dx >= dy {
                let my = (b[1] + b[4]) * 0.5;
                (b[0], my, b[3], my, 1.0)
            } else {
                let mx = (b[0] + b[3]) * 0.5;
                (mx, b[1], mx, b[4], 1.0)
            }
        }
    };
    let plane = segment_door_plane(x0, y0, x1, y1, b[2], b[5], pad)?;
    let bounds = [b[0] - pad, b[1] - pad, b[2], b[3] + pad, b[4] + pad, b[5]];
    Some((plane, bounds))
}

pub(super) struct NativeGeodata {
    dir: PathBuf,
    world: GeodataWorld,
    loaded: HashSet<(i32, i32)>,
    missing: HashSet<(i32, i32)>,
    cache: SharedRegionCache,
    perf: Option<SharedPerfCollector>,
    barriers: SharedDynamicBarriersHandle,
    clan_hall_bit_by_id: HashMap<i64, u8>,
    world_door_bit_by_id: HashMap<u32, u8>,
    world_door_bits_by_hall: HashMap<i64, Vec<u8>>,
    ch_barriers_synced: bool,
    garden_doors_synced: bool,
}

impl std::fmt::Debug for NativeGeodata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeGeodata")
            .field("loaded", &self.loaded.len())
            .field("missing", &self.missing.len())
            .finish()
    }
}

impl NativeGeodata {
    pub(super) fn replace_ground_step_filter(
        &mut self,
        filter: Option<l2_geodata_core::GroundStepFilter>,
    ) -> Option<l2_geodata_core::GroundStepFilter> {
        self.world.replace_ground_step_filter(filter)
    }

    pub(super) fn new(dir: PathBuf) -> Self {
        Self::new_with_cache(dir, Arc::new(Mutex::new(HashMap::new())))
    }

    pub(super) fn new_with_cache(dir: PathBuf, cache: SharedRegionCache) -> Self {
        let (_, default_masks) = build_siege_castle_barriers();
        let barriers = Arc::new(SharedDynamicBarriers::from_defaults(default_masks));
        Self::new_with_shared(dir, cache, barriers)
    }

    pub(super) fn new_with_shared(
        dir: PathBuf,
        cache: SharedRegionCache,
        barriers: SharedDynamicBarriersHandle,
    ) -> Self {
        let mut world = GeodataWorld::new();
        // Static 1-shape / 13-vertex polygon is always within MAX_OBSTACLES_PER_REGION (4096)
        // and MAX_POLYGON_POINTS (256).
        world
            .set_region_obstacles(17, 25, vec![talking_island_obelisk_shape()])
            .expect("register static Talking Island obelisk obstacle");
        let (siege_castles, _) = build_siege_castle_barriers();
        world
            .set_siege_castles(siege_castles)
            .expect("register static castle door barriers");
        let mut geo = Self {
            dir,
            world,
            loaded: HashSet::new(),
            missing: HashSet::new(),
            cache,
            perf: None,
            barriers,
            clan_hall_bit_by_id: HashMap::new(),
            world_door_bit_by_id: HashMap::new(),
            world_door_bits_by_hall: HashMap::new(),
            ch_barriers_synced: false,
            garden_doors_synced: false,
        };
        geo.sync_clan_hall_barriers();
        geo.sync_garden_of_eva_barriers();
        geo
    }

    pub(super) fn set_perf_collector(&mut self, perf: SharedPerfCollector) {
        self.perf = Some(perf);
    }

    pub(super) fn shared_barriers(&self) -> SharedDynamicBarriersHandle {
        Arc::clone(&self.barriers)
    }

    pub(super) fn set_siege_mask(&mut self, castle_id: u32, mask: i32) {
        self.barriers.set_siege_mask(castle_id, mask);
    }

    #[cfg(test)]
    pub(super) fn hydrate_clan_hall_barriers(
        &mut self,
        defs: &[ClanHallDoorDef],
        open_by_hall: &HashMap<i64, bool>,
    ) {
        self.hydrate_clan_hall_barriers_with_sepulcher(defs, open_by_hall, &[]);
    }

    pub(super) fn hydrate_clan_hall_barriers_with_sepulcher(
        &mut self,
        defs: &[ClanHallDoorDef],
        open_by_hall: &HashMap<i64, bool>,
        world_doors: &[crate::data_loader::WorldDoorDef],
    ) {
        let (mut groups, bit_by_hall) = build_clan_hall_barriers(defs);
        let mut closed_mask = 0u128;
        for (&hall_id, &bit) in &bit_by_hall {
            let open = open_by_hall.get(&hall_id).copied().unwrap_or(false);
            if !open && bit < 128 {
                closed_mask |= 1u128 << bit;
            }
        }
        let mut world_door_bits = HashMap::new();
        let mut world_door_bits_by_hall: HashMap<i64, Vec<u8>> = HashMap::new();
        for def in world_doors {
            let Some((plane, bounds)) = world_door_plane(def) else {
                continue;
            };
            let Ok(bit) = u8::try_from(groups.len()) else {
                break;
            };
            if bit >= 128 {
                eprintln!("geodata: world door barrier mask saturated at door {}", def.id);
                break;
            }
            groups.push(CastleBarriers {
                bounds,
                doors: vec![plane],
            });
            world_door_bits.insert(def.id, bit);
            let hall_id = super::clan_hall::world_door_clan_hall_id(def.id);
            let open = match hall_id {
                Some(hid) => open_by_hall.get(&hid).copied().unwrap_or(def.open_by_default),
                None => def.open_by_default,
            };
            if let Some(hid) = hall_id {
                world_door_bits_by_hall.entry(hid).or_default().push(bit);
            }
            if !open {
                closed_mask |= 1u128 << bit;
            }
        }
        if let Err(err) = self.world.set_clan_hall_barriers(groups.clone()) {
            eprintln!("geodata: failed to register clan hall barriers: {err}");
            return;
        }
        self.barriers.set_clan_hall_barriers(groups);
        self.barriers.set_clan_hall_closed_mask(closed_mask);
        self.clan_hall_bit_by_id = bit_by_hall;
        self.world_door_bit_by_id = world_door_bits;
        self.world_door_bits_by_hall = world_door_bits_by_hall;
        self.ch_barriers_synced = true;
    }

    pub(super) fn set_sepulcher_door_open(&mut self, door_id: u32, open: bool) {
        self.set_world_door_open(door_id, open);
    }

    pub(super) fn set_world_door_open(&mut self, door_id: u32, open: bool) {
        if let Some(&bit) = self.world_door_bit_by_id.get(&door_id) {
            self.barriers.set_clan_hall_bit(bit, !open);
        }
    }

    #[inline]
    fn sync_clan_hall_barriers(&mut self) {
        if self.ch_barriers_synced {
            return;
        }
        if let Some(halls) = self.barriers.clan_hall_barriers() {
            match self.world.set_clan_hall_barriers(halls.to_vec()) {
                Ok(()) => self.ch_barriers_synced = true,
                Err(err) => eprintln!("geodata: failed to sync clan hall barriers: {err}"),
            }
        }
    }

    pub(super) fn hydrate_garden_of_eva_barriers(&mut self, doors: Vec<[f64; 6]>, closed: bool) {
        if let Err(err) = self.world.set_garden_of_eva_doors(doors.clone()) {
            eprintln!("geodata: failed to register Garden of Eva barriers: {err}");
            return;
        }
        self.barriers.set_garden_doors(doors);
        self.barriers.set_garden_closed(closed);
        self.garden_doors_synced = true;
    }

    #[inline]
    fn sync_garden_of_eva_barriers(&mut self) {
        if self.garden_doors_synced {
            return;
        }
        if let Some(doors) = self.barriers.garden_doors() {
            match self.world.set_garden_of_eva_doors(doors.to_vec()) {
                Ok(()) => self.garden_doors_synced = true,
                Err(err) => eprintln!("geodata: failed to sync Garden of Eva barriers: {err}"),
            }
        }
    }

    pub(super) fn set_garden_closed(&mut self, closed: bool) {
        self.barriers.set_garden_closed(closed);
    }

    pub(super) fn set_clan_hall_door_open(&mut self, hall_id: i64, open: bool) {
        if let Some(&bit) = self.clan_hall_bit_by_id.get(&hall_id) {
            self.barriers.set_clan_hall_bit(bit, !open);
        }
        if let Some(bits) = self.world_door_bits_by_hall.get(&hall_id) {
            for &bit in bits {
                self.barriers.set_clan_hall_bit(bit, !open);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn world_door_barrier_bit(&self, door_id: u32) -> Option<u8> {
        self.world_door_bit_by_id.get(&door_id).copied()
    }

    #[inline]
    fn barrier_snapshot(&mut self) -> (bool, [i32; SIEGE_CASTLE_COUNT], u128) {
        self.sync_clan_hall_barriers();
        self.sync_garden_of_eva_barriers();
        self.barriers.snapshot()
    }

    #[inline]
    fn perf_start(&self) -> Option<Instant> {
        self.perf.as_ref().map(|_| Instant::now())
    }

    #[inline]
    fn record_perf_since(&self, start: Option<Instant>) {
        if let (Some(perf), Some(t0)) = (&self.perf, start) {
            perf.record_geodata_us(elapsed_us(t0));
        }
    }

    pub(super) fn shared_cache(&self) -> SharedRegionCache {
        Arc::clone(&self.cache)
    }

    fn ensure_region(&mut self, rx: i32, ry: i32) -> bool {
        self.ensure_region_inner(rx, ry, true)
    }

    fn ensure_region_inner(&mut self, rx: i32, ry: i32, record_perf: bool) -> bool {
        if !(0..=40).contains(&rx) || !(0..=40).contains(&ry) {
            return false;
        }
        if self.loaded.contains(&(rx, ry)) {
            return true;
        }
        if self.missing.contains(&(rx, ry)) {
            return false;
        }
        let t0 = if record_perf { self.perf_start() } else { None };
        let loaded = if let Some(shared) = self
            .cache
            .lock()
            .ok()
            .and_then(|map| map.get(&(rx, ry)).cloned())
        {
            if self.world.register_shared_region(rx, ry, shared).is_ok() {
                self.loaded.insert((rx, ry));
                true
            } else {
                self.missing.insert((rx, ry));
                false
            }
        } else {
            let path = self.dir.join(format!("{rx}_{ry}.l2j"));
            if let Ok(bytes) = fs::read(&path) {
                if let Ok(region) = RegionData::from_l2j_bytes(bytes) {
                    let shared = Arc::new(region);
                    if self
                        .world
                        .register_shared_region(rx, ry, Arc::clone(&shared))
                        .is_ok()
                    {
                        if let Ok(mut map) = self.cache.lock() {
                            map.entry((rx, ry)).or_insert(shared);
                        }
                        self.loaded.insert((rx, ry));
                        true
                    } else {
                        self.missing.insert((rx, ry));
                        false
                    }
                } else {
                    let _ = self.world.register_missing_region(rx, ry);
                    self.missing.insert((rx, ry));
                    false
                }
            } else {
                let _ = self.world.register_missing_region(rx, ry);
                self.missing.insert((rx, ry));
                false
            }
        };
        if record_perf {
            self.record_perf_since(t0);
        }
        loaded
    }

    /// Returns `true` when `(x, y)` lies inside any registered virtual obstacle
    /// without forcing any disk load.
    pub(super) fn is_in_virtual_obstacle(&self, x: i32, y: i32) -> bool {
        self.world.is_in_virtual_obstacle(x, y)
    }

    /// Returns any regions marked missing/unreadable since the previous call
    /// (recording them in `reported` so each failed file is sent only once).
    #[cfg_attr(not(feature = "bots"), allow(dead_code))]
    pub(super) fn drain_new_missing_regions(
        &self,
        reported: &mut HashSet<(i32, i32)>,
    ) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for &key in &self.missing {
            if reported.insert(key) {
                out.push(key);
            }
        }
        out
    }

    /// Returns `true` when `(x, y, z)` is a safe walkable stand point:
    /// - Rejects any virtual obstacle registered on `GeodataWorld`.
    /// - When the region is missing (no geodata files) or a cell has zero
    ///   layers / truncated data, gracefully returns `true`.
    /// - When a layer is present, rejects cliff-mismatched floors
    ///   (`floor_z.abs_diff(z) > 128`) and closed cells (`nswe == 0`).
    pub(super) fn is_walkable_stand_point(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.is_walkable_stand_point_with_z_diff(x, y, z, 128)
    }

    /// Variant of [`Self::is_walkable_stand_point`] with a caller-supplied
    /// maximum floor Z difference (pass `u32::MAX` inside water volumes where
    /// depth routinely exceeds 128 units while still rejecting `nswe == 0` walls
    /// and virtual obstacles).
    pub(super) fn is_walkable_stand_point_with_z_diff(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        max_z_diff: u32,
    ) -> bool {
        let rx = l2_geodata_core::region_x_of(x);
        let ry = l2_geodata_core::region_y_of(y);
        let _ = self.ensure_region(rx, ry);
        self.world
            .stand_point_walkable(x, y, z, max_z_diff)
            .unwrap_or(true)
    }

    /// Returns `true` when the geodata region covering world `(x, y)` is loaded
    /// on disk (or injected in tests).
    pub(super) fn has_region_for(&mut self, x: i32, y: i32) -> bool {
        let rx = l2_geodata_core::region_x_of(x);
        let ry = l2_geodata_core::region_y_of(y);
        self.ensure_region(rx, ry) && self.world.has_loaded_region(x, y)
    }

    /// Returns the nearest geodata floor Z at world `(x, y, z)`, lazy-loading
    /// the `.l2j` region if present.
    pub(super) fn floor_z(&mut self, x: i32, y: i32, z: i32) -> Option<i32> {
        let t0 = self.perf_start();
        let rx = l2_geodata_core::region_x_of(x);
        let ry = l2_geodata_core::region_y_of(y);
        let out = if !self.ensure_region_inner(rx, ry, false) {
            None
        } else {
            self.world.floor_z(x, y, z)
        };
        self.record_perf_since(t0);
        out
    }

    /// Returns `Some(true)` if any geodata layer at `(x, y)` lies strictly
    /// above `z` within `clearance` units (inclusive), `Some(false)` when
    /// loaded and open sky, or `None` when the region is unloaded/missing.
    pub(super) fn has_ceiling_within(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        clearance: i32,
    ) -> Option<bool> {
        let t0 = self.perf_start();
        let rx = l2_geodata_core::region_x_of(x);
        let ry = l2_geodata_core::region_y_of(y);
        let out = if !self.ensure_region_inner(rx, ry, false) {
            None
        } else {
            self.world.has_ceiling_within(x, y, z, clearance)
        };
        self.record_perf_since(t0);
        out
    }

    /// Snaps a waypoint to the nearest walkable stand point outside virtual
    /// obstacles (probing cardinal/diagonal rings `32..=128u`). When the origin
    /// region is loaded, probes the origin and ring neighbors at `max_z_diff = 128`
    /// first (without lazy-loading adjacent regions from disk) so waypoints on
    /// raised flat/walkable-top walls snap down to nearby ground rather than onto
    /// a wall or roof. Only falls back to `u32::MAX` Z tolerance on the origin
    /// cell (still rejecting `nswe == 0` closed cells) if no ground-level neighbor
    /// exists, handling steep open hills/valleys. Returns `None` if no loaded
    /// walkable cell exists within range; returns `Some((x, y, z))` when the
    /// origin region is unloaded and outside virtual obstacles.
    pub(super) fn nearest_walkable_point(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<(i32, i32, i32)> {
        let origin_loaded = self.has_region_for(x, y);
        let in_virtual = self.world.is_in_virtual_obstacle(x, y);
        if !origin_loaded && !in_virtual {
            return Some((x, y, z));
        }
        if origin_loaded && !in_virtual && self.world.stand_point_walkable(x, y, z, 128) == Some(true) {
            let fz = self.world.floor_z(x, y, z).unwrap_or(z);
            return Some((x, y, fz));
        }
        const DIRS: [(i32, i32); 8] = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ];
        let mut first_walkable: Option<(i32, i32, i32)> = None;
        for radius in [32i32, 64, 96, 128] {
            for (dx, dy) in DIRS {
                let cx = x.saturating_add(dx.saturating_mul(radius));
                let cy = y.saturating_add(dy.saturating_mul(radius));
                if self.world.is_in_virtual_obstacle(cx, cy) {
                    continue;
                }
                let neighbor_loaded = self.world.has_loaded_region(cx, cy);
                if origin_loaded {
                    if !neighbor_loaded {
                        continue;
                    }
                } else if !neighbor_loaded {
                    return Some((cx, cy, z));
                }
                if self.world.stand_point_walkable(cx, cy, z, 128) == Some(true) {
                    let fz = self.world.floor_z(cx, cy, z).unwrap_or(z);
                    if self.world.is_flat_cell_16u(cx, cy, fz) == Some(true) {
                        return Some((cx, cy, fz));
                    }
                    first_walkable.get_or_insert((cx, cy, fz));
                }
            }
            if let Some(pos) = first_walkable {
                return Some(pos);
            }
        }
        // Only fall back to wide Z tolerance when no ground-level neighbor exists
        // (steep open terrain >128u off interpolated Z, never raised walls beside ground).
        if origin_loaded
            && !in_virtual
            && self.world.stand_point_walkable(x, y, z, u32::MAX) == Some(true)
        {
            let fz = self.world.floor_z(x, y, z).unwrap_or(z);
            return Some((x, y, fz));
        }
        if origin_loaded && !in_virtual {
            let rx = (x >> 15) + 20;
            let ry = (y >> 15) + 18;
            let mut seed = u32::from_ne_bytes(x.to_ne_bytes()).wrapping_mul(31)
                ^ u32::from_ne_bytes(y.to_ne_bytes()).wrapping_mul(17)
                ^ u32::from_ne_bytes(z.to_ne_bytes());
            if let Some((tx, ty, tz)) = self.world.get_test_pos(rx, ry, z, || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                seed
            }) {
                let dx = i64::from(tx - x);
                let dy = i64::from(ty - y);
                if dx * dx + dy * dy <= 256 * 256
                    && !self.world.is_in_virtual_obstacle(tx, ty)
                    && self.world.stand_point_walkable(tx, ty, z, 128) == Some(true)
                    && let Some(fz) = self.world.floor_z(tx, ty, z)
                    && self.world.is_flat_cell_16u(tx, ty, fz) == Some(true)
                    && (fz - tz).abs() <= 16
                {
                    return Some((tx, ty, fz));
                }
            }
        }
        None
    }

    /// Checks line of sight between two world points, lazy-loading crossed
    /// `.l2j` regions on demand. Missing regions return `true` so servers
    /// without geodata files remain playable.
    pub(super) fn has_line_of_sight(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
    ) -> bool {
        let t0 = self.perf_start();
        let (garden_closed, siege_masks, clan_hall_closed_mask) = self.barrier_snapshot();
        let barriers = DynamicBarriers { garden_closed, siege_masks: &siege_masks, clan_hall_closed_mask };
        let start_rx = l2_geodata_core::region_x_of(from.0);
        let start_ry = l2_geodata_core::region_y_of(from.1);
        let end_rx = l2_geodata_core::region_x_of(to.0);
        let end_ry = l2_geodata_core::region_y_of(to.1);
        let mut clear = !self.world.fail_closed_missing_regions();
        if self.ensure_region_inner(start_rx, start_ry, false)
            && self.ensure_region_inner(end_rx, end_ry, false)
        {
            for _ in 0..16 {
                match self.world.has_line_of_sight(
                    f64::from(from.0),
                    f64::from(from.1),
                    f64::from(from.2),
                    f64::from(to.0),
                    f64::from(to.1),
                    f64::from(to.2),
                    barriers,
                ) {
                    l2_geodata_core::LosOutcome::Result(res) => {
                        clear = res;
                        break;
                    }
                    l2_geodata_core::LosOutcome::NeedRegion(rx, ry) => {
                        if !self.ensure_region_inner(rx, ry, false) {
                            break;
                        }
                    }
                }
            }
        }
        self.record_perf_since(t0);
        clear
    }

    /// Checks straight-line geodata walkability between two world points,
    /// lazy-loading crossed `.l2j` regions on demand. Missing regions return
    /// `true` so servers without geodata files remain playable.
    pub(super) fn can_walk_straight(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
    ) -> bool {
        self.walk_straight_end(from, to).0
    }

    /// Traces a straight-line geodata walk from `from` to `to`, returning
    /// `(reached, clamped_world_pos)` with `clamped_world_pos` at the center of
    /// the last walkable cell when blocked. Missing regions return `(true, to)`
    /// so servers without geodata files remain playable.
    pub(super) fn walk_straight_end(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
    ) -> (bool, (i32, i32, i32)) {
        let t0 = self.perf_start();
        let (garden_closed, siege_masks, clan_hall_closed_mask) = self.barrier_snapshot();
        let barriers = DynamicBarriers { garden_closed, siege_masks: &siege_masks, clan_hall_closed_mask };
        let start_rx = l2_geodata_core::region_x_of(from.0);
        let start_ry = l2_geodata_core::region_y_of(from.1);
        let end_rx = l2_geodata_core::region_x_of(to.0);
        let end_ry = l2_geodata_core::region_y_of(to.1);
        let mut can_walk = !self.world.fail_closed_missing_regions();
        let mut end_pos = if can_walk { to } else { from };
        if self.ensure_region_inner(start_rx, start_ry, false)
            && self.ensure_region_inner(end_rx, end_ry, false)
        {
            for _ in 0..16 {
                match self.world.walk_straight(
                    f64::from(from.0),
                    f64::from(from.1),
                    f64::from(from.2),
                    f64::from(to.0),
                    f64::from(to.1),
                    f64::from(to.2),
                    barriers,
                ) {
                    l2_geodata_core::WalkStraightOutcome::Result {
                        reached,
                        stop_cx,
                        stop_cy,
                        stop_cz,
                    } => {
                        can_walk = reached;
                        if !reached {
                            end_pos = (
                                stop_cx.saturating_mul(16).saturating_add(8),
                                stop_cy.saturating_mul(16).saturating_add(8),
                                super::f64_to_i32(stop_cz),
                            );
                        }
                        break;
                    }
                    l2_geodata_core::WalkStraightOutcome::NeedRegion(rx, ry) => {
                        if !self.ensure_region_inner(rx, ry, false) {
                            break;
                        }
                    }
                }
            }
        }
        self.record_perf_since(t0);
        (can_walk, end_pos)
    }

    #[cfg(test)]
    pub(super) fn register_test_region(
        &mut self,
        rx: i32,
        ry: i32,
        index: Vec<i32>,
        bytes: Vec<u8>,
    ) -> Result<(), &'static str> {
        let region = Arc::new(RegionData::new(index, bytes)?);
        self.world.register_shared_region(rx, ry, region)?;
        self.missing.remove(&(rx, ry));
        self.loaded.insert((rx, ry));
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn test_region_with_wall_block(
        floor_z: i16,
        wall_z: i16,
        wall_x: i32,
        wall_y: i32,
    ) -> (Vec<i32>, Vec<u8>) {
        let mut index = vec![0i32; BLOCKS];
        let fz = floor_z.to_le_bytes();
        let wz = wall_z.to_le_bytes();
        let bytes = vec![0u8, fz[0], fz[1], 0u8, wz[0], wz[1]];
        let block_x = (wall_x.rem_euclid(32768) >> 7) as usize;
        let block_y = (wall_y.rem_euclid(32768) >> 7) as usize;
        index[(block_x << 8) + block_y] = 3;
        (index, bytes)
    }

    /// Finds a walkable path, loading needed regions on demand.
    #[cfg_attr(not(feature = "bots"), allow(dead_code))]
    pub(super) fn find_path(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
    ) -> Option<Vec<(i32, i32, i32)>> {
        self.find_path_with_goal(from, to, 48.0, 128.0)
    }

    /// Finds a walkable path with explicit goal radius and Z tolerance.
    pub(super) fn find_path_with_goal(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
        goal_radius: f64,
        goal_z_tolerance: f64,
    ) -> Option<Vec<(i32, i32, i32)>> {
        self.find_path_with_options(from, to, 24_000, goal_radius, goal_z_tolerance)
    }

    /// Finds a walkable path with an explicit A* node budget, goal radius, and Z tolerance.
    pub(super) fn find_path_with_options(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
        max_nodes: u32,
        goal_radius: f64,
        goal_z_tolerance: f64,
    ) -> Option<Vec<(i32, i32, i32)>> {
        let t0 = self.perf_start();
        let opts = FindPathOptions {
            max_nodes,
            goal_radius,
            goal_z_tolerance,
            heuristic_weight: 1.25,
            preserve_turns: false,
        };
        let (garden_closed, siege_masks, clan_hall_closed_mask) = self.barrier_snapshot();
        let barriers = DynamicBarriers { garden_closed, siege_masks: &siege_masks, clan_hall_closed_mask };
        // The start/end regions must be present before A* can seed cells.
        let start_rx = (from.0 >> 15) + 20;
        let start_ry = (from.1 >> 15) + 18;
        let end_rx = (to.0 >> 15) + 20;
        let end_ry = (to.1 >> 15) + 18;
        let mut result = None;
        if self.ensure_region_inner(start_rx, start_ry, false)
            && self.ensure_region_inner(end_rx, end_ry, false)
        {
            for _ in 0..64 {
                match self.world.find_path(
                    f64::from(from.0),
                    f64::from(from.1),
                    f64::from(from.2),
                    f64::from(to.0),
                    f64::from(to.1),
                    f64::from(to.2),
                    opts,
                    barriers,
                ) {
                    FindPathOutcome::Found { points, .. } => {
                        // `opts.preserve_turns == false` means `l2-geodata-core::step_find_path`
                        // already performs walk-straight-preserving greedy string-pulling; return
                        // that minimal corner list verbatim instead of blindly index-thinning
                        // through walls or duplicating an O(K^2) pass here.
                        let out: Vec<(i32, i32, i32)> = points
                            .into_iter()
                            .map(|(x, y, z)| {
                                (
                                    x.round() as i32,
                                    y.round() as i32,
                                    z.round() as i32,
                                )
                            })
                            .collect();
                        result = Some(out);
                        break;
                    }
                    FindPathOutcome::NeedRegion(rx, ry) => {
                        if !self.ensure_region_inner(rx, ry, false) {
                            break;
                        }
                    }
                    FindPathOutcome::NotFound { .. } => break,
                }
            }
        }
        self.record_perf_since(t0);
        result
    }

    /// Configures whether missing/empty regions fail closed (blocking LOS and straight walk).
    #[allow(dead_code)]
    pub(super) fn set_fail_closed_missing_regions(&mut self, fail_closed: bool) {
        self.world.set_fail_closed_missing_regions(fail_closed);
    }

    /// Returns whether missing/empty regions currently fail closed.
    #[allow(dead_code)]
    pub(super) fn fail_closed_missing_regions(&self) -> bool {
        self.world.fail_closed_missing_regions()
    }

    /// Floating / swimming straight-line walk check (`MoveStraightFloating`).
    pub(super) fn walk_straight_floating_end(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
        surface_height: Option<f64>,
    ) -> (bool, (i32, i32, i32)) {
        let t0 = self.perf_start();
        let (garden_closed, siege_masks, clan_hall_closed_mask) = self.barrier_snapshot();
        let barriers = DynamicBarriers {
            garden_closed,
            siege_masks: &siege_masks,
            clan_hall_closed_mask,
        };
        let start_rx = l2_geodata_core::region_x_of(from.0);
        let start_ry = l2_geodata_core::region_y_of(from.1);
        let end_rx = l2_geodata_core::region_x_of(to.0);
        let end_ry = l2_geodata_core::region_y_of(to.1);
        let mut can_walk = !self.world.fail_closed_missing_regions();
        let mut end_pos = if can_walk { to } else { from };
        if self.ensure_region_inner(start_rx, start_ry, false)
            && self.ensure_region_inner(end_rx, end_ry, false)
        {
            for _ in 0..16 {
                match self.world.walk_straight_floating(
                    f64::from(from.0),
                    f64::from(from.1),
                    f64::from(from.2),
                    f64::from(to.0),
                    f64::from(to.1),
                    f64::from(to.2),
                    surface_height,
                    barriers,
                ) {
                    l2_geodata_core::WalkStraightOutcome::Result {
                        reached,
                        stop_cx,
                        stop_cy,
                        stop_cz,
                    } => {
                        can_walk = reached;
                        if !reached {
                            end_pos = (
                                stop_cx.saturating_mul(16).saturating_add(8),
                                stop_cy.saturating_mul(16).saturating_add(8),
                                super::f64_to_i32(stop_cz),
                            );
                        }
                        break;
                    }
                    l2_geodata_core::WalkStraightOutcome::NeedRegion(rx, ry) => {
                        if !self.ensure_region_inner(rx, ry, false) {
                            break;
                        }
                    }
                }
            }
        }
        self.record_perf_since(t0);
        (can_walk, end_pos)
    }

    /// Bidirectional straight-walk validation (`MoveStraightTest` both ways).
    pub(super) fn can_walk_straight_bidirectional(
        &mut self,
        a: (i32, i32, i32),
        b: (i32, i32, i32),
    ) -> bool {
        self.can_walk_straight(a, b) && self.can_walk_straight(b, a)
    }

    /// `GetTestPos`: probes up to 11 random cells inside region `(rx, ry)` for a
    /// `±16u` flat stand position.
    #[allow(dead_code)]
    pub(super) fn get_test_pos<R: FnMut() -> u32>(
        &mut self,
        rx: i32,
        ry: i32,
        fallback_z: i32,
        next_roll: R,
    ) -> Option<(i32, i32, i32)> {
        if !self.ensure_region(rx, ry) {
            return None;
        }
        self.world.get_test_pos(rx, ry, fallback_z, next_roll)
    }

    /// Returns whether `(x, y, query_z)` is flat (`|dz| < 16`) across all 8 neighbors.
    #[allow(dead_code)]
    pub(super) fn is_flat_cell_16u(&mut self, x: i32, y: i32, query_z: i32) -> Option<bool> {
        let rx = (x >> 15) + 20;
        let ry = (y >> 15) + 18;
        if !self.ensure_region(rx, ry) {
            return None;
        }
        self.world.is_flat_cell_16u(x, y, query_z)
    }

    /// Stamps `STATIC_FIELD_WATER` metadata across every loaded region intersecting each water
    /// zone's exact bounding box, ignoring unloaded regions and dry cells outside `[min_z, max_z]`.
    pub(super) fn stamp_water_zone_static_fields(
        &mut self,
        zones: &[l2_world_data::zones::WaterZone],
    ) -> usize {
        let mut marked = 0usize;
        for z in zones {
            let (min_x, raw_max_x) = (z.min_x.min(z.max_x), z.min_x.max(z.max_x));
            let (min_y, raw_max_y) = (z.min_y.min(z.max_y), z.min_y.max(z.max_y));
            let (max_x, max_y) = match z.shape {
                l2_world_data::zones::WaterZoneShape::Cuboid => (raw_max_x, raw_max_y),
                l2_world_data::zones::WaterZoneShape::NPoly => {
                    if raw_max_x == i32::MIN || raw_max_y == i32::MIN {
                        continue;
                    }
                    (raw_max_x - 1, raw_max_y - 1)
                }
            };
            if max_x < min_x || max_y < min_y {
                continue;
            }
            let rx_min = (min_x >> 15) + l2_geodata_core::REGION_OFFSET_X;
            let rx_max = (max_x >> 15) + l2_geodata_core::REGION_OFFSET_X;
            let ry_min = (min_y >> 15) + l2_geodata_core::REGION_OFFSET_Y;
            let ry_max = (max_y >> 15) + l2_geodata_core::REGION_OFFSET_Y;
            for rx in rx_min..=rx_max {
                for ry in ry_min..=ry_max {
                    let r_min_x = (rx - l2_geodata_core::REGION_OFFSET_X) << 15;
                    let r_max_x = r_min_x + 32_767;
                    let r_min_y = (ry - l2_geodata_core::REGION_OFFSET_Y) << 15;
                    let r_max_y = r_min_y + 32_767;
                    if !self.world.has_loaded_region(r_min_x, r_min_y) {
                        continue;
                    }
                    marked += self.world.register_static_water_box(
                        min_x.max(r_min_x),
                        min_y.max(r_min_y),
                        max_x.min(r_max_x),
                        max_y.min(r_max_y),
                        z.min_z,
                        z.max_z,
                        true,
                        0x01,
                    );
                }
            }
        }
        marked
    }

    /// Returns `true` when `(x, y, z)` lies strictly inside a stamped static water box.
    pub(super) fn is_in_static_water(&self, x: i32, y: i32, z: i32) -> bool {
        self.world.is_in_static_water(x, y, z)
    }

    /// Returns static water zone bounds `(min_z, max_z)` stamped at exact `(x, y)`, if any.
    #[cfg(test)]
    pub(super) fn static_water_bounds_at(&self, x: i32, y: i32) -> Option<(i16, i16)> {
        self.world.static_water_bounds_at(x, y)
    }

    /// `GetPassingPosOnSight`: checks straight-line walk within `4096u`, then
    /// tests the 10-slot sight history ring for a mutually visible stepping stone,
    /// and finally falls back to a bounded 1,000-node A* search.
    pub(super) fn find_passing_pos_on_sight(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
        sight_ring: &l2_hot_world_core::npc_ai::SightPosRing,
    ) -> Option<(i32, i32, i32)> {
        use l2_hot_world_core::npc_ai::{
            PASSING_POS_MAX_SIGHT_DIST, PASSING_POS_PATHFIND_MAX_NODES,
        };
        let dist_3d = |a: (i32, i32, i32), b: (i32, i32, i32)| -> f64 {
            let dx = f64::from(b.0 - a.0);
            let dy = f64::from(b.1 - a.1);
            let dz = f64::from(b.2 - a.2);
            (dx * dx + dy * dy + dz * dz).sqrt()
        };
        if dist_3d(from, to) <= PASSING_POS_MAX_SIGHT_DIST && self.can_walk_straight(from, to) {
            return Some(to);
        }
        for stone in sight_ring.iter_recent() {
            if stone == from {
                continue;
            }
            if dist_3d(from, stone) <= PASSING_POS_MAX_SIGHT_DIST
                && dist_3d(stone, to) <= PASSING_POS_MAX_SIGHT_DIST
                && self.can_walk_straight(from, stone)
                && self.can_walk_straight(stone, to)
            {
                return Some(stone);
            }
        }
        let path = self.find_path_with_options(
            from,
            to,
            PASSING_POS_PATHFIND_MAX_NODES,
            48.0,
            128.0,
        )?;
        path.into_iter().find(|&pt| pt != from)
    }
}

/// Hydrates all Garden of Eva timed doors (`800_000..=899_999`) from `world_data`
/// and starts the 420s auto-open/close cycle in the `Open` state to avoid boot lockout.
pub(super) fn hydrate_garden_of_eva_doors(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    geodata: &mut NativeGeodata,
    now_ms: u64,
) {
    npc_world.garden_of_eva_doors.clear();
    if world_data.garden_of_eva_doors.is_empty() {
        npc_world.garden_of_eva_cycle = GardenDoorCycle::inactive();
        geodata.set_garden_closed(false);
        return;
    }
    let mut next_oid = INITIAL_GOE_DOOR_OBJECT_ID;
    let mut bounds_list = Vec::with_capacity(world_data.garden_of_eva_doors.len());
    let mut auto_open_ms = l2_geodata_core::GARDEN_OF_EVA_CYCLE_MS;
    let mut auto_close_ms = l2_geodata_core::GARDEN_OF_EVA_CYCLE_MS;
    for (idx, def) in world_data.garden_of_eva_doors.iter().enumerate() {
        if next_oid > MAX_GOE_DOOR_OBJECT_ID {
            eprintln!("garden_of_eva_doors: object ID pool exhausted at {next_oid}");
            break;
        }
        if idx == 0 {
            auto_open_ms = def.auto_open_delay_ms;
            auto_close_ms = def.auto_close_delay_ms;
        }
        let oid = next_oid;
        next_oid = next_oid.saturating_add(1);
        bounds_list.push(def.bounds);
        npc_world.garden_of_eva_doors.insert(
            oid,
            GardenOfEvaDoorState {
                object_id: oid,
                door_id: def.id,
                x: f64::from(def.loc_x),
                y: f64::from(def.loc_y),
                z: f64::from(def.loc_z),
                max_hp: def.max_hp,
                open: true,
            },
        );
    }
    npc_world.garden_of_eva_cycle = GardenDoorCycle::new(true, auto_open_ms, auto_close_ms, now_ms);
    let closed = npc_world.garden_of_eva_cycle.is_closed();
    geodata.hydrate_garden_of_eva_barriers(bounds_list, closed);
}

/// Syncs Garden of Eva doors into/out of a player's AOI via `DoorInfo` (`0x4c`)
/// and `DeleteObject` (`0x12`), kept separate from siege and clan-hall doors.
pub(super) fn sync_garden_of_eva_door_aoi(
    state: &mut WorldState,
    conn_id: u64,
    px: f64,
    py: f64,
    pz: f64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.npc_world.garden_of_eva_doors.is_empty() {
        return;
    }
    let radius_sq = aoi_radius * aoi_radius;
    let mut arrived = Vec::new();
    let mut departed = Vec::new();
    let Some(session) = state.sessions.get(&conn_id) else {
        return;
    };
    for door in state.npc_world.garden_of_eva_doors.values() {
        let dx = door.x - px;
        let dy = door.y - py;
        let dz = (door.z - pz).abs();
        let in_range = dx * dx + dy * dy <= radius_sq && dz <= 1200.0;
        let known = session.known_goe_doors.contains(&door.object_id);
        if in_range && !known {
            arrived.push(door.clone());
        } else if !in_range && known {
            departed.push(door.object_id);
        }
    }
    for door in arrived {
        let max_hp = i32::try_from(door.max_hp.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX);
        let pkt = encode_door_info(door.object_id as i32, door.door_id as i32);
        let status = encode_door_status_update(
            door.object_id as i32,
            door.open,
            0,
            false,
            door.door_id as i32,
            max_hp,
            max_hp,
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &status, outbound);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_goe_doors.insert(door.object_id);
        }
    }
    for oid in departed {
        let del = encode_delete_ob(oid as i32);
        queue_send(&mut state.sessions, conn_id, &del, outbound);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_goe_doors.remove(&oid);
        }
    }
}

/// Advances the Garden of Eva 420s door cycle; on flip updates `SharedDynamicBarriers`
/// lock-free and broadcasts `DoorStatusUpdate` (`0x4d`) to all viewers knowing each door.
pub(super) fn tick_garden_of_eva_doors(
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(new_state) = state.npc_world.garden_of_eva_cycle.tick(now_ms) else {
        return false;
    };
    let open = new_state == GardenDoorState::Open;
    state.geodata.set_garden_closed(!open);
    let mut packets = Vec::with_capacity(state.npc_world.garden_of_eva_doors.len());
    for door in state.npc_world.garden_of_eva_doors.values_mut() {
        door.open = open;
        let max_hp = i32::try_from(door.max_hp.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX);
        let pkt = encode_door_status_update(
            door.object_id as i32,
            open,
            0,
            false,
            door.door_id as i32,
            max_hp,
            max_hp,
        );
        packets.push((door.object_id, pkt));
    }
    for (oid, pkt) in packets {
        for (&cid, session) in state.sessions.iter_mut() {
            if session.phase != ConnPhase::InWorld || !session.known_goe_doors.contains(&oid) {
                continue;
            }
            if let Some(framed) = session.frame_outbound(&pkt) {
                outbound.push(OutboundCmd::Send(cid, framed));
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_region(z: i16) -> (Vec<i32>, Vec<u8>) {
        let index = vec![0i32; BLOCKS];
        let zb = z.to_le_bytes();
        let bytes = vec![0u8, zb[0], zb[1]];
        (index, bytes)
    }

    fn flat_region_with_wall_block(
        floor_z: i16,
        wall_z: i16,
        wall_x: i32,
        wall_y: i32,
    ) -> (Vec<i32>, Vec<u8>) {
        let mut index = vec![0i32; BLOCKS];
        let fz = floor_z.to_le_bytes();
        let wz = wall_z.to_le_bytes();
        let bytes = vec![0u8, fz[0], fz[1], 0u8, wz[0], wz[1]];
        let block_x = (wall_x >> 7) as usize;
        let block_y = (wall_y >> 7) as usize;
        index[(block_x << 8) + block_y] = 3;
        (index, bytes)
    }

    #[test]
    fn floor_z_has_region_and_line_of_sight() {
        let mut geo = NativeGeodata::new(PathBuf::from("/nonexistent-geodata-dir"));
        // Missing region returns false for has_region_for, None for floor_z, and true for LOS.
        assert!(!geo.has_region_for(100, 100));
        assert_eq!(geo.floor_z(100, 100, 0), None);
        assert!(geo.has_line_of_sight((100, 100, 0), (500, 100, 0)));
        // Out-of-bounds region indices are rejected without polluting `missing`.
        assert!(!geo.ensure_region(-1, 18));
        assert!(!geo.ensure_region(41, 18));
        assert!(!geo.ensure_region(20, -1));
        assert!(!geo.ensure_region(20, 41));
        assert!(!geo.missing.contains(&(-1, 18)));
        assert!(!geo.missing.contains(&(41, 18)));

        // Flat region at z = -200 covers (0..32768, 0..32768) => (20, 18).
        let (idx, bytes) = flat_region(-200);
        geo.register_test_region(20, 18, idx, bytes).unwrap();
        assert!(geo.has_region_for(100, 100));
        assert_eq!(geo.floor_z(100, 100, -150), Some(-200));
        assert!(geo.has_line_of_sight((100, 100, -200), (600, 100, -200)));

        // Raise a wall block at world x in [256, 384), y in [0, 128) to z = 200 -> blocks LOS.
        let (widx, wbytes) = flat_region_with_wall_block(-200, 200, 300, 100);
        geo.register_test_region(20, 18, widx, wbytes).unwrap();
        assert_eq!(geo.floor_z(300, 100, 180), Some(200));
        assert!(!geo.has_line_of_sight((100, 100, -200), (600, 100, -200)));
        // Unobstructed parallel line stays clear.
        assert!(geo.has_line_of_sight((100, 400, -200), (600, 400, -200)));
    }

    #[test]
    fn is_walkable_stand_point_and_shared_cache() {
        let mut geo1 = NativeGeodata::new(PathBuf::from("/nonexistent-geodata-dir"));
        // Missing region gracefully returns true (Mode B).
        assert!(geo1.is_walkable_stand_point(100, 100, -200));
        // Talking Island obelisk interior rejected even without .l2j region file.
        assert!(!geo1.is_walkable_stand_point(-84260, 242980, -3730));
        assert!(geo1.is_walkable_stand_point(-84600, 244300, -3730));

        // Cliff / Z-mismatch (incl. extreme i32::MIN overflow safety) rejected when region is loaded.
        let (idx, bytes) = flat_region(-200);
        let cache = geo1.shared_cache();
        let region = Arc::new(RegionData::new(idx, bytes).unwrap());
        cache.lock().unwrap().insert((20, 18), Arc::clone(&region));

        let mut geo2 =
            NativeGeodata::new_with_cache(PathBuf::from("/nonexistent-geodata-dir"), cache);
        assert!(geo2.has_region_for(100, 100));
        assert!(geo2.is_walkable_stand_point(100, 100, -200));
        assert!(!geo2.is_walkable_stand_point(100, 100, 200));
        assert!(!geo2.is_walkable_stand_point(100, 100, i32::MIN));

        // Closed cell (nswe == 0) in a complex block (type 1) rejected while neighboring open cell passes.
        let mut c_index = vec![0i32; BLOCKS];
        // Block 0 = flat floor at z=-200 (nswe=0xf), block (1,0) = complex block of 64 cells all nswe=0.
        let mut c_bytes = vec![0u8, (-200i16).to_le_bytes()[0], (-200i16).to_le_bytes()[1]];
        c_index[1 << 8] = c_bytes.len() as i32;
        c_bytes.push(1u8); // complex block
        let closed_cell: i16 = (-200i16) << 1; // nswe = 0
        for _ in 0..64 {
            c_bytes.extend_from_slice(&closed_cell.to_le_bytes());
        }
        geo2.register_test_region(20, 18, c_index, c_bytes).unwrap();
        assert!(geo2.is_walkable_stand_point(64, 64, -200));
        assert!(!geo2.is_walkable_stand_point(128 + 64, 64, -200));

        // Non-TI virtual obstacle registered on GeodataWorld is also enforced.
        geo2.world
            .set_region_obstacles(
                20,
                18,
                vec![ObstacleShape::Circle {
                    x: 64.0,
                    y: 64.0,
                    r_sq: 100.0,
                }],
            )
            .unwrap();
        assert!(!geo2.is_walkable_stand_point(64, 64, -200));
    }

    #[test]
    fn nearest_walkable_point_snaps_off_wall_and_respects_loaded_regions() {
        let mut geo = NativeGeodata::new(PathBuf::from("/nonexistent-geodata-dir"));
        // Build region (20, 18) with floor z=-200 and a closed complex-block (nswe=0)
        // wall at block (0, 7) (x=0..127, y=896..1023) plus a 3x3 closed complex wall
        // at blocks (1..=3, 1..=3) (x=128..511, y=128..511) for None testing.
        let mut index = vec![0i32; BLOCKS];
        let fz = (-200i16).to_le_bytes();
        let mut bytes = vec![0u8, fz[0], fz[1]];
        let closed_offset = bytes.len() as i32;
        bytes.push(1u8); // complex block
        let closed_cell: i16 = (-200i16) << 1; // nswe = 0
        for _ in 0..64 {
            bytes.extend_from_slice(&closed_cell.to_le_bytes());
        }
        index[(0usize << 8) + 7] = closed_offset;
        for bx in 1..=3usize {
            for by in 1..=3usize {
                index[(bx << 8) + by] = closed_offset;
            }
        }
        geo.register_test_region(20, 18, index, bytes).unwrap();

        // Border wall at (0, 900, -200) with region (19, 18) unloaded must snap
        // strictly inside loaded region (20, 18) (x >= 0), never into x < 0.
        assert!(!geo.is_walkable_stand_point(0, 900, -200));
        let snapped = geo
            .nearest_walkable_point(0, 900, -200)
            .expect("border wall must snap into loaded region (20, 18)");
        assert!(snapped.0 >= 0, "must not snap across border into unloaded region (got {snapped:?})");
        assert!(geo.has_region_for(snapped.0, snapped.1));
        assert!(geo.is_walkable_stand_point(snapped.0, snapped.1, snapped.2));

        // Open terrain with >128u Z mismatch snaps cleanly to floor_z=-200
        // (no ground-level neighbor within 128u).
        assert_eq!(
            geo.nearest_walkable_point(700, 900, -500),
            Some((700, 900, -200))
        );

        // Raised flat wall block (btype=0, nswe=15, wall_z=200) beside ground=-200
        // must snap OFF the wall down to floor=-200 (never accept wall_z=200).
        let (f_idx, f_bytes) = NativeGeodata::test_region_with_wall_block(-200, 200, 900, 900);
        geo.register_test_region(20, 18, f_idx, f_bytes).unwrap();
        let off_flat_wall = geo
            .nearest_walkable_point(900, 900, -200)
            .expect("flat wall beside ground must snap off wall");
        assert_eq!(off_flat_wall.2, -200, "must snap down to ground=-200, not raised wall_z=200");
        assert!(geo.is_walkable_stand_point(off_flat_wall.0, off_flat_wall.1, off_flat_wall.2));
        // Restore complex-wall fixture for surrounded None assertion below.
        let mut index = vec![0i32; BLOCKS];
        let fz = (-200i16).to_le_bytes();
        let mut bytes = vec![0u8, fz[0], fz[1]];
        let closed_offset = bytes.len() as i32;
        bytes.push(1u8);
        let closed_cell: i16 = (-200i16) << 1;
        for _ in 0..64 {
            bytes.extend_from_slice(&closed_cell.to_le_bytes());
        }
        for bx in 1..=3usize {
            for by in 1..=3usize {
                index[(bx << 8) + by] = closed_offset;
            }
        }
        geo.register_test_region(20, 18, index, bytes).unwrap();

        // Surrounded closed complex-block center returns None (fast-rejects A*).
        assert_eq!(geo.nearest_walkable_point(320, 320, -200), None);

        // Unloaded region outside virtual obstacle returns input verbatim.
        assert_eq!(
            geo.nearest_walkable_point(170_000, 170_000, -3_000),
            Some((170_000, 170_000, -3_000))
        );

        // Unloaded origin inside a virtual obstacle (TI obelisk edge) nudges outside.
        assert!(geo.world.is_in_virtual_obstacle(-83_980, 243_037));
        let escaped = geo
            .nearest_walkable_point(-83_980, 243_037, -3_730)
            .expect("unloaded virtual-obstacle point should nudge outside");
        assert!(!geo.world.is_in_virtual_obstacle(escaped.0, escaped.1));
    }

    #[test]
    fn siege_dynamic_barriers_seal_double_gate_seams_and_sync_across_instances() {
        let mut geo_main = NativeGeodata::new(PathBuf::from("/nonexistent-geodata-dir"));
        let mut geo_worker = NativeGeodata::new_with_shared(
            PathBuf::from("/nonexistent-geodata-dir"),
            geo_main.shared_cache(),
            geo_main.shared_barriers(),
        );
        let (idx, bytes) = flat_region(-2787);
        geo_main.register_test_region(19, 21, idx.clone(), bytes.clone()).unwrap();
        geo_worker.register_test_region(19, 21, idx, bytes).unwrap();
        // Closed Gludio outer gate leaf and center seam (-18350 / -18351) both block LOS on both instances.
        assert!(!geo_main.has_line_of_sight((-18416, 112965, -2787), (-18416, 113165, -2787)));
        assert!(!geo_worker.has_line_of_sight((-18416, 112965, -2787), (-18416, 113165, -2787)));
        // Inner gate 2-unit seam at x=-18113 (between -18114 and -18112) is sealed by +/-1 leaf padding.
        assert!(!geo_main.has_line_of_sight((-18113, 110420, -2535), (-18113, 110620, -2535)));
        assert!(!geo_worker.has_line_of_sight((-18113, 110420, -2535), (-18113, 110620, -2535)));
        assert!(!geo_worker.has_line_of_sight((-18201, 110544, -2560), (-18180, 110200, -2512)));
        // Breaching castle 1 doors on main thread immediately unblocks the worker sharing barriers.
        geo_main.set_siege_mask(1, 0);
        assert!(geo_main.has_line_of_sight((-18416, 112965, -2787), (-18416, 113165, -2787)));
        assert!(geo_worker.has_line_of_sight((-18416, 112965, -2787), (-18416, 113165, -2787)));
        assert!(geo_worker.has_line_of_sight((-18113, 110420, -2535), (-18113, 110620, -2535)));
        assert!(geo_worker.has_line_of_sight((-18201, 110544, -2560), (-18180, 110200, -2512)));
    }

    #[test]
    fn real_gludio_geodata_blocks_closed_outer_gates_and_wall_cell() {
        let geo_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/Geodata");
        if !geo_dir.join("19_21.l2j").is_file() {
            return;
        }
        let (_, default_masks) = build_siege_castle_barriers();
        let mut geo = NativeGeodata::new(geo_dir);
        // Closed Gludio outer double gates 19210001 (-18416) and 19210002 (-18284) block walk and LOS.
        for x in [-18_416, -18_284] {
            let (reached, end_pos) =
                geo.walk_straight_end((x, 112_980, -2_761), (x, 113_180, -2_761));
            assert!(
                !reached && end_pos.1 <= 113_071,
                "closed Gludio gate at x={x} allowed walk_straight_end: reached={reached} end={end_pos:?}"
            );
            assert!(
                !geo.has_line_of_sight((x, 112_980, -2_761), (x, 113_180, -2_761)),
                "closed Gludio gate at x={x} allowed LOS"
            );
        }
        // Open both outer gate leaves (bits 0 and 1): walk and LOS clear, while stone wall west stays blocked.
        geo.set_siege_mask(1, default_masks[0] & !0b11);
        for x in [-18_416, -18_284] {
            assert!(
                geo.can_walk_straight((x, 112_980, -2_761), (x, 113_180, -2_761)),
                "open Gludio gate at x={x} blocked walk_straight"
            );
            assert!(
                geo.has_line_of_sight((x, 112_980, -2_761), (x, 113_180, -2_761)),
                "open Gludio gate at x={x} blocked LOS"
            );
        }
        // Stone wall west of outer gate (-18496, 113065) has nswe=0 on real 19_21.l2j.
        assert!(geo.is_walkable_stand_point(-18_416, 113_065, -2_761));
        assert!(!geo.is_walkable_stand_point(-18_496, 113_065, -2_768));
        assert!(!geo.can_walk_straight((-18_416, 113_065, -2_761), (-18_496, 113_065, -2_768)));
    }

    #[test]
    fn clan_hall_door_barriers_flip_walk_and_los_on_real_geodata() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo_dir = data_dir.join("Geodata");
        if !geo_dir.join("22_22.l2j").exists() || !geo_dir.join("19_21.l2j").exists() {
            return;
        }
        let world_data = crate::data_loader::LoadedWorldData::load_from_dir(&data_dir)
            .expect("load data dir");
        assert!(
            world_data.clan_hall_doors.len() >= 58,
            "expected >=58 clan hall doors"
        );
        let mut geo_main = NativeGeodata::new(geo_dir.clone());
        let mut geo_worker_pre = NativeGeodata::new_with_shared(
            geo_dir.clone(),
            geo_main.shared_cache(),
            geo_main.shared_barriers(),
        );
        let open_none = HashMap::new();
        geo_main.hydrate_clan_hall_barriers(&world_data.clan_hall_doors, &open_none);
        assert_eq!(geo_main.clan_hall_bit_by_id.len(), 27, "all 27 clan halls need barriers");
        let mut geo_worker_post = NativeGeodata::new_with_shared(
            geo_dir,
            geo_main.shared_cache(),
            geo_main.shared_barriers(),
        );
        assert!(
            geo_worker_post.ch_barriers_synced,
            "worker created after hydration must sync clan hall barriers in new_with_shared"
        );
        assert!(
            !geo_worker_pre.ch_barriers_synced,
            "pre-hydration worker starts unsynced and must lazily sync on first query"
        );

        // Giran Mithril Chamber (hall 44) on real 22_22.l2j: outside (83664,145328) -> inside (83536,145328).
        let g_out = (83_664, 145_328, -3_392);
        let g_in = (83_536, 145_328, -3_392);
        let crosses_ch44_door = |path: &[(i32, i32, i32)]| {
            path.windows(2).any(|w| {
                let (a, b) = (w[0], w[1]);
                (a.0 > 83_600 && b.0 <= 83_600) || (a.0 <= 83_600 && b.0 > 83_600)
            })
        };
        assert!(!geo_main.can_walk_straight(g_out, g_in), "closed CH 44 must block walk");
        assert!(!geo_main.has_line_of_sight(g_out, g_in), "closed CH 44 must block LOS");
        assert!(!geo_worker_pre.can_walk_straight(g_out, g_in), "pre-hydration worker must lazily sync and block closed CH 44");
        assert!(geo_worker_pre.ch_barriers_synced, "pre-hydration worker must mark ch_barriers_synced after query");
        assert!(!geo_worker_post.can_walk_straight(g_out, g_in), "post-hydration worker must block closed CH 44");
        if let Some(p) = geo_worker_post.find_path(g_out, g_in) {
            assert!(!crosses_ch44_door(&p), "worker A* routed straight through closed CH 44 doorway: {p:?}");
        }
        geo_main.set_clan_hall_door_open(44, true);
        assert!(geo_main.can_walk_straight(g_out, g_in), "open CH 44 must allow walk");
        assert!(geo_main.has_line_of_sight(g_out, g_in), "open CH 44 must allow LOS");
        assert!(geo_worker_pre.can_walk_straight(g_out, g_in), "pre-hydration worker must observe open CH 44");
        assert!(geo_worker_post.can_walk_straight(g_out, g_in), "post-hydration worker must observe open CH 44");
        assert!(geo_worker_post.find_path(g_out, g_in).is_some(), "worker A* must route through open CH 44 doorway");
        geo_main.set_clan_hall_door_open(44, false);
        assert!(!geo_main.can_walk_straight(g_out, g_in), "re-closed CH 44 must block walk");
        assert!(!geo_main.has_line_of_sight(g_out, g_in), "re-closed CH 44 must block LOS");
        assert!(!geo_worker_post.can_walk_straight(g_out, g_in), "post-hydration worker must observe re-closed CH 44");
        if let Some(p) = geo_worker_post.find_path(g_out, g_in) {
            assert!(!crosses_ch44_door(&p), "worker A* routed through re-closed CH 44 doorway: {p:?}");
        }

        // Gludio Moonstone Hall (hall 22) on real 19_21.l2j: outside (-15952,123792) -> inside (-15952,123664).
        let m_out = (-15_952, 123_792, -3_112);
        let m_in = (-15_952, 123_664, -3_104);
        assert!(!geo_main.can_walk_straight(m_out, m_in), "closed CH 22 must block walk");
        assert!(!geo_main.has_line_of_sight(m_out, m_in), "closed CH 22 must block LOS");
        geo_main.set_clan_hall_door_open(22, true);
        assert!(geo_main.can_walk_straight(m_out, m_in), "open CH 22 must allow walk");
        assert!(geo_main.has_line_of_sight(m_out, m_in), "open CH 22 must allow LOS");
        geo_main.set_clan_hall_door_open(22, false);
        assert!(!geo_main.can_walk_straight(m_out, m_in), "re-closed CH 22 must block walk");
    }


    #[test]
    fn garden_of_eva_doors_sync_barriers_across_threads_and_broadcast_cycle() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("garden_of_eva_doors");
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load data dir");
        assert_eq!(world_data.garden_of_eva_doors.len(), 24);
        let bounds: Vec<[f64; 6]> = world_data.garden_of_eva_doors.iter().map(|d| d.bounds).collect();
        assert_eq!(l2_geodata_core::garden_of_eva_zero_width_walls(&bounds), 1);

        let mut state = runtime.state.lock().unwrap();
        let boot_ms = 1_000u64;
        let mut geo_worker_pre = NativeGeodata::new_with_shared(
            PathBuf::new(),
            state.geodata.shared_cache(),
            state.geodata.shared_barriers(),
        );
        {
            let ws = &mut *state;
            hydrate_garden_of_eva_doors(&world_data, &mut ws.npc_world, &mut ws.geodata, boot_ms);
        }
        assert_eq!(state.npc_world.garden_of_eva_doors.len(), 24);
        assert_eq!(state.npc_world.garden_of_eva_cycle.state(), GardenDoorState::Open);

        let mut geo_worker_post = NativeGeodata::new_with_shared(
            PathBuf::new(),
            state.geodata.shared_cache(),
            state.geodata.shared_barriers(),
        );
        assert!(geo_worker_post.garden_doors_synced);

        // Register flat regions around goe_001 (86226, 247063, -8584).
        let z = -8589i16;
        let zb = z.to_le_bytes();
        let flat = vec![0u8, zb[0], zb[1]];
        let rx = l2_geodata_core::region_x_of(86_226);
        let ry = l2_geodata_core::region_y_of(247_063);
        state.geodata.register_test_region(rx, ry, vec![0i32; 65536], flat.clone()).expect("register main test region");
        geo_worker_pre.register_test_region(rx, ry, vec![0i32; 65536], flat.clone()).expect("register worker_pre test region");
        geo_worker_post.register_test_region(rx, ry, vec![0i32; 65536], flat).expect("register worker_post test region");

        let p_a = (86_025, 247_062, -8_589);
        let p_b = (86_425, 247_062, -8_589);
        assert!(state.geodata.has_line_of_sight(p_a, p_b), "boot Open state must allow LOS");
        assert!(geo_worker_pre.has_line_of_sight(p_a, p_b));
        assert!(geo_worker_pre.garden_doors_synced, "pre-hydration worker must lazily sync");
        assert!(geo_worker_post.has_line_of_sight(p_a, p_b));

        super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-goe-1", "HeadlessGoe1", 50,
        );
        super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 2, "headless-goe-2", "HeadlessGoe2", 50,
        );

        let mut aoi_out = Vec::new();
        sync_garden_of_eva_door_aoi(&mut state, 1, 86_226.0, 247_063.0, -8_584.0, 2_000.0, &mut aoi_out);
        sync_garden_of_eva_door_aoi(&mut state, 2, 0.0, 0.0, 0.0, 2_000.0, &mut aoi_out);
        let goe_001_oid = state
            .npc_world
            .garden_of_eva_doors
            .values()
            .find(|d| d.door_id == 22_250_001)
            .expect("goe_001")
            .object_id;
        assert!(state.sessions[&1].known_goe_doors.contains(&goe_001_oid));
        assert!(state.sessions[&2].known_goe_doors.is_empty());
        let saw_door_info = aoi_out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 11 => {
                raw[2] == 0x4c
                    && i32::from_le_bytes([raw[3], raw[4], raw[5], raw[6]]) == goe_001_oid as i32
                    && i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]) == 22_250_001
            }
            _ => false,
        });
        assert!(saw_door_info, "expected DoorInfo (0x4c) for goe_001");

        // Negative control: before 420s boundary, nothing flips.
        let mut out_early = Vec::new();
        assert!(!tick_garden_of_eva_doors(&mut state, boot_ms + 419_999, &mut out_early));
        assert!(out_early.is_empty());
        assert!(state.geodata.has_line_of_sight(p_a, p_b));

        // Positive control: at 420s boundary, closes atomically across all threads and broadcasts 0x4d closed (wire 1).
        let mut out_close = Vec::new();
        assert!(tick_garden_of_eva_doors(&mut state, boot_ms + 420_000, &mut out_close));
        assert!(!state.geodata.has_line_of_sight(p_a, p_b), "closed GoE must block main-thread LOS");
        assert!(!geo_worker_pre.has_line_of_sight(p_a, p_b), "closed GoE must block pre-hydration worker");
        assert!(!geo_worker_post.has_line_of_sight(p_a, p_b), "closed GoE must block post-hydration worker");
        let saw_closed = out_close.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 23 => {
                raw[2] == 0x4d
                    && i32::from_le_bytes([raw[3], raw[4], raw[5], raw[6]]) == goe_001_oid as i32
                    && i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]) == 1
                    && i32::from_le_bytes([raw[19], raw[20], raw[21], raw[22]]) == 22_250_001
            }
            _ => false,
        });
        assert!(saw_closed, "expected DoorStatusUpdate (0x4d) closed=1 for viewer 1");
        assert!(
            out_close.iter().all(|cmd| !matches!(cmd, OutboundCmd::Send(2, _))),
            "far viewer must not receive GoE DoorStatusUpdate"
        );

        // Positive control: at 840s boundary, reopens across all threads and broadcasts 0x4d open (wire 0).
        let mut out_open = Vec::new();
        assert!(tick_garden_of_eva_doors(&mut state, boot_ms + 840_000, &mut out_open));
        assert!(state.geodata.has_line_of_sight(p_a, p_b), "reopened GoE must allow main-thread LOS");
        assert!(geo_worker_post.has_line_of_sight(p_a, p_b), "reopened GoE must allow worker LOS");
        let saw_open = out_open.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 23 => {
                raw[2] == 0x4d
                    && i32::from_le_bytes([raw[3], raw[4], raw[5], raw[6]]) == goe_001_oid as i32
                    && i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]) == 0
                    && i32::from_le_bytes([raw[19], raw[20], raw[21], raw[22]]) == 22_250_001
            }
            _ => false,
        });
        assert!(saw_open, "expected DoorStatusUpdate (0x4d) open=0 for viewer 1");

        // Departing AOI emits DeleteObject (0x12) and clears known_goe_doors.
        let mut out_depart = Vec::new();
        sync_garden_of_eva_door_aoi(&mut state, 1, 0.0, 0.0, 0.0, 2_000.0, &mut out_depart);
        assert!(state.sessions[&1].known_goe_doors.is_empty());
        assert!(out_depart.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 7 => {
                raw[2] == 0x12 && i32::from_le_bytes([raw[3], raw[4], raw[5], raw[6]]) == goe_001_oid as i32
            }
            _ => false,
        }));
    }

    #[test]
    fn stamp_water_zone_checks_middle_regions_and_excludes_dry_cells_above_max_z() {
        let mut geo = NativeGeodata::new(std::path::PathBuf::new());
        // Load ONLY middle region (21, 18) -> world x in [32768, 65535], y in [0, 32767].
        // Leave corner regions (20, 18) and (22, 18) unloaded.
        let mut index = vec![0i32; BLOCKS];
        // Block (0, 0) = flat floor at z=-200 (inside water [-300, -100]).
        let wet_z = (-200i16).to_le_bytes();
        // Block (1, 0) = dry raised floor at z=50 (above max_z=-100).
        let dry_z = (50i16).to_le_bytes();
        let bytes = vec![0u8, wet_z[0], wet_z[1], 0u8, dry_z[0], dry_z[1]];
        index[256] = 3; // block (1, 0)
        geo.register_test_region(21, 18, index, bytes).unwrap();

        let zone = l2_world_data::zones::WaterZone {
            id: 99,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 0,      // unloaded region (20, 18)
            max_x: 70_000, // unloaded region (22, 18)
            min_y: 0,
            max_y: 120,
            min_z: -300,
            max_z: -100,
        };
        let marked = geo.stamp_water_zone_static_fields(&[zone]);
        assert!(marked > 0, "middle loaded region must be stamped even when corners are unloaded");
        assert_eq!(geo.static_water_bounds_at(32_776, 8), Some((-300, -100)));
        assert_eq!(
            geo.static_water_bounds_at(32_768 + 128 + 8, 8),
            None,
            "dry terrain above max_z must not be stamped as water"
        );
    }

    #[test]
    fn world_door_barriers_register_and_toggle_zaken_toi_and_spa_agit() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo_dir = data_dir.join("Geodata");
        if !geo_dir.join("21_24.l2j").exists()
            || !geo_dir.join("23_18.l2j").exists()
            || !geo_dir.join("24_14.l2j").exists()
        {
            return;
        }
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load data dir");
        let mut geo_main = NativeGeodata::new(geo_dir.clone());
        let mut geo_worker_pre = NativeGeodata::new_with_shared(
            geo_dir.clone(),
            geo_main.shared_cache(),
            geo_main.shared_barriers(),
        );
        geo_main.hydrate_clan_hall_barriers_with_sepulcher(
            &world_data.clan_hall_doors,
            &HashMap::new(),
            &world_data.world_doors,
        );
        let mut geo_worker_post = NativeGeodata::new_with_shared(
            geo_dir,
            geo_main.shared_cache(),
            geo_main.shared_barriers(),
        );
        assert_eq!(geo_main.clan_hall_bit_by_id.len(), 27);
        assert_eq!(
            geo_main.world_door_bit_by_id.len(),
            72,
            "expected all 72 cataloged world doors (27 clan halls + 72 world doors = 99/128 bits)"
        );
        for did in [
            20_210_001u32,
            21_210_001,
            21_210_002,
            21_240_006,
            22_170_001,
            22_170_004,
            23_180_005,
            23_180_006,
            24_140_003,
            24_140_004,
            24_190_001,
            24_210_004,
            24_210_005,
            24_210_006,
            25_170_001,
            25_170_006,
        ] {
            assert!(
                geo_main.world_door_bit_by_id.contains_key(&did),
                "missing barrier bit for world door {did}"
            );
        }
        // High-word bits (>= 64) are live without truncation.
        let (_, _, initial_mask) = geo_main.barrier_snapshot();
        for did in [21_240_006u32, 23_180_005, 23_180_006, 24_140_003, 24_140_004, 25_170_006] {
            let bit = geo_main.world_door_bit_by_id[&did];
            assert!(bit >= 64, "expected door {did} in high u128 word, got bit {bit}");
            assert_ne!(initial_mask & (1u128 << bit), 0, "closed door {did} bit {bit} must be set");
        }
        // Colosseum doors default open -> barrier bit starts clear.
        for did in 24_190_001u32..=24_190_004 {
            let bit = geo_main.world_door_bit_by_id[&did];
            assert_eq!(initial_mask & (1u128 << bit), 0, "colosseum door {did} must start open");
        }
        // Negative control: unknown world door ID is absent from the barrier map.
        assert!(!geo_main.world_door_bit_by_id.contains_key(&99_999_999));

        // 1) Zaken Devil_006 (21240006) on real 21_24.l2j (corridor floor z=-3224).
        let z_west = (52_360, 219_103, -3_224);
        let z_east = (52_488, 219_103, -3_224);
        assert!(!geo_main.can_walk_straight(z_west, z_east));
        assert!(!geo_main.has_line_of_sight(z_west, z_east));
        assert!(!geo_worker_pre.has_line_of_sight(z_west, z_east));
        assert!(!geo_worker_post.can_walk_straight(z_west, z_east));

        // 2) ToI 11F hubris_11F_002 (23180005) & hubris_11F_001 (23180006) diagonal doors on real 23_18.l2j.
        let t5_sw = (113_280, 15_824, 6_992);
        let t5_ne = (113_312, 15_792, 6_992);
        let t_sw = (113_312, 15_856, 6_992);
        let t_ne = (113_344, 15_824, 6_992);
        assert!(!geo_main.can_walk_straight(t5_sw, t5_ne));
        assert!(!geo_main.has_line_of_sight(t5_sw, t5_ne));
        assert!(!geo_main.can_walk_straight(t_sw, t_ne));
        assert!(!geo_main.has_line_of_sight(t_sw, t_ne));
        let t5_bit = geo_main.world_door_bit_by_id[&23_180_005];
        geo_main.set_world_door_open(23_180_005, true);
        assert_eq!(geo_main.barrier_snapshot().2 & (1u128 << t5_bit), 0);
        assert!(geo_main.can_walk_straight(t5_sw, t5_ne));
        assert!(geo_main.has_line_of_sight(t5_sw, t5_ne));
        assert!(!geo_main.can_walk_straight(t_sw, t_ne), "opening 23180005 must keep 23180006 closed");
        geo_main.set_world_door_open(23_180_005, false);
        assert_ne!(geo_main.barrier_snapshot().2 & (1u128 << t5_bit), 0);
        assert!(!geo_main.can_walk_straight(t5_sw, t5_ne));
        assert!(!geo_main.has_line_of_sight(t5_sw, t5_ne));

        // Opening Zaken Devil_006 unblocks Zaken across shared workers without unblocking ToI 11F.
        geo_main.set_world_door_open(21_240_006, true);
        assert!(geo_main.can_walk_straight(z_west, z_east));
        assert!(geo_main.has_line_of_sight(z_west, z_east));
        assert!(geo_worker_pre.has_line_of_sight(z_west, z_east));
        assert!(geo_worker_post.can_walk_straight(z_west, z_east));
        assert!(!geo_main.can_walk_straight(t_sw, t_ne), "independent mask bit must keep 23180006 closed");
        geo_main.set_world_door_open(21_240_006, false);
        assert!(!geo_main.can_walk_straight(z_west, z_east));
        assert!(!geo_main.has_line_of_sight(z_west, z_east));

        // Toggle ToI 11F open -> re-close.
        geo_main.set_world_door_open(23_180_006, true);
        assert!(geo_main.can_walk_straight(t_sw, t_ne));
        assert!(geo_main.has_line_of_sight(t_sw, t_ne));
        geo_main.set_world_door_open(23_180_006, false);
        assert!(!geo_main.can_walk_straight(t_sw, t_ne));
        assert!(!geo_main.has_line_of_sight(t_sw, t_ne));

        // 3) Hot Springs agit diagonal double-leaf pair 24140003 & 24140004 on real 24_14.l2j.
        let s1_a = (141_168, -124_336, -1_864);
        let s1_b = (141_168, -124_304, -1_864);
        let s2_a = (141_184, -124_336, -1_864);
        let s2_b = (141_216, -124_336, -1_864);
        let seam_a = (141_176, -124_344, -1_864);
        let seam_b = (141_196, -124_324, -1_864);
        assert!(!geo_main.can_walk_straight(s1_a, s1_b));
        assert!(!geo_main.has_line_of_sight(s1_a, s1_b));
        assert!(!geo_main.can_walk_straight(s2_a, s2_b));
        assert!(!geo_main.has_line_of_sight(s2_a, s2_b));
        assert!(!geo_main.has_line_of_sight(seam_a, seam_b));

        geo_main.set_world_door_open(24_140_003, true);
        assert!(geo_main.can_walk_straight(s1_a, s1_b));
        assert!(geo_main.has_line_of_sight(s1_a, s1_b));
        assert!(!geo_main.can_walk_straight(s2_a, s2_b), "opening 24140003 must keep 24140004 closed");
        assert!(!geo_main.has_line_of_sight(seam_a, seam_b), "center seam stays sealed by closed leaf 24140004");

        geo_main.set_world_door_open(24_140_004, true);
        assert!(geo_main.can_walk_straight(s2_a, s2_b));
        assert!(geo_main.has_line_of_sight(s2_a, s2_b));
        assert!(geo_main.has_line_of_sight(seam_a, seam_b));

        geo_main.set_world_door_open(24_140_003, false);
        assert!(!geo_main.has_line_of_sight(seam_a, seam_b), "re-closing 24140003 re-seals center seam");
        geo_main.set_world_door_open(24_140_004, false);
        assert!(!geo_main.can_walk_straight(s1_a, s1_b));
        assert!(!geo_main.can_walk_straight(s2_a, s2_b));

        // 4) Contestable clan hall doors toggle via set_clan_hall_door_open (including high bits >= 64).
        for (hall_id, door_ids) in [
            (21i64, vec![21_210_001u32, 21_210_002]),
            (35, vec![22_170_001, 22_170_002, 22_170_003, 22_170_004]),
            (34, vec![25_170_001, 25_170_002, 25_170_003, 25_170_004, 25_170_005, 25_170_006]),
        ] {
            geo_main.set_clan_hall_door_open(hall_id, true);
            let mask_open = geo_main.barrier_snapshot().2;
            for did in &door_ids {
                let bit = geo_main.world_door_bit_by_id[did];
                assert_eq!(mask_open & (1u128 << bit), 0, "hall {hall_id} door {did} must open");
            }
            geo_main.set_clan_hall_door_open(hall_id, false);
            let mask_closed = geo_main.barrier_snapshot().2;
            for did in &door_ids {
                let bit = geo_main.world_door_bit_by_id[did];
                assert_ne!(mask_closed & (1u128 << bit), 0, "hall {hall_id} door {did} must re-close");
            }
        }

        // Out-of-range / unknown door id toggle is a no-op.
        geo_main.set_world_door_open(99_999_999, true);
        assert!(!geo_main.has_line_of_sight(z_west, z_east));

        // Positive control: open_by_default=true leaves the barrier bit clear at hydration.
        let mut open_door = world_data
            .world_doors
            .iter()
            .find(|d| d.id == 21_240_006)
            .cloned()
            .expect("21240006 in world_doors");
        open_door.open_by_default = true;
        let mut geo_open_default = NativeGeodata::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/Geodata"));
        geo_open_default.hydrate_clan_hall_barriers_with_sepulcher(&[], &HashMap::new(), &[open_door]);
        assert!(geo_open_default.can_walk_straight(z_west, z_east));
        assert!(geo_open_default.has_line_of_sight(z_west, z_east));
    }

    #[test]
    fn shared_dynamic_barriers_u128_high_bits_and_no_torn_reads() {
        let shared = Arc::new(SharedDynamicBarriers::from_defaults([0; SIEGE_CASTLE_COUNT]));
        shared.set_clan_hall_bit(5, true);
        shared.set_clan_hall_bit(64, true);
        shared.set_clan_hall_bit(127, true);
        shared.set_clan_hall_bit(128, true); // out-of-range no-op
        assert_eq!(
            shared.snapshot().2,
            (1u128 << 5) | (1u128 << 64) | (1u128 << 127)
        );
        shared.set_clan_hall_bit(64, false);
        assert_eq!(shared.snapshot().2, (1u128 << 5) | (1u128 << 127));

        let both: u128 = (1u128 << 7) | (1u128 << 90);
        shared.set_clan_hall_closed_mask(0);
        let done = Arc::new(AtomicBool::new(false));
        let reader_shared = Arc::clone(&shared);
        let reader_done = Arc::clone(&done);
        let reader = std::thread::spawn(move || {
            let mut reads = 0usize;
            while !reader_done.load(Ordering::Relaxed) || reads < 2_000 {
                let m = reader_shared.snapshot().2;
                assert!(
                    m == 0 || m == both,
                    "observed torn u128 barrier mask: {m:#034x}"
                );
                reads += 1;
            }
        });
        for i in 0..5_000usize {
            shared.set_clan_hall_closed_mask(if i % 2 == 0 { both } else { 0 });
        }
        done.store(true, Ordering::Relaxed);
        reader.join().expect("reader thread");
    }
}
