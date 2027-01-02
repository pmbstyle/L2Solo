use super::*;
use crate::game_server::{
    CHAT_TELL,
    bots::companions::dialogue::tests::{
        gear::{ask, party},
        gifts::{add, durable, packets, setup, total},
    },
    clan::tests::setup_clan_runtime,
};

const POT: u32 = 1060;

fn fixture(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64) {
    let (id, p, _) = setup(rt, s);
    party(s, id, p);
    let l = &mut s.sim.living;
    l.suppliers = Suppliers::build(&rt.world_data);
    let slot = l.by_id[&id];
    let b = &mut l.bots[slot];
    b.adena = 2_000_000;
    (id, p)
}

fn flush(rt: &GameRuntime, s: &mut WorldState, t: i64) {
    let l = &mut s.sim.living;
    l.finish_checkpoint(true);
    assert!(l.schedule_checkpoint(&rt.store, t));
    l.finish_checkpoint(true);
    assert!(l.atomic_rows.is_empty());
}

#[test]
fn addresses_fetch_with_the_exact_paid_stack_and_requires_confirmation() {
    let (_d, rt) = setup_clan_runtime("companion-delivery");
    let mut s = rt.state.lock().unwrap();
    let (id, player) = fixture(&rt, &mut s);
    add(&rt, &mut s, id, POT, 2, true);
    let reserve = total(&rt, id, POT);
    let owned = total(&rt, player, POT);
    let answer = ask(&rt, &mut s, CHAT_TELL, id, "fetch 1060 5");
    assert!(answer.contains("Fetching"), "{answer}");
    let l = &s.sim.living;
    let job = &l.deliveries.jobs[&id];
    let q = job.quote;
    let t = job.due;
    let slot = l.by_id[&id];
    let start = 2_000_000 - q.route.fee();
    assert_eq!(l.bots[slot].phase, "cold");
    assert!(l.bots[slot].dispatched());
    assert_eq!(l.bots[slot].adena, start);
    let mut out = vec![];
    flush(&rt, &mut s, t - 1);
    tick(&rt, &mut s, t - 1, &mut out);
    assert_eq!(total(&rt, id, POT), reserve);
    tick(&rt, &mut s, t, &mut out);
    assert_eq!(s.sim.living.bots[slot].adena, start - q.cost());
    tick(&rt, &mut s, t + 1000, &mut out);
    assert!(s.sim.living.bots[slot].fetching());
    assert!(s.sessions[&1].active_trade.is_none());
    // The leader moved to another map square en route.
    let _ = s.hot_world.set_position(player as u32, 1200., 1230., -110.);
    flush(&rt, &mut s, t + 1000);
    tick(&rt, &mut s, t + 1001, &mut out);
    assert_eq!(total(&rt, id, POT), reserve + 5);
    let b = &s.sim.living.bots[slot];
    assert_eq!(b.activity, "party_companion");
    assert!(b.loc_x.abs_diff(1200) < 100 && b.loc_y.abs_diff(1230) < 100);
    tick(&rt, &mut s, t + 1002, &mut out);
    let frames = packets(&out);
    assert!(
        frames.contains(&0x1e) && frames.contains(&0x21),
        "{frames:?}"
    );
    assert!(
        !s.sim.living.bots[slot]
            .extra_stats
            .contains_key("nativeGiftBudget")
    );
    assert_eq!(total(&rt, player, POT), owned);
    rt.on_trade_done(&mut s, 1, 1, &mut out);
    assert_eq!(total(&rt, id, POT), reserve);
    assert_eq!(total(&rt, player, POT), owned + 5);
    assert_eq!(durable(&rt, id), start - q.cost());
    assert!(s.sim.living.deliveries.jobs.is_empty());
}

#[test]
fn no_departure_during_combat_and_no_spending_on_stale_or_impossible_quotes() {
    let (_d, rt) = setup_clan_runtime("companion-decline");
    let mut s = rt.state.lock().unwrap();
    let (id, _) = fixture(&rt, &mut s);
    let slot = s.sim.living.by_id[&id];
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .unwrap()
        .target_npc_id = Some(75);
    assert_eq!(
        depart(&rt, &mut s, 1, id, POT, 2, false).unwrap_err(),
        Failure::Combat
    );
    let l = &mut s.sim.living;
    assert_eq!(l.bot_visibility.pve[&id].target_npc_id, Some(75));
    l.bot_visibility.pve.get_mut(&id).unwrap().target_npc_id = None;
    assert_eq!(l.bots[slot].adena, 2_000_000);
    assert_eq!(l.bots[slot].phase, "hot");
    assert!(l.deliveries.jobs.is_empty());
    let parse =
        |text: &str| super::parse(text, |name| l.suppliers.named_supply(&rt.world_data, name));
    assert_eq!(parse("fetch soulshots 3"), Some(Err(Failure::Unknown)));
    assert_eq!(parse("fetch D-grade soulshots 3"), Some(Ok((1463, 3))));
    assert_eq!(parse("принеси 1060 5001"), Some(Err(Failure::Count)));
    assert_eq!(parse("fetch 1060 0"), Some(Err(Failure::Count)));
    assert_eq!(parse("принеси 1060 5"), Some(Ok((1060, 5))));
    assert_eq!(parse("fetch 1060"), Some(Ok((1060, 1))));
    assert_eq!(
        depart(&rt, &mut s, 1, id, 57, 1, false).unwrap_err(),
        Failure::Unknown
    );
    assert_eq!(
        depart(&rt, &mut s, 1, id, 1, 2, false).unwrap_err(),
        Failure::Count
    );
    s.sim.living.bots[slot].adena = 0;
    assert_eq!(
        depart(&rt, &mut s, 1, id, POT, 1, false).unwrap_err(),
        Failure::Money
    );
    s.sim.living.bots[slot].adena = 2_000_000;
    let owned = total(&rt, id, POT);
    let q = depart(&rt, &mut s, 1, id, POT, 1, false).unwrap();
    assert_eq!(
        depart(&rt, &mut s, 1, id, POT, 2, false).unwrap_err(),
        Failure::Busy
    );
    let job = s.sim.living.deliveries.jobs.get_mut(&id).unwrap();
    job.quote.line.price += 1;
    let t = job.due;
    flush(&rt, &mut s, t);
    tick(&rt, &mut s, t, &mut vec![]);
    let l = &s.sim.living;
    assert_eq!(l.bots[slot].adena, 2_000_000 - q.route.fee());
    assert_eq!(l.bots[slot].activity, "party_companion");
    assert!(l.deliveries.jobs.is_empty());
    assert_eq!(total(&rt, id, POT), owned);
    assert!(s.sessions[&1].active_trade.is_none());
}

#[test]
fn cancel_keeps_the_purchase_and_dismissal_never_opens_a_trade() {
    let (_d, rt) = setup_clan_runtime("companion-return");
    let mut s = rt.state.lock().unwrap();
    let (id, player) = fixture(&rt, &mut s);
    let reserve = total(&rt, id, POT);
    let owned = total(&rt, player, POT);
    let mut out = vec![];
    let q = depart(&rt, &mut s, 1, id, POT, 2, false).unwrap();
    let t = s.sim.living.deliveries.jobs[&id].due;
    flush(&rt, &mut s, t);
    tick(&rt, &mut s, t, &mut out);
    flush(&rt, &mut s, t + 1000);
    tick(&rt, &mut s, t + 1000, &mut out);
    tick(&rt, &mut s, t + 1001, &mut out);
    assert!(s.sessions[&1].active_trade.is_some());
    rt.on_trade_done(&mut s, 1, 0, &mut out);
    assert_eq!(total(&rt, id, POT), reserve + 2);
    assert_eq!(total(&rt, player, POT), owned);
    assert_eq!(durable(&rt, id), 2_000_000 - q.route.fee() - q.cost());
    depart(&rt, &mut s, 1, id, POT, 2, false).unwrap();
    let t = s.sim.living.deliveries.jobs[&id].due;
    flush(&rt, &mut s, t - 1);
    bots::release_party_companion(&mut s.sim.living, id, t - 1);
    tick(&rt, &mut s, t, &mut out);
    assert!(s.sim.living.deliveries.jobs.is_empty());
    assert_eq!(total(&rt, id, POT), reserve + 2);
    assert!(s.sessions[&1].active_trade.is_none());
    assert_eq!(
        s.sim.living.bots[s.sim.living.by_id[&id]].activity,
        "hunting"
    );
}
