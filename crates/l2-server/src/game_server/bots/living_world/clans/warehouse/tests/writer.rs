use super::*;
use crate::persistence::AddItemSpec;
use std::sync::mpsc::{Receiver, channel};

fn loot(n: i64) -> AddItemSpec {
    AddItemSpec {
        self_id: 1864,
        name: "Stem".into(),
        amount: n,
        stackable: true,
        slot: 0,
        enchant: 0,
    }
}

fn pending() -> (Rig, Receiver<PersistCmd>) {
    let mut r = Rig::new(2);
    r.offer();
    let (tx, rx) = channel();
    r.l.persist_tx = Some(tx);
    r.l.next_persist_ms = 60_000;
    r.l.bots[0].bag.push(loot(7));
    r.tick(2000);
    assert!(r.l.changing_kit(r.id(0)) && r.l.changing_kit(r.id(1)));
    assert_eq!(r.l.work.clan_gear_exchanges, 0);
    assert_eq!(r.worn(1, 6), (44, 1));
    assert_eq!(r.l.bots[0].adena, 1_000_000);
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    assert!(r.l.finance.warehouse.receipts.is_empty());
    (r, rx)
}

fn commit(r: &mut Rig, rx: &Receiver<PersistCmd>) {
    let PersistCmd::Save(batch) = rx.try_recv().unwrap() else {
        panic!("one ordered transfer")
    };
    r.tick(3000);
    assert!(rx.try_recv().is_err());
    r.l.bots[0].bag.push(loot(3));
    r.l.bots[0].adena += 21;
    batch.execute(&r.db);
    // The database can be ahead of the simulation by one receipt.
    assert_eq!(r.l.work.clan_gear_exchanges, 0);
    assert_eq!(r.l.bots[0].adena, 1_000_021);
    r.l.finish_checkpoint(false);
    r.l.finish_checkpoint(false);
    assert!(r.l.changing_kit(r.id(0)) && r.l.changing_kit(r.id(1)));
    r.l.reload_committed_kits(&r.w, &mut r.db.lock().unwrap());
    assert!(!r.l.changing_kit(r.id(0)) && !r.l.changing_kit(r.id(1)));
    assert_eq!(r.l.bots[0].spare(1864), 10);
    assert_eq!(r.l.work.checkpoint_failures, 0);
}

#[test]
fn pays_and_publishes_once_after_commit_preserving_intervening_earnings_and_loot() {
    let (mut r, rx) = pending();
    commit(&mut r, &rx);
    assert_eq!(r.worn(1, 6), (45, 0));
    assert_eq!(r.l.bots[0].spare(45), 0);
    assert_eq!(r.l.work.clan_gear_exchanges, 1);
    assert_eq!(r.l.finance.warehouse.receipts.len(), 1);
    assert_eq!(
        r.l.bots[1].extra_stats["lastClanWarehouseTransfer"]["selfId"],
        45
    );
    let paid = r.l.work.clan_gear_paid as i64;
    assert!(paid > 0);
    assert_eq!(r.l.bots[0].adena, 1_000_021 + paid);
    assert_eq!(r.stored(57), 100_000 - paid);
    assert_eq!(
        r.value("SELECT SUM(amount) FROM items WHERE selfId=1864"),
        7
    );
    assert_eq!(r.l.bots[0].bag.edits[0].amount, 3);
    assert_eq!(r.l.work.checkpoint_batches, 0);
    // New stock cannot starve the normal persistence queue.
    let reviews = r.l.work.clan_gear_reviews;
    r.tick(4000);
    assert_eq!(r.l.work.clan_gear_reviews, reviews);
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_failed_transfer_does_not_consume_the_in_flight_or_new_delta() {
    let (mut r, rx) = pending();
    r.sql
        .execute_batch(
            "CREATE TRIGGER reject_withdraw BEFORE INSERT ON clan_warehouse_ledger
        WHEN NEW.operation='withdraw' BEGIN SELECT RAISE(ABORT,'reject after payment'); END;",
        )
        .unwrap();
    commit(&mut r, &rx);
    assert_eq!(r.l.work.clan_write_failures, 1);
    assert_eq!(r.l.work.clan_gear_exchanges, 0);
    assert!(r.l.finance.warehouse.receipts.is_empty());
    assert!(
        !r.l.bots[1]
            .extra_stats
            .contains_key("lastClanWarehouseTransfer")
    );
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    assert_eq!(r.value("SELECT COUNT(*) FROM items WHERE selfId=1864"), 0);
    assert_eq!(r.l.bots[0].bag.edits[0].amount, 10);
    assert_eq!(r.l.bots[0].spare(45), 1);
    assert_eq!(r.worn(1, 6), (44, 1));
    assert_eq!(r.stored(57), 100_000);
    assert_eq!(r.l.bots[0].adena, 1_000_021);
}

#[test]
fn one_ordered_page_serves_several_ticks_but_cannot_steal_a_new_deposit() {
    let mut r = Rig::new(1);
    // The only wearer is busy during the first two inspections.
    // The third offer stays on the page until a later review.
    r.put(881, 0, 1, 0);
    r.put(881, 0, 1, 0);
    let id = r.id(0);
    r.l.protect_trades(std::iter::once(id));
    let pending = r.put(881, 0, 1, 0);
    r.put(881, 0, 1, 0);
    r.refresh();
    r.tick(1000);
    assert_eq!(r.l.work.clan_stock_pages, 1);
    assert_eq!(r.l.work.clan_gear_exchanges, 0);
    r.sql.execute("INSERT INTO clan_actions(clanId,actionKey,actionType) VALUES(?,'gear-deposit:'||?,'equipment')",params![r.clan,pending]).unwrap();
    r.l.protect_trades(std::iter::empty());
    r.tick(2000);
    assert_eq!(r.l.work.clan_stock_pages, 1);
    assert_eq!(r.l.work.clan_gear_exchanges, 0);
    assert_eq!(r.stored(881), 4);
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    r.tick(3000);
    assert_eq!(r.l.work.clan_stock_pages, 1);
    assert_eq!(r.l.work.clan_gear_exchanges, 1);
    assert_eq!(r.stored(881), 3);
    assert_eq!(
        r.value("SELECT MAX(id) FROM clan_warehouse_items WHERE selfId=881"),
        pending
    );
}
