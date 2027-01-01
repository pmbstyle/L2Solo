use super::*;
use crate::game_server::{
    bots::living_world::make_bot_with_class, damage_modifiers::TargetHitTerms,
    teleport::tests::setup_runtime,
};
use l2_hot_combat_core::{DamageModifierStats, DamageTrait, WeaponKind};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stats {
    p_atk: f64,
    m_atk: f64,
    p_def: f64,
    m_def: f64,
    atk_spd: i32,
    cast_spd: i32,
    max_mp: f64,
    seated: f64,
    swing_ms: i64,
}
#[derive(Deserialize)]
struct Cases {
    stats: Stats,
    kits: Vec<(u32, String, bool, bool, bool)>,
    actions: Vec<(u32, f64, f64, f64, f64)>,
    picks: Vec<(usize, u8, f64, f64, f64, f64, bool, u32)>,
}

#[test]
fn visible_party_preference_only_breaks_close_calls_between_ready_skills() {
    let (_dir, rt) = setup_runtime();
    let mut b = make_bot_with_class(
        &rt.world_data, &[], &rt.store, 66, "human", 66, Some(64), 1000,
        78, Some(13), None, None,
    ).unwrap();
    b.role = "mage".into();
    b.mp = b.max_mp;
    let mut proto = b.profile.as_ref().unwrap().tactics.attacks[0];
    proto.conditions = Default::default();
    proto.hp = 0.;
    proto.skill.magic = true;
    proto.skill.power = 100.;
    proto.skill.mp_cost = 5.;
    proto.skill.range = 600.;
    proto.skill.base_hit_time = 1000.;
    let mut t = Tactics::default();
    t.caster = true;
    t.attacks = (1..=3).map(|id| {
        let mut a = proto;
        a.skill.skill_id = id;
        if id == 3 { a.skill.power = 5.; }
        a
    }).collect();
    let pick = |seed, ready: fn(u32) -> bool| {
        t.choose_attack(&b, b.hp, b.mp, 100., false, ready, Aim {
            distance: 300.,
            party: Some(true),
            party_attack_seed: Some(seed),
            opponent: Some((1_000_000., 100., 100.)),
            ..Default::default()
        }).unwrap().skill.skill_id
    };
    let mut seen = [false; 2];
    for seed in 0..32 {
        let id = pick(seed, |_| true);
        assert!(matches!(id, 1 | 2));
        seen[id as usize - 1] = true;
        assert_eq!(pick(seed, |_| true), id);
        assert_eq!(pick(seed, |i| i != 1), 2);
    }
    assert_eq!(seen, [true; 2]);
}

#[test]
fn matches_hot_and_cold_js_utility_across_resources_range_resistance_and_party_modes() {
    let (_dir, rt) = setup_runtime();
    let mut b = make_bot_with_class(
        &rt.world_data,
        &[],
        &rt.store,
        66,
        "human",
        66,
        Some(64),
        1000,
        78,
        Some(13),
        None,
        None,
    )
    .unwrap();
    let Cases {
        stats,
        kits,
        actions,
        picks,
    } = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-combat.json"
    )))
    .unwrap();
    let p = b.profile.as_mut().unwrap();
    b.max_mp = stats.max_mp;
    b.max_hp = 1000.;
    b.hp = 1000.;
    p.stats.m_atk = stats.m_atk;
    p.mp_regen = 1000. * stats.seated / l2_stat_core::regen_state_multiplier(true, false);
    p.atk_spd = stats.atk_spd;
    p.cast_spd = stats.cast_spd;
    p.swing_ms = stats.swing_ms;
    p.weapon = WeaponKind::Unarmed;
    p.modifiers = Default::default();
    let mut proto = p.tactics.attacks[0];
    proto.conditions = Default::default();
    proto.hp = 0.;
    proto.drain = (0., 0.);
    let mut t = Tactics::default();
    let mut mismatches = Vec::new();
    assert_eq!(picks.len(), 1008);
    for (i, mode, mp, hp, distance, eff, raid, want) in picks {
        let (job, role, caster, solo, party_rest) = &kits[i];
        if *role != b.role || t.attacks.is_empty() {
            b.role = role.clone();
            b.class_id = *job;
            t.caster = *caster;
            t.rest_mana = *solo;
            t.party_mana = *party_rest;
            t.supported = class::is_supported_class(Some(*job as f64));
            t.attacks = actions
                .iter()
                .map(|&(id, power, mp, range, ms)| {
                    let mut a = proto;
                    let s = &mut a.skill;
                    s.skill_id = id;
                    s.power = power;
                    s.mp_cost = mp;
                    s.range = range;
                    s.base_hit_time = ms;
                    s.magic = *caster;
                    s.trait_kind = if id != 403 {
                        DamageTrait::None
                    } else if s.magic {
                        DamageTrait::Fire
                    } else {
                        DamageTrait::Dagger
                    };
                    a
                })
                .collect();
        }
        let terms = TargetHitTerms {
            playable: mode >= 2,
            undead: false,
            race_bonus_stat: None,
            modifiers: DamageModifierStats {
                fire_vuln_mul: eff,
                dagger_wpn_vuln_mul: eff,
                ..Default::default()
            },
        };
        let actual = t
            .choose_attack(
                &b,
                b.hp,
                mp,
                stats.p_atk,
                false,
                |_| true,
                Aim {
                    distance,
                    pvp: mode >= 2,
                    party: Some(mode % 2 == 1),
                    raid,
                    terms: Some(&terms),
                    opponent: Some((hp, stats.p_def, stats.m_def)),
                    ..Default::default()
                },
            )
            .map_or(0, |s| s.skill.skill_id);
        if actual != want {
            mismatches.push((i, mode, mp, hp, distance, eff, raid, want, actual));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} differences, first cases {:?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(10)]
    );
}

#[test]
fn ready_attack_vs_a_paid_focus_plan_matches_js() {
    use crate::game_server::bots::tactics::charges::Flow;
    #[derive(Deserialize)]
    struct ChargeCases {
        stats: Stats,
        plans: Vec<(u8, f64, bool, bool, u8, f64, f64, u32)>,
    }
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
        Some(2),
        None,
        None,
    )
    .unwrap();
    let ChargeCases { stats, plans } = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-combat.json"
    )))
    .unwrap();
    let p = b.profile.as_mut().unwrap();
    p.atk_spd = stats.atk_spd;
    p.cast_spd = stats.cast_spd;
    p.swing_ms = stats.swing_ms;
    b.max_mp = stats.max_mp;
    b.role = "fighter".into();
    let mut t = Tactics {
        supported: true,
        ..Default::default()
    };
    let mut sample = p.tactics.attacks[0];
    sample.hp = 0.;
    sample.drain = (0., 0.);
    sample.conditions = Default::default();
    let skill = |id, power, mp, ms, flow| {
        let mut a = sample;
        a.conditions.flow = flow;
        a.skill.power = power;
        a.skill.mp_cost = mp;
        a.skill.skill_id = id;
        a.skill.base_hit_time = ms;
        a.skill.range = 40.;
        a.skill.magic = false;
        a
    };
    t.focus = Some(Box::new(skill(
        8,
        7.,
        10.,
        900.,
        Flow {
            gain: 1,
            cap: 7,
            focus: true,
            ..Default::default()
        },
    )));
    let mut failed = vec![];
    assert_eq!(plans.len(), 945);
    for (need, power, pvp, raid, charges, mp, alt, expected) in plans {
        t.attacks.clear();
        t.attacks.push(skill(
            5,
            power,
            60.,
            1600.,
            Flow {
                need,
                ..Default::default()
            },
        ));
        if alt > 0. {
            t.attacks.push(skill(3, alt, 25., 1300., Flow::default()));
        }
        let actual = t
            .choose_attack(
                &b,
                b.hp,
                mp,
                stats.p_atk,
                false,
                |_| true,
                Aim {
                    distance: 20.,
                    pvp,
                    raid,
                    charges,
                    party: Some(raid),
                    opponent: Some((5000., stats.p_def, stats.m_def)),
                    ..Default::default()
                },
            )
            .map_or(0, |a| a.skill.skill_id);
        if actual != expected {
            failed.push((need, power, pvp, raid, charges, mp, alt, expected, actual));
        }
    }
    assert!(
        failed.is_empty(),
        "{} mismatches, first cases {:?}",
        failed.len(),
        &failed[..failed.len().min(10)]
    );
}

#[test]
fn backstab_deadly_blow_and_an_ordinary_attack_match_js() {
    use crate::game_server::blow_skills::Blow;
    #[derive(Deserialize)]
    struct DaggerCases {
        stats: Stats,
        blows: Vec<(u8, f64, Option<bool>, f64, f64, u32)>,
    }
    let (_dir, rt) = setup_runtime();
    let mut b = make_bot_with_class(
        &rt.world_data,
        &[],
        &rt.store,
        46,
        "human",
        46,
        Some(64),
        1000,
        78,
        Some(8),
        None,
        None,
    )
    .unwrap();
    let DaggerCases { stats, blows } = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-combat.json"
    )))
    .unwrap();
    let p = b.profile.as_mut().unwrap();
    p.atk_spd = stats.atk_spd;
    p.cast_spd = stats.cast_spd;
    p.swing_ms = stats.swing_ms;
    b.role = "dagger".into();
    b.max_mp = stats.max_mp;
    let mut t = Tactics {
        supported: true,
        ..Default::default()
    };
    let sample = p.tactics.attacks[0];
    let make = |id, power, mp, ms, cond| {
        let mut a = sample;
        a.hp = 0.;
        a.drain = (0., 0.);
        a.conditions = Default::default();
        a.conditions.blow = (cond != 0).then_some(Blow {
            condition: cond,
            chance: 50.,
        });
        a.skill.power = power;
        a.skill.mp_cost = mp;
        a.skill.skill_id = id;
        a.skill.base_hit_time = ms;
        a.skill.range = 40.;
        a.skill.magic = false;
        a
    };
    assert_eq!(blows.len(), 1008);
    let mut failed = vec![];
    for (mode, mp, behind, hp, power, want) in blows {
        t.attacks.clear();
        t.attacks.extend([
            make(30, 1550., 50., 1150., 8),
            make(263, 1100., 37., 1200., 16),
        ]);
        if power > 0. {
            t.attacks.push(make(3, power, 25., 1200., 0));
        }
        let got = t
            .choose_attack(
                &b,
                b.hp,
                mp,
                stats.p_atk,
                false,
                |_| true,
                Aim {
                    distance: 20.,
                    pvp: mode >= 2,
                    behind: behind == Some(true),
                    party: Some(mode % 2 == 1),
                    opponent: Some((hp, stats.p_def, stats.m_def)),
                    ..Default::default()
                },
            )
            .map_or(0, |a| a.skill.skill_id);
        if got != want {
            failed.push((mode, mp, behind, hp, power, want, got));
        }
    }
    assert!(
        failed.is_empty(),
        "{} differences, first {:?}",
        failed.len(),
        &failed[..failed.len().min(12)]
    );
}
