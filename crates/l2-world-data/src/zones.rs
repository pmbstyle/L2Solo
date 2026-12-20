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
            min_z: -7810,
            max_z: -3810,
        };
        assert!(water_zone_contains(&npoly, -131071, 196609, -5810));
        assert!(!water_zone_contains(&npoly, -98304, 196609, -5810));
        assert!(!water_zone_contains(&npoly, -131071, 229376, -5810));

        let cuboid = WaterZone {
            id: 15023,
            shape: WaterZoneShape::Cuboid,
            min_x: -55870,
            max_x: -54153,
            min_y: 78850,
            max_y: 79360,
            min_z: -5438,
            max_z: -4862,
        };
        assert!(water_zone_contains(&cuboid, -54153, 79360, -5150));
        assert!(!water_zone_contains(&cuboid, -55869, 78851, -100000));
        assert!(!water_zone_contains(&cuboid, -55869, 78851, 100000));
        assert!(point_in_water_zones(&[npoly, cuboid], -54153, 79360, -5150));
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

/// Giran Arena combat zone bounds (`zone.arena_giran` / `arena.giran_zone`).
pub const GIRAN_ARENA_BOUNDS: ArenaBounds = ArenaBounds {
    min_x: 72_496,
    max_x: 73_472,
    min_y: 142_272,
    max_y: 143_248,
    min_z: -3_800,
    max_z: -3_600,
};

/// Giran Arena manager spawn group identifier in `data/Npcs/Spawns/spawns.json`.
pub const GIRAN_ARENA_MANAGER_SPAWN_GROUP: &str = "giran_arena_manager";

/// Returns whether `(x, y, z)` lies inclusively within `GIRAN_ARENA_BOUNDS`.
/// Non-finite coordinates always return `false`.
#[inline]
pub fn is_in_giran_arena(x: f64, y: f64, z: f64) -> bool {
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return false;
    }
    let b = GIRAN_ARENA_BOUNDS;
    x >= b.min_x as f64
        && x <= b.max_x as f64
        && y >= b.min_y as f64
        && y <= b.max_y as f64
        && z >= b.min_z as f64
        && z <= b.max_z as f64
}

#[cfg(test)]
mod arena_tests {
    use super::*;

    #[test]
    fn giran_arena_bounds_match_c4() {
        assert!(is_in_giran_arena(72_496.0, 142_272.0, -3_800.0));
        assert!(is_in_giran_arena(73_472.0, 143_248.0, -3_600.0));
        assert!(is_in_giran_arena(73_000.0, 142_760.0, -3_700.0));
        assert!(!is_in_giran_arena(73_473.0, 142_400.0, -3_700.0));
        assert!(!is_in_giran_arena(72_495.0, 142_400.0, -3_700.0));
        assert!(!is_in_giran_arena(73_000.0, 143_249.0, -3_700.0));
        assert!(!is_in_giran_arena(73_000.0, 142_400.0, -3_599.0));
        assert!(!is_in_giran_arena(73_000.0, 142_400.0, -3_801.0));
        assert!(!is_in_giran_arena(f64::NAN, 142_400.0, -3_700.0));
        let (rx, ry, rz) = crate::restart::GIRAN_ARENA_RESTART;
        assert!(!is_in_giran_arena(rx as f64, ry as f64, rz as f64));
        assert!(!is_in_giran_arena(73_579.0, 142_709.0, -3_768.0));
    }
}
