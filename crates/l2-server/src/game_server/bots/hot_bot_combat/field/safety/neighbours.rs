//! SpotService.idlePack over the result of the existing AoI query. Keep
//! numeric handles and shared clan names. A large field search builds one
//! ordered X axis and reuses it across both the near and far candidates.
use super::{LoadedWorldData, WorldState};
use crate::game_server::npc_world::NpcInstance;
use l2_bot_party_core::hunt_combat::PullArea;
use l2_hot_world_core::{
    FLAG_ALIVE,
    aggro_rules::{
        DEFAULT_HOSTILE_AGGRO_RANGE, NORMAL_AGGRO_MAX_Z, SOCIAL_ASSIST_MAX_Z_DIFFERENCE,
    },
};
use std::sync::Arc;

const LINEAR_LIMIT: usize = 32;

struct Idle {
    id: u32,
    x: f32,
    y: f32,
    z: f32,
    clan: Option<Arc<str>>,
    aggro: Option<f64>,
}

#[derive(Default)]
pub(super) struct Pack {
    mobs: Vec<Idle>,
    groups: Vec<(u32, u32)>,
    widest: f64,
}

impl Pack {
    pub(super) fn new(world: &LoadedWorldData, state: &WorldState, ids: &[u32]) -> Self {
        let npcs = &state.npc_world;
        let mut result = Self::default();
        for &id in ids {
            let Some(n) = npcs.npcs.get(&id) else {
                continue;
            };
            let t = &n.template;
            if n.dead
                || n.combat.is_some()
                || t.kind != "Monster"
                || t.raid_boss
                || world.raid_minion_ids.contains(&t.self_id)
                || npcs.summons.contains_key(&id)
            {
                continue;
            }
            let Some(p) = state.hot_world.get_entity(id) else {
                continue;
            };
            if p.flags & FLAG_ALIVE == 0 || p.hp <= 0. {
                continue;
            }
            // An idle minion is always counted via its family, even across
            // a gap in the clan/aggro radius. A busy sibling is not counted.
            if let Some(&leader) = npcs.minion_leader_by_npc.get(&id) {
                if npcs
                    .npcs
                    .get(&leader)
                    .is_some_and(|boss| !boss.template.raid_boss && boss.template.kind != "Boss")
                {
                    result.groups.push((leader, id));
                }
                continue;
            }
            if npcs.minions_by_leader.contains_key(&id) {
                result.groups.push((id, id));
            }
            let clan = n
                .blueprint
                .as_ref()
                .filter(|b| !b.clan_name.is_empty())
                .map(|b| Arc::clone(&b.clan_name));
            let aggro = t.hostile.then(|| {
                n.blueprint
                    .as_ref()
                    .map(|bp| f64::from(bp.aggro_radius))
                    .or_else(|| {
                        world
                            .npc_aggro_ranges
                            .get(&t.self_id)
                            .copied()
                            .map(f64::from)
                    })
                    .unwrap_or(DEFAULT_HOSTILE_AGGRO_RANGE)
            });
            if clan.is_none() && aggro.is_none() {
                continue;
            }
            result.widest = result.widest.max(aggro.unwrap_or_default());
            result.mobs.push(Idle {
                id,
                x: p.x,
                y: p.y,
                z: p.z,
                clan,
                aggro,
            });
        }
        if result.mobs.len() > LINEAR_LIMIT {
            result.mobs.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
        }
        if result.groups.len() > LINEAR_LIMIT {
            result.groups.sort_unstable();
        }
        result
    }

    pub(super) fn size(&self, state: &WorldState, target: &NpcInstance) -> u64 {
        let id = target.id;
        let Some(p) = state.hot_world.get_entity(id) else {
            return 1;
        };
        let leader = state
            .npc_world
            .minion_leader_by_npc
            .get(&id)
            .copied()
            .unwrap_or(id);
        let family = if self.groups.len() > LINEAR_LIMIT {
            let start = self.groups.partition_point(|&(key, _)| key < leader);
            let end = self.groups.partition_point(|&(key, _)| key <= leader);
            &self.groups[start..end]
        } else {
            &self.groups[..]
        };
        let mut n = 1 + family
            .iter()
            .filter(|&&(key, other)| key == leader && other != id)
            .count() as u64;

        let (clan, help_radius) = target
            .blueprint
            .as_ref()
            .map_or(("", 0.), |b| (b.clan_name.trim(), b.help_radius));
        let area = PullArea {
            clan,
            help_radius,
            assist_z: SOCIAL_ASSIST_MAX_Z_DIFFERENCE,
            aggro_z: NORMAL_AGGRO_MAX_Z,
        };
        let (x, y, z) = (f64::from(p.x), f64::from(p.y), f64::from(p.z));
        let nearby = if self.mobs.len() > LINEAR_LIMIT {
            let r = self.widest.max(help_radius);
            let start = self.mobs.partition_point(|m| f64::from(m.x) < x - r);
            let end = self.mobs.partition_point(|m| f64::from(m.x) <= x + r);
            &self.mobs[start..end]
        } else {
            &self.mobs[..]
        };
        for other in nearby {
            if other.id == id || other.id == leader {
                continue;
            }
            let dx = f64::from(other.x) - x;
            let dy = f64::from(other.y) - y;
            if area.attracts(
                dx * dx + dy * dy,
                f64::from(other.z) - z,
                other.clan.as_deref().unwrap_or("").trim(),
                other.aggro,
            ) {
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests;
