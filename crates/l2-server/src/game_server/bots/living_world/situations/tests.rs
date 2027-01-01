use super::*;

fn js() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../tests/fixtures/bot-situations.json"
    ))
    .unwrap()
}

#[test]
fn all_situations_wake_the_same_decisions_at_work_rest_and_town_as_js() {
    let data = js();
    let names = data["names"].as_array().unwrap();
    assert_eq!(names.len(), Event::EVENTS.len());
    let phases = [
        Place::Open,
        Place::Work,
        Place::Rest,
        Place::Visit,
        Place::Stand,
        Place::Body,
    ];
    for id in 0..119 {
        assert_eq!(
            Context::crafts_line(id),
            data["crafts"].as_array().unwrap().contains(&json!(id))
        );
    }
    let mut n = 0;
    for row in data["contexts"].as_array().unwrap() {
        let c = Context {
            member: row["backgroundPartyId"] == 1,
            craft: Context::crafts_line(row["classId"].as_u64().unwrap() as u32),
            build: true,
            earning: true,
        };
        for (i, p) in phases.iter().copied().enumerate() {
            assert_eq!(data["phases"][i], p as u8);
            for &event in Event::EVENTS {
                assert_eq!(names[n % names.len()], event.name());
                let mut m = Mind {
                    woken: 0,
                    waiting: 0,
                    offer: 0,
                };
                m.raise(c, event, p, 135);
                let a = m;
                m.stop(c, Place::Rest);
                let rest = m;
                m.stop(c, Place::Visit);
                assert_eq!(
                    data["steps"][n],
                    json!([
                        a.woken,
                        a.waiting,
                        a.awake(c),
                        a.offer,
                        rest.woken,
                        rest.waiting,
                        m.woken,
                        m.waiting
                    ]),
                    "{event:?} {c:?} {p:?}"
                );
                n += 1;
            }
        }
    }
    assert_eq!(data["steps"].as_array().unwrap().len(), n);
}

#[test]
fn a_repeat_offer_stays_narrow_until_a_second_reason_arrives_or_the_party_disbands() {
    let c = Context {
        member: true,
        craft: true,
        build: true,
        earning: true,
    };
    let mut m = Mind {
        woken: 0,
        waiting: 0,
        offer: 0,
    };
    for step in js()["transitions"].as_array().unwrap() {
        let signal = *Event::EVENTS
            .iter()
            .find(|e| step["name"] == e.name())
            .unwrap();
        m.raise(
            c,
            signal,
            Place::Work,
            step["itemId"].as_u64().unwrap() as u32,
        );
        match signal {
            Event::PartyLeft => m.clear(STAY),
            Event::BuffsExpired | Event::ClanChanged => {
                m.decide(c, BUILD);
            }
            _ => {}
        }
        assert_eq!(step["state"]["woken"], m.woken);
        assert_eq!(step["state"]["waiting"], m.waiting);
        assert_eq!(step["offer"], m.offer);
    }
}

#[test]
fn every_supply_transition_and_actor_phase_matches_situations() {
    let data = js();
    for (i, expected) in data["lines"].as_array().unwrap().iter().enumerate() {
        let mut events = Vec::new();
        let prior = Facts {
            lines: (i / 9) as u8,
            ..Default::default()
        };
        let next = Facts {
            lines: (i % 9) as u8,
            ..Default::default()
        };
        prior.changes(next, false, |e| events.push(e.name()));
        assert_eq!(expected, &json!(events));
    }
    for r in data["places"].as_array().unwrap() {
        let activity = r[0].as_str().unwrap();
        assert_eq!(
            r[4],
            Place::of(r[1] == "cold", activity, r[2] == true, r[3].as_str()) as u8
        );
        assert_eq!(r[5], Place::body(activity) as u8);
    }
}

#[test]
fn correlated_round_facts_are_emitted_once_and_in_js_order() {
    fn sample(x: &Value) -> Facts {
        let n = |i: usize| x[i].as_u64().unwrap();
        Facts {
            dead: n(0) > 0,
            grade: n(1) as u8,
            outleveled: n(2) > 0,
            gear: n(3),
            clan: n(4) as i64,
            occupation: n(5),
            risk_deaths: n(6),
            kills: n(7),
            stall: n(8),
            outgrown: n(9) as u32,
            karma: n(10) > 0,
            recovery: n(11) as u8,
            lines: n(12) as u8,
            stores: n(13),
        }
    }
    let data = js();
    let rows = data["facts"].as_array().unwrap();
    assert_eq!(rows.len(), 192);
    for row in rows {
        let mut events = Vec::new();
        sample(&row[0]).changes(sample(&row[1]), row[2] == true, |e| events.push(e.name()));
        assert_eq!(json!(events), row[3], "{row}");
    }
}

#[test]
fn personal_cash_and_store_funds_cross_the_same_thresholds_as_js() {
    use l2_bot_economy_core::decision_sections::{money_crossings, unspent};
    let data = js();
    let rows = data["money"].as_array().unwrap();
    assert!(rows.len() >= 36);
    for row in rows {
        let wallet = row[0].as_f64().unwrap();
        let bag = row[1].as_f64();
        let parse = |input: &Value| {
            wallet::read(&serde_json::Map::from_iter([(
                "wishSections".to_owned(),
                input.clone(),
            )]))
        };
        let base = parse(&row[2]);
        assert_eq!(json!(money_crossings(wallet, Some(&base), bag)), row[3]);
        assert_eq!(unspent(Some(&base), wallet, bag), Some(parse(&row[4])));
    }
}

#[test]
fn party_willingness_and_rebuff_priorities_follow_the_js_kernel() {
    use l2_bot_ai_core::combat_policy::rebuff_decide;
    let data = js();
    let rosters = data["rosters"].as_array().unwrap();
    assert_eq!(rosters.len(), 160);
    for row in rosters {
        let levels: Vec<f64> = serde_json::from_value(row[0].clone()).unwrap();
        assert_eq!(
            json!(l2_bot_party_core::raid_policy::valid_reward_member_indexes(
                &levels
            )),
            row[1]
        );
    }
    let options = data["renewal"].as_array().unwrap();
    assert_eq!(options.len(), 24);
    for r in options {
        let v = r[3].as_f64();
        let answer = rebuff_decide(
            r[0] == true,
            r[1] == true,
            r[2] == true,
            r[3] != false,
            v.is_some(),
            v.unwrap_or_default(),
        );
        assert_eq!(r[4], answer.via);
        assert_eq!(r[5].as_f64(), answer.provider_id);
    }
}
