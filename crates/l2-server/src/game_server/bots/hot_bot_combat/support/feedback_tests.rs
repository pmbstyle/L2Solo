use super::{tests::companion, *};
fn chat_feedback(action: &str, interruption: &str) -> Vec<String> {
    use crate::game_server::{CHAT_TELL, bots::companions::speech, clan::tests::spawn_clan_player};
    use l2_c4_protocol::{PacketReader, unframe_body};
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 16, 1000., 1000.);
    let slot = s.sim.living.by_id[&id];
    let player = spawn_clan_player(&r, &mut s, 2, "patient", "Patient", 60);
    s.hot_world
        .set_position(player as u32, 120080., 120000., -3000.);
    s.hot_world
        .set_vitals(player as u32, 900., 1000., 800., 1000., 0., 0.);
    s.sim.parties = Default::default();
    let pid = s
        .sim
        .parties
        .insert_test_party(player, 0, &[(player, "Patient"), (id, "Medic")]);
    s.sessions.get_mut(&2).unwrap().party_id = Some(pid);
    let mut out = vec![];
    speech::direct_message(&r, &mut s, 2, id, action, &mut out);
    let start = s.epoch_now_ms() as u64;
    assert!(tick(
        &r.world_data,
        &r.store,
        &mut s,
        slot,
        start,
        start,
        &mut out
    ));
    assert!(
        !out.iter()
            .any(|f| matches!(f,OutboundCmd::Send(2,v) if v[2]==0x4a))
    );
    let care = &s.sim.living.bot_visibility.pve[&id].care;
    let finish = if action == "heal" {
        care.cast.as_ref().unwrap().release
    } else {
        care.buff.as_ref().unwrap().release
    };
    if interruption == "range" {
        s.hot_world
            .set_position(player as u32, 125000., 120000., -3000.);
    }
    if interruption == "filled" {
        s.hot_world
            .set_vitals(player as u32, 1000., 1000., 800., 1000., 0., 0.);
    }
    if interruption == "new actor" {
        s.sessions
            .get_mut(&2)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .char_id += 1;
    }
    if interruption == "leave" {
        s.sim.parties = Default::default();
    }
    assert!(tick(
        &r.world_data,
        &r.store,
        &mut s,
        slot,
        finish,
        finish,
        &mut out
    ));
    out.iter()
        .filter_map(|cmd| {
            let OutboundCmd::Send(2, f) = cmd else {
                return None;
            };
            let b = unframe_body(f).ok()?;
            if b[0] != 0x4a {
                return None;
            }
            let mut p = PacketReader::new(&b);
            assert_eq!(p.read_d().unwrap(), id as i32);
            assert_eq!(p.read_d().unwrap(), CHAT_TELL);
            p.read_s().unwrap();
            p.read_s().ok()
        })
        .collect()
}
#[test]
fn only_the_patient_receives_a_single_tell_after_effective_healing() {
    let messages = chat_feedback("heal", "");
    assert_eq!(messages.len(), 1);
    assert!(messages[0].starts_with("Patient, "));
    for failure in ["range", "leave", "new actor", "filled"] {
        assert!(chat_feedback("heal", failure).is_empty(), "{failure}");
    }
}

#[test]
fn a_direct_buff_is_acknowledged_only_if_applied_to_its_requester() {
    let messages = chat_feedback("buff", "");
    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("Patient"));
    assert!(chat_feedback("buff", "range").is_empty());
}

#[test]
fn automatic_healing_warns_of_empty_mp_and_only_announces_a_real_emergency() {
    use crate::game_server::clan::tests::spawn_clan_player;
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 16, 1000., 1000.);
    let slot = s.sim.living.by_id[&id];
    let player = spawn_clan_player(&r, &mut s, 2, "low", "Low", 60);
    s.hot_world
        .set_position(player as u32, 120080., 120000., -3000.);
    s.hot_world
        .set_vitals(player as u32, 100., 1000., 800., 1000., 0., 0.);
    s.sim.parties = Default::default();
    let pid = s
        .sim
        .parties
        .insert_test_party(player, 0, &[(player, "Low"), (id, "Medic")]);
    s.sessions.get_mut(&2).unwrap().party_id = Some(pid);
    let mut out = vec![];
    let full = s.hot_world.get_entity(id as u32).unwrap();
    let start = s.epoch_now_ms() as u64;
    let count = |v: &[OutboundCmd]| {
        v.iter()
            .filter(|c| matches!(c, OutboundCmd::Send(2,f) if f[2]==0x4a))
            .count()
    };
    set_vitals(
        &r.world_data,
        &r.store,
        &mut s,
        id,
        full.hp.into(),
        0.,
        &mut out,
    );
    tick(
        &r.world_data,
        &r.store,
        &mut s,
        slot,
        start,
        start,
        &mut out,
    );
    assert_eq!(count(&out), 1);
    set_vitals(
        &r.world_data,
        &r.store,
        &mut s,
        id,
        full.hp.into(),
        full.mp.into(),
        &mut out,
    );
    let at = start + 2000;
    assert!(tick(
        &r.world_data,
        &r.store,
        &mut s,
        slot,
        at,
        at,
        &mut out
    ));
    let finish = s.sim.living.bot_visibility.pve[&id]
        .care
        .cast
        .as_ref()
        .unwrap()
        .release;
    assert_eq!(count(&out), 1);
    tick(
        &r.world_data,
        &r.store,
        &mut s,
        slot,
        finish,
        finish,
        &mut out,
    );
    assert!(s.hot_world.get_entity(player as u32).unwrap().hp > 100.);
    assert_eq!(count(&out), 2);
}
