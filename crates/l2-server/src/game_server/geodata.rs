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
                opts.clone(),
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
                        let step = (out.len() - 1) / 31;
                        let mut thinned = Vec::with_capacity(32);
                        let mut i = 0usize;
                        while i + 1 < out.len() {
                            thinned.push(out[i]);
                            i += step.max(1);
                        }
                        if let Some(&last) = out.last() {
                            thinned.push(last);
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
