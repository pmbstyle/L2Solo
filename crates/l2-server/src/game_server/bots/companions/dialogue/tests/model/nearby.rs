use super::orders::offer;
use super::*;
use crate::game_server::bots::buff_service::tests::{actor, spawn};
use crate::game_server::bots::hot_bot_combat;

#[test]
fn a_model_can_only_offer_the_nearby_service_requested_by_the_same_speaker() {
    for (job, question, action, meaning) in [
        (17, "Could you buff me?", "buff_target", "payment"),
        (16, "Could you patch me up?", "heal_target", "single-target"),
    ] {
        let (_guard, rt) = setup_clan_runtime("nearby-model");
        let mut s = rt.state.lock().unwrap();
        let player = spawn_clan_player(&rt, &mut s, 1, "patient", "Patient", 60);
        let mut b = actor(&rt, 449, job);
        b.name = "Polaris".into();
        b.karma = 0;
        let id = b.id;
        spawn(&rt, &mut s, b, 120000);
        s.hot_world
            .set_position(player as u32, 120200., 120000., -3000.);
        s.hot_world
            .set_vitals(player as u32, 450., 1000., 500., 1000., 0., 0.);
        s.sim.manual_now_ms = Some(10000);
        s.sessions.get_mut(&1).unwrap().target_id = Some(99);
        let m = model(&rt, &mut s, 2);
        let mana = s.sim.living.bots[0].mp;
        for disappeared in [true, false] {
            s.sessions.get_mut(&1).unwrap().known_bots.insert(id);
            assert!(speak(&rt, &mut s, CHAT_TELL, question).is_empty());
            let result = offer(&m.sent(), action, meaning);
            if disappeared {
                s.sessions.get_mut(&1).unwrap().known_bots.remove(&id);
            }
            m.output.send(result).unwrap();
            let events = poll(&rt, &mut s, None).0;
            assert!(!events.iter().any(|(_, line)| line.contains("Invented")));
            assert!(s.sessions[&1].party_id.is_none());
            assert_eq!(s.sessions[&1].target_id, Some(99));
            if disappeared {
                assert_eq!(s.sim.living.bots[0].mp, mana);
                assert!(
                    s.sessions[&1].active_trade.is_none() && s.sessions[&1].buff_offer.is_none()
                );
            } else if job == 17 {
                let q = s.sessions[&1]
                    .buff_offer
                    .as_ref()
                    .unwrap_or_else(|| panic!("no quote {events:?}"));
                assert!(q.price > 0 && q.seller == id && q.player == player);
                assert!(s.sessions[&1].active_trade.is_some());
                assert_eq!(s.sim.living.bots[0].mp, mana);
            } else {
                assert!(s.sim.living.bots[0].mp < mana, "no heal {events:?}");
                assert_eq!(s.hot_world.get_entity(player as u32).unwrap().hp, 450.);
                let mut out = vec![];
                hot_bot_combat::tick_bot_pve_combat(
                    &rt.world_data,
                    &rt.store,
                    &mut s,
                    20_000,
                    20_000,
                    &mut out,
                );
                assert!(s.hot_world.get_entity(player as u32).unwrap().hp > 450.);
            }
        }
        m.server.join().unwrap();
    }
}
