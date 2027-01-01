use super::*;
use l2_trade_core::buy_interest::{BuyInterestIndex, BuyInterestLine};
use serde_json::{Value, json};

#[test]
fn market_interest_current_prices_and_rolls_match_js() {
    let data: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-board.json"
    )))
    .unwrap();
    let mut board = BuyInterestIndex::new();
    for (i, o) in data["offers"].as_array().unwrap().iter().enumerate() {
        let owner = o[0].as_i64().unwrap();
        board.change(
            &BuyInterestLine {
                record_id: owner,
                line_id: i as i64 + 1,
                owner_id: owner,
                self_id: 1864,
                revision: Some(1),
                store_type: 3,
                town: "Giran".into(),
                enchant: 0,
                price: o[1].as_f64().unwrap(),
                count: o[2].as_i64().unwrap(),
                custody_policy: o[3].as_i64().unwrap() as i32,
            },
            1,
        );
    }
    let rows = data["cases"].as_array().unwrap();
    assert_eq!(rows.len(), 360);
    let mut failures = 0;
    for input in rows {
        let owner = input[0].as_i64().unwrap();
        let mode = input[1].as_i64().unwrap();
        let caution = input[2].as_f64().unwrap();
        let current = input[3].as_f64().unwrap();
        let key = Roll {
            owner,
            item: 1864,
            line: 7,
            deals: 5,
            fills: 1,
        };
        let belief = PriceBelief {
            self_id: 1864,
            mu: 107_f64.ln(),
            k: 2.75,
            bias: 0.,
        };
        let trader = price::trader_of(5000., 0.0004, 10., 0.7, 1. - caution, caution, 0.3);
        let m = Market {
            history: (mode & 1 != 0).then_some(History {
                units: 45.,
                delay: 0.7,
                arrivals: 5.,
            }),
            interest: if mode & 2 != 0 {
                board.snapshot(1864, "Giran", owner)
            } else {
                None
            },
            lot: 8.,
            units: 16.,
            rivals: vec![
                Rival {
                    landed: 86.,
                    units: 5.,
                },
                Rival {
                    landed: 110.,
                    units: 9.,
                },
            ],
            npc_landed: 188.,
            own_trip: 3.,
            buyback: 40.,
            keep: 55.,
            truncated: mode == 4,
        };
        let a = m.ask(&belief, trader, key, current);
        let bid = m.bid(
            &belief,
            trader,
            key,
            current,
            152.,
            130.,
            if mode & 2 != 0 { 97. } else { f64::INFINITY },
        );
        let got = json!([a.price as i64, a.npc, a.known, bid.unwrap_or(0.) as i64]);
        if got.as_array().unwrap() != &input.as_array().unwrap()[4..] {
            if failures < 6 {
                eprintln!("row {input} -> {got}");
            }
            failures += 1;
        }
    }
    assert_eq!(failures, 0);
}
