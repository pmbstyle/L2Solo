use super::super::gear::{ask, party as attach, setup_gear};
use super::*;
use crate::game_server::bots::companions::orders::Pull;

pub(super) fn offer(prompt: &Value, action: &str, meaning: &str) -> Value {
    let actions =
        &prompt["response_format"]["json_schema"]["schema"]["properties"]["action"]["enum"];
    assert!(
        actions.as_array().unwrap().iter().any(|a| a == action),
        "{actions}"
    );
    let choices = prompt["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["role"] == "system")
        .filter_map(|v| serde_json::from_str::<Value>(v["content"].as_str()?).ok())
        .find_map(|v| v["orders"].as_array().cloned())
        .expect("server choices");
    let row = choices
        .into_iter()
        .find(|v| v["action"] == action && v["meaning"].as_str().unwrap().contains(meaning))
        .unwrap();
    json!({"action":action,"option":row["option"],"reply":"Invented confirmation","reason":"user asked","confidence":1.0})
}

fn team(rt: &GameRuntime, s: &mut WorldState) -> (i64, u64) {
    let me = setup(rt, s);
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Listener"), (ID, "Polaris")]);
    let session = s.sessions.get_mut(&1).unwrap();
    session.party_id = Some(pid);
    session.known_bots.insert(ID);
    let bot = &mut s.sim.living.bots[0];
    bot.phase = "hot".into();
    bot.activity = "party_companion".into();
    bot.karma = 0;
    bot.errand = None;
    (me, pid)
}

#[test]
fn bounded_choice_executes_once_and_only_the_server_can_confirm_the_actual_order() {
    let (_dir, rt) = setup_clan_runtime("tool-stance");
    let mut s = rt.state.lock().unwrap();
    let (_me, pid) = team(&rt, &mut s);
    let m = model(&rt, &mut s, 2);
    let line = "Polaris, можешь перейти в защитную стойку?";
    assert!(speak(&rt, &mut s, party::CHAT_PARTY, line).is_empty());
    let prompt = m.sent();
    let choice = offer(&prompt, "set_combat_stance", "defensive");
    assert!(!prompt.to_string().contains("give_resources"));
    assert!(!prompt.to_string().contains("set_skill_priority"));
    // A soft stance request survives ordinary motion.
    s.sim.living.bots[0].loc_x += 300;
    m.output.send(choice).unwrap();
    let line = poll(&rt, &mut s, None).0;
    assert_eq!(
        line,
        vec![(party::CHAT_PARTY, "Стойка — defensive.".into())]
    );
    assert!(s.sessions[&1].bot_dialogue.current.is_none());
    assert_eq!(
        s.sim
            .living
            .bot_visibility
            .orders
            .overlay(ID)
            .unwrap()
            .stance,
        2
    );
    assert!(speak(&rt, &mut s, CHAT_TELL, "Could you handle the pulls for us?").is_empty());
    let choice = offer(&m.sent(), "assign_puller", "");
    m.output.send(choice).unwrap();
    let line = poll(&rt, &mut s, None).0;
    assert_eq!(line.len(), 1);
    assert!(!line[0].1.contains("Invented"));
    assert_eq!(
        s.sim.living.bot_visibility.orders.rules(ID).pull,
        Pull::Member(ID)
    );
    assert!(s.sim.parties.members_of(pid).unwrap().contains(&ID));
    m.server.join().unwrap();
}

#[test]
fn a_menu_cannot_be_retargeted_by_a_provider_or_overwrite_a_later_group_order() {
    let (_dir, rt) = setup_clan_runtime("tool-stale");
    let mut s = rt.state.lock().unwrap();
    team(&rt, &mut s);
    let m = model(&rt, &mut s, 4);
    for i in 0..4 {
        assert!(
            speak(
                &rt,
                &mut s,
                CHAT_TELL,
                "Could you switch to a defensive stance?"
            )
            .is_empty()
        );
        let mut choice = offer(&m.sent(), "set_combat_stance", "defensive");
        match i {
            0 => choice["confidence"] = json!(0.44),
            1 => choice["action"] = json!("optimize_equipment"),
            2 => assert!(speak(&rt, &mut s, party::CHAT_PARTY, "hold").len() == 1),
            3 => s.sessions.get_mut(&1).unwrap().party_id = None,
            _ => unreachable!(),
        }
        m.output.send(choice).unwrap();
        let events = poll(&rt, &mut s, None).0;
        assert!(!events.iter().any(|(_, l)| l.contains("Invented")));
        assert!(s.sim.living.bot_visibility.orders.overlay(ID).is_none());
    }
    m.server.join().unwrap();
}

#[test]
fn strict_loadout_uses_only_the_leaders_numbered_menu_and_revalidates_inventory() {
    let (_dir, rt) = setup_clan_runtime("tool-loadout");
    let mut s = rt.state.lock().unwrap();
    let (id, player, item) = setup_gear(&rt, &mut s);
    attach(&mut s, id, player);
    assert!(ask(&rt, &mut s, CHAT_TELL, id, "gear upgrades").contains("+3"));
    let m = model(&rt, &mut s, 2);
    for (pass, applied) in [(0, false), (1, true)] {
        let prompt = "Could you equip option 1 from that list?";
        assert!(ask(&rt, &mut s, CHAT_TELL, id, prompt).is_empty());
        let choice = offer(&m.sent(), "equip_candidate", "+3");
        if pass == 0 {
            s.sim.living.bots[0].profile.as_mut().unwrap().kit.items[0].amount += 1;
        }
        m.output.send(choice).unwrap();
        let _ = poll(&rt, &mut s, None);
        let items = rt.store.lock().unwrap().load_items(id).unwrap();
        assert_eq!(
            items.iter().find(|i| i.id == item).unwrap().equipped,
            applied
        );
        if pass == 0 {
            s.sim.living.bots[0].profile.as_mut().unwrap().kit.items[0].amount -= 1;
        }
    }
    m.server.join().unwrap();
}

#[test]
fn natural_rest_uses_the_same_body_and_never_echoes_a_model_confirmation() {
    use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_BOT, FLAG_SEATED};
    let (_dir, rt) = setup_clan_runtime("tool-rest");
    let mut s = rt.state.lock().unwrap();
    let (_me, _pid) = team(&rt, &mut s);
    let (hp, mp) = {
        let b = &s.sim.living.bots[0];
        (b.max_hp as f32, b.max_mp as f32)
    };
    s.hot_world
        .upsert_entity(EntitySpec {
            entity_id: ID as u32,
            flags: FLAG_ALIVE | FLAG_BOT,
            hp: hp * 0.56,
            max_hp: hp,
            mp,
            max_mp: mp,
            cp: 0.,
            max_cp: 0.,
            hp_regen: 0.,
            mp_regen: 0.,
            cp_regen: 0.,
            x: 100.,
            y: 110.,
            z: 200.,
            move_speed: 120.,
            aggro_radius: 0.,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        })
        .unwrap();
    s.sim.living.bot_visibility.insert_test_tracked(ID);
    let m = model(&rt, &mut s, 1);
    assert!(
        speak(
            &rt,
            &mut s,
            CHAT_TELL,
            "Could you please rest here for a bit?"
        )
        .is_empty()
    );
    let choice = offer(&m.sent(), "rest", "Rest here");
    m.output.send(choice).unwrap();
    assert_eq!(
        poll(&rt, &mut s, None).0,
        vec![(CHAT_TELL, "Resting here.".into())]
    );
    assert_ne!(
        s.hot_world.get_entity(ID as u32).unwrap().flags & FLAG_SEATED,
        0
    );
    assert!(s.sim.living.bot_visibility.pve[&ID].resting);
    m.server.join().unwrap();
}

#[test]
fn trade_choices_cannot_supply_the_amount_or_confirm_the_window() {
    use super::super::gifts::{durable, setup as companion, total};
    let (_dir, rt) = setup_clan_runtime("tool-give");
    let mut s = rt.state.lock().unwrap();
    let (id, player, object) = companion(&rt, &mut s);
    attach(&mut s, id, player);
    let before = total(&rt, player, 57);
    let m = model(&rt, &mut s, 3);
    for (input, action, meaning) in [
        (
            "Could you give me 120 adena?".to_owned(),
            "give_resources",
            "120 x",
        ),
        (
            format!("Please add #{object} 1"),
            "offer_resources",
            "object #",
        ),
        (
            "Would you update adena 230?".to_owned(),
            "update_trade_offer",
            "230 x",
        ),
    ] {
        assert!(
            ask(&rt, &mut s, CHAT_TELL, id, &input).is_empty(),
            "{input}"
        );
        let mut answer = offer(&m.sent(), action, meaning);
        answer["reply"] = json!("Sent 7900, trade confirmed!");
        m.output.send(answer).unwrap();
        let events = poll(&rt, &mut s, None).0;
        assert!(
            events.first().is_some_and(|v| v.1.contains("trade window")),
            "{events:?}"
        );
        assert!(!s.sessions[&1].active_trade.as_ref().unwrap().confirmed);
        assert_eq!(total(&rt, player, 57), before);
    }
    rt.on_trade_done(&mut s, 1, 1, &mut vec![]);
    assert_eq!(total(&rt, player, 57), before + 230);
    assert!(
        rt.store
            .lock()
            .unwrap()
            .load_items(player)
            .unwrap()
            .iter()
            .any(|i| i.enchant == 3)
    );
    assert_eq!(durable(&rt, id), 7770);
    m.server.join().unwrap();
}

#[test]
fn a_delayed_cancel_cannot_close_an_identical_new_trade() {
    use super::super::gifts::setup as companion;
    let (_dir, rt) = setup_clan_runtime("tool-window");
    let mut s = rt.state.lock().unwrap();
    let (id, player, _) = companion(&rt, &mut s);
    attach(&mut s, id, player);
    let m = model(&rt, &mut s, 3);
    for (n, action) in ["propose_trade", "cancel_trade", "cancel_trade"]
        .into_iter()
        .enumerate()
    {
        let input = if n == 0 {
            "Please trade with me"
        } else {
            "Could you cancel the trade?"
        };
        assert!(ask(&rt, &mut s, CHAT_TELL, id, input).is_empty());
        let reply = offer(&m.sent(), action, "");
        if n == 1 {
            rt.on_trade_done(&mut s, 1, 0, &mut vec![]);
            assert!(s.sessions[&1].active_trade.is_none());
            crate::game_server::trade::companion::command(
                &rt,
                &mut s,
                1,
                id,
                "trade",
                false,
                &mut vec![],
            )
            .unwrap();
            assert!(s.sessions[&1].active_trade.is_some());
        }
        m.output.send(reply).unwrap();
        let messages = poll(&rt, &mut s, None).0;
        assert_eq!(s.sessions[&1].active_trade.is_some(), n < 2, "{messages:?}");
        assert!(
            messages.first().is_some_and(|v| !v.1.contains("Invented")),
            "{messages:?}"
        );
    }
    m.server.join().unwrap();
}

#[test]
fn a_model_can_relay_an_exact_quote_but_not_reprice_it_or_confirm_a_sale() {
    use super::super::gifts::{add, setup as companion, total};
    let (_dir, rt) = setup_clan_runtime("tool-price");
    let mut s = rt.state.lock().unwrap();
    let (id, player, obj) = companion(&rt, &mut s);
    attach(&mut s, id, player);
    add(&rt, &mut s, player, 57, 200_000_000, true);
    let before = total(&rt, player, 57);
    let m = model(&rt, &mut s, 3);
    for (i, (line, action, part)) in [
        (
            format!("Could you quote #{obj}?"),
            "quote_item",
            format!("#{obj}"),
        ),
        (
            "Please accept price".to_string(),
            "accept_price",
            "Agree".to_owned(),
        ),
        (
            "Would you open the negotiated trade?".to_string(),
            "open_negotiated_trade",
            "agreed".to_owned(),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(ask(&rt, &mut s, CHAT_TELL, id, &line).is_empty(), "{line}");
        let reply = offer(&m.sent(), action, &part);
        m.output.send(reply).unwrap();
        let events = poll(&rt, &mut s, None).0;
        let actual = &events.first().expect("native confirmation").1;
        assert!(!actual.contains("Invented"));
        assert!(
            actual.contains(["accept price", "Agreed", "exactly"][i]),
            "{actual}"
        );
        assert_eq!(s.sessions[&1].active_trade.is_some(), i == 2);
        assert_eq!(total(&rt, player, 57), before);
    }
    rt.on_trade_done(&mut s, 1, 1, &mut vec![]);
    assert_eq!(total(&rt, player, 57), before);
    assert!(
        rt.store
            .lock()
            .unwrap()
            .load_items(id)
            .unwrap()
            .iter()
            .any(|v| v.id == obj)
    );
    m.server.join().unwrap();
}
