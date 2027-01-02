use super::*;
use l2_hot_combat_core::{CombatRng, WeaponKind};

#[test]
fn backstab_checks_heading_when_chosen_and_again_after_the_target_turns() {
    let (_dir, rt) = setup_runtime();
    let w = &rt.world_data;
    let mut state = rt.state.lock().unwrap();
    let bot = make_bot_with_class(
        w,
        &[],
        &rt.store,
        45,
        "human",
        45,
        Some(64),
        1000,
        78,
        Some(8),
        None,
        None,
    )
    .unwrap();
    let id = bot.id;
    let p = bot.profile.as_ref().unwrap();
    assert_eq!(p.weapon, WeaponKind::Knife);
    let choose = |behind| {
        p.tactics
            .choose_attack(
                &bot,
                bot.hp,
                bot.mp,
                p.stats.p_atk,
                false,
                |id| id == 30,
                crate::game_server::bots::tactics::Aim {
                    behind,
                    distance: 12.,
                    ..Default::default()
                },
            )
            .copied()
    };
    assert!(choose(false).is_none());
    let stab = choose(true).unwrap();
    assert_eq!(stab.skill.skill_id, 30);
    assert!(stab.conditions.blow.unwrap().requires_rear());
    assert!(!stab.forecast(&bot, bot.hp, bot.mp));
    let (slot, mob) = put(w, &mut state, bot);
    let before = state.hot_world.get_entity(mob).unwrap().hp;
    let mp = state.sim.living.bots[slot].mp;
    // The same low roll would even pass the player's 3% front cap.
    let seed = (1..2_000_000)
        .find(|&n| CombatRng::new(n).next_f64() < 0.01)
        .unwrap();
    let strike = |s: &mut WorldState, now, head| {
        s.npc_world.npcs.get_mut(&mob).unwrap().head = 0;
        let from = s.hot_world.get_entity(id as u32).unwrap();
        begin(w, &rt.store, s, slot, mob, stab, &from, now, &mut vec![]);
        let cast = s.sim.living.bot_visibility.pve[&id].pending_skill.unwrap();
        s.npc_world.npcs.get_mut(&mob).unwrap().head = head;
        s.npc_world.rng = CombatRng::new(seed);
        land(
            w,
            &rt.store,
            s,
            id,
            id as u32,
            cast,
            64,
            cast.land_at_ms,
            cast.land_at_ms,
            &mut vec![],
        );
        assert!(s.sim.living.bot_visibility.pve[&id].pending_skill.is_none());
        cast.land_at_ms
    };
    let at = strike(&mut state, 1500, 32768);
    assert_eq!(state.sim.living.work.blow_attacks, 1);
    assert_eq!(state.sim.living.work.blows_landed, 0);
    assert_eq!(state.hot_world.get_entity(mob).unwrap().hp, before);
    assert!((mp - state.sim.living.bots[slot].mp - stab.skill.mp_cost).abs() < 0.001);
    strike(&mut state, at + stab.reuse as u64 + 100, 0);
    assert_eq!(state.sim.living.work.blow_attacks, 2);
    assert_eq!(state.sim.living.work.blows_landed, 1);
    assert!(state.hot_world.get_entity(mob).unwrap().hp < before);
}
