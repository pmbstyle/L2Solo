//! The same item projection feeds PartyLootAllocator, combat readiness,
//! and hunting objectives. Read static templates only on gear decisions.
use super::*;
use l2_bot_ai_core::gear_planner::{self as policy, GearItem};

pub(in crate::game_server::bots::living_world) fn gear_item(
    world: &LoadedWorldData,
    id: u32,
) -> Option<GearItem> {
    let item = world.static_world.get_item(id)?;
    if item.slot == 0 || !gear::validated(world, id) {
        return None;
    }
    let meta = world.static_world.get_item_meta(id)?;
    if !policy::is_named_item(&meta.name) {
        return None;
    }
    Some(GearItem {
        self_id: id as f64,
        slot: item.slot as i32,
        rank: shots::normalize_rank(&meta.rank).into(),
        kind: meta.kind.clone(),
        name: meta.name.clone(),
        p_atk: item.p_atk,
        m_atk: item.m_atk,
        p_def: item.p_def,
        m_def: item.m_def,
        mp: item.max_mp,
        max_mp: item.max_mp,
        price: item.price,
        is_real: true,
    })
}

/// JS computeCombatReadiness accepts a starter weapon retained from the
/// interim profession. It still uses the current role for the level margin.
pub(in crate::game_server::bots::living_world) fn readiness(
    w: &LoadedWorldData,
    b: &BotState,
) -> Option<policy::CombatReadiness> {
    let equipped = b
        .profile
        .as_ref()?
        .kit
        .items
        .iter()
        .filter(|r| r.amount > 0 && r.equipped)
        .filter_map(|r| {
            let mut item = gear_item(w, r.self_id)?;
            item.slot = r.slot;
            Some(item)
        })
        .collect::<Vec<_>>();
    let class = Some(b.class_id as f64);
    let earlier = infer_role(&ActorRoleInput {
        class_id: Some(policy::interim_class_id_for(class) as i64),
        level: None,
        bot_character_id: Some(b.id),
    });
    Some(policy::compute_combat_readiness(
        b.level as f64,
        &b.role,
        class,
        earlier,
        &equipped,
    ))
}
