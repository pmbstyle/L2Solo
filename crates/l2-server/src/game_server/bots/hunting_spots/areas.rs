//! Apply shared C4 dungeon boundaries to three-dimensional spawn cells.
use super::*;
pub(super) use crate::data_loader::world_areas::Areas;
#[cfg(test)]
mod tests;

impl Areas {
    pub(super) fn partition(&self, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.resolve(x, y, z)
            .filter(|id| !matches!(*id, "mithril_mines" | "elven_ruins"))
    }

    pub(super) fn ground(
        &self,
        cell: &l2_bot_ai_planning_core::spot_table_math::BuiltSpot,
    ) -> ground::Ground {
        let mut area = self.resolve(
            cell.center_x as i32,
            cell.center_y as i32,
            cell.center_z as i32,
        );
        if let Some(part) = cell.partitioned_area_id.as_deref() {
            return ground::Ground::for_area(part, cell.min_level, cell.max_level);
        }
        if area.is_none() {
            area = cell
                .arrival_xyz
                .chunks_exact(3)
                .find_map(|p| self.resolve(p[0] as i32, p[1] as i32, p[2] as i32));
        }
        if let Some(id) = area {
            return ground::Ground::for_area(id, cell.min_level, cell.max_level);
        }
        let tags = l2_bot_ops_core::leveling_routes::derive_tags(
            &cell.id,
            &cell.name,
            &cell.npc_names,
            cell.min_level as f64,
            cell.max_level as f64,
            false,
            &[],
        );
        ground::Ground::from_tags(&cell.name, cell.min_level, cell.max_level, &tags)
    }
}
