use super::super::fixtures::{CORPSE, hunter};
use super::*;
use crate::game_server::bots::companions::orders::Motion;
use crate::game_server::clan::tests::{setup_clan_runtime, spawn_clan_player};

fn join(r: &GameRuntime, s: &mut WorldState) -> (i64, i64) {
    let leader = spawn_clan_player(r, s, 1, "rest-lead", "Leader", 5);
    s.hot_world.set_position(
        leader as u32,
        CORPSE.0 as f32,
        CORPSE.1 as f32,
        CORPSE.2 as f32,
    );
    let id = hunter(r, s, 30, 73);
    let pid = s
        .sim
        .parties
        .insert_test_party(leader, 0, &[(leader, "Leader"), (id, "Scout")]);
    let session = s.sessions.get_mut(&1).unwrap();
    session.party_id = Some(pid);
    session.known_bots.insert(id);
    let b = &mut s.sim.living.bots[0];
    b.name = "Scout".into();
    b.activity = "party_companion".into();
    b.karma = 0;
    b.errand = None;
    vitals(s, id, 0.76, 1.);
    (leader, id)
}

fn vitals(s: &mut WorldState, id: i64, hp: f64, mp: f64) {
    let b = &mut s.sim.living.bots[0];
    b.hp = b.max_hp * hp;
    b.mp = b.max_mp * mp;
    s.hot_world.set_vitals(
        id as u32,
        b.hp as f32,
        b.max_hp as f32,
        b.mp as f32,
        b.max_mp as f32,
        0.,
        0.,
    );
}

fn speak(r: &GameRuntime, s: &mut WorldState, line: &str) -> Vec<OutboundCmd> {
    let mut out = vec![];
    s.sessions.get_mut(&1).unwrap().recent_chat_ms.clear();
    r.on_speak(s, 1, CHAT_TELL, line.into(), Some("Scout".into()), &mut out);
    out
}

fn waits(out: &[OutboundCmd], id: i64) -> Vec<i32> {
    out.iter()
        .filter_map(|o| {
            let OutboundCmd::Send(1, b) = o else {
                return None;
            };
            (b.get(2) == Some(&0x2f) && b[3..7] == (id as i32).to_le_bytes())
                .then(|| i32::from_le_bytes(b[7..11].try_into().unwrap()))
        })
        .collect()
}

fn pulse(r: &GameRuntime, s: &mut WorldState, id: i64, now: u64) -> Vec<OutboundCmd> {
    let mut out = vec![];
    tick_single_bot_pve(
        &r.world_data,
        &r.store,
        s,
        id,
        now,
        now,
        &mut out,
        &mut BotPveBudget::unlimited(),
    );
    out
}

#[test]
fn ordered_rest_publishes_a_single_posture_and_regenerates_from_the_hot_clock() {
    let (_dir, r) = setup_clan_runtime("ordered-rest");
    let mut s = r.state.lock().unwrap();
    let (leader, id) = join(&r, &mut s);
    let before = s.hot_world.get_entity(id as u32).unwrap();
    let p = s.sim.living.bot_visibility.pve.get_mut(&id).unwrap();
    p.target_npc_id = Some(57);
    let out = speak(&r, &mut s, "отдохни");
    assert_eq!(waits(&out, id), [0]);
    let p = &s.sim.living.bot_visibility.pve[&id];
    let now = p.last_regen_ms;
    assert_eq!(p.rest_leader, Some(leader));
    assert!(p.resting && p.target_npc_id.is_none());
    assert_ne!(
        s.hot_world.get_entity(id as u32).unwrap().flags & FLAG_SEATED,
        0
    );
    assert!(waits(&speak(&r, &mut s, "rest"), id).is_empty());
    assert_eq!(s.sim.living.bot_visibility.pve[&id].last_regen_ms, now);
    let out = pulse(&r, &mut s, id, now + 1000);
    assert!(waits(&out, id).is_empty());
    assert!(s.hot_world.get_entity(id as u32).unwrap().hp > before.hp);
    vitals(&mut s, id, 1., 1.);
    assert_eq!(waits(&pulse(&r, &mut s, id, now + 2000), id), [1]);
    assert_eq!(
        s.hot_world.get_entity(id as u32).unwrap().flags & FLAG_SEATED,
        0
    );
    assert!(!s.sim.living.bot_visibility.pve[&id].resting);
    assert!(s.sim.living.bot_visibility.pve[&id].rest_leader.is_none());
}

#[test]
fn rest_respects_casts_leadership_threats_and_an_explicit_return_to_party_hunting() {
    let (_dir, r) = setup_clan_runtime("ordered-wake");
    let mut s = r.state.lock().unwrap();
    let (leader, id) = join(&r, &mut s);
    let mut out = vec![];
    let now = s.epoch_now_ms() as u64;
    assert!(request(&mut s, id, leader + 5, false, &mut out).is_none());
    let p = s.sim.living.bot_visibility.pve.get_mut(&id).unwrap();
    p.servitor_cast = true;
    p.next_action_ms = now + 5000;
    assert!(request(&mut s, id, leader, false, &mut out).is_none());
    assert!(s.sim.living.bot_visibility.pve[&id].servitor_cast);
    let p = s.sim.living.bot_visibility.pve.get_mut(&id).unwrap();
    p.servitor_cast = false;
    p.next_action_ms = 0;
    assert_eq!(waits(&speak(&r, &mut s, "rest"), id), [0]);
    assert!(request(&mut s, id, leader + 5, false, &mut out).is_none());
    assert!(s.sim.living.bot_visibility.pve[&id].resting);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .unwrap()
        .under_attack = true;
    assert!(interrupt(&r.world_data, &mut s, id, now + 300, &mut out));
    assert_eq!(waits(&out, id), [1]);
    assert!(!s.sim.living.bot_visibility.pve[&id].resting);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .unwrap()
        .under_attack = false;
    assert_eq!(waits(&speak(&r, &mut s, "rest"), id), [0]);
    speak(&r, &mut s, "hunt");
    assert!(s.sim.parties.group_for_char(id).is_some());
    assert_eq!(
        s.sim.living.bot_visibility.orders.motion(id, now as i64),
        Motion::Follow
    );
    assert_eq!(waits(&pulse(&r, &mut s, id, now + 500), id), [1]);
    assert_eq!(s.sim.living.bots[0].activity, "party_companion");
    speak(&r, &mut s, "dismiss");
    assert!(s.sim.parties.group_for_char(id).is_none());
}

#[test]
fn recovered_melee_does_not_sit_for_mana() {
    let (_dir, r) = setup_clan_runtime("ordered-ready");
    let mut s = r.state.lock().unwrap();
    let (leader, id) = join(&r, &mut s);
    vitals(&mut s, id, 0.97, 0.12);
    assert!(
        !s.sim.living.bots[0]
            .profile
            .as_ref()
            .unwrap()
            .tactics
            .rest_mana
    );
    let mut out = vec![];
    assert_eq!(
        request(&mut s, id, leader, false, &mut out),
        Some("Already recovered.")
    );
    assert!(waits(&out, id).is_empty());
    assert!(!s.sim.living.bot_visibility.pve[&id].resting);
}
