use super::*;
mod holds;
use crate::game_server::tests::TempDirGuard;
use std::sync::OnceLock;
const NOW: i64 = 1_000_000;
fn data() -> &'static Arc<LoadedWorldData> {
    static DATA: OnceLock<Arc<LoadedWorldData>> = OnceLock::new();
    DATA.get_or_init(|| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        Arc::new(LoadedWorldData::load_from_dir(&dir).unwrap())
    })
}
fn scene(classes: &[u32]) -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld) {
    let dir = TempDirGuard::new("spot-conflict");
    let mut db = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
    db.set_world_data(std::sync::Arc::clone(data()));
    let store = Arc::new(Mutex::new(db));
    let mut l = LivingWorld::default();
    l.initialized = true;
    for (i, &class) in classes.iter().enumerate() {
        let seq = 47 + i as u64;
        let mut b = make_bot_with_class(
            data(),
            &[],
            &store,
            seq,
            "human",
            seq,
            Some(45),
            NOW,
            78,
            Some(class),
            None,
            None,
        )
        .unwrap();
        b.activity = "hunting".into();
        b.phase = "cold".into();
        b.spot_id = "same".into();
        b.merchant_title = None;
        b.loc_x = 120000 + 20 * i as i32;
        b.loc_y = 120000;
        b.loc_z = -3000;
        (b.spot_x, b.spot_y, b.spot_z) = (b.loc_x, b.loc_y, b.loc_z);
        b.hp = b.max_hp;
        b.mp = b.max_mp;
        b.kill_progress = 0.;
        assert!(
            b.available_for_contest(data(), NOW),
            "{} {} {}",
            b.name,
            b.class_id,
            b.activity
        );
        l.add_bot(b);
    }
    (dir, store, l)
}
fn config(n: usize) -> SimulationConfig {
    let mut c = SimulationConfig::default();
    c.bot_population.enabled = true;
    c.bot_population.max_bots = n as _;
    c.bot_population.max_playing_population = n as _;
    c.bot_population.pvp_aggression = 1.;
    c
}
fn start(l: &mut LivingWorld) {
    assert!(
        l.begin_bout(data(), 0, 1, false, true, NOW),
        "{:?}",
        l.work.spot_refusals
    );
    assert!(l.bots[..2].iter().all(|b| b.activity == "pvp"));
}
#[test]
fn begin_is_exclusive_and_protects_clans_parties_and_absent_opponents() {
    let (_dir, _store, mut l) = scene(&[2, 12]);
    let (a, b) = (l.bots[0].id, l.bots[1].id);
    l.bots[0].clan_id = 12;
    l.bots[1].clan_id = 12;
    assert!(!l.begin_bout(data(), 0, 1, false, true, NOW));
    l.bots[1].clan_id = 13;
    l.bots[1].loc_x += 2000;
    assert!(!l.begin_bout(data(), 0, 1, false, true, NOW));
    l.bots[1].loc_x -= 2000;
    l.parties.push(SimParty {
        id: "one".into(),
        members: vec![a, b],
    });
    for m in &mut l.bots {
        m.party_id = Some("one".into());
    }
    l.index_parties();
    assert!(!l.begin_bout(data(), 0, 1, false, true, NOW));
    l.parties.clear();
    for m in &mut l.bots {
        m.party_id = None;
    }
    l.index_parties();
    l.bots[1].kill_progress = 0.5;
    assert!(!l.begin_bout(data(), 0, 1, false, true, NOW));
    l.bots[1].kill_progress = 0.;
    start(&mut l);
    assert!(!l.begin_bout(data(), 1, 0, false, true, NOW));
    l.advance_bouts(data(), &config(2), NOW + 60_000);
    assert_eq!(l.work.feud_actions, 0);
    assert_eq!(l.work.feud_end_reasons["deadline"], 1);
    assert!(
        l.bots
            .iter()
            .all(|b| !b.extra_stats.contains_key("peoplePoints"))
    );
    assert!(
        l.bots
            .iter()
            .all(|b| b.activity == "hunting" && !b.available_for_contest(data(), NOW + 61_000))
    );
}
#[test]
fn cast_survives_sqlite_reopen_exactly_once_and_hits_tracked_cp() {
    let (_dir, store, mut l) = scene(&[12, 2]);
    let (a, b) = (l.bots[0].id, l.bots[1].id);
    let mp = l.bots[0].mp;
    l.bots[1]
        .buffs
        .reserve(recovery::ACTION_LOCK, NOW as u64, 9000);
    let c = config(2);
    start(&mut l);
    l.advance_bouts(data(), &c, NOW + 1);
    let f = l.contests.bouts[0]
        .roster
        .iter()
        .find(|f| f.id == a)
        .unwrap();
    let ready = f.ready;
    let paid = f.cast.unwrap();
    let remaining = l.bots[0].mp;
    assert!(remaining < mp && ready > NOW + 1);
    assert_eq!(l.work.feud_spells, 0);
    l.save_on_close(data(), &store, NOW + 1);
    drop(l);
    let mut restored = LivingWorld::default();
    restored.initialize(data(), &c, &store, NOW + 1);
    assert_eq!(restored.work.feud_restores, 1);
    let idx = restored.by_id[&a];
    let victim = restored.by_id[&b];
    let cp = restored.bots[victim].profile.as_ref().unwrap().max_cp;
    for i in [idx, victim] {
        let m = &mut restored.bots[i];
        m.phase = "hot".into();
        let max = m.profile.as_ref().unwrap().max_cp;
        restored.bot_visibility.insert_test_tracked(m.id);
        restored.bot_visibility.set_tracked_cp(m.id, max, max);
    }
    restored.advance_bouts(data(), &c, ready - 1);
    assert_eq!(restored.work.feud_spells, 0);
    restored.advance_bouts(data(), &c, ready);
    assert_eq!(
        restored.work.feud_spells, 1,
        "skill {}, {:?}",
        paid.id, restored.work.feud_end_reasons
    );
    assert_eq!(restored.work.feud_hot_actions, 1);
    assert!((restored.bots[idx].mp - remaining).abs() < 0.01);
    assert!(restored.bot_visibility.tracked_cp(b).unwrap().0 < cp);
    assert!(restored.bots[idx].flag_until() > ready);
    assert!(restored.contests.packets.iter().any(|(id, p)| *id == a
        && p == &l2_c4_protocol::game_responses::encode_magic_skill_launched(
            a as i32,
            paid.id as i32,
            paid.rank,
            &[b as i32]
        )));
    restored.advance_bouts(data(), &c, ready);
    assert_eq!(restored.work.feud_spells, 1);
    restored.bots[idx].activity = "party_companion".into();
    restored.advance_bouts(data(), &c, ready + 1);
    assert_eq!(restored.work.feud_end_reasons["interrupted"], 1);
    assert_eq!(restored.bots[idx].activity, "party_companion");
    assert!(
        !restored.bots[idx]
            .extra_stats
            .contains_key("nativeEncounter")
    );
    let saved = restored.bots[victim].carry_cp(cp, ready + 1);
    assert_eq!(saved, restored.bot_visibility.tracked_cp(b).unwrap().0);
}
#[test]
fn lethal_hit_records_pk_or_pvp_flag_and_persists_tallies() {
    for flagged in [false, true] {
        let (_dir, store, mut l) = scene(&[2, 12]);
        let (a, b) = (l.bots[0].id, l.bots[1].id);
        l.bots[0].profile.as_mut().unwrap().tactics.attacks.clear();
        l.bots[0].profile.as_mut().unwrap().accuracy = 10000.;
        l.bots[1].set_cp(0., NOW);
        l.bots[1].hp = 1.;
        if flagged {
            l.bots[1].flag_until_ms = NOW + 9000;
        }
        start(&mut l);
        l.advance_bouts(data(), &config(2), NOW + 1);
        assert_eq!(l.work.feud_deaths, 1);
        l.advance_bouts(data(), &config(2), NOW + 900);
        assert!(l.bots.iter().all(|b| b.extra_stats["peoplePoints"] == 1));
        assert_eq!(l.work.feud_pk, u64::from(!flagged));
        assert_eq!(l.work.feud_swings, 1);
        assert_eq!(l.bots[0].tally(), if flagged { [1, 0] } else { [0, 1] });
        assert_eq!(l.bots[0].karma > 0, !flagged);
        assert!(l.bots[1].dead && l.bots[1].respawn_at_ms == NOW + 90000);
        assert_eq!(
            l.bots[1].last_interaction(a),
            Some((Interaction::Killed, NOW))
        );
        assert!(l.bots[0].flag_expired(NOW + 15000));
        assert!(!l.bots[0].flag_expired(NOW + 15001));
        assert!(l.atomic_rows.contains_key(&a) && l.atomic_rows.contains_key(&b));
        l.save_on_close(data(), &store, NOW + 2);
        let rows = store.lock().unwrap().bot_tallies().unwrap();
        assert_eq!(
            rows,
            vec![(a, i32::from(flagged), i32::from(!flagged), l.bots[0].karma)]
        );
    }
}
#[test]
fn healer_pays_for_a_real_restore_and_malformed_roster_is_released() {
    let (_dir, _store, mut l) = scene(&[16, 2]);
    let hp = l.bots[0].max_hp * 0.5;
    let mp = l.bots[0].mp;
    l.bots[0].hp = hp;
    l.bots[1]
        .buffs
        .reserve(recovery::ACTION_LOCK, NOW as u64, 9000);
    start(&mut l);
    let cfg = config(2);
    l.advance_bouts(data(), &cfg, NOW + 1);
    assert!(l.bots[0].mp < mp);
    assert_eq!(l.bots[0].hp, hp);
    let ready = l.contests.bouts[0]
        .roster
        .iter()
        .find(|f| f.id == l.bots[0].id)
        .unwrap()
        .ready;
    l.advance_bouts(data(), &cfg, ready);
    assert_eq!(l.work.feud_heals, 1);
    assert!(l.bots[0].hp > hp);
    assert_eq!(l.bots[0].flag_until(), 0);
    l.bots[1].extra_stats.remove("nativeEncounterId");
    l.contests.bouts.clear();
    l.restore_contests(ready);
    assert!(l.contests.bouts.is_empty());
    assert!(
        l.bots
            .iter()
            .all(|b| b.activity == "hunting" && !b.extra_stats.contains_key("nativeEncounterId"))
    );
}

#[test]
fn field_casualty_debits_xp_once_and_uses_the_killer_declaration_for_the_discount() {
    use l2_cold_world_core::death::c4_death_experience_loss;
    let config = config(2);
    for (sent, received) in [(false, false), (false, true), (true, false), (true, true)] {
        let (_guard, db, mut l) = scene(&[2, 12]);
        for (slot, id, other, outgoing) in [(0, 21, 22, sent), (1, 22, 21, received)] {
            l.bots[slot].clan_id = id;
            l.clans.push(SimClan {
                id,
                at_war_with: if outgoing { vec![other] } else { vec![] },
                ..Default::default()
            });
        }
        l.bots[0].profile.as_mut().unwrap().tactics.attacks.clear();
        l.bots[0].profile.as_mut().unwrap().accuracy = 10000.;
        l.bots[1].set_cp(0., NOW);
        l.bots[1].hp = 1.;
        let before = l.bots[1].exp;
        let expected = c4_death_experience_loss(
            l.bots[1].level,
            config.general.max_level,
            &data().static_world.experience().levels,
            sent,
        );
        assert!(expected > 0 && expected < before);
        start(&mut l);
        l.advance_bouts(data(), &config, NOW + 1);
        l.advance_bouts(data(), &config, NOW + 900);
        assert_eq!(before - l.bots[1].exp, expected);
        assert_eq!(l.work.feud_pk, u64::from(!(sent && received)));
        assert_eq!(
            l.bots[1].extra_stats["deathExperience"]["expLost"],
            expected
        );
        assert_eq!(
            l.bots[1].extra_stats["deathExperience"]["pendingRestoration"],
            true
        );
        l.save_on_close(data(), &db, NOW + 1000);
        assert!(l.clan_reports.is_empty());
    }
}

#[test]
fn player_experience_is_bounded_and_remembers_the_last_pair_after_restart() {
    let (_dir, _db, mut l) = scene(&[2]);
    let id = l.bots[0].id;
    let points = |l: &LivingWorld| l.bots[0].extra_stats["peoplePoints"].as_u64().unwrap();
    for other in [100, 100, 101, 100] {
        l.study_player(id, other, 121_234);
    }
    assert_eq!(points(&l), 2);
    assert_eq!(
        l.bots[0].extra_stats["peopleEpisode"],
        format!("hot:101:{id}:2")
    );
    l.bots[0].relations = None;
    l.study_player(id, 101, 130_000);
    assert_eq!(points(&l), 2);
    l.study_player(id, 101, 180_000);
    assert_eq!(points(&l), 3);
    for other in 200..300 {
        l.study_player(id, other, 180_001);
    }
    assert_eq!(l.bots[0].relations.as_ref().unwrap().people.len(), 32);
    assert_eq!(l.people_error(&l.bots[0], false), 0.);
}

#[test]
fn a_waiting_hunters_grievance_is_judged_once_at_the_visitors_arrival() {
    for hot in [false, true] {
        let (_dir, _store, mut l) = scene(&[2, 2]);
        let mut cfg = config(2);
        cfg.bot_population.cold_competition_actions_enabled = true;
        cfg.bot_population.cold_competition_pvp_enabled = true;
        cfg.bot_population.cold_competition_conflicts_enabled = true;
        l.spots = vec![BotSpot {
            habitat: Habitat {
                field: 1,
                species: 2,
                density: 2,
                room: 4,
                ..Default::default()
            },
            key: "native_spot_21_0".into(),
            x: 120000,
            y: 120000,
            z: -3000,
            npc_id: 21,
            npc_name: "prey".into(),
            npc_level: 45.,
            npc_exp: 110.,
            npc_sp: 10.,
            npc_max_hp: 200.,
            spacing: 200.,
        }];
        l.hunt_index = HuntingSpots::build(&l.spots, 78);
        let (owner, incoming) = (l.bots[0].id, l.bots[1].id);
        for k in 1..=4 {
            assert!(l.bots[0].remember(incoming, Interaction::Killed, false, NOW - 5 + k));
        }
        l.contests.ready = true;
        for (i, b) in l.bots.iter_mut().enumerate() {
            b.clan_id = 0;
            b.karma = 0;
            b.spot_id = l.spots[0].key.clone();
            b.mob_id = 21;
            if hot {
                b.phase = "hot".into();
                l.bot_visibility.insert_test_tracked(b.id);
            }
            l.contests.track(i, b, &l.hunt_index, &l.spots, NOW);
        }
        assert_eq!(l.contests.queue.len(), 1);
        // Test the actual roll, even for worlds with low-assertiveness personas.
        let ground = l.contests.at[0].spot.unwrap();
        for step in 1..=500 {
            l.bots[1].risk.step = step;
            if l.encounter_on_arrival(data(), &cfg, 1, ground, NOW)
                .is_some()
            {
                break;
            }
        }
        l.tick_contests(data(), &cfg, NOW);
        if hot {
            let seen = l.take_sighting().unwrap();
            assert_eq!(
                (seen.actor, seen.peer, seen.reason),
                (owner, incoming, "revenge")
            );
            assert_eq!(seen.stays, [1, 1]);
            assert!(l.contests.bouts.is_empty());
            l.tick_contests(data(), &cfg, NOW + 1100);
            assert!(l.take_sighting().is_none());
        } else {
            assert_eq!(l.contests.bouts[0].principals, [owner, incoming]);
            assert_eq!(l.work.feud_starts, 1);
            assert!(l.take_sighting().is_none());
        }
    }
}
