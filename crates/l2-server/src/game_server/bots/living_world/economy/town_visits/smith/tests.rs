use super::super::tests::{FIELD, GIRAN, fixture, flush, place};
use super::*;
use crate::game_server::{GameRuntime, clan::tests::setup_clan_runtime};
const INPUT: u32 = 129;
const OUTPUT: u32 = 2558;

fn prepare(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64, usize) {
    let (id, leader, slot) = fixture(rt, s, GIRAN);
    let b = &mut s.sim.living.bots[slot];
    b.class_id = 2;
    b.level = 52;
    b.role = "dps".into();
    b.extra_stats.remove("money");
    b.extra_stats.insert(
        "equipmentPlan".into(),
        json!({"status":"active","recipeId":900000+OUTPUT}),
    );
    (id, leader, slot)
}
fn load(rt: &GameRuntime, s: &mut WorldState, slot: usize) {
    let b = &mut s.sim.living.bots[slot];
    let db = rt.store.lock().unwrap();
    for bonus in [3, 0, 0] {
        db.conn_execute_for_test(&format!("INSERT INTO warehouse_items(characterId,selfId,name,amount,enchant,petData) VALUES({},{INPUT},'Sword',1,{bonus},NULL)",b.id));
    }
    b.warehouse = db.bot_storage().unwrap().remove(&b.id);
    let v = b.warehouse.as_ref().unwrap();
    assert_eq!(v.blades.len(), 2);
    assert_eq!(v.occupied, 3);
}
fn goal(s: &WorldState, id: i64) -> Counter {
    let c = s.sim.living.town_visits.followers[&id].goal.unwrap();
    assert!(matches!(c.purpose, Task::Smith(_)));
    c
}
#[test]
fn keeper_then_smith_then_paperdoll_with_two_identical_blades_and_no_remote_forge() {
    let (_d, rt) = setup_clan_runtime("companion-vault-forge");
    let mut s = rt.state.lock().unwrap();
    let (id, leader, slot) = prepare(&rt, &mut s);
    let now = s.epoch_now_ms();
    flush(&rt, &mut s, now);
    load(&rt, &mut s, slot);
    let w = &rt.world_data;
    let mut out = vec![];
    let money = s.sim.living.bots[slot].adena;
    tick(w, &mut s, now, &mut out);
    let keeper = goal(&s, id);
    assert!(matches!(
        keeper.purpose,
        Task::Smith(Ticket {
            action: Action::Withdraw(_),
            ..
        })
    ));
    place(&mut s, id, keeper.at);
    tick(w, &mut s, now + 1000, &mut out);
    assert_eq!(s.sim.living.work.vault_visits, 1);
    assert_eq!(s.sim.living.bots[slot].spare(INPUT), 2);
    assert_eq!(s.sim.living.work.dual_combinations, 0);
    flush(&rt, &mut s, now + 2000);
    let stored = rt
        .store
        .lock()
        .unwrap()
        .fetch_character_warehouse_items(id)
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].enchant, 3);
    tick(w, &mut s, now + 6000, &mut out);
    let smith = goal(&s, id);
    assert_eq!(smith.npc, 7300);
    place(&mut s, id, smith.at);
    place(&mut s, leader, FIELD);
    tick(w, &mut s, now + 7000, &mut out);
    assert_eq!(s.sim.living.work.dual_combinations, 0);
    place(&mut s, leader, GIRAN);
    tick(w, &mut s, now + 12000, &mut out);
    tick(w, &mut s, now + 13000, &mut out);
    assert_eq!(s.sim.living.work.dual_combinations, 1);
    flush(&rt, &mut s, now + 14000);
    let (tx, rx) = std::sync::mpsc::channel();
    s.sim.living.persist_tx = Some(tx);
    tick(w, &mut s, now + 15000, &mut out);
    let PersistCmd::Save(batch) = rx.try_recv().unwrap() else {
        panic!("wear")
    };
    batch.execute(&rt.store);
    let l = &mut s.sim.living;
    l.finish_checkpoint(true);
    let mut db = rt.store.lock().unwrap();
    l.reload_committed_kits(w, &mut db);
    let items = db.load_items(id).unwrap();
    assert_eq!(items.iter().filter(|i| i.self_id == OUTPUT).count(), 1);
    assert!(
        items
            .iter()
            .any(|i| i.self_id == OUTPUT && i.equipped && i.slot == 14)
    );
    assert!(!items.iter().any(|i| i.self_id == INPUT));
    assert_eq!(l.bots[slot].adena, money);
    assert_eq!(l.work.checkpoint_failures, 0);
    drop(db);
    tick(w, &mut s, now + 16000, &mut out);
    let done = &s.sim.living.bots[slot].extra_stats["equipmentPlan"];
    assert_eq!(done["status"], "complete");
    assert_eq!(done["reason"], "dual_sword_equipped");
}

#[test]
fn a_changed_second_sword_rolls_back_the_first_without_selling_a_gift() {
    let (_d, rt) = setup_clan_runtime("companion-forge-race");
    let mut s = rt.state.lock().unwrap();
    let (id, _, slot) = prepare(&rt, &mut s);
    let now = s.epoch_now_ms();
    flush(&rt, &mut s, now);
    load(&rt, &mut s, slot);
    let w = &rt.world_data;
    let mut out = vec![];
    tick(w, &mut s, now, &mut out);
    let keeper = goal(&s, id);
    place(&mut s, id, keeper.at);
    tick(w, &mut s, now + 1000, &mut out);
    let l = &mut s.sim.living;
    let second = l.bots[slot].bag.blades[1].object;
    let mut db = rt.store.lock().unwrap();
    db.conn_execute_for_test(&format!(
        "UPDATE warehouse_items SET enchant=4 WHERE id={second}"
    ));
    let rows = l.snapshot_rows(&l.bots, now + 2000);
    assert!(l.commit_snapshot(&mut db, &rows, &[]).is_err());
    assert_eq!(db.fetch_character_warehouse_items(id).unwrap().len(), 3);
    assert!(
        !db.load_items(id)
            .unwrap()
            .iter()
            .any(|i| i.self_id == INPUT)
    );
    db.conn_execute_for_test(&format!(
        "UPDATE warehouse_items SET enchant=0 WHERE id={second}"
    ));
    l.commit_snapshot(&mut db, &rows, &[]).unwrap();
    assert_eq!(db.fetch_character_warehouse_items(id).unwrap().len(), 1);
    assert_eq!(
        db.load_items(id)
            .unwrap()
            .iter()
            .filter(|i| i.self_id == INPUT)
            .count(),
        2
    );
}

#[test]
fn armory_quote_covers_both_blades_and_a_lost_wallet_cancels_the_step() {
    let (_d, rt) = setup_clan_runtime("companion-dual-armory");
    let mut s = rt.state.lock().unwrap();
    let (id, _, slot) = prepare(&rt, &mut s);
    let now = s.epoch_now_ms();
    let w = &rt.world_data;
    let b = &mut s.sim.living.bots[slot];
    let cash = 40_000_000;
    b.adena = cash;
    b.extra_stats.remove("equipmentPlan");
    b.extra_stats
        .insert("money".into(), json!([100_000, 0, 500, 0]));
    let mut out = vec![];
    tick(w, &mut s, now, &mut out);
    let quote = goal(&s, id);
    let Task::Smith(t) = quote.purpose else {
        panic!()
    };
    assert_eq!(t.action, Action::Buy);
    assert!(t.cost > 0);
    place(&mut s, id, quote.at);
    let wallet = s.sim.living.bots[slot].extra_stats.remove("money").unwrap();
    tick(w, &mut s, now + 1000, &mut out);
    assert_eq!(s.sim.living.work.dual_blades, 0);
    assert_eq!(s.sim.living.bots[slot].adena, cash);
    s.sim.living.bots[slot]
        .extra_stats
        .insert("money".into(), wallet);
    tick(w, &mut s, now + 62000, &mut out);
    place(&mut s, id, quote.at);
    tick(w, &mut s, now + 63000, &mut out);
    assert_eq!(s.sim.living.work.dual_blades, 2);
    assert_eq!(s.sim.living.bots[slot].adena, cash - t.cost);
    flush(&rt, &mut s, now + 64000);
    tick(w, &mut s, now + 69000, &mut out);
    let smith = goal(&s, id);
    assert!(
        matches!(smith.purpose,Task::Smith(Ticket{product,action:Action::Forge,..}) if product==t.product)
    );
    place(&mut s, id, smith.at);
    tick(w, &mut s, now + 70000, &mut out);
    flush(&rt, &mut s, now + 71000);
    assert_eq!(s.sim.living.work.dual_combinations, 1);
    assert_eq!(s.sim.living.work.npc_purchases, 2);
    assert_eq!(s.sim.living.bots[slot].spare(t.product), 1);
    assert_eq!(s.sim.living.bots[slot].adena, cash - t.cost);
}

#[test]
fn an_imported_plan_with_an_owned_product_never_buys_a_second_pair() {
    let (_d, rt) = setup_clan_runtime("companion-dual-already-crafted");
    let mut s = rt.state.lock().unwrap();
    let (id, _, slot) = prepare(&rt, &mut s);
    let now = s.epoch_now_ms();
    let w = &rt.world_data;
    let mut out = vec![];
    let object = crate::game_server::bots::companions::dialogue::tests::gifts::add(
        &rt, &mut s, id, OUTPUT, 1, false,
    );
    tick(w, &mut s, now, &mut out);
    let smith = goal(&s, id);
    assert!(matches!(smith.purpose,Task::Smith(Ticket{action:Action::Wear(o),..}) if o==object));
    place(&mut s, id, smith.at);
    tick(w, &mut s, now + 1000, &mut out);
    assert_eq!(s.sim.living.work.dual_combinations, 0);
    assert_eq!(s.sim.living.work.npc_purchases, 0);
    assert_eq!(
        s.sim.living.bots[slot].extra_stats["equipmentPlan"]["status"],
        "active"
    );
}
