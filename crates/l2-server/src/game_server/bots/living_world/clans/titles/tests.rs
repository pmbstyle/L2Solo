use super::super::tests::{setup, total};
use super::*;
use crate::game_server::bots::inference::tests::Mock;
use rusqlite::Connection;
use std::{thread, time::Duration};

fn titled(db: &Mutex<WorldStore>) -> i64 {
    total(db, "SELECT COUNT(*) FROM characters WHERE length(title)>0")
}
fn answer(l: &mut LivingWorld, g: &mut Gateway<Work>) {
    let now = Instant::now();
    loop {
        if let Some((Work::Titles(q), v, charge)) = g.poll() {
            receive(l, q, v, charge);
            return;
        }
        assert!(now.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn normalized_unique_ascii_and_exact_shape() {
    assert_eq!(
        titles::title("  Banner\t  Guard  ").as_deref(),
        Some("Banner Guard")
    );
    for s in [
        "X",
        "🧩",
        "Дозор",
        "<tag>",
        "_White",
        "Bee/Blue",
        &"A".repeat(33),
    ] {
        assert!(titles::title(s).is_none())
    }
    assert!(titles::title(&"A".repeat(32)).is_some());
    let a = json!({"characterId":1,"title":"Bright Blade"});
    for b in [
        json!({"characterId":2,"title":"bright   blade"}),
        json!({"characterId":1,"title":"New Name"}),
        json!({"characterId":2,"title":"Other","action":"dismiss"}),
        json!({"characterId":2,"title":""}),
    ] {
        assert!(parse(&json!({"assignments":[a,b]})).is_none());
    }
    assert!(parse(&json!({"assignments":[a],"action":"dismiss"})).is_none());
}

#[test]
fn exact_js_batches_survive_a_real_database_reopen_and_an_existing_member_keeps_its_name() {
    let (_d, db, w, mut l) = setup(3, 30);
    let c = &l.clans[0];
    let leader = c.leader_id;
    let last = *c.members.last().unwrap();
    db.lock()
        .unwrap()
        .set_character_title(last, "Oathkeeper")
        .unwrap();
    l.clans[0].members.reverse();
    for (i, size) in [8, 8, 8, 5].into_iter().enumerate() {
        // Reopening each time also supplies a new admission window.
        let now = 1000 + (i as i64) * 61_000;
        let m = Mock::new(1);
        let mut g = Gateway::new(Some(&m.cfg)).unwrap();
        assert!(advance(&w, &db, &mut l, &mut g, false, now).is_empty());
        let request = m.sent();
        let schema = &request["response_format"]["json_schema"];
        assert_eq!(schema["name"], "clan_titles");
        assert_eq!(
            schema["schema"]["properties"]["assignments"]["minItems"],
            size
        );
        let ctx: Value =
            serde_json::from_str(request["messages"][1]["content"].as_str().unwrap()).unwrap();
        let ids = ctx["assignOnlyMemberIds"].as_array().unwrap();
        assert_eq!(ids.len(), size);
        assert_eq!(ctx["members"][0]["characterId"], leader);
        if i == 0 {
            assert_eq!(ids[0], leader)
        } else {
            assert_eq!(ctx["recentHistory"][0]["event"], "llm_titles_assigned")
        }
        let rows = ids
            .iter()
            .map(|id| json!({"characterId":id,"title":format!("Guard {id}")}))
            .collect::<Vec<_>>();
        m.output.send(json!({"assignments":rows})).unwrap();
        answer(&mut l, &mut g);
        m.server.join().unwrap();
        {
            let _busy = db.lock().unwrap();
            assert!(advance(&w, &db, &mut l, &mut g, false, now + 100).is_empty());
        }
        let changed = advance(&w, &db, &mut l, &mut g, false, now + 200);
        assert_eq!(changed.len(), size);
        assert_eq!(titled(&db), (1 + (i + 1) * 8).min(30) as i64);
        let path = db.lock().unwrap().db_path().to_owned();
        let mut store = WorldStore::open(&path).unwrap().0;
        store.set_world_data(std::sync::Arc::clone(&w));
        *db.lock().unwrap() = store;
        l.titles = Default::default();
    }
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(DISTINCT title) FROM characters WHERE title<>''"
        ),
        30
    );
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(*) FROM clan_goal_events WHERE eventType='llm_titles_assigned'"
        ),
        4
    );
    let store = db.lock().unwrap();
    assert_eq!(store.character_by_id(last).unwrap().title, "Oathkeeper");
    assert!(snapshot(&w, &l, &l.clans[0], &store).is_none());
}

#[test]
fn preserve_officer_edits_and_reject_cross_clan_or_stale_assignments_atomically() {
    let (_d, db, w, l) = setup(3, 4);
    let c = &l.clans[0];
    let mut st = db.lock().unwrap();
    let ids = &snapshot(&w, &l, c, &st).unwrap().ids;
    assert!(!st.give_bot_title(c.id, ids[1], ids[0], "No Right").unwrap());
    assert!(
        !st.give_bot_title(c.id, ids[0], ids[1], &"Z".repeat(33))
            .unwrap()
    );
    assert!(st.give_bot_title(c.id, ids[0], ids[1], "High Sun").unwrap());
    let apply = |st: &mut WorldStore, second: i64, title: &str| {
        st.apply_bot_titles(
            c.account(),
            &c.members,
            &[
                (ids[0], "Silver Road".to_owned()),
                (second, title.to_owned()),
            ],
            3000,
        )
    };
    assert!(apply(&mut st, ids[2], "HIGH  Sun").is_err());
    assert!(apply(&mut st, i64::MAX, "Bright").is_err());
    assert!(st.character_by_id(ids[0]).unwrap().title.is_empty());
    let updates = apply(&mut st, ids[1], "Keep Mine").unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(st.character_by_id(ids[1]).unwrap().title, "High Sun");
    let x = Connection::open(st.db_path()).unwrap();
    x.execute(
        "UPDATE clan_simulation_clans SET mode='player_managed' WHERE clanId=?",
        [c.id],
    )
    .unwrap();
    assert!(snapshot(&w, &l, c, &st).is_none());
    assert!(
        st.apply_bot_titles(c.account(), &c.members, &[(ids[2], "Never".into())], 4000)
            .is_err()
    );
    assert!(st.character_by_id(ids[2]).unwrap().title.is_empty());
}

#[test]
fn a_well_formed_but_incomplete_assignment_does_not_mutate_any_member() {
    let (_d, db, w, mut l) = setup(3, 3);
    let m = Mock::new(1);
    let mut g = Gateway::new(Some(&m.cfg)).unwrap();
    advance(&w, &db, &mut l, &mut g, false, 1000);
    m.sent();
    m.output
        .send(json!({"assignments":[{"characterId":l.clans[0].leader_id,"title":"Sky Keeper"}]}))
        .unwrap();
    answer(&mut l, &mut g);
    m.server.join().unwrap();
    assert!(advance(&w, &db, &mut l, &mut g, false, 2000).is_empty());
    assert_eq!(titled(&db), 0);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_goal_events"), 0);
    assert_eq!(l.titles.next[&l.clans[0].id], 32000);
}
