use super::*;
use crate::game_server::tests::TempDirGuard;
use crate::persistence::AddItemSpec;

pub(super) fn setup(
    level: i32,
    count: usize,
) -> (
    TempDirGuard,
    Arc<Mutex<WorldStore>>,
    Arc<LoadedWorldData>,
    LivingWorld,
) {
    let guard = TempDirGuard::new("dues");
    let world = Arc::new(LoadedWorldData::minimal_builtin());
    let mut st = WorldStore::open(&guard.path.join("world.sqlite"))
        .unwrap()
        .0;
    st.set_world_data(std::sync::Arc::clone(&world));
    let db = Arc::new(Mutex::new(st));
    let mut l = LivingWorld::default();
    l.initialized = true;
    for n in 1..=count {
        let mut b = make_bot(
            &world,
            &[],
            &db,
            n as u64,
            "human",
            n as u64,
            Some(55),
            1000,
            78,
        )
        .unwrap();
        b.phase = "cold".into();
        b.party_id = None;
        b.adena = 1_000_000;
        b.sp = 0;
        b.activity = "hunting".into();
        b.persona = None;
        l.add_bot(b);
    }
    let leader = l.bots[0].id;
    let members: Vec<_> = l.bots.iter().map(|b| b.id).collect();
    let id = {
        let mut store = db.lock().unwrap();
        let id = store.create_clan("Contributors", leader).unwrap().id;
        store.set_clan_level(id, level).unwrap();
        if members.len() > 1 {
            assert!(
                store
                    .add_clan_members_batch(id, &members[1..])
                    .unwrap()
                    .iter()
                    .all(|x| *x)
            );
        }
        id
    };
    for b in &mut l.bots {
        b.clan_id = id;
    }
    l.clans.push(SimClan {
        id,
        leader_id: leader,
        level,
        members,
        ..Default::default()
    });
    l.save_on_close(&world, &db, 1000);
    (guard, db, world, l)
}

pub(super) fn total(db: &Mutex<WorldStore>, sql: &str) -> i64 {
    let c = rusqlite::Connection::open(db.lock().unwrap().db_path()).unwrap();
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

pub(super) fn cash(db: &Mutex<WorldStore>) -> i64 {
    total(
        db,
        "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_items WHERE selfId=57",
    )
}

fn grant(b: &mut BotState, id: u32) {
    b.bag.push(AddItemSpec {
        self_id: id,
        amount: 1,
        name: "Proof".into(),
        stackable: true,
        slot: 0,
        enchant: 0,
    });
}

#[test]
fn hourly_contributions_are_bounded_retryable_and_never_use_a_player_or_busy_wallet() {
    let (_dir, db, w, mut l) = setup(0, 9);
    l.bots[5].phase = "hot".into();
    l.bots[6].party_id = Some("party".into());
    l.bots[7].account = "bot_craft_3".into();
    l.link_snapshot(l.bots[8].id);
    {
        let _hold = db.lock().unwrap();
        l.review_finances(&w, &db, 2000);
        assert_eq!(l.work.clan_deferrals, 1);
        assert!(l.bots.iter().all(|b| b.adena == 1_000_000));
    }
    l.run_finance_step(&w, &db, 3000);
    assert_eq!(l.work.clan_payments, 4);
    assert_eq!(l.work.clan_investments, 650_000);
    assert_eq!(l.work.clan_dues, 0);
    assert_eq!(cash(&db), 650_000);
    l.run_finance_step(&w, &db, 4000);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM bot_clan_dues"), 5);
    assert!(l.bots[4..].iter().all(|b| b.adena == 1_000_000));
    let balance = |l: &LivingWorld| l.bots.iter().map(|b| b.adena).sum::<i64>() + cash(&db);
    assert_eq!(balance(&l), 9_000_000);
    l.bots[0].adena += 10_000;
    l.finance = Default::default();
    l.review_finances(&w, &db, 5000);
    assert_eq!(cash(&db), 650_000);
    l.run_finance_step(&w, &db, 6000);
    l.review_finances(&w, &db, HOUR + 7000);
    assert_eq!(l.work.clan_dues, 1500);
    assert_eq!(cash(&db), 651_500);
    assert_eq!(balance(&l), 9_010_000);
    assert_eq!(
        total(&db, "SELECT SUM(amount) FROM clan_contributions"),
        651_500
    );
    assert_eq!(
        total(&db, "SELECT SUM(amount) FROM clan_warehouse_ledger"),
        651_500
    );
    l.bots[0].sp = 30_000;
    l.run_finance_step(&w, &db, HOUR + 8000);
    assert_eq!(l.clans[0].level, 1);
    assert_eq!(l.bots[0].sp, 0);
    assert_eq!(cash(&db), 1500);
    assert_eq!(balance(&l), 9_010_000 - 650_000);
}

#[test]
fn no_virtual_proofs_and_a_real_pending_drop_is_consumed_exactly_once() {
    let (_dir, db, w, mut l) = setup(2, 1);
    l.bots[0].sp = 10_000_000;
    l.review_finances(&w, &db, 2000);
    assert_eq!(l.clans[0].level, 2);
    assert_eq!(l.bots[0].sp, 10_000_000);
    let mut sum = 0;
    for (n, (proof, sp)) in [(1419, 500_000), (3874, 1_400_000), (3870, 3_500_000)]
        .into_iter()
        .enumerate()
    {
        grant(&mut l.bots[0], proof);
        grant(&mut l.bots[0], 1864);
        sum += sp;
        l.review_finances(&w, &db, 3000 + n as i64 * 2000);
        assert_eq!(l.clans[0].level, n as i32 + 3);
        assert_eq!(l.bots[0].sp, 10_000_000 - sum);
        assert_eq!(
            l.bots[0].sp,
            db.lock().unwrap().character_by_id(l.bots[0].id).unwrap().sp
        );
        assert_eq!(l.bots[0].spare(proof), 0);
        assert_eq!(l.bots[0].spare(1864), 1 + n as i64);
        assert!(l.bots[0].bag.is_empty());
        assert_eq!(
            total(
                &db,
                "SELECT COUNT(*) FROM items WHERE selfId IN (1419,3874,3870)"
            ),
            0
        );
        l.review_finances(&w, &db, 4000 + n as i64 * 2000);
        assert_eq!(l.clans[0].level, n as i32 + 3);
    }
    assert_eq!(l.work.clan_proofs, 3);
    assert_eq!(l.work.clan_refusals, 0);
}

#[test]
fn membership_race_rolls_back_the_entire_wallet_and_inventory_batch() {
    let (_dir, db, w, mut l) = setup(0, 2);
    let id = l.bots[1].id;
    grant(&mut l.bots[0], 1864);
    db.lock()
        .unwrap()
        .conn_execute_for_test(&format!("UPDATE characters SET clanId=0 WHERE id={id}"));
    l.review_finances(&w, &db, 2000);
    assert_eq!(l.work.clan_refusals, 1);
    assert_eq!(cash(&db), 0);
    assert_eq!(
        total(&db, "SELECT COUNT(*) FROM items WHERE selfId=1864"),
        0
    );
    assert_eq!(total(&db, "SELECT COUNT(*) FROM bot_clan_dues"), 0);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM clan_contributions"), 0);
    assert_eq!(l.bots[0].spare(1864), 1);
    assert!(!l.bots[0].bag.is_empty());
    assert_eq!(l.bots[0].adena, 1_000_000);
    db.lock()
        .unwrap()
        .add_clan_members_batch(l.clans[0].id, &[id])
        .unwrap();
    l.review_finances(&w, &db, 3000);
    assert_eq!(
        total(&db, "SELECT SUM(amount) FROM items WHERE selfId=1864"),
        1
    );
    assert_eq!(cash(&db), 350_000);
    assert_eq!(l.bots[0].adena, 825_000);
}

#[test]
fn proof_in_shared_warehouse_respects_reservations_and_manual_mode() {
    let (_dir, db, w, mut l) = setup(2, 1);
    let clan = l.clans[0].id;
    let exec = |sql: &str| db.lock().unwrap().conn_execute_for_test(sql);
    exec(&format!(
        "INSERT INTO clan_warehouse_items(clanId,selfId,amount,reservedAmount) VALUES({clan},1419,1,1)"
    ));
    l.bots[0].sp = 500_000;
    l.review_finances(&w, &db, 2000);
    assert_eq!(l.clans[0].level, 2);
    exec("UPDATE clan_warehouse_items SET reservedAmount=0");
    exec("UPDATE clan_simulation_clans SET mode='manual'");
    l.review_finances(&w, &db, 3000);
    assert_eq!(l.clans[0].level, 2);
    assert_eq!(l.bots[0].sp, 500_000);
    exec("UPDATE clan_simulation_clans SET mode='autonomous'");
    l.review_finances(&w, &db, 4000);
    assert_eq!(l.clans[0].level, 3);
    assert_eq!(l.bots[0].sp, 0);
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(*) FROM clan_warehouse_items WHERE selfId=1419"
        ),
        0
    );
}

mod campaign;
mod diplomacy;
mod residence;
mod social;
mod settlement;

#[test]
fn existing_world_gets_dues_and_original_personal_bid_payer_on_reopen() {
    let (dir, db, _, mut l) = setup(0, 1);
    let clan = l.clans[0].id;
    {
        let st = db.lock().unwrap();
        st.conn_execute_for_test("DROP TABLE bot_clan_dues");
        st.conn_execute_for_test("ALTER TABLE clan_hall_bids DROP COLUMN paidFromWarehouse");
        st.conn_execute_for_test(&format!(
            "INSERT INTO clan_hall_bids(hallId,clanId,amount,placedAt) VALUES (22,{clan},5000000,1)"
        ));
    }
    drop(db);
    let st = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
    assert!(!st.clan_hall_bids(22)[0].from_warehouse);
    let db = Mutex::new(st);
    l.review_finances(&LoadedWorldData::minimal_builtin(), &db, 2000);
    assert_eq!(l.work.clan_write_failures, 0);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM bot_clan_dues"), 1);
    assert!(cash(&db) > 0);
}

mod recruitment;

#[test]
fn background_party_owns_each_wallet_but_never_a_raid_trade_or_player_party() {
    let (_dir, db, world, mut l) = setup(0, 7);
    let id = "native_party_9".to_string();
    let mut members = Vec::new();
    for b in &mut l.bots[..5] {
        b.party_id = Some(id.clone());
        members.push(b.id);
    }
    l.bots[1].activity = "raid".into();
    l.bots[2].activity = "party_companion".into();
    l.link_snapshot(l.bots[3].id);
    l.bots[5].party_id = Some(id.clone()); // stale party id alone grants no rights
    l.bots[6].party_id = Some("player_5".into());
    l.parties.push(SimParty { id, members });
    l.index_parties();
    l.review_finances(&world, &db, 2000);
    assert_eq!(total(&db, "SELECT COUNT(*) FROM bot_clan_dues"), 2);
    assert_eq!(cash(&db), 350_000);
    for (i, b) in l.bots.iter().enumerate() {
        assert_eq!(
            b.adena,
            if matches!(i, 0 | 4) {
                825_000
            } else {
                1_000_000
            }
        );
    }
    assert_eq!(l.hunting_party(l.bots[0].id).unwrap().len(), 5);
}

#[test]
fn one_tradable_mark_from_a_member_survives_a_delayed_promotion_but_quest_items_do_not_move() {
    let (_guard, db, w, mut l) = setup(2, 3);
    let count = |db: &Mutex<WorldStore>| {
        total(
            db,
            "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_items WHERE selfId=1419",
        )
    };
    for _ in 0..3 {
        grant(&mut l.bots[2], 1419);
    }
    grant(&mut l.bots[2], 3874);
    l.bots[2].phase = "hot".into();
    l.review_finances(&w, &db, 2000);
    assert_eq!(count(&db), 0);
    l.bots[2].phase = "cold".into();
    l.review_finances(&w, &db, 3000);
    l.review_finances(&w, &db, 4000);
    assert_eq!(count(&db), 1);
    assert_eq!(l.bots[2].spare(1419), 2);
    l.bots[0].sp = 2_000_000;
    l.review_finances(&w, &db, 5000);
    l.review_finances(&w, &db, 6000);
    assert_eq!(l.clans[0].level, 3);
    assert_eq!(l.work.clan_marks_deposited, 1);
    assert_eq!(count(&db), 0);
    assert_eq!(l.bots[2].spare(3874), 1);
    assert_eq!(
        total(&db, "SELECT SUM(amount) FROM items WHERE selfId=1419"),
        2
    );
}

#[test]
fn alliance_trial_tracks_real_playtime_roster_changes_and_sp_across_restart() {
    let (_g, db, w, mut l) = setup(3, 5);
    for b in &mut l.bots {
        b.level = 60;
    }
    l.bots[0].sp = 1_000_000;
    l.save_on_close(&w, &db, 1800);
    let elapsed = || {
        total(
            &db,
            "SELECT CAST(json_extract(stateJson,'$.elapsedMs') AS INTEGER) FROM clan_alliance_quests",
        )
    };
    let review = |l: &mut LivingWorld, now| {
        l.review_finances(&w, &db, now);
        // Five members take two slices of four on a new dues pass.
        l.run_finance_step(&w, &db, now);
        assert!(l.finance.reviews.is_empty());
    };
    review(&mut l, 2000);
    review(&mut l, 62000);
    assert_eq!(elapsed(), 60000);
    // Losing one of the three sworn members resets even if a substitute qualifies.
    l.bots[1].level = 59;
    review(&mut l, 122000);
    assert_eq!(elapsed(), 0);
    review(&mut l, 242000);
    assert_eq!(elapsed(), 120000);
    l.finance = Default::default();
    review(&mut l, HOUR);
    assert_eq!(elapsed(), 120000);
    review(&mut l, HOUR + 180000);
    assert_eq!(elapsed(), 300000);
    assert_eq!(l.clans[0].level, 3);
    l.bots[0].sp = 1_400_012;
    review(&mut l, HOUR + 181000);
    assert_eq!(l.clans[0].level, 4);
    assert_eq!(l.bots[0].sp, 12);
    assert_eq!(l.work.alliance_trials, 1);
    assert_eq!(l.work.clan_proofs, 0);
    assert_eq!(
        total(&db, "SELECT COUNT(*) FROM items WHERE selfId=3874"),
        0
    );
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(*) FROM clan_alliance_quests WHERE json_extract(stateJson,'$.stage')='completed'"
        ),
        1
    );
}

#[test]
fn personal_alliance_quest_never_overwritten_by_autonomous_progress() {
    let (_g, db, w, mut l) = setup(3, 4);
    for b in &mut l.bots {
        b.level = 65;
    }
    l.bots[0].sp = 3_000_000;
    l.save_on_close(&w, &db, 1800);
    db.lock().unwrap().conn_execute_for_test("INSERT INTO clan_alliance_quests SELECT id,json_object('kind','player','stage','gathering') FROM clans");
    for now in [2000, 800000] {
        l.review_finances(&w, &db, now);
    }
    assert_eq!(l.clans[0].level, 3);
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(*) FROM clan_alliance_quests WHERE json_extract(stateJson,'$.stage')='gathering'"
        ),
        1
    );
}
