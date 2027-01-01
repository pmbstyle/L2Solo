use super::super::grounds::scene;
use super::orders::offer;
use super::*;
use crate::game_server::bots::living_world::SimParty;

#[test]
fn delayed_travel_consumes_only_the_named_entry_of_the_same_speakers_list() {
    let (_dir, rt) = setup_clan_runtime("tool-field");
    let mut s = rt.state.lock().unwrap();
    let who = scene(&rt, &mut s);
    let m = model(&rt, &mut s, 3);
    for trial in 0..3 {
        assert!(!speak(&rt, &mut s, CHAT_TELL, "hunt spots").is_empty());
        let entry = s.sessions[&1].bot_dialogue.fields.as_ref().unwrap().places[1].clone();
        let q = "Could you go to spot 2?";
        assert!(speak(&rt, &mut s, CHAT_TELL, q).is_empty());
        let reply = offer(&m.sent(), "move_to_spot", "spot 2");
        let fields = s
            .sessions
            .get_mut(&1)
            .unwrap()
            .bot_dialogue
            .fields
            .as_mut()
            .unwrap();
        match trial {
            0 => fields.places.swap(0, 1),
            1 => fields.at -= 120_001,
            _ => {}
        }
        m.output.send(reply).unwrap();
        let events = poll(&rt, &mut s, None).0;
        let b = &s.sim.living.bots[0];
        assert!(!events.iter().any(|(_, line)| line.contains("Invented")));
        if trial != 2 {
            assert!(b.errand.is_none());
            assert_eq!(b.activity, "hunting");
        } else {
            assert_eq!(b.activity, "traveling");
            assert_eq!(b.spot_id, entry.key);
            assert_eq!(b.extra_stats["earning"]["by"], who);
            assert!(s.sessions[&1].bot_dialogue.fields.is_none());
        }
    }
    m.server.join().unwrap();
}

#[test]
fn a_request_to_join_only_accepts_the_complete_original_autonomous_roster() {
    let (_dir, rt) = setup_clan_runtime("tool-join");
    let mut s = rt.state.lock().unwrap();
    let player = setup(&rt, &mut s);
    let level = s.sessions[&1].actor.as_ref().unwrap().level;
    s.sessions.get_mut(&1).unwrap().known_bots.insert(ID);
    let l = &mut s.sim.living;
    let mut other = make_test_bot(&rt.world_data, 1, 100, 110, 200);
    other.id = ID + 1;
    other.name = "Fellow".into();
    l.add_bot(other);
    let key = "native_party_1245";
    for b in &mut l.bots {
        b.level = level;
        b.phase = if b.id == ID { "hot" } else { "cold" }.into();
        b.party_id = Some(key.into());
        b.activity = "hunting".into();
    }
    l.parties.push(SimParty {
        id: key.into(),
        members: vec![ID, ID + 1],
    });
    l.index_parties();
    let m = model(&rt, &mut s, 2);
    for changed in [true, false] {
        let q = "Could you take me in with your whole group?";
        assert!(speak(&rt, &mut s, CHAT_TELL, q).is_empty());
        let reply = offer(&m.sent(), "request_player_join_party", "group of 2");
        if changed {
            s.sim.living.parties[0].members.swap(0, 1);
            s.sim.living.index_parties();
        }
        m.output.send(reply).unwrap();
        let events = poll(&rt, &mut s, None).0;
        assert!(!events.iter().any(|(_, v)| v.contains("Invented")));
        if changed {
            assert!(s.sessions[&1].party_id.is_none());
        } else {
            let pid = s.sessions[&1]
                .party_id
                .unwrap_or_else(|| panic!("no party {events:?}"));
            assert_eq!(s.sim.parties.members_of(pid).unwrap(), [player, ID + 1, ID]);
            assert!(s.sim.living.hunting_party(ID).is_none());
        }
    }
    m.server.join().unwrap();
}

#[test]
fn a_remote_model_visit_needs_the_same_free_hunter_at_delivery() {
    let (_dir, rt) = setup_clan_runtime("remote-menu");
    let mut s = rt.state.lock().unwrap();
    setup(&rt, &mut s);
    let level = s.sessions[&1].actor.as_ref().unwrap().level;
    s.sim.living.bots[0].level = level;
    let m = model(&rt, &mut s, 2);
    for busy in [true, false] {
        let q = "Could you come to me?";
        assert!(speak(&rt, &mut s, CHAT_TELL, q).is_empty());
        let reply = offer(&m.sent(), "come_to_player", "one minute");
        if busy {
            s.sim.living.bots[0].party_id = Some("busy".into());
        }
        m.output.send(reply).unwrap();
        let events = poll(&rt, &mut s, None).0;
        assert!(!events.iter().any(|(_, v)| v.contains("Invented")));
        assert_eq!(
            s.sim.living.bots[0].phase,
            if busy { "cold" } else { "hot" }
        );
        assert_eq!(s.sessions[&1].party_id, None);
        s.sim.living.bots[0].party_id = None;
    }
    m.server.join().unwrap();
}
