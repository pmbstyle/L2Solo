//! Exercise the combat dispatcher without putting the target in char_to_conn.
use super::*;
use crate::game_server::bots::{aid::hostile, recovery};
use crate::game_server::{combat, effects, teleport::tests::add_player_in_world};
use l2_hot_combat_core::{CombatRng, abnormal_mask_for_key};

#[test]
fn visible_poison_is_cast_by_the_npc_loop_and_ticks_once_on_the_bot_epoch() {
    let (_dir, rt) = setup_runtime();
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let mut b = make_bot_with_class(
        w,
        &[],
        &rt.store,
        57,
        "human",
        57,
        Some(18),
        1000,
        78,
        Some(0),
        None,
        None,
    )
    .unwrap();
    let id = b.id;
    let entity = id as u32;
    b.profile.as_mut().unwrap().hp_regen = 0.;
    let (i, _) = put(w, &mut s, b);
    let monster = spawn_npc_in_world(w, &mut s, 1157, 120024, 120000, -3000);
    let spell = &w.npc_combat_skills[&1157][0];
    assert_eq!((spell.self_id, spell.level), (4035, 6));
    let mut out = vec![];
    s.npc_world.next_aggro_sweep_ms = u64::MAX;
    combat::enter_npc_combat(&mut s, monster, entity, 1000, &mut out);
    assert!(s.npc_world.npcs[&monster].combat.is_some());
    let old = s.hot_world.get_entity(monster).unwrap();
    let full = s.hot_world.get_entity(entity).unwrap();
    let mut count = 0;
    for n in 1..=128 {
        let now = n * 60_000;
        // Each iteration starts from the same undamaged actors. Keep the
        // real AI choice, target classification, LOS, MP and resistance roll.
        s.npc_world.rng = CombatRng::new(n * 19_803);
        let c = s
            .npc_world
            .npcs
            .get_mut(&monster)
            .unwrap()
            .combat
            .as_mut()
            .unwrap();
        c.combat_active_at_ms = now;
        c.pending_hit = None;
        c.swing_end_ms = 0;
        s.hot_world
            .set_vitals(monster, old.hp, old.max_hp, old.max_mp, old.max_mp, 0., 0.);
        combat::tick_combat(w, &rt.store, &mut s, now, &mut out);
        if s.npc_world
            .npc_skill_cooldowns
            .get(&monster)
            .and_then(|table| table.get(&4035))
            .is_some_and(|&due| due > now)
        {
            count += 1;
            let mp = s.hot_world.get_entity(monster).unwrap().mp;
            assert!((f64::from(old.max_mp - mp) - spell.consumed_mp).abs() < 0.001);
        }
        if !s.sim.living.bots[i].buffs.active.is_empty() {
            break;
        }
    }
    assert!(
        count > 0,
        "the active selection branch was never reached for a bot"
    );
    let now = s.epoch_now_ms().max(0) as u64;
    assert_eq!(s.sim.living.work.hot_npc_spells, count);
    assert_eq!(s.sim.living.work.hot_npc_debuffs, 1);
    let b = &s.sim.living.bots[i];
    assert_eq!(b.buffs.active.len(), 1);
    let e = &b.buffs.active[0];
    assert_eq!((e.id, e.source_id), (4035, monster));
    let tick = e.dot.unwrap();
    assert_eq!(b.buffs.mask(now), abnormal_mask_for_key("poison"));
    assert_eq!(s.hot_world.get_entity(entity).unwrap().hp, full.hp);
    assert!(tick.next_at_ms >= now && tick.next_at_ms <= now + 3100);
    assert!(hostile::defense(&s, entity).is_some());
    s.sim.living.bots[i].profile.as_mut().unwrap().hp_regen = 0.;
    recovery::visible(&mut s, i, tick.next_at_ms - 1, &mut out);
    assert_eq!(s.hot_world.get_entity(entity).unwrap().hp, full.hp);
    for _ in 0..2 {
        recovery::visible(&mut s, i, tick.next_at_ms, &mut out);
        let left = s.hot_world.get_entity(entity).unwrap().hp;
        assert_eq!(left, full.hp - 44.);
        assert_eq!(s.sim.living.bots[i].hp as f32, left);
    }
}

#[test]
fn player_root_preserves_an_attack_sleep_interrupts_it_damage_wakes_without_breaking_root() {
    let (_dir, rt) = setup_runtime();
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let b = make_bot_with_class(
        w,
        &[],
        &rt.store,
        85,
        "human",
        85,
        Some(64),
        1000,
        78,
        Some(2),
        None,
        None,
    )
    .unwrap();
    let id = b.id;
    let entity = id as u32;
    let focus = **b.profile.as_ref().unwrap().tactics.focus.as_ref().unwrap();
    let (i, mob) = put(w, &mut s, b);
    let player = add_player_in_world(
        &rt,
        &mut s,
        1,
        "pvp_harm",
        "WatchRoot",
        120010,
        120000,
        -3000,
        250,
    ) as u32;
    let now = s.epoch_now_ms().max(0) as u64;
    let wall = 11_000;
    let mut out = vec![];
    let force = |state: &mut WorldState, src, id, out: &mut Vec<OutboundCmd>| {
        effects::apply_landed_skill_effect_to_target(
            w, &rt.store, state, src, entity, id, 1, wall, false, out,
        )
    };
    s.sessions.get_mut(&1).unwrap().known_bots.remove(&id);
    assert!(!force(&mut s, player, 1201, &mut out));
    assert!(!force(&mut s, mob, 4046, &mut out), "unengaged NPC");
    s.sessions.get_mut(&1).unwrap().known_bots.insert(id);
    let actor = s.hot_world.get_entity(entity).unwrap();
    begin(w, &rt.store, &mut s, i, mob, focus, &actor, now, &mut out);
    let pending = s.sim.living.bot_visibility.pve[&id].pending_skill.unwrap();
    let paid = s.hot_world.get_entity(entity).unwrap().mp;
    s.sim.living.bots[i].target_x = 120500;
    assert!(force(&mut s, player, 1201, &mut out));
    assert_eq!(s.sim.living.bots[i].target_x, 120000);
    assert!(!s.sim.living.bots[i].buffs.can_move(now));
    assert!(s.sim.living.bot_visibility.pve[&id].pending_skill.is_some());
    assert!(s.sim.living.bot_visibility.is_retaliating(id));
    assert!(bot_visibility::bot_melee_target(&s, entity).is_some());
    let stats = hostile::resistance(w, &s, entity, "root").unwrap();
    assert_eq!(
        stats.base,
        s.sim.living.bots[i]
            .profile
            .as_ref()
            .unwrap()
            .resistance_stats
    );
    assert_ne!(stats.base, [20; 3]);
    combat::enter_npc_combat(&mut s, mob, entity, wall, &mut out);
    assert!(force(&mut s, mob, 4046, &mut out));
    assert!(s.sim.living.bot_visibility.pve[&id].pending_skill.is_none());
    assert_eq!(s.sim.living.work.hot_player_debuffs, 1);
    assert_eq!(s.sim.living.work.hot_cast_interrupts, 1);
    assert!(!s.sim.living.bots[i].buffs.can_attack(now));
    land(
        w,
        &rt.store,
        &mut s,
        id,
        entity,
        pending,
        64,
        pending.land_at_ms,
        wall,
        &mut out,
    );
    assert!(s.sim.living.bots[i].buffs.charges.empty());
    assert!(
        !s.sim.living.bots[i]
            .buffs
            .available(focus.skill.skill_id, now)
    );
    assert_eq!(s.hot_world.get_entity(entity).unwrap().mp, paid);
    assert_eq!(
        bot_visibility::apply_damage_to_bot(
            &mut s,
            mob,
            entity,
            5,
            wall,
            &mut out,
            Some((w, &rt.store)),
            None
        ),
        5
    );
    let b = &s.sim.living.bots[i];
    assert!(b.buffs.can_attack(now));
    assert!(!b.buffs.can_move(now));
    assert_eq!(b.buffs.mask(now), abnormal_mask_for_key("root"));
}
