use super::*;
use crate::game_server::bots::living_world::economy::trips::tests::{data, new_hunter};
fn oracle() -> Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-sale.json"
    )))
    .unwrap()
}

fn board(b: &BotState, lines: &Value) -> demand::Board {
    let mut board = demand::Board::default();
    let mut buyer = b.clone();
    for row in lines.as_array().unwrap() {
        buyer.id = match row[0].as_i64().unwrap() {
            47 => b.id,
            other => other,
        };
        board.publish(
            data(),
            &buyer,
            row[1].as_u64().unwrap() as u32,
            row[3].as_i64().unwrap(),
            row[2].as_i64().unwrap(),
            Some((1, 1, 1)),
        );
    }
    board
}

#[test]
fn unchanged_bid_partial_fill_self_and_npc_price_do_not_reopen_a_sale() {
    let (_guard, store, mut l, _) = new_hunter();
    let shops = &mut l.suppliers;
    let b = &mut l.bots[0];
    let f = oracle();
    b.profile.as_mut().unwrap().kit.items.clear();
    for row in store
        .lock()
        .unwrap()
        .add_item(
            b.id,
            AddItemSpec {
                self_id: 1864,
                name: "Stem".into(),
                amount: 20,
                slot: 0,
                enchant: 0,
                stackable: true,
            },
        )
        .unwrap()
    {
        b.apply_receipt(row);
    }
    shops.bids = board(b, &f["original"]);
    assert_eq!(shops.sale_need(b, 40, 0., 80, 100.), (Need::Cleanup, true));
    shops.remember_sale(b);
    assert_eq!(b.extra_stats[SEEN], f["seen"]);
    let visit = Visit::read(b).unwrap();
    let price = shops.clearance.0[&1864].price;
    for row in f["outcomes"].as_array().unwrap() {
        shops.bids = board(b, &row["lines"]);
        let open = [1864, 1865]
            .into_iter()
            .filter(|&id| visit.open(&shops.bids, b.id, id, price))
            .collect::<Vec<_>>();
        assert_eq!(row["open"], serde_json::json!(open));
        // After a visit only 39 newly occupied slots remain.
        assert_eq!(shops.sale_need(b, 40, 0., 80, 100.), (Need::Free, false));
        let held = row["hold"].as_bool().unwrap();
        assert_eq!(shops.sale_need(b, 41, 0., 80, 100.).1, !held);
        assert_eq!(
            shops.sale_need(b, 41, 50., 80, 100.).0,
            if held { Need::Free } else { Need::Floor }
        );
        assert_eq!(shops.sale_need(b, 40, 2., 80, 3.), (Need::Floor, true));
        assert_eq!(shops.sale_need(b, 80, 0., 80, 100.), (Need::Floor, true));
    }
    let saved = crate::game_server::bots::living_world::bot_life_row(b, 1900).stats_json;
    assert_eq!(
        serde_json::from_str::<Value>(&saved).unwrap()[SEEN],
        f["seen"]
    );
}

#[test]
fn cold_cleanup_counts_match_js_for_solo_and_grouped_bags() {
    let f = oracle();
    let cases = f["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 32);
    for case in cases {
        let slots = case["slots"].as_f64().unwrap();
        let need = rules::CleanupCounts {
            slots,
            limit: 80.,
            fresh_slots: slots - f64::from(u8::from(case["retry"].as_bool().unwrap())),
            npc_only_slots: case["books"].as_f64().unwrap(),
            has_candidates: true,
            ..Default::default()
        }
        .need(
            case["party"].as_bool().unwrap(),
            case["held"].as_bool().unwrap(),
        );
        assert_eq!(
            case["reason"],
            serde_json::json!(need.map(|n| n.reason.as_str())),
            "{case}"
        );
    }
}
