//! C4 town and peace-zone geometry (`data/World/c4_town_zones.json`).
//!
//! Pure-safe, zero-dependency point-in-polygon containment matching the
//! pre-cutover `Global.js` `townZoneAt` / `peaceZoneAt` / `isInPeaceZone`
//! helpers: outline ray casting, bounding-box prefilter, optional Z range and
//! the `underground` flag (which requires a known Z to match).

/// One vertex of a zone outline (datapack X/Y, same units as `loc_x`/`loc_y`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZonePoint {
    pub x: i32,
    pub y: i32,
}

/// A C4 town zone or non-town peace zone polygon.
#[derive(Debug, Clone, PartialEq)]
pub struct TownZone {
    pub name: String,
    pub town_id: i32,
    pub peace: bool,
    pub outline: Vec<ZonePoint>,
    pub min_x: f64,
    pub max_x: f64,
    pub min_y: f64,
    pub max_y: f64,
    pub min_z: Option<i32>,
    pub max_z: Option<i32>,
    pub underground: bool,
}

impl TownZone {
    /// Builds a zone and derives its bounding box from the outline.
    pub fn new(
        name: String,
        town_id: i32,
        peace: bool,
        min_z: Option<i32>,
        max_z: Option<i32>,
        underground: bool,
        outline: Vec<ZonePoint>,
    ) -> Self {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for point in &outline {
            let x = f64::from(point.x);
            let y = f64::from(point.y);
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
        Self {
            name,
            town_id,
            peace,
            outline,
            min_x,
            max_x,
            min_y,
            max_y,
            min_z,
            max_z,
            underground,
        }
    }

    /// Whether `(x, y, z)` lies inside this zone (`Global.js` `zoneContains`).
    pub fn contains(&self, x: f64, y: f64, z: Option<i32>) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        if x < self.min_x || x > self.max_x || y < self.min_y || y > self.max_y {
            return false;
        }
        if self.underground && z.is_none() {
            return false;
        }
        if let (Some(z), Some(min_z), Some(max_z)) = (z, self.min_z, self.max_z) {
            if z < min_z || z > max_z {
                return false;
            }
        }
        inside_outline(&self.outline, x, y)
    }
}

/// Ray-casting containment (`Global.js` `insideOutline`): a ray from the point
/// crosses the polygon edges an odd number of times.
fn inside_outline(outline: &[ZonePoint], x: f64, y: f64) -> bool {
    let n = outline.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut prev = n - 1;
    for at in 0..n {
        let a = outline[at];
        let b = outline[prev];
        let ay = f64::from(a.y);
        let by = f64::from(b.y);
        if ((ay > y) != (by > y))
            && x < (f64::from(b.x) - f64::from(a.x)) * (y - ay) / (by - ay) + f64::from(a.x)
        {
            inside = !inside;
        }
        prev = at;
    }
    inside
}

/// Loaded town and peace-zone index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZoneIndex {
    pub towns: Vec<TownZone>,
    pub peace_zones: Vec<TownZone>,
}

impl ZoneIndex {
    /// Town zone containing the point, or `None` in the field.
    pub fn town_zone_at(&self, x: f64, y: f64, z: Option<i32>) -> Option<&TownZone> {
        self.towns.iter().find(|zone| zone.contains(x, y, z))
    }

    /// Non-town C4 peace zone containing the point, or `None`.
    pub fn peace_zone_at(&self, x: f64, y: f64, z: Option<i32>) -> Option<&TownZone> {
        self.peace_zones.iter().find(|zone| zone.contains(x, y, z))
    }

    /// `utils.isInPeaceZone`: a peace town zone (Floran excluded) or any
    /// non-town C4 peace zone.
    pub fn is_in_peace_zone(&self, x: f64, y: f64, z: Option<i32>) -> bool {
        self.town_zone_at(x, y, z).is_some_and(|zone| zone.peace)
            || self.peace_zone_at(x, y, z).is_some()
    }

    /// `utils.isInTownZone`: inside any town outline, Floran included.
    pub fn is_in_town_zone(&self, x: f64, y: f64, z: Option<i32>) -> bool {
        self.town_zone_at(x, y, z).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(name: &str, peace: bool, min_z: Option<i32>, max_z: Option<i32>) -> TownZone {
        TownZone::new(
            name.to_string(),
            0,
            peace,
            min_z,
            max_z,
            false,
            vec![
                ZonePoint { x: 0, y: 0 },
                ZonePoint { x: 100, y: 0 },
                ZonePoint { x: 100, y: 100 },
                ZonePoint { x: 0, y: 100 },
            ],
        )
    }

    #[test]
    fn square_zone_containment_and_z_bounds() {
        let zone = square("Test Town", true, Some(-100), Some(100));
        assert!(zone.contains(50.0, 50.0, Some(0)));
        assert!(!zone.contains(150.0, 50.0, Some(0)));
        assert!(!zone.contains(50.0, 50.0, Some(101)));
        assert!(!zone.contains(50.0, 50.0, Some(-101)));
        // Missing Z skips the range check when not underground (JS `hasZ`).
        assert!(zone.contains(50.0, 50.0, None));
        assert!(!zone.contains(f64::NAN, 50.0, Some(0)));
    }

    #[test]
    fn underground_zone_requires_z() {
        let mut zone = square("Cave", true, Some(-100), Some(100));
        zone.underground = true;
        assert!(!zone.contains(50.0, 50.0, None));
        assert!(zone.contains(50.0, 50.0, Some(0)));
        assert!(!zone.contains(50.0, 50.0, Some(200)));
    }

    #[test]
    fn non_peace_town_is_not_a_peace_zone_but_is_a_town() {
        let index = ZoneIndex {
            towns: vec![square("Floran Village", false, None, None)],
            peace_zones: Vec::new(),
        };
        assert!(index.is_in_town_zone(50.0, 50.0, Some(0)));
        assert!(!index.is_in_peace_zone(50.0, 50.0, Some(0)));
    }

    #[test]
    fn peace_zone_presence_counts_as_peace_even_outside_towns() {
        let index = ZoneIndex {
            towns: vec![square("Town", true, None, None)],
            peace_zones: vec![square("start_peace", false, None, None)],
        };
        assert!(index.is_in_peace_zone(50.0, 50.0, Some(0)));
        let field = ZoneIndex {
            towns: Vec::new(),
            peace_zones: vec![square("start_peace", false, None, None)],
        };
        assert!(field.is_in_peace_zone(50.0, 50.0, Some(0)));
        assert!(!field.is_in_town_zone(50.0, 50.0, Some(0)));
    }

    #[test]
    fn water_zones_and_drowning_params_match_c4() {
        let npoly = WaterZone {
            id: 15003,
            shape: WaterZoneShape::NPoly,
            min_x: -131072,
            max_x: -98304,
            min_y: 196608,
            max_y: 229376,
            min_z: -7780,
            max_z: -3780,
        };
        assert!(water_zone_contains(&npoly, -131071, 196609, -5780));
        assert!(water_zone_contains(&npoly, -131071, 196609, -3780));
        assert!(!water_zone_contains(&npoly, -131071, 196609, -3779));
        assert!(!water_zone_contains(&npoly, -98304, 196609, -5780));
        assert!(!water_zone_contains(&npoly, -131071, 229376, -5780));

        let cuboid = WaterZone {
            id: 15023,
            shape: WaterZoneShape::Cuboid,
            min_x: -55870,
            max_x: -54153,
            min_y: 78850,
            max_y: 79360,
            min_z: -5408,
            max_z: -4832,
        };
        assert!(water_zone_contains(&cuboid, -54153, 79360, -5120));
        assert!(water_zone_contains(&cuboid, -54153, 79360, -4832));
        assert!(!water_zone_contains(&cuboid, -54153, 79360, -4831));
        assert!(!water_zone_contains(&cuboid, -55869, 78851, -100000));
        assert!(!water_zone_contains(&cuboid, -55869, 78851, 100000));
        assert!(point_in_water_zones(&[npoly, cuboid], -54153, 79360, -5120));
        assert!(!point_in_water_zones(&[npoly, cuboid], 0, 0, 0));

        assert_eq!(
            compute_drowning_params(100.0, 1.0, 0.0),
            DrowningParams {
                duration_ms: 60_000,
                tick_damage_raw: 1.0,
                console_damage: 1,
                tick_ms: 1_000,
            }
        );
        assert_eq!(compute_drowning_params(1.0, 1.0, 0.0).tick_damage_raw, 1.0);
        assert_eq!(compute_drowning_params(101.0, 1.0, 0.0).tick_damage_raw, 1.01);
        assert_eq!(compute_drowning_params(101.0, 1.0, 0.0).console_damage, 1);
        assert_eq!(compute_drowning_params(1000.0, 1.0, 0.0).console_damage, 10);
        assert_eq!(compute_drowning_params(100.0, 1.2, 0.0).duration_ms, 72_000);
        assert_eq!(compute_drowning_params(100.0, 1.0, 5000.0).duration_ms, 65_000);
        assert_eq!(compute_drowning_params(100.0, 1.0, -70000.0).duration_ms, 0);
        assert_eq!(compute_drowning_params(100.0, 0.0, 0.0).duration_ms, 0);
        assert_eq!(compute_drowning_params(f64::NAN, f64::NAN, 0.0), DrowningParams {
            duration_ms: 0,
            tick_damage_raw: 1.0,
            console_damage: 1,
            tick_ms: 1_000,
        });
    }
}

/// Base underwater breath duration in milliseconds before `breathMul` / `breathAdd`.
pub const BASE_UNDERWATER_BREATH_MS: f64 = 60_000.0;

/// Interval between drowning damage ticks in milliseconds.
pub const DROWNING_TICK_MS: i64 = 1_000;

/// Bounding shape of a C4 water zone (`data/World/c4_water_zones.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaterZoneShape {
    NPoly,
    Cuboid,
}

/// Axis-aligned C4 water zone volume (`zone.water_underwater`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaterZone {
    pub id: i32,
    pub shape: WaterZoneShape,
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub min_z: i32,
    pub max_z: i32,
}

/// Returns whether `(x, y, z)` lies inside `zone`.
///
/// `Cuboid` includes its upper X/Y edges (`<=`); `NPoly` excludes them (`<`).
/// Both shapes include `[min_z, max_z]`.
#[inline]
pub fn water_zone_contains(zone: &WaterZone, x: i32, y: i32, z: i32) -> bool {
    if z < zone.min_z || z > zone.max_z || x < zone.min_x || y < zone.min_y {
        return false;
    }
    match zone.shape {
        WaterZoneShape::Cuboid => x <= zone.max_x && y <= zone.max_y,
        WaterZoneShape::NPoly => x < zone.max_x && y < zone.max_y,
    }
}

/// Returns whether `(x, y, z)` falls inside any zone in `zones`.
#[inline]
pub fn point_in_water_zones(zones: &[WaterZone], x: i32, y: i32, z: i32) -> bool {
    zones.iter().any(|zone| water_zone_contains(zone, x, y, z))
}

/// Computed underwater breath and drowning tick parameters (`zone.water_underwater`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrowningParams {
    pub duration_ms: i64,
    pub tick_damage_raw: f64,
    pub console_damage: i64,
    pub tick_ms: i64,
}

/// Computes C4 underwater breath duration and drowning damage per 1 s tick.
#[inline]
pub fn compute_drowning_params(max_hp: f64, breath_mul: f64, breath_add: f64) -> DrowningParams {
    let duration_ms = if breath_mul.is_finite() && breath_add.is_finite() {
        let raw_ms = (BASE_UNDERWATER_BREATH_MS * breath_mul + breath_add).floor();
        if raw_ms.is_nan() || raw_ms <= 0.0 {
            0
        } else if raw_ms >= i64::MAX as f64 {
            i64::MAX
        } else {
            raw_ms as i64
        }
    } else {
        0
    };
    let tick_damage_raw = if max_hp.is_finite() && max_hp > 0.0 {
        (max_hp / 100.0).max(1.0)
    } else {
        1.0
    };
    let console_damage = tick_damage_raw.floor().clamp(1.0, i64::MAX as f64) as i64;
    DrowningParams {
        duration_ms,
        tick_damage_raw,
        console_damage,
        tick_ms: DROWNING_TICK_MS,
    }
}

/// Axis-aligned bounding box for the Giran Arena combat zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaBounds {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub min_z: i32,
    pub max_z: i32,
}

/// Giran Arena combat zone bounds (`giran_pvp_battle` polygon envelope).
pub const GIRAN_ARENA_BOUNDS: ArenaBounds = ArenaBounds {
    min_x: 72_493,
    max_x: 73_493,
    min_y: 142_263,
    max_y: 143_261,
    min_z: -3_850,
    max_z: -3_350,
};

const GIRAN_ARENA_OUTLINE: &[ZonePoint] = &[
    ZonePoint { x: 72_493, y: 142_263 },
    ZonePoint { x: 73_493, y: 142_264 },
    ZonePoint { x: 73_493, y: 143_261 },
    ZonePoint { x: 72_495, y: 143_258 },
];

/// Giran Arena manager spawn group identifier in `data/Npcs/Spawns/spawns.json`.
pub const GIRAN_ARENA_MANAGER_SPAWN_GROUP: &str = "giran_arena_manager";

/// Returns whether `(x, y, z)` lies inside the C4 Giran Arena polygon and Z range.
/// Non-finite coordinates always return `false`.
#[inline]
pub fn is_in_giran_arena(x: f64, y: f64, z: f64) -> bool {
    polygon_z_contains(
        GIRAN_ARENA_OUTLINE,
        GIRAN_ARENA_BOUNDS.min_z,
        GIRAN_ARENA_BOUNDS.max_z,
        x,
        y,
        z,
    )
}

/// Gludin Arena combat zone bounds (`gludin_pvp` polygon envelope).
const GLUDIN_ARENA_BOUNDS: ArenaBounds = ArenaBounds {
    min_x: -88_411,
    max_x: -87_429,
    min_y: 141_732,
    max_y: 142_708,
    min_z: -3_752,
    max_z: -3_352,
};

const GLUDIN_ARENA_OUTLINE: &[ZonePoint] = &[
    ZonePoint { x: -88_411, y: 141_732 },
    ZonePoint { x: -87_429, y: 141_733 },
    ZonePoint { x: -87_429, y: 142_708 },
    ZonePoint { x: -88_408, y: 142_708 },
];

/// Monster Derby Track arena bounds (`dion_monster_pvp` polygon envelope).
const MONSTER_DERBY_ARENA_BOUNDS: ArenaBounds = ArenaBounds {
    min_x: 11_941,
    max_x: 12_943,
    min_y: 183_019,
    max_y: 184_010,
    min_z: -3_596,
    max_z: -3_396,
};

const MONSTER_DERBY_ARENA_OUTLINE: &[ZonePoint] = &[
    ZonePoint { x: 11_947, y: 183_019 },
    ZonePoint { x: 12_937, y: 183_019 },
    ZonePoint { x: 12_943, y: 184_010 },
    ZonePoint { x: 11_941, y: 184_010 },
];

/// Colosseum south octagon battle polygon (`colosseum_battle2`).
const COLOSSEUM_BATTLE2_MIN_Z: i32 = -3_498;
const COLOSSEUM_BATTLE2_MAX_Z: i32 = -3_298;
const COLOSSEUM_BATTLE2_OUTLINE: &[ZonePoint] = &[
    ZonePoint { x: 151_236, y: 47_268 },
    ZonePoint { x: 151_255, y: 47_520 },
    ZonePoint { x: 150_785, y: 48_132 },
    ZonePoint { x: 148_258, y: 48_126 },
    ZonePoint { x: 147_712, y: 47_532 },
    ZonePoint { x: 147_728, y: 47_294 },
    ZonePoint { x: 148_278, y: 46_707 },
    ZonePoint { x: 150_697, y: 46_709 },
];

/// Colosseum central bridge battle polygon (`colosseum_battle3`).
const COLOSSEUM_BATTLE3_MIN_Z: i32 = -3_587;
const COLOSSEUM_BATTLE3_MAX_Z: i32 = -3_387;
const COLOSSEUM_BATTLE3_OUTLINE: &[ZonePoint] = &[
    ZonePoint { x: 148_047, y: 46_276 },
    ZonePoint { x: 150_955, y: 46_276 },
    ZonePoint { x: 150_956, y: 47_052 },
    ZonePoint { x: 148_049, y: 47_053 },
];

#[inline]
fn polygon_z_contains(outline: &[ZonePoint], min_z: i32, max_z: i32, x: f64, y: f64, z: f64) -> bool {
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return false;
    }
    if z < min_z as f64 || z > max_z as f64 {
        return false;
    }
    inside_outline(outline, x, y)
}

/// Colosseum north octagon battle polygon (`colosseum_battle1`), paired with
/// `COLOSSEUM_BATTLE2_OUTLINE` (south) and `COLOSSEUM_BATTLE3_OUTLINE` (center).
const COLOSSEUM_ARENA_MIN_Z: i32 = -3_498;
const COLOSSEUM_ARENA_MAX_Z: i32 = -3_298;
const COLOSSEUM_ARENA_OUTLINE: &[ZonePoint] = &[
    ZonePoint { x: 151_252, y: 45_918 },
    ZonePoint { x: 151_219, y: 46_182 },
    ZonePoint { x: 150_677, y: 46_786 },
    ZonePoint { x: 148_334, y: 46_788 },
    ZonePoint { x: 147_748, y: 46_166 },
    ZonePoint { x: 147_744, y: 45_916 },
    ZonePoint { x: 148_238, y: 45_301 },
    ZonePoint { x: 150_781, y: 45_307 },
];

#[inline]
fn is_in_colosseum_arena(x: f64, y: f64, z: f64) -> bool {
    polygon_z_contains(
        COLOSSEUM_ARENA_OUTLINE,
        COLOSSEUM_ARENA_MIN_Z,
        COLOSSEUM_ARENA_MAX_Z,
        x,
        y,
        z,
    ) || polygon_z_contains(
        COLOSSEUM_BATTLE2_OUTLINE,
        COLOSSEUM_BATTLE2_MIN_Z,
        COLOSSEUM_BATTLE2_MAX_Z,
        x,
        y,
        z,
    ) || polygon_z_contains(
        COLOSSEUM_BATTLE3_OUTLINE,
        COLOSSEUM_BATTLE3_MIN_Z,
        COLOSSEUM_BATTLE3_MAX_Z,
        x,
        y,
        z,
    )
}

/// Returns whether `(x, y, z)` lies inside one of the 3 non-Giran C4 combat arenas:
/// Gludin Arena, Monster Derby Track arena, or Colosseum.
/// Paired with `is_in_giran_arena` at call sites so `zone.arena_giran` stays
/// explicitly wired without redundant bounds checks.
#[inline]
pub fn is_in_other_arena(x: f64, y: f64, z: f64) -> bool {
    polygon_z_contains(
        GLUDIN_ARENA_OUTLINE,
        GLUDIN_ARENA_BOUNDS.min_z,
        GLUDIN_ARENA_BOUNDS.max_z,
        x,
        y,
        z,
    ) || polygon_z_contains(
        MONSTER_DERBY_ARENA_OUTLINE,
        MONSTER_DERBY_ARENA_BOUNDS.min_z,
        MONSTER_DERBY_ARENA_BOUNDS.max_z,
        x,
        y,
        z,
    ) || is_in_colosseum_arena(x, y, z)
}

/// Closed 2D polygon with vertical Z bounds for C4 environmental zones.
#[derive(Debug, Clone, PartialEq)]
pub struct PolygonZone {
    pub outline: Vec<ZonePoint>,
    pub min_x: f64,
    pub max_x: f64,
    pub min_y: f64,
    pub max_y: f64,
    pub min_z: f64,
    pub max_z: f64,
}

impl PolygonZone {
    /// Builds a polygon zone and precomputes its XY bounding box.
    pub fn new(min_z: i32, max_z: i32, outline: Vec<ZonePoint>) -> Self {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for pt in &outline {
            let x = f64::from(pt.x);
            let y = f64::from(pt.y);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        Self {
            outline,
            min_x,
            max_x,
            min_y,
            max_y,
            min_z: f64::from(min_z.min(max_z)),
            max_z: f64::from(min_z.max(max_z)),
        }
    }

    /// Returns whether finite `(x, y, z)` lies inside this polygon and Z range.
    #[inline]
    pub fn contains(&self, x: f64, y: f64, z: f64) -> bool {
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return false;
        }
        if x < self.min_x
            || x > self.max_x
            || y < self.min_y
            || y > self.max_y
            || z < self.min_z
            || z > self.max_z
        {
            return false;
        }
        inside_outline(&self.outline, x, y)
    }
}

/// C4 periodic HP/MP hazard zone (`data/World/c4_damage_zones.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct DamageZoneDef {
    pub id: u32,
    pub name: String,
    pub shape: PolygonZone,
    pub dmg_hp_per_sec: f64,
    pub dmg_mp_per_sec: f64,
    pub initial_delay_ms: u64,
    pub reuse_ms: u64,
    pub default_enabled: bool,
}

/// Additional skill applied serially by a C4 poison/effect zone.
#[derive(Debug, Clone, PartialEq)]
pub struct PoisonZoneExtraSkill {
    pub skill_id: u32,
    pub skill_level: i32,
    pub duration_ms: u64,
    pub tick_ms: u64,
    pub dmg_per_tick: f64,
    pub p_atk_spd_mul: Option<f64>,
    pub p_def_mul: Option<f64>,
    pub abnormal: Option<String>,
}

/// C4 periodic effect/poison zone (`data/World/c4_poison_zones.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct PoisonZoneDef {
    pub id: u32,
    pub name: String,
    pub shape: PolygonZone,
    pub skill_id: u32,
    pub skill_level: i32,
    pub chance_pct: u32,
    pub initial_delay_ms: u64,
    pub reuse_ms: u64,
    pub default_enabled: bool,
    pub duration_ms: u64,
    pub tick_ms: u64,
    pub dmg_per_tick: f64,
    pub p_atk_spd_mul: Option<f64>,
    pub abnormal: Option<String>,
    pub extra_skills: Vec<PoisonZoneExtraSkill>,
}

/// C4 movement-slowing swamp zone (`data/World/c4_swamp_zones.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct SwampZoneDef {
    pub id: u32,
    pub name: String,
    pub shape: PolygonZone,
    pub move_bonus: f64,
    pub default_enabled: bool,
}

/// C4 Mother Tree / healing sanctuary zone (`data/World/c4_mother_tree_zones.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct MotherTreeZoneDef {
    pub id: u32,
    pub name: String,
    pub shape: PolygonZone,
    pub affected_race: Option<i32>,
    pub hp_regen_bonus: f64,
    pub mp_regen_bonus: f64,
    pub enter_msg_id: i32,
    pub leave_msg_id: i32,
}

/// Aggregated C4 environmental zone catalogs loaded at startup.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnvironmentalZones {
    pub damage: Vec<DamageZoneDef>,
    pub poison: Vec<PoisonZoneDef>,
    pub swamp: Vec<SwampZoneDef>,
    pub mother_tree: Vec<MotherTreeZoneDef>,
}

impl EnvironmentalZones {
    /// Total count across all four environmental zone kinds.
    pub fn total_len(&self) -> usize {
        self.damage.len() + self.poison.len() + self.swamp.len() + self.mother_tree.len()
    }

    /// Returns the strongest active swamp speed multiplier at `(x, y, z)`, or `1.0`.
    pub fn swamp_move_mul_at(&self, x: f64, y: f64, z: f64) -> f64 {
        let mut mul = 1.0_f64;
        for zone in &self.swamp {
            if zone.default_enabled && zone.shape.contains(x, y, z) && zone.move_bonus.is_finite() {
                mul = mul.min(zone.move_bonus.clamp(0.05, 1.0));
            }
        }
        mul
    }

    /// Returns the first Mother Tree zone matching `(x, y, z)` and character `race`.
    pub fn mother_tree_at(&self, x: f64, y: f64, z: f64, race: i32) -> Option<&MotherTreeZoneDef> {
        self.mother_tree.iter().find(|zone| {
            zone.affected_race.is_none_or(|r| r == race) && zone.shape.contains(x, y, z)
        })
    }

    /// Iterates enabled damage zones containing `(x, y, z)`.
    pub fn active_damage_zones_at(&self, x: f64, y: f64, z: f64) -> impl Iterator<Item = &DamageZoneDef> {
        self.damage
            .iter()
            .filter(move |zone| zone.default_enabled && zone.shape.contains(x, y, z))
    }

    /// Iterates enabled poison/effect zones containing `(x, y, z)`.
    pub fn active_poison_zones_at(&self, x: f64, y: f64, z: f64) -> impl Iterator<Item = &PoisonZoneDef> {
        self.poison
            .iter()
            .filter(move |zone| zone.default_enabled && zone.shape.contains(x, y, z))
    }
}

/// C4 no-restart zone (`data/World/c4_no_restart_zones.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct NoRestartZoneDef {
    pub id: u32,
    pub name: String,
    pub shape: PolygonZone,
    pub restart_time_sec: u64,
    pub restart_allowed_time_sec: u64,
    pub default_enabled: bool,
}

/// C4 Seven Signs / Dimensional Rift zone (`data/World/c4_ssq_zones.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct SsqZoneDef {
    pub id: u32,
    pub name: String,
    pub shape: PolygonZone,
    pub exp_penalty_pct: u32,
    pub item_drop: bool,
}

/// C4 periodic instant-skill zone (`data/World/c4_instant_skill_zones.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct InstantSkillZoneDef {
    pub id: u32,
    pub name: String,
    pub shape: PolygonZone,
    pub skill_id: u32,
    pub skill_prob: u32,
    pub unit_tick_ms: u64,
    pub initial_delay_ms: u64,
    pub default_enabled: bool,
    pub dispel_skill_ids: Vec<u32>,
}

/// Additional C4 world rule zones loaded at startup (`no_restart`, `ssq_zone`, `instant_skill`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpecialZones {
    pub no_restart: Vec<NoRestartZoneDef>,
    pub ssq: Vec<SsqZoneDef>,
    pub instant_skill: Vec<InstantSkillZoneDef>,
}

impl SpecialZones {
    /// Total count across `no_restart`, `ssq`, and `instant_skill` catalogs.
    pub fn total_len(&self) -> usize {
        self.no_restart.len() + self.ssq.len() + self.instant_skill.len()
    }

    /// Returns the first enabled `no_restart` zone containing `(x, y, z)`.
    pub fn active_no_restart_at(&self, x: f64, y: f64, z: f64) -> Option<&NoRestartZoneDef> {
        self.no_restart
            .iter()
            .find(|zone| zone.default_enabled && zone.shape.contains(x, y, z))
    }

    /// Returns the first `no_restart` zone with a non-zero eviction timer containing `(x, y, z)`.
    pub fn no_restart_lair_at(&self, x: f64, y: f64, z: f64) -> Option<&NoRestartZoneDef> {
        self.no_restart
            .iter()
            .find(|zone| zone.restart_time_sec > 0 && zone.shape.contains(x, y, z))
    }

    /// Returns the first `ssq_zone` containing `(x, y, z)`.
    pub fn ssq_zone_at(&self, x: f64, y: f64, z: f64) -> Option<&SsqZoneDef> {
        self.ssq.iter().find(|zone| zone.shape.contains(x, y, z))
    }

    /// Iterates enabled `instant_skill` zones containing `(x, y, z)`.
    pub fn active_instant_skill_zones_at(
        &self,
        x: f64,
        y: f64,
        z: f64,
    ) -> impl Iterator<Item = &InstantSkillZoneDef> {
        self.instant_skill
            .iter()
            .filter(move |zone| zone.default_enabled && zone.shape.contains(x, y, z))
    }
}

#[cfg(test)]
mod arena_tests {
    use super::*;

    #[test]
    fn giran_arena_bounds_match_c4() {
        assert!(is_in_giran_arena(72_496.0, 142_272.0, -3_850.0));
        assert!(is_in_giran_arena(73_472.0, 143_248.0, -3_350.0));
        assert!(is_in_giran_arena(73_000.0, 142_760.0, -3_700.0));
        assert!(!is_in_giran_arena(73_494.0, 142_400.0, -3_700.0));
        assert!(!is_in_giran_arena(72_492.0, 142_400.0, -3_700.0));
        assert!(!is_in_giran_arena(73_000.0, 143_262.0, -3_700.0));
        assert!(!is_in_giran_arena(73_000.0, 142_400.0, -3_349.0));
        assert!(!is_in_giran_arena(73_000.0, 142_400.0, -3_851.0));
        assert!(!is_in_giran_arena(f64::NAN, 142_400.0, -3_700.0));
        let (rx, ry, rz) = crate::restart::GIRAN_ARENA_RESTART;
        assert!(!is_in_giran_arena(rx as f64, ry as f64, rz as f64));
        assert!(!is_in_giran_arena(73_579.0, 142_709.0, -3_768.0));
    }

    #[test]
    fn all_four_c4_arenas_match_bounds_and_exclude_outside() {
        let in_any = |x, y, z| is_in_giran_arena(x, y, z) || is_in_other_arena(x, y, z);
        // Inside all 4 arenas (including aligned Gludin/Monster Derby/Colosseum C4 Z bounds).
        assert!(in_any(73_000.0, 142_760.0, -3_768.0));
        assert!(in_any(-88_000.0, 142_000.0, -3_640.0));
        assert!(in_any(-88_000.0, 142_000.0, -3_752.0));
        assert!(in_any(-88_000.0, 142_000.0, -3_352.0));
        assert!(in_any(12_661.0, 183_400.0, -3_560.0));
        assert!(in_any(12_661.0, 183_400.0, -3_396.0));
        assert!(in_any(149_460.0, 46_725.0, -3_413.0));
        // Colosseum battle1 (north octagon), battle2 (south octagon), and battle3 (center bridge).
        assert!(in_any(149_460.0, 45_600.0, -3_413.0));
        assert!(in_any(149_460.0, 45_600.0, -3_498.0));
        assert!(in_any(149_460.0, 45_600.0, -3_298.0));
        assert!(in_any(149_460.0, 47_800.0, -3_413.0));
        assert!(in_any(149_460.0, 47_800.0, -3_498.0));
        assert!(in_any(149_460.0, 47_800.0, -3_298.0));
        assert!(in_any(149_460.0, 46_725.0, -3_550.0));
        assert!(in_any(149_460.0, 46_725.0, -3_587.0));
        // battle3-only point (west of battle1's diagonal edge, north of battle2): upper Z is -3387.
        assert!(in_any(148_150.0, 46_600.0, -3_387.0));
        // Outside each arena (including Colosseum outer corners, peace notches, and Z edges).
        assert!(!in_any(-88_000.0, 142_000.0, -3_753.0));
        assert!(!in_any(-88_000.0, 142_000.0, -3_351.0));
        assert!(!in_any(12_661.0, 183_400.0, -3_597.0));
        assert!(!in_any(12_661.0, 183_400.0, -3_395.0));
        assert!(!in_any(73_890.0, 142_656.0, -3_778.0));
        assert!(!in_any(-86_800.0, 142_500.0, -3_640.0));
        assert!(!in_any(14_500.0, 183_400.0, -3_560.0));
        assert!(!in_any(146_900.0, 46_725.0, -3_413.0));
        assert!(!in_any(147_900.0, 46_725.0, -3_413.0));
        assert!(!in_any(151_100.0, 46_725.0, -3_413.0));
        assert!(!in_any(147_800.0, 45_200.0, -3_413.0));
        assert!(!in_any(151_200.0, 48_100.0, -3_413.0));
        assert!(!in_any(149_460.0, 45_600.0, -3_499.0));
        assert!(!in_any(149_460.0, 45_600.0, -3_297.0));
        assert!(!in_any(149_460.0, 47_800.0, -3_499.0));
        assert!(!in_any(149_460.0, 47_800.0, -3_297.0));
        assert!(!in_any(148_150.0, 46_600.0, -3_386.0));
        assert!(!in_any(149_460.0, 46_725.0, -3_588.0));
        assert!(!in_any(f64::NAN, 46_725.0, -3_413.0));
        // Giran and non-Giran predicates are strictly disjoint.
        assert!(!is_in_other_arena(73_000.0, 142_760.0, -3_768.0));
        assert!(!is_in_giran_arena(-88_000.0, 142_000.0, -3_640.0));
        assert!(!is_in_giran_arena(12_661.0, 183_400.0, -3_560.0));
        assert!(!is_in_giran_arena(149_460.0, 46_725.0, -3_413.0));
    }

    #[test]
    fn environmental_zones_filter_enabled_race_and_strongest_swamp() {
        let sq = |min_x, max_x, min_y, max_y| {
            vec![
                ZonePoint { x: min_x, y: min_y },
                ZonePoint { x: max_x, y: min_y },
                ZonePoint { x: max_x, y: max_y },
                ZonePoint { x: min_x, y: max_y },
            ]
        };
        let zones = EnvironmentalZones {
            damage: vec![
                DamageZoneDef {
                    id: 1,
                    name: "enabled_dmg".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    dmg_hp_per_sec: 18.0,
                    dmg_mp_per_sec: 0.0,
                    initial_delay_ms: 10,
                    reuse_ms: 5000,
                    default_enabled: true,
                },
                DamageZoneDef {
                    id: 2,
                    name: "disabled_dmg".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    dmg_hp_per_sec: 500.0,
                    dmg_mp_per_sec: 0.0,
                    initial_delay_ms: 10,
                    reuse_ms: 5000,
                    default_enabled: false,
                },
            ],
            poison: vec![
                PoisonZoneDef {
                    id: 1,
                    name: "enabled_poison".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    skill_id: 4070,
                    skill_level: 1,
                    chance_pct: 100,
                    initial_delay_ms: 0,
                    reuse_ms: 6000,
                    default_enabled: true,
                    duration_ms: 120_000,
                    tick_ms: 0,
                    dmg_per_tick: 0.0,
                    p_atk_spd_mul: Some(0.77),
                    abnormal: None,
                    extra_skills: Vec::new(),
                },
                PoisonZoneDef {
                    id: 2,
                    name: "disabled_poison".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    skill_id: 4148,
                    skill_level: 9,
                    chance_pct: 70,
                    initial_delay_ms: 0,
                    reuse_ms: 5000,
                    default_enabled: false,
                    duration_ms: 6000,
                    tick_ms: 3000,
                    dmg_per_tick: 49.0,
                    p_atk_spd_mul: None,
                    abnormal: Some("poison".to_string()),
                    extra_skills: Vec::new(),
                },
            ],
            swamp: vec![
                SwampZoneDef {
                    id: 1,
                    name: "swamp_half".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    move_bonus: 0.5,
                    default_enabled: true,
                },
                SwampZoneDef {
                    id: 2,
                    name: "swamp_heavy".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(40, 80, 40, 80)),
                    move_bonus: 0.2,
                    default_enabled: true,
                },
                SwampZoneDef {
                    id: 3,
                    name: "swamp_disabled_trap".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    move_bonus: 0.1,
                    default_enabled: false,
                },
            ],
            mother_tree: vec![MotherTreeZoneDef {
                id: 1,
                name: "elf_mt".to_string(),
                shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                affected_race: Some(1),
                hp_regen_bonus: 2.0,
                mp_regen_bonus: 1.0,
                enter_msg_id: 114,
                leave_msg_id: 115,
            }],
        };
        assert_eq!(zones.total_len(), 8);
        assert_eq!(zones.active_damage_zones_at(50.0, 50.0, 0.0).count(), 1);
        assert_eq!(zones.active_damage_zones_at(50.0, 50.0, 200.0).count(), 0);
        assert_eq!(zones.active_damage_zones_at(f64::NAN, 50.0, 0.0).count(), 0);
        assert_eq!(zones.active_poison_zones_at(50.0, 50.0, 0.0).count(), 1);
        assert_eq!(zones.swamp_move_mul_at(20.0, 20.0, 0.0), 0.5);
        assert_eq!(zones.swamp_move_mul_at(50.0, 50.0, 0.0), 0.2);
        assert_eq!(zones.swamp_move_mul_at(200.0, 200.0, 0.0), 1.0);
        assert!(zones.mother_tree_at(50.0, 50.0, 0.0, 1).is_some());
        assert!(zones.mother_tree_at(50.0, 50.0, 0.0, 0).is_none());
    }

    #[test]
    fn special_zones_filter_enabled_lairs_ssq_and_instant_skill() {
        let sq = |min_x, max_x, min_y, max_y| {
            vec![
                ZonePoint { x: min_x, y: min_y },
                ZonePoint { x: max_x, y: min_y },
                ZonePoint { x: max_x, y: max_y },
                ZonePoint { x: min_x, y: max_y },
            ]
        };
        let special = SpecialZones {
            no_restart: vec![
                NoRestartZoneDef {
                    id: 1,
                    name: "active_rift".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    restart_time_sec: 0,
                    restart_allowed_time_sec: 0,
                    default_enabled: true,
                },
                NoRestartZoneDef {
                    id: 2,
                    name: "boss_lair".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(200, 300, 0, 100)),
                    restart_time_sec: 1800,
                    restart_allowed_time_sec: 1800,
                    default_enabled: false,
                },
            ],
            ssq: vec![SsqZoneDef {
                id: 1,
                name: "ssq_room".to_string(),
                shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                exp_penalty_pct: 25,
                item_drop: false,
            }],
            instant_skill: vec![
                InstantSkillZoneDef {
                    id: 1,
                    name: "spa_active".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    skill_id: 4557,
                    skill_prob: 100,
                    unit_tick_ms: 9_000,
                    initial_delay_ms: 1_000,
                    default_enabled: true,
                    dispel_skill_ids: vec![4552, 4554],
                },
                InstantSkillZoneDef {
                    id: 2,
                    name: "spa_disabled".to_string(),
                    shape: PolygonZone::new(-100, 100, sq(0, 100, 0, 100)),
                    skill_id: 4556,
                    skill_prob: 70,
                    unit_tick_ms: 9_000,
                    initial_delay_ms: 1_000,
                    default_enabled: false,
                    dispel_skill_ids: vec![4551, 4554],
                },
            ],
        };
        assert_eq!(special.total_len(), 5);
        assert_eq!(
            special.active_no_restart_at(50.0, 50.0, 0.0).map(|z| z.name.as_str()),
            Some("active_rift")
        );
        assert!(special.active_no_restart_at(250.0, 50.0, 0.0).is_none());
        assert_eq!(
            special.no_restart_lair_at(250.0, 50.0, 0.0).map(|z| z.name.as_str()),
            Some("boss_lair")
        );
        assert!(special.no_restart_lair_at(50.0, 50.0, 0.0).is_none());
        assert!(special.active_no_restart_at(50.0, 50.0, 200.0).is_none());
        assert_eq!(
            special.ssq_zone_at(50.0, 50.0, 0.0).map(|z| z.exp_penalty_pct),
            Some(25)
        );
        assert!(special.ssq_zone_at(500.0, 50.0, 0.0).is_none());
        assert_eq!(special.active_instant_skill_zones_at(50.0, 50.0, 0.0).count(), 1);
        assert_eq!(special.active_instant_skill_zones_at(50.0, 50.0, 200.0).count(), 0);
        assert_eq!(special.active_instant_skill_zones_at(f64::NAN, 50.0, 0.0).count(), 0);
    }
}
