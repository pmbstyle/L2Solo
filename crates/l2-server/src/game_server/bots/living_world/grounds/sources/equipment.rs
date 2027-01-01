//! Compact source filters for real equipment. One template and two level
//! masks per item, irrespective of the number of NPCs and floors. Prices,
//! party checks, risk and the actual drop rate are evaluated per hunter.
use super::*;
use l2_bot_ai_core::gear_planner as gear;

struct Row {
    template: gear::GearItem,
    ordinary: u128,
    spoil: u128,
}

#[derive(Default)]
pub(super) struct Equipment {
    by_grade: [Vec<Row>; 6],
}

impl Equipment {
    pub(super) fn build(world: &LoadedWorldData, index: &Sites, spots: &[BotSpot]) -> Self {
        let mut catalog = Self::default();
        for (&id, sources) in &index.items {
            let Some(item) = economy::gear_item(world, id) else {
                continue;
            };
            if !(item.kind.starts_with("Weapon.") || item.kind.starts_with("Armor.")) {
                continue;
            }
            let grade = gear::rank_of(Some(&item.rank));
            let mut ordinary = 0;
            let mut spoil = 0;
            for src in sources {
                let spot = &spots[src.spot];
                if spot.habitat.field > 0 && spot.habitat.production <= 0. {
                    continue;
                }
                let npc = spot.npc_level as i32;
                // BotTargetScorer ordinary floor (-7), native ceiling (+4).
                // Lower earning routes and regular raids have separate planners.
                let (lo, hi) = ((npc - 4).max(1), (npc + 7).min(127));
                if hi < lo {
                    continue;
                }
                let bits = (u128::MAX << lo) & (u128::MAX >> (127 - hi));
                if src.kind == KIND_SPOIL {
                    spoil |= bits;
                } else {
                    ordinary |= bits;
                }
            }
            if ordinary | spoil != 0 {
                catalog.by_grade[grade].push(Row {
                    template: item,
                    ordinary,
                    spoil,
                });
            }
        }
        for group in &mut catalog.by_grade {
            group.sort_unstable_by_key(|r| r.template.self_id as u32);
        }
        catalog
    }
}

impl Sites {
    pub(in crate::game_server::bots::living_world) fn equipment(
        &self,
        level: i32,
        grade: usize,
        spoiler: bool,
    ) -> impl Iterator<Item = &gear::GearItem> {
        let mask = 1u128.checked_shl(level as u32).unwrap_or_default();
        self.gear
            .by_grade
            .get(grade)
            .into_iter()
            .flatten()
            .filter(move |r| r.ordinary & mask != 0 || spoiler && r.spoil & mask != 0)
            .map(|r| &r.template)
    }
}
