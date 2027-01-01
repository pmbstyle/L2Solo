use super::super::tests::{data, new_hunter};
use super::*;
use crate::game_server::tests::TempDirGuard;
use l2_items_core::enchant_rules::EnchantConfig;

fn fighter(class: u32) -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld) {
    let (tmp, store, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.phase = "cold".into();
    b.adena = 60_000_000;
    b.kills = 20;
    b.class_id = class;
    b.role = if class == 34 { "buffer" } else { "dps" }.into();
    b.karma = 0;
    (tmp, store, l)
}
fn add(store: &Arc<Mutex<WorldStore>>, b: &mut BotState, id: u32, enchant: i16) -> i64 {
    let wire = &data().item_wire[&id];
    let row = store
        .lock()
        .unwrap()
        .add_item(
            b.id,
            AddItemSpec {
                self_id: id,
                name: wire.name.clone(),
                amount: 1,
                stackable: false,
                slot: wire.slot as i32,
                enchant,
            },
        )
        .unwrap()
        .remove(0);
    let object = row.id;
    b.apply_receipt(row);
    object
}
fn arrive(l: &mut LivingWorld) -> i64 {
    let time = l.bots[0].errand.as_ref().unwrap().due + 1000;
    l.service_hunters(data(), time);
    time
}
fn flush(l: &mut LivingWorld, db: &Arc<Mutex<WorldStore>>, now: i64) {
    let rows = l.snapshot_rows(&l.bots, now);
    l.commit_snapshot(&mut db.lock().unwrap(), &rows, &[])
        .unwrap();
}
fn order(l: &LivingWorld) -> Order {
    let Some(Seller::Luxury { order }) = l.bots[0].errand.as_ref().unwrap().seller else {
        panic!("missing forge leg")
    };
    order
}
#[test]
fn gladiator_and_dancer_buy_the_two_missing_blades_and_equip_the_real_result() {
    for class in [2, 34, 88, 107] {
        let (_tmp, store, mut l) = fighter(class);
        let b = &mut l.bots[0];
        let p = luxury::plan(data(), &l.suppliers, b).unwrap();
        assert!(p.order.forge, "class {} got {:?}", class, p.order);
        assert!(matches!(p.order.stage, Stage::Blades));
        let recipe = l
            .suppliers
            .forges
            .batch(b, &l.suppliers.boutique, p.order.target)
            .unwrap();
        assert!(
            data()
                .static_world
                .get_item_meta(p.order.target)
                .unwrap()
                .rank
                .eq_ignore_ascii_case("c")
        );
        assert_eq!(recipe.recipe.smith, 7300);
        let wallet = b.adena - p.spend;
        assert!(boutique::start(b, p, 2000));
        let paid = arrive(&mut l);
        assert_eq!(l.work.dual_blades, 2);
        assert_eq!(l.bots[0].adena, wallet);
        assert!(matches!(order(&l).stage, Stage::Forge));
        let smith = l.bots[0].errand.as_ref().unwrap().due + 1000;
        l.service_hunters(data(), smith);
        assert_eq!(l.work.dual_combinations, 0, "must wait for receipt");
        flush(&mut l, &store, paid);
        let encoded = serde_json::to_string(&l.bots[0].errand).unwrap();
        l.bots[0].errand = serde_json::from_str(&encoded).unwrap();
        l.service_hunters(data(), smith + 1000);
        assert_eq!(l.work.dual_combinations, 1);
        assert_eq!(l.bots[0].spare(recipe.recipe.id), 1);
        for id in recipe.recipe.swords {
            assert_eq!(l.bots[0].spare(id), 0);
        }
        flush(&mut l, &store, smith + 1000);
        let mut db = store.lock().unwrap();
        l.improve_kits(data(), &mut db, &EnchantConfig::default(), smith + 3000);
        let items = db.load_items(l.bots[0].id).unwrap();
        assert_eq!(
            items
                .iter()
                .filter(|i| i.equipped && i.slot == 14 && i.self_id == recipe.recipe.id)
                .count(),
            1
        );
    }
}
#[test]
fn funded_blades_make_room_only_at_the_dealer_and_keep_protected_armor() {
    let (_tmp, store, mut l) = fighter(2);
    let w = data();
    let b = &mut l.bots[0];
    let spare = add(&store, b, 21, 0);
    let enchanted = add(&store, b, 26, 1);
    let reserved = add(&store, b, 26, 0);
    b.commissions.push((26, Some(reserved)));
    let load = b.inventory_limits(w).unwrap().1;
    b.profile.as_mut().unwrap().max_load = 2. * (load + 1.);
    let plan = luxury::plan(w, &l.suppliers, b).expect("room after sale");
    assert!(matches!(plan.order.stage, Stage::Blades));
    assert!(boutique::start(b, plan, 2000));
    assert_eq!(l.work.objects_sold, 0);
    let paid = arrive(&mut l);
    assert_eq!(l.work.dual_blades, 2);
    assert_eq!(l.work.objects_sold, 1);
    flush(&mut l, &store, paid);
    let items = store.lock().unwrap().load_items(l.bots[0].id).unwrap();
    assert!(!items.iter().any(|it| it.id == spare));
    assert!(items.iter().any(|it| it.id == enchanted));
    assert!(items.iter().any(|it| it.id == reserved));
}

#[test]
fn duplicate_swords_require_two_distinct_plain_objects_and_reject_replay() {
    let (_tmp, store, mut l) = fighter(34);
    let b = &mut l.bots[0];
    let first = add(&store, b, 129, 0);
    let keep = add(&store, b, 129, 3);
    let batch = |b: &BotState| {
        l.suppliers
            .forges
            .batch(b, &l.suppliers.boutique, 2558)
            .unwrap()
    };
    let q = batch(b);
    assert_ne!(q.source, Source::Bag);
    assert_eq!(q.need, [0, 129]);
    assert_eq!(q.owned, [first, 0]);
    let second = add(&store, b, 129, 0);
    let q = batch(b);
    assert_eq!(q.source, Source::Bag);
    assert_eq!(q.owned, [first, second]);
    let order = Order {
        target: 2558,
        npc: q.recipe.smith,
        cost: 0,
        forge: true,
        trade: None,
        worn: None,
        stage: Stage::Forge,
    };
    assert!(combine(data(), b, &mut l.work, q, order).is_none());
    (b.loc_x, b.loc_y, b.loc_z) = q.recipe.at;
    combine(data(), b, &mut l.work, q, order).unwrap();
    assert!(combine(data(), b, &mut l.work, q, order).is_none());
    flush(&mut l, &store, 2000);
    let held = store.lock().unwrap().load_items(l.bots[0].id).unwrap();
    assert!(held.iter().any(|i| i.id == keep && i.enchant == 3));
    assert!(!held.iter().any(|i| i.id == first || i.id == second));
    assert_eq!(held.iter().filter(|i| i.self_id == 2558).count(), 1);
}

#[test]
fn a_missing_stormbringer_costs_the_catalogue_d_crystals_and_the_smith_needs_both_rows() {
    let (_tmp, store, mut l) = fighter(2);
    let b = &mut l.bots[0];
    add(&store, b, 72, 0);
    let q = l
        .suppliers
        .forges
        .batch(b, &l.suppliers.boutique, 2561)
        .unwrap();
    assert_eq!(q.source, Source::Luxury);
    assert_eq!(q.quote.cost, 2865);
    (b.loc_x, b.loc_y, b.loc_z) = q.quote.at;
    let o = Order {
        target: 2561,
        npc: 7097,
        cost: q.quote.cost,
        forge: true,
        trade: None,
        worn: None,
        stage: Stage::Exchange,
    };
    assert!(acquire(data(), &l.suppliers, b, &mut l.work, q, o, 2000).is_none());
    consignment::receive(data(), b, CRYSTAL_D, q.quote.cost);
    acquire(data(), &l.suppliers, b, &mut l.work, q, o, 2000).unwrap();
    assert_eq!(b.spare(CRYSTAL_D), 0);
    assert_eq!(b.spare(72), 2);
    flush(&mut l, &store, 2000);
    let now = arrive(&mut l);
    assert_eq!(l.bots[0].spare(72), 0);
    assert_eq!(l.bots[0].spare(2561), 1);
    flush(&mut l, &store, now);
    assert_eq!(l.work.dual_combinations, 1);
}

fn replace_weapon(store: &Arc<Mutex<WorldStore>>, b: &mut BotState, id: u32, shield: bool) -> i64 {
    let sword = add(store, b, id, 0);
    let guard = shield.then(|| add(store, b, 626, 0));
    let mut db = store.lock().unwrap();
    for row in db.load_items(b.id).unwrap() {
        if row.equipped && matches!(row.slot, 7 | 8 | 14) {
            db.set_item_equip_state(b.id, row.id, false, 0).unwrap();
            db.consume_item(b.id, row.id, 1, false).unwrap();
        }
    }
    db.set_item_equip_state(b.id, sword, true, data().item_wire[&id].slot as i32)
        .unwrap();
    if let Some(object) = guard {
        db.set_item_equip_state(b.id, object, true, 8).unwrap();
    }
    let p = b.profile.as_mut().unwrap();
    p.kit.items = db.load_items(b.id).unwrap();
    p.ammo.arrow = 0;
    p.ammo.rank = if id == 123 { "d" } else { "none" };
    sword
}

#[test]
fn first_d_sword_follows_the_actual_second_profession_branch() {
    for (class, target) in [(1, 2), (32, 34), (1, 3), (32, 33)] {
        let (_dir, store, mut l) = fighter(class);
        let b = &mut l.bots[0];
        b.level = 20;
        b.adena = 750_000;
        replace_weapon(&store, b, if class == 1 { 15 } else { 2369 }, false);
        b.id = (2_000_000..2_000_100)
            .find(|id| resolve_profession_class(class, 40, *id) == target)
            .unwrap();
        let dual = matches!(target, 2 | 34);
        assert_eq!(super::super::super::blades::future_dualist(b), dual);
        let Some(gear::bridges::Trip::Single(_, q, _)) =
            gear::bridges::first_grade(data(), &l.suppliers, b)
        else {
            panic!("class {class} to {target}")
        };
        if dual {
            assert_eq!(q.id, 123);
            assert_eq!(l.suppliers.forges.partner(q.id), Some(1_540_000));
            assert!(
                gear::bridges::resolve(data(), &l.suppliers, b, q.at, q.npc, q.id, q.price)
                    .is_some()
            );
        } else if class == 1 {
            assert_ne!(q.id, 123);
        }
    }
}

#[test]
fn a_worn_saber_waits_for_the_c_pair_and_a_failed_forge_keeps_both_swords_and_shield() {
    let (_dir, store, mut l) = fighter(34);
    let b = &mut l.bots[0];
    let owner = b.id;
    let saber = replace_weapon(&store, b, 123, true);
    let shops = &l.suppliers;
    let w = data();
    b.adena = 1_100_000;
    assert_eq!(super::super::super::blades::protected(w, b), Some(saber));
    assert_eq!(shops.forges.reserve(b), 1_540_000);
    assert!(gear::bridges::first_grade(w, shops, b).is_none());
    assert!(luxury::plan(w, shops, b).is_none());
    b.adena = 2_100_000;
    let Some(gear::bridges::Trip::Pair(p)) = gear::bridges::first_grade(w, shops, b) else {
        panic!()
    };
    assert_eq!((p.order.target, p.order.cost), (2523, 1_540_000));
    assert_eq!(p.order.worn.unwrap().object, saber);
    let after = b.adena - p.spend;
    assert!(boutique::start(b, p, 2000));
    let paid = arrive(&mut l);
    assert_eq!(l.bots[0].adena, after);
    assert_eq!(l.work.dual_blades, 1);
    flush(&mut l, &store, paid);
    let encoded = serde_json::to_string(&l.bots[0].errand).unwrap();
    l.bots[0].errand = serde_json::from_str(&encoded).unwrap();
    assert_eq!(order(&l).worn.unwrap().object, saber);
    let before = store.lock().unwrap().load_items(owner).unwrap();
    assert!(
        before
            .iter()
            .any(|r| r.id == saber && r.equipped && r.self_id == 123)
    );
    let blade = before.iter().find(|r| r.self_id == 129).unwrap().id;
    let now = arrive(&mut l);
    assert_eq!(l.work.dual_combinations, 1);
    let rows = l.snapshot_rows(&l.bots, now);
    let mut db = store.lock().unwrap();
    db.set_item_enchant(owner, blade, 1).unwrap();
    let changed = db.load_items(owner).unwrap();
    assert!(l.commit_snapshot(&mut db, &rows, &[]).is_err());
    assert_eq!(db.load_items(owner).unwrap(), changed);
    db.set_item_enchant(owner, blade, 0).unwrap();
    l.commit_snapshot(&mut db, &rows, &[]).unwrap();
    let held = db.load_items(owner).unwrap();
    assert!(!held.iter().any(|r| r.id == blade));
    assert!(
        held.iter()
            .any(|r| r.id == saber && r.equipped && r.slot == 14 && r.self_id == 2523)
    );
    assert!(held.iter().any(|r| r.self_id == 626 && !r.equipped));
    assert_eq!(l.bots[0].profile.as_ref().unwrap().ammo.rank, "c");
}

#[test]
fn a_changed_or_reserved_worn_sword_invalidates_the_quote() {
    let (_dir, store, mut l) = fighter(2);
    let b = &mut l.bots[0];
    let sword = replace_weapon(&store, b, 123, false);
    let shops = &l.suppliers;
    let plan = luxury::plan(data(), shops, b).unwrap();
    assert_eq!(plan.order.worn.unwrap().object, sword);
    b.commissions.push((123, Some(sword)));
    assert!(
        !shops
            .forges
            .autonomous(b, &shops.boutique, plan.order)
            .unwrap()
            .matches(plan.order)
    );
    b.commissions.clear();
    let old = b
        .profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .iter_mut()
        .find(|i| i.id == sword)
        .unwrap();
    old.id += 100000;
    assert!(
        !shops
            .forges
            .autonomous(b, &shops.boutique, plan.order)
            .unwrap()
            .matches(plan.order)
    );
    assert!(boutique::start(b, plan, 2000));
    let wallet = b.adena;
    arrive(&mut l);
    assert_eq!(l.bots[0].adena, wallet);
    assert_eq!(l.work.dual_blades, 0);
    assert_eq!(l.work.dual_combinations, 0);
}

#[test]
fn promotion_before_the_equip_pass_keeps_the_purchased_saber_for_c() {
    let (_dir, store, mut l) = fighter(2);
    let b = &mut l.bots[0];
    b.level = 40;
    b.adena = 1_000_000;
    replace_weapon(&store, b, 15, false);
    let saber = add(&store, b, 123, 0);
    let shops = &l.suppliers;
    assert_eq!(shops.forges.reserve(b), 1_540_000);
    assert!(gear::bridges::first_grade(data(), shops, b).is_none());
    assert!(luxury::plan(data(), shops, b).is_none());
    let id = b.id;
    let mut db = store.lock().unwrap();
    l.improve_kits(data(), &mut db, &EnchantConfig::default(), 3000);
    let rows = db.load_items(id).unwrap();
    assert!(rows.iter().any(|r| r.id == saber && r.equipped && r.slot == 7));
}
