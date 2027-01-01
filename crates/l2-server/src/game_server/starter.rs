//! Shared C4 starting equipment and level-one skills. The caller selects the
//! starting class and the shot policy for the player or generated character.
use crate::data_loader::LoadedWorldData;
use crate::persistence::{NewItemSpec, NewSkillSpec};

pub(super) fn gear(world: &LoadedWorldData, class_id: u32) -> Vec<NewItemSpec> {
    gear_from_specs(world, world.starter_items_for_class(class_id))
}

pub(super) fn gear_from_specs(world: &LoadedWorldData, gear_specs: &[crate::data_loader::StarterItemSpec]) -> Vec<NewItemSpec> {
    let has_two_handed_weapon = gear_specs.iter().any(|spec| {
        spec.equipped
            && world
                .item_wire
                .get(&spec.self_id)
                .is_some_and(|w| w.slot == 14)
            && world
                .static_world
                .get_item_meta(spec.self_id)
                .is_some_and(|m| m.kind.starts_with("Weapon."))
    });
    gear_specs
        .iter()
        .map(|spec| {
            let wire = world.item_wire.get(&spec.self_id);
            let slot = wire.map(|w| w.slot as i32).unwrap_or(0);
            NewItemSpec {
                self_id: spec.self_id,
                name: wire
                    .map(|w| w.name.clone())
                    .unwrap_or_else(|| spec.name.clone()),
                amount: spec.amount,
                equipped: spec.equipped && !(has_two_handed_weapon && slot == 8),
                slot,
                class1: wire.map(|w| w.class1).unwrap_or(0),
                class2: wire.map(|w| w.class2).unwrap_or(0),
            }
        })
        .collect()
}

pub(super) fn skills(world: &LoadedWorldData, class_id: u32) -> Vec<NewSkillSpec> {
    world
        .base_skills_for_class(class_id)
        .into_iter()
        .map(|sk| NewSkillSpec {
            self_id: sk.self_id,
            name: sk.name,
            passive: sk.passive,
            level: sk.level,
        })
        .collect()
}
