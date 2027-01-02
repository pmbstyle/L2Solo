use super::improvements::{add, weapon};
use super::*;

fn drive(rx: &std::sync::mpsc::Receiver<PersistCmd>, store: &Mutex<WorldStore>) {
    let PersistCmd::Save(batch) = rx.try_recv().expect("one queued operation") else {
        panic!("unexpected persistence command")
    };
    batch.execute(store);
}

#[test]
fn ordered_roll_does_not_hold_up_the_tick_or_reuse_one_scroll_twice() {
    let (_dir, world, store, mut l) = setup(32, 1);
    let id = l.bots[0].id;
    let cfg = EnchantConfig::default();
    let (tx, rx) = std::sync::mpsc::channel();
    l.persist_tx = Some(tx);
    let mut db = store.lock().unwrap();
    let scroll = add(&mut db, &world, id, 955);
    reload(&mut l, &world, &mut db);
    let before = db.load_items(id).unwrap();
    let level = weapon(&before).enchant;
    l.improve_kits(&world, &mut db, &cfg, 4_000);
    assert!(l.receipt.is_some());
    assert_eq!(l.work.safe_enchants, 0);
    assert_eq!(db.load_items(id).unwrap(), before);
    assert_eq!(l.work.peak_us.kit_write, 0);
    // Simulate a writer that has not yet acquired the lock. Polls must
    // neither wait for it nor schedule a conflicting operation.
    l.finish_checkpoint(false);
    l.improve_kits(&world, &mut db, &cfg, 5_000);
    assert!(!l.schedule_checkpoint(&store, 5_000));
    drop(db);
    drive(&rx, &store);
    assert!(rx.try_recv().is_err());
    assert_eq!(l.work.safe_enchants, 0);
    l.finish_checkpoint(false);
    l.finish_checkpoint(false);
    assert_eq!(l.work.safe_enchants, 1);
    assert_eq!(l.work.kit_write_batches, 1);
    assert_eq!(l.work.checkpoint_batches, 0);
    let mut db = store.lock().unwrap();
    l.reload_committed_kits(&world, &mut db);
    let items = &l.bots[0].profile.as_ref().unwrap().kit.items;
    assert_eq!(l.work.kit_prefetched, 1);
    assert_eq!(weapon(items).enchant, level + 1);
    assert!(items.iter().all(|r| r.id != scroll));
    assert_eq!(*items, db.load_items(id).unwrap());
    // A constantly due snapshot must receive a turn before another roll.
    add(&mut db, &world, id, 955);
    reload(&mut l, &world, &mut db);
    l.improve_kits(&world, &mut db, &cfg, 6000);
    assert!(rx.try_recv().is_err());
    drop(db);
    assert!(l.schedule_checkpoint(&store, 6_000));
    drive(&rx, &store);
    l.finish_checkpoint(true);
    assert_eq!(l.work.checkpoint_batches, 1);
}

#[test]
fn displaced_target_cancels_the_roll_without_consuming_its_scroll() {
    let (_dir, world, store, mut l) = setup(32, 1);
    let id = l.bots[0].id;
    let (tx, rx) = std::sync::mpsc::channel();
    l.persist_tx = Some(tx);
    let mut db = store.lock().unwrap();
    let scroll = add(&mut db, &world, id, 955);
    reload(&mut l, &world, &mut db);
    let original = weapon(&db.load_items(id).unwrap()).clone();
    l.improve_kits(&world, &mut db, &EnchantConfig::default(), 4_000);
    db.apply_equip_changes(
        id,
        &[EquipStateChange {
            item_id: original.id,
            equipped: false,
            slot: 0,
        }],
    )
    .unwrap();
    let changed = db.load_items(id).unwrap();
    db.take_changed_combat_kits();
    drop(db);
    drive(&rx, &store);
    l.finish_checkpoint(true);
    assert_eq!(l.work.safe_enchants, 0);
    assert_eq!(l.work.improvement_failures, 1);
    let mut db = store.lock().unwrap();
    l.reload_committed_kits(&world, &mut db);
    assert_eq!(db.load_items(id).unwrap(), changed);
    let items = &l.bots[0].profile.as_ref().unwrap().kit.items;
    assert_eq!(*items, changed);
    assert!(items.iter().any(|i| i.id == scroll && i.amount == 1));
}

#[test]
fn wear_requires_the_reviewed_paperdoll_and_publishes_after_the_receipt() {
    let (_dir, world, store, mut l) = setup(12, 0);
    let id = l.bots[0].id;
    let mut db = store.lock().unwrap();
    let b = &mut l.bots[0];
    b.current_region = "Giran".into();
    b.adena = 1_000_000;
    let piece = upgrade(&world, &l.suppliers, b, None).unwrap();
    let object = add(&mut db, &world, id, piece.id);
    reload(&mut l, &world, &mut db);
    let (tx, rx) = std::sync::mpsc::channel();
    l.persist_tx = Some(tx);
    l.improve_kits(&world, &mut db, &EnchantConfig::default(), 4000);
    drop(db);
    drive(&rx, &store);
    let equipped = |l: &LivingWorld| {
        l.bots[0]
            .profile
            .as_ref()
            .unwrap()
            .kit
            .items
            .iter()
            .any(|r| r.id == object && r.equipped)
    };
    assert!(!equipped(&l));
    assert_eq!(l.work.gear_upgrades, 0);
    l.finish_checkpoint(true);
    l.reload_committed_kits(&world, &mut store.lock().unwrap());
    assert!(equipped(&l));
    assert_eq!(l.work.gear_upgrades, 1);
}

#[test]
fn committed_readback_expires_after_local_and_external_writes() {
    let (dir, world, store, mut l) = setup(32, 1);
    let mut db = store.lock().unwrap();
    let id = l.bots[0].id;
    reload(&mut l, &world, &mut db);
    db.prefetch_bot_kits([id]);
    let scroll = add(&mut db, &world, id, 955);
    db.invalidate_combat_kit(id);
    l.reload_committed_kits(&world, &mut db);
    let items = &l.bots[0].profile.as_ref().unwrap().kit.items;
    assert!(items.iter().any(|r| r.id == scroll));
    assert_eq!(l.work.kit_prefetched, 0);

    let weapon_id = weapon(items).id;
    db.prefetch_bot_kits([id]);
    let other = rusqlite::Connection::open(dir.path.join("world.sqlite")).unwrap();
    assert_eq!(
        other
            .execute("UPDATE items SET enchant = 7 WHERE id = ?1", [weapon_id])
            .unwrap(),
        1
    );
    db.invalidate_combat_kit(id);
    l.reload_committed_kits(&world, &mut db);
    assert_eq!(
        weapon(&l.bots[0].profile.as_ref().unwrap().kit.items).enchant,
        7
    );
    assert_eq!(l.work.kit_prefetched, 0);
}

#[test]
fn malformed_skills_preserve_the_old_kit_until_retry_and_deletions_invalidate() {
    let (dir, world, store, mut l) = setup(32, 1);
    let mut db = store.lock().unwrap();
    let id = l.bots[0].id;
    let skill = crate::persistence::NewSkillSpec {
        self_id: 99881,
        name: "readback".into(),
        passive: false,
        level: 1,
    };
    db.upsert_skills(id, &[skill]).unwrap();
    l.reload_committed_kits(&world, &mut db);
    let before = l.bots[0].profile.as_ref().unwrap().kit.clone();
    assert!(before.skills.contains(&(99881, 1, false)));
    let other = rusqlite::Connection::open(dir.path.join("world.sqlite")).unwrap();
    let set = |value: i64| {
        assert_eq!(
            other
                .execute(
                    "UPDATE skills SET level = ?1 WHERE characterId = ?2 AND selfId = 99881",
                    [value, id]
                )
                .unwrap(),
            1
        );
    };
    set(i64::MAX);
    let scroll = add(&mut db, &world, id, 955);
    db.invalidate_combat_kit(id);
    db.prefetch_bot_kits([id]);
    l.reload_committed_kits(&world, &mut db);
    let stale = &l.bots[0].profile.as_ref().unwrap().kit;
    assert_eq!(stale.items, before.items);
    assert_eq!(stale.skills, before.skills);
    assert!(l.changing_kit(id));
    assert_eq!(l.work.kit_reload_errors, 1);

    set(2);
    l.reload_committed_kits(&world, &mut db);
    let fresh = &l.bots[0].profile.as_ref().unwrap().kit;
    assert!(fresh.items.iter().any(|r| r.id == scroll));
    assert!(fresh.skills.contains(&(99881, 2, false)));
    assert!(!l.changing_kit(id));
    db.delete_skills(id, &[99881]).unwrap();
    l.reload_committed_kits(&world, &mut db);
    assert!(
        !l.bots[0]
            .profile
            .as_ref()
            .unwrap()
            .kit
            .skills
            .iter()
            .any(|s| s.0 == 99881)
    );
}

#[test]
fn rolling_writes_consume_the_committed_loadout_before_changing_the_database_revision() {
    let (_dir, world, store, mut l) = setup(32, 1);
    let id = l.bots[0].id;
    let (tx, rx) = std::sync::mpsc::channel();
    l.persist_tx = Some(tx);
    let mut db = store.lock().unwrap();
    db.set_background_checkpoint_limit().unwrap();
    add(&mut db, &world, id, 955);
    reload(&mut l, &world, &mut db);
    let level = weapon(&db.load_items(id).unwrap()).enchant;
    l.improve_kits(&world, &mut db, &EnchantConfig::default(), 4_000);
    drop(db);
    drive(&rx, &store);
    assert!(l.changing_kit(id));
    l.next_persist_ms = 4_000;
    l.review_checkpoint(&world, &store, 4_500, 1.);
    assert_eq!(l.work.kit_prefetched, 1);
    assert!(!l.changing_kit(id));
    drive(&rx, &store);
    l.finish_checkpoint(true);
    assert_eq!(
        weapon(&l.bots[0].profile.as_ref().unwrap().kit.items).enchant,
        level + 1
    );
    assert_eq!(l.work.checkpoint_batches, 1);
}
