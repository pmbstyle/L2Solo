//! Creation-only grants, following GeneratedColdSeeder.ensureBaseLoadout.
//! The seed retains its original class even when it starts above a transfer
//! threshold. Restoring a character must never grant another set of items.
use crate::data_loader::LoadedWorldData;
use crate::game_server::starter;
use crate::persistence::{NewItemSpec, NewSkillSpec};
use l2_bot_ops_core::bot_roles::is_caster_role;

pub(super) struct SeedLoadout {
    pub gear: Vec<NewItemSpec>,
    pub skills: Vec<NewSkillSpec>,
}

pub(super) fn for_seed(
    world: &LoadedWorldData,
    base_class: u32,
    profession: u32,
    level: i32,
    role: &str,
) -> SeedLoadout {
    let mut gear = if level >= 20 {
        starter::gear_from_specs(world, &super::bot_visibility::bot_grade_gear_specs(world, profession, level))
    } else {
        starter::gear(world, base_class)
    };
    // C4BeginnerShots.grant: bound tutorial charges, not the tradeable NG stacks.
    let (self_id, amount) = if is_caster_role(role, Some(i64::from(profession))) {
        (5790, 300)
    } else {
        (5789, 600)
    };
    if let Some(wire) = world.item_wire.get(&self_id) {
        gear.push(NewItemSpec {
            self_id,
            name: wire.name.clone(),
            amount,
            equipped: false,
            slot: 0,
            class1: wire.class1,
            class2: wire.class2,
        });
    }
    SeedLoadout {
        gear,
        skills: super::training::eligible(world, profession, level),
    }
}
