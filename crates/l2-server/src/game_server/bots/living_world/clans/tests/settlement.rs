use super::*;
use std::sync::mpsc::{Receiver, channel};

fn pending(l: &mut LivingWorld) -> Receiver<PersistCmd> {
    let (tx, rx) = channel();
    l.persist_tx = Some(tx);
    l.next_persist_ms = i64::MAX;
    rx
}

fn flush(rx: &Receiver<PersistCmd>, db: &Mutex<WorldStore>, l: &mut LivingWorld) {
    let PersistCmd::Save(work) = rx.try_recv().unwrap() else {
        panic!()
    };
    work.execute(db);
    l.finish_checkpoint(true);
    assert!(l.receipt.is_none());
}

#[test]
fn inflight_payment_rebases_new_earnings_and_bag_then_yields_to_a_trade() {
    let (_guard, db, w, mut l) = setup(0, 5);
    let rx = pending(&mut l);
    let id = l.bots[0].id;
    grant(&mut l.bots[0], 1864);
    l.review_finances(&w, &db, 2000);
    assert!(l.receipt.is_some());
    assert_eq!(l.work.clan_payments, 0);
    assert_eq!(cash(&db), 0);
    assert!(l.bots[0].adena <= 825000);
    // The next drop arrives while the worker is waiting for its lock.
    l.bots[0].adena += 11234;
    grant(&mut l.bots[0], 1864);
    l.link_snapshot(id);
    assert!(!l.schedule_checkpoint(&db, 2050));
    l.run_finance_step(&w, &db, 2060);
    flush(&rx, &db, &mut l);
    assert_eq!(l.bots[0].adena, 836234);
    assert_eq!(l.bots[0].spare(1864), 2);
    assert!(!l.bots[0].bag.is_empty());
    assert_eq!(l.work.clan_payments, 4);
    assert_eq!(cash(&db), 650000);
    assert_eq!(
        total(&db, "SELECT SUM(amount) FROM items WHERE selfId=1864"),
        1
    );
    assert!(l.atomic_rows.contains_key(&id));
    l.run_finance_step(&w, &db, 2100);
    assert!(l.receipt.is_none());
    assert!(l.schedule_checkpoint(&db, 2100));
    flush(&rx, &db, &mut l);
    assert!(!l.atomic_rows.contains_key(&id));
    assert!(l.bots[0].bag.is_empty());
    assert_eq!(
        total(&db, "SELECT SUM(amount) FROM items WHERE selfId=1864"),
        2
    );
    assert_eq!(
        total(
            &db,
            &format!("SELECT adena FROM bot_life_state WHERE characterId={id}")
        ),
        836234
    );
    l.run_finance_step(&w, &db, 2200);
    flush(&rx, &db, &mut l);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM bot_clan_dues"), 5);
    assert_eq!(cash(&db), 650000);
    l.bots[0].sp = 30000;
    l.run_finance_step(&w, &db, 2300);
    assert_eq!(l.clans[0].level, 0);
    flush(&rx, &db, &mut l);
    assert_eq!(l.clans[0].level, 1);
    assert_eq!(cash(&db), 0);
    assert_eq!(l.work.clan_write_failures, 0);
}

#[test]
fn member_departure_before_payment_restores_full_reserve_and_retries_once() {
    let (_guard, db, w, mut l) = setup(0, 2);
    let rx = pending(&mut l);
    let id = l.bots[1].id;
    grant(&mut l.bots[0], 1864);
    l.review_finances(&w, &db, 2000);
    db.lock()
        .unwrap()
        .conn_execute_for_test(&format!("UPDATE characters SET clanId=0 WHERE id={id}"));
    l.bots[1].adena += 500;
    flush(&rx, &db, &mut l);
    assert_eq!(l.bots[0].adena, 1000000);
    assert_eq!(l.bots[1].adena, 1000500);
    assert_eq!(l.work.clan_refusals, 1);
    assert_eq!(l.work.clan_write_failures, 0);
    assert_eq!(cash(&db), 0);
    assert_eq!(l.bots[0].spare(1864), 1);
    assert_eq!(
        total(&db, "SELECT COUNT(*) FROM items WHERE selfId=1864"),
        0
    );
    db.lock()
        .unwrap()
        .add_clan_members_batch(l.clans[0].id, &[id])
        .unwrap();
    l.run_finance_step(&w, &db, 2150);
    flush(&rx, &db, &mut l);
    assert_eq!(l.work.clan_payments, 2);
    assert_eq!(
        total(&db, "SELECT SUM(amount) FROM items WHERE selfId=1864"),
        1
    );
    assert_eq!(cash(&db) + l.bots[0].adena + l.bots[1].adena, 2000500);
    let balance = cash(&db);
    // Replaying the same hour, including after a simulated restart, is idempotent.
    l.finance = Default::default();
    l.review_finances(&w, &db, 2400);
    flush(&rx, &db, &mut l);
    assert_eq!(cash(&db), balance);
    assert_eq!(l.work.clan_payments, 2);
}

#[test]
fn lost_worker_before_or_after_queueing_leaves_no_wallet_reserved() {
    for after in [false, true] {
        let (_g, db, w, mut l) = setup(0, 1);
        let rx = pending(&mut l);
        if after {
            l.review_finances(&w, &db, 2000);
            drop(rx);
            l.finish_checkpoint(true);
        } else {
            drop(rx);
            l.review_finances(&w, &db, 2000);
        }
        assert!(l.persist_tx.is_none() && l.receipt.is_none());
        assert_eq!(l.bots[0].adena, 1000000);
        assert_eq!(cash(&db), 0);
        l.review_finances(&w, &db, 2200);
        assert_eq!(l.bots[0].adena, 825000);
        assert_eq!(cash(&db), 175000);
    }
}

#[test]
fn a_late_proof_receipt_only_spends_the_queued_sp_and_one_mark() {
    let (_g, db, w, mut l) = setup(2, 2);
    let leader = l.bots[0].id;
    let rx = pending(&mut l);
    l.bots[0].sp = 500_001;
    grant(&mut l.bots[0], 1419);
    grant(&mut l.bots[0], 1864);
    assert!(!l.promote_clan(&mut db.lock().unwrap(), 0, 2000).unwrap());
    assert!(l.changing_kit(leader));
    assert_eq!(l.clans[0].level, 2);
    assert_eq!(l.bots[0].sp, 500_001);
    assert_eq!(l.bots[0].spare(1419), 1);
    l.bots[0].sp += 99;
    grant(&mut l.bots[0], 1419);
    grant(&mut l.bots[0], 1864);
    flush(&rx, &db, &mut l);
    assert_eq!(l.clans[0].level, 3);
    assert_eq!(l.bots[0].sp, 100);
    assert_eq!(l.bots[0].spare(1419), 1);
    assert_eq!(l.bots[0].spare(1864), 2);
    assert!(!l.changing_kit(leader));
    assert_eq!(l.work.clan_proofs, 1);
    assert_eq!(l.work.clan_promotions, 1);
    assert_eq!(
        total(&db, "SELECT count(*) FROM items WHERE selfId=1419"),
        0
    );
    l.persist_tx = None;
    l.save_on_close(&w, &db, 3000);
    assert_eq!(
        total(&db, "SELECT sum(amount) FROM items WHERE selfId=1419"),
        1
    );
    assert_eq!(
        total(&db, "SELECT sum(amount) FROM items WHERE selfId=1864"),
        2
    );
    assert_eq!(db.lock().unwrap().character_by_id(leader).unwrap().sp, 100);
}

#[test]
fn an_inflight_clan_proof_rechecks_the_player_mandate_before_debit() {
    let (_g, db, _w, mut l) = setup(2, 2);
    let rx = pending(&mut l);
    l.bots[0].sp = 600_000;
    grant(&mut l.bots[0], 1419);
    l.promote_clan(&mut db.lock().unwrap(), 0, 2000).unwrap();
    assert!(l.receipt.is_some());
    db.lock().unwrap().conn_execute_for_test(&format!(
        "INSERT OR REPLACE INTO clan_simulation_clans(clanId,createdAt,updatedAt,mode) VALUES({},1,1,'manual')",
        l.clans[0].id));
    flush(&rx, &db, &mut l);
    assert_eq!(l.bots[0].sp, 600_000);
    assert_eq!(l.bots[0].spare(1419), 1);
    assert_eq!(l.work.clan_refusals, 1);
    assert_eq!(l.clans[0].level, 2);
    assert_eq!(total(&db, "SELECT level FROM clans"), 2);
    assert_eq!(
        total(&db, "SELECT count(*) FROM items WHERE selfId=1419"),
        0
    );
    assert!(!l.changing_kit(l.bots[0].id));
}

#[test]
fn a_members_mark_reaches_the_warehouse_before_a_leader_can_spend_it() {
    let (_g, db, _w, mut l) = setup(2, 2);
    let rx = pending(&mut l);
    l.bots[0].sp = 500_024;
    grant(&mut l.bots[1], 1419);
    l.promote_clan(&mut db.lock().unwrap(), 0, 2000).unwrap();
    assert!(l.changing_kit(l.bots[1].id));
    grant(&mut l.bots[1], 1419);
    flush(&rx, &db, &mut l);
    assert_eq!(l.bots[1].spare(1419), 1);
    assert_eq!(l.work.clan_marks_deposited, 1);
    assert_eq!(l.clans[0].level, 2);
    assert_eq!(
        total(
            &db,
            "SELECT sum(amount) FROM clan_warehouse_items WHERE selfId=1419"
        ),
        1
    );
    l.promote_clan(&mut db.lock().unwrap(), 0, 3000).unwrap();
    flush(&rx, &db, &mut l);
    assert_eq!(l.work.clan_marks_deposited, 1);
    assert_eq!(l.bots[1].spare(1419), 1);
    assert_eq!(l.bots[0].sp, 24);
    assert_eq!(l.clans[0].level, 3);
    assert_eq!(
        total(
            &db,
            "SELECT coalesce(sum(amount),0) FROM clan_warehouse_items WHERE selfId=1419"
        ),
        0
    );
}

#[test]
fn the_trial_writer_only_consumes_a_bag_when_the_trial_promotes() {
    let (_g, db, w, mut l) = setup(3, 4);
    for b in &mut l.bots {
        b.level = 60;
    }
    l.bots[0].sp = 1_400_010;
    l.save_on_close(&w, &db, 1500);
    let rx = pending(&mut l);
    grant(&mut l.bots[0], 1864);
    l.promote_clan(&mut db.lock().unwrap(), 0, 2000).unwrap();
    flush(&rx, &db, &mut l);
    assert_eq!(l.clans[0].level, 3);
    assert_eq!(l.bots[0].spare(1864), 1);
    assert!(!l.bots[0].bag.is_empty());
    assert_eq!(
        total(&db, "SELECT count(*) FROM items WHERE selfId=1864"),
        0
    );
    l.promote_clan(&mut db.lock().unwrap(), 0, 302000).unwrap();
    l.bots[0].sp += 13;
    flush(&rx, &db, &mut l);
    assert_eq!(l.bots[0].sp, 23);
    assert_eq!(l.bots[0].spare(1864), 1);
    assert!(l.bots[0].bag.is_empty());
    assert_eq!(
        total(&db, "SELECT sum(amount) FROM items WHERE selfId=1864"),
        1
    );
    assert_eq!(l.clans[0].level, 4);
    assert_eq!(l.work.alliance_trials, 1);
}
