use super::*;
use crate::game_server::teleport::tests::{setup_runtime, spawn_npc_in_world};

fn link(s: &mut WorldState, leader: u32, guard: u32) {
    s.npc_world.minion_leader_by_npc.insert(guard, leader);
    s.npc_world
        .minions_by_leader
        .entry(leader)
        .or_default()
        .push(guard);
}

fn health(s: &mut WorldState, id: u32, hp: f32) {
    assert!(
        s.hot_world
            .set_vitals(id, hp, 100_000., 2_000., 2_000., 0., 0.)
    );
}

#[test]
fn nurse_reserves_once_lands_after_cast_and_cancels_on_death() {
    let (_dir, r) = setup_runtime();
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let queen = spawn_npc_in_world(w, &mut s, QUEEN, -21610, 181594, -5734);
    let guard = spawn_npc_in_world(w, &mut s, NURSE, -21600, 181594, -5734);
    let larva = spawn_npc_in_world(w, &mut s, LARVA, -21595, 181594, -5734);
    link(&mut s, queen, guard);
    link(&mut s, queen, larva);
    health(&mut s, queen, 20000.);
    health(&mut s, guard, 10000.);
    health(&mut s, larva, 25000.);
    let mut out = vec![];
    nurse(w, &mut s, queen, queen, 1000, &mut out);
    let mp = alive(&s, guard).unwrap().mp;
    nurse(w, &mut s, queen, queen, 1100, &mut out);
    assert_eq!(s.npc_world.grand.pending.len(), 1);
    assert_eq!(alive(&s, guard).unwrap().mp, mp);
    casts::release(w, &r.store, &mut s, 3999, &mut out);
    assert_eq!(alive(&s, queen).unwrap().hp, 20000.);
    casts::release(w, &r.store, &mut s, 4000, &mut out);
    assert_eq!(alive(&s, queen).unwrap().hp, 30845.);
    assert!(!s.npc_world.grand.casting(guard));
    nurse(w, &mut s, queen, larva, 5_000, &mut out);
    assert!(s.npc_world.grand.casting(guard));
    s.npc_world.npcs.get_mut(&guard).unwrap().dead = true;
    casts::release(w, &r.store, &mut s, 8_000, &mut out);
    assert_eq!(alive(&s, larva).unwrap().hp, 25000.);
    assert!(s.npc_world.grand.pending.is_empty());
}

#[test]
fn orfen_changes_origin_clears_hate_and_only_leaves_above_ninety_five_percent() {
    let (_dir, r) = setup_runtime();
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let boss = spawn_npc_in_world(w, &mut s, ORFEN, 55024, 17368, -5412);
    let guard = spawn_npc_in_world(w, &mut s, RIBA, 55028, 17368, -5412);
    s.npc_world.raid_objects.insert(boss);
    link(&mut s, boss, guard);
    health(&mut s, boss, 49000.);
    s.npc_world.record_npc_hate(boss, 1, 10.);
    let mut out = vec![];
    hit(&mut s, ORFEN, boss, 1, 49000., 100000.);
    tick(w, &r.store, &mut s, 1000, &mut out);
    let lair = w.grand_bosses.orfen_lair.unwrap();
    let at = alive(&s, boss).unwrap();
    assert_eq!(
        (at.x as i32, at.y as i32, at.z as i32),
        (lair.loc_x, lair.loc_y, lair.loc_z)
    );
    assert_eq!(at.hp, 49000.);
    assert!(!s.npc_world.npc_hate.contains_key(&boss));
    assert_eq!(s.npc_world.npcs[&boss].home_x, lair.loc_x);
    health(&mut s, boss, 95000.);
    tick(w, &r.store, &mut s, 11000, &mut out);
    assert_eq!(s.npc_world.grand.lair, Some(boss));
    assert_eq!(alive(&s, guard).unwrap().x, at.x);
    health(&mut s, boss, 95001.);
    tick(w, &r.store, &mut s, 21000, &mut out);
    assert_eq!(s.npc_world.grand.lair, None);
    let b = alive(&s, boss).unwrap();
    assert!(
        w.grand_bosses.by_id[&ORFEN]
            .sites
            .iter()
            .any(|v| (v.loc_x, v.loc_y) == (b.x as i32, b.y as i32))
    );
    assert_eq!(alive(&s, guard).unwrap().x, b.x);
}

#[test]
fn core_has_two_exits_only_for_a_registered_death() {
    let (_dir, r) = setup_runtime();
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let core = spawn_npc_in_world(w, &mut s, CORE, 17726, 108915, -6490);
    let mut out = vec![];
    hit(&mut s, CORE, core, 1, 0., 100000.);
    assert!(s.npc_world.grand.requests.is_empty());
    s.npc_world.raid_objects.insert(core);
    hit(&mut s, CORE, core, 1, 0., 100000.);
    s.npc_world.npcs.get_mut(&core).unwrap().dead = true;
    tick(w, &r.store, &mut s, 1_000, &mut out);
    tick(w, &r.store, &mut s, 2_000, &mut out);
    let mut exits = s
        .npc_world
        .quest_spawns
        .keys()
        .filter_map(|&id| native(&s, id, 12053))
        .map(|p| (p.x as i32, p.y as i32, p.z as i32))
        .collect::<Vec<_>>();
    exits.sort();
    assert_eq!(exits, vec![(16502, 110165, -6394), (18948, 110166, -6397)]);
}

#[cfg(feature = "bots")]
#[test]
fn orfen_pulls_a_tracked_hunter_before_starting_paralysis() {
    let (_dir, r) = setup_runtime();
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let boss = spawn_npc_in_world(w, &mut s, ORFEN, -90000, 248250, -3568);
    let target = 7930111u32;
    crate::game_server::bots::bot_visibility::seed_bot_with_tracked_cp_for_test(
        w, &mut s, target, 50, 1000., 1000., 0., 100.,
    );
    let mut out = vec![];
    s.aoi_grid.upsert(target, -90450., 248250.);
    movement::pull(w, &r.store, &mut s, boss, target, 1000, &mut out);
    let p = alive(&s, target).unwrap();
    assert_eq!((p.x, p.y, p.z), (-90000., 248250., -3568.));
    assert!(
        s.aoi_grid
            .query_radius(-90000., 248250., 10.)
            .contains(&target)
    );
    assert!(
        !s.aoi_grid
            .query_radius(-90450., 248250., 10.)
            .contains(&target)
    );
    assert!(s.npc_world.grand.casting(boss));
    assert_eq!(p.hp, 1000.);
}

#[cfg(feature = "bots")]
#[test]
fn epic_main_contributor_needs_a_present_actor_inside_the_3d_reward_radius() {
    use crate::game_server::bots::bot_visibility::seed_bot_with_tracked_cp_for_test as hunter;
    let (_dir, r) = setup_runtime();
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let boss = spawn_npc_in_world(w, &mut s, QUEEN, -90450, 248250, -3568);
    hunter(w, &mut s, 701, 46, 1000., 1000., 0., 100.);
    hunter(w, &mut s, 702, 72, 1000., 1000., 0., 100.);
    s.npc_world.record_npc_damage_contrib(boss, 701, 41., 100.);
    s.npc_world.record_npc_damage_contrib(boss, 702, 60., 1000.);
    s.npc_world.record_npc_damage_contrib(boss, 703, 47., 2000.);
    let _ = s.hot_world.set_position(702, -90450., 248250., -1968.);
    let (main, mut levels) = drop_context(&s, boss, 40, 38.);
    levels.sort_by(f64::total_cmp);
    assert_eq!((main, levels), (72., vec![46., 47.]));
    let _ = s.hot_world.set_position(702, -90450., 248250., -1967.);
    assert_eq!(drop_context(&s, boss, 40, 38.).0, 46.);
    let _ = s.hot_world.set_position(701, -92460., 248250., -3568.);
    assert_eq!(drop_context(&s, boss, 40, 38.).0, 38.);
}
