use super::*;
use crate::game_server::bots::living_world::economy::trips::tests::new_hunter;

fn quote(id: u32, line: i64, price: i64, count: i64, seller: i64) -> Offer {
    Offer {
        id,
        price,
        available: count,
        npc: 0,
        supplier: Some(seller),
        at: (0, 0, 0),
        counter: Some(Counter {
            shop: seller,
            line: Some(line),
            revision: 1,
        }),
    }
}

fn town(n: i64) -> LivingWorld {
    let (_dir, _db, l, _) = new_hunter();
    let b = &l.bots[0];
    let mut w = LivingWorld::default();
    for id in 1..=n {
        let mut actor = b.clone();
        actor.id = id;
        actor.name = format!("Trader{id}");
        actor.phase = if id % 2 == 1 { "hot" } else { "cold" }.into();
        actor.town = "Giran".into();
        actor.next_review_ms = 500_000;
        actor.decisions.mind.clear(situations::ALL);
        actor.adena = 1000;
        actor.extra_stats.insert(
            "nativePurchase".into(),
            json!({"usefulness":[[39,1,1.0],[44,1,1.0]]}),
        );
        let free = if id == 14 { 10 } else { 250 - id };
        actor
            .extra_stats
            .insert("money".into(), json!([1000., 0.001, 1000 - free, 0]));
        w.add_bot(actor);
    }
    w
}

fn notify(w: &mut LivingWorld) {
    w.suppliers
        .audience
        .notify(&mut w.bots, &w.by_id, &mut w.trace, &mut w.work, 5000);
}

#[test]
fn public_offers_reach_the_same_five_eligible_bidders_as_js() {
    let fixture: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-situations.json"
    )))
    .unwrap();
    let mut w = town(14);
    notify(&mut w);
    w.bots[1].dead = true;
    let mut calls = 0;
    for case in fixture["board"].as_array().unwrap() {
        let price = case[0].as_i64().unwrap();
        let count = case[1].as_i64().unwrap();
        let rows = [quote(39, 1, price, count, 1), quote(44, 2, price, count, 1)];
        w.suppliers.audience.observe(&w.bots[0], &rows);
        notify(&mut w);
        let mut receivers = vec![];
        for b in &mut w.bots {
            if b.decisions.mind.woken & BUILD != 0 {
                assert_eq!(b.decisions.mind.offer, 39);
                assert!((5500..7000).contains(&b.next_review_ms));
                receivers.push(b.id);
                b.decisions.mind.clear(BUILD);
            }
        }
        calls += receivers.len() as u64;
        assert_eq!(json!(receivers), case[2], "{case}");
        assert_eq!(
            w.suppliers.audience.waiters.size().owners as u64,
            case[3].as_u64().unwrap()
        );
        w.bots[1].dead = false;
    }
    assert_eq!(calls, 13);
    assert_eq!(w.work.offer_wakes, calls);
}

#[test]
fn a_restored_board_is_silent_and_new_cards_only_watch_for_a_better_line() {
    let mut w = town(5);
    let first = quote(39, 1, 42, 10, 1);
    w.suppliers.audience.observe(&w.bots[0], &[first]);
    notify(&mut w);
    assert_eq!(w.work.offer_wakes, 0);
    for b in &w.bots {
        w.suppliers.watch_purchase(b);
    }
    let second = quote(39, 1, 42, 20, 1);
    w.suppliers.audience.observe(&w.bots[0], &[second]);
    notify(&mut w);
    assert_eq!(w.work.offer_wakes, 0, "the card already saw 42");
    let next = quote(39, 1, 41, 20, 1);
    w.suppliers.audience.observe(&w.bots[0], &[next]);
    notify(&mut w);
    assert_eq!(w.work.offer_wakes, 4);
    assert!(w.suppliers.audience.waiters.contains_owner(1));
    assert!(!w.suppliers.audience.waiters.contains_owner(2));
    assert_eq!(w.bots[0].decisions.mind.woken, 0);
}

#[test]
fn lower_new_store_alerts_five_local_competitors_but_two_reprices_never_chase() {
    let mut w = town(9);
    for b in &mut w.bots {
        b.activity = "merchant".into();
    }
    w.bots[0].town = "Gludio".into();
    for n in 0..8 {
        let id = n as i64 + 1;
        w.suppliers
            .audience
            .observe(&w.bots[n], &[quote(39, 1, 90 + id, 1, id)]);
    }
    notify(&mut w);
    for price in [60, 50, 40] {
        for n in 0..9 {
            let id = n as i64 + 1;
            let row = quote(39, 1, if id == 9 { price } else { 90 + id }, 1, id);
            w.suppliers.audience.observe(&w.bots[n], &[row]);
        }
        notify(&mut w);
        let undercut = w
            .bots
            .iter()
            .filter(|b| b.decisions.mind.woken & situations::LINES != 0)
            .map(|b| b.id)
            .collect::<Vec<_>>();
        assert_eq!(
            undercut,
            if price == 60 {
                vec![2, 3, 4, 5, 6]
            } else {
                vec![]
            }
        );
        for b in &mut w.bots {
            b.decisions.mind.clear(situations::LINES);
        }
    }
    notify(&mut w);
    assert_eq!(w.work.line_undercuts, 5);
    assert!(w.suppliers.audience.prices.is_empty());
    assert!(
        w.bots
            .iter()
            .all(|b| b.decisions.mind.woken & situations::LINES != 0)
    );
}
