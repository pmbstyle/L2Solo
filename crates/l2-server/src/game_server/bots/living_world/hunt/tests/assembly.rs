use super::*;

fn resolve(l: &mut LivingWorld, now: i64) {
    let mut config = SimulationConfig::default();
    config.bot_population.background_party_enabled = true;
    l.resolve_hunts(world(), &config, now, false);
}

#[test]
fn an_unsafe_partial_party_waits_for_its_traveler() {
    for n in [2, 3] {
        let mut l = team(&vec![0; n]);
        l.index_parties();
        let last = n - 1;
        for b in &mut l.bots {
            b.mob_id = DEADLY;
        }
        let hp = l.bots[0].hp * 0.5;
        l.bots[0].hp = hp;
        l.bots[last].activity = "traveling".into();
        resolve(&mut l, 6000);
        assert_eq!(l.work.cold_assembly_waits, 1);
        assert_eq!(
            (l.work.attacks, l.work.npc_attacks, l.work.npc_kills),
            (0, 0, 0)
        );
        assert!(l.bots[0].hp > hp);
        assert!(l.bots[..last].iter().all(|b| b.last_resolved_ms == 6000
            && b.kill_progress == 0.
            && b.hunt.as_ref().is_none_or(|m| !m.engaged())));
        assert_eq!(l.bots[last].last_resolved_ms, 1000);
        for b in &mut l.bots {
            b.mob_id = MOB;
        }
        l.bots[last].activity = "hunting".into();
        l.bots[last].last_resolved_ms = 10_999;
        resolve(&mut l, 11_000);
        assert_eq!(l.work.npc_kills, 0);
        assert!(
            l.work.attacks <= n as u64,
            "no catch-up for an absent member"
        );
        resolve(&mut l, 16_000);
        assert!(l.work.attacks > 0);
        assert_eq!(l.work.cold_separated_pulls, 0);
    }
}

#[test]
fn death_holds_the_pull_but_does_not_prevent_a_paid_resurrection() {
    use crate::game_server::bots::{profile, revival};
    let mut l = team(&[0, 0]);
    l.index_parties();
    let b = &mut l.bots[0];
    b.level = 60;
    b.class_id = 16;
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills = vec![(1016, 5, false)];
    profile::refresh(b, world(), kit, &[], true);
    let loc = (b.loc_x, b.loc_y, b.loc_z);
    let cost = b.profile.as_ref().unwrap().tactics.rescue.unwrap().mp;
    let mp = b.mp;
    b.next_resolve_ms = 1001;
    let t = &mut l.bots[1];
    (t.loc_x, t.loc_y, t.loc_z) = loc;
    revival::record_death(t, world(), 7, 100, Default::default(), 1000);
    resolve(&mut l, 1001);
    assert!(l.bots[1].dead);
    assert_eq!(l.bots[0].mp, mp - cost);
    let release = l.bots[0].next_resolve_ms;
    resolve(&mut l, release);
    assert!(!l.bots[1].dead);
    assert_eq!(l.work.resurrections, 1);
    assert_eq!(l.work.attacks, 0);
    assert_eq!(l.work.cold_separated_pulls, 0);
}

#[test]
fn a_late_party_cannot_attack_a_field_its_leader_has_already_written_off() {
    let mut l = team(&[0, 0]);
    l.index_parties();
    l.contest_lost(1);
    assert!(l.avoids_with_party(&l.bots[0], &l.bots[0].spot_id));
    // The follower is due before the leader and no alternate field exists.
    l.bots[0].next_resolve_ms = 11_000;
    resolve(&mut l, 6000);
    assert_eq!(l.work.cold_assembly_waits, 1);
    assert_eq!(l.work.npc_attacks, 0);
    assert_eq!(l.work.attacks, 0);
    assert_eq!(l.bots[1].last_resolved_ms, 6000);
}

#[test]
fn assembly_respects_both_js_boundaries_and_pays_for_the_walk() {
    let mut l = team(&[0, 0]);
    l.index_parties();
    l.spots = build_spots(world());
    let s = l
        .spots
        .iter()
        .find(|s| s.npc_level == 7. && s.habitat.field != 0)
        .unwrap();
    for b in &mut l.bots {
        sync_bot_spot_location(b, s, true);
    }
    let mut job = plan(&l, &[0, 1], 6000, true).remove(0);
    l.bots[1].loc_x += 900;
    l.bots[1].loc_z += 200;
    assert!(job.assemble(&mut l, world(), 6000));
    assert!(!job.assembling);
    l.bots[1].loc_z += 1;
    let at = (l.bots[1].loc_x, l.bots[1].loc_z);
    resolve(&mut l, 6000);
    assert_eq!(l.work.cold_assembly_trips, 1);
    assert_eq!(l.bots[1].activity, "traveling");
    assert_eq!((l.bots[1].loc_x, l.bots[1].loc_z), at);
    assert!(l.bots[1].errand.is_some());
    assert_eq!(l.work.attacks, 0);
    let away = &l.bots[1];
    let before = (away.exp, away.kills, away.last_resolved_ms);
    resolve(&mut l, 6100);
    assert_eq!(l.work.cold_assembly_trips, 1);
    let away = &l.bots[1];
    assert_eq!((away.exp, away.kills, away.last_resolved_ms), before);
    assert_eq!(away.activity, "traveling");
}

#[test]
fn present_members_can_cover_a_traveling_leader_without_sharing_remote_rewards() {
    for n in [2, 3] {
        let mut l = team(&vec![0; n]);
        l.index_parties();
        l.bots[0].activity = "traveling".into();
        let before = (l.bots[0].exp, l.bots[0].adena, l.bots[0].kills);
        for b in &mut l.bots[1..] {
            let p = b.profile.as_mut().unwrap();
            p.stats.p_atk = 1e6;
            p.stats.p_atk_rnd = 0.;
            p.tactics.attacks.clear();
        }
        resolve(&mut l, 16000);
        assert!(l.work.npc_kills > 0);
        assert_eq!(l.work.cold_assembly_waits, 0);
        assert_eq!(before, (l.bots[0].exp, l.bots[0].adena, l.bots[0].kills));
        assert_eq!(l.bots[0].last_resolved_ms, 1000);
        assert_eq!(l.parties[0].members.len(), n);
    }
}

#[test]
fn saved_solo_hunter_walks_out_of_talking_island_before_combat() {
    let mut l = team(&[0]);
    l.spots = build_spots(world());
    let s = l
        .spots
        .iter()
        .find(|s| s.npc_id == 120 && s.x < -80000 && s.y > 220000)
        .unwrap();
    let b = &mut l.bots[0];
    sync_bot_spot_location(b, s, false);
    let town = (-86184, 241400, -3728);
    (b.loc_x, b.loc_y, b.loc_z) = town;
    b.kill_progress = 0.8;
    let xp = b.exp;
    assert!(
        world()
            .zones
            .is_in_peace_zone(town.0.into(), town.1.into(), Some(town.2))
    );
    resolve(&mut l, 16000);
    let b = &l.bots[0];
    assert_eq!((b.loc_x, b.loc_y, b.loc_z), town);
    assert_eq!(b.activity, "traveling");
    assert!(b.errand.is_some());
    assert_eq!((b.exp, b.kill_progress, l.work.attacks), (xp, 0., 0));
}
