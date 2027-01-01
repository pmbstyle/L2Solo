use super::*;
use l2_cold_world_core::rates::RateProfile;

fn prepared() -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld, Offer) {
    let (dir, db, mut l, q) = new_hunter();
    let w = data();
    l.suppliers.progression_cap = 78;
    l.spots = build_spots(w);
    l.earning_index = grounds::earning::Index::build(w, &l.spots, RateProfile::default());
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.hunt_prices.refresh(&l.suppliers, &l.market_counters);
    let s = l
        .spots
        .iter()
        .find(|s| s.npc_level == 42. && s.habitat.field > 0 && s.habitat.production > 0.)
        .unwrap();
    let b = &mut l.bots[0];
    b.kills = 24;
    b.adena = 50_000_000;
    b.party_id = None;
    sync_bot_spot_location(b, s, true);
    b.extra_stats.insert(
        "earning".into(),
        json!({"spotId":s.key,"shots":true,"shotsPerHour":222.12,"potionsPerHour":3.68}),
    );
    l.suppliers.review_shots(w, b, &l.market_counters);
    l.review_kit(w, 0, 5000);
    assert_eq!(l.work.kit_forecasts, 1);
    (dir, db, l, q)
}

#[test]
fn actual_field_and_open_inventory_edits_survive_checkpoint_but_not_a_kit_change() {
    let (_dir, _db, mut l, _) = prepared();
    let b = &mut l.bots[0];
    let before = kit::read(b).unwrap();
    assert_eq!(before.potions.line, 4);
    assert!(before.potions.target >= 4);
    let needs = Need::current(b).unwrap();
    assert_eq!(needs[2].minimum, before.potions.below_line());
    assert_eq!(needs[2].missing, before.potions.missing());
    let budget = gear::budget(&l.suppliers, b).unwrap();
    assert!(budget <= b.adena - before.reserve as i64);
    let saved = checkpoint::stats::encode(b, 5200);
    let mut stats: serde_json::Map<String, Value> = serde_json::from_str(&saved).unwrap();
    assert_eq!(stats["kitRates"].as_array().unwrap().len(), 9);
    b.provisions = KitPlan::restore(&mut stats);
    assert!(stats.get("nativeKit").is_none() && stats.get("kitRates").is_none());
    assert_eq!(kit::read(b).unwrap().reserve, before.reserve);
    let id = needs[2].id;
    b.bag.push(AddItemSpec {
        self_id: id,
        name: "potion".into(),
        amount: 11,
        enchant: 0,
        slot: 0,
        stackable: true,
    });
    assert_eq!(Need::current(b).unwrap()[2].minimum, 0);
    let restocked = kit::read(b).unwrap();
    assert_eq!(restocked.potions.current, before.potions.current + 11);
    assert_eq!(restocked.reserve, before.reserve);
    b.party_id = Some("party".into());
    assert!(kit::read(b).is_none());
    b.party_id = None;
    b.level += 1;
    assert!(kit::read(b).is_none());
    b.level -= 1;
    b.mob_id += 1;
    assert!(kit::read(b).is_none());
}

#[test]
fn solo_uncharged_answer_frees_reserve_for_shots_but_not_for_potions() {
    let (_dir, _db, mut l, _) = prepared();
    let b = &mut l.bots[0];
    b.extra_stats.get_mut("earning").unwrap()["shots"] = json!(false);
    ShotBudget::sync_field(b);
    let now = kit::read(b).unwrap();
    assert_eq!(now.shots.refill, 0);
    assert!(now.potions.refill > 0);
    assert_eq!(now.reserve, now.potions.refill as f64 * now.potions.list);
    assert_eq!(Need::current(b).unwrap()[1].missing, 0);
}

#[test]
fn survival_at_a_new_taxed_price_keeps_the_next_gear_goal_and_clan_deposit_safe() {
    let (_dir, _db, mut l, _) = prepared();
    let b = &mut l.bots[0];
    let action = Need::current(b).unwrap()[2];
    let potion = action.id;
    let available = b.spare(potion);
    if available > 0 {
        let mut paid = Bag::default();
        assert!(paid.spend(b, potion, available));
        b.spend_bag(paid);
    }
    let r = kit::read(b).unwrap();
    assert!(r.potions.refill >= 4);
    b.extra_stats
        .insert("money".into(), json!([50000, 0.00002, r.reserve, 400000]));
    let price = 2 * r.potions.list.max(1.) as i64;
    assert_eq!(kit::allowed(b, potion, price, 99999), r.potions.refill);
    b.adena = price * 5;
    let now = b.last_resolved_ms;
    b.extra_stats.insert("marketErrand".into(),json!({"town":"Giran","purpose":"clan","selfId":3031,"amount":1,"at":now,"tag":{"clanPart":price*3}}));
    assert_eq!(kit::allowed(b, potion, price, 99999), 2);
    assert_eq!(kit::allowed(b, potion, price, 1), 1);
    assert_eq!(kit::allowed(b, potion, 0, 99999), 0);
}

#[test]
fn a_repeat_review_reuses_only_the_fight_and_honours_changes_in_the_field() {
    let (_dir, _db, mut l, _) = prepared();
    let w = data();
    let read = |l: &LivingWorld| kit::read(&l.bots[0]).unwrap();
    let key = l.bots[0].spot_id.clone();
    let old = read(&l);
    assert_eq!(l.work.kit_reused, 0);
    l.review_kit(w, 0, 6_000);
    assert_eq!(l.work.kit_reused, 1);
    assert_eq!(read(&l).reserve, old.reserve);
    let b = &mut l.bots[0];
    b.extra_stats.get_mut("earning").unwrap()["potionsPerHour"] = json!(6.3);
    let id = Need::current(b).unwrap()[2].id;
    b.bag.push(AddItemSpec {
        self_id: id,
        name: String::new(),
        amount: 13,
        enchant: 0,
        slot: 0,
        stackable: true,
    });
    l.review_kit(w, 0, 7_000);
    assert_eq!(l.work.kit_reused, 2);
    assert_eq!(read(&l).potions.line, 7);
    assert_eq!(read(&l).potions.current, old.potions.current + 13);
    l.spots.iter_mut().find(|s| s.key == key).unwrap().spacing += 500.;
    l.review_kit(w, 0, 8_000);
    assert_eq!(l.work.kit_reused, 2);
    l.review_kit(w, 0, 9_000);
    assert_eq!(l.work.kit_reused, 3);
    let b = &mut l.bots[0];
    let equipped = b.profile.as_ref().unwrap().kit.clone();
    crate::game_server::bots::profile::refresh(b, w, equipped, &[], false);
    l.review_kit(w, 0, 10_000);
    assert_eq!(l.work.kit_reused, 3, "a new profile owns a new forecast");
    l.bots[0].party_id = Some("p".into());
    l.review_kit(w, 0, 11_000);
    assert_eq!(l.work.kit_reused, 3);
    assert_eq!(l.work.kit_forecasts, 7);
}

#[test]
fn stock_debits_only_wake_on_a_net_crossing_and_survive_checkpoint() {
    let (_dir, _db, mut l, _) = prepared();
    let b = &mut l.bots[0];
    let id = Need::current(b).unwrap()[2].id;
    let add = |amount| AddItemSpec {
        self_id: id,
        name: "potion".into(),
        amount,
        enchant: 0,
        slot: 0,
        stackable: true,
    };
    b.bag.push(add(4 - b.spare(id)));
    let debit = |bot: &mut BotState| {
        let mut d = crate::game_server::bots::loot::Bag::default();
        assert!(d.spend(bot, id, 1));
        bot.spend_bag(d);
    };
    b.next_review_ms = 600_000;
    b.decisions.mind.clear(situations::ALL);
    debit(b);
    b.bag.push(add(1));
    b.check_stock(&mut l.trace, 10_000);
    assert_eq!(b.next_review_ms, 600_000);
    assert_eq!(b.decisions.mind.woken, 0);
    debit(b);
    let mut saved = serde_json::from_str(&checkpoint::stats::encode(b, 10_001)).unwrap();
    b.decisions = situations::Decisions::restore(&mut saved);
    b.check_stock(&mut l.trace, 11_000);
    assert_eq!(b.decisions.mind.woken, situations::BUILD);
    assert!((11_500..13_000).contains(&b.next_review_ms));
    b.next_review_ms = 600_000;
    b.decisions.mind.clear(situations::ALL);
    debit(b);
    b.check_stock(&mut l.trace, 12_000);
    assert_eq!(b.next_review_ms, 600_000);
    assert_eq!(b.decisions.mind.woken, 0);
    assert!(!checkpoint::stats::encode(b, 12_000).contains("nativePreviousLines"));
}

#[test]
fn potion_threshold_excludes_a_clan_deposit_and_survives_saved_stats() {
    let (_dir, _db, mut l, _) = prepared();
    let b = &mut l.bots[0];
    let now = b.last_resolved_ms;
    b.extra_stats.insert(
        "wishSections".into(),
        json!({
            "at":12,"build":"other-fact","affordAt":{"at":120,"kind":"potions"},"bagAt":200
        }),
    );
    b.extra_stats.insert(
        "marketErrand".into(),
        json!({
            "town":"Giran","selfId":1061,"purpose":"clan","amount":1,"tag":{"clanPart":30},"at":now
        }),
    );
    let mut stats = serde_json::from_str(&checkpoint::stats::encode(b, now)).unwrap();
    b.decisions = situations::Decisions::restore(&mut stats);
    b.decisions.mind.clear(situations::ALL);
    b.next_review_ms = now + 90_000;
    b.adena = 149;
    b.check_money(&mut l.trace, now);
    assert_eq!(b.decisions.mind.woken, 0);
    b.adena = 150;
    b.check_money(&mut l.trace, now);
    assert_eq!(
        b.decisions.mind.woken,
        situations::BUILD | situations::EARNING
    );
    assert!(b.next_review_ms <= now + 2_000);
    assert_eq!(b.extra_stats["wishSections"]["build"], "other-fact");
    assert_eq!(b.extra_stats["wishSections"]["at"], 12);
    assert!(b.extra_stats["wishSections"].get("affordAt").is_none());
    assert_eq!(b.extra_stats["wishSections"]["bagAt"].as_f64(), Some(200.));
    b.decisions.mind.clear(situations::ALL);
    b.check_money(&mut l.trace, now);
    assert_eq!(b.decisions.mind.woken, 0);
    b.adena = 230;
    b.check_money(&mut l.trace, now);
    assert_eq!(b.decisions.mind.woken, situations::BUILD);
    assert!(b.extra_stats["wishSections"].get("bagAt").is_none());
}

#[test]
fn spending_below_a_held_row_wakes_once_even_when_the_plan_was_restored() {
    let (_dir, _db, mut l, _) = prepared();
    let b = &mut l.bots[0];
    b.extra_stats
        .insert("wishSections".into(), json!({"at":7,"fundedAt":340}));
    b.decisions = situations::Decisions::restore(&mut b.extra_stats);
    b.decisions.mind.clear(situations::ALL);
    b.adena = 340;
    b.check_money(&mut l.trace, 20_000);
    assert_eq!(b.decisions.mind.woken, 0);
    b.adena -= 1;
    b.check_money(&mut l.trace, 20_500);
    assert_eq!(b.decisions.mind.woken, situations::BUILD);
    assert!(b.extra_stats["wishSections"].get("fundedAt").is_none());
    b.decisions.mind.clear(situations::ALL);
    b.check_money(&mut l.trace, 21_000);
    assert_eq!(b.decisions.mind.woken, 0);
}
