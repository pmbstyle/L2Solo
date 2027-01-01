use super::*;
use crate::data_loader::ClanHallDef;
use crate::persistence::ClanHallRow;
use l2_clan_core::residence::{Functions, Valuation};

const DAY: i64 = 86400;
const START: i64 = 1_800_000_000;
fn lot() -> (ClanHallDef, ClanHallRow) {
    (
        ClanHallDef {
            auctionable: true,
            id: 22,
            name: "Moonstone".into(),
            town: "Gludin".into(),
            grade: 2,
            minimum_bid: 1_000_000,
            weekly_rent: 100_000,
            spawn: (0, 0, 0),
            bounds: None,
            manager_ids: vec![],
            doorman_ids: vec![],
        },
        ClanHallRow {
            hall_id: 22,
            state: 1,
            round: 4,
            auction_end_at: START + DAY,
            minimum_bid: 1_000_000,
            ..Default::default()
        },
    )
}
fn valuation() -> Valuation {
    Valuation {
        minimum: 1_000_000,
        reserve: 400_000,
        value_hours: 1.1,
        income_per_hour: 1_000_000.,
    }
}

fn fund(db: &Mutex<WorldStore>, clan: i64, amount: i64) {
    db.lock().unwrap().conn_execute_for_test(&format!(
        "INSERT INTO clan_warehouse_items(clanId,selfId,amount) VALUES({clan},57,{amount})"
    ));
}
#[test]
fn rejected_and_cancelled_bids_return_to_the_original_clan_even_after_reopen() {
    let (dir, db, w, l) = setup(2, 1);
    let o = l.clans[0].account();
    let (_, h) = lot();
    let now = START * 1000;
    fund(&db, o.clan, 2_000_000);
    {
        let mut st = db.lock().unwrap();
        st.upsert_clan_hall(&h).unwrap();
        assert_eq!(
            st.plan_bot_hall_bid(o, &h, valuation(), now).unwrap(),
            1_100_000
        );
        assert!(
            st.plan_bot_hall_bid(o, &h, valuation(), now + 1000)
                .is_err()
        );
        assert!(
            st.place_clan_hall_bid_atomic(&h, o.clan, o.leader, 1_200_000, 1_100_000, START + 2)
                .is_err()
        );
    }
    assert_eq!(cash(&db), 900_000);
    drop(db);
    let mut st = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
    st.set_world_data(w);
    assert!(st.clan_hall_bids(22)[0].from_warehouse);
    st.conn_execute_for_test("UPDATE clan_simulation_clans SET mode='manual'");
    st.cancel_clan_hall_bid_atomic(22, o.clan, o.leader, |n| n * 9 / 10)
        .unwrap()
        .unwrap();
    let db = Mutex::new(st);
    assert_eq!(cash(&db), 1_890_000);
    {
        let mut st = db.lock().unwrap();
        assert!(
            st.cancel_clan_hall_bid_atomic(22, o.clan, o.leader, |n| n)
                .unwrap()
                .is_none()
        );
        st.conn_execute_for_test("UPDATE clan_simulation_clans SET mode='autonomous'");
        st.plan_bot_hall_bid(o, &h, valuation(), now + 3000)
            .unwrap();
        st.settle_clan_hall_auction_atomic(22, None, &h, 0, 0, false)
            .unwrap();
        st.settle_clan_hall_auction_atomic(22, None, &h, 0, 0, false)
            .unwrap();
    }
    assert_eq!(cash(&db), 1_890_000);
    assert_eq!(
        total(
            &db,
            "SELECT SUM(amount) FROM clan_warehouse_ledger WHERE operation='hall_refund'"
        ),
        2_090_000
    );
    assert_eq!(total(&db, "SELECT adena FROM bot_life_state"), 1_000_000);
}

#[test]
fn saving_and_escrow_preserve_quest_and_reserved_funds_across_round_changes() {
    let (_dir, db, _w, l) = setup(2, 1);
    let o = l.clans[0].account();
    let (_, mut h) = lot();
    fund(&db, o.clan, 2_000_000);
    let now = START * 1000;
    {
        let mut st = db.lock().unwrap();
        st.upsert_clan_hall(&h).unwrap();
        st.conn_execute_for_test("UPDATE clan_warehouse_items SET reservedAmount=700000");
        assert_eq!(st.plan_bot_hall_bid(o, &h, valuation(), now).unwrap(), 0);
        st.conn_execute_for_test("UPDATE clan_simulation_clans SET stateJson=json_set(stateJson,'$.goal.type','item','$.goal.plan.market.price',500000)");
        st.conn_execute_for_test("UPDATE clan_warehouse_items SET reservedAmount=150000");
        assert_eq!(
            st.plan_bot_hall_bid(o, &h, valuation(), now + 1000)
                .unwrap(),
            0
        );
        assert!(
            st.plan_bot_hall_bid(o, &h, valuation(), h.auction_end_at * 1000)
                .is_err()
        );
        let stale = h.clone();
        h.round += 1;
        st.upsert_clan_hall(&h).unwrap();
        assert!(
            st.plan_bot_hall_bid(o, &stale, valuation(), now + 2000)
                .is_err()
        );
        st.conn_execute_for_test("UPDATE clan_warehouse_items SET reservedAmount=100000");
        assert_eq!(
            st.plan_bot_hall_bid(o, &h, valuation(), now + 3000)
                .unwrap(),
            1_000_000
        );
    }
    assert_eq!(cash(&db), 1_000_000);
    assert_eq!(
        total(&db, "SELECT reservedAmount FROM clan_warehouse_items"),
        100_000
    );
}

#[test]
fn daily_catchup_one_upgrade_per_pass_downgrade_and_repossession() {
    let (_dir, db, _w, l) = setup(2, 1);
    let o = l.clans[0].account();
    let (def, mut h) = lot();
    fund(&db, o.clan, 4_000_000);
    let mut st = db.lock().unwrap();
    st.upsert_clan_hall(&h).unwrap();
    st.plan_bot_hall_bid(o, &h, valuation(), START * 1000)
        .unwrap();
    h.owner_clan_id = o.clan;
    h.state = 0;
    h.rent_due_at = START;
    h.service_due_at = START + DAY;
    h.auction_end_at = 0;
    st.settle_clan_hall_auction_atomic(22, Some((o.clan, 1_100_000)), &h, 0, 0, false)
        .unwrap();
    let bill = |st: &mut WorldStore, h: &ClanHallRow, day| {
        st.bill_bot_hall(h, &def, (START + day * DAY) * 1000)
            .unwrap()
            .unwrap()
    };
    h = bill(&mut st, &h, 0);
    assert_eq!(h.rent_due_at, START + 7 * DAY);
    let want = Functions::desired(2, 60., true);
    for count in 1..=3 {
        h = st
            .upgrade_bot_hall(o, &h, &def, want, START * 1000 + count)
            .unwrap()
            .unwrap();
        assert_eq!(h.support_level, 5);
        assert_eq!(h.hp_level > 0, count >= 2);
        assert_eq!(h.mp_level > 0, count >= 3);
    }
    assert_eq!(h.functions(), want);
    h = bill(&mut st, &h, 4);
    assert_eq!(h.service_due_at, START + 5 * DAY);
    drop(st);
    assert_eq!(cash(&db), 2_800_000 - 5 * want.daily());
    let mut st = db.lock().unwrap();
    st.conn_execute_for_test("UPDATE clan_warehouse_items SET amount=200000");
    h = bill(&mut st, &h, 5);
    assert_eq!(h.functions(), Functions::default());
    assert_eq!(h.owner_clan_id, o.clan);
    st.conn_execute_for_test("UPDATE clan_warehouse_items SET amount=90000");
    h = bill(&mut st, &h, 7);
    assert_eq!(h.next_rent_retry_at, START + 8 * DAY);
    assert_eq!(h.owner_clan_id, o.clan);
    h = bill(&mut st, &h, 14);
    assert_eq!((h.owner_clan_id, h.state, h.round), (0, 1, 5));
    drop(st);
    assert_eq!(cash(&db), 90_000);
    assert_eq!(total(&db, "SELECT adena FROM bot_life_state"), 1_000_000);
}

#[test]
fn first_rent_and_all_three_activations_leave_two_weeks_at_the_bid_limit() {
    let (_dir, db, _w, mut l) = setup(2, 1);
    let o = l.clans[0].account();
    l.bots[0].level = 55;
    l.bots[0].class_id = 14;
    let (def, mut h) = lot();
    let goal = Functions::desired(def.grade, 55., true);
    let budget = h.minimum_bid + goal.purchase_reserve(def.weekly_rent);
    let mut w = LoadedWorldData::minimal_builtin();
    w.clan_halls.push(def.clone());
    fund(&db, o.clan, budget - 1);
    db.lock().unwrap().upsert_clan_hall(&h).unwrap();
    l.plan_halls(&w, &mut db.lock().unwrap(), 78, START * 1000);
    assert_eq!(l.work.hall_bids, 0);
    fund(&db, o.clan, 1);
    let mut st = db.lock().unwrap();
    l.plan_halls(&w, &mut st, 78, START * 1000 + 1000);
    let bid = st.clan_hall_bids(h.hall_id).pop().unwrap();
    assert_eq!(bid.amount, h.minimum_bid);
    h.owner_clan_id = o.clan;
    h.state = 0;
    h.rent_due_at = START + DAY;
    h.service_due_at = START + 2 * DAY;
    h.auction_end_at = 0;
    st.settle_clan_hall_auction_atomic(h.hall_id, Some((o.clan, bid.amount)), &h, 0, 0, false)
        .unwrap();
    st.bill_bot_hall(&h, &def, (START + DAY) * 1000)
        .unwrap()
        .unwrap();
    for count in 1..=3 {
        let changed = l.plan_halls(&w, &mut st, 78, (START + DAY + count * 60) * 1000);
        assert_eq!(changed.len(), 1);
    }
    assert_eq!(st.clan_hall_by_id(h.hall_id).unwrap().functions(), goal);
    drop(st);
    assert_eq!(cash(&db), goal.reserve(def.weekly_rent));
}
