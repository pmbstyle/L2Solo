use super::super::tests::{cash, setup, total};
use super::*;
use crate::game_server::bots::inference::tests::Mock;
use rusqlite::{Connection, params};
use std::{thread, time::Duration};

fn connect(db: &Mutex<WorldStore>) -> Connection {
    Connection::open(db.lock().unwrap().db_path()).unwrap()
}
fn seed(db: &Mutex<WorldStore>, id: i64, state: Value) {
    connect(db)
        .execute(
            "INSERT INTO clan_simulation_clans(clanId,stateJson,createdAt,updatedAt)
        VALUES(?1,?2,1,1) ON CONFLICT(clanId) DO UPDATE SET stateJson=excluded.stateJson",
            params![id, state.to_string()],
        )
        .unwrap();
}
fn read(db: &Mutex<WorldStore>) -> Value {
    let raw: String = connect(db)
        .query_row(
            "SELECT stateJson FROM clan_simulation_clans LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}
fn answer(l: &mut LivingWorld, g: &mut Gateway<Work>) {
    let started = Instant::now();
    loop {
        if let Some((Work::Strategy(q), data, charge)) = g.poll() {
            receive(l, q, data, charge);
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(2));
    }
}
fn drive(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    db: &Mutex<WorldStore>,
    g: Option<&mut Gateway<Work>>,
    now: i64,
) {
    advance(w, db, l, g, &Management::default(), 78, now);
}

#[test]
fn disabled_provider_preserves_ordinary_finance_and_never_promotes_a_saved_reserve() {
    let (_d, db, w, mut l) = setup(0, 5);
    let id = l.clans[0].id;
    seed(&db, id, json!({"mode":"autonomous","other":42}));
    drive(&mut l, &w, &db, None, 1000);
    assert!(read(&db)["strategy"].is_null());
    assert!(l.strategies.allows(id, "level"));
    seed(
        &db,
        id,
        json!({"mode":"autonomous","other":42,"strategy":{"version":1,"objective":"treasury","target":{"adena":1_000_000},"status":"active"}}),
    );
    l.strategies.restore(&db.lock().unwrap());
    l.bots[0].sp = 50_000;
    l.review_finances(&w, &db, 2000);
    for i in 1..3 {
        l.run_finance_step(&w, &db, 2000 + i)
    }
    assert_eq!(cash(&db), 650_000);
    assert_eq!(l.clans[0].level, 0);
    assert_eq!(l.bots[0].sp, 50_000);
    assert!(!l.strategies.allows(id, "level"));
    assert!(!l.strategies.allows(id, "hall"));
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_goal_events"), 0);
}

#[test]
fn offline_completion_keeps_counters_replans_gear_and_reopens_without_duplicate_events() {
    let (_d, db, w, mut l) = setup(3, 3);
    let id = l.clans[0].id;
    seed(
        &db,
        id,
        json!({"mode":"autonomous","other":42,"goal":{"type":"level","status":"waiting"},
        "strategy":{"version":1,"objective":"treasury","target":{"adena":0},"source":"llm","status":"active","selectedAt":1,"progressAt":1,
        "inference":{"requests":3,"completionTokens":10,"promptTokens":100},"achievements":{"upgrades":2,"recent":[]}}}),
    );
    l.bots[0].extra_stats.insert(
        "equipmentPlan".into(),
        json!({"status":"active","target":{"selfId":1234,"slot":7},
        "strategy":"craft","expectedKills":500,"market":{"price":6000}}),
    );
    l.strategies.restore(&db.lock().unwrap());
    drive(&mut l, &w, &db, None, 3000);
    let first = read(&db);
    assert_eq!(first["other"], 42);
    assert!(first["goal"].is_null());
    let s = &first["strategy"];
    assert_eq!(s["objective"], "equip_roster", "{s}");
    assert_eq!(s["target"]["upgrades"][0]["route"], "craft");
    assert_eq!(s["achievements"]["upgrades"], 2);
    assert_eq!(s["history"][0]["status"], "completed");
    assert_eq!(s["inference"]["requests"], 3);
    assert_eq!(s["source"], "deterministic");
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_goal_events"), 2);
    l.strategies = Default::default();
    let reopened = WorldStore::open(db.lock().unwrap().db_path()).unwrap().0;
    l.strategies.restore(&reopened);
    drop(reopened);
    drive(&mut l, &w, &db, None, 5000);
    assert_eq!(first, read(&db));
    assert!(l.strategies.allows(id, "equipment"));
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_goal_events"), 2);
}

#[test]
fn one_schema_constrained_choice_is_applied_after_releasing_sqlite_and_never_reissued_while_held() {
    let (_d, db, w, mut l) = setup(1, 4);
    let id = l.clans[0].id;
    let m = Mock::new(1);
    let mut g = Gateway::new(Some(&m.cfg)).unwrap();
    drive(&mut l, &w, &db, Some(&mut g), 1000);
    let question = m.sent();
    let schema = &question["response_format"]["json_schema"];
    assert_eq!(schema["name"], "clan_strategy");
    assert_eq!(schema["schema"]["additionalProperties"], false);
    assert!(
        values(&schema["schema"]["properties"]["choice"]["enum"])
            .iter()
            .any(|v| v == "treasury")
    );
    let input: Value =
        serde_json::from_str(question["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(input["members"], 4);
    assert_eq!(input["wallet"], 0);
    assert!(input["roster"].is_null());
    l.strategies.wake(id);
    drive(&mut l, &w, &db, Some(&mut g), 3000);
    assert_eq!(g.active().count(), 1);
    m.output
        .send(json!({"choice":"treasury","reason":"readiness"}))
        .unwrap();
    answer(&mut l, &mut g);
    m.server.join().unwrap();
    {
        let _busy = db.lock().unwrap();
        drive(&mut l, &w, &db, Some(&mut g), 4000);
        assert_eq!(l.strategies.ready.len(), 1);
    }
    drive(&mut l, &w, &db, Some(&mut g), 5000);
    let state = read(&db);
    let s = &state["strategy"];
    assert_eq!(s["objective"], "treasury", "{s}");
    assert_eq!(s["source"], "llm");
    assert_eq!(s["inference"]["requests"], 1);
    assert_eq!(s["inference"]["promptTokens"], 52);
    assert_eq!(s["selectedAt"], 5000);
    drive(
        &mut l,
        &w,
        &db,
        Some(&mut g),
        5000 + Management::default().review_ms,
    );
    assert_eq!(read(&db), state);
    assert_eq!(g.active().count(), 0);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_goal_events"), 1);
}

#[test]
fn a_pending_request_cannot_displace_a_player_order_or_persist_an_injected_command() {
    for player in [true, false] {
        let (_d, db, w, mut l) = setup(1, 3);
        let id = l.clans[0].id;
        let m = Mock::new(1);
        let mut g = Gateway::new(Some(&m.cfg)).unwrap();
        drive(&mut l, &w, &db, Some(&mut g), 1000);
        m.sent();
        let manual = json!({"goal":{"controlledBy":"player","status":"executing","amount":123}});
        if player {
            seed(&db, id, manual.clone());
        }
        m.output
            .send(json!({"choice":"treasury","reason":"progression","action":"withdraw"}))
            .unwrap();
        answer(&mut l, &mut g);
        m.server.join().unwrap();
        drive(&mut l, &w, &db, Some(&mut g), 2000);
        let saved = read(&db);
        if player {
            assert_eq!(manual, saved);
            assert!(!l.strategies.saved.contains_key(&id));
        } else {
            let s = &saved["strategy"];
            assert_eq!(s["source"], "deterministic");
            assert_eq!(s["failure"], "schema_error");
            assert!(s["retryAt"].as_i64().unwrap() > 2000);
            assert!(s["action"].is_null());
        }
    }
}

#[test]
fn stale_membership_and_concurrent_goal_changes_are_rejected_in_the_write_transaction() {
    let (_d, db, _, l) = setup(1, 3);
    let c = &l.clans[0];
    let conn = connect(&db);
    let mut st = db.lock().unwrap();
    let snapshot = st.strategy_input(c.account(), &c.members).unwrap().unwrap();
    let s = json!({"version":1,"objective":"treasury","status":"active","target":{"adena":10}});
    conn.execute("UPDATE characters SET clanId=0 WHERE id=?", [c.members[2]])
        .unwrap();
    assert!(
        st.save_bot_strategy(c.account(), &c.members, &snapshot, &s, None, 2000)
            .is_err()
    );
    conn.execute(
        "UPDATE characters SET clanId=? WHERE id=?",
        [c.id, c.members[2]],
    )
    .unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO clan_simulation_clans(clanId,createdAt,updatedAt,stateJson)
        VALUES(?1,1000,1000,?2)",
        params![c.id, json!({"goal":{"controlledBy":"player"}}).to_string()],
    )
    .unwrap();
    assert!(
        st.save_bot_strategy(c.account(), &c.members, &snapshot, &s, None, 3000)
            .is_err()
    );
    assert!(
        st.strategy_input(c.account(), &c.members)
            .unwrap()
            .is_none()
    );
    drop(st);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_goal_events"), 0);
}

#[test]
fn new_facts_discard_an_old_choice_and_a_live_raid_is_not_interrupted() {
    for committed in [false, true] {
        let (_d, db, w, mut l) = setup(1, 3);
        let id = l.clans[0].id;
        let m = Mock::new(1);
        let mut g = Gateway::new(Some(&m.cfg)).unwrap();
        drive(&mut l, &w, &db, Some(&mut g), 1100);
        m.sent();
        if committed {
            l.bots[1].activity = "raid".into();
        } else {
            l.bots[1].level += 5;
        }
        m.output
            .send(json!({"choice":"treasury","reason":"progression"}))
            .unwrap();
        answer(&mut l, &mut g);
        m.server.join().unwrap();
        drive(&mut l, &w, &db, Some(&mut g), 2200);
        if committed {
            assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_goal_events"), 0);
            assert!(l.strategies.current(id).is_none());
        } else {
            let state = read(&db);
            let s = &state["strategy"];
            assert_eq!(s["source"], "deterministic");
            assert_eq!(s["failure"], "strategy_inputs_changed");
            assert_eq!(s["inference"]["requests"], 1);
            assert_eq!(s["inference"]["completionTokens"], 10);
            drive(&mut l, &w, &db, Some(&mut g), 2300);
            assert_eq!(g.active().count(), 0);
        }
    }
}

#[test]
fn roster_capabilities_require_real_spells_and_persist_a_completed_upgrade_once() {
    let (_d, db, w, mut l) = setup(2, 3);
    let c = &l.clans[0];
    let id = c.id;
    let m = l.bots[0].id;
    l.bots[1].role = "healer".into();
    l.bots[1].profile = None;
    l.bots[2].role = "buffer".into();
    l.bots[2].profile = None;
    seed(
        &db,
        id,
        json!({"mode":"autonomous","strategy":{"version":1,"objective":"equip_roster","status":"active",
        "target":{"upgrades":[{"memberId":m,"itemId":777,"slot":7}]}}}),
    );
    let store = db.lock().unwrap();
    let ledger = store
        .strategy_input(c.account(), &c.members)
        .unwrap()
        .unwrap();
    let mut view = projection::project(&l, &w, &store, c, &ledger, 78, 1000, false).unwrap();
    assert_eq!(view.snap.state.capable.healer, 0);
    assert_eq!(view.snap.state.capable.buffer, 0);
    let mut s = ledger.previous().unwrap().clone();
    progress::refresh(&mut s, &view, &ledger, 1100);
    assert_eq!(s["status"], "active");
    view.input.summary_input.members[0]
        .equipped
        .push((777., 14.));
    progress::refresh(&mut s, &view, &ledger, 1200);
    progress::refresh(&mut s, &view, &ledger, 1300);
    assert_eq!(s["status"], "completed");
    assert_eq!(s["percent"], 100);
    assert_eq!(s["progressAt"], 1200);
    assert_eq!(s["achievements"]["upgrades"], 1);
}
