use super::*;
use situations::{ALL, BUILD, LINES, REBUFF};

fn pending(b: &BotState) -> Value {
    let stats: Value = serde_json::from_str(&bot_life_row(b, 7000).stats_json).unwrap();
    stats["nativeOutcomes"].clone()
}

#[test]
fn the_ordered_leg_does_not_cancel_the_plan_before_the_last_receipt() {
    for refused in [false, true] {
        let (_guard, _store, mut l, q) = new_hunter();
        l.service_hunters(data(), 2000);
        let b = &mut l.bots[0];
        let trip = b.errand.as_mut().unwrap();
        trip.planned = Some(q.id);
        let due = trip.due;
        if refused {
            trip.seller = Some(Seller::Npc(u32::MAX));
        }
        // A restarted leg still knows why it left.
        b.errand = serde_json::from_value(serde_json::to_value(&b.errand).unwrap()).unwrap();
        b.decisions.mind.clear(ALL);
        b.extra_stats.insert(
            "nativePurchase".into(),
            json!({"item":q.id,"price":q.price,"npc":q.npc}),
        );
        l.service_hunters(data(), due);
        let b = &mut l.bots[0];
        assert_eq!(
            b.decisions.mind.woken & (BUILD | LINES | REBUFF),
            LINES | REBUFF
        );
        assert_eq!(b.spare(q.id) > 0, !refused);
        assert_eq!(wishes::preferred_item(b), refused.then_some(q.id));
        let outcome = if refused {
            "goal_failed:visit"
        } else {
            "goal_done:goal"
        };
        assert_eq!(pending(b), json!([outcome]));
        b.flush_outcomes(&mut l.trace, due + 1);
        assert_ne!(b.decisions.mind.woken & BUILD, 0);
        assert!(pending(b).is_null());
    }
}

#[test]
fn a_closed_town_refuses_the_order_without_announcing_an_arrival() {
    let (_guard, _store, mut l, q) = new_hunter();
    l.service_hunters(data(), 2000);
    let b = &mut l.bots[0];
    b.errand.as_mut().unwrap().planned = Some(q.id);
    b.extra_stats
        .insert("nativePurchase".into(), json!({"item":q.id}));
    b.decisions.mind.clear(ALL);
    b.karma = 5000;
    l.service_hunters(data(), 3000);
    let b = &l.bots[0];
    assert!(b.errand.is_none());
    assert_eq!(b.spare(q.id), 0);
    assert_eq!(pending(b), json!(["goal_failed"]));
    assert_eq!(b.decisions.mind.woken & (BUILD | LINES | REBUFF), 0);
}

#[test]
fn a_quiet_save_has_a_cash_threshold_and_a_bounded_lifetime() {
    let (_dir, _st, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.decisions.mind.clear(ALL);
    b.adena = 100;
    b.extra_stats
        .insert("nativePurchase".into(), json!({"at":2000,"gap":44}));
    b.extra_stats
        .insert("money".into(), json!([1000, 0.001, 5, 1000]));
    b.extra_stats.insert(
        "wishSections".into(),
        json!({"affordAt":{"at":1005,"kind":"focus"}}),
    );
    let wait = |b: &BotState, now| matches!(wishes::held(data(), &l.suppliers, b, now), Some(None));
    assert!(wait(b, 12000));
    assert!(!wait(b, 1999));
    assert!(!wait(b, 602000));
    b.adena = 1005;
    assert!(!wait(b, 12000));
    b.adena = 900;
    b.signal(&mut l.trace, situations::Event::LowShots, 13000);
    assert!(!wait(b, 13000));
}

#[test]
fn a_quiet_empty_plan_waits_only_while_both_live_and_saved_reserves_block_gear() {
    let (_dir, _st, mut l, _) = new_hunter();
    let b = &mut l.bots[0];
    b.decisions.mind.clear(ALL);
    b.adena = 1;
    b.extra_stats
        .insert("nativePurchase".into(), json!({"at":2000,"gap":0}));
    b.extra_stats
        .insert("money".into(), json!([1000, 0.001, 10_000, 0]));
    b.extra_stats
        .insert("wishSections".into(), json!({"at":2000}));
    let wait = |b: &BotState| matches!(wishes::held(data(), &l.suppliers, b, 12000), Some(None));
    assert!(wait(b));
    b.extra_stats.get_mut("wishSections").unwrap()["affordAt"] = json!({"at":2,"kind":"potions"});
    b.adena = 2;
    assert!(!wait(b));
    b.adena = 1;
    b.extra_stats.get_mut("money").unwrap()[2] = json!(1);
    assert!(!wait(b));
    b.extra_stats.get_mut("money").unwrap()[2] = json!(10000);
    b.signal(&mut l.trace, situations::Event::LowShots, 13000);
    assert!(!wait(b));
}
