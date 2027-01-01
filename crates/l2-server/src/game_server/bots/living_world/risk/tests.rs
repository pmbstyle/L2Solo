use super::*;
use serde_json::{Value, json};
fn fixture() -> Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-risk.json"
    )))
    .unwrap()
}
fn check(value: &Value, expected: &Value, context: &str) {
    match (value, expected) {
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{context}");
            for (got, want) in x.iter().zip(y) {
                check(got, want, context);
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            assert_eq!(x.len(), y.len(), "{context} {x:?} != {y:?}");
            for (k, v) in y {
                check(
                    x.get(k).unwrap_or(&Value::Null),
                    v,
                    &format!("{context}.{k}"),
                );
            }
        }
        (Value::Number(x), Value::Number(y)) => {
            assert!(
                (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-10,
                "{context} {x} != {y}"
            );
        }
        _ => assert_eq!(value, expected, "{context}"),
    }
}
fn save(t: &Tracker, p: Option<&str>) -> Value {
    use serde::ser::{SerializeMap, Serializer};
    let mut m = serde_json::value::Serializer.serialize_map(None).unwrap();
    t.encode(&mut m, p).unwrap();
    m.end().unwrap()
}
#[test]
fn solo_history_and_checkpoint_follow_js_pressure_recovery_and_expiry() {
    let reference = fixture();
    let mut n = 0;
    for seq in reference["solo"].as_array().unwrap() {
        let mut old = seq["initial"].clone();
        let mut deaths = old["deaths"].as_u64().unwrap_or(0);
        let mut h = Tracker::restore(old.as_object_mut().unwrap(), 0, deaths, 0);
        let mut exp = 1000;
        for row in seq["answers"].as_array().unwrap() {
            let s = &row["sample"];
            let mut want = row["stats"].clone();
            let at = s["timestamp"].as_i64().unwrap();
            h.step += row["skip"].as_u64().unwrap();
            h.record(
                rule::HuntSampleIn {
                    spot_id: s["spotId"].as_str().map(str::to_string),
                    item_hunt: s["itemHunt"].as_bool().unwrap(),
                    timestamp: at as f64,
                    fights: s["fights"].as_f64().unwrap(),
                    wins: s["wins"].as_f64().unwrap(),
                    deaths: s["deaths"].as_f64().unwrap(),
                    exp: s["exp"].as_f64().unwrap(),
                    exp_before_death_or_state_exp: exp as f64,
                },
                deaths,
                exp,
                0.,
                !row["hot"].as_bool().unwrap(),
            );
            exp = s["exp"].as_i64().unwrap();
            deaths += s["deaths"].as_u64().unwrap();
            assert_eq!(deaths, want["deaths"].as_u64().unwrap());
            let map = want.as_object_mut().unwrap();
            map.remove("deaths");
            if map["huntingRecovery"].is_null() {
                map.remove("huntingRecovery");
            }
            let mut wire = save(&h, None);
            check(&wire, &want, &format!("round {n}"));
            let mut held: Vec<_> = wire
                .get("spotBackoffs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|b| b["spotId"].as_str())
                .filter(|id| h.avoids(id))
                .collect();
            held.sort();
            assert_eq!(json!(held), row["excluded"]);
            h = Tracker::restore(wire.as_object_mut().unwrap(), 0, deaths, at + 480_000);
            check(&save(&h, None), &want, "restart");
            n += 1;
        }
    }
    assert_eq!(n, 29);
}

#[test]
fn group_counts_one_round_and_changes_roster_without_inheriting_old_pressure() {
    let mut party = Party::default();
    let mut n = 0;
    for x in fixture()["group"].as_array().unwrap() {
        let group = SimParty {
            id: "native_party_8".into(),
            members: serde_json::from_value(x["roster"].clone()).unwrap(),
        };
        party.record(
            &group,
            x["spotId"].as_str().unwrap(),
            x["fights"].as_u64().unwrap(),
            x["wins"].as_u64().unwrap(),
            x["deaths"].as_u64().unwrap(),
            x["timestamp"].as_i64().unwrap(),
        );
        let mut q = Tracker {
            team: Some(Box::new(party)),
            ..Default::default()
        };
        assert!(save(&q, Some("other"))["partySpotRisk"].is_null());
        let mut wire = save(&q, Some(&group.id));
        check(&wire["partySpotRisk"], &x["memory"], "party");
        q = Tracker::restore(wire.as_object_mut().unwrap(), 0, 0, 100);
        party = *q.team.unwrap();
        n += 1;
    }
    assert_eq!(n, 7);
}

#[test]
fn migrate_timers_once_and_forget_only_the_temporary_marks() {
    let mut data = json!({"stepCount":180,"spotBackoffs":[null,{"spotId":"expired","until":900},
        {"spotId":"keep","until":61001},{"spotId":"a","untilStep":181}],"custom":89});
    let mut t = Tracker::restore(data.as_object_mut().unwrap(), 0, 0, 1000);
    assert_eq!(data, json!({"custom":89}));
    assert!(t.avoids("keep") && t.avoids("a") && !t.avoids("expired"));
    t.step += 1;
    assert!(t.avoids("keep") && !t.avoids("a"));
    let m = t.solo.as_mut().unwrap();
    m.mark("west", "spot_dangerous");
    m.mark("north", "contest_lost");
    t.forget("party_left");
    assert!(t.avoids("keep") && !t.avoids("west") && t.avoids("north"));
    t.forget("arrived_town");
    assert!(t.avoids("keep") && !t.avoids("north"));
    t.step += 1;
    assert!(!t.avoids("keep"));
}
