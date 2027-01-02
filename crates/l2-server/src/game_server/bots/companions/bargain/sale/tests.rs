use super::*;
use crate::game_server::{
    CHAT_TELL,
    bots::companions::dialogue::tests::{
        gear::{ask, party},
        gifts::{add, durable, setup, total},
    },
    clan::tests::setup_clan_runtime,
};

fn deal(s: &WorldState) -> Reservation {
    **s.sessions[&1].bot_dialogue.sale.as_ref().unwrap()
}
fn offer(r: &GameRuntime, s: &mut WorldState, id: i64, obj: i64) -> Reservation {
    let reply = ask(r, s, CHAT_TELL, id, &format!("quote #{obj}"));
    assert!(reply.contains("accept price"), "{reply}");
    deal(s)
}

#[test]
fn a_private_backpack_quote_locks_one_item_and_settles_at_the_agreed_price_once() {
    let (_dir, r) = setup_clan_runtime("private-sale");
    let mut s = r.state.lock().unwrap();
    let (id, buyer, obj) = setup(&r, &mut s);
    party(&mut s, id, buyer);
    let q = offer(&r, &mut s, id, obj);
    assert_eq!(q.quote.object, obj);
    assert_eq!(q.quote.total, q.terms.desired);
    assert!(q.terms.min > 0);
    let price = q.terms.min;
    let money = add(&r, &mut s, buyer, 57, price + 1500, true);
    let old = total(&r, buyer, 57);
    assert!(ask(&r, &mut s, CHAT_TELL, id, "open deal").contains("first"));
    assert!(s.sessions[&1].active_trade.is_none());
    assert!(ask(&r, &mut s, CHAT_TELL, id, &format!("give #{obj} 1")).contains("finish"));
    assert!(ask(&r, &mut s, CHAT_TELL, id, &format!("counter {price}")).contains("accept price"));
    assert_eq!(deal(&s).round, 1);
    assert!(ask(&r, &mut s, CHAT_TELL, id, "accept price").contains("Agreed"));
    assert_eq!(deal(&s).quote.total, price);
    assert!(ask(&r, &mut s, CHAT_TELL, id, "open deal").contains("exactly"));
    assert!(s.sessions[&1].bot_dialogue.sale.is_none());
    assert!(s.sessions[&1].active_trade.is_some());
    assert!(ask(&r, &mut s, CHAT_TELL, id, "offer adena 10").contains("finish"));
    let mut out = vec![];
    r.on_add_trade_item(&mut s, 1, 0, money as i32, (price + 1) as i32, &mut out);
    assert!(
        s.sessions[&1]
            .active_trade
            .as_ref()
            .unwrap()
            .items
            .is_empty()
    );
    r.on_add_trade_item(&mut s, 1, 0, money as i32, price as i32, &mut out);
    assert_eq!(s.sessions[&1].active_trade.as_ref().unwrap().items.len(), 1);
    assert_eq!(total(&r, buyer, 57), old);
    r.on_trade_done(&mut s, 1, 1, &mut out);
    r.on_trade_done(&mut s, 1, 1, &mut out);
    assert!(s.sessions[&1].active_trade.is_none());
    assert_eq!(total(&r, buyer, 57), old - price);
    assert_eq!(durable(&r, id), 8000 + price);
    assert_eq!(total(&r, id, 57), 0);
    let db = r.store.lock().unwrap();
    assert!(db.load_items(id).unwrap().iter().all(|i| i.id != obj));
    assert!(
        db.load_items(buyer)
            .unwrap()
            .iter()
            .any(|i| i.self_id == q.quote.item && i.enchant == 3)
    );
}

#[test]
fn stack_price_requires_whole_units_and_exact_confirmed_payment() {
    let (_dir, r) = setup_clan_runtime("priced-stack");
    let mut s = r.state.lock().unwrap();
    let (id, buyer, _) = setup(&r, &mut s);
    let obj = add(&r, &mut s, id, 1060, 15, true);
    party(&mut s, id, buyer);
    let before = total(&r, id, 1060);
    let reply = ask(&r, &mut s, CHAT_TELL, id, &format!("quote #{obj} 4 for 13"));
    assert!(reply.contains("whole"), "{reply}");
    assert!(s.sessions[&1].bot_dialogue.sale.is_none());
    ask(&r, &mut s, CHAT_TELL, id, &format!("quote #{obj} 4"));
    let q = deal(&s);
    let price = q.quote.total;
    assert_eq!(price, 4 * q.terms.desired);
    let money = add(&r, &mut s, buyer, 57, price + 1500, true);
    let old = total(&r, buyer, 57);
    let invalid = format!("counter {}", price + 1);
    assert!(ask(&r, &mut s, CHAT_TELL, id, &invalid).contains("whole"));
    assert_eq!(deal(&s), q);
    for i in 1..=COUNTERS {
        ask(&r, &mut s, CHAT_TELL, id, &format!("counter {price}"));
        assert_eq!(deal(&s).round, i);
    }
    assert!(ask(&r, &mut s, CHAT_TELL, id, &format!("counter {price}")).contains("final"));
    ask(&r, &mut s, CHAT_TELL, id, "accept price");
    ask(&r, &mut s, CHAT_TELL, id, "open deal");
    let mut out = vec![];
    r.on_add_trade_item(&mut s, 1, 0, money as i32, price as i32, &mut out);
    // Simulate a changed payment even after it passed the packet gate.
    s.sessions
        .get_mut(&1)
        .unwrap()
        .active_trade
        .as_mut()
        .unwrap()
        .items[0]
        .count -= 1;
    r.on_trade_done(&mut s, 1, 1, &mut out);
    assert_eq!(total(&r, buyer, 57), old);
    assert_eq!(total(&r, id, 1060), before);
    assert!(s.sessions[&1].active_trade.is_none());
}

#[test]
fn expiration_equipment_changes_and_a_new_leader_invalidate_a_quote() {
    let (_dir, r) = setup_clan_runtime("price-expiry");
    let mut s = r.state.lock().unwrap();
    let (id, buyer, obj) = setup(&r, &mut s);
    party(&mut s, id, buyer);
    offer(&r, &mut s, id, obj);
    s.sessions
        .get_mut(&1)
        .unwrap()
        .bot_dialogue
        .sale
        .as_mut()
        .unwrap()
        .quote
        .expires = 0;
    assert!(ask(&r, &mut s, CHAT_TELL, id, "accept price").contains("changed"));
    assert!(s.sessions[&1].bot_dialogue.sale.is_none());
    offer(&r, &mut s, id, obj);
    assert!(ask(&r, &mut s, CHAT_TELL, id, "decline price").contains("cancelled"));
    assert!(s.sessions[&1].bot_dialogue.sale.is_none());
    offer(&r, &mut s, id, obj);
    let i = s.sim.living.by_id[&id];
    let worn = |s: &mut WorldState, on| {
        let p = s.sim.living.bots[i].profile.as_mut().unwrap();
        p.kit
            .items
            .iter_mut()
            .find(|item| item.id == obj)
            .unwrap()
            .equipped = on;
    };
    worn(&mut s, true);
    assert!(ask(&r, &mut s, CHAT_TELL, id, "accept price").contains("changed"));
    assert!(s.sessions[&1].active_trade.is_none());
    worn(&mut s, false);
    offer(&r, &mut s, id, obj);
    ask(&r, &mut s, CHAT_TELL, id, "accept price");
    s.sim.parties = Default::default();
    assert!(ask(&r, &mut s, CHAT_TELL, id, "open deal").contains("leader"));
    assert!(s.sessions[&1].active_trade.is_none());
}

#[test]
fn a_confirmed_window_cannot_outlive_the_price_or_the_visible_companion() {
    let (_dir, r) = setup_clan_runtime("private-quote-lifetime");
    let mut s = r.state.lock().unwrap();
    let (id, buyer, obj) = setup(&r, &mut s);
    party(&mut s, id, buyer);
    let money = add(&r, &mut s, buyer, 57, 1_000_000_000, true);
    let old = total(&r, buyer, 57);
    for expired in [false, true] {
        let price = offer(&r, &mut s, id, obj).quote.total;
        assert!(ask(&r, &mut s, CHAT_TELL, id, "accept price").contains("Agreed"));
        assert!(ask(&r, &mut s, CHAT_TELL, id, "open deal").contains("exactly"));
        let mut out = vec![];
        r.on_add_trade_item(&mut s, 1, 0, money as i32, price as i32, &mut out);
        assert_eq!(s.sessions[&1].active_trade.as_ref().unwrap().items.len(), 1);
        if expired {
            s.sim.epoch_origin_ms += TTL_MS;
        } else {
            s.sessions.get_mut(&1).unwrap().known_bots.remove(&id);
        }
        r.on_trade_done(&mut s, 1, 1, &mut out);
        assert!(s.sessions[&1].active_trade.is_none());
        assert_eq!(total(&r, buyer, 57), old);
        assert!(
            r.store
                .lock()
                .unwrap()
                .load_items(id)
                .unwrap()
                .iter()
                .any(|r| r.id == obj)
        );
        s.sessions.get_mut(&1).unwrap().known_bots.insert(id);
    }
}
