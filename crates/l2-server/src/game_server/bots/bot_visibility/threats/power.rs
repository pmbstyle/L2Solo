//! JS BotPvpRisk.combatStrength. Everything used to rank a target comes
//! from the visible world and cached actor. No inventory query during combat.
use super::*;
use l2_bot_ops_core::bot_roles::{ActorRoleInput, should_rest_for_mana};
use l2_bot_party_core::{
    party_loot_pvp::visible_resources,
    tactics_utility::{PvpCombatStrengthInput, pvp_combat_strength, pvp_ratio},
};
use l2_hot_world_core::EntitySnapshot;

pub(in crate::game_server) fn potions(items: &[ItemRecord]) -> u32 {
    items
        .iter()
        .map(|i| {
            let heal = match i.self_id {
                1060 => 112,
                727 | 1061 => 336,
                1539 => 700,
                1540 => 435,
                _ => 0,
            };
            heal * i.amount.clamp(0, 3) as u32
        })
        .sum()
}

pub(in crate::game_server::bots) fn role(a: &PlayerActorView) -> ActorRoleInput {
    ActorRoleInput {
        class_id: Some(a.class_id.into()),
        level: Some(a.level.into()),
        bot_character_id: None,
    }
}

fn base(a: &EntitySnapshot, level: f64, magic: bool) -> PvpCombatStrengthInput {
    let (hp, max_hp, mp, max_mp, cp, max_cp) = (
        a.hp.into(),
        a.max_hp.into(),
        a.mp.into(),
        a.max_mp.into(),
        a.cp.into(),
        a.max_cp.into(),
    );
    let resources = visible_resources(
        pvp_ratio(hp, max_hp, 1.),
        pvp_ratio(cp, max_cp, 0.),
        pvp_ratio(mp, max_mp, 1.),
        magic,
    );
    PvpCombatStrengthInput {
        level,
        hp,
        max_hp,
        mp,
        max_mp,
        cp,
        max_cp,
        resources,
        gear_value: 0.,
        potion_stock: 0.,
        summon_power: 0.,
        offense: 0.,
        speed: 0.,
        p_def: 0.,
        m_def: 0.,
    }
}
fn summon(s: &WorldState, id: i64) -> Option<f64> {
    let key = s.npc_world.active_summon_for_owner(id)?;
    let npc = s.npc_world.npcs.get(&key)?;
    let stats = &npc.template;
    let a = s.hot_world.get_entity(key)?;
    if npc.dead || a.flags & FLAG_ALIVE == 0 || a.hp <= 0. {
        return None;
    }
    let level = s
        .npc_world
        .summons
        .get(&key)
        .map(|v| v.pet_level)
        .filter(|&v| v > 0)
        .unwrap_or(stats.level);
    let mut input = base(&a, level as f64, false);
    input.offense = stats.p_atk;
    input.speed = stats.atk_spd as f64;
    input.p_def = stats.p_def;
    input.m_def = stats.m_def;
    Some(pvp_combat_strength(&input).power)
}

pub(super) fn value(
    w: Option<&LoadedWorldData>,
    s: &WorldState,
    a: &PlayerActorView,
    snap: &EntitySnapshot,
) -> f64 {
    let mage = should_rest_for_mana(&role(a));
    let mut p = base(snap, a.level.into(), mage);
    p.gear_value = w.map_or(0., |w| {
        a.paperdoll
            .iter()
            .filter(|i| i.self_id > 0)
            .filter_map(|i| w.item_wire.get(&(i.self_id as u32)))
            .map(|r| r.price.max(0.))
            .sum::<f64>()
            .round()
    });
    p.potion_stock = a.pvp_potions as f64;
    p.offense = if mage { a.combat.m_atk } else { a.combat.p_atk };
    p.speed = if mage {
        a.combat.cast_spd
    } else {
        a.combat.atk_spd
    } as f64;
    p.p_def = a.combat.p_def;
    p.m_def = a.combat.m_def;
    p.summon_power = summon(s, a.char_id).unwrap_or_default();
    pvp_combat_strength(&p).power
}
