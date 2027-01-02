use l2_bot_economy_core::kit_rule::*;
use serde_json::Value;

fn integer(data: &Value, name: &str) -> i64 {
    data[name].as_i64().expect("integer fixture field")
}
fn number(data: &Value, name: &str) -> f64 {
    data[name].as_f64().expect("numeric fixture field")
}

#[test]
fn from_js_kit_rule_and_consumable_target() {
    let reference: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-kit.json"
    )))
    .unwrap();
    let rows = reference["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 36);
    for (n, t) in rows.iter().enumerate() {
        let b = &t["bag"];
        let raw = &t["raw"];
        let i = number(t, "i");
        let items = &t["stock"];
        let counter = |k: &str, slot: usize, estimate: f64| Counter {
            held: integer(b, k),
            list: items[slot][9].as_f64().unwrap(),
            estimate,
        };
        let bag = Bag {
            shots: counter("shots", 0, 12.),
            potions: counter("potions", 1, 91.),
            scrolls: counter("scrolls", 2, 750.),
            hour: number(b, "hour"),
            wallet: number(t, "wallet"),
            closed: b["closed"].as_bool().unwrap(),
        };
        let usage = Usage {
            shots: number(&t["use"], "shotsPerHour"),
            potions: number(&t["use"], "potionsPerHour"),
        };
        let rates = if t["packet"].is_null() {
            None
        } else {
            let r = Rates {
                shots: integer(raw, "shotId") as u32,
                potion: integer(raw, "potionId") as u32,
                shot_benefit: number(raw, "shotBenefit"),
                verdict: match integer(t, "verdict") {
                    0 => Verdict::Bare,
                    1 => Verdict::Owned,
                    2 => Verdict::Refill,
                    _ => panic!(),
                },
                rest_use: number(raw, "potionRestUse"),
                potion_benefit: number(raw, "potionBenefit"),
                bag_hours: number(raw, "bagHours"),
                gap_hours: number(raw, "gapHorizonHours"),
                scroll_hours: raw["scrollHours"].as_f64(),
            };
            let packet: [f64; 9] = serde_json::from_value(t["packet"].clone()).unwrap();
            assert_eq!(r.packet(), packet, "packet {n}");
            Some(Rates::decode(&packet).unwrap())
        };
        let k = read(rates, usage, bag);
        assert_eq!(k.reserve, number(t, "reserve"), "reserve {n}");
        for (slot, s) in [k.shots, k.potions, k.scrolls].into_iter().enumerate() {
            let want: [f64; 12] = serde_json::from_value(items[slot].clone()).unwrap();
            assert_eq!(
                [
                    s.current as f64,
                    s.line as f64,
                    s.refill as f64,
                    s.target as f64,
                    s.survival_target as f64,
                    s.optional() as f64,
                    s.below_line() as f64,
                    s.rate,
                    s.benefit,
                    s.list,
                    s.kit_cost(None),
                    s.kit_cost(Some(13.25))
                ],
                want,
                "case {n} slot {slot}"
            );
        }
        let out = Outing {
            free_slots: i as i64,
            stacks_per_hour: 2.5,
            free_load: number(t, "load"),
            drop_load_per_hour: 155. * i,
        };
        let duration = out.hours([(usage.shots, 2.), (usage.potions, 4.)]);
        assert!((duration - number(t, "outing")).abs() < 1e-10, "outing {n}");
    }
}
