use super::*;
use crate::game_server::{
    manor::tests::setup_fixture,
    skills::{handle_skill_use_request, tick_player_skill_cast},
};
use crate::persistence::AddItemSpec;

#[test]
fn two_c4_controls_require_their_own_weapon_reagents_siege_and_real_impact_time() {
    for (skill, crystal, n, cannon, ms) in
        [(13, 1459, 300, false, 4800), (299, 1460, 120, true, 10000)]
    {
        let (w, db, mut s, conn, player) = setup_fixture();
        let owner = i64::from(player);
        let mut out = vec![];
        let clan = db
            .lock()
            .unwrap()
            .create_clan("Artisans", owner)
            .unwrap()
            .id;
        db.lock().unwrap().set_clan_level(clan, 4).unwrap();
        let actor = s.sessions.get_mut(&conn).unwrap();
        actor.known_skills.insert(skill, (1, false));
        actor.actor.as_mut().unwrap().clan_id = clan;
        assert!(
            s.hot_world
                .set_vitals(player, 1800., 1800., 2000., 2000., 100., 100.)
        );
        db.lock()
            .unwrap()
            .add_item(
                owner,
                AddItemSpec {
                    self_id: crystal,
                    name: "crystal".into(),
                    amount: n,
                    stackable: true,
                    slot: 0,
                    enchant: 0,
                },
            )
            .unwrap();
        let stock = || {
            db.lock()
                .unwrap()
                .character_by_id(owner)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == crystal)
                .map(|i| i.amount)
                .sum::<i64>()
        };
        s.sim.config.sieges.enabled = true;
        let now = s.epoch_now_ms();
        ensure_castles_initialized(&mut s.sim, &db, now);
        ensure_castle_doors(&mut s, 1);
        let gate = s.npc_world.siege_runtime.door_by_catalog_id[&19_210_001];
        let door = s.npc_world.siege_runtime.doors[&gate].clone();
        let c = &mut s.sim.sieges[0];
        c.active = true;
        c.registrations = vec![(clan, "attacker".into())];
        c.attacker_clan_id = Some(clan);
        assert!(s.hot_world.set_position(player, 0., 0., 0.));
        handle_skill_use_request(&w, &db, &mut s, conn, skill, false, &mut out);
        assert!(s.sessions[&conn].combat.active_cast.is_none());
        assert_eq!(stock(), n);
        let b = l2_siege_core::catalog_data::GLUDIO_DEF.battlefield.bounds;
        assert!(s.hot_world.set_position(player, ((b[0]+b[3])/2.) as f32,
            (b[1]+50.) as f32, ((b[2]+b[5])/2.) as f32));
        handle_skill_use_request(&w, &db, &mut s, conn, skill, false, &mut out);
        let cast = s.sessions[&conn]
            .combat
            .active_cast
            .as_ref()
            .expect("registered attacker casts");
        assert!(cast.is_summon_skill);
        let release = cast.land_at_ms;
        tick_player_skill_cast(&w, &db, &mut s, conn, player, true, release, &mut out);
        let id = s
            .npc_world
            .active_summon_for_owner(owner)
            .expect("summoned in field");
        assert_eq!(stock(), 0);
        for actor in [player, id] {
            assert!(s.hot_world.set_position(actor, door.x as f32,
                door.y as f32 + 180., door.z as f32));
        }
        assert!(!s.npc_world.summons[&id].weapon.as_ref().unwrap().bot());
        s.sessions.get_mut(&conn).unwrap().target_id = Some(gate as i32);
        let act = |s: &mut WorldState, button| {
            summon::on_action_use_with_store(&w, s, conn, button, false, Some(&db), &mut vec![])
        };
        let casting = |s: &WorldState| s.npc_world.summons[&id].weapon.as_ref().unwrap().pending;
        act(&mut s, if cannon { 1000 } else { 0x29 });
        assert!(casting(&s).is_none());
        act(&mut s, if cannon { 0x29 } else { 1000 });
        let hit = casting(&s).expect("cast on gate").release;
        assert!(hit >= ms);
        summon::tick_summons(&w, &db, &mut s, hit - 1, &mut out);
        assert_eq!(s.npc_world.siege_runtime.doors[&gate].hp, door.hp);
        summon::tick_summons(&w, &db, &mut s, hit, &mut out);
        let after = s.npc_world.siege_runtime.doors[&gate].hp;
        assert!(after < door.hp);
        assert!(!fire(
            &w,
            &mut s,
            id,
            if cannon { 0x20 } else { 1000 },
            gate,
            hit,
            &mut out
        ));
        assert!(fire(
            &w,
            &mut s,
            id,
            if cannon { 0x20 } else { 1000 },
            gate,
            hit + 1000,
            &mut out
        ));
        s.sim.sieges[0].owner_clan_id = Some(clan);
        summon::tick_summons(&w, &db, &mut s, hit + 1000 + ms, &mut out);
        assert_eq!(s.npc_world.siege_runtime.doors[&gate].hp, after);
        assert!(s.npc_world.active_summon_for_owner(owner).is_none());
    }
}
