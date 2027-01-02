use super::*;
use crate::game_server::{
    GameRuntime,
    bots::companions::{
        self,
        dialogue::tests::{
            gear::party as gather,
            gifts::{add, durable, packets, setup, total},
        },
    },
    clan::tests::setup_clan_runtime,
    party,
};
use crate::persistence::WAREHOUSE_DEPOSIT_FEE_PER_SLOT as FEE;
const PART: u32 = 4049;
pub(super) const GIRAN: Point = (83396, 147904, -3400);
pub(super) const FIELD: Point = (44000, 99800, -2100);

pub(super) fn place(s: &mut WorldState, key: i64, (x, y, z): Point) {
    assert!(
        s.hot_world
            .set_position(key as u32, x as f32, y as f32, z as f32)
    );
    let l = &mut s.sim.living;
    if let Some(&slot) = l.by_id.get(&key) {
        let b = &mut l.bots[slot];
        (b.loc_x, b.loc_y, b.loc_z) = (x, y, z);
    }
}
pub(super) fn fixture(rt: &GameRuntime, s: &mut WorldState, at: Point) -> (i64, i64, usize) {
    let (id, p, _) = setup(rt, s);
    gather(s, id, p);
    let l = &mut s.sim.living;
    l.suppliers = Suppliers::build(&rt.world_data);
    let slot = l.by_id[&id];
    s.sessions.get_mut(&1).unwrap().target_id = None;
    place(s, p, at);
    place(s, id, at);
    (id, p, slot)
}

fn burden(rt: &GameRuntime, s: &mut WorldState, slot: usize, id: u32) -> i64 {
    let b = &s.sim.living.bots[slot];
    let (_, load, _, max) = b.inventory_limits(&rt.world_data).unwrap();
    let count = ((max * 0.74 - load) / rt.world_data.item_wire[&id].mass).ceil() as i64;
    assert!(count > 0);
    add(rt, s, b.id, id, count, true);
    count
}

pub(super) fn flush(rt: &GameRuntime, s: &mut WorldState, t: i64) {
    let l = &mut s.sim.living;
    l.finish_checkpoint(true);
    assert!(l.schedule_checkpoint(&rt.store, t));
    l.finish_checkpoint(true);
    assert!(l.atomic_rows.is_empty());
}

#[test]
fn warns_in_the_field_walks_with_the_party_and_pays_only_at_a_keeper() {
    let (_d, rt) = setup_clan_runtime("companion-unload");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let (id, p, slot) = fixture(&rt, &mut s, FIELD);
    assert_eq!(town(FIELD), None);
    let units = burden(&rt, &mut s, slot, PART);
    let now = s.epoch_now_ms();
    let mut out = Vec::new();
    tick(w, &mut s, now, &mut out);
    assert_eq!(s.sim.living.work.capacity_warnings, 1);
    assert!(packets(&out).contains(&0x4a));
    assert!(s.sim.living.town_visits.goal(id).is_none());
    tick(w, &mut s, now + 2000, &mut out);
    assert_eq!(s.sim.living.work.capacity_warnings, 1);
    place(&mut s, p, GIRAN);
    tick(w, &mut s, now + 3000, &mut out);
    assert!(s.sim.living.town_visits.goal(id).is_none());
    place(&mut s, id, GIRAN);
    tick(w, &mut s, now + 4000, &mut out);
    let l = &s.sim.living;
    let goal = l.town_visits.followers[&id].goal.unwrap();
    assert!(matches!(goal.purpose, Task::Unload));
    assert!(l.suppliers.keepers.valid(goal.npc, goal.at));
    let before = distance(&l.bots[slot], goal.at);
    let cash = l.bots[slot].adena;
    party::tick_party(&mut s, 1000, &mut out);
    assert!(distance(&s.sim.living.bots[slot], goal.at) < before);
    // Neither movement nor changing zones incurs a fee.
    assert_eq!(s.sim.living.bots[slot].adena, cash);
    place(&mut s, p, FIELD);
    place(&mut s, id, goal.at);
    tick(w, &mut s, now + 5000, &mut out);
    assert!(s.sim.living.town_visits.goal(id).is_none());
    assert_eq!(s.sim.living.bots[slot].adena, cash);
    place(&mut s, p, GIRAN);
    tick(w, &mut s, now + 10000, &mut out);
    tick(w, &mut s, now + 11000, &mut out);
    tick(w, &mut s, now + 12000, &mut out);
    let l = &s.sim.living;
    assert_eq!(l.work.companion_visits, 1);
    assert_eq!(l.bots[slot].adena, cash - FEE);
    assert_eq!(storage::available(&l.bots[slot], PART), units);
    assert_eq!(l.bots[slot].spare(PART), 0);
    assert!(l.town_visits.goal(id).is_none());
    assert_eq!(
        s.sim.parties.group_for_char(id).unwrap().1.roster.leader(),
        p
    );
    flush(&rt, &mut s, now + 13000);
    assert_eq!(durable(&rt, id), cash - FEE);
    assert_eq!(total(&rt, id, PART), 0);
    assert_eq!(
        rt.store.lock().unwrap().bot_storage().unwrap()[&id].stacks[&PART],
        units
    );
}
#[test]
fn order_change_or_reserved_goods_cancel_a_sale_in_range() {
    let (_d, rt) = setup_clan_runtime("companion-arrows");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let (id, p, slot) = fixture(&rt, &mut s, GIRAN);
    let arrow = 1344;
    let units = burden(&rt, &mut s, slot, arrow);
    let material = add(&rt, &mut s, id, PART, 3, true);
    let now = s.epoch_now_ms();
    let cash = s.sim.living.bots[slot].adena;
    let mut out = Vec::new();
    tick(w, &mut s, now, &mut out);
    let goal = s.sim.living.town_visits.followers[&id].goal.unwrap();
    assert!(matches!(goal.purpose, Task::Sell));
    place(&mut s, id, goal.at);
    companions::direct(&mut s, id, p, Motion::Hold);
    tick(w, &mut s, now + 1000, &mut out);
    assert_eq!(s.sim.living.bots[slot].adena, cash);
    assert!(s.sim.living.town_visits.goal(id).is_none());
    companions::direct(&mut s, id, p, Motion::Follow);
    tick(w, &mut s, now + 6000, &mut out);
    assert!(s.sim.living.town_visits.goal(id).is_some());
    s.sim.living.bots[slot].extra_stats.insert(
        "inventory".into(),
        serde_json::json!({"1344":{"reserved":true}}),
    );
    tick(w, &mut s, now + 7000, &mut out);
    assert_eq!(s.sim.living.bots[slot].adena, cash);
    assert_eq!(s.sim.living.bots[slot].spare(arrow), units);
    s.sim.living.bots[slot].extra_stats.remove("inventory");
    tick(w, &mut s, now + 13000, &mut out);
    tick(w, &mut s, now + 14000, &mut out);
    let l = &s.sim.living;
    let b = &l.bots[slot];
    let expected = cash + crate::game_server::shop::sell_unit_price(w, arrow) * units;
    assert_eq!(l.work.companion_visits, 1);
    assert_eq!(b.adena, expected);
    assert_eq!(b.spare(arrow), 0);
    assert_eq!(b.spare(PART), 3);
    assert_eq!(l.work.npc_sales, 1);
    assert!(
        b.profile
            .as_ref()
            .unwrap()
            .kit
            .items
            .iter()
            .any(|i| i.id == material)
    );
    flush(&rt, &mut s, now + 15000);
    assert_eq!(total(&rt, id, arrow), 0);
    assert_eq!(total(&rt, id, PART), 3);
    assert_eq!(durable(&rt, id), expected);
}

#[test]
fn a_hired_archer_keeps_compatible_arrows_and_a_full_warehouse_does_not_cause_a_loop() {
    let (_d, rt) = setup_clan_runtime("companion-protected");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let (id, _, slot) = fixture(&rt, &mut s, GIRAN);
    let arrow = 1344;
    let units = burden(&rt, &mut s, slot, arrow);
    add(&rt, &mut s, id, PART, 3, true);
    let b = &mut s.sim.living.bots[slot];
    b.profile.as_mut().unwrap().ammo.arrow = arrow;
    b.warehouse.get_or_insert_with(Default::default).occupied = 999;
    let now = s.epoch_now_ms();
    let mut out = Vec::new();
    tick(w, &mut s, now, &mut out);
    let l = &s.sim.living;
    let v = &l.town_visits.followers[&id];
    assert!(v.goal.is_none());
    assert_eq!(v.checking, now + 300000);
    assert_eq!(l.work.capacity_warnings, 0);
    assert_eq!(l.bots[slot].spare(arrow), units);
    assert_eq!(l.bots[slot].spare(PART), 3);
}

#[test]
fn the_warehouse_precedes_shopping_and_rechecks_the_current_grade() {
    let (_d, rt) = setup_clan_runtime("companion-shots");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let (id, _, slot) = fixture(&rt, &mut s, GIRAN);
    let now = s.epoch_now_ms();
    let item = Need::current(&s.sim.living.bots[slot]).unwrap()[1].id;
    assert!(l2_bot_economy_core::merchant_stock::is_graded_shot(item));
    add(&rt, &mut s, id, item, 180, true);
    let l = &mut s.sim.living;
    let b = &mut l.bots[slot];
    let pile = b.spare(item);
    assert!(!storage::move_stack(w, b, item, pile, &mut l.work));
    b.phase = "cold".into();
    assert!(storage::move_stack(w, b, item, pile, &mut l.work));
    b.phase = "hot".into();
    let cash = b.adena;
    flush(&rt, &mut s, now);
    assert_eq!(total(&rt, id, item), 0);
    let mut out = vec![];
    tick(w, &mut s, now + 1000, &mut out);
    let goal = s.sim.living.town_visits.followers[&id].goal.unwrap();
    assert!(matches!(goal.purpose,Task::Withdraw(chosen) if chosen==item));
    place(&mut s, id, goal.at);
    let prior = s.sim.living.bots[slot].profile.as_ref().unwrap().ammo.rank;
    s.sim.living.bots[slot].profile.as_mut().unwrap().ammo.rank = "A";
    tick(w, &mut s, now + 2000, &mut out);
    assert_eq!(s.sim.living.work.retrieved_shots, 0);
    assert_eq!(s.sim.living.work.companion_visits, 0);
    s.sim.living.bots[slot].profile.as_mut().unwrap().ammo.rank = prior;
    tick(w, &mut s, now + 63000, &mut out);
    tick(w, &mut s, now + 64000, &mut out);
    let l = &s.sim.living;
    let taken = l.work.retrieved_shots as i64;
    assert!(taken > 0 && taken <= pile);
    assert_eq!(l.work.companion_visits, 1);
    assert_eq!(l.bots[slot].spare(item), taken);
    assert_eq!(l.bots[slot].adena, cash);
    assert_eq!(storage::available(&l.bots[slot], item), pile - taken);
    assert_eq!(l.work.npc_purchases, 0);
    flush(&rt, &mut s, now + 66000);
    assert_eq!(total(&rt, id, item), taken);
    assert_eq!(durable(&rt, id), cash);
}

#[test]
fn worn_gear_keeps_its_object_and_slot_when_the_party_reaches_the_giran_smith() {
    use crate::persistence::EquipStateChange;
    let (_dir, rt) = setup_clan_runtime("companion-unseal");
    let mut s = rt.state.lock().unwrap();
    let (id, p, slot) = fixture(&rt, &mut s, GIRAN);
    let w = &rt.world_data;
    let now = s.epoch_now_ms();
    let object = add(&rt, &mut s, id, 612, 1, false);
    let mut db = rt.store.lock().unwrap();
    let mut changes = db
        .load_items(id)
        .unwrap()
        .into_iter()
        .filter(|r| r.equipped && r.slot == 9)
        .map(|r| EquipStateChange {
            item_id: r.id,
            equipped: false,
            slot: 0,
        })
        .collect::<Vec<_>>();
    changes.push(EquipStateChange {
        item_id: object,
        equipped: true,
        slot: 9,
    });
    db.apply_equip_changes(id, &changes).unwrap();
    db.set_item_enchant(id, object, 4).unwrap();
    db.invalidate_combat_kit(id);
    s.sim.living.reload_committed_kits(w, &mut db);
    drop(db);
    let b = &s.sim.living.bots[slot];
    let purse = b.adena;
    let mut out = Vec::new();
    tick(w, &mut s, now, &mut out);
    let station = s.sim.living.suppliers.mammon.unwrap();
    let goal = s.sim.living.town_visits.followers[&id].goal.unwrap();
    assert!(matches!(goal.purpose, Task::Unseal));
    assert_eq!(goal.at, station);
    assert!(!unsealing::exchange(w, &mut s.sim.living, slot));
    place(&mut s, id, station);
    place(&mut s, p, FIELD);
    tick(w, &mut s, now + 1000, &mut out);
    assert_eq!(s.sim.living.work.unsealed_items, 0);
    place(&mut s, p, GIRAN);
    tick(w, &mut s, now + 6000, &mut out);
    tick(w, &mut s, now + 7000, &mut out);
    let l = &s.sim.living;
    assert_eq!(l.work.unsealed_items, 1);
    assert_eq!(l.work.companion_visits, 1);
    let converted = l.bots[slot]
        .profile
        .as_ref()
        .unwrap()
        .kit
        .items
        .iter()
        .find(|r| r.id == object)
        .unwrap()
        .clone();
    assert!(converted.equipped && converted.slot == 9 && converted.enchant == 4);
    assert!(matches!(converted.self_id, 5710..=5712));
    assert_eq!(total(&rt, id, 612), 1);
    flush(&rt, &mut s, now + 8000);
    assert_eq!(durable(&rt, id), purse);
    assert!(s.sim.living.bots[slot].bag.is_empty());
    assert_eq!(total(&rt, id, 612), 0);
    let items = rt.store.lock().unwrap().load_items(id).unwrap();
    assert!(items.contains(&converted));
}

pub(super) fn shopping(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64, usize, i64) {
    let (id, leader, slot) = fixture(rt, s, GIRAN);
    let mut db = rt.store.lock().unwrap();
    let mut changes = Vec::new();
    for row in db.load_items(id).unwrap() {
        if row.equipped && !matches!(row.slot, 7 | 14) {
            changes.push(crate::persistence::EquipStateChange {
                item_id: row.id,
                equipped: false,
                slot: 0,
            });
        }
    }
    if !changes.is_empty() {
        db.apply_equip_changes(id, &changes).unwrap();
    }
    db.invalidate_combat_kit(id);
    s.sim.living.reload_committed_kits(&rt.world_data, &mut db);
    let b = &mut s.sim.living.bots[slot];
    b.adena = 5_000_000;
    b.extra_stats
        .insert("money".into(), json!([50_000, 0, 0, 0]));
    (id, leader, slot, b.adena)
}

#[test]
fn a_shop_visit_converts_just_its_own_committed_receipt_into_a_wear_order() {
    let (_dir, rt) = setup_clan_runtime("companion-gear-shop");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let (id, _leader, slot, purse) = shopping(&rt, &mut s);
    let mut out = vec![];
    let now = s.epoch_now_ms();
    tick(w, &mut s, now, &mut out);
    let goal = s.sim.living.town_visits.followers[&id].goal.unwrap();
    let Task::Outfit(item, price) = goal.purpose else {
        panic!("missing gear plan")
    };
    assert_eq!(s.sim.living.bots[slot].adena, purse);
    place(&mut s, id, goal.at);
    tick(w, &mut s, now + 1000, &mut out);
    assert_eq!(s.sim.living.bots[slot].adena, purse - price);
    assert_eq!(total(&rt, id, item), 0);
    tick(w, &mut s, now + 2000, &mut out);
    assert_eq!(s.sim.living.work.npc_purchases, 1);
    flush(&rt, &mut s, now + 3000);
    assert_eq!(durable(&rt, id), purse - price);
    let items = rt.store.lock().unwrap().load_items(id).unwrap();
    let copy = items
        .iter()
        .find(|i| i.self_id == item && !i.equipped)
        .unwrap()
        .id;
    let (tx, rx) = std::sync::mpsc::channel();
    s.sim.living.persist_tx = Some(tx);
    tick(w, &mut s, now + 4000, &mut out);
    let l = &mut s.sim.living;
    assert!(l.changing_kit(id));
    let PersistCmd::Save(batch) = rx.try_recv().unwrap() else {
        panic!("missing wear")
    };
    batch.execute(&rt.store);
    l.finish_checkpoint(true);
    assert_eq!(l.work.gear_upgrades, 1);
    l.reload_committed_kits(w, &mut rt.store.lock().unwrap());
    let after = &l.bots[slot].profile.as_ref().unwrap().kit.items;
    assert!(after.iter().any(|i| i.id == copy && i.equipped));
    assert!(
        after.iter().any(|i| i.enchant == 3 && !i.equipped),
        "pre-existing gift left alone"
    );
    assert_eq!(l.work.companion_visits, 1);
    assert_eq!(l.work.checkpoint_failures, 0);
}

#[test]
fn an_escort_cannot_spend_a_missing_or_changed_wallet_or_cross_a_town_to_settle() {
    let (_dir, rt) = setup_clan_runtime("companion-gear-cancel");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let (id, leader, slot, purse) = shopping(&rt, &mut s);
    let mut out = vec![];
    let now = s.epoch_now_ms();
    let l = &mut s.sim.living;
    let basket = Basket::default();
    let wallet = l.bots[slot].extra_stats.remove("money").unwrap();
    assert!(basket.select(w, l, &l.bots[slot], "Giran").is_none());
    for v in [json!([1]), json!([1, 0, 1, null]), json!([1, 0, purse, 0])] {
        l.bots[slot].extra_stats.insert("money".into(), v);
        assert!(basket.select(w, l, &l.bots[slot], "Giran").is_none());
    }
    l.bots[slot].extra_stats.insert("money".into(), wallet);
    tick(w, &mut s, now, &mut out);
    let goal = s.sim.living.town_visits.followers[&id].goal.unwrap();
    let Task::Outfit(item, _) = goal.purpose else {
        panic!("missing plan")
    };
    place(&mut s, id, goal.at);
    place(&mut s, leader, FIELD);
    tick(w, &mut s, now + 1000, &mut out);
    assert_eq!(s.sim.living.bots[slot].adena, purse);
    place(&mut s, leader, GIRAN);
    tick(w, &mut s, now + 6000, &mut out);
    assert!(s.sim.living.town_visits.followers[&id].goal.is_some());
    s.sim.living.bots[slot]
        .extra_stats
        .insert("money".into(), json!([1, 0, purse, 0]));
    tick(w, &mut s, now + 7000, &mut out);
    assert_eq!(s.sim.living.work.npc_purchases, 0);
    assert_eq!(s.sim.living.bots[slot].adena, purse);
    assert_eq!(total(&rt, id, item), 0);
}
