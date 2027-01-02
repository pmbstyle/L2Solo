use super::super::tests::{data, new_hunter};
use super::*;
use crate::game_server::tests::TempDirGuard;
use l2_items_core::enchant_rules::EnchantConfig;

fn buyer() -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld) {
    let (guard, store, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.phase = "cold".into();
    b.adena = 65_000_000;
    b.kills = 100;
    b.karma = 0;
    b.party_id = None;
    let catalog = &l.suppliers.boutique;
    assert_eq!(catalog.station, Some((83279, 148396, -3405)));
    assert!(catalog.products.iter().any(|r| r.npc == 7097));
    assert!(catalog.products.iter().any(|r| r.npc == 7098));
    assert!(!catalog.inputs.is_empty());
    (guard, store, l)
}
fn at(l: &LivingWorld) -> i64 {
    l.bots[0].errand.as_ref().unwrap().due
}
fn leg(l: &LivingWorld) -> Order {
    let Some(Seller::Luxury { order }) = l.bots[0].errand.as_ref().unwrap().seller else {
        panic!("wrong stop")
    };
    order
}
fn save(l: &mut LivingWorld, store: &Arc<Mutex<WorldStore>>, now: i64) {
    let rows = l.snapshot_rows(&l.bots, now);
    l.commit_snapshot(&mut store.lock().unwrap(), &rows, &[])
        .unwrap();
}
fn reopen(store: &Arc<Mutex<WorldStore>>, now: i64) -> LivingWorld {
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.enabled = true;
    cfg.bot_population.max_bots = 1;
    let mut result = LivingWorld::default();
    result.initialize(data(), &cfg, store, now);
    result
}

#[test]
fn purchase_crystallize_and_equip_one_c_grade_piece_across_two_restarts() {
    let (_dir, db, mut l) = buyer();
    let p = luxury::plan(data(), &l.suppliers, &l.bots[0]).expect("affordable C upgrade");
    let Stage::Buy {
        id, count, price, ..
    } = p.order.stage
    else {
        panic!("no funding")
    };
    let input = l.suppliers.boutique.material(id).unwrap();
    let expected = input.net(false) * count;
    let target = p.order.target;
    let before = l.bots[0].adena;
    let old = AddItemSpec {
        self_id: id,
        name: data().item_wire[&id].name.clone(),
        amount: 1,
        slot: data().item_wire[&id].slot as i32,
        stackable: false,
        enchant: 1,
    };
    let old_id = {
        let row = db
            .lock()
            .unwrap()
            .add_item(l.bots[0].id, old)
            .unwrap()
            .remove(0);
        let old_id = row.id;
        l.bots[0].apply_receipt(row);
        old_id
    };
    let fee = p.route.fee();
    assert!(start(&mut l.bots[0], p, 2000));
    assert_eq!(l.bots[0].adena, before - fee);
    let paid = at(&l);
    l.service_hunters(data(), paid);
    assert_eq!(l.bots[0].adena, before - fee - price * count);
    assert_eq!(l.work.luxury_purchases, count as u64);
    let due = at(&l);
    l.service_hunters(data(), due);
    assert!(matches!(leg(&l).stage, Stage::Recycle { .. }));
    assert_eq!(l.bots[0].spare(CRYSTAL_D), 0);
    save(&mut l, &db, due);
    let mut l = reopen(&db, due);
    let now = at(&l).max(due) + 1000;
    l.service_hunters(data(), now);
    assert!(matches!(leg(&l).stage, Stage::Exchange));
    assert_eq!(l.work.luxury_fees, (count * input.gross - expected) as u64);
    assert_eq!(l.bots[0].spare(CRYSTAL_D), expected);
    assert_eq!(l.bots[0].spare(id), 1);
    assert_eq!(l.bots[0].spare(target), 0);
    let cost = leg(&l).cost;
    save(&mut l, &db, now);
    let mut l = reopen(&db, now);
    let next = at(&l) + 1000;
    l.service_hunters(data(), next);
    assert_eq!(l.work.luxury_exchanges, 1);
    assert_eq!(l.bots[0].spare(CRYSTAL_D), expected - cost);
    assert_eq!(l.bots[0].spare(target), 1);
    save(&mut l, &db, next);
    l.improve_kits(
        data(),
        &mut db.lock().unwrap(),
        &EnchantConfig::default(),
        next + 2000,
    );
    l.finish_checkpoint(true);
    let mut store = db.lock().unwrap();
    l.reload_committed_kits(data(), &mut store);
    let owned = store.load_items(l.bots[0].id).unwrap();
    assert!(owned.iter().any(|i| i.id == old_id && i.enchant == 1));
    assert_eq!(
        owned
            .iter()
            .filter(|i| i.self_id == target && i.equipped)
            .count(),
        1
    );
    assert_eq!(l.bots[0].adena, before - fee - price * count);
}

#[test]
fn stale_quotes_karma_and_partial_purses_cannot_buy_or_dismantle() {
    let (_dir, _db, mut l) = buyer();
    let b = &mut l.bots[0];
    let shops = &l.suppliers;
    let p = luxury::plan(data(), shops, b).unwrap();
    let w = &mut l.work;
    let mut order = p.order;
    let before = b.adena;
    (b.loc_x, b.loc_y, b.loc_z) = p.at;
    order.cost += 1;
    assert!(settle(data(), shops, b, w, order, 2000).is_none());
    assert_eq!(before, b.adena);
    b.adena = 10;
    assert!(settle(data(), shops, b, w, p.order, 2000).is_none());
    assert!(luxury::plan(data(), shops, b).is_none());
    b.adena = before;
    b.level = 39;
    assert!(luxury::plan(data(), shops, b).is_none());
    b.level = 46;
    b.karma = 10000;
    assert!(luxury::plan(data(), shops, b).is_none());
    b.karma = 0;
    b.kill_progress = 0.2;
    assert!(luxury::plan(data(), shops, b).is_none());
    assert_eq!(w.npc_purchases, 0);
    assert_eq!(b.spare(CRYSTAL_D), 0);
}

#[test]
fn existing_crystals_are_spent_only_at_the_boutique_and_never_twice() {
    let (_dir, _db, mut l) = buyer();
    let b = &mut l.bots[0];
    let shops = &l.suppliers;
    let p = luxury::plan(data(), shops, b).unwrap();
    let cost = p.order.cost;
    consignment::receive(data(), b, CRYSTAL_D, cost);
    let p = luxury::plan(data(), shops, b).unwrap();
    let order = p.order;
    assert!(matches!(order.stage, Stage::Exchange));
    let w = &mut l.work;
    b.loc_x = p.at.0 + 2000;
    b.loc_y = p.at.1;
    b.loc_z = p.at.2;
    assert!(settle(data(), shops, b, w, order, 2000).is_none());
    assert_eq!(b.spare(CRYSTAL_D), cost);
    (b.loc_x, b.loc_y, b.loc_z) = p.at;
    settle(data(), shops, b, w, order, 2000).unwrap();
    assert!(settle(data(), shops, b, w, order, 2001).is_none());
    assert_eq!(w.luxury_purchases, 0);
    assert_eq!(b.spare(order.target), 1);
    assert_eq!(b.spare(CRYSTAL_D), cost - order.cost);
    assert_eq!(w.luxury_paid, order.cost as u64);
}

#[test]
fn learned_crystallization_uses_the_same_input_without_a_station_or_fee() {
    let (_dir, db, mut l) = buyer();
    l.suppliers.boutique.station = None;
    let b = &mut l.bots[0];
    assert!(luxury::plan(data(), &l.suppliers, b).is_none());
    b.profile.as_mut().unwrap().kit.skills.push((248, 1, true));
    let p = luxury::plan(data(), &l.suppliers, b).unwrap();
    let Stage::Buy { id, count, .. } = p.order.stage else {
        panic!()
    };
    let gross = l.suppliers.boutique.material(id).unwrap().gross;
    let location = p.at;
    assert!(start(b, p, 2000));
    let now = at(&l);
    l.service_hunters(data(), now);
    assert!(matches!(
        leg(&l).stage,
        Stage::Recycle { personal: true, .. }
    ));
    assert_eq!(l.bots[0].errand.as_ref().unwrap().goal, location);
    save(&mut l, &db, now);
    let now = at(&l) + 1000;
    l.service_hunters(data(), now);
    assert_eq!(l.bots[0].spare(CRYSTAL_D), count * gross);
    assert_eq!(l.work.luxury_fees, 0);
    assert!(matches!(leg(&l).stage, Stage::Exchange));
}

#[test]
fn half_a_bag_counts_untried_slots_while_a_party_waits_for_the_floor() {
    let (_dir, store, mut l) = buyer();
    let b = &mut l.bots[0];
    let sold = &l.suppliers;
    let mut db = store.lock().unwrap();
    for n in [1, 3] {
        let rows = db
            .add_item(
                b.id,
                AddItemSpec {
                    self_id: 6397,
                    amount: n,
                    slot: 0,
                    enchant: 0,
                    name: data().item_wire[&6397].name.clone(),
                    stackable: false,
                },
            )
            .unwrap();
        for row in rows {
            b.apply_receipt(row);
        }
        assert!(!sold.sale_need(b, 39, 400., 80, 10000.).1);
        assert!(sold.sale_need(b, 40, 400., 80, 10000.).1);
        assert!(sold.sale_need(b, 76, 400., 80, 10000.).1);
        assert!(sold.sale_need(b, 41, 4500., 80, 10000.).1);
        b.party_id = Some("51".into());
        assert!(!sold.sale_need(b, 41, 400., 80, 10000.).1);
        assert!(sold.sale_need(b, 80, 400., 80, 10000.).1);
        assert!(sold.sale_need(b, 41, 5000., 80, 10000.).1);
        b.party_id = None;
    }
}

#[test]
fn taking_a_hot_detour_never_buys_at_a_distance_and_a_changed_piece_is_not_scrap() {
    let (_dir, store, mut l) = buyer();
    let b = &mut l.bots[0];
    let p = luxury::plan(data(), &l.suppliers, b).unwrap();
    let Stage::Buy { id, .. } = p.order.stage else {
        panic!()
    };
    let start_at = p.at;
    (b.loc_x, b.loc_y, b.loc_z) = (start_at.0 + 5000, start_at.1, start_at.2);
    b.phase = "hot".into();
    let route = Route {
        via: None,
        duration: 10000,
    };
    assert!(depart(
        b,
        start_at,
        Some(Seller::Luxury { order: p.order }),
        route,
        2000
    ));
    l.service_hunters(data(), 13000);
    assert_eq!(l.work.luxury_purchases, 0);
    let b = &mut l.bots[0];
    (b.loc_x, b.loc_y, b.loc_z) = start_at;
    l.service_hunters(data(), 15000);
    assert!(l.work.luxury_purchases > 0);
    save(&mut l, &store, 15000);
    let b = &mut l.bots[0];
    let item = b
        .profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .iter_mut()
        .find(|r| r.self_id == id && !r.equipped)
        .unwrap();
    item.enchant = 2;
    let station = b.errand.as_ref().unwrap().goal;
    (b.loc_x, b.loc_y, b.loc_z) = station;
    l.service_hunters(data(), 17000);
    assert_eq!(l.work.luxury_misses, 1);
    assert_eq!(l.work.luxury_crystals, 0);
    assert!(l.bots[0].spare(id) > 0);
}

const ELVEN_BOW: u32 = 276;
const ICE_BOW: u32 = 281;

fn wear(db: &Arc<Mutex<WorldStore>>, b: &mut BotState, item: u32, slot: i32) -> i64 {
    let mut store = db.lock().unwrap();
    for row in store.load_items(b.id).unwrap() {
        if row.equipped && (row.slot == slot || (slot == 10 && row.slot == 15)) {
            store.set_item_equip_state(b.id, row.id, false, 0).unwrap();
            store.consume_item(b.id, row.id, 1, false).unwrap();
        }
    }
    let wire = &data().item_wire[&item];
    let row = store
        .add_item(
            b.id,
            AddItemSpec {
                self_id: item,
                name: wire.name.clone(),
                slot,
                amount: 1,
                stackable: false,
                enchant: 0,
            },
        )
        .unwrap()
        .remove(0);
    store
        .set_item_equip_state(b.id, row.id, true, slot)
        .unwrap();
    b.profile.as_mut().unwrap().kit.items = store.load_items(b.id).unwrap();
    row.id
}

fn wear_d_bow(db: &Arc<Mutex<WorldStore>>, l: &mut LivingWorld) -> (i64, i64) {
    let object = wear(db, &mut l.bots[0], ELVEN_BOW, 14);
    l.suppliers.boutique.products.retain(|p| p.id == ICE_BOW);
    let gross = l.suppliers.production.scrap[&ELVEN_BOW].yield_count;
    (object, crate::game_server::crystal_station::net(gross))
}

#[test]
fn worn_bow_reduces_funding_and_is_exchanged_only_at_checkout() {
    let (_dir, db, mut l) = buyer();
    let (object, credit) = wear_d_bow(&db, &mut l);
    let b = &mut l.bots[0];
    b.commissions.push((ELVEN_BOW, Some(object)));
    let full = luxury::plan(data(), &l.suppliers, b).unwrap();
    assert!(full.order.trade.is_none());
    b.commissions.clear();
    let p = luxury::plan(data(), &l.suppliers, b).unwrap();
    assert!(p.order.trade.is_some());
    assert!(p.spend < full.spend);
    let Stage::Buy { id, count, .. } = p.order.stage else {
        panic!()
    };
    let cost = p.order.cost;
    let net = l.suppliers.boutique.material(id).unwrap().net(false);
    assert_eq!(count, (cost - credit + net - 1) / net);
    assert!(count * net < cost);
    let owner = b.id;
    assert!(start(b, p, 2000));
    for _ in 0..2 {
        let now = at(&l) + 1000;
        l.service_hunters(data(), now);
        save(&mut l, &db, now);
        l = reopen(&db, now);
        assert!(leg(&l).trade.is_some());
        assert!(
            db.lock()
                .unwrap()
                .load_items(owner)
                .unwrap()
                .iter()
                .any(|i| i.id == object && i.self_id == ELVEN_BOW && i.equipped)
        );
    }
    assert!(matches!(leg(&l).stage, Stage::Exchange));
    let now = at(&l) + 1000;
    l.service_hunters(data(), now);
    assert_eq!(l.work.luxury_exchanges, 1);
    assert_eq!(l.bots[0].spare(CRYSTAL_D), count * net + credit - cost);
    let rows = l.snapshot_rows(&l.bots, now);
    let mut store = db.lock().unwrap();
    store.set_item_enchant(owner, object, 1).unwrap();
    let before = store.load_items(owner).unwrap();
    assert!(l.commit_snapshot(&mut store, &rows, &[]).is_err());
    assert_eq!(store.load_items(owner).unwrap(), before);
    store.set_item_enchant(owner, object, 0).unwrap();
    l.commit_snapshot(&mut store, &rows, &[]).unwrap();
    let items = store.load_items(owner).unwrap();
    assert!(
        items
            .iter()
            .any(|i| i.id == object && i.self_id == ICE_BOW && i.equipped)
    );
    assert_eq!(
        items
            .iter()
            .filter(|i| i.self_id == CRYSTAL_D)
            .map(|i| i.amount)
            .sum::<i64>(),
        count * net + credit - cost
    );
}

#[test]
fn station_credit_requires_the_original_unenchanted_weapon() {
    let (_dir, db, mut l) = buyer();
    let (object, credit) = wear_d_bow(&db, &mut l);
    let b = &mut l.bots[0];
    let shops = &l.suppliers;
    let product = shops.boutique.products[0];
    let balance = product.cost - credit;
    consignment::receive(data(), b, CRYSTAL_D, balance);
    let p = luxury::plan(data(), shops, b).unwrap();
    assert!(matches!(p.order.stage, Stage::Appraise));
    (b.loc_x, b.loc_y, b.loc_z) = p.at;
    let w = &mut l.work;
    settle(data(), shops, b, w, p.order, 2000).unwrap();
    let order = leg(&l);
    assert!(matches!(order.stage, Stage::Exchange));
    let b = &mut l.bots[0];
    let w = &mut l.work;
    assert!(settle(data(), shops, b, w, order, 3000).is_none());
    (b.loc_x, b.loc_y, b.loc_z) = product.at;
    let items = &mut b.profile.as_mut().unwrap().kit.items;
    let index = items.iter().position(|i| i.id == object).unwrap();
    items[index].enchant = 1;
    assert!(settle(data(), shops, b, w, order, 4000).is_none());
    assert_eq!(b.spare(CRYSTAL_D), balance);
    assert!(b.bag.upgrade.is_none());
    b.profile.as_mut().unwrap().kit.items[index].enchant = 0;
    settle(data(), shops, b, w, order, 5000).unwrap();
    assert_eq!(b.spare(CRYSTAL_D), 0);
    assert!(settle(data(), shops, b, w, order, 6000).is_none());
    assert_eq!(w.luxury_exchanges, 1);
    assert_eq!(w.luxury_purchases, 0);
}

#[test]
fn jewelry_credits_only_the_weaker_ring_and_full_armor_replaces_both_pieces() {
    for armor in [false, true] {
        let (_dir, db, mut l) = buyer();
        let b = &mut l.bots[0];
        let (target, kept_or_legs, source, slot, credit) = if armor {
            b.class_id = 5;
            b.role = "tank".into();
            let chest = wear(&db, b, 58, 10);
            let legs = wear(&db, b, 59, 11);
            (60, legs, chest, 15, 332 * 85 / 100 + 230 * 85 / 100)
        } else {
            let stronger = wear(&db, b, 882, 4);
            let weaker = wear(&db, b, 879, 5);
            (885, stronger, weaker, 5, 51 * 85 / 100)
        };
        let owner = b.id;
        let shops = &l.suppliers;
        let product = *shops
            .boutique
            .products
            .iter()
            .find(|p| p.id == target)
            .unwrap();
        let fit = gear::Fitting::new(data(), b).unwrap();
        assert!(fit.gain(target).is_some());
        let quote = luxury::trade_in::quote(data(), shops, b, &fit, target).unwrap();
        assert_eq!(quote.net, credit);
        consignment::receive(data(), b, CRYSTAL_D, product.cost - credit);
        quote.exchange(data(), b, &mut l.work, product).unwrap();
        save(&mut l, &db, 3000);
        let items = db.lock().unwrap().load_items(owner).unwrap();
        assert!(
            items
                .iter()
                .any(|i| i.id == source && i.self_id == target && i.equipped && i.slot == slot)
        );
        if armor {
            assert!(!items.iter().any(|i| i.id == kept_or_legs));
        } else {
            assert!(
                items
                    .iter()
                    .any(|i| i.id == kept_or_legs && i.self_id == 882 && i.equipped && i.slot == 4)
            );
        }
    }
}
