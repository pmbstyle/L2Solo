use super::*;
use l2_bot_economy_core::{improvements::Valuation, price_belief as price};

fn estimate() -> Valuation {
    Valuation {
        hourly: 5_000_000.,
        horizon: 12.,
        death_hours: 0.5,
        caution: 0.4,
        resilience: 0.4,
        progression: true,
        frustration: 0.1,
    }
}

#[test]
fn only_the_funded_counter_can_sell_and_its_receipt_consumes_the_reservation() {
    let (_dir, w, store, mut l) = setup(12, 0);
    let shops = &mut l.suppliers;
    let b = &mut l.bots[0];
    b.adena = 1_000_000;
    b.current_region = "Giran".into();
    let plan = wishes::choose(&w, shops, b, estimate()).unwrap().unwrap();
    let q = plan
        .offer
        .expect("a Giran merchant can improve this starter kit");
    plan.publish(b, &mut l.work, 1200);
    let balance = |b: &BotState| {
        let packet: Vec<f64> = serde_json::from_value(b.extra_stats["money"].clone()).unwrap();
        // The weighted action can be any funded row, not just row zero.
        let row = price::item_row(&packet, q.id).unwrap();
        let prior = if row == 0 {
            0.
        } else {
            price::funded_cumulative(&packet, row - 1).unwrap()
        };
        price::funded_cumulative(&packet, row).unwrap() - prior
    };
    let held = balance(b);
    assert!(held >= q.price as f64);
    assert!(wishes::at_counter(&w, shops, b, q.npc + 1, q.at).is_none());
    let price = &mut shops
        .towns
        .get_mut("Giran")
        .unwrap()
        .gear
        .iter_mut()
        .find(|o| o.id == q.id && o.npc == q.npc)
        .unwrap()
        .price;
    *price += 1;
    assert!(wishes::at_counter(&w, shops, b, q.npc, q.at).is_none());
    shops
        .towns
        .get_mut("Giran")
        .unwrap()
        .gear
        .iter_mut()
        .find(|o| o.id == q.id && o.npc == q.npc)
        .unwrap()
        .price = q.price;
    let real = wishes::at_counter(&w, shops, b, q.npc, q.at).unwrap();
    assert_eq!(real.id, q.id);
    assert_eq!(purchase(&w, b, &mut l.work, real, 1), 1);
    assert_eq!(balance(b), held - q.price as f64);
    assert_eq!(b.adena, 1_000_000 - q.price);
    assert!(wishes::at_counter(&w, shops, b, q.npc, q.at).is_none());
    assert_eq!((l.work.wish_choices, l.work.wish_spent), (1, 1));
    let id = b.id;
    let mut db = store.lock().unwrap();
    let rows = l.snapshot_rows(&l.bots, 3000);
    l.commit_snapshot(&mut db, &rows, &[]).unwrap();
    l.improve_kits(&w, &mut db, &EnchantConfig::default(), 4000);
    assert!(
        db.load_items(id)
            .unwrap()
            .iter()
            .any(|i| i.equipped && i.self_id == q.id)
    );
}

#[test]
fn saving_for_a_required_weapon_blocks_clan_spending_and_an_unrelated_dye() {
    let (_dir, w, _store, mut l) = setup(12, 0);
    let shops = &l.suppliers;
    let b = &mut l.bots[0];
    b.adena = 1_000_000;
    b.current_region = "Giran".into();
    let q = upgrade(&w, shops, b, None).unwrap();
    let mut piece = wishes::Piece {
        key: format!("power:{}", q.id),
        offer: q,
        ms: 4000,
        fee: 47,
        hours: 10.,
        family: 7,
        slot: 7,
        first: true,
        priority: 3.,
        exit: 100.,
    };
    piece.offer.available = 1;
    let mut terms = wishes::Terms {
        hour: 1_000_000.,
        horizon: 8.,
        wallet: q.price + 46,
        reserve: 0,
    };
    b.adena = terms.wallet;
    let plan = wishes::allocate(terms, std::slice::from_ref(&piece)).unwrap();
    plan.publish(b, &mut l.work, 1000);
    assert_eq!(l.work.wish_gaps, 1);
    assert_eq!(wishes::spare(shops, b), Some(0));
    assert_eq!(shops.contribution_budget(&w, b).0, 0);
    assert!(wishes::at_counter(&w, shops, b, q.npc, q.at).is_none());
    assert_eq!(
        b.extra_stats["wishSections"]["affordAt"]["at"].as_f64(),
        Some((terms.wallet + 1) as f64)
    );
    b.decisions.mind.clear(situations::ALL);
    b.next_review_ms = 60_000;
    b.check_money(&mut l.trace, 1100);
    assert_eq!(b.decisions.mind.woken, 0);
    terms.wallet += 1;
    b.adena = terms.wallet;
    b.check_money(&mut l.trace, 1800);
    assert_eq!(b.decisions.mind.woken, situations::BUILD);
    assert!(b.next_review_ms <= 3800);
    b.decisions.mind.clear(situations::ALL);
    wishes::allocate(terms, &[piece])
        .unwrap()
        .publish(b, &mut l.work, 2000);
    let cumulative = |b: &BotState| {
        let p: Vec<f64> = serde_json::from_value(b.extra_stats["money"].clone()).unwrap();
        price::funded_cumulative(&p, 0).unwrap()
    };
    assert_eq!(cumulative(b), terms.wallet as f64);
    assert_eq!(wishes::trip_debit(shops, b, 47), Some(47));
    assert_eq!(wishes::trip_debit(shops, b, 48), None);
    wishes::fare(b, Offer { id: 1060, ..q }, 47);
    assert_eq!(cumulative(b), terms.wallet as f64);
    b.adena -= 47;
    wishes::fare(b, q, 47);
    assert_eq!(cumulative(b), q.price as f64);
    assert_eq!(
        b.extra_stats["wishSections"]["fundedAt"].as_f64(),
        Some(q.price as f64)
    );
    b.check_money(&mut l.trace, 3000);
    assert_eq!(b.decisions.mind.woken, 0);
    assert_eq!(wishes::trip_debit(shops, b, 47), None);
    // The original supplier has gone. A subsequent trip is affordable
    // only after more income, with no second deduction from the item.
    b.adena += 47;
    assert_eq!(wishes::trip_debit(shops, b, 47), Some(0));
    b.adena -= 47;
    wishes::paid(b, &mut l.work, q.id, q.price);
    wishes::paid(b, &mut l.work, q.id, q.price);
    assert_eq!((cumulative(b), l.work.wish_spent), (0., 1));
    assert!(b.extra_stats["wishSections"].get("fundedAt").is_none());
}

#[test]
fn a_settled_helper_payment_drops_the_short_quote_and_keeps_the_next_upgrade() {
    let (_dir, _w, _store, mut l) = setup(12, 0);
    let b = &mut l.bots[0];
    b.extra_stats.insert(
        "nativePurchase".into(),
        json!({"at":12,"gap":0,"item":135,"npc":0,"price":6130001}),
    );
    b.extra_stats.insert(
        "money".into(),
        json!([
            178215.,
            5.62e-6,
            783288.,
            0.,
            5.62e-6,
            6130001.,
            135.,
            0.000012,
            6198531.,
            881.,
            0.0000113,
            6301271.,
            850.,
            2321548676_u32,
            3718198814_u32,
            161498337,
            3.,
            -1.
        ]),
    );
    wishes::consume(b, 135, 17500);
    assert_eq!(wishes::preferred_item(b), None);
    assert_eq!(b.extra_stats["nativePurchase"], json!({"at":12,"gap":0}));
    let a = &b.extra_stats["money"];
    assert_eq!(a[5], 6112501.);
    assert_eq!(a[8], 6181031.);
    assert_eq!(a[11], 6283771.);
    assert_eq!(a[13], 2321548676_u32);
    assert_eq!(a[14], 3718198814_u32);
}

#[test]
fn a_giran_basket_needs_distinct_receipts_and_a_current_second_quote() {
    for markup in [false, true] {
        let (_dir, w, store, mut l) = setup(12, 0);
        let shops = &mut l.suppliers;
        let b = &mut l.bots[0];
        b.adena = 1_000_000;
        b.current_region = "Giran".into();
        let choose = |slot, priority| {
            let mut q = shops.towns["Giran"]
                .gear
                .iter()
                .copied()
                .filter(|q| {
                    w.item_wire[&q.id].slot as i32 == slot
                        && q.price > 0
                        && q.price < 300_000
                        && worth_buying(&w, shops, b, q.id, q.price)
                })
                .min_by_key(|q| (q.price, q.id, q.npc))
                .unwrap_or_else(|| panic!("missing Giran quote for slot {slot}"));
            q.available = 1;
            wishes::Piece {
                key: format!("power:{}:{slot}", q.id),
                offer: q,
                ms: 1000,
                fee: 0,
                hours: 10.,
                family: slot,
                slot,
                first: false,
                priority,
                exit: 0.,
            }
        };
        let kit = [choose(SLOT_HEAD, 2.), choose(SLOT_FEET, 2.)];
        let plan = wishes::allocate(
            wishes::Terms {
                hour: 1_000_000.,
                horizon: 10.,
                wallet: b.adena,
                reserve: 0,
            },
            &kit,
        )
        .unwrap();
        let first = plan.offer.unwrap();
        let next = kit.iter().find(|p| p.offer.id != first.id).unwrap();
        let second = next.offer;
        (b.loc_x, b.loc_y, b.loc_z) = first.at;
        plan.publish(b, &mut l.work, 1200);
        assert_eq!(l.work.wish_agendas, 1);
        assert!(wishes::next(&w, shops, b, &mut l.work, first.id, 1300).is_none());
        let seq = b.extra_stats["decisionSeq"].as_u64().unwrap();
        let q = wishes::at_counter(&w, shops, b, first.npc, first.at).unwrap();
        assert_eq!(purchase(&w, b, &mut l.work, q, 1), 1);
        if markup {
            for line in &mut shops.towns.get_mut("Giran").unwrap().gear {
                if line.id == second.id {
                    line.price += 1;
                }
            }
        }
        let stop = wishes::next(&w, shops, b, &mut l.work, first.id, 1400);
        assert_eq!(b.adena, 1_000_000 - first.price);
        assert!(wishes::next(&w, shops, b, &mut l.work, first.id, 1500).is_none());
        if markup {
            assert!(stop.is_none());
            assert_eq!(wishes::preferred_item(b), None);
            assert_eq!(l.work.wish_agenda_dropped, 1);
            continue;
        }
        let (offer, route) = stop.expect("first receipt passes the agenda to the second merchant");
        assert_eq!(offer.id, second.id);
        assert_eq!(route.fee(), 0);
        assert_eq!(b.extra_stats["decisionSeq"], seq + 1);
        assert_eq!(b.extra_stats["wishFocus"][0], next.key);
        assert_eq!(wishes::preferred_item(b), Some(second.id));
        assert_eq!(wishes::trip_debit(shops, b, 0), Some(0));
        let packet: Vec<f64> = serde_json::from_value(b.extra_stats["money"].clone()).unwrap();
        assert_eq!(price::funded_rows(&packet), 1);
        assert_eq!(price::funded_item(&packet, 0), Some(second.id as f64));
        assert_eq!(price::funded_root(&packet, 0), price::root_id(&next.key));
        assert_eq!(
            price::funded_cumulative(&packet, 0),
            Some(second.price as f64)
        );
        assert!(wishes::at_counter(&w, shops, b, second.npc + 1, second.at).is_none());
        (b.loc_x, b.loc_y, b.loc_z) = second.at;
        let q = wishes::at_counter(&w, shops, b, second.npc, second.at).unwrap();
        assert_eq!(purchase(&w, b, &mut l.work, q, 1), 1);
        assert_eq!(b.adena, 1_000_000 - first.price - second.price);
        assert_eq!(l.work.wish_spent, 2);
        assert!(wishes::at_counter(&w, shops, b, second.npc, second.at).is_none());
        let id = b.id;
        let mut db = store.lock().unwrap();
        let rows = l.snapshot_rows(&l.bots, 2000);
        l.commit_snapshot(&mut db, &rows, &[]).unwrap();
        l.improve_kits(&w, &mut db, &EnchantConfig::default(), 3000);
        let inventory = db.load_items(id).unwrap();
        for item in [first.id, second.id] {
            assert_eq!(
                inventory
                    .iter()
                    .filter(|i| i.self_id == item && i.equipped)
                    .count(),
                1
            );
        }
    }
}
