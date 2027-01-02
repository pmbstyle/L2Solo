use super::*;
use crate::game_server::enchant::validate_pair;

pub(super) fn add(db: &mut WorldStore, w: &LoadedWorldData, owner: i64, id: u32) -> i64 {
    db.add_item(
        owner,
        AddItemSpec {
            self_id: id,
            name: w.item_wire[&id].name.clone(),
            amount: 1,
            enchant: 0,
            slot: 0,
            stackable: false,
        },
    )
    .unwrap()
    .into_iter()
    .find(|r| r.self_id == id)
    .unwrap()
    .id
}

pub(super) fn weapon(items: &[ItemRecord]) -> &ItemRecord {
    items
        .iter()
        .find(|r| r.equipped && matches!(r.slot, SLOT_WEAPON | SLOT_DUAL))
        .unwrap()
}

#[test]
fn prefers_normal_scroll_to_blessed_and_respects_reserved_stock() {
    let (_dir, w, store, mut l) = setup(32, 1);
    let mut db = store.lock().unwrap();
    let id = l.bots[0].id;
    let sacred = add(&mut db, &w, id, 6575);
    let normal = add(&mut db, &w, id, 955);
    reload(&mut l, &w, &mut db);
    let cfg = EnchantConfig::default();
    let rows = db.load_items(id).unwrap();
    let pick = |l: &LivingWorld| enchant::plan(l, &w, &l.bots[0], &rows, &cfg).map(|p| p.scroll.id);
    assert_eq!(pick(&l), Some(normal));
    l.bots[0]
        .extra_stats
        .insert("inventory".into(), json!({"955":{"protected":true}}));
    assert_eq!(pick(&l), Some(sacred));
    l.bots[0].extra_stats.get_mut("inventory").unwrap()["6575"] = json!({"acceptedCustomer":true});
    assert_eq!(pick(&l), None);
}

#[test]
fn does_not_stake_a_lone_weapon_or_take_the_same_roll_twice() {
    let (_dir, w, store, mut l) = setup(32, 1);
    let mut db = store.lock().unwrap();
    let id = l.bots[0].id;
    let sword = weapon(&db.load_items(id).unwrap()).clone();
    let scroll = add(&mut db, &w, id, 955);
    db.set_item_enchant(id, sword.id, 3).unwrap();
    l.bots[0].adena = 1_000_000_000;
    l.suppliers.progression_cap = 32;
    reload(&mut l, &w, &mut db);
    let normal = EnchantConfig::default();
    let items = db.load_items(id).unwrap();
    assert!(improvement::valuation(&l, &w, &l.bots[0], 32).is_some());
    assert!(enchant::plan(&l, &w, &l.bots[0], &items, &normal).is_none());
    let spare = add(&mut db, &w, id, sword.self_id);
    reload(&mut l, &w, &mut db);
    let rows = db.load_items(id).unwrap();
    let cfg = EnchantConfig {
        weapon_chance: 100.,
        mage_weapon_chance: 100.,
        ..normal
    };
    // Find a supported goal with a stable tendency without depending on the
    // fixture's generated SQLite ids.
    let mut trial = l.bots[0].clone();
    let mut chosen = None;
    for persona in 1..=500 {
        trial.id = persona;
        if let Some(p) = enchant::plan(&l, &w, &trial, &rows, &cfg) {
            chosen = Some(p);
            break;
        }
    }
    let p = chosen.expect("profitable upgrade");
    assert_eq!((p.target.id, p.scroll.id), (sword.id, scroll));
    let stale = enchant::plan(&l, &w, &trial, &rows, &cfg).unwrap();
    enchant::execute(p, &w, &mut db, id, &mut l.work, 200).unwrap();
    assert!(enchant::execute(stale, &w, &mut db, id, &mut l.work, 200).is_err());
    assert_eq!(l.work.over_enchants, 1);
    let after = db.load_items(id).unwrap();
    assert_eq!(weapon(&after).enchant, 4);
    assert!(after.iter().any(|r| r.id == spare && !r.equipped));
    assert!(after.iter().all(|r| r.id != scroll));
}

#[test]
fn missed_attempts_reset_blessed_or_break_once_and_pay_real_crystals() {
    let (_dir, w, store, mut l) = setup(32, 1);
    let mut db = store.lock().unwrap();
    let id = l.bots[0].id;
    let sword = weapon(&db.load_items(id).unwrap()).clone();
    let cfg = EnchantConfig {
        weapon_chance: 0.,
        mage_weapon_chance: 0.,
        blessed_weapon_chance: 0.,
        blessed_mage_weapon_chance: 0.,
        ..Default::default()
    };
    for sid in [6575, 955] {
        db.set_item_enchant(id, sword.id, 3).unwrap();
        let scroll = add(&mut db, &w, id, sid);
        let items = db.load_items(id).unwrap();
        let step = validate_pair(
            &w,
            &cfg,
            items.iter().find(|r| r.id == scroll).unwrap(),
            weapon(&items),
        )
        .unwrap();
        enchant::execute(step, &w, &mut db, id, &mut l.work, 2000).unwrap();
        let rows = db.load_items(id).unwrap();
        assert!(!rows.iter().any(|r| r.id == scroll));
        if sid == 6575 {
            assert_eq!(weapon(&rows).id, sword.id);
            assert_eq!(weapon(&rows).enchant, 0);
            assert_eq!(l.work.enchant_resets, 1);
        } else {
            assert_eq!(l.work.enchant_breaks, 1);
            assert!(!rows.iter().any(|r| r.id == sword.id));
            let n = |v: &[ItemRecord]| {
                v.iter()
                    .filter(|r| r.self_id == 1458)
                    .map(|r| r.amount)
                    .sum::<i64>()
            };
            let expected = l2_items_core::enchant_rules::break_crystal_yield(
                w.static_world.get_item(sword.self_id).unwrap().cristals,
                "D",
                true,
                false,
                3,
            );
            assert_eq!(n(&rows) - n(&items), i64::from(expected));
        }
    }
    assert_eq!(l.work.safe_enchants + l.work.over_enchants, 0);
}

#[test]
fn a_break_equips_the_reviewed_backup_before_the_next_checkpoint_or_restart() {
    let (dir, w, store, mut l) = setup(32, 1);
    let mut db = store.lock().unwrap();
    let id = l.bots[0].id;
    let sword = weapon(&db.load_items(id).unwrap()).clone();
    let scroll = add(&mut db, &w, id, 955);
    db.set_item_enchant(id, sword.id, 3).unwrap();
    let backup = add(&mut db, &w, id, sword.self_id);
    l.bots[0].adena = 1_000_000_000;
    l.suppliers.progression_cap = 32;
    reload(&mut l, &w, &mut db);
    let rows = db.load_items(id).unwrap();
    let cfg = EnchantConfig {
        weapon_chance: 99.99,
        mage_weapon_chance: 99.99,
        ..Default::default()
    };
    let mut trial = l.bots[0].clone();
    let mut picked = None;
    for persona in 1..=500 {
        trial.id = persona;
        if let Some(step) = enchant::plan(&l, &w, &trial, &rows, &cfg) {
            picked = Some(step);
            break;
        }
    }
    let mut step = picked.expect("profitable weapon improvement with a paid spare");
    assert_eq!(step.target.id, sword.id);
    let fallback = step.fallback.as_ref().unwrap();
    assert!(
        fallback
            .changes
            .iter()
            .any(|c| c.equipped && c.item_id == backup)
    );
    let mut stale = enchant::plan(&l, &w, &trial, &rows, &cfg).unwrap();
    stale.chance = 0.;
    db.set_item_enchant(id, backup, 1).unwrap();
    let before = db.load_items(id).unwrap();
    assert!(enchant::execute(stale, &w, &mut db, id, &mut l.work, 200).is_err());
    assert_eq!(
        db.load_items(id).unwrap(),
        before,
        "a stale spare must not consume a scroll or remove the original"
    );
    db.set_item_enchant(id, backup, 0).unwrap();
    step.chance = 0.;
    enchant::execute(step, &w, &mut db, id, &mut l.work, 201).unwrap();
    assert_eq!((l.work.enchant_breaks, l.work.enchant_replacements), (1, 1));
    let after = db.load_items(id).unwrap();
    assert!(after.iter().all(|i| i.id != sword.id && i.id != scroll));
    assert_eq!(weapon(&after).id, backup);
    assert_eq!(
        after
            .iter()
            .filter(|i| i.equipped && matches!(i.slot, SLOT_WEAPON | SLOT_DUAL))
            .count(),
        1
    );
    assert!(after.iter().any(|r| r.self_id == 1458 && r.amount > 0));
    drop(db);
    let second = rusqlite::Connection::open_with_flags(
        dir.path.join("world.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    assert_eq!(
        second
            .query_row(
                "SELECT id FROM items WHERE characterId=?1 AND equipped AND slot IN (7,14)",
                [id],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        backup
    );
}

#[test]
fn only_a_future_dualist_saves_the_plain_d_sword_instead_of_enchanting_it() {
    let (_dir, w, store, mut l) = setup(32, 1);
    let mut db = store.lock().unwrap();
    let id = l.bots[0].id;
    let old = weapon(&db.load_items(id).unwrap()).id;
    db.set_item_equip_state(id, old, false, 0).unwrap();
    let saber = add(&mut db, &w, id, 123);
    db.set_item_equip_state(id, saber, true, SLOT_WEAPON).unwrap();
    add(&mut db, &w, id, 955);
    reload(&mut l, &w, &mut db);
    let rows = db.load_items(id).unwrap();
    let cfg = EnchantConfig::default();
    for next in [2, 3] {
        let mut bot = l.bots[0].clone();
        bot.id = (2_000_000..2_000_100)
            .find(|seed| resolve_profession_class(1, 40, *seed) == next)
            .unwrap();
        let target = enchant::plan(&l, &w, &bot, &rows, &cfg).map(|p| p.target.id);
        assert_eq!(target, (next == 3).then_some(saber));
    }
}
