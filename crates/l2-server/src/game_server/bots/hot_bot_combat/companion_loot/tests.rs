use super::super::fixtures::{CORPSE, hunter};
use super::*;
use crate::game_server::bots::companions::orders::Rules;
fn pile(s: &mut WorldState, who: i64, item: u32, n: i64) -> u32 {
    let id = ground_items::spawn_ground_item_and_notify(
        s,
        Some(1),
        2500.,
        item,
        if item == 57 { "Adena" } else { "Stem" }.into(),
        n,
        0,
        true,
        0.,
        CORPSE.0,
        CORPSE.1,
        CORPSE.2,
        &mut vec![],
    );
    register(s, who, id);
    id
}
fn party(r: &GameRuntime, s: &mut WorldState, dist: i32) -> (i64, i64, u64) {
    let leader = clan::tests::spawn_clan_player(r, s, 1, "crew", "CrewLead", 45);
    let id = hunter(r, s, 300, 109);
    s.sim.living.bots[0].activity = "party_companion".into();
    let _ = s.hot_world.set_position(
        leader as u32,
        CORPSE.0 as f32,
        CORPSE.1 as f32,
        CORPSE.2 as f32,
    );
    let pid =
        s.sim
            .parties
            .insert_test_party(leader, dist, &[(leader, "CrewLead"), (id, "Collector")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    s.sim.living.initialized = true;
    s.sim.living.save_on_close(&r.world_data, &r.store, 1_000);
    (leader, id, pid)
}
fn step(r: &GameRuntime, s: &mut WorldState, id: i64, now: u64) -> bool {
    prepare(s, now);
    let actor = s.sim.living.bot_visibility.view_pve_snapshot(id).unwrap();
    tick(
        &r.world_data,
        &r.store,
        s,
        id,
        &actor,
        now,
        &mut BotPveBudget::unlimited(),
        &mut vec![],
    )
}
fn total(r: &GameRuntime, id: i64, item: u32) -> i64 {
    r.store
        .lock()
        .unwrap()
        .load_items(id)
        .unwrap()
        .iter()
        .filter(|row| row.self_id == item)
        .map(|r| r.amount)
        .sum()
}
#[test]
fn leader_and_companion_share_cash_turn_loot_and_skip_already_claimed_ground() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (leader, id, pid) = party(&r, &mut s, 3);
    let money = total(&r, leader, 57);
    let before = s.sim.living.bots[0].adena;
    let cash = pile(&mut s, leader, 57, 101);
    let item = pile(&mut s, leader, 1864, 4);
    let second = pile(&mut s, leader, 1864, 3);
    assert!(step(&r, &mut s, id, 1_000));
    assert!(s.ground_items.contains(cash));
    assert!(s.hot_world.get_entity(id as u32).unwrap().x < 120_300.);
    assert_eq!(total(&r, leader, 57), money);
    for t in (1100..15000).step_by(100) {
        step(&r, &mut s, id, t);
    }
    for n in [cash, item, second] {
        assert!(!s.ground_items.contains(n));
    }
    assert_eq!(total(&r, leader, 57), money + 51);
    assert_eq!(s.sim.living.bots[0].adena, before + 50);
    assert_eq!(
        r.store
            .lock()
            .unwrap()
            .load_bot_life_states()
            .into_iter()
            .find(|b| b.character_id == id)
            .unwrap()
            .adena,
        before + 50
    );
    assert_eq!(s.sim.parties.party_loot_cursor(pid), 2);
    assert_eq!(total(&r, leader, 1864), 4);
    assert_eq!(total(&r, id, 1864), 3);
    assert_eq!(s.sim.living.bots[0].spare(1864), 3);
    let vanished = pile(&mut s, leader, 1864, 5);
    s.ground_items.take(vanished);
    assert!(!step(&r, &mut s, id, 15_300));
    assert_eq!(total(&r, leader, 1864), 4);
}
#[test]
fn disabled_pickup_leash_manual_claim_and_oust_cleanup() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (leader, id, pid) = party(&r, &mut s, 0);
    let ground = pile(&mut s, leader, 1864, 5);
    let rules = Rules {
        loot: false,
        ..Default::default()
    };
    s.sim
        .living
        .bot_visibility
        .orders
        .set_rules(leader, &[id], rules);
    assert!(!step(&r, &mut s, id, 1_000));
    assert!(s.ground_items.contains(ground));
    s.sim
        .living
        .bot_visibility
        .orders
        .set_rules(leader, &[id], Default::default());
    let _ = s
        .hot_world
        .set_position(leader as u32, 123000., 120000., -3000.);
    assert!(!step(&r, &mut s, id, 1_600));
    let _ = s
        .hot_world
        .set_position(leader as u32, 120000., 120000., -3000.);
    assert!(step(&r, &mut s, id, 2200));
    assert!(player_pickup(
        &r.world_data,
        &r.store,
        &mut s,
        leader,
        ground,
        &mut vec![]
    ));
    assert!(!s.ground_items.contains(ground));
    assert!(!step(&r, &mut s, id, 2800));
    assert_eq!(total(&r, leader, 1864), 5);
    assert_eq!(total(&r, id, 1864), 0);
    let g2 = pile(&mut s, leader, 1864, 7);
    party::remove_member_from_party(
        &mut s,
        pid,
        id,
        party::PartyRemovalReason::Left,
        &mut vec![],
    );
    assert!(!step(&r, &mut s, id, 3500));
    assert!(s.ground_items.contains(g2));
    assert!(s.sim.living.bot_visibility.party_loot.0.is_empty());
}

#[test]
fn failed_companion_wallet_rolls_back_player_award_and_retries_once() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (leader, _id, pid) = party(&r, &mut s, 3);
    let path = r.store.lock().unwrap().db_path().to_owned();
    let db = rusqlite::Connection::open(path).unwrap();
    let before = total(&r, leader, 57);
    let bot_before = s.sim.living.bots[0].adena;
    let g = pile(&mut s, leader, 57, 5);
    db.execute_batch("CREATE TRIGGER reject_cash BEFORE UPDATE OF adena ON bot_life_state BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    assert!(player_pickup(
        &r.world_data,
        &r.store,
        &mut s,
        leader,
        g,
        &mut vec![]
    ));
    assert!(s.ground_items.contains(g));
    assert_eq!(total(&r, leader, 57), before);
    assert_eq!(s.sim.living.bots[0].adena, bot_before);
    assert_eq!(s.sim.parties.party_loot_cursor(pid), 0);
    db.execute_batch("DROP TRIGGER reject_cash").unwrap();
    assert!(player_pickup(
        &r.world_data,
        &r.store,
        &mut s,
        leader,
        g,
        &mut vec![]
    ));
    assert!(!s.ground_items.contains(g));
    assert_eq!(total(&r, leader, 57), before + 3);
    assert_eq!(s.sim.living.bots[0].adena, bot_before + 2);
    assert!(!player_pickup(
        &r.world_data,
        &r.store,
        &mut s,
        leader,
        g,
        &mut vec![]
    ));
    assert_eq!(total(&r, leader, 57), before + 3);
}

#[test]
fn collector_keeps_the_walk_between_combat_and_loot_leashes() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut lock = r.state.lock().unwrap();
    let s = &mut *lock;
    let (leader, id, _) = party(&r, s, 0);
    let ground = pile(s, leader, 1864, 2);
    let bx = s.sim.living.bots[0].loc_x;
    let lx = if bx > CORPSE.0 {
        CORPSE.0 - 1050
    } else {
        CORPSE.0 + 1050
    };
    let _ = s
        .hot_world
        .set_position(leader as u32, lx as f32, CORPSE.1 as f32, CORPSE.2 as f32);
    prepare(s, 1000);
    assert!(s.sim.living.bot_visibility.party_loot.walking(id));
    let outcome = crate::game_server::bots::tick_party_companion_follow(
        &mut s.sim.living,
        &mut s.geodata,
        id,
        1000,
        100,
        lx as f32,
        CORPSE.1 as f32,
        CORPSE.2 as f32,
        20.,
    )
    .unwrap();
    assert!(outcome.moved_to.is_none());
    assert_eq!(s.sim.living.bots[0].loc_x, bx);
    s.ground_items.take(ground);
    prepare(s, 1100);
    assert!(!s.sim.living.bot_visibility.party_loot.walking(id));
}

#[test]
fn skip_the_blocked_picker_for_this_item_but_not_the_next_one() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let leader = clan::tests::spawn_clan_player(&r, &mut s, 1, "crew", "CrewLead", 45);
    let first = hunter(&r, &mut s, 300, 109);
    let other = hunter(&r, &mut s, 450, 110);
    for b in &mut s.sim.living.bots {
        b.activity = "party_companion".into();
    }
    let _ = s.hot_world.set_position(
        leader as u32,
        CORPSE.0 as f32,
        CORPSE.1 as f32,
        CORPSE.2 as f32,
    );
    let pid = s.sim.parties.insert_test_party(
        leader,
        3,
        &[(leader, "CrewLead"), (first, "Collector"), (other, "Other")],
    );
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    let a = pile(&mut s, leader, 57, 33);
    let b = pile(&mut s, leader, 57, 24);
    let now = s.epoch_now_ms() as u64 + 1000;
    prepare(&mut s, now);
    let run = s
        .sim
        .living
        .bot_visibility
        .party_loot
        .0
        .get_mut(&pid)
        .unwrap();
    assert_eq!(run.picker, Some(first));
    assert_eq!(run.pending[0].0, a);
    run.blocked.push((first, now + 5000));
    run.reset();
    prepare(&mut s, now + 500);
    let run = s
        .sim
        .living
        .bot_visibility
        .party_loot
        .0
        .get_mut(&pid)
        .unwrap();
    assert_eq!(run.picker, Some(other));
    run.advance(now + 600);
    assert_eq!(run.pending[0].0, b);
    prepare(&mut s, now + 1000);
    let run = &s.sim.living.bot_visibility.party_loot.0[&pid];
    assert_eq!(run.picker, Some(first));
    assert_eq!(s.sim.living.work.ground_reassignments, 1);
}
