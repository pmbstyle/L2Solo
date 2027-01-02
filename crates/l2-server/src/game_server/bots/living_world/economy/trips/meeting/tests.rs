use super::super::tests::{data, new_hunter};
use super::*;
use crate::game_server::tests::TempDirGuard;

fn setup(stock: i64) -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld) {
    let (dir, db, mut l, _) = new_hunter();
    let w = data();
    assert_eq!(l.suppliers.scrolls.venues.len(), 3);
    let v = l.suppliers.scrolls.venue(951).unwrap();
    let (x, y, z) = v.at;
    let mut trader = make_bot_with_class(
        w,
        &[],
        &db,
        48,
        "dwarf",
        48,
        Some(32),
        1000,
        78,
        Some(54),
        None,
        None,
    )
    .unwrap();
    trader.activity = "hunting".into();
    trader.merchant_title = None;
    l.add_bot(trader);
    let mut st = db.lock().unwrap();
    for (i, b) in l.bots.iter_mut().enumerate() {
        b.phase = "cold".into();
        b.party_id = None;
        b.adena = 50_000_000;
        b.kills = 20;
        b.next_review_ms = i64::MAX;
        (b.loc_x, b.loc_y, b.loc_z) = (x + if i == 0 { 1500 } else { 5500 }, y, z);
        (b.spot_x, b.spot_y, b.spot_z) = here(b);
        let mut kit = b.profile.as_ref().unwrap().kit.clone();
        if i == 0 {
            let weapon = kit
                .items
                .iter()
                .find(|r| r.equipped && matches!(r.slot, 7 | 14))
                .unwrap()
                .id;
            st.conn_execute_for_test(&format!("UPDATE items SET selfId=72, name='Stormbringer',slot=7,enchant=0 WHERE id={weapon} AND characterId={}",b.id));
        } else {
            for _ in 0..stock {
                st.add_item(
                    b.id,
                    AddItemSpec {
                        self_id: 951,
                        name: w.item_wire[&951].name.clone(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            }
        }
        kit.items = st.load_items(b.id).unwrap();
        profile::refresh(b, w, kit, &[], false);
    }
    drop(st);
    l.suppliers.scrolls.review(w, &l.bots[1]);
    l.initialized = true;
    (dir, db, l)
}

fn save(db: &Mutex<WorldStore>, l: &mut LivingWorld, now: i64) {
    let rows = l.snapshot_rows(&l.bots, now);
    l.commit_snapshot(&mut db.lock().unwrap(), &rows, &[])
        .unwrap();
    l.atomic_rows.clear();
}
fn reload(db: &Arc<Mutex<WorldStore>>, now: i64) -> LivingWorld {
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.enabled = true;
    cfg.bot_population.max_bots = 2;
    let mut l = LivingWorld::default();
    l.initialize(data(), &cfg, db, now);
    l
}
fn amounts(l: &LivingWorld) -> (i64, i64, i64, i64) {
    (
        l.bots[0].spare(951),
        l.bots[1].spare(951),
        l.bots[0].adena,
        l.bots[1].adena,
    )
}

#[test]
fn waits_for_both_legs_across_restart_and_equips_three_individual_scrolls() {
    let (_dir, db, mut l) = setup(5);
    let w = data();
    let (bid, sid) = (l.bots[0].id, l.bots[1].id);
    let price = l.suppliers.scrolls.ask(951).unwrap();
    assert!(start(&mut l, w, 0, 1000));
    let early = l.bots[0].errand.as_ref().unwrap().due;
    let late = l.bots[1].errand.as_ref().unwrap().due;
    assert!(late > early);
    let before = amounts(&l);
    l.service_hunters(w, early);
    assert_eq!(amounts(&l), before);
    assert!(matches!(
        l.bots[0].errand.as_ref().unwrap().seller,
        Some(Seller::Meet { waiting: true, .. })
    ));
    save(&db, &mut l, early);
    let mut l = reload(&db, early);
    assert_eq!((l.bots[0].id, l.bots[1].id), (bid, sid));
    l.service_hunters(w, late);
    assert_eq!(
        amounts(&l),
        (3, 2, before.2 - price * 3, before.3 + price * 3)
    );
    assert_eq!(l.work.scroll_trades, 1);
    assert_eq!(l.work.scroll_units, 3);
    assert_eq!(l.atomic_rows.len(), 2);
    save(&db, &mut l, late);
    let mut l = reload(&db, late + 1);
    l.service_hunters(w, late + 1500);
    assert_eq!(l.work.scroll_trades, 0);
    let store = db.lock().unwrap();
    let units = |owner| {
        store
            .load_items(owner)
            .unwrap()
            .into_iter()
            .filter(|r| r.self_id == 951 && r.amount == 1)
            .count()
    };
    assert_eq!((units(bid), units(sid)), (3, 2));
    drop(store);
    for i in 2..=4 {
        let now = late + 1000 * i;
        l.improve_kits(w, &mut db.lock().unwrap(), &Default::default(), now);
        // The reopened population has an ordered writer. Publish each
        // actual receipt before asking for the next enchantment.
        l.finish_checkpoint(true);
        l.reload_committed_kits(w, &mut db.lock().unwrap());
        assert_eq!(l.work.safe_enchants, (i - 1) as u64);
        assert!(l.schedule_checkpoint(&db, now));
        l.finish_checkpoint(true);
        l.next_persist_ms = now + persist_step_ms(1.);
    }
    assert_eq!(l.work.checkpoint_failures, 0);
    let after = db.lock().unwrap().load_items(bid).unwrap();
    assert!(
        after
            .iter()
            .any(|r| r.self_id == 72 && r.enchant == 3 && r.equipped)
    );
    assert!(!after.iter().any(|r| r.self_id == 951));
}

#[test]
fn aborts_if_seller_is_late_or_payment_or_location_changes() {
    for mode in 0..4 {
        let (_dir, _db, mut l) = setup(3);
        let w = data();
        assert!(start(&mut l, w, 0, 1000));
        let early = l.bots[0].errand.as_ref().unwrap().due;
        let late = l.bots[1].errand.as_ref().unwrap().due;
        l.service_hunters(w, early);
        let mut now = late;
        match mode {
            0 => now = late + PATIENCE + 1000,
            1 => l.bots[0].adena = 0,
            2 => {
                l.bots[1]
                    .extra_stats
                    .insert("inventory".into(), json!({"951":{"protected":true}}));
            }
            _ => l.bots[0].loc_x += 2000,
        }
        let before = amounts(&l);
        l.service_hunters(w, now);
        assert_eq!(amounts(&l), before, "case {mode}");
        assert_eq!(l.work.scroll_canceled, 1, "case {mode}");
        assert_eq!(l.work.scroll_units, 0);
    }
}

#[test]
fn only_spoilers_may_pay_at_the_reserve_and_quota_is_shared() {
    let (_dir, _db, mut l) = setup(0);
    let w = data();
    l.suppliers = Suppliers::for_rates(
        w,
        &RateProfile {
            drop: 50.,
            adena: 50.,
            ..Default::default()
        },
    );
    assert!(!reserve::start(&mut l, w, 0, 1000));
    let s = &mut l.bots[1];
    s.level = 45;
    s.class_id = 55;
    let before = s.adena;
    assert!(reserve::start(&mut l, w, 1, 1000));
    let trip = l.bots[1].errand.as_ref().unwrap();
    let due = trip.due;
    let Some(Seller::Restock { restock }) = trip.seller else {
        panic!()
    };
    assert!(reserve::collect(&mut l, w, 1, restock, 1000).is_none());
    assert_eq!(l.bots[1].spare(951), 0);
    assert_eq!(
        l.suppliers.workshops.catalog.take(951, 18., 1000.).granted,
        18.
    );
    l.service_hunters(w, due);
    assert_eq!(l.work.scroll_restocked, 2);
    assert_eq!(l.bots[1].spare(951), 2);
    assert_eq!(l.bots[1].adena, before - l.work.scroll_paid as i64);
    assert!(!reserve::start(&mut l, w, 0, due + 500));
    assert_eq!(
        l.suppliers
            .workshops
            .catalog
            .take(951, 1., due as f64)
            .granted,
        0.
    );
}

#[test]
fn wallet_and_owned_scrolls_are_reserved_before_a_listing() {
    let (_dir, _db, mut l) = setup(2);
    let w = data();
    let base = w.item_wire[&72].price as i64;
    l.bots[0].adena = base * 3 + 1;
    assert!(!start(&mut l, w, 0, 1000));
    l.bots[0].adena += 1_000_000;
    consignment::receive(w, &mut l.bots[0], 6573, 1);
    assert_eq!(l.suppliers.scrolls.buy(w, &l.bots[0], 0).unwrap().1, 2);
    consignment::receive(w, &mut l.bots[0], 951, 2);
    assert!(l.suppliers.scrolls.buy(w, &l.bots[0], 0).is_none());
    assert!(!start(&mut l, w, 0, 1000));
}

#[test]
fn public_board_reserves_one_specific_scroll_and_does_not_sell_twice() {
    let (_dir, db, mut l) = setup(2);
    let w = data();
    let at = l.suppliers.scrolls.venue(951).unwrap().at;
    let (bid, sid) = (l.bots[0].id, l.bots[1].id);
    let b = &mut l.bots[1];
    b.activity = "merchant".into();
    b.town = "Giran".into();
    b.merchant_title = Some("Scrolls".into());
    (b.loc_x, b.loc_y, b.loc_z) = at;
    let plan = l.suppliers.stall_plan(w, b, "Giran", false, 123).unwrap();
    let idx = plan
        .lines
        .iter()
        .position(|r| r.self_id == 951)
        .expect("a scroll for sale");
    let line = plan.lines[idx].clone();
    assert!(!line.stackable && line.count == 1);
    let price = line.price;
    save(&db, &mut l, 1000);
    let spec = NewAfkTradeShopSpec {
        owner_id: sid,
        store_type: 1,
        title: "Scrolls".into(),
        town: "Giran".into(),
        loc_x: at.0,
        loc_y: at.1,
        loc_z: at.2,
        head: 0,
        package_sale: false,
        escrow_adena: 0,
        owner_adena_snapshot: None,
        lines: vec![line],
    };
    let shop = db
        .lock()
        .unwrap()
        .open_bot_store_with_stock(&spec, Some(&[plan.sources[idx].clone()]), 1500)
        .unwrap()
        .shop;
    stalls::reserved(&mut l.bots[1], &shop.lines);
    assert_eq!(l.bots[1].spare(951), 1);
    l.bots[1].afk_shop = Some(AfkBotShop {
        city: None,
        shop_id: shop.id,
        store_type: 1,
        title: shop.title,
        package_sale: false,
        escrow_adena: 0,
        revision: shop.revision,
        lines: shop.lines,
    });
    l.rebuild_counters(w, &db, 1501);
    let order = l
        .suppliers
        .workshops
        .quote(&l.bots[0], 951)
        .unwrap()
        .order()
        .unwrap();
    assert_eq!((order.owner, order.price), (sid, price));
    l.bots[0].activity = "shopping".into();
    assert!(l.trade_at_counter(w, &db, 0, order, 2000).is_none());
    let b = &mut l.bots[0];
    (b.loc_x, b.loc_y, b.loc_z) = at;
    let money = b.adena;
    b.adena = w.item_wire[&72].price as i64 * 3;
    assert!(l.trade_at_counter(w, &db, 0, order, 2000).is_none());
    l.bots[0].adena = money;
    assert_eq!(l.trade_at_counter(w, &db, 0, order, 2500), Some(1));
    assert!(l.trade_at_counter(w, &db, 0, order, 2501).is_none());
    assert_eq!(amounts(&l), (1, 1, money - price, money + price));
    let st = db.lock().unwrap();
    for id in [bid, sid] {
        assert_eq!(
            st.load_items(id)
                .unwrap()
                .iter()
                .filter(|r| r.self_id == 951 && r.amount == 1)
                .count(),
            1
        );
    }
}

#[test]
fn shopping_buyer_reuses_the_trip_but_needs_one_slot_for_the_seller() {
    for extra in [false, true] {
        let (_dir, _db, mut l) = setup(5);
        let w = data();
        if extra {
            // Put the population over ten while keeping the peers off duty.
            for id in 0..9 {
                let mut absent = l.bots[0].clone();
                absent.id = 10000 + id;
                absent.dead = true;
                l.add_bot(absent);
            }
        }
        let b = &mut l.bots[0];
        let at = here(b);
        assert!(depart(
            b,
            at,
            Some(Seller::Npc(0)),
            Route {
                via: None,
                duration: 500
            },
            1000
        ));
        l.service_hunters(w, 1500);
        assert_eq!(l.work.market_browsers, 1);
        assert_eq!(l.work.scroll_meetings, u64::from(extra));
        if extra {
            for b in &l.bots[..2] {
                assert!(matches!(
                    b.errand.as_ref().unwrap().seller,
                    Some(Seller::Meet { .. })
                ));
            }
            for _ in 0..2 {
                let due = l.bots[..2]
                    .iter()
                    .filter_map(|b| b.errand.as_ref().map(|v| v.due))
                    .max()
                    .unwrap();
                l.service_hunters(w, due);
                if l.work.scroll_trades > 0 {
                    break;
                }
            }
            assert_eq!((l.work.scroll_trades, l.work.scroll_units), (1, 3));
        } else {
            assert!(l.bots[1].errand.is_none());
            assert_eq!(l.bots[1].spare(951), 5);
        }
    }
}

#[test]
fn reserve_prices_follow_each_scroll_after_the_observer_list_rotates() {
    let (_dir, _db, mut l) = setup(0);
    let w = data();
    l.suppliers = Suppliers::for_rates(
        w,
        &RateProfile {
            drop: 50.,
            adena: 50.,
            ..Default::default()
        },
    );
    l.bots[1].level = 45;
    l.bots[1].class_id = 55;
    let mut trade = |id, price| {
        l.log_trade(
            1000,
            TradeVenue::Meeting,
            id,
            String::new(),
            "Giran".into(),
            1,
            price,
            32,
            String::new(),
            33,
            String::new(),
        )
    };
    trade(951, 100_000);
    trade(951, 110_000);
    for _ in 0..65 {
        trade(947, 500_000);
    }
    assert_eq!(l.market_recent.len(), 60);
    assert!(l.market_recent.iter().all(|e| e["selfId"] == 947));
    let key = l.market_counters.counter_of(951);
    let flows = l.market_counters.flow_count(key);
    assert!(reserve::start(&mut l, w, 1, 2000));
    let trip = l.bots[1].errand.as_ref().unwrap();
    let due = trip.due;
    l.service_hunters(w, due);
    assert_eq!(l.work.scroll_restocked, 3);
    // JS uses the upper median times boardMarkup, even with two sales.
    assert_eq!(l.work.scroll_paid, 3 * 132_000);
    assert_eq!(l.market_counters.item_deals(951).deals, 2);
    assert_eq!(l.market_counters.flow_count(key), flows + 1);
}

#[test]
fn clan_leader_recall_frees_both_travelers_without_restoring_fares_or_settling_a_trade() {
    for index in [0usize, 1] {
        let (_dir, db, mut l) = setup(5);
        let w = data();
        assert!(start(&mut l, w, 0, 1000));
        let early = l.bots[0].errand.as_ref().unwrap().due;
        let late = l.bots[1].errand.as_ref().unwrap().due;
        l.service_hunters(w, early);
        let paid = amounts(&l);
        l.cancel_personal_trip(index, early + 10);
        let id = l.bots[index].id;
        crate::game_server::bots::activate_party_companion(&mut l, id, early + 10);
        assert_eq!(l.work.scroll_canceled, 1);
        assert!(l.bots[index].errand.is_none());
        assert!(l.bots.iter().all(|b| !matches!(
            b.errand.as_ref().and_then(|e| e.seller),
            Some(Seller::Meet { .. })
        )));
        assert_eq!(amounts(&l), paid);
        save(&db, &mut l, early + 100);
        let mut l = reload(&db, late + 10);
        l.service_hunters(w, late + 100);
        assert_eq!(l.work.scroll_trades, 0);
        assert_eq!(amounts(&l), paid);
    }
}

#[test]
fn recall_cannot_cancel_an_unrelated_new_meeting() {
    let (_dir, _db, mut l) = setup(5);
    assert!(start(&mut l, data(), 0, 1000));
    let other = l.bots[1].errand.as_mut().unwrap();
    let Some(Seller::Meet { meeting, .. }) = other.seller.as_mut() else {
        panic!()
    };
    meeting.buyer += 30;
    let changed = *meeting;
    l.cancel_personal_trip(0, 1100);
    assert!(ticket(&l.bots[1], changed).is_some());
}
