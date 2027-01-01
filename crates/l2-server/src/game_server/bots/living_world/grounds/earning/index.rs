//! Per-world spawn facts. Merge only duplicate aliases of the same
//! species and floor. Do not make a separate catalogue per hunter.
use super::*;
use l2_bot_ai_core::dialogue_policy::{LearningNpcIn, LearningStageRow, learning_compute_stages};
use l2_cold_world_core::rewards::calc_acquired_exp;
use l2_spot_eval_core::MobSpec;

pub(super) struct Target {
    pub mob: MobSpec,
    opponent: l2_matchup_core::NpcRecord,
    pub rewards: Option<u32>,
}

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Index {
    pub(super) mobs: HashMap<u32, Target>,
    stages: Vec<LearningStageRow>,
    levels: Vec<Vec<usize>>,
    pub(super) rates: RateProfile,
}

impl Index {
    pub(in crate::game_server::bots::living_world) fn opponent(
        &self,
        npc: u32,
    ) -> Option<&l2_matchup_core::NpcRecord> {
        Some(&self.mobs.get(&npc)?.opponent)
    }

    pub(in crate::game_server::bots::living_world) fn build(
        w: &LoadedWorldData,
        spots: &[BotSpot],
        rates: RateProfile,
    ) -> Self {
        // JS adds Festival of Darkness NPCs outside DataCache.npcs. These
        // scripted waves pay festival rewards and must not move the median
        // EXP of an ordinary kill (or the learning curves of all hunters).
        let f = &w.seven_signs_catalog;
        let festival: HashSet<_> = [
            &f.dawn_primary,
            &f.dusk_primary,
            &f.dawn_secondary,
            &f.dusk_secondary,
            &f.dawn_chests,
            &f.dusk_chests,
        ]
        .into_iter()
        .flatten()
        .flatten()
        .map(|p| p.npc_id)
        .collect();
        let npcs: Vec<_> = w
            .npc_templates
            .values()
            .filter(|n| !festival.contains(&n.self_id))
            .map(|n| LearningNpcIn {
                self_id: n.self_id.into(),
                level: f64::from(n.level),
                is_monster: n.kind == "Monster",
                raid_boss: n.raid_boss,
                reward: calc_acquired_exp(n.level, n.exp),
            })
            .collect();
        let xp: Vec<_> = w
            .static_world
            .experience()
            .levels
            .iter()
            .map(|x| *x as f64)
            .collect();
        let stages = learning_compute_stages(&xp, &npcs).unwrap_or_default();
        let mut seen = HashSet::new();
        let mut mobs = HashMap::new();
        let mut levels = vec![Vec::new(); 101];
        for (i, s) in spots.iter().enumerate() {
            let Some(band) = levels.get_mut(s.npc_level as usize) else {
                continue;
            };
            if s.habitat.field == 0
                || s.habitat.production <= 0.
                || !seen.insert((s.habitat.field, s.npc_id))
            {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(e) = mobs.entry(s.npc_id) {
                let Some((mob, opponent)) = combat::mob(w, s) else {
                    continue;
                };
                let rewards = w
                    .static_world
                    .get_reward_ordinal(s.npc_id)
                    .and_then(|id| u32::try_from(id).ok());
                e.insert(Target { mob, opponent, rewards });
            }
            band.push(i);
        }
        Self {
            mobs,
            stages,
            levels,
            rates,
        }
    }
    pub(in crate::game_server::bots::living_world) fn half_life(&self, level: i32) -> Option<f64> {
        self.stages
            .iter()
            .find(|s| (s.min_level..=s.max_level).contains(&(level as u32)))
            .map(|s| s.half_life.into())
    }
    /// Walk the entire level window in distance-from-level order. Allocate
    /// one slot per band before a second pass so densely spawned low grades
    /// cannot consume every simulation. Rotate only on a fresh decision.
    pub(super) fn alternatives(&self, level: i32, seed: u64, mut add: impl FnMut(usize) -> bool) {
        let gaps = [
            0, -1, 1, -2, 2, -3, 3, -4, 4, -5, 5, -6, 6, -7, 7, -8, 8, -9, -10, -11, -12, -13, -14,
            -15,
        ];
        for lap in 0..3usize {
            for gap in gaps {
                let Some(band) = self.levels.get((level + gap) as usize) else {
                    continue;
                };
                if lap >= band.len() {
                    continue;
                }
                let pivot = hash64(seed ^ (level + gap) as u64) as usize % band.len();
                if !add(band[(pivot + lap) % band.len()]) {
                    return;
                }
            }
        }
    }
}
