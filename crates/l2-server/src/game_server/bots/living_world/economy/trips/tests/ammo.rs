use super::*;

#[test]
fn overloaded_archer_sells_duplicate_shields_and_buys_real_arrows_at_the_counter() {
    let (_dir, store, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    let p = b.profile.as_mut().unwrap();
    p.ammo.rank = "none";
    p.ammo.arrow = 17;
    let (slots, load, _, _) = b.inventory_limits(data()).unwrap();
    let shield = &data().item_wire[&19];
    let before = b.adena;
    let mut db = store.lock().unwrap();
    for (n, enchant) in [(6, 0), (1, 1)] {
        for row in db.add_item(b.id, AddItemSpec {
            self_id: 19, amount: n, name: shield.name.clone(),
            enchant, slot: 8, stackable: false,
        }).unwrap() {
            b.apply_receipt(row);
        }
    }
    drop(db);
    // The seven shields leave no load allowance until the NPC sale.
    b.profile.as_mut().unwrap().max_load = 2. * (load + 6. * shield.mass);
    assert_eq!(b.inventory_limits(data()).unwrap().0, slots + 7);
    assert_eq!(quantity(data(), b, 17, 1, 1), 0);
    assert_eq!(destination(data(), &l.suppliers, b).unwrap().id, 17);
    l.service_hunters(data(), 2000);
    let due = l.bots[0].errand.as_ref().unwrap().due;
    assert_eq!(l.bots[0].spare(19), 7);
    assert!(l.bots[0].empty_quiver());
    l.service_hunters(data(), due);
    let b = &l.bots[0];
    assert!(b.spare(17) > 0);
    assert_eq!(b.spare(19), 2);
    assert!(b.profile.as_ref().unwrap().kit.items.iter()
        .any(|r| r.self_id == 19 && r.enchant == 1));
    assert_eq!(b.adena + l.work.npc_spent as i64, before + l.work.npc_income as i64);
    assert_eq!(l.work.objects_sold, 5);
}

fn wizard(l: &mut LivingWorld, level: i32, rank: &'static str) {
    let b = &mut l.bots[0];
    b.class_id = 12;
    b.level = level;
    // A role borrowed from a party must not change the weapon family.
    b.role = "puller".into();
    let p = b.profile.as_mut().unwrap();
    p.ammo.rank = rank;
    p.ammo.spirit = 2;
    p.ammo.arrow = 0;
    b.adena = 500_000;
    b.kills = 3;
}

fn review(l: &mut LivingWorld) -> u32 {
    let b = &mut l.bots[0];
    l.suppliers.review_shots(data(), b, &l.market_counters);
    Need::current(b).unwrap()[1].id
}

fn grant(b: &mut BotState, id: u32, count: i64) {
    b.bag.push(AddItemSpec {
        self_id: id,
        amount: count,
        stackable: true,
        slot: 0,
        enchant: 0,
        name: String::new(),
    });
}

#[test]
fn forecasts_switch_on_grade_or_level_and_honor_whole_charges() {
    let (_dir, _store, mut l, q) = new_hunter();
    wizard(&mut l, 52, "c");
    let plain = shots::shot_id_for(ShotKind::Spiritshot, "c") as u32;
    let blessed = shots::shot_id_for(ShotKind::BlessedSpiritshot, "c") as u32;
    l.suppliers.workshops.by_item.insert(
        blessed,
        vec![Offer {
            id: blessed,
            price: 40,
            available: 1000,
            ..q
        }],
    );
    assert_eq!(review(&mut l), blessed);
    let b = &mut l.bots[0];
    assert!(b.shot_budget.funds(blessed, 251));
    assert!(!b.shot_budget.funds(blessed, 252));
    grant(b, plain, 3);
    grant(b, blessed, 1);
    assert_eq!(
        Need::current(b).unwrap()[1].id,
        plain,
        "one blessed shot is not a charge"
    );
    grant(b, blessed, 1);
    let mut bag = Bag::default();
    assert!(bag.charge_hunt(b, true).blessed_spiritshot);
    assert_eq!(bag.amount(blessed), -2);
    assert!(bag.charge_hunt(b, true).spiritshot);
    assert_eq!(bag.amount(plain), -2);
    assert!(!bag.charge_hunt(b, true).spiritshot);
    assert!(b.shot_budget.current(b));
    b.level += 1;
    assert!(!b.shot_budget.current(b));
    review(&mut l);
    wizard(&mut l, 53, "b");
    assert!(!l.bots[0].shot_budget.current(&l.bots[0]));
    let item = review(&mut l);
    assert!(matches!(item, 2512 | 3950));
}

#[test]
fn unaffordable_hunt_does_not_drain_an_emergency_stack_or_stop_raid_use() {
    let (_dir, _store, mut l, _) = new_hunter();
    wizard(&mut l, 1, "s");
    let plain = shots::shot_id_for(ShotKind::Spiritshot, "s") as u32;
    grant(&mut l.bots[0], plain, 5);
    assert_eq!(review(&mut l), plain);
    let b = &mut l.bots[0];
    assert!(!b.shot_budget.funds(plain, 1000));
    let mut bag = Bag::default();
    assert!(!bag.charge_hunt(b, true).spiritshot);
    assert_eq!(bag.amount(plain), 0);
    b.observing_raid = Some(123);
    assert!(bag.charge_hunt(b, true).spiritshot);
    assert_eq!(bag.amount(plain), -2);
}

#[test]
fn busy_town_defers_optional_planning_without_stranding_an_empty_bow() {
    let (_dir, _store, mut l, arrows) = new_hunter();
    let mut left = 12;
    let q = l
        .review_purchase(data(), 0, 3000, &mut left, false)
        .unwrap()
        .unwrap();
    assert_eq!(q.id, arrows.id);
    assert_eq!(l.work.wish_busy, 0);
    assert_eq!(left, 12);

    wizard(&mut l, 45, "c");
    let _ = review(&mut l);
    let b = &mut l.bots[0];
    for n in Need::current(b).unwrap() {
        if n.id > 0 && n.minimum > 0 {
            grant(b, n.id, n.minimum);
        }
    }
    b.extra_stats
        .insert("money".into(), json!([1234, 0.001, 0, 400]));
    let before = b.adena;
    assert!(
        l.review_purchase(data(), 0, 4000, &mut left, false)
            .is_none()
    );
    assert_eq!(l.work.wish_busy, 1);
    assert_eq!(left, 12);
    assert_eq!(l.work.wish_reviews, 0);
    let b = &l.bots[0];
    assert_eq!(b.adena, before);
    assert_eq!(b.extra_stats["money"][3], 400);
    assert!((19_000..49_000).contains(&b.next_review_ms));
}

#[test]
fn held_charge_policy_follows_the_solo_field_through_visibility_and_ends_at_a_party() {
    let (_dir, _store, mut l, _) = new_hunter();
    wizard(&mut l, 52, "c");
    let id = shots::shot_id_for(ShotKind::Spiritshot, "c") as u32;
    let b = &mut l.bots[0];
    b.party_id = None;
    b.spot_id = "training".into();
    b.extra_stats
        .insert("earning".into(), json!({"shots":false,"spotId":"training"}));
    grant(b, id, 10);
    review(&mut l);
    let b = &mut l.bots[0];
    let mut cold = Bag::default();
    assert_eq!(Need::current(b).unwrap()[1].missing, 0);
    assert!(!cold.charge_hunt(b, true).spiritshot);
    b.phase = "hot".into();
    assert!(!b.charge_visible_hunt(true).spiritshot);
    assert_eq!(b.spare(id), 10);
    b.party_id = Some("one".into());
    assert!(b.charge_visible_hunt(true).spiritshot);
    assert_eq!(b.spare(id), 8);
    b.party_id = None;
    b.spot_id = "other".into();
    ShotBudget::sync_field(b);
    assert!(cold.charge_hunt(b, true).spiritshot);
    assert_eq!(cold.amount(id), -2);
}
