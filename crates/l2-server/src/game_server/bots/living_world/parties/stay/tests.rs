#[test]
fn stay_priority_and_recruitment_match_original_party_stay() {
    use l2_bot_party_core::stay::{self, Bag, Bridge, Facts};
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-party-stay.json"
    )))
    .unwrap();
    assert_eq!(cases.len(), 384);
    for case in cases {
        let bridge = match case[1].as_str() {
            None => None,
            Some("weapon_bridge") => Some(Bridge::Weapon),
            Some("class_armor_bridge") => Some(Bridge::ClassArmor),
            Some(other) => panic!("unknown bridge {other}"),
        };
        let held = match case[6].as_str().unwrap() {
            "none" => None,
            "old" => Some("3"),
            _ => Some("5"),
        };
        let f = Facts {
            dead: case[0] == true,
            bridge,
            duty: case[2] == true,
            bag: if case[3] == true {
                Bag::Floor
            } else {
                Bag::Free
            },
            outleveled: case[4] == true,
            objective_complete: stay::need_ended(held, Some("5"), case[6] == "needed"),
        };
        let d = f.decide(|| case[5] == true);
        assert_eq!(case[7], d.answer(), "{case}");
        assert_eq!(case[8], d.reason(), "{case}");
        assert_eq!(case[9], f.joins(), "{case}");
    }
}
