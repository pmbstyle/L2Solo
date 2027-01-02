use super::*;
use crate::persistence::EquipStateChange;

#[test]
fn a_counter_cannot_sell_the_very_object_the_equipment_writer_is_putting_on() {
    let (_d, store, mut l, q) = new_hunter();
    l.bots[0].phase = "cold".into();
    l.service_hunters(data(), 2000);
    let b = &mut l.bots[0];
    let id = b.id;
    let due = b.errand.as_ref().unwrap().due;
    let helmet = 43;
    let extra = store
        .lock()
        .unwrap()
        .add_item(
            id,
            AddItemSpec {
                self_id: helmet,
                name: data().item_wire[&helmet].name.clone(),
                amount: 1,
                enchant: 0,
                slot: 6,
                stackable: false,
            },
        )
        .unwrap()
        .into_iter()
        .find(|r| r.self_id == helmet && !r.equipped)
        .unwrap();
    let object = extra.id;
    b.apply_receipt(extra);
    b.profile.as_mut().unwrap().max_load = 1.;
    let mut control = b.clone();
    l.suppliers
        .clearance
        .sell(data(), &mut control, &mut BotWork::default());
    assert_eq!(
        control.spare(helmet),
        0,
        "seller must actually want to clear this copy"
    );
    let items = &b.profile.as_ref().unwrap().kit.items;
    let mut changes: Vec<_> = items
        .iter()
        .filter(|r| r.slot == 6 && r.equipped)
        .map(|r| EquipStateChange {
            item_id: r.id,
            equipped: false,
            slot: 0,
        })
        .collect();
    changes.push(EquipStateChange {
        item_id: object,
        equipped: true,
        slot: 6,
    });
    let order = KitOrder::equip(id, items, changes);
    let (tx, rx) = std::sync::mpsc::channel();
    l.persist_tx = Some(tx);
    l.queue_gear(vec![order]).unwrap();
    let waiting = |l: &mut LivingWorld, t| {
        l.service_hunters(data(), t);
        assert_eq!(l.work.npc_sales, 0);
        assert_eq!(l.bots[0].spare(helmet), 1);
        assert_eq!(l.bots[0].spare(q.id), 0);
        assert_eq!(l.bots[0].errand.as_ref().unwrap().due, due);
    };
    waiting(&mut l, due);
    let PersistCmd::Save(batch) = rx.try_recv().unwrap() else {
        panic!("gear write")
    };
    batch.execute(&store);
    waiting(&mut l, due + 500);
    l.finish_checkpoint(true);
    assert_eq!(l.work.gear_upgrades, 1);
    waiting(&mut l, due + 1000);
    let mut db = store.lock().unwrap();
    l.reload_committed_kits(data(), &mut db);
    assert!(!l.changing_kit(id));
    l.service_hunters(data(), due + 1500);
    assert!(l.bots[0].spare(q.id) > 0);
    let rows = l.snapshot_rows(&l.bots, due + 2000);
    l.commit_snapshot(&mut db, &rows, &[]).unwrap();
    assert!(
        db.load_items(id)
            .unwrap()
            .iter()
            .any(|i| i.id == object && i.equipped)
    );
}

#[test]
fn a_crystal_bid_cannot_take_the_hunters_second_black_ore_earring() {
    let (_dir, store, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.level = 54;
    let mut db = store.lock().unwrap();
    let mut copies = db
        .add_item(
            b.id,
            AddItemSpec {
                self_id: 864,
                name: data().item_wire[&864].name.clone(),
                slot: 1,
                amount: 3,
                enchant: 0,
                stackable: false,
            },
        )
        .unwrap();
    copies.retain(|row| row.self_id == 864);
    assert_eq!(copies.len(), 3);
    let scrap = |b: &BotState| demand::source(data(), b, 864, production::Input::Recycle(1460));
    let mut kit = b.profile.as_ref().unwrap().kit.clone();
    kit.items
        .retain(|r| !r.equipped || !matches!(r.slot, 1 | 2));
    kit.items.extend(copies.clone());
    profile::refresh(b, data(), kit, &[], false);
    assert_eq!(scrap(b), None);
    for slot in 1..=2 {
        let index = slot as usize - 1;
        let row = b
            .profile
            .as_mut()
            .unwrap()
            .kit
            .items
            .iter_mut()
            .find(|row| row.id == copies[index].id)
            .unwrap();
        row.equipped = true;
        row.slot = slot;
        if slot == 1 {
            assert_eq!(scrap(b), None);
        }
    }
    let spare = copies[2].id;
    assert_eq!(scrap(b), Some((spare, 1)));
    b.commissions.push((864, Some(spare)));
    assert_eq!(scrap(b), None);
}
