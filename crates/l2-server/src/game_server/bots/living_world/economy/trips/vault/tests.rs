use super::super::tests::{data, new_hunter};
use super::*;
use crate::game_server::tests::TempDirGuard;

const PART: u32 = 4049;
fn loaded() -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld, i64) {
    let (tmp, db, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.adena = 1_000_000;
    b.phase = "cold".into();
    let (_, load, _, max) = b.inventory_limits(data()).unwrap();
    let wire = &data().item_wire[&PART];
    let units = ((max * 0.49 - load) / wire.mass).ceil() as i64;
    assert!(units > 0);
    let item = db
        .lock()
        .unwrap()
        .add_item(
            b.id,
            AddItemSpec {
                self_id: PART,
                name: wire.name.clone(),
                stackable: true,
                slot: 0,
                amount: units,
                enchant: 0,
            },
        )
        .unwrap()
        .remove(0);
    b.apply_receipt(item);
    assert!(l.suppliers.keepers.materials.contains_key(&PART));
    assert!(!l.suppliers.keepers.materials.contains_key(&1458));
    assert!(!l.suppliers.keepers.materials.contains_key(&1419));
    (tmp, db, l, units)
}

#[test]
fn materials_pay_once_only_after_arrival_and_survive_rollback_restart_and_partial_withdrawal() {
    let (_tmp, store, mut l, n) = loaded();
    let b = &mut l.bots[0];
    let id = b.id;
    let k = &l.suppliers.keepers;
    let (npc, where_to) = k.nearest(b).unwrap();
    assert!(is_warehouse_npc_talk(
        npc,
        &data().npc_templates[&npc].title
    ));
    (b.loc_x, b.loc_y, b.loc_z) = (where_to.0 + 5000, where_to.1, where_to.2);
    assert!(start(data(), &l.suppliers, b, &mut l.work, 2000));
    let purse = b.adena;
    assert_eq!(b.spare(PART), n);
    assert_eq!(storage::available(b, PART), 0);
    let due = b.errand.as_ref().unwrap().due + 1000;
    l.service_hunters(data(), due);
    let b = &mut l.bots[0];
    assert_eq!(b.spare(PART), 0);
    assert_eq!(storage::available(b, PART), n);
    assert_eq!(b.adena, purse - FEE);
    assert_eq!(l.work.stored_shots, 0);
    assert_eq!(l.work.vault_visits, 1);
    let rows = l.snapshot_rows(&l.bots, due);
    {
        let mut db = store.lock().unwrap();
        l.bots[0].bag.edits.push(AddItemSpec {
            name: String::new(),
            self_id: 999999,
            stackable: true,
            slot: 0,
            enchant: 0,
            amount: -1,
        });
        assert!(l.commit_snapshot(&mut db, &rows, &[]).is_err());
        assert!(db.fetch_character_warehouse_items(id).unwrap().is_empty());
        l.bots[0].bag.edits.pop();
        l.commit_snapshot(&mut db, &rows, &[]).unwrap();
    }
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.enabled = true;
    cfg.bot_population.max_bots = 1;
    let mut l = LivingWorld::default();
    l.initialize(data(), &cfg, &store, due);
    let b = &mut l.bots[0];
    assert_eq!(b.adena, purse - FEE);
    assert_eq!(storage::available(b, PART), n);
    assert_eq!(b.spare(PART), 0);
    assert!(!storage::move_stack(data(), b, PART, -n - 1, &mut l.work));
    assert!(storage::move_stack(data(), b, PART, -5, &mut l.work));
    assert_eq!(l.work.retrieved_materials, 5);
    assert_eq!(storage::available(b, PART), n - 5);
    assert_eq!(b.spare(PART), 5);
    let rows = l.snapshot_rows(&l.bots, due + 1000);
    let mut db = store.lock().unwrap();
    l.commit_snapshot(&mut db, &rows, &[]).unwrap();
    assert_eq!(db.bot_storage().unwrap()[&id].stacks[&PART], n - 5);
    assert_eq!(
        db.load_items(id)
            .unwrap()
            .into_iter()
            .find(|r| r.self_id == PART)
            .unwrap()
            .amount,
        5
    );
}

#[test]
fn full_warehouse_and_insufficient_funds_dont_trigger_repeated_visits() {
    let (_tmp, _db, mut l, n) = loaded();
    let b = &mut l.bots[0];
    let k = &l.suppliers.keepers;
    b.adena = FEE - 1;
    assert!(!start(data(), &l.suppliers, b, &mut l.work, 2000));
    b.adena = 500_000;
    b.warehouse.get_or_insert_with(Default::default).occupied = 999;
    assert!(!start(data(), &l.suppliers, b, &mut l.work, 2000));
    assert_eq!(b.spare(PART), n);
    b.warehouse.as_mut().unwrap().stacks.insert(PART, 2);
    assert!(k.unload(data(), b, &mut l.work, &mut l.suppliers.materials));
    assert_eq!(storage::available(b, PART), n + 2);
    assert_eq!(l.work.storage_fees, FEE as u64);
    assert!(!k.unload(data(), b, &mut l.work, &mut l.suppliers.materials));
    assert_eq!(l.work.vault_trips, 0);
}

#[test]
fn mixed_withdrawal_and_multiple_sellers_settle_together_or_not_at_all() {
    use l2_bot_economy_core::craft_basket::Basket;
    let (_tmp, store, mut l, _) = loaded();
    let id = l.bots[0].id;
    let keeper = l.suppliers.keepers.nearest(&l.bots[0]).unwrap();
    for i in 0..2 {
        let mut bot = make_bot_with_class(
            data(),
            &[],
            &store,
            48 + i,
            "human",
            48 + i,
            Some(48),
            1000,
            78,
            Some(9),
            None,
            None,
        )
        .unwrap();
        bot.activity = "hunting".into();
        bot.adena = 1000000;
        consignment::receive(data(), &mut bot, PART, 12);
        l.add_bot(bot);
    }
    let rows = l.snapshot_rows(&l.bots, 2000);
    l.commit_snapshot(&mut store.lock().unwrap(), &rows, &[])
        .unwrap();
    for (i, b) in l.bots.iter_mut().enumerate() {
        let units = if i == 0 { b.spare(PART) } else { 12 };
        assert!(storage::move_stack(data(), b, PART, units, &mut l.work));
        l.suppliers.materials.consign(b, PART, 12);
    }
    let rows = l.snapshot_rows(&l.bots, 3000);
    l.commit_snapshot(&mut store.lock().unwrap(), &rows, &[])
        .unwrap();
    let old = l
        .bots
        .iter()
        .map(|b| (b.adena, storage::available(b, PART)))
        .collect::<Vec<_>>();
    let mut cart = Basket::default();
    cart.withdraw.insert(PART, old[0].1.min(4));
    cart.buy.insert(PART, 15);
    let (units, price) = l.suppliers.materials.quote(id, PART).unwrap();
    assert_eq!(units, 18);
    assert!(price > 0);
    let bill = 15 * price;
    l.bots[0].loc_x = keeper.1.0 + 6000;
    assert_eq!(
        l.collect_materials(data(), 0, &cart, keeper, bill, 4000),
        None
    );
    (l.bots[0].loc_x, l.bots[0].loc_y, l.bots[0].loc_z) = keeper.1;
    assert_eq!(
        l.collect_materials(data(), 0, &cart, keeper, bill - 1, 4000),
        None
    );
    l.bots[2].warehouse.as_mut().unwrap().split.insert(PART);
    assert_eq!(
        l.collect_materials(data(), 0, &cart, keeper, bill, 4000),
        None
    );
    l.bots[2].warehouse.as_mut().unwrap().split.remove(&PART);
    assert_eq!(
        l.bots
            .iter()
            .map(|b| (b.adena, storage::available(b, PART)))
            .collect::<Vec<_>>(),
        old
    );
    assert_eq!(
        l.collect_materials(data(), 0, &cart, keeper, bill, 4000),
        Some(bill)
    );
    assert_eq!(
        l.collect_materials(data(), 0, &cart, keeper, bill, 4000),
        None
    );
    assert_eq!(l.bots[0].adena, old[0].0 - bill);
    assert_eq!(l.bots[0].spare(PART), cart.withdraw[&PART] + 15);
    assert_eq!(l.work.material_trades, 2);
    assert_eq!(l.work.material_spent, bill as u64);
    let rows = l.snapshot_rows(&l.bots, 4000);
    let mut db = store.lock().unwrap();
    l.bots[1].bag.edits.push(AddItemSpec {
        self_id: 999999,
        name: String::new(),
        slot: 0,
        enchant: 0,
        amount: -1,
        stackable: true,
    });
    assert!(l.commit_snapshot(&mut db, &rows, &[]).is_err());
    for (i, b) in l.bots.iter().enumerate() {
        assert_eq!(db.bot_storage().unwrap()[&b.id].stacks[&PART], old[i].1);
    }
    l.bots[1].bag.edits.pop();
    l.commit_snapshot(&mut db, &rows, &[]).unwrap();
    drop(db);
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.enabled = true;
    cfg.bot_population.max_bots = 3;
    let mut fresh = LivingWorld::default();
    fresh.initialize(data(), &cfg, &store, 5000);
    assert_eq!(fresh.suppliers.materials.quote(id, PART), Some((3, price)));
    assert_eq!(
        fresh.bots.iter().map(|b| b.adena).sum::<i64>(),
        old.iter().map(|r| r.0).sum::<i64>()
    );
    assert_eq!(
        fresh
            .bots
            .iter()
            .map(|b| b.spare(PART) + storage::available(b, PART))
            .sum::<i64>(),
        old.iter().map(|r| r.1).sum::<i64>()
    );
    for b in &fresh.bots {
        if b.id != id {
            assert!(storage::available(b, PART) >= 3);
        }
    }
}

fn doom_contract() -> Value {
    json!({"strategy":"craft","status":"blocked","recipeId":392,
        "target":{"selfId":2381,"slot":15},"next":{"itemId":4081,"amount":1}})
}

fn give(b: &mut BotState, db: &Arc<Mutex<WorldStore>>, id: u32, units: i64) {
    let row = db
        .lock()
        .unwrap()
        .add_item(
            b.id,
            AddItemSpec {
                self_id: id,
                name: data().item_wire[&id].name.clone(),
                stackable: true,
                slot: 0,
                amount: units,
                enchant: 0,
            },
        )
        .unwrap()
        .remove(0);
    b.apply_receipt(row);
}

#[test]
fn personal_recipe_preserves_nested_inputs_and_only_sells_the_surplus() {
    let (_dir, db, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.adena = 3_000_000;
    give(b, &db, 4081, 18);
    b.extra_stats
        .insert("equipmentPlan".into(), doom_contract());
    l.suppliers.materials.refresh(b);
    assert_eq!(b.reserved_bag(4081), 13);
    assert_eq!(b.reserved_bag(1890), 69);
    // 23 directly and 69 for mithril alloy plus four frames, five each.
    assert_eq!(b.reserved_bag(1887), 112);
    let supply =
        |b: &BotState| demand::source(data(), b, 4081, production::Input::Material).map(|(_, n)| n);
    assert_eq!(supply(b), Some(5));
    assert_eq!(b.project_free(4081, 2381, 18, 0), (18, 0));
    assert_eq!(b.project_free(4081, 2417, 18, 0), (5, 0));
    give(b, &db, 1890, 69);
    l.suppliers.materials.refresh(b);
    assert_eq!(b.reserved_bag(1887), 43);
    b.project_status(2381, "complete");
    assert_eq!(supply(b), Some(18));
}

#[test]
fn deferred_owner_leaves_the_reserved_share_in_storage_before_selling_new_loot() {
    let (_dir, db, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.adena = 1_000_000;
    give(b, &db, 4081, 20);
    b.extra_stats
        .insert("equipmentPlan".into(), doom_contract());
    let m = &mut l.suppliers.materials;
    m.refresh(b);
    assert!(storage::move_stack(data(), b, 4081, 15, &mut l.work));
    m.consign(b, 4081, 15);
    assert_eq!(m.quote(9123, 4081).unwrap().0, 7);
    assert_eq!(b.spare(4081), 5);
    b.project_status(2381, "deferred");
    m.refresh(b);
    assert_eq!(m.quote(9123, 4081).unwrap().0, 2);
    assert_eq!(b.reserved_bag(4081), 0);
    assert_eq!(m.held(b, 4081), 15);
    let mut claims = vec![];
    assert!(m.claim_personal(b, 4081, 13, &mut claims).is_some());
    assert!(claims.is_empty());
    let mut p = doom_contract();
    p["status"] = json!("deferred");
    p["reason"] = json!("wish_focus");
    p["heldInputs"] = json!({"4081":3});
    p["inputPreparation"] = doom_contract();
    b.extra_stats.insert("equipmentPlan".into(), p);
    m.refresh(b);
    assert!(m.quote(9123, 4081).is_none());
    assert_eq!(b.reserved_bag(4081), 1);
    assert_eq!(b.project_free(4081, 2381, 5, 15), (5, 2));
    b.extra_stats.get_mut("equipmentPlan").unwrap()["reason"] = json!("cancelled");
    m.refresh(b);
    assert_eq!(b.reserved_bag(4081), 0);
}

#[test]
fn restoring_a_seller_before_the_buyer_preserves_existing_claims_only() {
    let (_dir, db, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.adena = 1_000_000;
    give(b, &db, 4081, 12);
    assert!(storage::move_stack(data(), b, 4081, 12, &mut l.work));
    let m = &mut l.suppliers.materials;
    m.consign(b, 4081, 12);
    let mut claims = vec![];
    m.claim(9123, 4081, 3, &mut claims).unwrap();
    b.extra_stats
        .insert("equipmentPlan".into(), doom_contract());
    let mut after = Suppliers::build(data());
    after.restore_offers(b);
    assert!(after.materials.quote(9999, 4081).is_none());
    after.update_holds(&claims, true);
    after.materials.reconcile(&mut l.bots, &l.by_id);
    let b = &l.bots[0];
    assert_eq!(b.extra_stats["nativeMaterialOffers"]["4081"], 3);
    assert!(after.materials.quote(9999, 4081).is_none());
    assert_eq!(after.materials.held(b, 4081), 9);
    after.update_holds(&claims, false);
    assert_eq!(after.materials.quote(9123, 4081).unwrap().0, 3);
    after.materials.reconcile(&mut l.bots, &l.by_id);
    assert!(after.materials.quote(9999, 4081).is_none());
    assert_eq!(after.materials.held(&l.bots[0], 4081), 12);
    assert!(!l.bots[0].extra_stats.contains_key("nativeMaterialOffers"));
}
