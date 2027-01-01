use super::*;
use crate::game_server::bots::living_world::economy::trips::tests::{data, new_hunter};
use rusqlite::Connection;

fn prepare(l: &mut LivingWorld, at: i64) {
    l.prepare_price_data(
        data(),
        RateProfile {
            drop: 50.,
            spoil: 50.,
            adena: 50.,
            ..Default::default()
        },
        at,
    );
}

fn sold(l: &mut LivingWorld, price: i64, time: i64) {
    l.market_receipt(1864, price, 10, l.bots[0].id, 999, "Giran", time, 0);
}

#[test]
fn saved_prices_keep_the_last_twenty_one_deals_and_expired_demand_does_not_return() {
    let (_tmp, db, mut l, _) = new_hunter();
    prepare(&mut l, 1000);
    let owner = l.bots[0].id;
    let key = l.market_counters.counter_of(1864);
    for n in 0..32 {
        sold(&mut l, 100 + n, 2000 + n);
    }
    let row = bot_life_row(&l.bots[0], 2100);
    let mut db = db.lock().unwrap();
    let file = db.db_path().to_owned();
    l.commit_snapshot(&mut db, std::slice::from_ref(&row), &[])
        .unwrap();
    assert!(l.market_changes().empty());
    let conn = Connection::open(&file).unwrap();
    let count: i64 = conn
        .query_row("SELECT count(*) FROM bot_market_evidence", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
    let n: i64 = conn
        .query_row(
            "SELECT deals FROM bot_market_counts WHERE characterId=?1",
            [owner],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 32);
    let start = 1_000_000_000;
    let mut after = LivingWorld::default();
    prepare(&mut after, start);
    let mut reopened = WorldStore::open(&file).unwrap().0;
    after.load_market_history(&reopened);
    assert_eq!(
        after.market_counters.read_counter(key, start as f64).deals,
        32
    );
    assert_eq!(after.market_counters.flow_count(key), 32);
    assert_eq!(after.board.knowledge(&l.bots[0], key), 32);
    let item = after.market_counters.item_deals(1864);
    assert_eq!(item.deals, 32);
    assert_eq!(item.prices, (111..132).map(f64::from).collect::<Vec<_>>());
    assert!(
        after
            .board
            .demand
            .forecast(1864, Some("Giran"), start as f64)
            .is_some()
    );
    after.board.prune(start + 36_000_000);
    assert!(after.board.demand.row(1864).is_none());
    assert!(!after.market_changes().empty());
    after.commit_snapshot(&mut reopened, &[row], &[]).unwrap();
    let mut next = LivingWorld::default();
    prepare(&mut next, start + 40_000_000);
    next.load_market_history(&db);
    assert!(next.board.demand.row(1864).is_none());
    assert_eq!(next.market_counters.item_deals(1864).prices, item.prices);
}

#[test]
fn evidence_rolls_back_with_wallet_and_old_acknowledgements_leave_new_deals_dirty() {
    let (_tmp, db, mut l, _) = new_hunter();
    prepare(&mut l, 1000);
    let mut db = db.lock().unwrap();
    let other = Connection::open(db.db_path()).unwrap();
    db.upsert_bot_life_states(&[bot_life_row(&l.bots[0], 1000)])
        .unwrap();
    let owner = l.bots[0].id;
    let balance = |db: &WorldStore| {
        db.load_bot_life_states()
            .into_iter()
            .find(|r| r.character_id == owner)
            .unwrap()
            .adena
    };
    let before = balance(&db);
    l.bots[0].adena += 42;
    sold(&mut l, 70, 1200);
    let first = l.market_changes();
    assert_eq!(first.own.len(), 1);
    let row = bot_life_row(&l.bots[0], 1200);
    other
        .execute_batch(
            "CREATE TRIGGER reject_price BEFORE INSERT ON bot_market_evidence
        BEGIN SELECT RAISE(ABORT,'test'); END;",
        )
        .unwrap();
    assert!(
        l.commit_snapshot(&mut db, std::slice::from_ref(&row), &[])
            .is_err()
    );
    assert_eq!(balance(&db), before);
    assert!(db.market_history().unwrap().empty());
    assert_eq!(l.market_changes().revision, first.revision);
    other.execute_batch("DROP TRIGGER reject_price").unwrap();
    db.commit_bot_reports(std::slice::from_ref(&row), &[], &[], &[], &first)
        .unwrap();
    sold(&mut l, 90, 1300);
    l.accept_market_save(first.revision);
    assert_eq!(l.market_changes().own[0].2, 2);
    assert_eq!(db.market_history().unwrap().own[0].2, 1);
    l.commit_snapshot(&mut db, &[row], &[]).unwrap();
    assert_eq!(balance(&db), before + 42);
    assert!(l.market_changes().empty());
    let history = db.market_history().unwrap();
    assert_eq!(history.own[0].2, 2);
    l.knowledge_disabled = true;
    sold(&mut l, 100, 1400);
    assert!(l.market_changes().own.is_empty());
    assert_eq!(l.market_counters.item_deals(1864).deals, 3);
}

#[test]
fn fixed_reserves_are_demand_without_board_prices_and_enchanted_trades_the_reverse() {
    let (_tmp, db, mut l, _) = new_hunter();
    prepare(&mut l, 1000);
    let merchant = l.bots[0].id;
    let key = l.market_counters.counter_of(1864);
    let mut db = db.lock().unwrap();
    l.log_trade(
        1050,
        TradeVenue::Service("commission"),
        1864,
        "work".into(),
        "Giran".into(),
        1,
        100,
        merchant,
        "maker".into(),
        999,
        "buyer".into(),
    );
    assert!(l.market_changes().empty());
    assert!(l.board.demand.row(1864).is_none());
    assert_eq!(l.market_counters.item_deals(1864).deals, 0);
    l.fixed_receipt(1864, 4, "Giran", 1100);
    l.fixed_receipt(1864, 0, "Giran", 1200);
    assert!(l.market_changes().own.is_empty());
    let row = bot_life_row(&l.bots[0], 1300);
    l.commit_snapshot(&mut db, std::slice::from_ref(&row), &[])
        .unwrap();
    let mut restored = LivingWorld::default();
    prepare(&mut restored, 1400);
    restored.load_market_history(&db);
    assert_eq!(restored.market_counters.flow_count(key), 1);
    assert_eq!(restored.board.demand.row(1864).unwrap().towns[0].units, 4.);
    assert_eq!(restored.market_counters.read_counter(key, 1400.).deals, 0);
    assert!(restored.market_counters.item_snapshot(1864).is_none());

    l.log_trade(
        1500,
        TradeVenue::Ask(7),
        1864,
        "weapon".into(),
        "Giran".into(),
        1,
        800,
        merchant,
        "maker".into(),
        999,
        "buyer".into(),
    );
    let report = l.market_recent.last().unwrap();
    assert_eq!(report["enchant"], 7);
    assert_eq!(report["sourceType"], "afk_bot_store");
    l.commit_snapshot(&mut db, &[row], &[]).unwrap();
    let mut reopened = LivingWorld::default();
    prepare(&mut reopened, 2000);
    reopened.load_market_history(&db);
    assert_eq!(reopened.market_counters.flow_count(key), 1);
    assert_eq!(reopened.board.demand.row(1864).unwrap().deals, 1);
    assert_eq!(reopened.market_counters.item_deals(1864).prices, vec![800.]);
    assert_eq!(reopened.board.knowledge(&l.bots[0], key), 1);
}
