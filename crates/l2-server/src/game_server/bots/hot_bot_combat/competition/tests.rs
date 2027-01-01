use super::*;
use crate::game_server::{
    bots::living_world::Interaction,
    clan::tests::{setup_clan_runtime, spawn_clan_player},
    teleport::tests::spawn_npc_in_world,
};

pub(super) fn prey(w: &LoadedWorldData, s: &mut WorldState) -> u32 {
    let t = w
        .npc_templates
        .values()
        .filter(|t| t.level < 10 && crate::game_server::bots::hunting_spots::huntable(t, ""))
        .min_by_key(|t| t.self_id)
        .unwrap();
    spawn_npc_in_world(w, s, t.self_id, 120030, 120000, -3000)
}

#[test]
fn a_focus_is_not_a_hit_and_a_first_attack_has_a_fifteen_second_lease() {
    let (_d, r) = setup_clan_runtime("pull-start");
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    s.sim.manual_now_ms = Some(1000);
    let a = fixtures::hunter(&r, &mut s, 0, 412);
    let b = fixtures::hunter(&r, &mut s, 20, 413);
    let npc = prey(w, &mut s);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&a)
        .unwrap()
        .target_npc_id = Some(npc);
    refresh_claims(&mut s.sim.living.bot_visibility, &[a]);
    let t = s.epoch_now_ms() as u64;
    assert!(owner(&s, npc, t).is_none());
    accepted(Some(w), &mut s, b as u32, npc);
    assert_eq!(owner(&s, npc, t).unwrap().owner, b);
    s.sim.manual_now_ms = Some(2300);
    accepted(Some(w), &mut s, b as u32, npc);
    assert!(owner(&s, npc, t + 16300).is_some());
    assert!(owner(&s, npc, t + 16301).is_none());
    assert_eq!(s.sim.living.work.hot_claims, 1);
    s.sim.manual_now_ms = Some(17301);
    accepted(Some(w), &mut s, a as u32, npc);
    assert_eq!(owner(&s, npc, t + 16301).unwrap().owner, a);
    s.npc_world.remove_npc_runtime_state(npc);
    assert!(owner(&s, npc, t + 16302).is_none());
}

#[test]
fn a_player_swing_counts_at_admission_and_the_damage_fallback_is_idempotent() {
    let (_d, r) = setup_clan_runtime("pull-player");
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    s.sim.manual_now_ms = Some(2000);
    let a = fixtures::hunter(&r, &mut s, 0, 414);
    let p = spawn_clan_player(&r, &mut s, 1, "late", "Late", 45);
    s.sessions.get_mut(&1).unwrap().known_bots.insert(a);
    assert!(s.hot_world.set_position(p as u32, 120020., 120000., -3000.));
    let npc = prey(w, &mut s);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&a)
        .unwrap()
        .target_npc_id = Some(npc);
    let t = s.epoch_now_ms();
    accepted(Some(w), &mut s, a as u32, npc);
    let mut out = vec![];
    combat::start_player_melee_swing(w, &r.store, &mut s, 1, p as u32, npc, 2000, &mut out);
    assert!(s.sessions[&1].combat.pending_hit.is_some());
    assert_eq!(s.sim.living.work.hot_disputes, 1);
    let b = &s.sim.living.bots[s.sim.living.by_id[&a]];
    assert_eq!(b.last_interaction(p), Some((Interaction::MobContested, t)));
    assert!(!b.recent_attack(p, t));
    for _ in 0..3 {
        accepted(Some(w), &mut s, p as u32, npc);
    }
    assert_eq!(s.sim.living.work.hot_disputes, 1);
    assert_eq!(owner(&s, npc, t as u64).unwrap().owner, a);
}

#[test]
fn party_help_mob_death_and_a_new_session_do_not_inherit_an_old_dispute() {
    let (_d, r) = setup_clan_runtime("pull-owner");
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    s.sim.manual_now_ms = Some(2000);
    let a = fixtures::hunter(&r, &mut s, 0, 415);
    let p = spawn_clan_player(&r, &mut s, 1, "peer", "Peer", 45);
    assert!(s.hot_world.set_position(p as u32, 120020., 120000., -3000.));
    let npc = prey(w, &mut s);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&a)
        .unwrap()
        .target_npc_id = Some(npc);
    let t = s.epoch_now_ms() as u64;
    accepted(Some(w), &mut s, p as u32, npc);
    assert!(!access::allowed(&s, a, npc, t, true));
    s.char_to_conn.insert(p, 7);
    assert!(owner(&s, npc, t).is_none());
    s.char_to_conn.insert(p, 1);
    s.sim
        .parties
        .insert_test_party(p, 0, &[(p, "Peer"), (a, "Heals")]);
    assert!(access::allowed(&s, a, npc, t, true));
    s.npc_world.hunt_claims.remove(npc);
    accepted(Some(w), &mut s, a as u32, npc);
    accepted(Some(w), &mut s, p as u32, npc);
    assert_eq!(s.sim.living.work.hot_disputes, 0);
    combat::apply_damage_to_npc_from_bot(
        w,
        &r.store,
        &mut s,
        a as u32,
        npc,
        99_999_999,
        2000,
        &mut vec![],
        None,
        false,
        None,
    );
    assert!(s.npc_world.npcs[&npc].dead);
    assert!(!s.npc_world.hunt_claims.by_npc.contains_key(&npc));
}
