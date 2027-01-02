use super::*;
use crate::game_server::{bots::companions::speech, clan::tests::spawn_clan_player};
use l2_c4_protocol::{PacketReader, unframe_body};

fn setup(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64) {
    let id = super::super::tests::companion(rt, s, 16, 1000., 1000.);
    s.sim.parties = Default::default();
    let player = spawn_clan_player(rt, s, 2, "patient", "Patient", 60);
    s.hot_world
        .set_position(player as u32, 120080., 120000., -3000.);
    s.hot_world
        .set_vitals(player as u32, 350., 1000., 800., 1000., 0., 0.);
    s.sessions.get_mut(&2).unwrap().known_bots.insert(id);
    let b = &mut s.sim.living.bots[0];
    b.activity = "hunting".into();
    b.party_id = None;
    b.karma = 0;
    b.errand = None;
    (id, player)
}
fn lines(out: &[OutboundCmd], bot: i64) -> Vec<String> {
    out.iter()
        .filter_map(|cmd| {
            let OutboundCmd::Send(2, packet) = cmd else {
                return None;
            };
            let body = unframe_body(packet).unwrap();
            if body[0] != 0x4a {
                return None;
            }
            let mut r = PacketReader::new(&body);
            if r.read_d().unwrap() != bot as i32 {
                return None;
            }
            assert_eq!(r.read_d().unwrap(), CHAT_TELL);
            r.read_s().unwrap();
            Some(r.read_s().unwrap())
        })
        .collect()
}
#[test]
fn heal_uses_a_real_cast_and_rechecks_the_exact_patient_on_release() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (id, player) = setup(&r, &mut s);
    let name = s.sim.living.bots[0].name.clone();
    let mut out = vec![];
    s.sim.manual_now_ms = Some(10000);
    let mut t = s.epoch_now_ms() as u64;
    for scenario in ["moved", "reselected", "lost", "ok"] {
        s.sessions.get_mut(&2).unwrap().known_bots.insert(id);
        s.hot_world
            .set_position(player as u32, 120080., 120000., -3000.);
        s.hot_world
            .set_vitals(player as u32, 350., 1000., 800., 1000., 0., 0.);
        s.sim.living.bots[0].buffs = Default::default();
        let before = s.hot_world.get_entity(id as u32).unwrap().mp;
        out.clear();
        s.sessions.get_mut(&2).unwrap().recent_chat_ms.clear();
        r.on_speak(
            &mut s,
            2,
            CHAT_TELL,
            "heal me".into(),
            Some(name.clone()),
            &mut out,
        );
        let p = &s.sim.living.bot_visibility.pve[&id].care;
        let cast = p
            .cast
            .as_ref()
            .unwrap_or_else(|| panic!("no heal started at {scenario} {:?}", lines(&out, id)));
        assert!(!cast.spell.group && !cast.spell.self_only && !cast.spell.mana);
        let finish = cast.release;
        assert!(finish > t && lines(&out, id).is_empty());
        let paid = s.hot_world.get_entity(id as u32).unwrap().mp;
        assert!(paid < before);
        assert_eq!(s.hot_world.get_entity(player as u32).unwrap().hp, 350.);
        match scenario {
            "moved" => {
                s.hot_world
                    .set_position(player as u32, 121501., 120000., -3000.);
            }
            "reselected" => s.sessions.get_mut(&2).unwrap().bot_dialogue = Default::default(),
            "lost" => {
                s.sessions.get_mut(&2).unwrap().known_bots.remove(&id);
            }
            _ => {}
        }
        assert!(tick(
            &r.world_data,
            &r.store,
            &mut s,
            0,
            finish,
            finish,
            &mut out
        ));
        assert_eq!(
            s.hot_world.get_entity(player as u32).unwrap().hp > 350.,
            scenario == "ok"
        );
        assert_eq!(lines(&out, id).len(), usize::from(scenario == "ok"));
        assert_eq!(s.hot_world.get_entity(id as u32).unwrap().mp, paid);
        assert!(s.sim.parties.group_for_char(id).is_none());
        t = finish + 30000;
        s.sim.manual_now_ms = Some(t);
    }
}

#[test]
fn a_report_negation_unseen_actor_exhaustion_or_full_health_spends_nothing() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (id, player) = setup(&r, &mut s);
    let snap = s.hot_world.get_entity(id as u32).unwrap();
    for (text, hp, mp, known) in [
        ("Do not heal me", 300., snap.mp, true),
        ("I saw you heal her", 300., snap.mp, true),
        ("heal", 1000., snap.mp, true),
        ("heal", 300., 0., true),
        ("heal", 300., snap.mp, false),
    ] {
        if !known {
            s.sessions.get_mut(&2).unwrap().known_bots.remove(&id);
        }
        s.hot_world
            .set_vitals(player as u32, hp, 1000., 800., 1000., 0., 0.);
        s.hot_world
            .set_vitals(id as u32, snap.hp, snap.max_hp, mp, snap.max_mp, 0., 0.);
        speech::direct_message(&r, &mut s, 2, id, text, &mut vec![]);
        assert!(!s.sim.living.bot_visibility.pve[&id].care.casting());
        assert_eq!(s.hot_world.get_entity(id as u32).unwrap().mp, mp);
    }
}
