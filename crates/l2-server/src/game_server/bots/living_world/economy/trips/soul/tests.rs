use super::super::tests::{data, new_hunter};
use super::*;
use crate::game_server::tests::TempDirGuard;
use crate::persistence::bot_storage::soul::Evidence;
use crate::persistence::bot_storage::{Debit, soul::Action};
use l2_items_core::soul_crystals::Outcome;

fn setup() -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld, i64) {
    let (guard, db, mut l, _) = new_hunter();
    let w = data();
    let b = &mut l.bots[0];
    b.phase = "cold".into();
    b.party_id = None;
    b.kills = 25;
    b.adena = 10000000;
    b.next_review_ms = i64::MAX;
    let mut kit = b.profile.as_ref().unwrap().kit.clone();
    let weapon = kit
        .items
        .iter_mut()
        .find(|r| r.equipped && matches!(r.slot, 7 | 14))
        .unwrap();
    let object = weapon.id;
    let meta = &w.item_wire[&72];
    let id = b.id;
    db.lock().unwrap().conn_execute_for_test(&format!(
        "UPDATE items SET selfId=72, name='Stormbringer',slot=7,enchant=3 WHERE id={object} AND characterId={id}"));
    weapon.self_id = 72;
    weapon.slot = 7;
    weapon.enchant = 3;
    weapon.name.clone_from(&meta.name);
    profile::refresh(b, w, kit, &[], false);
    assert!(object > 0);
    (guard, db, l, object)
}

fn save(l: &mut LivingWorld, db: &Mutex<WorldStore>, now: i64) -> std::io::Result<()> {
    let rows = l.snapshot_rows(&l.bots, now);
    l.commit_snapshot(&mut db.lock().unwrap(), &rows, &[])?;
    l.atomic_rows.clear();
    Ok(())
}
fn begin(l: &mut LivingWorld, db: &Mutex<WorldStore>, now: i64) -> i64 {
    let w = data();
    let g = Goal::named(
        w,
        &l.bots[0],
        l.bots[0]
            .profile
            .as_ref()
            .unwrap()
            .kit
            .items
            .iter()
            .find(|r| r.self_id == 72)
            .unwrap()
            .id,
        4682,
    )
    .unwrap();
    quest::begin(w, &mut l.bots[0], g).unwrap();
    assert!(quest::single(w, &l.bots[0]).is_none());
    assert!(quest::begin(w, &mut l.bots[0], g).is_none());
    save(l, db, now).unwrap();
    assert!(
        db.lock()
            .unwrap()
            .bot_soul_quests()
            .unwrap()
            .contains(&l.bots[0].id)
    );
    let d = quest::single(w, &l.bots[0]).unwrap().unwrap();
    assert_eq!(d.id, 4640);
    d.object
}

fn change(d: Debit, roll: f64) -> Action {
    let w = data();
    let source = w.souls.sources.values().find(|r| r.cap == 10).unwrap();
    let to = match source.outcome(w.souls.crystals[&d.id], roll) {
        Outcome::Advanced(id) | Outcome::Broken(id) => id,
        _ => panic!(),
    };
    Action::Change {
        item: d,
        to,
        npc: source.npc,
        evidence: Evidence::Drain {
            hp: 50.,
            max_hp: 100.,
        },
        roll,
        name: w.item_wire[&to].name.clone(),
    }
}

#[test]
fn quest_350_requires_arrival_and_a_useful_equipped_c_or_b_weapon() {
    let (_guard, db, mut l, object) = setup();
    let w = data();
    let b = &mut l.bots[0];
    b.extra_stats.insert(
        "equipmentPlan".into(),
        json!({"status":"deferred","target":{"slot":7}}),
    );
    assert!(!visit(w, &mut l.suppliers, b, &mut l.work, 1500));
    b.extra_stats.remove("equipmentPlan");
    assert!(visit(w, &mut l.suppliers, b, &mut l.work, 2000));
    let trip = b.errand.as_ref().unwrap();
    let now = trip.due + 1000;
    let Some(Seller::Soul { crystal }) = trip.seller else {
        panic!()
    };
    assert!(matches!(crystal.stage, Stage::Begin));
    assert_eq!(crystal.object, object);
    assert_eq!(crystal.product, 4682);
    assert!(MAGISTERS.contains(&crystal.npc));
    assert!(!quest::active(b));
    assert!(
        !db.lock()
            .unwrap()
            .bot_soul_quests()
            .unwrap()
            .contains(&b.id)
    );
    b.errand = Some(serde_json::from_str(&serde_json::to_string(&trip).unwrap()).unwrap());
    l.service_hunters(w, now);
    assert_eq!(l.work.soul_quests, 1);
    save(&mut l, &db, now).unwrap();
    let b = &l.bots[0];
    assert_eq!(b.extra_stats["soulCrystalGoal"], json!([object, "1005:2"]));
    assert!(quest::active(b));
    assert_eq!(b.spare(4640), 1);
    assert_eq!(b.spare(4629), 0);
    assert_eq!(b.spare(4651), 0);
    assert!(route(w, &mut l.suppliers, b, now + 100).is_none());
}

#[test]
fn crystal_writes_keep_identity_and_reject_a_stale_second_step_or_over_half_hp() {
    let (_guard, db, mut l, _) = setup();
    let object = begin(&mut l, &db, 2000);
    let first = Debit { object, id: 4640 };
    let second = Debit { object, id: 4641 };
    let owner = l.bots[0].id;
    let durable = || {
        db.lock()
            .unwrap()
            .load_items(owner)
            .unwrap()
            .iter()
            .find(|r| r.id == object)
            .unwrap()
            .self_id
    };
    let bad = change(first, 0.1);
    l.bots[0].apply_soul(bad.clone());
    l.bots[0].bag.souls.push(bad);
    assert!(save(&mut l, &db, 2100).is_err());
    assert_eq!(durable(), 4640);
    let mut wrong = change(second, 0.17);
    if let Action::Change {
        evidence: Evidence::Drain { ref mut hp, .. },
        ..
    } = wrong
    {
        *hp = 51.;
    }
    l.bots[0].bag.souls[1] = wrong;
    assert!(save(&mut l, &db, 2150).is_err());
    assert_eq!(durable(), 4640);
    l.bots[0].bag.souls.pop();
    l.bots[0].apply_soul(change(second, 0.17));
    save(&mut l, &db, 2200).unwrap();
    assert_eq!(durable(), 4642);
    assert_eq!(l.bots[0].spare(4642), 1);
    l.bots[0].apply_soul(change(Debit { object, id: 4642 }, 0.95));
    save(&mut l, &db, 2300).unwrap();
    assert_eq!(durable(), 4663);
    let fresh = begin(&mut l, &db, 2400);
    assert_ne!(fresh, object);
    assert_eq!(l.bots[0].spare(4663), 0);
    assert!(
        !db.lock()
            .unwrap()
            .load_items(owner)
            .unwrap()
            .iter()
            .any(|r| r.id == object)
    );
}

#[test]
fn smith_rechecks_enchant_and_installs_once_charging_gems_and_territory_tax() {
    use crate::game_server::{bots::bot_visibility, siege};
    let (_guard, db, mut l, weapon) = setup();
    let w = data();
    let object = begin(&mut l, &db, 2000);
    for stage in 0..5 {
        l.bots[0].apply_soul(change(
            Debit {
                object,
                id: 4640 + stage,
            },
            0.1,
        ));
    }
    save(&mut l, &db, 3000).unwrap();
    let owner = l.bots[0].id;
    let before = l.bots[0].profile.as_ref().unwrap().stats.crit_rate;
    assert!(visit(
        w,
        &mut l.suppliers,
        &mut l.bots[0],
        &mut l.work,
        3100
    ));
    let arrival = l.bots[0].errand.as_ref().unwrap().due + 1000;
    assert_eq!(l.bots[0].spare(2131), 0);
    l.service_hunters(w, arrival);
    assert_eq!(l.work.soul_gems, 97);
    assert_eq!(l.bots[0].spare(2131), 97);
    save(&mut l, &db, arrival).unwrap();
    let next = l.bots[0].errand.as_ref().unwrap();
    let (x, y, _) = next.goal;
    let castle = l2_siege_core::rules::territory_castle_id(x, y).unwrap() as u32;
    let now = next.due + 1000;
    let mut state = bot_visibility::tests::empty_state(w);
    state.sim.sieges = siege::build_castles(&state.sim.config, now);
    let treasury = state
        .sim
        .sieges
        .iter_mut()
        .find(|q| q.id == castle)
        .unwrap();
    treasury.owner_clan_id = Some(13);
    treasury.tax_percent = 10;
    treasury.treasury = 0;
    l.service_hunters(w, now);
    assert_eq!(l.suppliers.soul_services.pending, vec![owner]);
    let wallet = l.bots[0].adena;
    let baseline = l.bots[0].clone();
    state.sim.living = l;
    let stale = |enchant| {
        db.lock().unwrap().conn_execute_for_test(&format!(
            "UPDATE items SET enchant={enchant} WHERE id={weapon} AND characterId={owner}"
        ))
    };
    stale(4);
    finish_abilities(w, &db, &mut state, now);
    let l = &mut state.sim.living;
    assert_eq!(l.work.soul_misses, 1);
    assert_eq!(l.bots[0].adena, wallet);
    let items = db.lock().unwrap().load_items(owner).unwrap();
    assert!(items.iter().any(|r| r.id == object && r.self_id == 4645));
    assert!(items.iter().any(|r| r.self_id == 2131 && r.amount == 97));
    assert!(
        db.lock()
            .unwrap()
            .load_castle_finance()
            .unwrap()
            .iter()
            .all(|c| c.treasury == 0)
    );
    // A retry which still has a pending inventory write must wait.
    stale(3);
    l.bots[0] = baseline;
    l.suppliers.soul_services.pending.push(owner);
    l.link_snapshot(owner);
    finish_abilities(w, &db, &mut state, now + 1);
    let l = &mut state.sim.living;
    assert_eq!(l.work.soul_installs, 0);
    assert!(l.bots[0].errand.is_some());
    save(l, &db, now + 1).unwrap();
    l.service_hunters(w, now + 1000);
    finish_abilities(w, &db, &mut state, now + 1000);
    let l = &mut state.sim.living;
    assert_eq!(l.work.soul_installs, 1);
    assert_eq!(l.work.soul_tax, 29100);
    let b = &l.bots[0];
    assert_eq!(b.adena, wallet - 29100);
    assert!(b.profile.as_ref().unwrap().stats.crit_rate > before);
    assert!(quest::active(b) && !b.extra_stats.contains_key("soulCrystalGoal"));
    assert_eq!(b.spare(4645), 0);
    assert_eq!(b.spare(2131), 0);
    let db = db.lock().unwrap();
    let items = db.load_items(owner).unwrap();
    assert!(
        items
            .iter()
            .any(|r| r.id == weapon && r.self_id == 4682 && r.equipped && r.enchant == 3)
    );
    assert!(items.iter().all(|r| r.id != object && r.self_id != 2131));
    let bot = db
        .load_bot_life_states()
        .into_iter()
        .find(|r| r.character_id == owner)
        .unwrap();
    assert_eq!(bot.adena, wallet - 29100);
    assert_eq!(
        db.load_castle_finance()
            .unwrap()
            .iter()
            .map(|v| v.treasury)
            .sum::<i64>(),
        7275
    );
    assert_eq!(
        state.sim.sieges.iter().map(|v| v.treasury).sum::<i64>(),
        7275
    );
}
