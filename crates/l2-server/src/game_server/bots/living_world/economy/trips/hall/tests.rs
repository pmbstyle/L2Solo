use super::*;
use crate::game_server::bots::living_world::economy::trips::tests::{data, new_hunter};
use crate::game_server::{simulation::ClanHallRegenZone, teleport};
use crate::persistence::ClanHallRow;
use serde_json::json;

fn setup(l: &mut LivingWorld) -> Hall {
    let b = &mut l.bots[0];
    b.clan_id = 41;
    b.activity = "hunting".into();
    b.phase = "cold".into();
    b.next_review_ms = i64::MAX;
    b.party_id = None;
    b.karma = 0;
    b.spot_id = "field".into();
    (b.spot_x, b.spot_y, b.spot_z) = (120_000, 120_000, -3000);
    (b.loc_x, b.loc_y, b.loc_z) = (b.spot_x, b.spot_y, b.spot_z);
    let def = data().clan_halls.iter().find(|h| h.id == 22).unwrap();
    let h = Hall {
        zone: ClanHallRegenZone {
            hall_id: 22,
            spawn: def.spawn,
            bounds: def.bounds,
            hp_pct: 100.,
            mp_pct: 50.,
            service_due_at: 300,
            support_level: 8,
            exp_restore_pct: 25,
        },
        manager: Some((12851, (-16159, 123728, -3096))),
    };
    l.services.halls.compile(data());
    l.services.halls.owners.insert(41, h);
    h
}
#[test]
fn residence_tracks_player_ledger_and_live_not_dead_npc() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let world = &r.world_data;
    let row = ClanHallRow {
        hall_id: 22,
        owner_clan_id: 41,
        exp_level: 25,
        support_level: 6,
        service_due_at: 10,
        ..Default::default()
    };
    r.store.lock().unwrap().upsert_clan_hall(&row).unwrap();
    clan_hall::hydrate_clan_hall_regen_zones(world, &r.store, &mut s.sim.clan_hall_regen_zones);
    halls::refresh(world, &mut s);
    assert!(!s.sim.living.services.halls.owners[&41].open(1));
    let npc = teleport::tests::spawn_npc_in_world(world, &mut s, 12851, -16159, 123728, -3096);
    halls::refresh(world, &mut s);
    let h = s.sim.living.services.halls.owners[&41];
    assert_eq!(h.zone.exp_restore_pct, 25);
    assert_eq!(h.zone.support_level, 6);
    assert!(h.open(9999) && !h.open(10000));
    s.npc_world.npcs.get_mut(&npc).unwrap().dead = true;
    halls::refresh(world, &mut s);
    assert!(!s.sim.living.services.halls.owners[&41].open(1));
    s.sim.clan_hall_regen_zones.clear();
    halls::refresh(world, &mut s);
    assert!(s.sim.living.services.halls.owners.is_empty());
}

#[test]
fn free_visit_recalls_then_walks_filters_loadout_and_returns_without_remote_fighting() {
    let (_dir, _db, mut l, _) = new_hunter();
    let h = setup(&mut l);
    // Bless the Body raises maximum HP. Exercise immediate departure here,
    // and the resulting recovery stay with rented regeneration below.
    l.services.halls.owners.get_mut(&41).unwrap().zone.hp_pct = 0.;
    let b = &l.bots[0];
    let field = here(b);
    let wallet = b.adena;
    l.service_hunters(data(), 1000);
    assert_eq!(l.work.hall_visits, 1);
    let b = &mut l.bots[0];
    assert_eq!(here(b), h.zone.spawn);
    assert!(b.buffs.active.is_empty());
    let saved = serde_json::to_vec(&b.errand).unwrap();
    b.errand = serde_json::from_slice(&saved).unwrap();
    let due = b.errand.as_ref().unwrap().due;
    l.service_hunters(data(), due);
    let b = &l.bots[0];
    let granted: Vec<_> = b.buffs.active.iter().map(|e| e.id).collect();
    assert!(
        granted.contains(&1204) && granted.contains(&1040) && granted.contains(&1068),
        "{granted:?}"
    );
    assert!(
        !granted
            .iter()
            .any(|id| [1257, 1035, 1259, 1085, 1059].contains(id)),
        "{granted:?}"
    );
    assert_eq!(l.work.hall_blessings as usize, granted.len());
    assert!(b.buffs.active.iter().all(|e| e.source_id == 12851));
    assert_eq!(here(b), h.manager.unwrap().1);
    l.service_hunters(data(), due + 1000);
    let b = &l.bots[0];
    assert_eq!(here(b), field);
    assert_eq!(b.activity, "hunting");
    assert_eq!(b.kills, 0);
    assert_eq!(b.adena, wallet);
    assert!(b.errand.is_none());
    assert!(!b.buffs.wants_rebuff(due as u64 + 1000));
}

#[test]
fn paid_functions_and_membership_rechecked_before_cast() {
    for lost in ["membership", "expired", "manager", "party"] {
        let (_dir, _db, mut l, _) = new_hunter();
        setup(&mut l);
        l.service_hunters(data(), 1000);
        let due = l.bots[0].errand.as_ref().unwrap().due;
        let h = l.services.halls.owners.get_mut(&41).unwrap();
        match lost {
            "membership" => l.bots[0].clan_id = 42,
            "expired" => h.zone.service_due_at = due / 1000,
            "manager" => h.manager = None,
            _ => l.bots[0].party_id = Some("already joined".into()),
        }
        l.service_hunters(data(), due);
        assert!(l.bots[0].buffs.active.is_empty(), "{lost}");
        assert_eq!(l.work.hall_cancellations, 1);
        assert_eq!(l.work.hall_blessings, 0);
    }
}

#[test]
fn restart_credits_only_current_owners_once_and_only_during_service() {
    for (kind, credit, visits) in [
        ("paid", 250, 1),
        ("expired", 0, 1),
        ("party", 0, 0),
        ("karma", 0, 0),
        ("crafter", 0, 0),
    ] {
        let (_dir, _db, mut l, _) = new_hunter();
        let h = setup(&mut l);
        let b = &mut l.bots[0];
        match kind {
            "expired" => {
                l.services
                    .halls
                    .owners
                    .get_mut(&41)
                    .unwrap()
                    .zone
                    .service_due_at = 9
            }
            "karma" => b.karma = 1,
            "party" => b.party_id = Some("party".into()),
            "crafter" => b.account = "bot_craft_1".into(),
            _ => (),
        }
        let old = b.exp;
        b.extra_stats.insert(
            "deathExperience".into(),
            json!({"pendingRestoration":true,"expBeforeDeath":old+1000,"expLost":1000}),
        );
        revival::mark_dead(b, 1000);
        b.respawn_at_ms = 9000;
        l.restart_due(data(), 8999, 78);
        assert!(l.bots[0].dead);
        l.restart_due(data(), 9000, 78);
        l.restart_due(data(), 9001, 78);
        let b = &l.bots[0];
        assert!(!b.dead);
        assert_eq!(b.exp - old, credit, "{kind}");
        assert_eq!(l.work.hall_restarts, visits, "{kind}");
        assert_eq!(here(b) == h.zone.spawn, visits == 1);
        assert_eq!(
            b.extra_stats["deathExperience"]["pendingRestoration"],
            false
        );
    }
}

#[test]
fn recovery_wait_survives_handoff_and_accounts_elapsed_time_once() {
    let (_dir, _db, mut l, _) = new_hunter();
    setup(&mut l);
    l.bots[0].hp = 1.;
    l.service_hunters(data(), 1000);
    let due = l.bots[0].errand.as_ref().unwrap().due;
    l.service_hunters(data(), due);
    let b = &mut l.bots[0];
    let hp = b.hp;
    let regen = b.profile.as_ref().unwrap().hp_regen;
    let count = b.buffs.active.len();
    b.phase = "hot".into();
    l.service_hunters(data(), due + 1000);
    assert_eq!(l.bots[0].hp, hp);
    l.bots[0].phase = "cold".into();
    l.service_hunters(data(), due + 5000);
    let b = &l.bots[0];
    let expected =
        (hp + regen * l2_stat_core::regen_state_multiplier(true, false) * 5. * 2.).min(b.max_hp);
    assert!((b.hp - expected).abs() < 0.001, "{} vs {expected}", b.hp);
    assert_eq!(l.work.hall_recoveries, 1);
    assert_eq!(l.work.hall_blessings as usize, count);
}
