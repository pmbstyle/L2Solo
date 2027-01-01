use super::*;
use crate::game_server::bots::profile;
use crate::game_server::teleport::tests::{setup_runtime, spawn_npc_in_world};

fn hunter(rt: &GameRuntime, s: &mut WorldState) -> (i64, usize, Restore) {
    let id = super::super::tests::companion(rt, s, 16, 100., 200.);
    let slot = s.sim.living.by_id[&id];
    s.sim.parties = Default::default();
    let b = &mut s.sim.living.bots[slot];
    b.activity = "hunting".into();
    b.party_id = None;
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills = vec![(1011, 6, false)];
    kit.items.retain(|i| i.equipped);
    profile::refresh(b, &rt.world_data, kit, &[], true);
    let h = b.profile.as_ref().unwrap().tactics.restores[0];
    assert!(alone(s, slot));
    (id, slot, h)
}

#[test]
fn a_short_reuse_defers_sitting_but_charges_only_when_cast_and_heals_at_release() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let (id, i, skill) = hunter(&rt, &mut s);
    let mut out = Vec::new();
    let max = s.sim.living.bots[i].max_mp;
    set_vitals(&rt.world_data, &rt.store, &mut s, id, 120., max, &mut out);
    let mp = s.sim.living.bots[i].mp;
    s.sim.living.bots[i].buffs.reserve(skill.id, 10000, 400);
    assert!(instead_of_rest(&s, i, 10000));
    assert!(choose(&mut s, i, 10000).is_none());
    assert_eq!(s.sim.living.bots[i].mp, mp);
    let mut turn = |s: &mut WorldState, n| tick(&rt.world_data, &rt.store, s, i, n, n, &mut out);
    assert!(turn(&mut s, 10400));
    let release = s.sim.living.bot_visibility.pve[&id]
        .care
        .cast
        .as_ref()
        .unwrap()
        .release;
    assert!(turn(&mut s, release - 1));
    let paid = s.sim.living.bots[i].mp;
    assert!((mp - paid - skill.cost).abs() < 0.01);
    assert_eq!(s.sim.living.bots[i].hp, 120.);
    assert!(turn(&mut s, release));
    assert!(s.sim.living.bots[i].hp > 120.);
    assert_eq!(s.sim.living.bots[i].mp, paid);
    assert_eq!(s.sim.living.work.hot_self_heals_between, 1);
    assert_eq!(s.sim.living.work.hot_self_heals_in_fight, 0);
}

#[test]
fn visible_heals_use_this_opponents_pace_and_credit_only_landed_hp() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let (id, i, _) = hunter(&rt, &mut s);
    let mut out = Vec::new();
    let max = s.sim.living.bots[i].max_mp;
    set_vitals(&rt.world_data, &rt.store, &mut s, id, 130., max, &mut out);
    let monster = spawn_npc_in_world(&rt.world_data, &mut s, 1157, 120024, 120000, -3000);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .unwrap()
        .target_npc_id = Some(monster);
    assert!(choose(&mut s, i, 10000).is_none());
    assert!(choose(&mut s, i, 12000).is_none());
    assert!(s.sim.living.bot_visibility.pve[&id].care.pace.is_some());
    set_vitals(&rt.world_data, &rt.store, &mut s, id, 120., max, &mut out);
    assert!(
        choose(&mut s, i, 16000).is_some(),
        "{:?}, {:?}",
        s.sim.living.bots[i]
            .profile
            .as_ref()
            .unwrap()
            .tactics
            .restores,
        s.sim.living.bot_visibility.pve[&id].care.pace
    );
    assert!(tick(
        &rt.world_data,
        &rt.store,
        &mut s,
        i,
        16000,
        16000,
        &mut out
    ));
    assert_eq!(s.sim.living.work.hot_self_heals_in_fight, 1);
    let care = &s.sim.living.bot_visibility.pve[&id].care;
    assert_eq!(care.pace.as_ref().unwrap().1.healed, 0.);
    let release = care.cast.as_ref().unwrap().release;
    assert!(tick(
        &rt.world_data,
        &rt.store,
        &mut s,
        i,
        release,
        release,
        &mut out
    ));
    let restored = s.sim.living.bots[i].hp - 120.;
    assert!(restored > 0.);
    let pve = s.sim.living.bot_visibility.pve.get_mut(&id).unwrap();
    assert!((pve.care.pace.as_ref().unwrap().1.healed - restored).abs() < 0.01);
    pve.clear_target();
    assert!(pve.care.pace.is_none());
}
