use super::super::tests::{data, new_hunter};
use super::*;
use crate::game_server::tests::TempDirGuard;

fn setup() -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld) {
    let (guard, db, mut l, _) = new_hunter();
    let w = data();
    let mut maker = make_bot_with_class(
        w,
        &[],
        &db,
        132,
        "dwarf",
        132,
        Some(70),
        1000,
        78,
        Some(57),
        None,
        None,
    )
    .unwrap();
    maker.activity = "crafting".into();
    maker.adena = 1000000;
    maker
        .extra_stats
        .insert("craftStationId".into(), json!("d_heavy"));
    maker.extra_stats.insert(
        "craftShop".into(),
        json!({"open":true,"entries":[
       {"recipeId":303,"price":42000},{"recipeId":40,"price":900},{"recipeId":28,"price":80}]}),
    );
    maker.town = "Giran".into();
    maker.current_region = "Giran".into();
    (maker.loc_x, maker.loc_y, maker.loc_z) = (82672, 148608, -3472);
    maker.mp = 0.;
    let buyer = &mut l.bots[0];
    buyer.kills = 50;
    buyer.adena = 95000000;
    buyer.phase = "cold".into();
    buyer.party_id = None;
    (buyer.loc_x, buyer.loc_y, buyer.loc_z) = here(&maker);
    l.add_bot(maker);
    l.suppliers.orders.update(w, &l.bots, 2000);
    assert!(l.suppliers.orders.npc(2131).is_some());
    assert!(l.suppliers.orders.maker(l.bots[0].id, 303).is_some());
    (guard, db, l)
}

fn commit(db: &Arc<Mutex<WorldStore>>, l: &mut LivingWorld, now: i64) {
    let rows = l.snapshot_rows(&l.bots, now);
    l.commit_snapshot(&mut db.lock().unwrap(), &rows, &[])
        .unwrap();
}

#[test]
fn full_plate_helmet_uses_a_real_frame_order_gems_crystals_and_seller_stock() {
    let (_tmp, db, mut l) = setup();
    let w = data();
    // The default Hawkeye already owns this helmet. Count it as a
    // completed goal until an actual slot opens up in this fixture.
    assert!(
        gear::Fitting::new(w, &l.bots[0])
            .unwrap()
            .gain(2414)
            .is_none()
    );
    let hunter = l.bots[0].id;
    db.lock().unwrap().conn_execute_for_test(&format!(
        "DELETE FROM items WHERE characterId={hunter} AND selfId=2414"
    ));
    l.bots[0]
        .profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .retain(|v| v.self_id != 2414);
    let b = &mut l.bots[0];
    // Blacksmith's frame is not in the bag or on the market.
    for (id, n) in [(2959, 11), (1886, 1), (1887, 5), (1876, 10)] {
        consignment::receive(w, b, id, n);
    }
    consignment::receive(w, &mut l.bots[1], 1894, 40);
    commit(&db, &mut l, 2000);
    assert!(storage::move_stack(
        w,
        &mut l.bots[1],
        1894,
        40,
        &mut l.work
    ));
    l.suppliers.materials.consign(&mut l.bots[1], 1894, 40);
    commit(&db, &mut l, 2001);
    let buyer = &l.bots[0];
    let maker = l.bots[1].id;
    let wallet = l.bots[1].adena;
    let (units, price) = l.suppliers.materials.quote(buyer.id, 1894).unwrap();
    assert_eq!(units, 30);
    let dir = &l.suppliers.orders;
    assert_eq!(dir.catalog.components.get(&1892), Some(&40));
    assert!(dir.maker(buyer.id, 40).is_some());
    let fit = gear::Fitting::new(w, buyer).unwrap();
    assert!(fit.gain(2414).is_some());
    let quote = l
        .suppliers
        .orders
        .choose(&l.suppliers, buyer, w, buyer.adena)
        .expect("reachable helmet");
    assert_eq!(quote.goal, 303);
    assert_eq!(
        quote
            .basket
            .make
            .iter()
            .map(|v| v.recipe)
            .collect::<Vec<_>>(),
        [40, 303]
    );
    assert_eq!(quote.basket.shop.get(&2131), Some(&15));
    assert_eq!(quote.basket.buy.get(&1894), Some(&26));
    assert_eq!(quote.basket.crystals, [0, 36]);
    assert!(visit(
        w,
        &mut l.suppliers,
        &mut l.bots[0],
        &mut l.work,
        2100
    ));
    // A following shopper can quote only four units of the thirty on
    // display. No good or payment moves on departure.
    assert_eq!(l.suppliers.materials.quote(999, 1894), Some((4, price)));
    assert_eq!(l.suppliers.materials.held(&l.bots[1], 1894), 14);
    assert_eq!(l.bots[1].adena, wallet);
    assert_eq!(l.bots[0].spare(1894), 0);
    let saved = l.bots[0].errand.take().unwrap();
    l.bots[0].activity = "offline".to_string();
    l.service_hunters(w, 2300);
    assert_eq!(l.suppliers.materials.quote(999, 1894), Some((30, price)));
    let buyer = &mut l.bots[0];
    buyer.activity = "traveling".into();
    buyer.errand = Some(saved);
    let mut steps = Vec::new();
    for _ in 0..16 {
        let trip = l.bots[0].errand.as_ref().unwrap();
        let Some(Seller::Commission { ticket }) = trip.seller else {
            break;
        };
        let saved = serde_json::to_string(&trip).unwrap();
        let now = trip.due + 950;
        l.bots[0].errand = Some(serde_json::from_str(&saved).unwrap());
        steps.push(ticket.task);
        l.service_hunters(w, now);
        assert_eq!(
            (l.work.craft_misses, l.work.craft_interruptions),
            (0, 0),
            "{steps:?}"
        );
        commit(&db, &mut l, now);
    }
    assert_eq!(
        (
            l.work.craft_jobs,
            l.work.craft_batches,
            l.work.craft_upgrades
        ),
        (2, 2, 1),
        "{steps:?}"
    );
    assert_eq!(l.work.craft_fees, 42900);
    assert_eq!(l.work.craft_purchases, 1);
    assert!(l.work.luxury_purchases > 0 && l.work.luxury_exchanges > 0);
    assert_eq!(l.bots[1].mp, 0.);
    assert_eq!(l.bots[1].adena, wallet + 42900 + price * 26);
    let b = &l.bots[0];
    for id in [2959, 1886, 1887, 1876, 1892, 1894, 2131] {
        assert_eq!(b.spare(id), 0, "unused {id}");
    }
    assert_eq!(b.spare(2414), 1);
    let mut d = db.lock().unwrap();
    assert_eq!(d.bot_storage().unwrap()[&maker].stacks[&1894], 14);
    assert_eq!(
        d.load_items(b.id)
            .unwrap()
            .iter()
            .filter(|v| v.self_id == 2414)
            .count(),
        1
    );
    let owner = b.id;
    let object = b.commissions[0].1.unwrap();
    assert_eq!(l.work.craft_equipped, 0);
    l.improve_kits(w, &mut d, &Default::default(), 100000000);
    assert_eq!(l.work.craft_equipped, 1);
    assert!(
        d.load_items(owner)
            .unwrap()
            .iter()
            .any(|v| v.id == object && v.self_id == 2414 && v.equipped)
    );
}

#[test]
fn maker_rechecks_range_price_batch_mp_and_inputs_before_paying() {
    let (_tmp, db, mut l) = setup();
    let w = data();
    let id = l.bots[1].id;
    consignment::receive(w, &mut l.bots[0], 1864, 10);
    commit(&db, &mut l, 3000);
    let total = l.bots.iter().map(|b| b.adena).sum::<i64>();
    let before = l.bots[0].adena;
    let make = |l: &mut LivingWorld, n, fee| manufacture::make(w, l, 0, id, 28, n, fee, 4000);
    assert_eq!(make(&mut l, 2, 79), None);
    assert_eq!(make(&mut l, 65, 80), None);
    assert_eq!(make(&mut l, 3, 80), None);
    l.bots[0].loc_x += 2000;
    assert_eq!(make(&mut l, 2, 80), None);
    l.bots[0].loc_x -= 2000;
    l.bots[1].extra_stats.remove("craftStationId");
    assert_eq!(make(&mut l, 1, 80), None);
    l.bots[1].mp = 10.;
    assert_eq!(make(&mut l, 2, 80), None);
    assert_eq!(l.bots[0].adena, before);
    assert_eq!(make(&mut l, 1, 80), Some(true));
    assert_eq!(l.bots[1].mp, 0.);
    l.bots[1]
        .extra_stats
        .insert("craftStationId".into(), json!("material"));
    assert_eq!(make(&mut l, 1, 80), Some(true));
    assert_eq!(make(&mut l, 1, 80), None);
    assert_eq!(l.bots[0].adena, before - 160);
    assert_eq!(l.bots.iter().map(|b| b.adena).sum::<i64>(), total);
    commit(&db, &mut l, 5000);
    assert_eq!(l.bots[0].spare(1864), 0);
    assert_eq!(l.bots[0].spare(1878), 2);
}

#[test]
fn a_public_60_percent_failure_consumes_one_bill_and_one_fee_without_a_free_retry() {
    let (_tmp, db, mut l) = setup();
    let world = data();
    let buyer = l.bots[0].id;
    let seller = l.bots[1].id;
    l.bots[1].extra_stats.get_mut("craftShop").unwrap()["entries"] =
        json!([{"recipeId":138,"price":9000}]);
    l.suppliers.orders.update(world, &l.bots, 2001);
    let bill = &l.suppliers.orders.catalog.recipes[&138];
    assert!(bill.inputs.iter().all(|r| r.0 != 5008));
    assert!(
        l.suppliers.orders.catalog.recipes[&-138]
            .inputs
            .contains(&(5008, 1))
    );
    for &(item, n) in &bill.inputs {
        consignment::receive(world, &mut l.bots[0], item, n);
    }
    commit(&db, &mut l, 2100);
    let (wallet, balance) = (l.bots[0].adena, l.bots[1].adena);
    let now = (2300..9999)
        .find(|&t| {
            hash64(
                (buyer as u64).rotate_left(27)
                    ^ (seller as u64).rotate_left(13)
                    ^ t as u64
                    ^ 138u64.rotate_left(48),
            ) % 100
                >= 60
        })
        .unwrap();
    let make = |l: &mut LivingWorld, k, n| manufacture::make(world, l, 0, seller, k, n, 9000, now);
    assert_eq!(make(&mut l, -138, 1), None);
    assert_eq!(make(&mut l, 138, 2), None);
    assert_eq!(make(&mut l, 138, 1), Some(false));
    assert_eq!(make(&mut l, 138, 1), None);
    assert_eq!(
        (
            l.work.craft_failures,
            l.work.craft_jobs,
            l.work.craft_products
        ),
        (1, 1, 0)
    );
    assert_eq!(
        (l.bots[0].adena, l.bots[1].adena),
        (wallet - 9000, balance + 9000)
    );
    commit(&db, &mut l, now);
    assert_eq!(l.bots[0].spare(264), 0);
    for &(item, _) in &l.suppliers.orders.catalog.recipes[&138].inputs {
        assert_eq!(l.bots[0].spare(item), 0);
    }
}

#[test]
fn high_crystal_bid_requires_the_skill_and_sales_leave_the_shot_reserve() {
    let (_tmp, db, mut l) = setup();
    let w = data();
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.enabled = true;
    cfg.bot_population.static_shots_disabled = true;
    let id = l.bots[0].id;
    let maker = l.bots[1].id;
    l.bots[1].extra_stats.get_mut("craftShop").unwrap()["entries"] =
        json!([{"recipeId":345,"price":9000}]);
    l.bots[1]
        .profile
        .as_mut()
        .unwrap()
        .kit
        .skills
        .retain(|r| r.0 != 248);
    l.suppliers.orders.update(w, &l.bots, 2010);
    l.rebuild_bids(w, &cfg);
    assert_eq!(l.suppliers.orders.crystals.target(maker, 1460), 0);
    assert!(!l.suppliers.bids.materials().any(|i| i == 1460));
    l.bots[1]
        .profile
        .as_mut()
        .unwrap()
        .kit
        .skills
        .push((248, 3, true));
    l.suppliers.orders.update(w, &l.bots, 2020);
    l.rebuild_bids(w, &cfg);
    assert!(l.suppliers.bids.materials().any(|i| i == 1460));
    let floor = l.suppliers.orders.crystals.target(maker, 1460) - 8;
    assert!(floor > 0);
    consignment::receive(w, &mut l.bots[1], 1460, floor + 25);
    commit(&db, &mut l, 2030);
    l.suppliers.orders.update(w, &l.bots, 2040);
    let (n, price) = l.suppliers.orders.crystals.quote(id, 1460).unwrap();
    assert_eq!(n, 25);
    assert_eq!(l.suppliers.orders.crystals.quote(maker, 1460), None);
    let purse = l.bots[0].adena;
    let balance = l.bots[1].adena;
    assert_eq!(
        l.trade_crystals(w, 0, 1460, maker, n + 1, price, 2050),
        None
    );
    assert_eq!(
        l.trade_crystals(w, 0, 1460, maker, n, price - 1, 2050),
        None
    );
    l.bots[1]
        .extra_stats
        .insert("clanMaterialDemand".into(), json!({"1460": 5}));
    assert_eq!(l.trade_crystals(w, 0, 1460, maker, n, price, 2050), None);
    l.bots[1].extra_stats.remove("clanMaterialDemand");
    assert_eq!(
        l.trade_crystals(w, 0, 1460, maker, n, price, 2050),
        Some(price * n)
    );
    assert_eq!(l.trade_crystals(w, 0, 1460, maker, 1, price, 2050), None);
    commit(&db, &mut l, 2100);
    assert_eq!(l.bots[0].adena, purse - price * n);
    assert_eq!(l.bots[1].adena, balance + price * n);
    assert_eq!(l.bots[1].spare(1460), floor);
    assert_eq!(l.bots[0].spare(1460), 25);
    assert_eq!(l.suppliers.orders.crystals.quote(id, 1460), None);
}

#[test]
fn engineers_can_buy_surplus_c_without_redirecting_funded_luxury_orders() {
    let (_tmp, db, mut l) = setup();
    let w = data();
    let id = l.bots[0].id;
    let maker = l.bots[1].id;
    l.bots[1]
        .profile
        .as_mut()
        .unwrap()
        .kit
        .skills
        .push((248, 3, true));
    consignment::receive(w, &mut l.bots[1], 1459, 500);
    commit(&db, &mut l, 2030);
    l.suppliers.orders.update(w, &l.bots, 2040);
    let stock = &l.suppliers.orders.crystals;
    assert_eq!(stock.quote(id, 1459), None);
    let (seller, _, count, price) = stock.counter(id, 1459, 500).unwrap();
    assert_eq!(seller, maker);
    assert!((300..500).contains(&count));
    assert_eq!(stock.counter(maker, 1459, 1), None);
    assert_eq!(
        l.trade_crystals(w, 0, 1459, maker, 300, price, 2050),
        Some(price * 300)
    );
    assert_eq!(l.bots[0].spare(1459), 300);
    assert_eq!(l.bots[1].spare(1459), 200);
}

#[test]
fn a_blocked_b_recipe_needs_a_real_seller_an_upgrade_and_the_correct_key_part() {
    let (_tmp, _db, mut l) = setup();
    let w = data();
    l.bots[1].extra_stats.get_mut("craftShop").unwrap()["entries"] =
        json!([{"recipeId":408,"price":45000}]);
    l.suppliers.orders.update(w, &l.bots, 2100);
    let b = &mut l.bots[0];
    assert!(!l.suppliers.defer_project(w, b, 2101));
    b.level = 55;
    // The seed still has a C-grade gap. Level alone must not bypass it.
    assert_eq!(gear::Fitting::new(w, b).unwrap().acquisition_cap(), 2);
    assert!(!l.suppliers.defer_project(w, b, 2102));
    b.complete_c_kit();
    assert_eq!(gear::Fitting::new(w, b).unwrap().acquisition_cap(), 3);
    // Losing the full plate set is worse than gaining eight P.Def.
    assert!(gear::Fitting::new(w, b).unwrap().gain(2417).is_none());
    assert!(!l.suppliers.defer_project(w, b, 2103));
    b.profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .retain(|r| r.self_id != 2414);
    assert!(gear::Fitting::new(w, b).unwrap().gain(2417).is_some());
    assert!(!visit(w, &mut l.suppliers, b, &mut l.work, 2200));
    assert_eq!(l.work.craft_projects, 1);
    assert!(b.errand.is_none());
    let goal = Project::read(w, b).unwrap();
    assert_eq!(
        (goal.recipe, goal.target, goal.item, goal.total),
        (408, 2417, 4089, 13)
    );
    let at = b.extra_stats["equipmentPlan"]["at"].clone();
    assert!(!l.suppliers.defer_project(w, b, 2222));
    assert_eq!(b.extra_stats["equipmentPlan"]["at"], at);
    consignment::receive(w, b, 4089, 4);
    assert_eq!(goal.remaining(b, 2, None), 7);
    assert_eq!(goal.remaining(b, 2, Some((6, 3))), 3);
    // Receiving fewer inputs does not undo an earlier receipt. A finished
    // or different target must invalidate the old quota immediately.
    assert_eq!(goal.remaining(b, 0, Some((6, 6))), 0);
    b.project_status(2417, "complete");
    assert_eq!(goal.remaining(b, 0, None), 0);
    assert!(Project::read(w, b).is_none());
    let p = b.extra_stats.get_mut("equipmentPlan").unwrap();
    p["status"] = json!("deferred");
    p["target"]["selfId"] = json!(2414);
    assert!(Project::read(w, b).is_none());
    assert_eq!(goal.remaining(b, 0, None), 0);
    let p = b.extra_stats.get_mut("equipmentPlan").unwrap();
    p["target"]["selfId"] = json!(2417);
    p.as_object_mut().unwrap().remove("nativeRecipe");
    p["clanGoal"] = json!({"id":5});
    assert!(!l.suppliers.defer_project(w, b, 2900));
    assert!(Project::read(w, b).is_none());
    assert_eq!(b.extra_stats["equipmentPlan"]["clanGoal"]["id"], 5);
}

#[test]
fn a_listed_dwarf_charges_only_in_reach_of_the_live_book_and_saves_both_sides() {
    let (_tmp, db, mut l) = setup();
    let w = data();
    let maker = &mut l.bots[1];
    maker.extra_stats.clear();
    maker.activity = "resting".into();
    maker.phase = "cold".into();
    maker.party_id = None;
    maker.mp = 35.;
    maker.decisions = Default::default();
    let owner = maker.id;
    maker.bag.recipes.push(28);
    l.suppliers.production.remember(owner, 28);
    l.suppliers.production.loaded = true;
    l.review_workshops();
    l.suppliers.orders.update(w, &l.bots, 2000);
    let offer = l.suppliers.orders.maker(l.bots[0].id, 28).unwrap();
    assert_eq!(offer.owner, owner);
    assert_eq!(offer.capacity, 2);
    assert!(l.suppliers.orders.maker(owner, 28).is_none());
    assert!(l.suppliers.orders.maker(l.bots[0].id, 40).is_none());
    consignment::receive(w, &mut l.bots[0], 1864, 10);
    commit(&db, &mut l, 2500);
    let wallet = (l.bots[0].adena, l.bots[1].adena);
    let make = |l: &mut LivingWorld| manufacture::make(w, l, 0, owner, 28, 2, offer.price, 3000);
    l.bots[1].party_id = Some("recruited".into());
    assert_eq!(make(&mut l), None);
    l.bots[1].party_id = None;
    l.bots[1].phase = "hot".into();
    assert_eq!(make(&mut l), None);
    l.bots[1].phase = "cold".into();
    l.bots[1].loc_x += 3000;
    assert_eq!(make(&mut l), None);
    l.bots[1].loc_x -= 3000;
    l.bots[1].mp = 19.;
    assert_eq!(make(&mut l), None);
    assert_eq!((l.bots[0].adena, l.bots[1].adena), wallet);
    l.bots[1].mp = 35.;
    assert_eq!(make(&mut l), Some(true));
    let paid = 2 * offer.price;
    assert_eq!(l.bots[0].adena, wallet.0 - paid);
    assert_eq!(l.bots[1].adena, wallet.1 + paid);
    assert_eq!(l.bots[1].mp, 15.);
    assert_eq!(make(&mut l), None);
    assert_eq!(l.bots[0].spare(1878), 2);
    commit(&db, &mut l, 3500);
    let db = db.lock().unwrap();
    assert!(
        db.fetch_character_recipes(owner)
            .iter()
            .any(|(id, _)| *id == 28)
    );
    let row = db
        .load_bot_life_states()
        .into_iter()
        .find(|r| r.character_id == owner)
        .unwrap();
    let stats: Value = serde_json::from_str(&row.stats_json).unwrap();
    assert_eq!(stats["workshop"]["entries"][0]["fills"], 2);
    assert_eq!(stats["workshop"]["entries"][0]["earned"], paid);
    assert_eq!(stats["production"]["customers"], 1);
    assert_eq!(row.adena, wallet.1 + paid);
}
