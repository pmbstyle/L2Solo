use super::*;
use l2_clan_core::social::SocialSnapshot;
use std::sync::mpsc::channel;

pub(super) fn pair(
    n: usize,
) -> (
    TempDirGuard,
    Arc<Mutex<WorldStore>>,
    Arc<LoadedWorldData>,
    LivingWorld,
) {
    let (guard, db, w, mut l) = setup(3, n * 2);
    let ids = l.clans[0].members.split_off(n);
    let mut st = db.lock().unwrap();
    for id in &ids {
        st.conn_execute_for_test(&format!("UPDATE characters SET clanId=0 WHERE id={id}"));
    }
    let cid = st.create_clan("Neighbours", ids[0]).unwrap().id;
    st.set_clan_level(cid, 3).unwrap();
    if n > 1 {
        assert!(
            st.add_clan_members_batch(cid, &ids[1..])
                .unwrap()
                .into_iter()
                .all(|ok| ok)
        );
    }
    l.clans.push(SimClan {
        id: cid,
        leader_id: ids[0],
        members: ids,
        level: 3,
        ..Default::default()
    });
    for b in &mut l.bots[n..] {
        b.clan_id = cid
    }
    drop(st);
    (guard, db, w, l)
}

fn history(db: &Mutex<WorldStore>, clan: i64) -> SocialSnapshot {
    let conn = rusqlite::Connection::open(db.lock().unwrap().db_path()).unwrap();
    let text: String = conn
        .query_row(
            "SELECT snapshotJson FROM clan_social_memory WHERE clanId=?",
            [clan],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn committed_prefix_failure_retry_and_late_receipt_cannot_duplicate_a_death() {
    let (_guard, db, w, mut l) = pair(2);
    let (a, b) = (l.bots[0].id, l.bots[2].id);
    let (home, enemy) = (l.clans[0].id, l.clans[1].id);
    let (sender, receiver) = channel();
    l.persist_tx = Some(sender);
    let run = || {
        let PersistCmd::Save(work) = receiver.try_recv().unwrap() else {
            panic!()
        };
        work.execute(&db);
    };
    l.field_report(a, b, "attacked", "aggression", 1100, 4);
    assert!(l.schedule_checkpoint(&db, 1200));
    // Death arrives after capture of the previous batch.
    l.field_report(a, b, "killed", "aggression", 1350, 4);
    let retry = l.clan_reports[1].clone();
    run();
    l.finish_checkpoint(true);
    assert_eq!(l.clan_reports.len(), 1);
    assert!(l.atomic_rows.contains_key(&a) && l.atomic_rows.contains_key(&b));
    assert_eq!(history(&db, home).revision, 1.);
    db.lock().unwrap().conn_execute_for_test(
        "CREATE TRIGGER fail_social BEFORE UPDATE ON clan_social_memory
        BEGIN SELECT RAISE(ABORT,'injected rollback'); END;",
    );
    assert!(l.schedule_checkpoint(&db, 1400));
    run();
    l.finish_checkpoint(true);
    assert_eq!(l.clan_reports.len(), 1);
    assert_eq!(l.work.checkpoint_failures, 1);
    assert_eq!(total(&db, "SELECT SUM(killed) FROM clan_war_combat"), 0);
    db.lock()
        .unwrap()
        .conn_execute_for_test("DROP TRIGGER fail_social");
    assert!(l.schedule_checkpoint(&db, 1500));
    run();
    l.finish_checkpoint(true);
    assert!(l.clan_reports.is_empty());
    l.persist_tx = None;
    l.queue_report(retry);
    l.save_on_close(&w, &db, 1600);
    assert_eq!(total(&db, "SELECT SUM(killed) FROM clan_war_combat"), 1);
    assert_eq!(history(&db, home).revision, 2.);
    let snap = history(&db, home);
    let individual = snap
        .relations
        .iter()
        .find(|r| r.kind == "character")
        .unwrap();
    assert!((11.99..=12.).contains(&individual.hostility));
    assert_eq!(individual.reasons.as_ref().unwrap()[0].event_type, "killed");
    let clan = snap.relations.iter().find(|r| r.kind == "clan").unwrap();
    assert_eq!(clan.target_id, enemy as f64);
    assert!((4.19..=4.201).contains(&clan.hostility));
    assert!(history(&db, enemy).relations[0].discipline.is_some());
    assert!(l.clan_reports.is_empty());
}

#[test]
fn membership_and_justification_are_captured_at_hit_not_at_checkpoint() {
    let (_guard, db, w, mut l) = pair(2);
    let (a, b) = (l.bots[0].id, l.bots[3].id);
    let (home, enemy) = (l.clans[0].id, l.clans[1].id);
    l.clans[0].at_war_with.push(enemy);
    l.clans[1].at_war_with.push(home);
    l.field_report(a, b, "killed", "aggression", 2000, 3);
    l.clans[1].at_war_with.clear();
    l.field_report(b, a, "attacked", "defense", 2050, 4);
    l.save_on_close(&w, &db, 2200);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_social_memory"), 0);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_war_combat"), 2);
    l.field_report(a, b, "killed", "aggression", 2300, 5);
    db.lock()
        .unwrap()
        .conn_execute_for_test(&format!("UPDATE characters SET clanId=0 WHERE id={b}"));
    l.bots[3].clan_id = 0;
    l.save_on_close(&w, &db, 2500);
    assert!(history(&db, enemy).relations[0].discipline.is_none());
    assert_eq!(
        history(&db, home).relations.len(),
        1,
        "one non-leader cannot implicate the whole clan"
    );
    l.field_report(a, l.bots[2].id, "killed", "provoked", 86_420_001, 6);
    l.save_on_close(&w, &db, 86_420_005);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_war_combat"), 1);
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(DISTINCT updatedAt) FROM clan_social_memory"
        ),
        2
    );
}

#[test]
fn contribution_help_and_player_conflict_share_js_memory_with_caps() {
    let (_guard, db, w, mut l) = setup(0, 4);
    let (owner, leader, member) = (l.clans[0].id, l.bots[0].id, l.bots[1].id);
    l.review_finances(&w, &db, 2000);
    let snap = history(&db, owner);
    assert!(
        snap.relations
            .iter()
            .any(|r| r.target_id == member as f64 && r.trust > 0.)
    );
    assert!(!snap.relations.iter().any(|r| r.target_id == leader as f64));
    l.hunt_report(member, leader, 0, 3000);
    l.player_incident(member, 99, 0, &HashSet::new(), false, 4000);
    l.player_incident(member, 99, 0, &HashSet::new(), true, 4010);
    l.save_on_close(&w, &db, 4100);
    let snap = history(&db, owner);
    let r = snap.relations.iter().find(|r| r.target_id == 99.).unwrap();
    assert!((11.99..=12.).contains(&r.hostility));
    assert_eq!(r.evidence.as_ref().unwrap().len(), 1);
    assert!(
        snap.relations
            .iter()
            .any(|r| r.target_id == leader as f64 && r.trust == 1.)
    );
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_war_combat"), 0);
}
