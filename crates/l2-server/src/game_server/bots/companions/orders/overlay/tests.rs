use super::*;
use serde_json::Value;

#[test]
fn matches_js_lifetime_priorities_adjustment_and_buff_exclusions() {
    let rows: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-overlay.json"
    )))
    .unwrap();
    let orders = Orders::default();
    for row in rows["ttl"].as_array().unwrap() {
        let p = orders.policy_for(2, 1, 2500, row[0].as_f64());
        assert_eq!(p.until - 2500, row[1].as_i64().unwrap());
    }
    let mut p = Overlay::default();
    for (id, weight) in rows["weights"].as_object().unwrap() {
        p.weight(
            id.parse().unwrap(),
            weight.as_f64().unwrap().clamp(-50., 50.),
        );
    }
    assert_eq!(p.priorities.len(), rows["clean"].as_object().unwrap().len());
    for (id, n) in &p.priorities {
        assert_eq!(Some(*n), rows["clean"][id.to_string()].as_f64());
    }
    for r in rows["adjustments"].as_array().unwrap() {
        let stance = r[0].as_str().unwrap();
        p.stance = js::OVERLAY_STANCES
            .iter()
            .position(|s| *s == stance)
            .unwrap() as i32;
        assert_eq!(p.stance_name(), stance);
        let adj = p.adjustment(
            r[1].as_str().unwrap(),
            r[2].as_u64().unwrap() as u32,
            r[4].as_f64().unwrap(),
            r[3].as_f64().unwrap(),
            r[5].as_f64().unwrap(),
            100.,
        );
        assert_eq!(adj, r[6], "{r}");
    }
    for name in rows["buffs"].as_array().unwrap() {
        p.exclude(name.as_str().unwrap(), true);
    }
    let mut actual = p.excluded.clone();
    let mut expected = serde_json::from_value::<Vec<String>>(rows["excluded"].clone()).unwrap();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
    assert!(p.exclude("Shield", false));
    assert!(!p.excluded.iter().any(|s| s == "shield"));
    assert!(p.excluded.contains(&"dance_of_fire".to_owned()));
}
#[test]
fn chat_pull_expires_without_overwriting_newer_panel_settings_or_crossing_party_boundaries() {
    let mut o = Orders::default();
    let roster = [3, 4];
    o.set_rules(
        1,
        &roster,
        super::super::Rules {
            pull: Pull::Leader,
            ..Default::default()
        },
    );
    let p = o.policy_for(3, 1, 1000, Some(6000.));
    o.set_policy(3, 1, &roster, p, Some(Pull::Member(3)));
    assert_eq!(o.rules(4).pull, Pull::Member(3));
    assert_eq!(o.base_rules(4).pull, Pull::Leader);
    assert_eq!(o.rules(5).pull, Pull::Auto);
    o.set_behavior(1, &roster, super::super::Stance::Protect, false);
    o.expire_policies(6999);
    assert_eq!(o.rules(4).pull, Pull::Member(3));
    o.expire_policies(7000);
    assert_eq!(o.rules(4).pull, Pull::Leader);
    assert!(!o.rules(4).loot);
    assert_eq!(o.rules(4).stance, super::super::Stance::Protect);
    assert!(o.overlay(3).is_none());
    let p = o.policy_for(3, 1, 9000, Some(5000.));
    o.set_policy(3, 1, &roster, p, Some(Pull::Off));
    o.set_rules(1, &roster, super::super::Rules::default());
    o.expire_policies(14000);
    assert_eq!(o.rules(4).pull, Pull::Auto);
    let mut p = o.policy_for(3, 1, 15000, None);
    assert!(p.weight(9, -18.));
    o.set_policy(3, 1, &roster, p, Some(Pull::Member(3)));
    o.forget(3);
    assert_eq!(o.rules(4).pull, Pull::Auto);
    assert!(o.overlay(3).is_none());
}
