use super::super::fixtures::{CORPSE, hunter};
use super::*;
use crate::game_server::clan::tests::{setup_clan_runtime, spawn_clan_player};
use l2_hot_world_core::FLAG_SEATED;

fn scene(rt: &GameRuntime, s: &mut WorldState, dx: i32) -> (i64, i64) {
    let player = spawn_clan_player(rt, s, 1, "arrival", "Listener", 30);
    s.hot_world.set_position(
        player as u32,
        CORPSE.0 as f32,
        CORPSE.1 as f32,
        CORPSE.2 as f32,
    );
    let id = hunter(rt, s, dx, 81);
    let b = &mut s.sim.living.bots[0];
    b.name = "Scout".into();
    b.karma = 0;
    b.errand = None;
    b.party_id = None;
    b.adena = 50_000;
    s.sessions.get_mut(&1).unwrap().known_bots.insert(id);
    (id, player)
}
fn ask(rt: &GameRuntime, s: &mut WorldState, line: &str) {
    s.sessions.get_mut(&1).unwrap().recent_chat_ms.clear();
    rt.on_speak(
        s,
        1,
        CHAT_TELL,
        line.into(),
        Some("Scout".into()),
        &mut vec![],
    );
}
fn step(rt: &GameRuntime, s: &mut WorldState, id: i64, at: u64) {
    tick_single_bot_pve(
        &rt.world_data,
        &rt.store,
        s,
        id,
        at,
        at,
        &mut vec![],
        &mut BotPveBudget::unlimited(),
    );
}
fn current(s: &WorldState, id: i64) -> Option<Request> {
    Some(
        s.sim
            .living
            .bot_visibility
            .pve
            .get(&id)?
            .chat
            .as_ref()?
            .request,
    )
}
#[test]
fn solo_approach_stops_once_and_never_creates_a_party_or_chases_the_next_character() {
    let (_dir, rt) = setup_clan_runtime("chat-walk");
    let mut s = rt.state.lock().unwrap();
    let (id, who) = scene(&rt, &mut s, 800);
    let t = s.epoch_now_ms() as u64;
    ask(&rt, &mut s, "come here");
    assert_eq!(current(&s, id), Some(Request::Come));
    step(&rt, &mut s, id, t + 150);
    let goal = s.sim.living.bot_visibility.pve[&id]
        .chat
        .as_ref()
        .unwrap()
        .goal
        .unwrap();
    assert!((goal.0 - CORPSE.0).abs() <= 80 && (goal.1 - CORPSE.1).abs() <= 80);
    assert!(s.sessions[&1].party_id.is_none());
    let bot = s.hot_world.get_entity(id as u32).unwrap();
    s.hot_world
        .set_position(who as u32, bot.x + 450., bot.y, bot.z);
    step(&rt, &mut s, id, t + 300);
    assert!(current(&s, id).is_none());
    let b = &s.sim.living.bots[0];
    assert_eq!(b.activity, "hunting");
    assert_eq!(b.target_x, b.loc_x);
    ask(&rt, &mut s, "стой");
    assert_eq!(current(&s, id), Some(Request::Hold));
    step(&rt, &mut s, id, t + 600);
    assert_eq!(current(&s, id), Some(Request::Hold));
    s.sessions.get_mut(&1).unwrap().bot_dialogue = Default::default();
    step(&rt, &mut s, id, t + 700);
    assert!(current(&s, id).is_none());
}

#[test]
fn explicit_solo_rest_uses_the_body_posture_and_a_hostile_interrupt_releases_it() {
    let (_dir, rt) = setup_clan_runtime("chat-rest");
    let mut s = rt.state.lock().unwrap();
    let (id, _) = scene(&rt, &mut s, 100);
    let t = s.epoch_now_ms() as u64;
    let b = &mut s.sim.living.bots[0];
    b.hp = b.max_hp * 0.66;
    let (hp, max, mp) = (b.hp as f32, b.max_hp as f32, b.max_mp as f32);
    s.hot_world.set_vitals(id as u32, hp, max, mp, mp, 0., 0.);
    ask(&rt, &mut s, "rest");
    assert_eq!(current(&s, id), Some(Request::Rest));
    assert_ne!(
        s.hot_world.get_entity(id as u32).unwrap().flags & FLAG_SEATED,
        0
    );
    step(&rt, &mut s, id, t + 900);
    assert!(s.sim.living.bots[0].hp > f64::from(hp));
    let view = s.sim.living.bot_visibility.view_pve_snapshot(id).unwrap();
    assert!(!tick(
        &mut s,
        id,
        &view,
        t + 1000,
        true,
        &mut BotPveBudget::unlimited(),
        &mut vec![]
    ));
    assert_eq!(
        s.hot_world.get_entity(id as u32).unwrap().flags & FLAG_SEATED,
        0
    );
    assert!(!s.sim.living.bot_visibility.pve[&id].resting);
}

#[test]
fn forced_restock_waits_for_combat_then_buys_nothing_until_real_arrival() {
    let (_dir, rt) = setup_clan_runtime("chat-shop");
    let mut s = rt.state.lock().unwrap();
    let (id, _) = scene(&rt, &mut s, 250);
    s.sim.living.load_test_counters(&rt.world_data);
    let before = s.sim.living.bots[0].spare(1060);
    let t = s.epoch_now_ms() as u64;
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .unwrap()
        .target_npc_id = Some(12);
    ask(&rt, &mut s, "shop");
    assert_eq!(current(&s, id), Some(Request::Shop));
    assert!(s.sim.living.bots[0].errand.is_none());
    assert_eq!(s.sim.living.bot_visibility.pve[&id].target_npc_id, Some(12));
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .unwrap()
        .clear_target();
    step(&rt, &mut s, id, t + 500);
    assert!(current(&s, id).is_none());
    let b = &s.sim.living.bots[0];
    assert_eq!(b.activity, "traveling");
    assert!(b.errand.is_some());
    assert_eq!(b.spare(1060), before);
    let wallet = b.adena;
    ask(&rt, &mut s, "restock");
    assert_eq!(s.sim.living.bots[0].adena, wallet);
}

#[test]
fn a_remote_call_only_publishes_a_free_hunter_and_walks_home_after_one_real_minute() {
    use crate::game_server::bots::{bot_visibility, profile};
    let (_dir, rt) = setup_clan_runtime("chat-remote");
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let player = spawn_clan_player(&rt, &mut s, 1, "caller", "Caller", 25);
    let mut b = bot_visibility::tests::make_test_bot(&rt.world_data, 7, 100, 145, -240);
    b.name = "Scout".into();
    b.id = player + 1001;
    b.level = s.sessions[&1].actor.as_ref().unwrap().level;
    b.phase = "cold".into();
    b.activity = "hunting".into();
    b.karma = 0;
    b.kill_progress = 0.;
    b.merchant_title = None;
    profile::refresh(&mut b, &rt.world_data, Default::default(), &[], true);
    b.party_id = Some("team".into());
    let id = b.id;
    s.sim.living.add_bot(b);
    assert!(!remote::available(&s, 1, id));
    ask(&rt, &mut s, ".come");
    assert_eq!(s.sim.living.bots[0].phase, "cold");
    s.sim.living.bots[0].party_id = None;
    ask(&rt, &mut s, "Don't come here.");
    assert_eq!(s.sim.living.bots[0].phase, "cold");
    assert!(remote::available(&s, 1, id));
    let (hp, mp, coins, kills) = {
        let b = &s.sim.living.bots[0];
        (b.hp, b.mp, b.adena, b.kills)
    };
    ask(&rt, &mut s, ".come");
    assert_eq!(s.sim.living.bots[0].phase, "hot");
    assert_eq!(current(&s, id), Some(Request::Come));
    let t = s.epoch_now_ms() as u64;
    bot_visibility::sync_visible_bots(&rt.world_data, &rt.store, &mut s, t, 3200., &mut vec![]);
    let p = s.hot_world.get_entity(player as u32).unwrap();
    let actor = s.hot_world.get_entity(id as u32).unwrap();
    assert!((p.x - actor.x).hypot(p.y - actor.y) < 450.);
    assert!(s.sessions[&1].party_id.is_none());
    s.sessions.get_mut(&1).unwrap().known_bots.insert(id);
    step(&rt, &mut s, id, t + 1);
    assert_eq!(current(&s, id), Some(Request::Come));
    let scale = s.wall_clock.scale();
    s.sim.manual_now_ms = Some(10_000 + (60_001. * scale).ceil() as u64);
    let at = s.epoch_now_ms() as u64;
    step(&rt, &mut s, id, at);
    assert!(current(&s, id).is_none());
    let b = &s.sim.living.bots[0];
    assert_eq!(b.activity, "traveling");
    assert!(b.errand.is_some());
    assert!(!b.extra_stats.contains_key("nativeChatVisit"));
    assert_eq!((b.hp, b.mp, b.adena, b.kills), (hp, mp, coins, kills));
}
