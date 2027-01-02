use super::*;
use crate::observer::{bot_row::Leader, tests::new_empty_shared};

fn bot(id: i64, level: i32) -> BotRow {
    BotRow {
        id,
        level,
        name: format!("Hunter{id}"),
        phase: "cold".into(),
        activity: "hunting".into(),
        role: "dps".into(),
        class_name: "Fighter".into(),
        ..Default::default()
    }
}

fn frame(rev: u64, rows: Vec<BotRow>) -> ObserverLive {
    ObserverLive {
        epoch: "map".into(),
        revision: rev,
        updated_at_ms: rev * 1000,
        bots_enabled: false,
        bot_rows: Arc::new(rows),
        ..Default::default()
    }
}

fn check(shared: &ObserverShared, live: &ObserverLive, case: &Value) {
    let data = shared.changes_json(live, live.updated_at_ms, case["since"].as_u64().unwrap());
    assert_eq!(data["revision"], live.revision);
    assert_eq!(data["reset"], case["reset"], "rev {} {case}", live.revision);
    let actors = if data["reset"] == true {
        &data["actors"]
    } else {
        &data["upserts"]
    };
    let mut rows: Vec<_> = actors
        .as_array()
        .unwrap()
        .iter()
        .map(|a| json!([a["kind"], a["id"], a["level"]]))
        .collect();
    let mut removed: Vec<_> = data["removals"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| json!([a["kind"], a["id"]]))
        .collect();
    rows.sort_by_key(|v| v.to_string());
    removed.sort_by_key(|v| v.to_string());
    assert_eq!(json!(rows), case["rows"], "{case}");
    assert_eq!(json!(removed), case["removed"], "{case}");
}

#[test]
fn world_observer_projection_coalesces_actors_and_expires_history_like_js() {
    let cases: Value =
        serde_json::from_str(include_str!("../../../tests/fixtures/bot-observer.json")).unwrap();
    let shared = new_empty_shared();
    let frames = cases["frames"].as_array().unwrap();
    for f in frames {
        let rev = f["revision"].as_u64().unwrap();
        let actors = f["actors"].as_array().unwrap();
        let mut live = frame(
            rev,
            actors
                .iter()
                .filter(|v| v["kind"] == "bot")
                .map(|v| {
                    bot(
                        v["id"].as_i64().unwrap(),
                        v["level"].as_i64().unwrap() as i32,
                    )
                })
                .collect(),
        );
        live.players = actors
            .iter()
            .filter(|v| v["kind"] == "player")
            .cloned()
            .collect();
        for case in f["queries"].as_array().unwrap() {
            check(&shared, &live, case);
        }
    }
    let base = frames.last().unwrap()["revision"].as_u64().unwrap();
    for i in 0..MAX_HISTORY {
        let rev = base + i as u64 + 1;
        let live = frame(rev, vec![bot(7, 22 + (i % 40) as i32)]);
        assert_eq!(shared.changes_json(&live, 0, rev - 1)["reset"], false);
        if i + 1 == MAX_HISTORY {
            for case in cases["boundary"].as_array().unwrap() {
                check(&shared, &live, case);
            }
        }
    }
}

fn roster(rev: u64, reverse: bool, level: i32) -> ObserverLive {
    let mut head = bot(10, level);
    let mut member = bot(20, 9);
    for b in [&mut head, &mut member] {
        b.party_id = Some("native_party_6".into());
        b.leader = Some(Leader::Bot(usize::from(reverse)));
    }
    let mut rows = vec![head, member];
    if reverse {
        rows.reverse();
    }
    frame(rev, rows)
}

#[test]
fn a_map_poll_compares_projection_fields_even_after_a_slot_change() {
    let s = new_empty_shared();
    let first = roster(1, false, 10);
    let bootstrap = s.bootstrap_json(&first, 1000);
    let field = |name: &str| {
        views::PROJECTION_FIELDS
            .iter()
            .position(|&key| key == name)
            .unwrap()
    };
    assert_eq!(bootstrap["bots"][1][field("party")]["leader"]["level"], 10);
    assert_eq!(bootstrap["bots"][0][field("updatedAt")], 1000);
    let mut swapped = roster(18, true, 10);
    Arc::get_mut(&mut swapped.bot_rows).unwrap()[0].hp = 250.;
    let unchanged = s.changes_json(&swapped, 18000, 1);
    assert_eq!(unchanged["upserts"], json!([]));
    assert_eq!(unchanged["removals"], json!([]));
    assert_eq!(
        s.bootstrap_json(&swapped, 18000)["bots"][0][field("updatedAt")],
        1000
    );
    let level = roster(27, true, 11);
    let linked = s.changes_json(&level, 27000, 18);
    assert_eq!(linked["upserts"].as_array().unwrap().len(), 2);
    assert_eq!(linked["upserts"][0]["party"]["leader"]["level"], 11);
    assert_eq!(linked["upserts"][0]["updatedAt"], 27000);
    assert!(linked["upserts"][0].get("nearby").is_none());
    // A late request cannot overwrite the current history.
    assert_eq!(s.changes_json(&first, 28000, 18)["reset"], true);
    let mut death = roster(31, false, 11);
    let m = &mut Arc::get_mut(&mut death.bot_rows).unwrap()[1];
    m.dead = true;
    m.karma = 300;
    let changed = s.changes_json(&death, 31000, 27);
    assert_eq!(changed["upserts"].as_array().unwrap().len(), 1);
    assert_eq!(changed["upserts"][0]["isPk"], true);
    assert_eq!(changed["upserts"][0]["blockers"], json!(["dead"]));
    assert_eq!(changed["upserts"][0]["id"], 20);
    assert_eq!(
        s.changes_json(&death, 31000, 12)["reset"],
        true,
        "unobserved base"
    );
    let mut restarted = frame(40, vec![bot(3, 4)]);
    restarted.epoch = "next".into();
    assert_eq!(s.changes_json(&restarted, 40000, 31)["reset"], true);
    assert_eq!(s.changes_json(&death, 40001, 27)["reset"], true);
    assert_eq!(s.changes_json(&restarted, 40002, 40)["reset"], false);
}

#[test]
fn readers_never_pin_the_population_history_and_login_advances_the_player_only_world() {
    let s = new_empty_shared();
    s.set_live(frame(0, vec![]));
    let first = s.http_snapshot();
    let rev = s.bootstrap_json(&first, 100)["revision"].as_u64().unwrap();
    assert!(rev > 0);
    s.update_players(vec![
        json!({"id":42,"name":"Priest","online":true,"level":14}),
    ]);
    let second = s.http_snapshot();
    let delta = s.changes_json(&second, 200, rev);
    assert_eq!(delta["reset"], false);
    assert_eq!(delta["upserts"][0]["kind"], "player");
    assert_eq!(delta["upserts"][0]["mode"], "player");
    s.set_live(frame(0, vec![bot(42, 5)]));
    let third = s.http_snapshot();
    let changed = s.changes_json(&third, 300, second.revision);
    assert_eq!(changed["upserts"][0]["kind"], "bot");
    assert_eq!(changed["removals"], json!([{"kind":"player","id":42}]));
    let held = Arc::downgrade(&third.bot_rows);
    drop(third);
    s.set_live(frame(0, vec![bot(42, 6)]));
    let fourth = s.http_snapshot();
    let _ = s.bootstrap_json(&fourth, 400);
    assert!(held.upgrade().is_none());
    #[cfg(feature = "bots")]
    assert_eq!(s.take_bot_buffer()[0].level, 5);
}

#[test]
fn reloading_a_world_advances_the_stamp_and_a_late_snapshot_cannot_roll_it_back() {
    let s = new_empty_shared();
    s.set_live(frame(470, vec![bot(1, 9)]));
    let old = s.http_snapshot();
    let _ = s.bootstrap_json(&old, 10);
    let mut fresh = frame(0, vec![]);
    fresh.epoch = "native-base".into();
    s.set_live(fresh);
    let new = s.http_snapshot();
    assert!(new.revision > old.revision);
    assert_eq!(s.epoch_of(&new), s.epoch);
    assert_eq!(s.changes_json(&new, 20, old.revision)["reset"], true);
    let _ = s.bootstrap_json(&old, 21);
    assert_eq!(s.changes_json(&new, 22, new.revision)["reset"], false);
}
