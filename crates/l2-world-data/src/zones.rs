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
}
