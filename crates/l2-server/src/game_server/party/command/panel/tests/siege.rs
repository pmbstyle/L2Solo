use super::*;
use crate::game_server::siege as castle;
use crate::persistence::bot_clans::castle::SiegeWindow;

fn setup(rt: &GameRuntime, s: &mut WorldState, clan: i64) -> SiegeWindow {
    let now = s.epoch_now_ms();
    s.sim.config.bot_population.enabled = true;
    s.sim.living.initialized = true;
    s.sim.config.sieges.enabled = true;
    s.sim.config.sieges.bot_sieges = true;
    castle::ensure_castles_initialized(&mut s.sim, &rt.store, now);
    let c = s.sim.sieges.iter_mut().find(|c| c.id == 1).unwrap();
    c.starts_at = now - 5000;
    c.ends_at = now + 7_200_000;
    c.registrations = vec![(clan, "attacker".into())];
    c.active = true;
    let w = SiegeWindow {
        castle: 1,
        starts_at: c.starts_at,
        ends_at: c.ends_at,
        owner: 0,
    };
    let mut db = rt.store.lock().unwrap();
    db.set_clan_level(clan, 4).unwrap();
    db.begin_castle_defense(w, None, now).unwrap();
    drop(db);
    castle::ensure_castle_doors(s, 1);
    castle::ensure_castle_structures(&rt.world_data, s, 1);
    w
}
fn native(rt: &GameRuntime, s: &mut WorldState, args: &str) -> String {
    let reply = bypass(rt, s, &format!("siege-tactics {args}")).unwrap();
    assert!(reply.starts_with("L2SOLO_SIEGE_TACTICS_V1\n"), "{reply}");
    reply
}

#[test]
fn native_window_checks_leadership_side_revision_and_current_groups() {
    let (_dir, rt) = setup_clan_runtime("siege-orders");
    let mut s = rt.state.lock().unwrap();
    let (who, b) = seed(&rt, &mut s, 3);
    let w = setup(&rt, &mut s, who.clan);
    bypass(&rt, &mut s, ".createparty Hawk1");
    assert!(s.sim.parties.number(who.id, 1).is_some());
    control::add_main(&rt, &mut s, who, b[2], 3, &mut vec![]).unwrap();
    s.sim.living.bots[2].clan_id = 0;
    let text = native(&rt, &mut s, "open 1 GLUDIO");
    assert!(text.contains("\nstate\t1\t1\tGludio\t1\t1\t1"), "{text}");
    assert!(text.contains("party\tmain\tCaptain\tHawk2") && text.contains("party\tp1\tHawk1"));
    assert!(!text.contains(&format!("member\tmain\t{}\t", b[2])));
    let issued = native(&rt, &mut s, "1 now attack door-19210001 main");
    assert!(
        issued.contains("active\t1\tattack\tdoor-19210001\tmain"),
        "{issued}"
    );
    let stale = native(&rt, &mut s, "1 stop 1");
    assert!(stale.contains("\nstate\t2\t") && stale.contains("active\t1\tattack"));
    let refreshed = native(&rt, &mut s, "2 refresh");
    assert!(refreshed.contains("\nstate\t2\t"));
    let extra = native(&rt, &mut s, "2 reinforce 1 p1");
    assert!(extra.contains("door-19210001\tmain,p1"));
    let split = native(&rt, &mut s, "3 now hold artifact-7250 p1");
    assert!(split.contains("active\t2\thold\tartifact-7250\tp1"));
    assert!(!split.contains("main,p1"));
    assert!(
        native(&rt, &mut s, "4 now golem door-19210001 main 999").contains("eligible engineer")
    );
    let now = s.epoch_now_ms();
    let plan = rt
        .store
        .lock()
        .unwrap()
        .siege_reader()
        .siege_orders(w, who.clan, who.id, false, now)
        .unwrap()
        .plan;
    assert_eq!(plan.active.len(), 2);
    rt.store
        .lock()
        .unwrap()
        .save_castle_ownership_with_reg_atomic(
            1,
            who.clan,
            &[],
            None,
            Some(w.ends_at),
            true,
            Some(who.clan),
        )
        .unwrap();
    s.sim.sieges[0].owner_clan_id = Some(who.clan);
    s.sim.sieges[0].registrations.clear();
    let reply = native(&rt, &mut s, "5 now attack door-19210001 main");
    assert!(
        reply.contains("ownership changed") && !reply.contains("\nactive\t"),
        "{reply}"
    );
    rt.store
        .lock()
        .unwrap()
        .set_clan_level(who.clan, 3)
        .unwrap();
    assert!(native(&rt, &mut s, "6 now hold artifact-7250 main").contains("Clan leader required"));
    assert!(bypass(&rt, &mut s, "siege-tactics 7 close").is_none());
    assert!(bypass(&rt, &mut s, "siege-tactics 7 refresh").is_none());
}

#[test]
fn html_siege_chat_uses_the_same_live_targets_and_cannot_order_before_start() {
    let (_dir, rt) = setup_clan_runtime("siege-legacy");
    let mut s = rt.state.lock().unwrap();
    let (who, _) = seed(&rt, &mut s, 1);
    setup(&rt, &mut s, who.clan);
    s.sim.sieges[0].active = false;
    let html = bypass(&rt, &mut s, ".siege gludio").unwrap();
    assert!(
        html.contains("Waiting for the siege") && html.contains("siege-tactics 1 party main"),
        "{html}"
    );
    let early = bypass(&rt, &mut s, "siege-tactics 1 now attack door-19210001 main").unwrap();
    assert!(early.contains("once the siege starts"));
    s.sim.sieges[0].active = true;
    let menu = bypass(&rt, &mut s, "siege-tactics 2 party main").unwrap();
    assert!(menu.contains("siege-tactics 3 target door-19210001"));
    let door = bypass(&rt, &mut s, "siege-tactics 3 target door-19210001").unwrap();
    assert!(door.contains("siege-tactics 4 now attack door-19210001 main"));
    assert!(!door.contains("now golem"));
    let order = bypass(&rt, &mut s, "siege-tactics 4 now attack door-19210001 main").unwrap();
    assert!(order.contains("siege-tactics 5 stop 1"));
    assert!(bypass(&rt, &mut s, "siege-tactics 4 stop 1").is_none());
    let stop = bypass(&rt, &mut s, "siege-tactics 5 stop 1").unwrap();
    assert!(stop.contains("No active orders"));
    assert!(bypass(&rt, &mut s, "siege-tactics 6 hub").is_some());
}
