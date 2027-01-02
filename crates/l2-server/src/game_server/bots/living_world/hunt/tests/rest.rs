use super::*;

fn resting_hunter() -> LivingWorld {
    let mut l = team(&[0]);
    l.suppliers = economy::Suppliers::build(world());
    l.hunt_prices.refresh(&l.suppliers, &l.market_counters);
    let b = &mut l.bots[0];
    b.hp = 100.;
    b.max_hp = 1000.;
    b.max_mp = 1200.;
    b.mp = 1200.;
    let p = b.profile.as_mut().unwrap();
    p.hp_regen = 4.;
    p.mp_regen = 0.3;
    p.tactics.rest_mana = true;
    p.kit.items.retain(|i| {
        !l2_bot_party_core::gear_potions::POTIONS
            .iter()
            .any(|p| p.self_id as u32 == i.self_id)
    });
    b.bag.push(crate::persistence::AddItemSpec {
        self_id: 1060,
        amount: 2,
        stackable: true,
        enchant: 0,
        slot: 0,
        name: String::new(),
    });
    l
}

#[test]
fn seated_cold_rest_uses_a_single_paid_dose_and_mana_can_veto_it() {
    let mut l = resting_hunter();
    let b = &mut l.bots[0];
    let mut bag = Bag::default();
    let trial = |b: &BotState, bag: &mut Bag| {
        recovery::rest_drink(b, bag, b.hp, b.mp, 1000, |_| Some(100.))
    };
    assert!(trial(b, &mut bag).is_none());
    b.extra_stats
        .insert("money".into(), json!([100, 0.01, 0, 0]));
    assert!(trial(b, &mut bag).is_none());
    b.extra_stats
        .insert("money".into(), json!([1_000_000, 0.000001, 0, 0]));
    b.mp = 0.;
    assert!(trial(b, &mut bag).is_none());
    b.mp = b.max_mp;
    b.party_id = Some("healer".into());
    assert!(trial(b, &mut bag).is_none());
    b.party_id = None;
    assert!(trial(b, &mut bag).unwrap().hot.is_some());
    assert_eq!(bag.amount(1060), -1);
    let before = b.spare(1060);
    let job = Job::solo(0);
    let d = job
        .resolve_priced(
            &l.bots,
            world(),
            6000,
            &RateProfile::default(),
            78,
            &l.hunt_prices,
        )
        .pop()
        .unwrap()
        .1;
    assert_eq!(d.fight.rest_drinks, 1);
    assert_eq!(d.fight.expenses.amount(1060), -1);
    assert_eq!(d.fight.rested_ms, 5000);
    assert_eq!(d.hp, 100. + 5. * 4. * 1.5 + 8.);
    assert_eq!(
        l.bots[0].spare(1060),
        before,
        "worker never mutates the bag"
    );
}

#[test]
fn visible_seated_recovery_crosses_visibility_once_and_reserves_combat_stock() {
    let (_guard, runtime) = crate::game_server::teleport::tests::setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let mut l = resting_hunter();
    let b = &mut l.bots[0];
    b.phase = "hot".into();
    b.extra_stats
        .insert("money".into(), json!([1_000_000, 0.000001, 0, 0]));
    let mut entries = serde_json::Map::new();
    entries.insert(
        "kitRates".into(),
        json!([1835, 0.0001, 2, 1060, 12, 0.002, -1, 2, 0]),
    );
    entries.insert("nativeKit".into(), json!({"class":b.class_id,"level":b.level,"target":b.mob_id,"party":false,"use":[35,1],"prices":[1000000,10,20,20,700,9]}));
    b.provisions = Some(economy::KitPlan::restore(&mut entries).unwrap());
    b.bag.push(crate::persistence::AddItemSpec {
        self_id: 1540,
        amount: 1,
        stackable: true,
        enchant: 0,
        slot: 0,
        name: String::new(),
    });
    s.sim.living = l;
    assert_eq!(recovery::seated_gain(&s, 0, 0.5).0, 3.);
    let mut out = Vec::new();
    for time in [1_000, 1_100, 2_100] {
        recovery::seated(&mut s, 0, 100., 1200., time, &mut out);
    }
    let b = &mut s.sim.living.bots[0];
    assert_eq!(b.spare(1060), 1);
    assert_eq!(b.spare(1540), 1);
    b.last_resolved_ms = 2100;
    Memory::import_timers(b);
    assert!(b.buffs.potion.is_none());
    let mut m = b.hunt.take().unwrap();
    assert_eq!(Periodic::tick(&mut m.potion, 1900), 8.);
    assert_eq!(Periodic::tick(&mut m.potion, 1900), 0.);
    m.release(b);
    assert_eq!(b.buffs.potion.as_ref().unwrap().at, 7_000);
    b.last_resolved_ms = 7_000;
    Memory::import_timers(b);
    let mut m = b.hunt.take().unwrap();
    assert_eq!(Periodic::tick(&mut m.potion, 14_000), 32.);
    m.release(b);
    assert!(b.buffs.potion.is_none());
    recovery::seated(&mut s, 0, 100., 1200., 22_000, &mut out);
    let l = &s.sim.living;
    assert_eq!(l.bots[0].spare(1060), 1, "last dose reserved for combat");
    assert_eq!(l.bots[0].spare(1540), 1, "instant heals are combat-only");
    assert_eq!(l.work.visible_rest_drinks, 1);
}
