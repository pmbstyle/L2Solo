use super::super::fixtures::{CORPSE, hunter};
use super::*;
use l2_cold_world_core::rewards::RolledItemSnapshot;

fn collect(r: &GameRuntime, state: &mut WorldState, id: i64, at: u64) -> bool {
    let actor = state
        .sim
        .living
        .bot_visibility
        .view_pve_snapshot(id)
        .unwrap();
    tick(
        &r.world_data,
        state,
        id,
        &actor,
        at,
        &mut BotPveBudget::unlimited(),
        &mut vec![],
    )
}

fn drop(r: &GameRuntime, state: &mut WorldState, party: &[i64], money: i64, items: u64) {
    let loot = KillLoot {
        adena: money,
        owner: 0,
        spoil: vec![],
        items: vec![RolledItemSnapshot {
            self_id: 1864,
            name: "Stem".into(),
            amount: items,
            kind: "Other.Material".into(),
            stackable: true,
            rank: "".into(),
            source_mob_level: 45.,
        }],
    };
    drop_at(
        &r.world_data,
        state,
        CORPSE,
        party,
        loot,
        &mut FastRng::from_seed(981),
        1000,
        &mut vec![],
    );
}

#[test]
fn approximate_npc_height_drops_loot_on_the_floor_and_releases_the_hunter() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let a = hunter(&r, &mut s, 0, 113);
    let [lo, hi] = (CORPSE.2 as i16).to_le_bytes();
    s.geodata
        .register_test_region(
            l2_geodata_core::region_x_of(CORPSE.0),
            l2_geodata_core::region_y_of(CORPSE.1),
            vec![0; l2_geodata_core::L2J_REGION_BLOCKS],
            vec![0, lo, hi],
        )
        .unwrap();
    let before = s.sim.living.bots[0].adena;
    drop_at(
        &r.world_data,
        &mut s,
        (CORPSE.0, CORPSE.1, CORPSE.2 + 325),
        &[a],
        KillLoot { adena: 101, owner: 0, items: vec![], spoil: vec![] },
        &mut FastRng::from_seed(981),
        1000,
        &mut vec![],
    );
    assert_eq!(s.ground_items.values().next().unwrap().z, CORPSE.2);
    for t in (1500..5000).step_by(100) {
        if !collect(&r, &mut s, a, t) {
            break;
        }
    }
    assert_eq!(s.sim.living.bots[0].adena, before + 101);
    assert_eq!(s.sim.living.work.ground_pickups, 1);
    assert!(!s.sim.living.bot_visibility.collections.contains_key(&a));
}

#[test]
fn unreachable_height_at_same_xy_does_not_rearm_movement() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let a = hunter(&r, &mut s, 0, 113);
    let actor = s.sim.living.bot_visibility.view_pve_snapshot(a).unwrap();
    let above = (CORPSE.0, CORPSE.1, CORPSE.2 + 325);
    let mut walk = Walk::default();
    for t in [1500, 2500, 3500] {
        let result = walk.approach(
            &mut s, a, &actor, above, Goal::Interaction(64.), t,
            &mut BotPveBudget::unlimited(), &mut vec![],
        );
        assert!(matches!(result, Outcome::Blocked(_)));
        assert!(s.sim.living.bot_visibility.pve[&a].last_move_target.is_none());
        assert_eq!(s.sim.living.bots[0].target_z, CORPSE.2);
    }
}

#[test]
fn closest_hunter_collects_at_the_corpse_then_splits_adena_and_pays_the_item_roll() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let a = hunter(&r, &mut s, 750, 112);
    let b = hunter(&r, &mut s, 300, 113);
    s.sim
        .parties
        .insert_test_party(a, 0, &[(a, "Far"), (b, "Near")]);
    let funds = |s: &WorldState| [s.sim.living.bots[0].adena, s.sim.living.bots[1].adena];
    let before = funds(&s);
    drop(&r, &mut s, &[a, b], 101, 4);
    assert!(s.sim.living.bot_visibility.collections.contains_key(&b));
    assert_eq!(s.ground_items.len(), 2);
    assert!(collect(&r, &mut s, b, 1500));
    let x = s.hot_world.get_entity(b as u32).unwrap().x;
    assert!(x < 120300. && x > 120100.);
    assert_eq!(funds(&s), before);
    assert_eq!(s.sim.living.bots[0].spare(1864), 0);
    for t in (1600..14000).step_by(100) {
        if !collect(&r, &mut s, b, t) {
            break;
        }
    }
    assert_eq!(s.ground_items.len(), 0);
    assert_eq!(funds(&s), [before[0] + 51, before[1] + 50]);
    assert_eq!(s.sim.living.bots[0].spare(1864), 4);
    assert_eq!(s.sim.living.bots[1].spare(1864), 0);
    assert_eq!(s.sim.living.work.ground_pickups, 2);
    assert!(!collect(&r, &mut s, b, 14500));
}

#[test]
fn race_with_player_and_full_inventory_leave_exactly_one_owner() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let a = hunter(&r, &mut s, 10, 112);
    let before = s.sim.living.bots[0].adena;
    drop(&r, &mut s, &[a], 114, 1);
    let money = s
        .ground_items
        .values()
        .find(|it| it.self_id == 57)
        .unwrap()
        .id;
    assert_eq!(s.ground_items.take(money).unwrap().amount, 114);
    s.sim.living.bots[0].profile.as_mut().unwrap().max_load = 1.;
    for t in (1500..4500).step_by(100) {
        if !collect(&r, &mut s, a, t) {
            break;
        }
    }
    let l = &s.sim.living;
    assert_eq!(l.bots[0].adena, before);
    assert_eq!(l.work.ground_missing, 1);
    assert_eq!(l.work.ground_declines, 1);
    assert_eq!(l.work.ground_pickups, 0);
    assert_eq!(l.bots[0].spare(1864), 0);
    assert_eq!(s.ground_items.len(), 1);
    assert_eq!(s.ground_items.values().next().unwrap().self_id, 1864);
}

#[test]
fn an_unreachable_pile_keeps_its_id_expiry_and_roll_through_one_attempt_per_member() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let a = hunter(&r, &mut s, 300, 113);
    let b = hunter(&r, &mut s, 400, 114);
    let c = hunter(&r, &mut s, 500, 115);
    s.sim
        .parties
        .insert_test_party(a, 0, &[(a, "First"), (b, "Second"), (c, "Third")]);
    drop(&r, &mut s, &[a, b, c], 0, 4);
    let mut job = s.sim.living.bot_visibility.collections.remove(&a).unwrap();
    let original = (job.queue[0].id, job.expires, job.queue[0].preferred);
    assert_eq!(substitute(&s, &mut job, a, CORPSE), Some(b));
    assert_eq!(substitute(&s, &mut job, b, CORPSE), Some(c));
    assert_eq!(
        (job.queue[0].id, job.expires, job.queue[0].preferred),
        original
    );
    assert!(s.ground_items.contains(original.0));
    assert_eq!(substitute(&s, &mut job, c, CORPSE), None);
    s.sim.living.bot_visibility.collections.insert(c, job);
    for t in (1600..14000).step_by(100) {
        if !collect(&r, &mut s, c, t) {
            break;
        }
    }
    assert!(!s.ground_items.contains(original.0));
    assert_eq!(s.sim.living.bots[0].spare(1864), 4);
    assert_eq!(s.sim.living.work.ground_pickups, 1);
}
