use super::*;
use crate::game_server::{CHAT_ALL, CHAT_SHOUT, CHAT_TRADE};
pub(super) fn prepare(rt: &GameRuntime, s: &mut WorldState, n: usize) {
    setup(rt, s, n);
    let c = &mut s.sim.config.bot_population;
    c.global_chat_enabled = true;
    c.global_chat_chance = 1.;
    c.global_chat_important_chance = 1.;
    c.chat_reaction_chance = 1.;
    c.speech_language = "ru".into();
    c.clan_chat_enabled = false;
}
pub(super) fn lines(
    rt: &GameRuntime,
    s: &mut WorldState,
    at: u64,
    channel: i32,
) -> Vec<(u64, i64, String)> {
    s.sim.manual_now_ms = Some(at);
    let mut out = vec![];
    tick(&rt.world_data, s, &mut out);
    out.iter()
        .filter_map(|m| {
            let OutboundCmd::Send(cid, f) = m else {
                return None;
            };
            let body = unframe_body(f).unwrap();
            if body[0] != 0x4a {
                return None;
            }
            let mut r = PacketReader::new(&body);
            let id = r.read_d().unwrap() as i64;
            let kind = r.read_d().unwrap();
            assert!(matches!(kind, CHAT_SHOUT | CHAT_ALL | CHAT_TRADE));
            if kind != channel {
                return None;
            }
            assert_eq!(
                r.read_s().unwrap(),
                s.sim.living.bots[s.sim.living.by_id[&id]].name
            );
            let text = r.read_s().unwrap();
            assert!(!text.contains(['{', '}']) && !text.is_empty() && text.chars().count() <= 120);
            Some((*cid, id, text))
        })
        .collect()
}

#[test]
fn replies_cost_another_quiet_interval_and_do_not_activate_or_message_virtual_players() {
    let (_dir, rt) = setup_clan_runtime("shout-quiet");
    let mut s = rt.state.lock().unwrap();
    prepare(&rt, &mut s, 90);
    spawn_clan_player(&rt, &mut s, 2, "drifter", "Drifter", 18);
    s.sessions.get_mut(&2).unwrap().username = Some("bot_listener".into());
    let sh = lines(&rt, &mut s, 1000, CHAT_SHOUT);
    assert_eq!(sh.len(), 1);
    assert_eq!(sh[0].0, 1);
    assert!(sh[0].2.contains(|ch: char| ('А'..='я').contains(&ch)));
    let until = s.sim.living.chatter.public.global.next;
    assert!(lines(&rt, &mut s, 3000, CHAT_SHOUT).is_empty());
    let reply = lines(&rt, &mut s, 7000, CHAT_SHOUT);
    assert_eq!(reply.len(), 1);
    assert_ne!(sh[0].1, reply[0].1);
    assert_eq!(s.sim.living.chatter.public.global.next, until + 18_000);
    let end = lines(&rt, &mut s, 13000, CHAT_SHOUT);
    if !end.is_empty() {
        assert_eq!(sh[0].1, end[0].1)
    }
    assert!(lines(&rt, &mut s, until as u64 + 1, CHAT_SHOUT).is_empty());
    assert!(s.sim.living.bots.iter().all(|b| b.phase == "cold"));
    assert!(s.sessions[&1].known_bots.is_empty());
}

#[test]
fn scan_rotates_skipping_trade_combat_dead_busy_and_invalidating_the_opener() {
    let (_dir, rt) = setup_clan_runtime("shout-invalid");
    let mut s = rt.state.lock().unwrap();
    prepare(&rt, &mut s, 26);
    for b in &mut s.sim.living.bots[..20] {
        b.activity = "traveling".into()
    }
    s.sim.living.bots[20].activity = "party_companion".into();
    s.sim.living.bots[21].dead = true;
    s.sim
        .living
        .bot_visibility
        .pve
        .entry(NEW + 22)
        .or_default()
        .target_npc_id = Some(5);
    s.sim.living.chatter.addressed(NEW + 23, 0);
    assert!(lines(&rt, &mut s, 1000, CHAT_SHOUT).is_empty());
    let line = lines(&rt, &mut s, 2000, CHAT_SHOUT);
    assert_eq!(line[0].1, NEW + 24);
    s.sim.living.bots[24].activity = "party_companion".into();
    assert!(lines(&rt, &mut s, 9000, CHAT_SHOUT).is_empty());
    assert!(
        s.sim
            .living
            .chatter
            .public
            .scenes
            .peek_global(9000., true)
            .0
            .is_none()
    );
}

#[test]
fn death_is_a_live_event_and_does_not_repeat_or_replay_when_listeners_return() {
    let (_dir, rt) = setup_clan_runtime("shout-death");
    let mut s = rt.state.lock().unwrap();
    prepare(&rt, &mut s, 3);
    s.sim.config.bot_population.global_chat_chance = 0.;
    s.sim.config.bot_population.chat_reactions_enabled = false;
    s.sim.living.chatter.revived(NEW);
    assert!(lines(&rt, &mut s, 1000, CHAT_SHOUT).is_empty());
    s.sim.living.chatter.revived(NEW);
    assert_eq!(lines(&rt, &mut s, 2000, CHAT_SHOUT)[0].1, NEW);
    s.sim.living.chatter.revived(NEW + 1);
    assert!(lines(&rt, &mut s, 600000, CHAT_SHOUT).is_empty());
    s.sim.living.chatter.revived(NEW + 2);
    s.sessions.get_mut(&1).unwrap().username = None;
    assert!(lines(&rt, &mut s, 910000, CHAT_SHOUT).is_empty());
    s.sessions.get_mut(&1).unwrap().username = Some("captain".into());
    assert!(lines(&rt, &mut s, 920000, CHAT_SHOUT).is_empty());
}

fn local(rt: &GameRuntime, s: &mut WorldState, count: usize) {
    prepare(rt, s, count);
    s.sim.config.bot_population.global_chat_enabled = false;
    for b in &mut s.sim.living.bots {
        b.phase = "hot".into();
    }
    let members: Vec<_> = s.sim.living.bots.iter().map(|b| b.id).collect();
    s.sessions.get_mut(&1).unwrap().known_bots.extend(members);
    assert!(lines(rt, s, 0, CHAT_ALL).is_empty());
}

#[test]
fn local_exchange_requires_a_present_listener_at_both_turns_and_quiets_the_area() {
    let (_dir, rt) = setup_clan_runtime("local");
    let mut s = rt.state.lock().unwrap();
    local(&rt, &mut s, 32);
    s.sim.living.chatter.local(NEW, Event::Rest);
    s.sim.living.chatter.local(NEW + 1, Event::Rested);
    let open = lines(&rt, &mut s, 1000, CHAT_ALL);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].1, NEW);
    let reply = lines(&rt, &mut s, 7000, CHAT_ALL);
    assert_eq!(reply.len(), 1);
    assert_ne!(reply[0].1, NEW);
    let close = lines(&rt, &mut s, 13000, CHAT_ALL);
    if !close.is_empty() {
        assert_eq!(close[0].1, NEW);
    }
    s.sim.living.chatter.local(NEW + 5, Event::Rested);
    assert!(lines(&rt, &mut s, 51000, CHAT_ALL).is_empty());
    s.sim.living.chatter.local(NEW + 5, Event::Rested);
    assert_eq!(lines(&rt, &mut s, 151000, CHAT_ALL).len(), 1);
    s.sessions
        .get_mut(&1)
        .unwrap()
        .known_bots
        .remove(&(NEW + 5));
    assert!(lines(&rt, &mut s, 158000, CHAT_ALL).is_empty());
}

#[test]
fn arriving_late_moving_floors_and_turning_cold_cancel_answers() {
    let (_dir, rt) = setup_clan_runtime("local-witness");
    let mut s = rt.state.lock().unwrap();
    local(&rt, &mut s, 46);
    s.sessions
        .get_mut(&1)
        .unwrap()
        .known_bots
        .retain(|id| *id < NEW + 12);
    s.sim.living.chatter.local(NEW, Event::Revived);
    assert_eq!(lines(&rt, &mut s, 1000, CHAT_ALL).len(), 1);
    assert_eq!(
        s.sim
            .living
            .chatter
            .public
            .scenes
            .list_local(1000., true)
            .0
            .len(),
        1
    );
    for b in &mut s.sim.living.bots[1..6] {
        b.loc_z += 257;
    }
    for b in &mut s.sim.living.bots[6..12] {
        b.phase = "cold".into();
    }
    s.sessions
        .get_mut(&1)
        .unwrap()
        .known_bots
        .extend((NEW + 12)..(NEW + 46));
    assert!(lines(&rt, &mut s, 7000, CHAT_ALL).is_empty());
    assert!(lines(&rt, &mut s, 23000, CHAT_ALL).is_empty());
    assert!(
        s.sim
            .living
            .chatter
            .public
            .scenes
            .list_local(23000., true)
            .0
            .is_empty()
    );
}

#[test]
fn local_attacks_address_the_attacker_and_shop_notices_need_real_items() {
    let (_dir, rt) = setup_clan_runtime("local-town");
    let mut s = rt.state.lock().unwrap();
    local(&rt, &mut s, 3);
    let me = s.sessions[&1].actor.as_ref().unwrap().char_id;
    s.sim.living.bots[0].activity = "party_companion".into();
    s.sim.living.chatter.local(NEW, Event::Attacked(me));
    let line = lines(&rt, &mut s, 1000, CHAT_ALL);
    assert_eq!(line.len(), 1);
    assert!(line[0].2.contains("Captain"));
    s.sim
        .living
        .chatter
        .local(NEW + 1, Event::Bought(u32::MAX, 1));
    assert!(lines(&rt, &mut s, 52000, CHAT_ALL).is_empty());
    let item = rt
        .world_data
        .item_wire
        .iter()
        .find(|(_, i)| i.slot > 0 && !i.name.is_empty() && i.name.len() < 32);
    if let Some((&id, i)) = item
        && let Some((&npc, _)) = rt
            .world_data
            .npc_templates
            .iter()
            .find(|(_, n)| n.name.len() < 32)
    {
        s.sim.living.chatter.local(NEW + 1, Event::Bought(id, npc));
        assert!(lines(&rt, &mut s, 54000, CHAT_ALL)[0].2.contains(&i.name));
    }
}
