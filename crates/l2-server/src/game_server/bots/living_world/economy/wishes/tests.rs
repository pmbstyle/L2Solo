use super::*;

fn offer(id: u32, slot: i32, price: i64, fee: i64, priority: f64) -> Piece {
    Piece {
        key: format!("power:{id}:{slot}"),
        offer: Offer {
            id,
            npc: 777,
            supplier: None,
            counter: None,
            at: (0, 0, 0),
            price,
            available: 1,
        },
        ms: 5_000,
        fee,
        hours: 20.,
        family: slot,
        slot,
        first: slot == SLOT_WEAPON,
        priority,
        exit: price as f64 * 0.5,
    }
}

#[test]
fn fare_is_charged_once_and_the_refill_survives() {
    let terms = Terms {
        hour: 1000.,
        horizon: 3.,
        wallet: 660,
        reserve: 60,
    };
    let sword = offer(129, SLOT_WEAPON, 500, 100, 3.);
    let held = allocate(
        Terms {
            wallet: 659,
            ..terms
        },
        std::slice::from_ref(&sword),
    )
    .unwrap();
    assert!(held.offer.is_none());
    assert_eq!(held.gap, 129);
    assert_eq!(held.baseline.afford_at.unwrap().at, 660.);
    assert_eq!(held.baseline.funded_at, None);
    let done = allocate(terms, &[sword]).unwrap();
    assert_eq!(done.baseline.funded_at, Some(660.));
    assert_eq!(done.baseline.afford_at, None);
    assert_eq!(done.offer.unwrap().id, 129);
    assert_eq!(pricing::funded_cumulative(&done.packet, 0), Some(600.));
    assert_eq!(pricing::refill_reserve(&done.packet), Some(60.));
}

#[test]
fn savings_block_cheaper_gear_and_slot_conflicts_are_not_double_charged() {
    let terms = Terms {
        hour: 1000.,
        horizon: 3.,
        wallet: 400,
        reserve: 0,
    };
    let items = [
        offer(129, SLOT_DUAL, 500, 5, 3.),
        offer(66, SLOT_SHIELD, 25, 0, 2.),
        offer(67, SLOT_CHEST, 60, 0, 2.),
    ];
    let waiting = allocate(terms, &items).unwrap();
    assert_eq!(waiting.gap, 129);
    assert!(waiting.offer.is_none());
    let done = allocate(
        Terms {
            wallet: 900,
            ..terms
        },
        &items,
    )
    .unwrap();
    assert_eq!(done.offer.unwrap().id, 129);
    assert_eq!(pricing::funded_rows(&done.packet), 1);
    assert_eq!(pricing::funded_cumulative(&done.packet, 0), Some(505.));
    // A lower equipment tier waits for the next full build.
    assert!(done.agenda.is_empty());
    let suit = [
        offer(20, SLOT_FULL_ARMOR, 350, 0, 2.),
        offer(22, SLOT_PANTS, 400, 0, 2.),
        offer(24, SLOT_CHEST, 420, 0, 2.),
    ];
    let done = allocate(
        Terms {
            wallet: 2900,
            ..terms
        },
        &suit,
    )
    .unwrap();
    assert_eq!(pricing::funded_rows(&done.packet), 1);
    assert_eq!(done.offer.unwrap().id, 20);
}

#[test]
fn empty_seller_is_not_a_savings_goal() {
    let terms = Terms {
        hour: 1000.,
        horizon: 3.,
        wallet: 400,
        reserve: 100,
    };
    let mut sword = offer(129, SLOT_WEAPON, 500, 100, 3.);
    sword.offer.available = 0;
    let plan = allocate(terms, &[sword, offer(64, SLOT_CHEST, 200, 20, 2.)]).unwrap();
    assert_eq!(plan.offer.unwrap().id, 64);
    assert_eq!(plan.gap, 0);
}

#[test]
fn reserve_paid_supplies_share_the_equipment_tier_without_billing_the_sword_twice() {
    let t = Terms {
        hour: 1000.,
        horizon: 3.,
        wallet: 600,
        reserve: 100,
    };
    let sword = offer(129, SLOT_WEAPON, 500, 0, 3.);
    let refill = stock::Request {
        key: "stock:shots",
        offer: Offer {
            id: 1463,
            npc: 44,
            price: 5,
            available: 20,
            at: (0, 0, 0),
            supplier: None,
            counter: None,
        },
        cost: 100.,
        reserved: 100.,
        hours: 0.2,
        travel: true,
        ms: 0,
    };
    let pick = with_stock(t, std::slice::from_ref(&sword), &[refill], 2.).unwrap();
    assert_eq!(pick.offer.unwrap().id, 1463);
    assert_eq!(pick.horizon, 2.);
    assert_eq!(pricing::funded_rows(&pick.packet), 2);
    assert_eq!(pricing::funded_cumulative(&pick.packet, 0), Some(0.));
    assert_eq!(pricing::funded_cumulative(&pick.packet, 1), Some(500.));
    assert_eq!(pricing::refill_reserve(&pick.packet), Some(100.));
    let visit = with_stock(
        t,
        &[sword],
        &[stock::Request {
            travel: false,
            ..refill
        }],
        2.,
    )
    .unwrap();
    assert_eq!(visit.offer.unwrap().id, 129);
    assert_eq!(visit.parked, 1);
    assert_eq!(visit.stock_rows, 1);
    assert!(visit.stock.is_none());
}

#[test]
fn a_short_wallet_keeps_only_the_stock_shortfall_after_the_refill_reserve() {
    let t = Terms {
        hour: 1000.,
        horizon: 2.,
        wallet: 130,
        reserve: 100,
    };
    let potion = stock::Request {
        key: "stock:potions",
        offer: Offer {
            id: 1061,
            npc: 44,
            price: 40,
            available: 4,
            at: (0, 0, 0),
            supplier: None,
            counter: None,
        },
        cost: 160.,
        reserved: 100.,
        hours: 0.2,
        travel: true,
        ms: 0,
    };
    let plan = with_stock(t, &[], &[potion], 1.8).unwrap();
    assert!(plan.offer.is_none());
    assert_eq!(plan.gap, 1061);
    assert_eq!(plan.horizon, 1.8);
    assert_eq!(plan.baseline.afford_at.unwrap().at, 160.);
    assert_eq!(pricing::first_unfunded_price(&plan.packet), Some(60.));
}

#[test]
fn a_low_value_reserve_paid_refill_cannot_erase_the_selected_jewelry_budget() {
    let t = Terms {
        hour: 807607.,
        horizon: 12.,
        wallet: 1_460_000,
        reserve: 1_345_344,
    };
    let jewelry = offer(850, 16, 102740, 0, 0.);
    let refill = stock::Request {
        key: "stock:shots",
        offer: Offer {
            id: 1463,
            npc: 44,
            price: 10,
            available: 240,
            at: (0, 0, 0),
            supplier: None,
            counter: None,
        },
        cost: 2400.,
        reserved: 2400.,
        hours: 0.0001,
        travel: false,
        ms: 0,
    };
    let d = with_stock(t, &[jewelry], &[refill], 1.).unwrap();
    assert_eq!(d.offer.unwrap().id, 850);
    assert_eq!(pricing::funded_rows(&d.packet), 1);
    assert_eq!(pricing::funded_item(&d.packet, 0), Some(850.));
    assert_eq!(pricing::funded_cumulative(&d.packet, 0), Some(102740.));
    assert_eq!(pricing::refill_reserve(&d.packet), Some(1345344.));
}

#[test]
fn a_truncated_legacy_packet_preserves_savings_but_cannot_authorize_an_unfunded_item() {
    let mut stats = serde_json::Map::new();
    let saved = json!({"at":1798656263737_i64,"gap":0,"item":850,"npc":7082,"price":102740});
    let money = json!([807607.0, 1.24e-6, 1345344.0, 0.0]);
    stats.insert("money".into(), money.clone());
    stats.insert(PLAN.into(), saved.clone());
    restore_choice(&mut stats);
    assert_eq!(stats["money"], money);
    assert_eq!(stats[PLAN], json!({"at":1798656263737_i64,"gap":0}));
    stats.insert(
        "money".into(),
        json!([
            807607., 1.24e-6, 1345344., 0., 0.0001, 102740., 850., 38., 1., -1.
        ]),
    );
    stats.insert(PLAN.into(), saved.clone());
    restore_choice(&mut stats);
    assert_eq!(stats[PLAN], saved);
}

#[test]
fn a_persisted_fare_shortfall_invalidates_only_the_quote_even_after_another_row() {
    let mut stats = serde_json::Map::new();
    for (item, price, left) in [(135, 6_130_001, 6_112_501), (601, 804_000, 783_600)] {
        let money = json!([
            178215.,
            5.62e-6,
            783288.,
            0.,
            0.000012,
            88500.,
            881.,
            5.62e-6,
            left + 88500,
            item,
            3718198814_u32,
            2321548676_u32,
            2.,
            -1.
        ]);
        stats.insert("money".into(), money.clone());
        stats.insert(
            PLAN.into(),
            json!({"at":12,"gap":0,"item":item,"npc":0,"price":price,"usefulness":[[item,1,1.5]]}),
        );
        restore_choice(&mut stats);
        assert_eq!(
            stats[PLAN],
            json!({"at":12,"gap":0,"usefulness":[[item,1,1.5]]})
        );
        assert_eq!(stats["money"], money);
    }
}

#[test]
fn the_refill_reserve_may_cover_its_own_batch_but_never_equipment() {
    let mut stats = serde_json::Map::new();
    stats.insert(
        "money".into(),
        json!([1000., 0.001, 100., 0., 0.002, 60., 1061., 42., 1., -1.]),
    );
    let goal = json!({"at":12,"gap":0,"item":1061,"price":40,"npc":44,"units":4,"reserved":100,"stock":"stock:potions"});
    stats.insert(PLAN.into(), goal.clone());
    restore_choice(&mut stats);
    assert_eq!(stats[PLAN], goal);
    for invalid in [
        json!({"units":5}),
        json!({"reserved":101}),
        json!({"stock":"equipment"}),
        json!({"price":0}),
    ] {
        let mut v = goal.clone();
        v.as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        stats.insert(PLAN.into(), v);
        restore_choice(&mut stats);
        assert_eq!(stats[PLAN], json!({"at":12,"gap":0}));
    }
}
