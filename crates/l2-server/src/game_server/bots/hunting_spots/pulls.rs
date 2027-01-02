//! Cold BotPullEstimate.annotate runs once per map. Floors and cells are
//! already split. All anchors of a species in a room share one distribution.
use super::*;
use l2_bot_ai_planning_core::spot_table_math::{BuiltSpot, SpawnBuildItem};
use l2_bot_party_core::hunt_combat::{self as js, MinionGroupSpec, PullRecord};
use l2_hot_world_core::aggro_rules::{
    DEFAULT_HOSTILE_AGGRO_RANGE, NORMAL_AGGRO_MAX_Z, SOCIAL_ASSIST_MAX_Z_DIFFERENCE,
};
use std::{collections::HashMap, sync::Arc};

#[derive(Debug)]
pub(in crate::game_server::bots) struct Pulls {
    pub weights: Vec<(f64, f64)>,
    pub mean: f64,
}

pub(super) fn joiners(world: &LoadedWorldData) -> HashMap<u64, f64> {
    let mut groups: Vec<_> = world
        .minion_groups
        .iter()
        .map(|(&boss, g)| {
            (
                f64::from(boss),
                g.iter()
                    .map(|r| MinionGroupSpec {
                        minion_id: r.minion_id.into(),
                        min: r.min.into(),
                        max: r.max.into(),
                    })
                    .collect(),
            )
        })
        .collect();
    // A shared minion belongs to the first leader in the table. HashMap
    // iteration order cannot choose a different leader after each restart.
    groups.sort_unstable_by_key(|v| v.0 as u32);
    js::minion_joiners(&groups)
        .into_iter()
        .map(|(id, n)| (id.to_bits(), n))
        .collect()
}

pub(super) fn annotate(
    w: &LoadedWorldData,
    cell: &BuiltSpot,
    inputs: &[SpawnBuildItem],
    species: impl Iterator<Item = u32>,
    minions: &HashMap<u64, f64>,
) -> HashMap<u32, Arc<Pulls>> {
    let records: Vec<_> = cell
        .record_indices
        .iter()
        .map(|&r| {
            let p = &inputs[r as usize];
            let id = p.self_id as u32;
            let clan = w.npc_clans.get(&id);
            PullRecord {
                id_key: None,
                leader_key: None,
                group_key: None,
                self_id: id.into(),
                clan: clan.map_or_else(String::new, |c| c.clan_name.trim().to_owned()),
                help_radius: clan.map_or(0., |c| c.help_radius),
                hostile: w.npc_templates[&id].hostile,
                minion: false,
                x: p.x,
                y: p.y,
                z: p.z,
                aggro_range: w
                    .npc_aggro_ranges
                    .get(&id)
                    .map_or(DEFAULT_HOSTILE_AGGRO_RANGE, |&v| v.into()),
            }
        })
        .collect();
    let ids: Vec<_> = species.map(f64::from).collect();
    js::annotate_spot(
        &records,
        &ids,
        SOCIAL_ASSIST_MAX_Z_DIFFERENCE,
        NORMAL_AGGRO_MAX_Z,
        minions,
    )
    .into_iter()
    .map(|e| {
        (
            ids[e.entry_index as usize] as u32,
            Arc::new(Pulls {
                weights: e.pulls,
                mean: e.pull,
            }),
        )
    })
    .collect()
}
