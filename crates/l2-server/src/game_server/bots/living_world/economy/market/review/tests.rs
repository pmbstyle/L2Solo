use super::*;
use crate::persistence::negotiation::Change;

#[test]
fn consigned_units_never_undercut_cost_or_the_cash_exit() {
    assert_eq!(stock_price(1864, 80., 60., 130., 99.), 100.);
    assert_eq!(stock_price(1864, 80., 120., 90., 99.), 120.);
    assert_eq!(stock_price(1864, 160., 60., 130., 99.), 130.);
    assert_eq!(stock_price(1463, 10., 9., 19., 6.), 19.);
    assert_eq!(stock_price(1864, 80., 0., 130., 99.), 80.);
}

use crate::game_server::bots::living_world::economy::trips::tests::{data, new_hunter};

fn open(l: &mut LivingWorld, db: &Mutex<WorldStore>, side: u8, lines: &[(u32, i64, i64)]) {
    let b = &mut l.bots[0];
    b.activity = "merchant".into();
    b.town = "Giran".into();
    b.adena = 100_000;
    b.merchant_title = Some("Open".into());
    b.phase = "cold".into();
    b.extra_stats.clear();
    b.decisions = Default::default();
    let mut st = db.lock().unwrap();
    st.upsert_bot_life_states(&[bot_life_row(b, 1000)]).unwrap();
    let receipt = st
        .open_bot_afk_trade_shop(
            &NewAfkTradeShopSpec {
                owner_id: b.id,
                store_type: side,
                title: "Open".into(),
                town: b.town.clone(),
                loc_x: b.loc_x,
                loc_y: b.loc_y,
                loc_z: b.loc_z,
                head: 0,
                package_sale: false,
                escrow_adena: if side == 3 {
                    lines.iter().map(|(_, count, price)| count * price).sum()
                } else {
                    0
                },
                owner_adena_snapshot: Some(b.adena),
                lines: lines
                    .iter()
                    .map(|&(self_id, count, price)| NewAfkTradeLineSpec {
                        self_id,
                        count,
                        price,
                        name: data().item_wire[&self_id].name.clone(),
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    })
                    .collect(),
            },
            1000,
        )
        .unwrap();
    let s = receipt.shop;
    b.adena = receipt.owner_adena;
    b.afk_shop = Some(AfkBotShop {
        city: None,
        shop_id: s.id,
        store_type: s.store_type,
        title: s.title,
        package_sale: false,
        escrow_adena: s.escrow_adena,
        revision: s.revision,
        lines: s.lines,
    });
    drop(st);
    l.prepare_price_data(data(), RateProfile::default(), 1000);
}

fn rival(l: &mut LivingWorld, side: u8, price: i64, count: i64) -> usize {
    let mut b = l.bots[0].clone();
    b.id += l.bots.len() as i64 + 30;
    b.phase = "hot".into();
    b.decisions.mind.clear(situations::ALL);
    let s = b.afk_shop.as_mut().unwrap();
    s.lines.truncate(1);
    s.store_type = side;
    s.escrow_adena = if side == 3 { count * price } else { 0 };
    s.shop_id = b.id;
    let r = &mut s.lines[0];
    r.shop_id = b.id;
    r.id = b.id;
    r.count = count;
    r.initial_count = count;
    r.price = price;
    b.extra_stats
        .insert(BASIS.into(), json!({"shop":s.shop_id,"lines":{}}));
    l.add_bot(b);
    l.bots.len() - 1
}

fn quote(l: &LivingWorld, idx: usize) -> (pricing::Market, f64) {
    let b = &l.bots[idx];
    let s = b.afk_shop.as_ref().unwrap();
    let line = &s.lines[0];
    let mut book = Board::collect(&l.bots, &HashSet::from([line.self_id]));
    let vendors = board::Vendors::default();
    book.evaluate(board::Context {
        b,
        line,
        side: s.store_type,
        lot: 1.,
        keep: 0.,
        buyback: 50.,
        hour: 1.,
        demand: &l.board.demand,
        vendors: &vendors,
        now: 5000,
        own_units: line.count,
        joint: true,
    })
}

#[test]
fn quotes_exclude_own_bids_and_require_one_affordable_town_to_fill_the_whole_bid() {
    let (_tmp, db, mut l, _) = new_hunter();
    open(&mut l, &db, 3, &[(1864, 10, 100)]);
    rival(&mut l, 3, 85, 5);
    rival(&mut l, 1, 30, 4);
    let (m, cap) = quote(&l, 0);
    assert!(m.interest.is_none() && cap.is_infinite());
    rival(&mut l, 3, 83, 7);
    let i = rival(&mut l, 1, 45, 8);
    let (m, cap) = quote(&l, 0);
    assert!(m.interest.is_some());
    assert_eq!(cap, 39.);
    l.bots[i].town = "Aden".into();
    assert!(quote(&l, 0).1.is_infinite());
    l.bots[i].town = "Giran".into();
    l.bots[i].afk_shop.as_mut().unwrap().lines[0].enchant = 1;
    assert!(quote(&l, 0).1.is_infinite());
    for _ in 0..20 {
        rival(&mut l, 1, 60, 10);
    }
    assert!(quote(&l, 0).0.truncated);
}

#[test]
fn affordable_lower_ask_releases_bid_cash_once_and_marks_the_window_stale() {
    let (_tmp, db, mut l, _) = new_hunter();
    open(&mut l, &db, 3, &[(1864, 10, 120), (1865, 5, 160)]);
    rival(&mut l, 1, 61, 10);
    let idx = 0;
    let old = l.bots[idx].clone();
    l.review_lines(data(), &db, 2000);
    let b = &l.bots[idx];
    let s = b.afk_shop.as_ref().unwrap();
    assert!(
        s.revision > 1
            && s.lines
                .iter()
                .find(|r| r.self_id == 1864)
                .is_none_or(|r| r.price <= 61)
    );
    assert_eq!(b.adena + s.escrow_adena, 100_000);
    assert_eq!(
        s.escrow_adena,
        s.lines.iter().map(|r| r.price * r.count).sum::<i64>()
    );
    let cash = b.adena;
    let rev = s.revision;
    let prior = old.afk_shop.as_ref().unwrap();
    let mut guard = db.lock().unwrap();
    let stale = guard.adjust_bot_listing(
        Change {
            owner: old.id,
            side: 3,
            revision: prior.revision,
            line: &prior.lines[0],
            opening: 120,
            count: 10,
            unit: 63,
            wallet: old.adena,
            escrow: prior.escrow_adena,
        },
        false,
        2100,
    );
    assert!(stale.is_err());
    assert_eq!(
        guard.load_active_afk_trade_shops().unwrap()[0].revision,
        rev
    );
    assert_eq!(
        guard
            .load_bot_life_states()
            .iter()
            .find(|r| r.character_id == old.id)
            .unwrap()
            .adena,
        cash
    );
    drop(guard);
    let n = l.work.line_reviews;
    l.review_lines(data(), &db, 2200);
    assert_eq!(l.work.line_reviews, n);
    assert_eq!(l.bots[idx].adena, cash);
}

#[test]
fn line_withdrawals_skip_busy_storage_and_release_only_owned_stock() {
    let (_tmp, db, mut l, _) = new_hunter();
    open(&mut l, &db, 1, &[(1864, 10, 100), (1865, 5, 240)]);
    let old = l.bots[0].clone();
    let active = old.afk_shop.as_ref().unwrap();
    l.bots[0]
        .extra_stats
        .insert("clanMaterialDemand".into(), json!({"1864":12}));
    {
        let guard = db.lock().unwrap();
        l.review_lines(data(), &db, 1200);
        assert_eq!(guard.load_active_afk_trade_shops().unwrap()[0].revision, 1);
        assert_eq!(l.bots[0].spare(1864), old.spare(1864));
        assert_ne!(l.bots[0].decisions.mind.woken & situations::LINES, 0);
    }
    l.review_lines(data(), &db, 1300);
    let b = &l.bots[0];
    assert_eq!(b.spare(1864), old.spare(1864) + 10);
    assert_eq!(b.spare(1865), old.spare(1865));
    assert_eq!(b.afk_shop.as_ref().unwrap().lines.len(), 1);
    assert_eq!(b.adena, old.adena);
    assert_eq!(l.work.line_withdrawals, 1);
    let mut st = db.lock().unwrap();
    let store = st.load_active_afk_trade_shops().unwrap().remove(0);
    assert_eq!(store.revision, 2);
    assert_eq!(store.lines[0], active.lines[1]);
    assert!(
        st.adjust_bot_listing(
            Change {
                owner: b.id,
                side: 1,
                revision: 1,
                line: &active.lines[0],
                opening: 100,
                count: 0,
                unit: 100,
                wallet: b.adena,
                escrow: 0
            },
            false,
            1400
        )
        .is_err()
    );
    drop(st);
    l.atomic_rows.clear();
    l.bots[0]
        .extra_stats
        .insert("clanMaterialDemand".into(), json!({"1865":5}));
    l.bots[0].signal(&mut l.trace, situations::Event::Undercut, 1450);
    l.review_lines(data(), &db, 1500);
    assert!(l.bots[0].afk_shop.is_none());
    assert_eq!(l.bots[0].spare(1865), old.spare(1865) + 5);
    assert!(
        db.lock()
            .unwrap()
            .load_active_afk_trade_shops()
            .unwrap()
            .is_empty()
    );
    assert_eq!(l.work.line_withdrawals, 2);
}

#[test]
fn restart_between_escrow_commit_and_checkpoint_replays_only_unpriced_fills() {
    use crate::persistence::ColdAfkSellSettlement;
    use rusqlite::Connection;
    let (_tmp, db, mut live, _) = new_hunter();
    open(&mut live, &db, 1, &[(1864, 10, 100)]);
    let other = make_bot_with_class(
        data(),
        &[],
        &db,
        48,
        "human",
        47,
        Some(45),
        1000,
        78,
        Some(9),
        None,
        None,
    )
    .unwrap();
    let idx = live.bots.len();
    live.add_bot(other);
    let (seller, buyer) = (live.bots[0].id, live.bots[idx].id);
    let shop = live.bots[0].afk_shop.as_ref().unwrap();
    let line = shop.lines[0].id;
    let fill = |revision: u64| ColdAfkSellSettlement {
        shop_id: shop.shop_id,
        owner_id: seller,
        buyer_id: buyer,
        line_id: line,
        new_count: 10 - revision as i64,
        adena: 100,
        expected_revision: revision,
        buyer_adena_snapshot: None,
        seller_adena_snapshot: None,
        now_ms: 1100 + revision as i64,
    };
    let mut db = db.lock().unwrap();
    db.upsert_bot_life_states(&[bot_life_row(&live.bots[idx], 1000)])
        .unwrap();
    let c = Connection::open(db.db_path()).unwrap();
    let wallet = |id: i64| {
        c.query_row(
            "SELECT adena FROM bot_life_state WHERE characterId=?1",
            [id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    let before = (wallet(seller), wallet(buyer));
    c.execute_batch(
        "CREATE TRIGGER fail_receipt BEFORE INSERT ON bot_market_pending
        BEGIN SELECT RAISE(ABORT,'simulated disk error'); END;",
    )
    .unwrap();
    assert!(db.settle_cold_bot_afk_sell_line(&fill(1)).is_err());
    assert_eq!((wallet(seller), wallet(buyer)), before);
    assert_eq!(db.load_active_afk_trade_shops().unwrap()[0].revision, 1);
    assert!(db.pending_market_sales().unwrap().is_empty());
    c.execute_batch("DROP TRIGGER fail_receipt").unwrap();
    assert_eq!(
        db.settle_cold_bot_afk_sell_line(&fill(1)).unwrap(),
        Some((2, false))
    );
    assert_eq!(db.settle_cold_bot_afk_sell_line(&fill(1)).unwrap(), None);
    let read = |db: &WorldStore| {
        let mut l = LivingWorld::default();
        l.prepare_price_data(data(), RateProfile::default(), 3000);
        l.add_bot(live.bots[0].clone());
        l.add_bot(live.bots[idx].clone());
        l.load_market_history(db);
        l
    };
    let once = read(&db);
    assert_eq!(once.market_counters.item_deals(1864).prices, vec![100.]);
    let batch = once.market_changes();
    assert_eq!(batch.own.len(), 2);
    assert_eq!(batch.confirmed, vec![(line, 2)]);
    assert_eq!(
        db.settle_cold_bot_afk_sell_line(&fill(2)).unwrap(),
        Some((3, false))
    );
    // A late checkpoint of sale #1 cannot consume sale #2.
    db.commit_bot_reports(&[], &[], &[], &[], &batch).unwrap();
    assert_eq!(db.pending_market_sales().unwrap().len(), 1);
    let twice = read(&db);
    assert_eq!(
        twice.market_counters.item_deals(1864).prices,
        vec![100., 100.]
    );
    let batch = twice.market_changes();
    assert_eq!(batch.confirmed, vec![(line, 3)]);
    assert_eq!(batch.own.iter().filter(|x| x.2 == 2).count(), 2);
    db.commit_bot_reports(&[], &[], &[], &[], &batch).unwrap();
    assert!(db.pending_market_sales().unwrap().is_empty());
    let after = read(&db);
    assert!(after.market_changes().empty());
    assert_eq!(after.market_counters.item_deals(1864).deals, 2);
    assert_eq!(
        (wallet(seller), wallet(buyer)),
        (before.0 + 200, before.1 - 200)
    );
}
