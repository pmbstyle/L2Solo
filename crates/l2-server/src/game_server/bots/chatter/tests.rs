use super::*;
use crate::game_server::{
    GameRuntime,
    bots::bot_visibility::tests::make_test_bot,
    clan::tests::{setup_clan_runtime, spawn_clan_player},
};
use l2_c4_protocol::{PacketReader, unframe_body};
const CLAN: i64 = 77;
const NEW: i64 = 2_000_300;
fn setup(rt: &GameRuntime, s: &mut WorldState, n: usize) {
    spawn_clan_player(rt, s, 1, "captain", "Captain", 25);
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = CLAN;
    s.sim.manual_now_ms = Some(0);
    s.sim.config.bot_population.global_chat_enabled = false;
    for i in 0..n {
        let mut b = make_test_bot(&rt.world_data, 0, 100, 110, 200);
        b.id = NEW + i as i64;
        b.clan_id = CLAN;
        b.name = format!("Falcon{i}");
        b.phase = "cold".into();
        b.activity = "hunting".into();
        s.sim.living.add_bot(b);
    }
}

fn messages(cmds: &[OutboundCmd]) -> Vec<(i64, String)> {
    cmds.iter()
        .filter_map(|cmd| {
            let OutboundCmd::Send(1, f) = cmd else {
                return None;
            };
            let body = unframe_body(f).unwrap();
            if body[0] != 0x4a {
                return None;
            }
            let mut p = PacketReader::new(&body);
            let id = p.read_d().unwrap() as i64;
            assert_eq!(p.read_d().unwrap(), CHAT_CLAN);
            assert_eq!(p.read_s().unwrap(), format!("Falcon{}", id - NEW));
            Some((id, p.read_s().unwrap()))
        })
        .collect()
}

fn step(rt: &GameRuntime, s: &mut WorldState, at: u64) -> Vec<(i64, String)> {
    s.sim.manual_now_ms = Some(at);
    let mut out = vec![];
    tick(&rt.world_data, s, &mut out);
    messages(&out)
}

#[test]
fn one_join_prompts_distinct_welcomes_and_stops_on_membership_loss() {
    let (_dir, rt) = setup_clan_runtime("welcome-clan");
    let mut s = rt.state.lock().unwrap();
    setup(&rt, &mut s, 7);
    let mut out = vec![];
    s.sim.config.bot_population.speech_language = "ru".into();
    assert!(step(&rt, &mut s, 0).is_empty());
    joined(&mut s, CLAN, NEW, &mut out);
    joined(&mut s, CLAN, NEW, &mut out);
    let intro = messages(&out);
    assert_eq!(intro.len(), 1);
    assert_eq!(intro[0].0, NEW);
    assert!(intro[0].1.contains("ривет"));
    assert!(step(&rt, &mut s, 3999).is_empty());
    let first = step(&rt, &mut s, 8100);
    let second = step(&rt, &mut s, 16200);
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert!(first[0].0 != NEW && second[0].0 != NEW && first[0].0 != second[0].0);
    assert!(first[0].1.contains("Falcon0") && second[0].1.contains("Falcon0"));
    assert_ne!(first[0].1, second[0].1);
    s.sim.living.set_membership(0, 0);
    assert!(step(&rt, &mut s, 25_000).is_empty());
    assert!(step(&rt, &mut s, 35_000).is_empty());
}

#[test]
fn no_listener_no_service_chat_and_no_welcome_after_the_newcomer_left() {
    let (_dir, rt) = setup_clan_runtime("no-clan-chat");
    let mut s = rt.state.lock().unwrap();
    setup(&rt, &mut s, 4);
    let mut out = vec![];
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = 88;
    joined(&mut s, CLAN, NEW, &mut out);
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = CLAN;
    s.sim.living.bots[1].account = "bot_craft_1".into();
    joined(&mut s, CLAN, NEW + 1, &mut out);
    assert!(out.is_empty());
    assert!(step(&rt, &mut s, 12_000).is_empty());
    joined(&mut s, CLAN, NEW, &mut out);
    assert_eq!(messages(&out).len(), 1);
    s.sim.living.set_membership(0, 88);
    assert!(step(&rt, &mut s, 25_000).is_empty());
}

#[test]
fn struggle_requires_three_observed_deaths_then_a_live_speaker_and_a_cooldown() {
    let (_dir, rt) = setup_clan_runtime("struggle-clan");
    let mut s = rt.state.lock().unwrap();
    setup(&rt, &mut s, 1);
    s.sim.living.bots[0].deaths = 100;
    assert!(step(&rt, &mut s, 0).is_empty());
    for n in 1..=3 {
        s.sim.living.bots[0].dead = true;
        s.sim.living.bots[0].deaths += 1;
        assert!(step(&rt, &mut s, n * 5000).is_empty());
        s.sim.living.bots[0].dead = false;
        let spoken = step(&rt, &mut s, n * 5000 + 1100);
        assert_eq!(spoken.len(), usize::from(n == 3));
    }
    s.sim.living.bots[0].deaths += 1;
    assert!(step(&rt, &mut s, 18500).is_empty());
    assert!(step(&rt, &mut s, 40000).is_empty());
    assert!(step(&rt, &mut s, 61000).is_empty());
}

fn hunters(rt: &GameRuntime, s: &mut WorldState, n: usize) {
    use crate::game_server::bots::{hunting_spots::HuntingSpots, living_world::BotSpot};
    setup(rt, s, n);
    let l = &mut s.sim.living;
    l.spots.push(BotSpot {
        key: "spot_0".into(),
        habitat: Default::default(),
        x: 4000,
        y: 3000,
        z: 200,
        npc_id: 3,
        npc_name: "Goblin".into(),
        npc_level: 5.,
        npc_exp: 1.,
        npc_sp: 1.,
        npc_max_hp: 100.,
        spacing: 0.,
    });
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    for b in &mut l.bots {
        b.spot_id = "spot_0".into();
        b.mob_id = 3;
    }
    s.sim.config.bot_population.background_party_enabled = true;
    assert!(step(rt, s, 0).is_empty());
}

fn struggle(rt: &GameRuntime, s: &mut WorldState) {
    for i in 1..=3 {
        s.sim.living.bots[0].deaths += 1;
        let m = step(rt, s, i * 1000);
        assert_eq!(m.len(), usize::from(i == 3));
    }
}

#[test]
fn a_delivered_plea_recruits_a_free_clanmate_waits_for_travel_and_checks_the_reply() {
    let (_dir, rt) = setup_clan_runtime("clan-help");
    let mut s = rt.state.lock().unwrap();
    hunters(&rt, &mut s, 4);
    s.sim.living.bots[0].spot_id = "other_1".into();
    s.sim.living.bots[1].level = 30;
    s.sim.living.bots[2].observing_raid = Some(101);
    s.sim.living.bots[3].kill_progress = 0.2;
    struggle(&rt, &mut s);
    assert!(step(&rt, &mut s, 4000).is_empty());
    assert!(s.sim.living.hunting_party(NEW).is_none());
    s.sim.living.bots[3].kill_progress = 0.;
    assert!(step(&rt, &mut s, 5000).is_empty());
    let l = &s.sim.living;
    assert_eq!(l.hunting_party(NEW).unwrap(), [NEW + 3, NEW]);
    assert_eq!(l.bots[0].activity, "traveling");
    assert_eq!(l.bots[0].loc_x, 100);
    assert_eq!(l.bots[0].spot_id, "spot_0");
    assert_eq!(l.work.clan_help_parties, 1);
    let m = step(&rt, &mut s, 18500);
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].0, NEW + 3);
    assert!(m[0].1.contains("Falcon0"));
    assert!(step(&rt, &mut s, 40000).is_empty());
}

#[test]
fn an_existing_clan_party_has_priority_and_does_not_confirm_a_revoked_offer() {
    use crate::game_server::bots::living_world::SimParty;
    let (_dir, rt) = setup_clan_runtime("clan-help-party");
    let mut s = rt.state.lock().unwrap();
    hunters(&rt, &mut s, 4);
    let l = &mut s.sim.living;
    l.parties.push(SimParty {
        id: "native_party_10".into(),
        members: vec![NEW + 2, NEW + 3],
    });
    for i in [2, 3] {
        l.bots[i].party_id = Some("native_party_10".into());
    }
    l.index_parties();
    struggle(&rt, &mut s);
    assert!(step(&rt, &mut s, 5000).is_empty());
    assert_eq!(
        s.sim.living.hunting_party(NEW).unwrap(),
        [NEW + 2, NEW + 3, NEW]
    );
    assert!(s.sim.living.hunting_party(NEW + 1).is_none());
    s.sim.living.detach_bot_from_party(0);
    assert!(step(&rt, &mut s, 20000).is_empty());
}

#[test]
fn a_departed_listener_cancels_the_plea_before_recruitment() {
    let (_dir, rt) = setup_clan_runtime("clan-help-cancel");
    let mut s = rt.state.lock().unwrap();
    hunters(&rt, &mut s, 2);
    struggle(&rt, &mut s);
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = 0;
    assert!(step(&rt, &mut s, 4200).is_empty());
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = CLAN;
    assert!(step(&rt, &mut s, 7000).is_empty());
    assert!(s.sim.living.hunting_party(NEW).is_none());
}

#[path = "tests/public.rs"]
mod public_chat;

#[path = "tests/trade.rs"]
mod trade;
