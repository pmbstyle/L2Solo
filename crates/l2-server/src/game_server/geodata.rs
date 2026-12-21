//! Safe L2J geodata loader built on `l2-geodata-core`.
//!
//! The JS server reads `data/Geodata/<rx>_<ry>.l2j` into shared buffers and
//! builds a 256x256 block offset index. This module does the same per region
//! on demand and feeds `GeodataWorld::register_region` so the living world can
//! path siege attackers across real terrain instead of straight lines.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use l2_geodata_core::{
    DynamicBarriers, FindPathOutcome, FindPathOptions, GeodataWorld, RegionData,
};

const BLOCKS: usize = 256 * 256;

pub(super) struct NativeGeodata {
    dir: PathBuf,
    world: GeodataWorld,
    loaded: HashSet<(i32, i32)>,
    missing: HashSet<(i32, i32)>,
}

impl std::fmt::Debug for NativeGeodata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeGeodata")
            .field("loaded", &self.loaded.len())
            .field("missing", &self.missing.len())
            .finish()
    }
}

fn build_offset_index(bytes: &[u8]) -> Vec<i32> {
    let mut index = vec![0i32; BLOCKS];
    let mut offset = 0usize;
    let mut block = 0usize;
    while offset < bytes.len() && block < BLOCKS {
        index[block] = offset as i32;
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

impl NativeGeodata {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            world: GeodataWorld::new(),
            loaded: HashSet::new(),
            missing: HashSet::new(),
        }
    }

    fn ensure_region(&mut self, rx: i32, ry: i32) -> bool {
        if !(0..=40).contains(&rx) || !(0..=40).contains(&ry) {
            return false;
        }
        if self.loaded.contains(&(rx, ry)) {
            return true;
        }
        if self.missing.contains(&(rx, ry)) {
            return false;
        }
        let path = self.dir.join(format!("{rx}_{ry}.l2j"));
        let Ok(bytes) = fs::read(&path) else {
            self.missing.insert((rx, ry));
            return false;
        };
        let index = build_offset_index(&bytes);
        let Ok(region) = RegionData::new(index, bytes) else {
            self.missing.insert((rx, ry));
            return false;
        };
        if self
            .world
            .register_shared_region(rx, ry, Arc::new(region))
            .is_err()
        {
            self.missing.insert((rx, ry));
            return false;
        }
        self.loaded.insert((rx, ry));
        true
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
        let rx = l2_geodata_core::region_x_of(x);
        let ry = l2_geodata_core::region_y_of(y);
        if !self.ensure_region(rx, ry) {
            return None;
        }
        self.world.floor_z(x, y, z)
    }

    /// Checks line of sight between two world points, lazy-loading crossed
    /// `.l2j` regions on demand. Missing regions return `true` so servers
    /// without geodata files remain playable.
    pub(super) fn has_line_of_sight(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
    ) -> bool {
        let barriers = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
        };
        let start_rx = l2_geodata_core::region_x_of(from.0);
        let start_ry = l2_geodata_core::region_y_of(from.1);
        let end_rx = l2_geodata_core::region_x_of(to.0);
        let end_ry = l2_geodata_core::region_y_of(to.1);
        if !self.ensure_region(start_rx, start_ry) || !self.ensure_region(end_rx, end_ry) {
            return true;
        }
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
                l2_geodata_core::LosOutcome::Result(clear) => return clear,
                l2_geodata_core::LosOutcome::NeedRegion(rx, ry) => {
                    if !self.ensure_region(rx, ry) {
                        return true;
                    }
                }
            }
        }
        true
    }

    /// Checks straight-line geodata walkability between two world points,
    /// lazy-loading crossed `.l2j` regions on demand. Missing regions return
    /// `true` so servers without geodata files remain playable.
    pub(super) fn can_walk_straight(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
    ) -> bool {
        let barriers = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
        };
        let start_rx = l2_geodata_core::region_x_of(from.0);
        let start_ry = l2_geodata_core::region_y_of(from.1);
        let end_rx = l2_geodata_core::region_x_of(to.0);
        let end_ry = l2_geodata_core::region_y_of(to.1);
        if !self.ensure_region(start_rx, start_ry) || !self.ensure_region(end_rx, end_ry) {
            return true;
        }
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
                l2_geodata_core::WalkStraightOutcome::Result { reached, .. } => return reached,
                l2_geodata_core::WalkStraightOutcome::NeedRegion(rx, ry) => {
                    if !self.ensure_region(rx, ry) {
                        return true;
                    }
                }
            }
        }
        true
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
    pub(super) fn find_path(
        &mut self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
    ) -> Option<Vec<(i32, i32, i32)>> {
        let opts = FindPathOptions {
            max_nodes: 8_000,
            goal_radius: 48.0,
            goal_z_tolerance: 128.0,
            heuristic_weight: 1.0,
            preserve_turns: false,
        };
        let barriers = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
        };
        // The start/end regions must be present before A* can seed cells.
        let start_rx = (from.0 >> 15) + 20;
        let start_ry = (from.1 >> 15) + 18;
        let end_rx = (to.0 >> 15) + 20;
        let end_ry = (to.1 >> 15) + 18;
        if !self.ensure_region(start_rx, start_ry) || !self.ensure_region(end_rx, end_ry) {
            return None;
        }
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
                    let mut out: Vec<(i32, i32, i32)> = points
                        .into_iter()
                        .map(|(x, y, z)| {
                            (
                                x.round() as i32,
                                y.round() as i32,
                                z.round() as i32,
                            )
                        })
                        .collect();
                    // Thin long paths to at most 32 waypoints; keep the goal.
                    if out.len() > 32 {
                        let last_index = out.len() - 1;
                        let mut thinned = Vec::with_capacity(32);
                        for i in 0..32usize {
                            let idx = (i * last_index) / 31;
                            let point = out[idx];
                            if thinned.last() != Some(&point) {
                                thinned.push(point);
                            }
                        }
                        out = thinned;
                    }
                    return Some(out);
                }
                FindPathOutcome::NeedRegion(rx, ry) => {
                    if !self.ensure_region(rx, ry) {
                        return None;
                    }
                }
                FindPathOutcome::NotFound { .. } => return None,
            }
        }
        None
    }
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
}
