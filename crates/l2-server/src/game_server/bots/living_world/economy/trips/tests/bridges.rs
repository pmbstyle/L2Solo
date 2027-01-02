use super::*;

fn trio(l: &mut LivingWorld) {
    let b = &mut l.bots[0];
    b.party_id = Some("native_party_123".into());
    b.kills = 40;
    for i in [100, 200] {
        let mut p = l.bots[0].clone();
        p.id += i;
        p.next_review_ms = i64::MAX;
        l.add_bot(p);
    }
    l.restore_hunting_parties();
    assert_eq!(l.hunting_party(l.bots[0].id).unwrap().len(), 3);
    assert!(l.bots[0].ordinary_party());
}

fn undress(b: &mut BotState) {
    b.adena = 2_000_000;
    b.profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .retain(|it| !matches!(it.slot, 7 | 14));
}

#[test]
fn a_funded_replacement_releases_only_the_buyer_and_is_charged_at_the_counter() {
    let (_dir, _store, mut l, _) = new_hunter();
    trio(&mut l);
    let b = &mut l.bots[0];
    undress(b);
    let Some(gear::bridges::Trip::Single(Bridge::Weapon, q, route)) =
        gear::bridges::find(data(), &l.suppliers, b)
    else {
        panic!("no bow available in {}", b.current_region);
    };
    let money = b.adena;
    l.service_hunters(data(), 2000);
    let b = &l.bots[0];
    assert_eq!(b.extra_stats["nativePartyExit"]["reason"], "weapon_bridge");
    assert_eq!(l.work.party_gear_exits, 1);
    assert!(b.party_id.is_none() && l.hunting_party(b.id).is_none());
    assert!(l.same_hunt(l.bots[1].id, l.bots[2].id));
    assert_eq!(b.adena, money - route.fee());
    assert_eq!(b.spare(q.id), 0);
    let order = b.errand.as_ref().unwrap();
    let encoded = serde_json::to_string(order).unwrap();
    let restored: Errand = serde_json::from_str(&encoded).unwrap();
    assert_eq!(restored.purchase_item(), Some(q.id));
    assert_eq!(restored.purpose(), "Equipment replacement");
    l.bots[0].errand = Some(Box::new(restored));
    for _ in 0..3 {
        let next = l.bots[0].errand.as_ref().unwrap();
        if next.seller.is_none() {
            break;
        }
        l.service_hunters(data(), next.due.max(l.suppliers.next_ms));
    }
    let b = &l.bots[0];
    assert_eq!(b.adena, money - route.fee() - q.price);
    assert_eq!(b.spare(q.id), 1);
    assert_eq!(l.work.npc_purchases, 1);
    assert!(l.same_hunt(l.bots[1].id, l.bots[2].id));
}

#[test]
fn a_changed_quote_or_a_new_weapon_cancels_the_bridge_without_charging_twice() {
    let (_dir, _store, mut l, _) = new_hunter();
    trio(&mut l);
    let b = &mut l.bots[0];
    let kit = b.profile.as_ref().unwrap().kit.clone();
    undress(b);
    let Some(gear::bridges::Trip::Single(_, q, _)) = gear::bridges::find(data(), &l.suppliers, b)
    else {
        panic!()
    };
    b.party_id = None;
    assert!(gear::bridges::resolve(data(), &l.suppliers, b, q.at, q.npc, q.id, q.price).is_some());
    assert!(
        gear::bridges::resolve(data(), &l.suppliers, b, q.at, q.npc + 1, q.id, q.price).is_none()
    );
    assert!(
        gear::bridges::resolve(data(), &l.suppliers, b, q.at, q.npc, q.id, q.price - 1).is_none()
    );
    b.profile.as_mut().unwrap().kit = kit;
    assert!(gear::bridges::resolve(data(), &l.suppliers, b, q.at, q.npc, q.id, q.price).is_none());
}

#[test]
fn a_poor_hunter_or_a_fight_in_progress_keeps_the_group() {
    let (_dir, _store, mut l, _) = new_hunter();
    trio(&mut l);
    let b = &mut l.bots[0];
    undress(b);
    b.adena = 1;
    assert!(gear::bridges::find(data(), &l.suppliers, b).is_none());
    let id = b.id;
    l.service_hunters(data(), 2000);
    assert!(l.hunting_party(id).is_some());
    let b = &mut l.bots[0];
    b.adena = 2_000_000;
    b.next_review_ms = 2999;
    b.kill_progress = 0.5;
    l.service_hunters(data(), 3000);
    assert!(l.hunting_party(id).is_some());
    assert_eq!(l.work.party_gear_exits, 0);
    assert!(l.bots[0].errand.is_none());
}

#[test]
fn a_ready_bridge_is_serviced_before_recruitment_but_a_poor_hunter_can_join() {
    for funded in [false, true] {
        let (_dir, _store, mut l, _) = new_hunter();
        let b = &mut l.bots[0];
        b.kills = 10;
        let mut other = b.clone();
        other.id += 90;
        other.next_review_ms = i64::MAX;
        undress(b);
        if !funded {
            b.adena = 0;
        }
        let id = b.id;
        l.add_bot(other);
        l.last_tick_ms = 900;
        l.form_hunts(5, Some(data()));
        assert_eq!(l.hunting_party(id).is_some(), !funded);
        if funded {
            assert_eq!(l.work.party_recruit_deferred, 1);
            l.service_hunters(data(), 7000);
            assert!(matches!(
                l.bots[0].errand.as_deref().and_then(|t| t.seller),
                Some(Seller::Bridge { .. })
            ));
            assert_eq!(l.work.party_gear_exits, 0);
        }
    }
}

#[test]
fn the_objective_marker_is_specific_to_a_party_and_does_not_interrupt_its_next_pull() {
    let (_dir, _store, mut l, _) = new_hunter();
    trio(&mut l);
    let id = l.bots[0].id;
    for b in &mut l.bots[1..] {
        b.extra_stats
            .insert("equipmentPlan".into(), json!({"partyNeed":"required"}));
        b.extra_stats.insert(
            "partyRequest".into(),
            json!({"status":"open","priority":"required"}),
        );
    }
    l.bots[0]
        .extra_stats
        .insert("partyNeedEnded".into(), json!("native_party_999"));
    l.review_stay(data(), 0, 2000, 78);
    assert!(l.hunting_party(id).is_some());
    l.bots[0]
        .extra_stats
        .insert("partyNeedEnded".into(), json!("native_party_123"));
    l.bots[1].kill_progress = 0.2;
    l.review_stay(data(), 0, 3000, 78);
    assert!(l.hunting_party(id).is_some());
    l.bots[1].kill_progress = 0.;
    l.review_stay(data(), 0, 4000, 78);
    assert!(l.hunting_party(id).is_none());
    assert_eq!(l.work.party_objective_exits, 1);
    assert!(l.same_hunt(l.bots[1].id, l.bots[2].id));
    assert!(l.bots[0].extra_stats.get("partyNeedEnded").is_none());
}

#[test]
fn unloading_leaves_the_ordinary_roster_only_after_the_walk_is_booked() {
    let (_dir, store, mut l, _) = new_hunter();
    trio(&mut l);
    let b = &mut l.bots[0];
    b.profile.as_mut().unwrap().ammo.arrow = 0;
    b.adena = 0;
    let id = b.id;
    let w = data();
    let mut db = store.lock().unwrap();
    let rows = db
        .add_item(
            id,
            AddItemSpec {
                self_id: 6397,
                name: w.item_wire[&6397].name.clone(),
                amount: 56,
                enchant: 0,
                slot: 0,
                stackable: false,
            },
        )
        .unwrap();
    for r in rows {
        b.apply_receipt(r);
    }
    drop(db);
    assert!(!l.suppliers.would_stay(w, b));
    l.service_hunters(data(), 2000);
    assert!(l.bots[0].errand.is_some());
    assert!(l.hunting_party(id).is_none());
    assert_eq!(l.work.party_bag_trips, 1);
    assert_eq!(
        l.bots[0].extra_stats["nativePartyExit"]["reason"],
        "bag_full"
    );
    assert!(l.same_hunt(l.bots[1].id, l.bots[2].id));
}

#[test]
fn a_queued_purchase_is_not_rescored_and_does_not_push_back_its_deadline() {
    let (_dir, _store, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.kills = 10;
    undress(b);
    b.next_review_ms = 901;
    l.last_tick_ms = 900;
    for _ in 0..3 {
        l.form_hunts(5, Some(data()));
    }
    assert_eq!(l.bots[0].next_review_ms, 901);
    assert_eq!(l.work.party_recruit_checks, 1);
    assert_eq!(l.work.party_recruit_deferred, 1);
    assert_eq!(l.work.party_recruit_gear, 1);
    assert_eq!(l.work.party_recruit_waiting, 2);
    l.service_hunters(data(), 1000);
    assert_eq!(l.work.party_recruit_service, 1);
    assert!(l.bots[0].recruit_review.is_none());
    assert!(matches!(
        l.bots[0].errand.as_deref().and_then(|e| e.seller),
        Some(Seller::Bridge { .. })
    ));
}

#[test]
fn release_of_a_town_place_wakes_the_waiting_recruit_without_another_inventory_poll() {
    let (_dir, _db, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    undress(b);
    b.kills = 10;
    b.recruit_review = Some(RecruitCheck::Queued);
    let mut other = b.clone();
    other.id += 20;
    other.profile.as_mut().unwrap().ammo.arrow = 0;
    l.service_hunters(data(), 1000);
    l.bots[0].errand.as_mut().unwrap().due = 300_000;
    l.add_bot(other);
    l.service_hunters(data(), 2000);
    assert_eq!(l.bots[1].recruit_review, Some(RecruitCheck::Counter));
    for n in 3..40 {
        l.service_hunters(data(), n * 1000);
    }
    assert_eq!(l.work.party_recruit_busy, 1);
    l.bots[0].errand = None;
    l.service_hunters(data(), 40_000);
    assert!(l.bots[1].recruit_review.is_none());
    assert!(l.bots[1].errand.is_some());
    assert_eq!(l.work.party_recruit_service, 2);
}

#[test]
fn a_level_gap_wakes_the_peer_once_and_keeps_it_in_the_current_fight() {
    let (_dir, _store, mut l, _) = new_hunter();
    trio(&mut l);
    for b in &mut l.bots {
        b.level = 55;
        b.decisions.mind.clear(situations::ALL);
    }
    l.review_stay(data(), 0, 1_000, 78);
    assert_eq!(l.work.party_stay_reviews, 0);
    l.bots[0].level = 12;
    l.bots[2].kill_progress = 0.2;
    let mut due = vec![];
    l.party_levels_changed(1, 1500, &mut due);
    l.party_levels_changed(2, 1500, &mut due);
    assert_eq!(due, vec![0]);
    assert_eq!(l.bots[0].decisions.mind.woken, situations::STAY);
    l.review_stay(data(), 0, 2_000, 78);
    assert!(l.bots[0].party_id.is_some());
    assert_eq!(l.work.party_stay_reviews, 0);
    l.bots[2].kill_progress = 0.;
    l.review_stay(data(), 0, 2_500, 78);
    assert_eq!(l.work.party_stay_reviews, 1);
    assert_eq!(l.work.party_xp_exits, 1);
    assert!(l.bots[0].party_id.is_none());
    assert!(l.bots[0].extra_stats.get("partyOutleveled").is_none());
    assert!(l.same_hunt(l.bots[1].id, l.bots[2].id));
    assert_eq!(
        l2_party_core::valid_member_indexes(&[12., 55., 55.]),
        [0, 1, 2]
    );
}

#[test]
fn an_off_class_starter_and_a_spare_ng_dagger_still_need_a_grade() {
    let (_dir, _store, mut l, _) = new_hunter();
    let w = data();
    let b = &mut l.bots[0];
    b.class_id = 8;
    b.role = "dagger".into();
    b.kills = 10;
    b.adena = 2_000_000;
    let p = b.profile.as_mut().unwrap();
    p.ammo.arrow = 0;
    let weapon = p
        .kit
        .items
        .iter_mut()
        .find(|it| it.equipped && matches!(it.slot, 7 | 14))
        .unwrap();
    weapon.self_id = 2369;
    weapon.slot = 7;
    let mut dagger = weapon.clone();
    dagger.equipped = false;
    dagger.slot = 0;
    dagger.self_id = 10;
    dagger.id += 999;
    p.kit.items.push(dagger);
    let Some(gear::bridges::Trip::Single(_, q, _)) = gear::bridges::first_grade(w, &l.suppliers, b)
    else {
        panic!("missing funded dagger")
    };
    assert_eq!(
        w.static_world.get_item_meta(q.id).unwrap().kind,
        "Weapon.Knife"
    );
    b.profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .last_mut()
        .unwrap()
        .self_id = q.id;
    assert!(gear::bridges::first_grade(w, &l.suppliers, b).is_none());
}

#[test]
fn first_grade_rechecks_sale_at_the_counter_without_selling_on_a_failed_quote() {
    let (_dir, _store, mut l, _) = new_hunter();
    let w = data();
    let b = &mut l.bots[0];
    b.kills = 50;
    b.adena = 2_000_000;
    let p = b.profile.as_mut().unwrap();
    let bow = p
        .kit
        .items
        .iter_mut()
        .find(|v| v.equipped && matches!(v.slot, 7 | 14))
        .unwrap();
    bow.self_id = 14;
    let mut shirt = bow.clone();
    shirt.equipped = false;
    shirt.slot = 0; // a previous paperdoll replacement
    shirt.self_id = 21;
    shirt.id += 999;
    shirt.enchant = 0;
    p.kit.items.push(shirt.clone());
    p.ammo.arrow = 17;
    b.bag.push(crate::persistence::AddItemSpec {
        self_id: 17,
        name: "Wooden Arrow".into(),
        amount: 100,
        enchant: 0,
        slot: 0,
        stackable: true,
    });
    assert!(!b.empty_quiver());
    let load = b.inventory_limits(w).unwrap().1;
    b.profile.as_mut().unwrap().max_load = 2. * load;
    let Some(gear::bridges::Trip::Single(_, q, _)) = gear::bridges::first_grade(w, &l.suppliers, b)
    else {
        panic!("room after selling shirt")
    };
    assert_eq!(quantity(w, b, q.id, q.price, 1), 0);
    assert!(gear::bridges::resolve(w, &l.suppliers, b, q.at, q.npc, q.id, q.price + 1).is_none());
    b.commissions.push((21, Some(shirt.id)));
    assert!(gear::bridges::resolve(w, &l.suppliers, b, q.at, q.npc, q.id, q.price).is_none());
    assert_eq!(b.adena, 2_000_000);
    assert_eq!(b.spare(21), 1);
    b.commissions.clear();
    l.service_hunters(w, 2000);
    let due = l.bots[0].errand.as_ref().unwrap().due;
    l.service_hunters(w, due + 1000);
    let b = &l.bots[0];
    assert_eq!(b.spare(21), 0);
    assert_eq!(b.spare(q.id), 1);
    assert_eq!(l.work.objects_sold, 1);
    assert!(b.inventory_limits(w).unwrap().1 < load);
}

#[test]
fn first_d_weapon_uses_a_paid_gate_even_when_optional_trips_are_full() {
    let (_dir, _store, mut l, _) = new_hunter();
    let w = data();
    // A 45 Hawkeye who has outgrown his bow. Keep the real Giran sellers
    // but put the hunter in Gludio, with the ordinary shopping slot taken.
    l.suppliers.towns.retain(|name, _| *name == "Giran");
    l.suppliers.equipment = gear::vendors::Index::build(w, &l.suppliers.towns);
    let b = &mut l.bots[0];
    b.kills = 50;
    b.current_region = "Gludio".into();
    (b.loc_x, b.loc_y, b.loc_z) = (-12787, 122779, -3112);
    (b.spot_x, b.spot_y, b.spot_z) = here(b);
    let p = b.profile.as_mut().unwrap();
    let bow = p
        .kit
        .items
        .iter_mut()
        .find(|v| v.equipped && matches!(v.slot, 7 | 14))
        .unwrap();
    bow.self_id = 14;
    p.ammo.arrow = 17;
    b.bag.push(crate::persistence::AddItemSpec {
        self_id: 17,
        name: "Wooden Arrow".into(),
        amount: 100,
        enchant: 0,
        slot: 0,
        stackable: true,
    });
    b.adena = 1;
    assert!(gear::bridges::first_grade(w, &l.suppliers, b).is_none());
    b.adena = 1_500_000;
    let Some(gear::bridges::Trip::Single(_, q, route)) =
        gear::bridges::first_grade(w, &l.suppliers, b)
    else {
        panic!("funded D bow")
    };
    assert_eq!(
        w.static_world
            .get_item_meta(q.id)
            .unwrap()
            .rank
            .to_ascii_lowercase(),
        "d"
    );
    assert!(route.fee() > 0 && route.via.unwrap().transit > 0);
    let money = b.adena;
    let mut other = b.clone();
    other.id += 999;
    assert!(depart(&mut other, q.at, Some(q.seller()), route, 1000));
    other.errand.as_mut().unwrap().due = i64::MAX;
    l.add_bot(other);
    l.service_hunters(w, 2000);
    let b = &l.bots[0];
    let order = b
        .errand
        .as_ref()
        .expect("D should not wait for optional trips");
    assert_eq!(order.purchase_item(), Some(q.id));
    assert_eq!(b.adena, money - route.fee());
    assert_eq!(b.spare(q.id), 0);
    let due = order.due;
    l.service_hunters(w, due + 1000);
    let b = &l.bots[0];
    assert_eq!(b.spare(q.id), 1);
    assert_eq!(b.adena, money - route.fee() - q.price);
    assert!(gear::bridges::first_grade(w, &l.suppliers, b).is_none());
}
