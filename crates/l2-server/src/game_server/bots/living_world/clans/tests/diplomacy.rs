use super::*;
use crate::persistence::bot_clans::diplomacy::{Change, Command};

fn config() -> SimulationConfig {
    let mut c = SimulationConfig::default();
    c.bot_population.enabled = true;
    c.clan_simulation.enabled = true;
    c.clan_wars.enabled = true;
    c
}

fn review(
    l: &mut LivingWorld,
    db: &Mutex<WorldStore>,
    cfg: &SimulationConfig,
    fighting: bool,
    now: i64,
) -> Option<Change> {
    let id = l.next_war_review(cfg, now)?;
    let change = l.run_war_review(id, db, &cfg.clan_wars, fighting, now)?;
    l.project_wars(
        &db.lock()
            .unwrap()
            .fetch_all_clan_wars()
            .unwrap()
            .into_iter()
            .collect(),
    );
    Some(change)
}

#[test]
fn distinct_harm_can_start_a_directional_war_and_cooldown_survives_reopen() {
    let (_guard, db, w, mut l) = super::social::pair(15);
    let (a, b) = (l.clans[0].id, l.clans[1].id);
    let cfg = config();
    for tick in [1000, 2000, 61000, 62000] {
        assert!(review(&mut l, &db, &cfg, false, tick).is_none());
    }
    assert_eq!(l.work.war_reviews, 4);
    let enemy = l.clans[1].leader_id;
    let witness = l.clans[0].leader_id;
    for n in 1..=9 {
        let at = HOUR * (n + if n > 6 { 24 } else { 0 });
        l.field_report(witness, enemy, "killed", "aggression", at, n as u64);
    }
    let now = 33 * HOUR + 100;
    l.save_on_close(&w, &db, now);
    let cmd = review(&mut l, &db, &cfg, false, now).unwrap();
    assert_eq!(
        cmd.command,
        Command {
            target: b,
            declare: true,
            reason: "repeated_clan_aggression"
        }
    );
    assert!(l.declared(a, b) && !l.mutual(a, b));
    // Neutral leader, no grievance. A reply is optional.
    assert!(review(&mut l, &db, &cfg, false, now + 1).is_none());
    assert!(!l.declared(b, a));
    let later = now + HOUR;
    assert!(review(&mut l, &db, &cfg, true, later).is_none());
    assert!(l.declared(a, b));
    assert!(review(&mut l, &db, &cfg, false, later + 1).is_none());
    let stop = review(&mut l, &db, &cfg, false, later + 60_000).unwrap();
    assert_eq!(stop.command.reason, "conflict_cooled");
    assert!(!l.declared(a, b));
    let path = db.lock().unwrap().db_path().to_owned();
    let new = Mutex::new(WorldStore::open(&path).unwrap().0);
    l.diplomacy = Default::default();
    assert!(review(&mut l, &new, &cfg, false, later + 120_000).is_none());
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_war_events"), 2);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_wars"), 0);
}

#[test]
fn ownership_alliance_member_floor_and_fresh_incoming_are_checked_by_the_writer() {
    let (_guard, db, _w, l) = super::social::pair(15);
    let (ours, enemy) = (l.clans[0].account(), l.clans[1].account());
    let command = Command {
        target: enemy.clan,
        declare: true,
        reason: "repeated_clan_aggression",
    };
    let mut st = db.lock().unwrap();
    st.conn_execute_for_test("UPDATE clans SET allyId=25");
    assert!(
        st.change_bot_war(ours, command, 100, HOUR)
            .unwrap()
            .is_none()
    );
    st.conn_execute_for_test("UPDATE clans SET allyId=0");
    st.conn_execute_for_test(&format!(
        "UPDATE characters SET clanId=0 WHERE id={}",
        l.bots[16].id
    ));
    assert!(
        st.change_bot_war(ours, command, 200, HOUR)
            .unwrap()
            .is_none()
    );
    st.declare_clan_war(enemy.clan, ours.clan, 220).unwrap();
    let reply = Command {
        reason: "accept_war",
        ..command
    };
    assert!(st.change_bot_war(ours, reply, 250, HOUR).unwrap().is_some());
    let stop = Command {
        declare: false,
        reason: "conflict_cooled",
        ..command
    };
    assert!(st.change_bot_war(ours, stop, 300, HOUR).unwrap().is_some());
    assert!(st.has_clan_war(enemy.clan, ours.clan).unwrap());
    assert!(st.change_bot_war(ours, reply, 350, HOUR).unwrap().is_none());
    st.stop_clan_war(enemy.clan, ours.clan).unwrap();
    st.declare_clan_war(enemy.clan, ours.clan, 400).unwrap();
    assert!(st.change_bot_war(ours, reply, 450, HOUR).unwrap().is_some());
    st.conn_execute_for_test(&format!(
        "UPDATE clans SET leaderId={} WHERE id={}",
        l.bots[1].id, ours.clan
    ));
    assert!(st.change_bot_war(ours, stop, 500, HOUR).is_err());
    assert!(st.has_clan_war(ours.clan, enemy.clan).unwrap());
}

#[test]
fn only_distinct_casualties_trigger_withdrawal_and_the_other_direction_is_kept() {
    let (_guard, db, w, mut l) = super::social::pair(15);
    let (a, b) = (l.clans[0].id, l.clans[1].id);
    for (from, to) in [(a, b), (b, a)] {
        db.lock().unwrap().declare_clan_war(from, to, 1000).unwrap();
    }
    l.project_wars(&HashSet::from([(a, b), (b, a)]));
    let cfg = config();
    for n in 0..8 {
        l.field_report(
            l.bots[1].id,
            l.bots[15].id,
            "killed",
            "aggression",
            2000 + n,
            n as u64,
        );
    }
    l.save_on_close(&w, &db, 3000);
    for at in [3100, 3200] {
        assert!(review(&mut l, &db, &cfg, false, at).is_none());
    }
    assert!(l.mutual(a, b));
    for n in [2, 3] {
        l.field_report(
            l.bots[n].id,
            l.bots[15].id,
            "killed",
            "aggression",
            30_000 + n as i64,
            100 + n as u64,
        );
    }
    l.save_on_close(&w, &db, 40_000);
    let change = review(&mut l, &db, &cfg, false, 65_000).unwrap();
    assert_eq!(change.command.reason, "war_casualties");
    assert!(!l.declared(a, b) && l.declared(b, a));
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_social_memory"), 0);
}
