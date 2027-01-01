use super::*;
use crate::game_server::bots::inference::{self, tests::Mock};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
fn model(rt: &GameRuntime, s: &mut WorldState, n: usize) -> Mock {
    let m = Mock::new(n);
    s.sim.inference = inference::start(&rt.world_data, Some(&m.cfg));
    m
}
fn answer(line: &str) -> Value {
    json!({"action":"say","reply":line,"reason":"dialogue","confidence":1.0,"topic":"","query":"","entityId":0,"page":1})
}
fn poll(
    rt: &GameRuntime,
    s: &mut WorldState,
    intermediate: Option<&Mock>,
) -> (Vec<(i32, String)>, Value) {
    let mut frames = Vec::new();
    let stop = Instant::now() + Duration::from_secs(6);
    let next = loop {
        inference::tick(rt, s, &mut frames);
        if let Some(m) = intermediate
            && let Ok(next) = m.input.try_recv()
        {
            break next;
        }
        if s.sim.inference.as_ref().unwrap().active().next().is_none() {
            break Value::Null;
        }
        assert!(Instant::now() < stop);
        std::thread::sleep(Duration::from_millis(2));
    };
    let speaker = s
        .sim
        .living
        .bots
        .iter()
        .find(|b| b.name == "Polaris")
        .map_or(ID, |b| b.id);
    (received_from(&frames, speaker), next)
}
#[test]
fn cold_followup_reads_live_uncheckpointed_stock_then_speaks_once_and_remembers_both_sides() {
    let (_dir, rt) = setup_clan_runtime("model-read");
    let mut s = rt.state.lock().unwrap();
    setup(&rt, &mut s);
    let m = model(&rt, &mut s, 3);
    let _writer = rt.store.lock().unwrap();
    let question = "Would you share some supplies?";
    assert!(speak(&rt, &mut s, CHAT_TELL, question).is_empty());
    let body = m.sent();
    assert_eq!(body["model"], "chat");
    assert_eq!(
        body["messages"].as_array().unwrap().last().unwrap()["content"],
        question
    );
    assert!(!body.to_string().contains("local-test"));
    m.output
        .send(
            json!({"action":"inspect_self","topic":"inventory","query":"Coal",
        "reply":"","reason":"count","confidence":1.0}),
        )
        .unwrap();
    let (spoken, round2) = poll(&rt, &mut s, Some(&m));
    assert!(spoken.is_empty());
    assert!(round2.to_string().contains("4 Coal"), "{round2}");
    let line = "I have 4 Coal in my bag.";
    m.output.send(answer(line)).unwrap();
    assert_eq!(poll(&rt, &mut s, None).0, vec![(CHAT_TELL, line.into())]);
    assert!(speak(&rt, &mut s, CHAT_TELL, "И как настроение?").is_empty());
    let follow = m.sent();
    let messages = follow["messages"].as_array().unwrap();
    assert!(
        messages[0]["content"]
            .as_str()
            .unwrap()
            .contains("по-русски")
    );
    assert!(
        messages
            .iter()
            .any(|m| m["role"] == "assistant" && m["content"] == line)
    );
    assert!(
        messages
            .iter()
            .any(|m| m["role"] == "user" && m["content"] == question)
    );
    m.output.send(answer("Отлично!")).unwrap();
    assert_eq!(poll(&rt, &mut s, None).0[0].1, "Отлично!");
    assert!(s.hot_world.get_entity(ID as u32).is_none());
    assert_eq!(s.sim.living.bots[0].phase, "cold");
    m.server.join().unwrap();
}
#[test]
fn ordinary_orders_do_not_wait_for_a_model_and_invalid_actions_only_get_a_native_answer() {
    let (_dir, rt) = setup_clan_runtime("model-invalid");
    let mut s = rt.state.lock().unwrap();
    let me = setup(&rt, &mut s);
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Listener"), (ID, "Polaris")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    s.sim.living.bots[0].activity = "party_companion".into();
    let m = model(&rt, &mut s, 1);
    assert_eq!(
        speak(&rt, &mut s, party::CHAT_PARTY, "Polaris, hold").len(),
        1
    );
    assert_eq!(
        speak(
            &rt,
            &mut s,
            CHAT_TELL,
            "Do you have any Coal in your backpack? How many?"
        ),
        vec![(CHAT_TELL, "I have 4 Coal in my bag.".into())]
    );
    assert!(speak(&rt, &mut s, CHAT_TELL, "Any good stories?").is_empty());
    m.sent();
    m.output
        .send(json!({"action":"dismiss","reply":"Left!","confidence":1.0,"reason":"forged"}))
        .unwrap();
    let native = poll(&rt, &mut s, None).0;
    assert_eq!(native.len(), 1);
    assert!(!native[0].1.contains("Left!"));
    assert!(s.sim.parties.members_of(pid).unwrap().contains(&ID));
    m.server.join().unwrap();
}
#[test]
fn late_private_party_and_local_results_never_cross_their_original_visibility_boundary() {
    let (_dir, rt) = setup_clan_runtime("model-recheck");
    let mut s = rt.state.lock().unwrap();
    let me = setup(&rt, &mut s);
    let m = model(&rt, &mut s, 3);
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Listener"), (ID, "Polaris")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    s.sim.living.bots[0].activity = "party_companion".into();
    assert!(speak(&rt, &mut s, party::CHAT_PARTY, "Polaris, any stories?").is_empty());
    m.sent();
    s.sessions.get_mut(&1).unwrap().party_id = None;
    m.output.send(answer("Private story")).unwrap();
    assert!(poll(&rt, &mut s, None).0.is_empty());
    s.sessions.get_mut(&1).unwrap().known_bots.insert(ID);
    assert!(speak(&rt, &mut s, 0, "@Polaris, any stories?").is_empty());
    m.sent();
    s.sessions.get_mut(&1).unwrap().known_bots.clear();
    m.output.send(answer("Local story")).unwrap();
    assert!(poll(&rt, &mut s, None).0.is_empty());
    assert!(speak(&rt, &mut s, CHAT_TELL, "Any more stories?").is_empty());
    m.sent();
    s.sessions.get_mut(&1).unwrap().bot_dialogue = Session::default();
    m.output.send(answer("After logout")).unwrap();
    assert!(poll(&rt, &mut s, None).0.is_empty());
    assert!(s.sessions[&1].bot_dialogue.turns.is_empty());
    m.server.join().unwrap();
}
#[test]
fn bounded_server_reads_prevent_loops_and_reject_a_third_request() {
    let (_dir, rt) = setup_clan_runtime("model-budget");
    let mut s = rt.state.lock().unwrap();
    setup(&rt, &mut s);
    let m = model(&rt, &mut s, 4);
    assert!(speak(&rt, &mut s, CHAT_TELL, "Any interesting stories?").is_empty());
    m.sent();
    let read = |q| json!({"action":"lookup_game","topic":"items","query":q,"reason":"query","confidence":1.0,"reply":""});
    m.output.send(read("Coal")).unwrap();
    let (frames, next) = poll(&rt, &mut s, Some(&m));
    assert!(frames.is_empty());
    assert!(next.to_string().contains("serverToolResult"));
    m.output.send(read("  coal ")).unwrap();
    let (_, next) = poll(&rt, &mut s, Some(&m));
    assert!(
        next.to_string()
            .contains("already_read_use_previous_result")
    );
    m.output.send(read("Iron")).unwrap();
    let (_, next) = poll(&rt, &mut s, Some(&m));
    assert_eq!(
        next.pointer("/response_format/json_schema/schema/properties/action/enum")
            .unwrap(),
        &json!(["say", "none"])
    );
    m.output.send(read("Mithril")).unwrap();
    assert_eq!(poll(&rt, &mut s, None).0.len(), 1);
    m.server.join().unwrap();
}

#[test]
fn party_router_selects_one_actual_member_and_cannot_turn_ambiguity_into_a_kick() {
    let (_dir, rt) = setup_clan_runtime("model-route");
    let mut s = rt.state.lock().unwrap();
    let me = setup(&rt, &mut s);
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Listener"), (ID, "Polaris")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    s.sim.living.bots[0].activity = "party_companion".into();
    let m = model(&rt, &mut s, 3);
    let original = "Anybody know a good joke?";
    assert!(speak(&rt, &mut s, party::CHAT_PARTY, original).is_empty());
    let prompt = m.sent();
    assert_eq!(prompt["model"], "router");
    let payload: Value =
        serde_json::from_str(prompt["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(payload["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(payload["candidates"][0]["id"], ID);
    let pick =
        |id| json!({"route":"bot","botId":id,"intent":"dismiss","confidence":1.0,"reason":"chat"});
    m.output.send(pick(ID)).unwrap();
    let (frames, next) = poll(&rt, &mut s, Some(&m));
    assert!(frames.is_empty());
    assert_eq!(next["model"], "chat");
    m.output
        .send(answer("A dwarf, an elf and a gremlin walk into a bar."))
        .unwrap();
    let frames = poll(&rt, &mut s, None).0;
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].0, party::CHAT_PARTY);
    assert!(s.sim.parties.members_of(pid).unwrap().contains(&ID));
    assert!(super::super::model::route::request(
        &mut s,
        1,
        Channel::Party(pid),
        "Somebody else?",
        false
    ));
    m.sent();
    m.output.send(pick(99999999)).unwrap();
    assert_eq!(
        poll(&rt, &mut s, None).0,
        vec![(party::CHAT_PARTY, "Who do you mean?".into())]
    );
    m.server.join().unwrap();
}
#[test]
fn group_router_silence_or_leaving_mid_turn_never_hands_a_private_answer_to_the_wrong_player() {
    let (_dir, rt) = setup_clan_runtime("model-route-disconnect");
    let mut s = rt.state.lock().unwrap();
    let me = setup(&rt, &mut s);
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Listener"), (ID, "Polaris")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    let m = model(&rt, &mut s, 2);
    for route in ["none", "party"] {
        assert!(super::super::model::route::request(
            &mut s,
            1,
            Channel::Party(pid),
            "Who is that?",
            false
        ));
        m.sent();
        if route == "party" {
            s.sessions.get_mut(&1).unwrap().party_id = None;
        }
        m.output.send(json!({"route":route,"botId":null,"intent":"conversation","confidence":0.8,"reason":"other player"})).unwrap();
        assert!(poll(&rt, &mut s, None).0.is_empty());
        assert!(s.sessions[&1].bot_dialogue.turns.is_empty());
    }
    m.server.join().unwrap();
}

mod autonomous;
mod merchant;
mod nearby;
mod orders;
