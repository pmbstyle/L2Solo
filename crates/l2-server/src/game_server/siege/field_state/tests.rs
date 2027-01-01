use super::*;
use crate::game_server::teleport::tests::setup_runtime;

fn seed(db: &mut WorldStore, w: SiegeWindow) {
    db.save_castle_siege_registrations(
        i64::from(w.castle),
        &[(81, "attacker".into()), (82, "attacker".into())],
    )
    .unwrap();
    assert!(db.begin_castle_defense(w, None, w.starts_at + 1).unwrap().0);
}
fn boot(rt: &GameRuntime, s: &mut WorldState, w: SiegeWindow, elapsed: i64) {
    s.sim.config.sieges.enabled = true;
    s.sim.config.sieges.bot_sieges = true;
    s.sim.epoch_origin_ms = w.starts_at + elapsed;
    s.sim.manual_now_ms = Some(100);
    let now = s.epoch_now_ms();
    ensure_castles_initialized(&mut s.sim, &rt.store, now);
    assert_eq!(
        tick_base_siege_start_and_missed(&mut s.sim, now),
        vec![w.castle]
    );
    tick_siege_structures(&rt.world_data, &rt.store, s, 100, &mut vec![]);
}
fn conflict() -> SiegeWindow {
    let starts_at = 1_800_000_000_000;
    SiegeWindow {
        castle: 1,
        owner: 0,
        starts_at,
        ends_at: starts_at + 7200000,
    }
}
fn flag(hp: f32) -> Flag {
    let p = l2_siege_core::campaign::campaign(1).unwrap().camp;
    Flag {
        position: Position {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
            loc_z: p.loc_z,
        },
        hp,
        max_hp: 316000.,
        hit_at: None,
        fallen_at: None,
    }
}
fn health(s: &mut WorldState, id: u32, hp: f32) {
    let e = s.hot_world.get_entity(id).unwrap();
    assert!(
        s.hot_world
            .set_vitals(id, hp, e.max_hp, e.mp, e.max_mp, e.cp, e.max_cp)
    );
}
fn door(s: &WorldState) -> &CastleDoorState {
    let r = &s.npc_world.siege_runtime;
    &r.doors[&r.door_by_catalog_id[&19210001]]
}

#[test]
fn process_restart_rebuilds_objects_never_revives_a_broken_crystal_or_buys_another_flag() {
    let (_a, rt) = setup_runtime();
    let w = conflict();
    let mut b = Battle::default();
    b.flags.insert(81, flag(123456.));
    b.flags.insert(82, flag(42000.));
    let mut db = rt.store.lock().unwrap();
    seed(&mut db, w);
    db.save_siege_field(w, &b).unwrap();
    drop(db);
    let mut s = rt.state.lock().unwrap();
    boot(&rt, &mut s, w, 5000);
    let r = &s.npc_world.siege_runtime;
    assert_eq!(r.hq_by_object_id.len(), 2);
    let flag = *r.hq_by_object_id.iter().find(|(_, v)| v.1 == 82).unwrap().0;
    let tower = r.guards[0].life_tower.unwrap();
    let other = r
        .towers
        .values()
        .find(|t| t.object_id != tower)
        .unwrap()
        .object_id;
    let g0 = r.guards[0].object_id.unwrap();
    let g1 = r.guards[1].object_id.unwrap();
    let g2 = r
        .guards
        .iter()
        .find(|g| g.life_tower != Some(tower))
        .unwrap()
        .object_id
        .unwrap();
    let door_id = door(&s).object_id;
    let d = s.npc_world.siege_runtime.doors.get_mut(&door_id).unwrap();
    d.hp = 0;
    d.open = true;
    health(&mut s, other, 177.);
    health(&mut s, g1, 123.);
    for id in [tower, g0, flag, g2] {
        on_siege_npc_killed(&mut s, id, 800);
    }
    let mut deadline = 0;
    for g in &mut s.npc_world.siege_runtime.guards {
        if g.dead {
            g.respawn_at_ms = 21_000;
            if g.life_tower != Some(tower) {
                deadline = g.slot;
            }
        }
    }
    s.sim.manual_now_ms = Some(4700);
    let db = rt.store.lock().unwrap();
    checkpoint(&mut s, &rt.store, false);
    assert!(
        db.active_siege_windows(w.starts_at + 10_000).unwrap()[0]
            .1
            .as_ref()
            .unwrap()
            .doors
            .is_empty()
    );
    drop(db);
    // A forced save bypasses the rate limit after writer contention.
    checkpoint(&mut s, &rt.store, true);
    let before = snapshot(&s, 1);
    assert_eq!(before.flags[&82].fallen_at, Some(w.starts_at + 5800));
    assert_eq!(before.wounded_guards.len(), 1);
    assert_eq!(before.dead_guards[&deadline], w.starts_at + 26000);
    drop(s);
    let (_b, other_rt) = setup_runtime();
    let mut next = other_rt.state.lock().unwrap();
    for _ in 0..20 {
        next.npc_world.allocate_id();
    }
    boot(&rt, &mut next, w, 22000);
    assert!(door(&next).is_destroyed() && door(&next).open);
    assert_eq!(snapshot(&next, 1), before);
    let r = &next.npc_world.siege_runtime;
    assert!(r.hqs[&(1, 81)].alive && !r.hqs[&(1, 82)].alive);
    assert_eq!(r.hq_by_object_id.len(), 1);
    assert!(r.guards[0].dead && r.guards[0].object_id.is_none());
    assert_ne!(r.guards[0].life_tower.unwrap(), tower);
    assert!(
        r.guards
            .iter()
            .any(|g| g.slot == deadline && g.dead && g.respawn_at_ms == 4000)
    );
    next.sim.manual_now_ms = Some(5000);
    tick_siege_structures(&rt.world_data, &rt.store, &mut next, 5000, &mut vec![]);
    let r = &next.npc_world.siege_runtime;
    assert!(r.guards[0].dead);
    assert!(
        r.guards
            .iter()
            .any(|g| g.slot == deadline && !g.dead && g.object_id.is_some())
    );
    assert_eq!(r.guard_by_object_id.len() + 1, r.guards.len());
}

#[test]
fn withdrawal_keeps_the_breach_capture_resets_it_and_old_snapshots_cannot_reopen_it() {
    let (_dir, rt) = setup_runtime();
    let mut db = rt.store.lock().unwrap();
    let w = conflict();
    seed(&mut db, w);
    let mut field = Battle::default();
    field.doors.insert(19210001, 0);
    field.flags.insert(81, flag(0.));
    field.flags.insert(82, flag(1100.));
    db.save_siege_field(w, &field).unwrap();
    db.conn_execute_for_test(r#"UPDATE castle_sieges SET state=json_set(state,'$.residence.keep', 47,'$.playerPlans',json('{"81":{"side":"attacker"},"82":{"side":"attacker"}}')) WHERE castleId=1"#);
    db.save_castle_ownership_with_reg_atomic(1, 0, &[], None, None, false, Some(81))
        .unwrap();
    let read = || -> serde_json::Value {
        let raw: String = rusqlite::Connection::open(db.db_path())
            .unwrap()
            .query_row(
                "SELECT state FROM castle_sieges WHERE castleId=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    };
    let saved = read();
    assert_eq!(saved["siegeWindow"]["captured"], false);
    assert!(saved["playerPlans"]["81"].is_null());
    assert_eq!(saved["playerPlans"]["82"]["side"], "attacker");
    assert!(saved["siegeWindow"]["field"]["flags"]["81"].is_null());
    assert_eq!(saved["siegeWindow"]["field"]["flags"]["82"]["hp"], 1100.);
    assert_eq!(saved["siegeWindow"]["field"]["doors"]["19210001"], 0);
    db.save_castle_ownership_with_reg_atomic(1, 82, &[], None, Some(w.ends_at), true, Some(82))
        .unwrap();
    assert!(db.save_siege_field(w, &field).is_err());
    let w2 = SiegeWindow { owner: 82, ..w };
    let (live, restored) = db
        .active_siege_windows(w.starts_at + 1000)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(live, w2);
    assert_eq!(restored, Some(Battle::default()));
    assert!(
        db.save_siege_field(
            SiegeWindow {
                starts_at: w.starts_at + 1,
                ..w2
            },
            &field
        )
        .is_err()
    );
    assert!(db.active_siege_windows(w.ends_at).unwrap().is_empty());
}

#[test]
fn goddard_partial_seal_and_guard_casualties_restore_even_if_hiring_waits_for_a_writer() {
    let (_dir, rt) = setup_runtime();
    let w = SiegeWindow {
        castle: 7,
        ..conflict()
    };
    let mut db = rt.store.lock().unwrap();
    seed(&mut db, w);
    let mut b = Battle::default();
    let slot = castle_guards_def(7)[0][0];
    b.dead_guards.insert(slot, 0);
    b.seals.insert(12831, 82);
    b.seals.insert(12832, 999);
    db.save_siege_field(w, &b).unwrap();
    drop(db);
    let mut s = rt.state.lock().unwrap();
    s.sim.config.sieges.enabled = true;
    s.sim.config.sieges.bot_sieges = true;
    s.sim.epoch_origin_ms = w.starts_at + 20000;
    s.sim.manual_now_ms = Some(1000);
    let now = s.epoch_now_ms();
    ensure_castles_initialized(&mut s.sim, &rt.store, now);
    tick_base_siege_start_and_missed(&mut s.sim, now);
    let db = rt.store.lock().unwrap();
    tick_siege_structures(&rt.world_data, &rt.store, &mut s, 1000, &mut vec![]);
    assert!(s.npc_world.siege_runtime.guards.is_empty());
    drop(db);
    s.sim.manual_now_ms = Some(5000);
    tick_siege_structures(&rt.world_data, &rt.store, &mut s, 5000, &mut vec![]);
    b.seals.remove(&12832);
    assert_eq!(snapshot(&s, 7), b);
    let guard = &s.npc_world.siege_runtime.guards[0];
    assert_eq!(guard.slot, slot);
    assert!(guard.dead && guard.object_id.is_none());
}
