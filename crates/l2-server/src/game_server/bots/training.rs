//! Free class skills, following BotClassProgression.reconcile and SkillBookCatalog.
use std::collections::BTreeMap;

use crate::data_loader::LoadedWorldData;
use crate::persistence::NewSkillSpec;

pub(super) fn eligible(world: &LoadedWorldData, class: u32, level: i32) -> Vec<NewSkillSpec> {
    let mut skills = BTreeMap::<u32, NewSkillSpec>::new();
    for id in crate::data_loader::class_lineage(class).into_iter().rev() {
        let Some(tree) = world.skill_trees.get(&id) else {
            continue;
        };
        for entry in tree {
            let Some(def) = world.skill_def(entry.self_id) else {
                continue;
            };
            // Require a real tree rank and definition. A gap in the data can
            // never grant an unrelated rank just because its number is lower.
            let Some(rank) = entry
                .levels
                .iter()
                .filter(|r| r.p_level <= level && def.levels.contains(&r.level))
                .map(|r| r.level)
                .max()
            else {
                continue;
            };
            skills
                .entry(entry.self_id)
                .and_modify(|s| s.level = s.level.max(rank))
                .or_insert_with(|| NewSkillSpec {
                    self_id: entry.self_id,
                    name: if entry.name.is_empty() {
                        def.name.clone()
                    } else {
                        entry.name.clone()
                    },
                    passive: def.passive,
                    level: rank,
                });
        }
    }
    skills.into_values().collect()
}
