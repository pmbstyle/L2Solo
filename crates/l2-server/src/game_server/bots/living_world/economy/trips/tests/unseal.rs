use super::*;

fn sealed(db: &mut WorldStore, b: &mut BotState, source: u32, enchant: i16) -> i64 {
    let row = db
        .add_item(
            b.id,
            AddItemSpec {
                self_id: source,
                name: data().item_wire[&source].name.clone(),
                slot: data().item_wire[&source].slot as i32,
                amount: 1,
                enchant,
                stackable: false,
            },
        )
        .unwrap()
        .into_iter()
        .find(|i| i.self_id == source && i.enchant == enchant)
        .unwrap();
    let id = row.id;
    b.apply_receipt(row);
    id
}

#[test]
fn a_paid_round_trip_converts_only_the_reviewed_objects_and_survives_a_rollback() {
    let (_d, store, mut l, _) = new_hunter();
    let w = data();
    let at = l.suppliers.mammon.unwrap();
    assert_eq!(at, (83482, 149266, -3405));
    let b = &mut l.bots[0];
    b.phase = "cold".into();
    b.party_id = None;
    b.level = 64;
    b.adena = 1_000_000;
    b.karma = 0;
    let field = (17055, 144979, -3024);
    (b.loc_x, b.loc_y, b.loc_z) = field;
    (b.spot_x, b.spot_y, b.spot_z) = field;
    let id = b.id;
    let mut db = store.lock().unwrap();
    let own = sealed(&mut db, b, 612, 7);
    let reserved = sealed(&mut db, b, 612, 3);
    b.commissions.push((612, Some(reserved)));
    let extra = sealed(&mut db, b, 6674, 1);
    b.extra_stats.insert(
        "equipmentPlan".into(),
        json!({"target":{"selfId":5710},
        "unseal":{"sourceId":612,"productId":5710}}),
    );
    let old_items = db.load_items(id).unwrap();
    let route = Route::town(b, here(b), at, false).unwrap();
    let fee = route.fee();
    assert!(fee > 0);
    let now = 2000;
    l.service_hunters(w, now);
    let b = &l.bots[0];
    assert_eq!(l.work.unseal_trips, 1);
    assert_eq!(b.adena, 1_000_000 - fee);
    let trip = b.errand.as_ref().unwrap();
    assert_eq!(trip.purpose(), "Blacksmith of Mammon");
    assert_eq!(trip.goal, at);
    let due = trip.due;
    let saved = serde_json::to_string(trip).unwrap();
    l.bots[0].errand = Some(serde_json::from_str(&saved).unwrap());
    l.service_hunters(w, due - 1000);
    assert_eq!(l.work.unsealed_items, 0);
    assert_eq!(db.load_items(id).unwrap(), old_items);
    l.service_hunters(w, due + 1000);
    assert_eq!(l.work.unsealed_items, 2);
    let b = &l.bots[0];
    assert_eq!(b.errand.as_ref().unwrap().goal, field);
    assert_eq!(b.spare(612), 1);
    assert_eq!(b.spare(5710), 1);
    assert_eq!(b.spare(6373), 1);
    assert_eq!(b.adena, 1_000_000 - fee);
    let rows = l.snapshot_rows(&l.bots, due + 1200);
    db.set_item_enchant(id, extra, 2).unwrap();
    assert!(l.commit_snapshot(&mut db, &rows, &[]).is_err());
    assert!(
        db.load_items(id)
            .unwrap()
            .iter()
            .any(|i| i.id == own && i.self_id == 612)
    );
    db.set_item_enchant(id, extra, 1).unwrap();
    l.commit_snapshot(&mut db, &rows, &[]).unwrap();
    let held = db.load_items(id).unwrap();
    assert_eq!(held.len(), old_items.len());
    assert!(
        held.iter()
            .any(|r| r.id == own && r.enchant == 7 && r.self_id == 5710)
    );
    assert!(
        held.iter()
            .any(|r| r.id == reserved && r.enchant == 3 && r.self_id == 612)
    );
    assert!(
        held.iter()
            .any(|r| r.id == extra && r.enchant == 1 && r.self_id == 6373)
    );
    assert!(l.bots[0].bag.is_empty());
    assert_eq!(db.load_bot_life_states()[0].adena, 1_000_000 - fee);
}

#[test]
fn no_personal_detour_for_a_group_karma_or_an_absent_station() {
    for mode in 0..3 {
        let (_d, store, mut l, _) = new_hunter();
        let b = &mut l.bots[0];
        b.phase = "cold".into();
        b.adena = 2_000_000;
        b.party_id = (mode == 0).then(|| "party".into());
        b.karma = if mode == 1 { 1 } else { 0 };
        if mode == 2 {
            l.suppliers.mammon = None;
        }
        sealed(&mut store.lock().unwrap(), b, 612, 0);
        l.service_hunters(data(), 2000);
        assert_eq!(l.work.unseal_trips, 0);
        assert_eq!(l.bots[0].spare(612), 1);
    }
}
