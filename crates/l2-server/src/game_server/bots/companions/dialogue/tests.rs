use super::*;
use crate::game_server::{
    GameRuntime,
    bots::{bot_visibility::tests::make_test_bot, companions::orders::Motion, profile},
    clan::tests::{setup_clan_runtime, spawn_clan_player},
};
use crate::persistence::{AddItemSpec, ItemRecord};
use l2_c4_protocol::{PacketReader, unframe_body};
const ID: i64 = 2001001;
fn setup(rt: &GameRuntime, state: &mut WorldState) -> i64 {
    let player = spawn_clan_player(rt, state, 1, "listener", "Listener", 5);
    let mut b = make_test_bot(&rt.world_data, 0, 100, 110, 200);
    b.phase = "cold".into();
    b.id = ID;
    b.name = "Polaris".into();
    b.role = "healer".into();
    b.adena = 321;
    let sword = ItemRecord {
        id: 800001,
        self_id: 1,
        name: "Short Sword".into(),
        amount: 1,
        enchant: 4,
        equipped: true,
        slot: 7,
        class1: 0,
        class2: 0,
    };
    let coal = ItemRecord {
        id: 800002,
        self_id: 1870,
        name: "Coal".into(),
        amount: 6,
        enchant: 0,
        equipped: false,
        slot: 0,
        class1: 4,
        class2: 0,
    };
    profile::refresh(
        &mut b,
        &rt.world_data,
        profile::Kit {
            items: vec![sword, coal],
            skills: vec![],
        },
        &[],
        true,
    );
    b.bag.push(AddItemSpec {
        self_id: 1870,
        name: "Coal".into(),
        amount: -2,
        enchant: 0,
        slot: 0,
        stackable: true,
    });
    state.sim.living.add_bot(b);
    player
}
fn speak(rt: &GameRuntime, state: &mut WorldState, kind: i32, input: &str) -> Vec<(i32, String)> {
    let mut frames = Vec::new();
    state.sessions.get_mut(&1).unwrap().recent_chat_ms.clear();
    rt.on_speak(
        state,
        1,
        kind,
        input.into(),
        (kind == CHAT_TELL).then(|| "polaris".into()),
        &mut frames,
    );
    received(&frames)
}
fn received(frames:&[OutboundCmd])->Vec<(i32,String)> {
    received_from(frames, ID)
}
fn received_from(frames:&[OutboundCmd], expected:i64)->Vec<(i32,String)> {
    frames
        .iter()
        .filter_map(|cmd| {
            let OutboundCmd::Send(1, frame) = cmd else {
                return None;
            };
            let body = unframe_body(frame).unwrap();
            if body[0] != 0x4a {
                return None;
            }
            let mut read = PacketReader::new(&body);
            if read.read_d().unwrap() != expected as i32 {
                return None;
            }
            let channel = read.read_d().unwrap();
            assert_eq!(read.read_s().unwrap(), "Polaris");
            Some((channel, read.read_s().unwrap()))
        })
        .collect()
}
#[test]
fn cold_player_question_uses_unflushed_kit_and_tell_never_promotes_or_wakes_a_route() {
    let (_dir, rt) = setup_clan_runtime("bot-knowledge");
    let mut s = rt.state.lock().unwrap();
    let me = setup(&rt, &mut s);
    // The chat handler must not try to acquire the same SQLite mutex.
    let _db = rt.store.lock().unwrap();
    let answer = speak(
        &rt,
        &mut s,
        CHAT_TELL,
        "Do you have any Coal in your backpack? How many?",
    );
    assert_eq!(answer, vec![(CHAT_TELL, "I have 4 Coal in my bag.".into())]);
    let answer = speak(&rt, &mut s, CHAT_TELL, "Do you have any Adena in your bag?");
    assert_eq!(answer[0].1, "I have 321 Adena in my bag.");
    let first = speak(&rt, &mut s, CHAT_TELL, "what weapon are you wearing?");
    assert!(first[0].1.contains("+4"), "{first:?}");
    assert_eq!(speak(&rt, &mut s, CHAT_TELL, "Is it enchanted?"), first);
    let msg = speak(&rt, &mut s, CHAT_TELL, "where do you hunt?");
    assert!(msg[0].1.contains("Talking Island"), "{msg:?}");
    assert_eq!(s.sim.living.bots[0].phase, "cold");
    assert!(
        s.sim.living.bots[0]
            .feelings_for(me, s.epoch_now_ms())
            .is_some()
    );
    assert!(s.hot_world.get_entity(ID as u32).is_none());
    assert!(speak(&rt, &mut s, 0, "@Polaris, hi").is_empty());
    s.sessions.get_mut(&1).unwrap().known_bots.insert(ID);
    assert_eq!(speak(&rt, &mut s, 0, "@Polaris, hi").len(), 1);
}
#[test]
fn one_party_speaker_roles_context_and_no_dismissal_from_an_ordinary_question() {
    let (_dir, rt) = setup_clan_runtime("bot-dialogue");
    let mut s = rt.state.lock().unwrap();
    let me = setup(&rt, &mut s);
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Listener"), (ID, "Polaris")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    s.sim.living.bots[0].activity = "party_companion".into();
    let kind = party::CHAT_PARTY;
    let msg = speak(&rt, &mut s, kind, "healer, status");
    assert_eq!(msg.len(), 1);
    assert_eq!(msg[0].0, kind);
    assert!(msg[0].1.contains("HP"));
    let msg = speak(&rt, &mut s, kind, "Polaris, where do you hunt?");
    assert!(msg[0].1.contains("Talking Island"), "{msg:?}");
    assert!(s.sim.parties.group_for_char(ID).is_some());
    // "anyone" is an explicit group vocative in BotDialogueAddress.
    assert_eq!(speak(&rt, &mut s, kind, "anyone wants to talk?").len(), 1);
    assert!(speak(&rt, &mut s, kind, "heading over to town").is_empty());
    let msg = speak(&rt, &mut s, kind, "@Polaris, hold");
    assert_eq!(msg[0].0, kind);
    assert_eq!(
        s.sim.living.bot_visibility.orders.motion(ID, 0),
        Motion::Hold
    );
    speak(&rt, &mut s, kind, "@Polars, follow");
    assert_eq!(
        s.sim.living.bot_visibility.orders.motion(ID, 0),
        Motion::Hold
    );
    let msg = speak(&rt, &mut s, kind, "Polaris, How do you know Ryan?");
    assert!(msg[0].1.contains("private"), "{msg:?}");
}
#[test]
fn catalog_lookup_precedes_inserting_character_names_and_threads_are_bounded() {
    for language in ["es", "pt", "fr"] {
        let lang = Language::new(language, "");
        let msg = lang.fill(
            "Hey. I'm {0} near {1} right now.",
            &["hunting".into(), "Elf{0}".into()],
        );
        assert!(!msg.starts_with("Hey. I'm"), "{language} {msg}");
        assert!(msg.contains("Elf{0}"));
    }
    let mut history = Session::default();
    for i in 1..=22 {
        history.remember(Turn {
            player: 2,
            bot: i,
            at: 100,
            channel: Channel::Party(2),
            question: "what armor?".into(),
            answer: "Leather.".into(),
        });
    }
    assert_eq!(history.recent(2, Channel::Party(2), 200).count(), 8);
    assert_eq!(history.recent(2, Channel::Party(3), 200).count(), 0);
    assert_eq!(history.recent(2, Channel::Tell, 200).count(), 0);
    assert_eq!(history.recent(4, Channel::Party(2), 200).count(), 0);
    assert_eq!(history.recent(2, Channel::Party(2), 99).count(), 0);
    assert_eq!(history.recent(2, Channel::Party(2), 400000).count(), 0);
}

#[test]
fn only_one_critical_party_notice_per_target_and_one_credit_per_minute() {
    let (_dir, rt) = setup_clan_runtime("bot-alerts");
    let mut s = rt.state.lock().unwrap();
    s.sim.epoch_origin_ms = 0;
    s.sim.manual_now_ms = Some(0);
    let me = setup(&rt, &mut s);
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Listener"), (ID, "Polaris")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    s.sim.living.bots[0].activity = "party_companion".into();
    let mut out = Vec::new();
    for _ in 0..3 {
        announce(&mut s, ID, me, Notice::OutOfMana, &mut out);
        announce(&mut s, ID, me, Notice::Emergency(1218), &mut out);
        announce(&mut s, ID, me, Notice::Revived, &mut out);
    }
    let mut lines = Vec::new();
    for cmd in &out {
        let OutboundCmd::Send(1, f) = cmd else {
            continue;
        };
        let body = unframe_body(f).unwrap();
        if body[0] != 0x4a {
            continue;
        }
        let mut p = PacketReader::new(&body);
        assert_eq!(p.read_d().unwrap(), ID as i32);
        assert_eq!(p.read_d().unwrap(), party::CHAT_PARTY);
        assert_eq!(p.read_s().unwrap(), "Polaris");
        lines.push(p.read_s().unwrap());
    }
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].contains("MP") && lines.iter().all(|v| v.contains("Listener")));
    assert!(s.sim.living.bots[0].friendship(me, s.epoch_now_ms()).0 > 0.);
    let mut chatter = results::Chatter::default();
    let key = (ID, me, 1218);
    assert!(chatter.first_credit(key, 1));
    assert!(!chatter.first_credit(key, 60_000));
    assert!(chatter.first_credit(key, 60_001));
    assert!(chatter.first_credit((ID + 1, me, 1218), 60_002));
    s.sim.parties = Default::default();
    let mut absent = Vec::new();
    announce(&mut s, ID, me, Notice::Emergency(1218), &mut absent);
    assert!(absent.is_empty());
}

#[test]
fn a_player_clan_reaches_one_cold_speaker_without_issuing_party_orders_or_waking_sqlite() {
    use crate::game_server::CHAT_CLAN;
    let (_dir, rt) = setup_clan_runtime("bot-clan-chat");
    let mut s = rt.state.lock().unwrap();
    let me = setup(&rt, &mut s);
    let clan = 444;
    let sid = 1;
    s.sessions
        .get_mut(&sid)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = clan;
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Listener"), (ID, "Polaris")]);
    s.sessions.get_mut(&sid).unwrap().party_id = Some(pid);
    let _db = rt.store.lock().unwrap();
    let ask = "Polaris, what weapon are you wearing?";
    assert!(speak(&rt, &mut s, CHAT_CLAN, ask).is_empty());
    s.sim.living.set_membership(0, clan);
    assert!(s.sim.living.clans.is_empty());
    assert_eq!(s.sim.living.chatter.members(clan), [ID]);
    let msg = speak(&rt, &mut s, CHAT_CLAN, ask);
    assert_eq!(msg.len(), 1);
    assert_eq!(msg[0].0, CHAT_CLAN);
    assert!(msg[0].1.contains("+4"), "{msg:?}");
    assert_eq!(speak(&rt, &mut s, CHAT_CLAN, "Is it enchanted?"), msg);
    assert!(speak(&rt, &mut s, CHAT_CLAN, "heading over to town").is_empty());
    let motion = s.sim.living.bot_visibility.orders.motion(ID, 0);
    speak(&rt, &mut s, CHAT_CLAN, "Polaris, hold");
    assert_eq!(s.sim.living.bot_visibility.orders.motion(ID, 0), motion);
    assert_eq!(s.sim.living.bots[0].phase, "cold");
    assert!(s.hot_world.get_entity(ID as u32).is_none());
    s.sim.config.bot_population.clan_chat_enabled = false;
    assert!(speak(&rt, &mut s, CHAT_CLAN, ask).is_empty());
    s.sim.config.bot_population.clan_chat_enabled = true;
    s.sim.living.set_membership(0, clan + 1);
    assert!(s.sim.living.chatter.members(clan).is_empty());
    assert!(speak(&rt, &mut s, CHAT_CLAN, ask).is_empty());
}

#[test]
fn clan_speech_rechecks_both_endpoints_and_does_not_leak_to_bystanders_or_tells() {
    use crate::game_server::CHAT_CLAN;
    let (_dir, rt) = setup_clan_runtime("bot-clan-only");
    let mut s = rt.state.lock().unwrap();
    setup(&rt, &mut s);
    spawn_clan_player(&rt, &mut s, 2, "clanmate", "Clanmate", 5);
    spawn_clan_player(&rt, &mut s, 3, "observer", "Observer", 5);
    spawn_clan_player(&rt, &mut s, 4, "bot_peer", "Peer", 5);
    for cid in [1, 2, 4] {
        s.sessions
            .get_mut(&cid)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .clan_id = 77;
    }
    s.sim.living.set_membership(0, 77);
    let mut out = Vec::new();
    rt.on_speak(
        &mut s,
        1,
        CHAT_CLAN,
        "Polaris, status".into(),
        None,
        &mut out,
    );
    let mut delivered = out
        .iter()
        .filter_map(|cmd| {
            let OutboundCmd::Send(cid, bytes) = cmd else {
                return None;
            };
            let body = unframe_body(bytes).unwrap();
            if body[0] != 0x4a {
                return None;
            }
            let mut reader = PacketReader::new(&body);
            if reader.read_d().unwrap() != ID as i32 {
                return None;
            }
            assert_eq!(reader.read_d().unwrap(), CHAT_CLAN);
            Some(*cid)
        })
        .collect::<Vec<_>>();
    delivered.sort_unstable();
    assert_eq!(delivered, [1, 2]);
    out.clear();
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = 0;
    deliver(
        &mut s,
        1,
        ID,
        Channel::Clan(77),
        "ask",
        Some("not sent"),
        &mut out,
    );
    assert!(out.is_empty());
    s.sim.living.set_membership(0, 0);
    deliver(
        &mut s,
        2,
        ID,
        Channel::Clan(77),
        "ask",
        Some("not sent"),
        &mut out,
    );
    assert!(out.is_empty());
}

mod model;

mod grounds;
pub(in crate::game_server::bots) mod gear;
pub(in crate::game_server::bots) mod gifts;
mod candidates;

mod policy;
