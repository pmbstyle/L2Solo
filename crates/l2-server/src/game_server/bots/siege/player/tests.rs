use super::*;
use crate::game_server::teleport::tests::setup_runtime;
use targets::Board;
mod field;

#[test]
fn player_objectives_match_all_seven_js_castles_on_both_sides() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    s.sim.config.sieges.enabled = true;
    castle::ensure_castles_initialized(&mut s.sim, &rt.store, now);
    let js: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-siege.json"
    )))
    .unwrap();
    let cases = js["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 14);
    let mut cache = posts::Roster::default();
    for case in cases {
        let cid = case["id"].as_u64().unwrap() as u32;
        let defending = case["defending"].as_bool().unwrap();
        let c = s.sim.sieges.iter_mut().find(|c| c.id == cid).unwrap();
        c.active = true;
        castle::ensure_castle_doors(&mut s, cid);
        for d in s
            .npc_world
            .siege_runtime
            .doors
            .values_mut()
            .filter(|d| d.castle_id == cid)
        {
            d.open = true;
        }
        let b = Board::read(&mut s, cid, 50, defending, &mut cache);
        let expected = case["targets"].as_array().unwrap();
        assert_eq!(
            b.targets.len(),
            expected.len(),
            "castle {cid} defending={defending}"
        );
        for (t, e) in b.targets.iter().zip(expected) {
            let row = &t.row;
            let obj = t.objective();
            let actual = serde_json::json!([
                row.key,
                row.label,
                row.at,
                t.point,
                row.flags >> wire::PASSAGE_SHIFT,
                row.flags & wire::PASSAGE_OPEN != 0,
                obj.hold_only,
                obj.wall,
                obj.golem
            ]);
            assert_eq!(&actual, e, "castle {cid} defending={defending}");
            assert!(!obj.clear && !obj.done);
        }
    }
}

#[test]
fn doors_open_one_leaf_and_clear_orders_track_the_original_guard_post() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    s.sim.config.sieges.enabled = true;
    castle::ensure_castles_initialized(&mut s.sim, &rt.store, now);
    s.sim.sieges.iter_mut().find(|c| c.id == 1).unwrap().active = true;
    castle::ensure_castle_doors(&mut s, 1);
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(1));
    let mut cache = posts::Roster::default();
    let gate = "door-19210001";
    let sibling = "door-19210002";
    let b = Board::read(&mut s, 1, 11, false, &mut cache);
    assert!(b.get("yard-0").is_none());
    let point = b.get(gate).unwrap().point;
    let r = &mut s.npc_world.siege_runtime;
    let guard = &mut r.guards[0];
    let id = guard.object_id.unwrap();
    (guard.x, guard.y, guard.z) = (point.0.into(), point.1.into(), point.2.into());
    let d = r.doors.get_mut(&r.door_by_catalog_id[&19210001]).unwrap();
    d.hp = 0;
    d.open = true;
    s.hot_world.set_position(id, -17300., 108000., -2300.);
    let b = Board::read(&mut s, 1, 11, false, &mut cache);
    assert!(b.get(gate).unwrap().objective().done);
    assert!(!b.get(sibling).unwrap().objective().done);
    assert_eq!(b.get(sibling).unwrap().hold, b.get(gate).unwrap().hold);
    assert!(b.get("yard-0").is_some() && b.get("yard-3").is_none());
    let obj = b.get("guards-19210001").unwrap();
    assert_eq!(obj.guards[0].id, id);
    assert!(obj.objective().hold_only && obj.objective().clear && !obj.objective().golem);
    let defense = Board::read(&mut s, 1, 11, true, &mut cache);
    assert!(defense.get(gate).unwrap().row.label.starts_with("Breach"));
    assert_eq!(
        defense.get(sibling).unwrap().point,
        defense.get(gate).unwrap().point
    );
    assert!(defense.get("yard-0").is_none());
    castle::on_siege_npc_killed(&mut s, id, now as u64);
    let b = Board::read(&mut s, 1, 11, false, &mut cache);
    assert!(b.get("guards-19210001").is_none());
    assert!(!b.get(gate).unwrap().objective().clear);
}

#[test]
fn rerouting_between_castles_is_one_transaction_with_a_checked_leader_and_window() {
    use crate::game_server::clan::tests::spawn_clan_player;
    use crate::persistence::bot_clans::castle::SiegeWindow;
    use orders::{Kind, Order, Scope};
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let id = spawn_clan_player(&rt, &mut s, 1, "marshal", "Marshal", 60);
    let mut db = rt.store.lock().unwrap();
    let clan = db.create_clan("Ravens", id).unwrap().id;
    assert!(!db.siege_reader().siege_commander(clan, id).unwrap());
    db.set_clan_level(clan, 4).unwrap();
    assert!(db.siege_reader().siege_commander(clan, id).unwrap());
    let [a, b] = [1, 2].map(|castle| SiegeWindow {
        castle,
        owner: 0,
        starts_at: now - 1,
        ends_at: now + 60000,
    });
    for w in [a, b] {
        db.begin_castle_defense(w, None, now).unwrap();
    }
    let load = |db: &WorldStore, w| {
        db.siege_reader()
            .siege_orders(w, clan, id, false, now)
            .unwrap()
    };
    let mut x = load(&db, a);
    let mut y = load(&db, b);
    let post = Order {
        id: 1,
        kind: Kind::Hold,
        target: "tower-1".into(),
        groups: vec![Scope::MAIN],
        engineer: None,
        backup: None,
    };
    x.plan.active.push(post.clone());
    x.plan.sequence = 1;
    db.save_siege_orders(clan, id, std::slice::from_ref(&x), now)
        .unwrap();
    assert!(
        db.save_siege_orders(clan, id, std::slice::from_ref(&x), now)
            .is_err(),
        "stale view"
    );
    x.accept();
    x.plan.release(Scope::MAIN);
    y.plan.sequence = 1;
    y.plan.active.push(post);
    let changes = [x, y];
    db.conn_execute_for_test("CREATE TRIGGER fail_order BEFORE UPDATE ON castle_sieges WHEN NEW.castleId=2 BEGIN SELECT RAISE(ABORT,'fail second'); END;");
    assert!(db.save_siege_orders(clan, id, &changes, now).is_err());
    assert_eq!(load(&db, a).plan.active.len(), 1);
    assert!(load(&db, b).plan.active.is_empty());
    db.conn_execute_for_test("DROP TRIGGER fail_order");
    db.set_clan_level(clan, 3).unwrap();
    assert!(db.save_siege_orders(clan, id, &changes, now).is_err());
    db.set_clan_level(clan, 4).unwrap();
    db.save_siege_orders(clan, id, &changes, now).unwrap();
    assert!(load(&db, a).plan.active.is_empty());
    assert_eq!(load(&db, b).plan.active.len(), 1);
    assert!(
        db.siege_reader()
            .siege_orders(b, clan, id, true, now)
            .unwrap()
            .plan
            .active
            .is_empty()
    );
    assert!(
        db.siege_reader()
            .siege_orders(b, clan, id, false, b.ends_at)
            .is_err()
    );
    let later = SiegeWindow {
        starts_at: b.ends_at + 1,
        ends_at: b.ends_at + 60000,
        ..b
    };
    db.begin_castle_defense(later, None, later.starts_at)
        .unwrap();
    assert!(
        db.siege_reader()
            .siege_orders(later, clan, id, false, later.starts_at)
            .unwrap()
            .plan
            .active
            .is_empty()
    );
}
