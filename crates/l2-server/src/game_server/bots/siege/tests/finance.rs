use super::*;
use crate::persistence::bot_clans::castle::SiegeWindow;
use l2_siege_core::tax::MAX_ADENA;

const HOUR: i64 = 3_600_000;

fn vault(store: &WorldStore, query: &str) -> i64 {
    rusqlite::Connection::open(store.db_path())
        .unwrap()
        .query_row(query, [], |r| r.get(0))
        .unwrap()
}
fn fund(store: &WorldStore, id: i64, qty: i64, held: i64) {
    store.conn_execute_for_test(&format!(
        "INSERT INTO clan_warehouse_items(clanId,selfId,amount,reservedAmount)
        VALUES({id},57,{qty},{held})"
    ));
}
fn balance(store: &WorldStore) -> i64 {
    vault(
        store,
        "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_items WHERE selfId=57",
    )
}
fn contract(owner: i64, now: i64) -> SiegeWindow {
    SiegeWindow {
        castle: 1,
        owner,
        starts_at: now,
        ends_at: now + HOUR,
    }
}
fn defend(rt: &GameRuntime, s: &mut WorldState, ms: u64) {
    s.sim.manual_now_ms = Some(ms);
    castle::tick_siege_structures(&rt.world_data, &rt.store, s, ms, &mut Vec::new());
}

#[test]
fn autonomous_lord_sets_the_tax_once_and_sweeps_only_surplus_with_warehouse_headroom() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let id = company(&rt, &mut s, 65, 4, &[5, 16]);
    let now = s.epoch_now_ms();
    in_window(&mut s, now);
    s.sim.sieges[0].owner_clan_id = Some(id);
    {
        let mut db = rt.store.lock().unwrap();
        db.set_castle_owner_and_finance_atomic(1, id, &[], 5, 10500)
            .unwrap();
        db.conn_execute_for_test(
            "UPDATE castle_sieges SET state=json_set(state,'$.residence.keep',42) WHERE castleId=1",
        );
        fund(&db, id, MAX_ADENA - 300, 100);
        defend(&rt, &mut s, 10_000);
        assert_eq!(
            vault(
                &db,
                "SELECT json_extract(state,'$.residence.tax') FROM castle_sieges WHERE castleId=1"
            ),
            5
        );
    }
    defend(&rt, &mut s, 12_000);
    assert_eq!(s.sim.sieges[0].tax_percent, 15);
    assert_eq!(s.sim.sieges[0].treasury, 10500);
    let at = now + 2_000 + HOUR;
    {
        let mut db = rt.store.lock().unwrap();
        db.save_castle_finance(&[crate::persistence::CastleFinanceUpdate {
            castle_id: 1,
            tax_percent: 8,
            treasury: 10500,
        }])
        .unwrap();
        assert_eq!(
            db.settle_castle(1, id, at - 1).unwrap().unwrap().review_at,
            at
        );
        assert_eq!(balance(&db), MAX_ADENA - 300);
    }
    defend(&rt, &mut s, 12_000 + HOUR as u64);
    assert_eq!(
        (s.sim.sieges[0].tax_percent, s.sim.sieges[0].treasury),
        (8, 10_200)
    );
    let mut db = rt.store.lock().unwrap();
    assert_eq!(balance(&db), MAX_ADENA);
    assert_eq!(
        vault(
            &db,
            "SELECT SUM(amount) FROM clan_warehouse_ledger WHERE operation='castle_tax'"
        ),
        300
    );
    assert_eq!(
        vault(
            &db,
            "SELECT json_extract(state,'$.residence.keep') FROM castle_sieges WHERE castleId=1"
        ),
        42
    );
    assert!(db.settle_castle(1, id + 1, at).is_err());
    db.conn_execute_for_test("UPDATE clan_warehouse_items SET amount=100");
    let r = db.settle_castle(1, id, at + HOUR).unwrap().unwrap();
    assert_eq!((r.treasury, r.tax, balance(&db)), (10_000, 8, 300));
    assert_eq!(
        vault(
            &db,
            "SELECT max(warehouseRevision) FROM clan_warehouse_ledger"
        ),
        2
    );
}

#[test]
fn delayed_garrison_hire_preserves_reservations_and_cannot_pay_twice_on_restart_or_capture() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let id = company(&rt, &mut s, 65, 4, &[5, 16]);
    let now = s.epoch_now_ms();
    let window = contract(id, now);
    in_window(&mut s, now);
    let c = &mut s.sim.sieges[0];
    c.active = true;
    c.starts_at = now;
    c.ends_at = window.ends_at;
    c.owner_clan_id = Some(id);
    c.registrations.push((id + 10, "attacker".into()));
    for cid in 1..=7 {
        assert_eq!(
            rt.world_data
                .castle_services
                .castle(cid)
                .unwrap()
                .garrison_fee,
            Some(30_000)
        );
    }
    {
        let mut db = rt.store.lock().unwrap();
        db.set_castle_owner_and_finance_atomic(1, id, &[], 5, 29900)
            .unwrap();
        db.save_castle_siege_registrations(1, &c.registrations)
            .unwrap();
        fund(&db, id, 70, 30);
        fund(&db, id, 60, 0);
        defend(&rt, &mut s, 10_000);
        assert!(s.npc_world.siege_runtime.guards.is_empty());
        assert_eq!(balance(&db), 130);
    }
    let door = s.npc_world.siege_runtime.door_by_catalog_id[&19210001];
    s.npc_world.siege_runtime.doors.get_mut(&door).unwrap().hp = 10;
    defend(&rt, &mut s, 12_000);
    assert_eq!(s.npc_world.siege_runtime.doors[&door].hp, 10);
    assert_eq!(s.npc_world.siege_runtime.guards.len(), 384);
    assert_eq!(s.sim.sieges[0].treasury, 0);
    let mut fresh = crate::game_server::simulation::WorldSim::new(s.sim.config.clone(), 0);
    castle::ensure_castles_initialized(&mut fresh, &rt.store, now + 3_000);
    assert_eq!(
        (fresh.sieges[0].starts_at, fresh.sieges[0].ends_at),
        (now, window.ends_at)
    );
    assert_eq!(
        fresh.sieges[0].registrations,
        [(id + 10, "attacker".to_owned())]
    );
    let mut db = rt.store.lock().unwrap();
    assert_eq!(
        db.begin_castle_defense(window, Some(30000), now + 3_000)
            .unwrap(),
        (true, 0)
    );
    assert_eq!(balance(&db), 30);
    assert_eq!(
        vault(&db, "SELECT SUM(reservedAmount) FROM clan_warehouse_items"),
        30
    );
    assert_eq!(
        vault(
            &db,
            "SELECT SUM(amount) FROM clan_warehouse_ledger WHERE operation='castle_garrison'"
        ),
        100
    );
    assert!(db.settle_castle(1, id, now + 4_000).unwrap().is_none());
    db.save_castle_ownership_with_reg_atomic(
        1,
        id + 10,
        &[id],
        Some(id),
        Some(window.ends_at),
        true,
        Some(id + 10),
    )
    .unwrap();
    assert!(
        db.begin_castle_defense(window, Some(30_000), now + 5000)
            .is_err()
    );
    assert_eq!(
        db.begin_castle_defense(contract(id + 10, now), Some(30_000), now + 5000)
            .unwrap(),
        (false, 0)
    );
    assert!(db.active_siege_windows(window.ends_at).unwrap().is_empty());
}

#[test]
fn denied_contract_survives_a_deposit_and_human_membership_blocks_the_next_siege() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let id = company(&rt, &mut s, 65, 4, &[5, 16]);
    let now = s.epoch_now_ms();
    let window = contract(id, now);
    {
        let mut db = rt.store.lock().unwrap();
        db.set_castle_owner_and_finance_atomic(1, id, &[], 5, 29900)
            .unwrap();
        fund(&db, id, 100, 1);
        assert_eq!(
            db.begin_castle_defense(window, Some(30000), now).unwrap(),
            (false, 29900)
        );
        fund(&db, id, 100_000, 0);
        assert_eq!(
            db.begin_castle_defense(window, Some(30000), now + 1)
                .unwrap(),
            (false, 29900)
        );
        assert_eq!(balance(&db), 100100);
    }
    let human =
        crate::game_server::clan::tests::spawn_clan_player(&rt, &mut s, 1, "Human", "Human", 68);
    let mut db = rt.store.lock().unwrap();
    assert!(db.add_clan_member(human, id, 0).unwrap());
    assert!(db.settle_castle(1, id, now + HOUR).unwrap().is_none());
    assert_eq!(
        db.begin_castle_defense(contract(id, now + HOUR), Some(30000), now + HOUR)
            .unwrap(),
        (false, 29900)
    );
    assert_eq!(balance(&db), 100100);
    assert_eq!(vault(&db, "SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
}

#[test]
fn failed_journal_insert_rolls_back_warehouse_treasury_and_contract() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let id = company(&rt, &mut s, 65, 4, &[5, 16]);
    let now = s.epoch_now_ms();
    let mut db = rt.store.lock().unwrap();
    db.set_castle_owner_and_finance_atomic(1, id, &[], 5, 29900)
        .unwrap();
    fund(&db, id, 100, 0);
    db.conn_execute_for_test("CREATE TRIGGER reject_garrison BEFORE INSERT ON clan_warehouse_ledger BEGIN SELECT RAISE(ABORT,'full'); END");
    assert!(
        db.begin_castle_defense(contract(id, now), Some(30000), now)
            .is_err()
    );
    assert_eq!(balance(&db), 100);
    assert_eq!(
        vault(
            &db,
            "SELECT json_extract(state,'$.residence.treasury') FROM castle_sieges WHERE castleId=1"
        ),
        29900
    );
    assert!(db.active_siege_windows(now).unwrap().is_empty());
    db.conn_execute_for_test("DROP TRIGGER reject_garrison");
    assert_eq!(
        db.begin_castle_defense(contract(id, now), Some(30000), now)
            .unwrap(),
        (true, 0)
    );
    assert_eq!(balance(&db), 0);
}

#[test]
fn uncontested_defense_never_charges_for_guards_and_capture_retires_the_old_roster() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let id = company(&rt, &mut s, 65, 4, &[5, 16]);
    let now = s.epoch_now_ms();
    in_window(&mut s, now);
    let c = &mut s.sim.sieges[0];
    c.starts_at = now;
    c.ends_at = now + HOUR;
    c.active = true;
    c.owner_clan_id = Some(id);
    c.treasury = 50_000;
    rt.store
        .lock()
        .unwrap()
        .set_castle_owner_and_finance_atomic(1, id, &[], 5, 50_000)
        .unwrap();
    defend(&rt, &mut s, 10_000);
    assert!(s.npc_world.siege_runtime.guards.is_empty());
    assert_eq!(s.sim.sieges[0].treasury, 50_000);
    s.sim.sieges[0]
        .registrations
        .push((id + 1, "attacker".into()));
    defend(&rt, &mut s, 12_000);
    assert_eq!(s.sim.sieges[0].treasury, 20_000);
    assert_eq!(s.npc_world.siege_runtime.guards.len(), 384);
    let mut db = rt.store.lock().unwrap();
    assert_eq!(balance(&db), 0);
    assert_eq!(
        vault(
            &db,
            "SELECT COUNT(*) FROM clan_warehouse_ledger WHERE operation='castle_garrison'"
        ),
        0
    );
    // Restoring the same owner after a second transfer must not revive a paid contract.
    db.save_castle_ownership_with_reg_atomic(
        1,
        id + 1,
        &[id],
        Some(id),
        Some(now + HOUR),
        true,
        Some(id + 1),
    )
    .unwrap();
    db.save_castle_ownership_with_reg_atomic(
        1,
        id,
        &[id, id + 1],
        Some(id),
        Some(now + HOUR),
        true,
        Some(id),
    )
    .unwrap();
    assert_eq!(
        db.begin_castle_defense(contract(id, now), Some(30_000), now + 10_000)
            .unwrap(),
        (false, 20_000)
    );
}
