use super::*;
use crate::{
    game_server::{
        bots::{living_world::make_bot_with_class, loot::Bag},
        teleport::tests::setup_runtime,
    },
    persistence::AddItemSpec,
};

fn give_arrow(b: &mut BotState) {
    let id = b.profile.as_ref().unwrap().ammo.arrow;
    assert_ne!(id, 0);
    b.bag.push(AddItemSpec {
        self_id: id,
        amount: 1,
        slot: 0,
        name: "Arrow".into(),
        stackable: true,
        enchant: 0,
    });
}

fn bone(b: &mut BotState, amount: i64) {
    if amount > 0 {
        b.bag.push(AddItemSpec {
            self_id: 2508,
            amount,
            stackable: true,
            slot: 0,
            name: "Cursed Bone".into(),
            enchant: 0,
        });
    }
}

#[test]
fn conditional_damage_matches_js_on_every_trainable_rank() {
    let (_dir, rt) = setup_runtime();
    let world = &rt.world_data;
    let mut b = make_bot_with_class(
        world,
        &[],
        &rt.store,
        45,
        "human",
        45,
        Some(64),
        1000,
        78,
        Some(13),
        None,
        None,
    )
    .unwrap();
    assert_eq!(b.spare(2508), 0);
    #[derive(serde::Deserialize)]
    struct Golden {
        hp: Vec<f64>,
        stocks: Vec<i64>,
        rows: Vec<(u32, i32, bool, u32, u16, Vec<bool>, Vec<f64>)>,
    }
    let input: Golden = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-attacks.json"
    )))
    .unwrap();
    assert_eq!(input.rows.len(), 104);
    let mut archer = make_bot_with_class(
        world,
        &[],
        &rt.store,
        46,
        "dark_elf",
        60,
        Some(72),
        1000,
        78,
        Some(37),
        None,
        None,
    )
    .unwrap();
    let arrow = archer.profile.as_ref().unwrap().ammo.arrow;
    archer
        .profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .retain(|i| i.self_id != arrow);
    for (id, rank, undead, cost, n, afford, power) in input.rows {
        let def = world.skill_def(id).unwrap();
        let lv = def.resolve_level_def(rank).unwrap();
        assert_eq!(lv.level, rank);
        let sem = resolve_rule(
            id as i32,
            rank,
            &def.name,
            lv.power,
            def.buff.into(),
            def.spell,
            def.distance.into(),
        );
        let c = Conditions::learned(&sem, lv).unwrap();
        assert_eq!(
            (c.undead, c.item, c.count),
            (undead, cost, n),
            "{id}/{rank}"
        );
        let a = offense_for_rule(id, def, lv, &sem, None).unwrap().skill;
        assert_eq!(power.len(), input.hp.len());
        for (&hp, expected) in input.hp.iter().zip(power) {
            let actual = c.power(a.power, hp, 1000.);
            assert!(
                (actual - expected).abs() < 1e-7,
                "{id}/{rank} at {hp} HP: {actual} vs {expected}"
            );
        }
        assert_eq!(afford.len(), input.stocks.len());
        for (&stock, can) in input.stocks.iter().zip(afford) {
            // The JS fixture varies the explicit reagent while assuming a
            // usable weapon. Rust also requires the matching bow ammunition.
            let b = if c.arrow { &mut archer } else { &mut b };
            b.bag = Bag::default();
            if c.arrow {
                assert_eq!(id, 314);
                assert!(!c.stocked(b, None));
                give_arrow(b);
            }
            bone(b, stock);
            assert_eq!(c.stocked(b, None), can);
            let mut window = Bag::default();
            assert_eq!(c.pay(b, &mut window, true), can);
            assert_eq!(
                stock + window.amount(2508),
                stock - if can { i64::from(n) } else { 0 }
            );
            if c.arrow {
                assert_eq!(window.amount(arrow), -1);
                assert!(!c.stocked(b, Some(&window)));
            }
            if cost != 0 && stock == 1 {
                assert!(!c.stocked(b, Some(&window)));
                assert!(!c.pay(b, &mut window, true));
                assert_eq!(window.amount(2508), -1);
            }
            if undead {
                assert!(!c.release(b, false));
            }
        }
    }
}

#[test]
fn cleric_chooses_holy_only_for_the_undead_and_no_gear_bypasses_the_bow_gate() {
    let (_dir, rt) = setup_runtime();
    for (job, region, spell) in [
        (16, "human", 1028),
        (5, "human", 49),
        (15, "human", 1031),
        (37, "dark_elf", 314),
    ] {
        let mut b = make_bot_with_class(
            &rt.world_data,
            &[],
            &rt.store,
            100 + job as u64,
            region,
            60,
            Some(if job == 15 { 39 } else { 72 }),
            1000,
            78,
            Some(job),
            None,
            None,
        )
        .unwrap();
        if job == 37 {
            give_arrow(&mut b);
        }
        let p = b.profile.as_ref().unwrap();
        let choices = &p.tactics;
        let learned = choices
            .attacks
            .iter()
            .find(|a| a.skill.skill_id == spell)
            .unwrap_or_else(|| {
                panic!(
                    "class {job}, missing {spell} in {:?}",
                    choices
                        .attacks
                        .iter()
                        .map(|a| a.skill.skill_id)
                        .collect::<Vec<_>>()
                )
            });
        let can = |undead, hp| {
            choices
                .choose_attack(
                    &b,
                    hp,
                    b.max_mp,
                    0.,
                    false,
                    |id| id == spell,
                    Aim {
                        undead,
                        ..Default::default()
                    },
                )
                .is_some()
        };
        if job == 37 {
            assert!(p.weapon.is_bow());
            assert!(choices.attacks.iter().all(|a| a.skill.range >= 400.));
            assert!(!can(false, b.max_hp));
            assert!(can(false, b.max_hp / 2.));
        } else {
            assert!(learned.conditions.undead);
            assert!(!can(false, b.max_hp));
            assert!(can(true, b.max_hp));
        }
    }
}

#[test]
fn one_bone_cannot_fund_two_attacks_in_the_same_window() {
    let (_dir, rt) = setup_runtime();
    let mut b = make_bot_with_class(
        &rt.world_data,
        &[],
        &rt.store,
        19,
        "human",
        19,
        Some(64),
        1000,
        78,
        Some(13),
        None,
        None,
    )
    .unwrap();
    let pick = |b: &BotState, expenses: &Bag, hp: f64| {
        b.profile
            .as_ref()
            .unwrap()
            .tactics
            .choose_attack(
                b,
                hp,
                b.max_mp,
                b.profile.as_ref().unwrap().stats.p_atk,
                false,
                |id| matches!(id, 1148 | 1159),
                Aim {
                    // A high-HP PvE opponent at full mana compares damage
                    // rates. Unpriced combat also weighs the extra MP of Death Link.
                    opponent: Some((1e6, 220., 180.)),
                    expenses: Some(expenses),
                    ..Default::default()
                },
            )
            .copied()
    };
    let mut d = Bag::default();
    assert_eq!(pick(&b, &d, b.max_hp).unwrap().skill.skill_id, 1159);
    bone(&mut b, 1);
    let chosen = pick(&b, &d, b.max_hp).unwrap();
    assert_eq!(chosen.skill.skill_id, 1148);
    assert_eq!(pick(&b, &d, 1.).unwrap().skill.skill_id, 1159);
    assert!(chosen.conditions.pay(&b, &mut d, false));
    assert_eq!(pick(&b, &d, b.max_hp).unwrap().skill.skill_id, 1159);
    b.spend_bag(d);
    assert_eq!(b.spare(2508), 0);
    assert!(!chosen.conditions.release(&mut b, false));
    assert_eq!(b.spare(2508), 0);
}
