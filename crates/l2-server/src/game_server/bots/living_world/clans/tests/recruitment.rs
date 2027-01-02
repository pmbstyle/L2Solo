use super::*;
use crate::config::ClanSimulationConfig as Config;
use crate::persistence::bot_clans::Intake;

fn free(n: usize) -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld) {
    let dir = TempDirGuard::new("founders");
    let w = Arc::new(LoadedWorldData::minimal_builtin());
    let mut st = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
    st.set_world_data(std::sync::Arc::clone(&w));
    let db = Arc::new(Mutex::new(st));
    let mut l = LivingWorld::default();
    l.initialized = true;
    for seq in 1..=n {
        let mut b = make_bot_with_class(
            &w,
            &[],
            &db,
            seq as u64,
            "human",
            seq as u64,
            Some(25),
            1000,
            78,
            Some(1),
            None,
            None,
        )
        .unwrap();
        b.activity = "hunting".into();
        b.role = "dps".into();
        let p = b.persona.as_mut().unwrap();
        p.drive = "progression";
        p.traits.assertiveness = 0.;
        p.traits.sociability = 0.;
        p.traits.commitment = 0.5;
        l.add_bot(b);
    }
    (dir, db, l)
}
fn lead(b: &mut BotState) {
    let p = b.persona.as_mut().unwrap();
    p.traits.assertiveness = 1.;
    p.traits.sociability = 1.;
}
#[test]
fn review_clans_excludes_olympiad_bots_from_founding_and_growth() {
    let (_guard, db, mut l) = free(4);
    let cfg = Config {
        founder_quorum: 2,
        max_bot_clans: 1,
        max_bot_member_share: 1.0,
        existing_clan_suitability_threshold: 0.,
        ..Config::default()
    };
    lead(&mut l.bots[0]);
    lead(&mut l.bots[1]);
    l.note_party_run(&[0, 1, 2], 1500);
    l.bots[0].activity = "olympiad".into();
    l.bots[3].activity = "siege".into();
    l.recruit(&cfg, &db, 2000);
    assert_eq!(l.clans.len(), 1);
    let clan = l.clans[0].id;
    assert_eq!(l.clans[0].leader_id, l.bots[1].id);
    assert_eq!(l.bots[2].clan_id, clan);
    assert_eq!(l.bots[0].clan_id, 0);

    l.bots[3].activity = "hunting".into();
    l.note_party_run(&[1, 3], 2500);
    l.recruit(&cfg, &db, 3000);
    assert_eq!(l.bots[3].clan_id, clan);
    assert_eq!(l.bots[0].clan_id, 0);
}

#[test]
fn founders_need_a_profession_party_history_and_top_traits_then_pick_missing_roles() {
    let (_guard, db, mut l) = free(10);
    lead(&mut l.bots[3]);
    l.bots[6].role = "healer".into();
    l.bots[7].role = "tank".into();
    l.bots[8].role = "buffer".into();
    l.bots[9].role = "mage".into();
    let cfg = Config::default();
    l.recruit(&cfg, &db, 2000);
    assert!(l.clans.is_empty());
    l.note_party_run(&[0, 3], 2500);
    l.bots[3].class_id = 0;
    l.recruit(&cfg, &db, 3000);
    assert!(l.clans.is_empty());
    l.bots[3].class_id = 1;
    l.recruit(&cfg, &db, 4000);
    let c = &l.clans[0];
    assert_eq!(c.leader_id, l.bots[3].id);
    assert_eq!(c.members.len(), 5);
    for i in 6..10 {
        assert!(c.members.contains(&l.bots[i].id));
    }
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(*) FROM characters WHERE clanId<>0 AND clanPrivileges=2047"
        ),
        1
    );
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(*) FROM clan_simulation_clans WHERE json_extract(stateJson,'$.naming.version')=1"
        ),
        1
    );
    // A veteran with established relations scores ahead of a stranger.
    for i in 0..4 {
        l.note_party_run(&[0, 3], 5000 + i);
    }
    let leader = l.bots[3].id;
    l.bots[0].remember(leader, Interaction::Resurrected, false, 6100);
    l.recruit(&cfg, &db, 6200);
    assert_eq!(l.clans.len(), 1);
    assert_ne!(l.bots[0].clan_id, 0);
    assert_eq!(l.bots[1].clan_id, 0);
}

#[test]
fn one_cooldown_rolls_back_the_entire_quorum_but_not_an_independent_founder() {
    let (_guard, db, l) = free(10);
    let mut st = db.lock().unwrap();
    let id = |i: usize| l.bots[i].id;
    let founders = |base: usize| Intake {
        existing: None,
        members: (base..base + 3).map(id).collect(),
    };
    let cfg = Config {
        founder_quorum: 3,
        max_bot_member_share: 0.5,
        ..Config::default()
    };
    st.conn_execute_for_test(&format!(
        "UPDATE characters SET clanJoinExpiryTime=8000 WHERE id={}",
        id(2)
    ));
    let result = st
        .recruit_bots(&[founders(0), founders(3)], &cfg, 3000)
        .unwrap();
    assert!(result[0].is_none());
    let clan = result[1].as_ref().unwrap().0;
    assert_eq!(st.fetch_clans().len(), 1);
    assert_eq!(st.fetch_clan_members(clan).len(), 3);
    assert_eq!(st.character_by_id(id(0)).unwrap().clan_id, 0);
    assert!(st.recruit_bots(&[founders(0)], &cfg, 9000).unwrap()[0].is_none());
    let o = Owner {
        clan,
        leader: id(3),
        level: 0,
    };
    let group = Intake {
        existing: Some(o),
        members: vec![id(0), id(1)],
    };
    assert!(st.recruit_bots(&[group], &cfg, 9100).unwrap()[0].is_some());
    assert_eq!(st.fetch_clan_members(clan).len(), 5);
    assert_eq!(st.character_by_id(id(2)).unwrap().clan_id, 0);
}

#[test]
fn scan_reaches_later_windows_and_excludes_permanent_service() {
    let (_guard, db, mut l) = free(11);
    lead(&mut l.bots[8]);
    l.bots[10].account = "bot_craft_11".into();
    l.note_party_run(&[8, 7], 1500);
    let cfg = Config {
        founder_quorum: 3,
        resolve_batch_size: 3,
        ..Config::default()
    };
    l.recruit(&cfg, &db, 2000);
    l.recruit(&cfg, &db, 3000);
    assert!(l.clans.is_empty());
    l.recruit(&cfg, &db, 4000);
    assert_eq!(l.clans.len(), 1);
    assert_eq!(l.clans[0].leader_id, l.bots[8].id);
    assert_eq!(l.bots[10].clan_id, 0);
    assert_eq!(l.work.clan_candidates, 9);
}

#[test]
fn enrollment_stays_off_the_world_thread_and_publishes_only_committed_members() {
    let (_guard, db, mut l) = free(10);
    let cfg = Config::default();
    lead(&mut l.bots[3]);
    l.note_party_run(&[0, 3], 2500);
    l.start_worker_threads(&SimulationConfig::default(), &db);
    let st = db.lock().unwrap();
    l.recruit(&cfg, &db, 4000);
    assert!(l.receipt.is_some());
    assert!(l.clans.is_empty());
    assert!(l.bots.iter().all(|b| b.clan_id == 0));
    // Before the queued writer can see this offer a human action locks
    // out the founder. Do not publish the other four as a ghost clan.
    st.conn_execute_for_test(&format!(
        "UPDATE characters SET clanJoinExpiryTime=6000 WHERE id={}",
        l.bots[3].id
    ));
    l.recruit(&cfg, &db, 4500);
    assert!(l.finance.retry_intake);
    drop(st);
    l.finish_checkpoint(true);
    assert!(l.clans.is_empty());
    assert_eq!(l.work.clan_refusals, 1);
    assert!(l.bots.iter().all(|b| b.clan_id == 0));
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clans"), 0);
    l.recruit(&cfg, &db, 6500);
    assert!(l.receipt.is_some());
    assert!(!l.finance.retry_intake);
    l.flush_persist_barrier();
    assert!(l.clans.is_empty());
    l.finish_checkpoint(true);
    assert_eq!(l.clans.len(), 1);
    assert_eq!(l.work.clan_recruits, 5);
    assert_eq!(l.work.clan_foundings, 1);
    let c = &l.clans[0];
    assert_eq!(c.leader_id, l.bots[3].id);
    assert_eq!(c.members.len(), 5);
    let st = db.lock().unwrap();
    for b in &l.bots {
        assert_eq!(b.clan_id, st.character_by_id(b.id).unwrap().clan_id);
    }
}
