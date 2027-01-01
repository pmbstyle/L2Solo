//! Pinned samples from scripts/bot-oracle.js. CI can validate the native
//! decisions without a JS installation or access to the old Git history.
use super::living_world::resolve_profession_class;
use l2_bot_ai_core::combat_policy::{party_heal_raid_priority, party_heal_score};
use l2_bot_ops_core::bot_roles::{
    ActorRoleInput, infer_role, is_summoner, needs_party_mana_recovery, should_rest_for_mana,
};
use l2_bot_party_core::gear_potions::{grade_for_level, select_potion_index};
use l2_cold_world_core::rewards::{capture_overhit, mob_experience_rewards, resolve_overhit};
use serde::Deserialize;

#[derive(Deserialize)]
struct Samples {
    rank: Vec<String>,
    classes: Vec<(u32, i32, i64, u32, String, bool, bool, bool)>,
    stock: Vec<(String, f64, f64, u8, String)>,
    healing: Vec<(
        f64,
        f64,
        f64,
        f64,
        bool,
        f64,
        f64,
        f64,
        Option<f64>,
        Option<f64>,
    )>,
    levels: Vec<(f64, f64, f64)>,
    overhit: Vec<(bool, f64, f64)>,
}

fn samples() -> Samples {
    serde_json::from_str(include_str!("../../../tests/fixtures/bot-js.json"))
        .expect("valid bot JS fixture")
}

#[test]
fn grades_roles_professions_and_summoners_match_js() {
    let data = samples();
    for (i, rank) in data.rank.iter().enumerate() {
        assert_eq!(grade_for_level((i + 1) as f64), rank, "level {}", i + 1);
    }
    for (class, level, id, profession, role, summoner, rest, recharge) in data.classes {
        let actor = ActorRoleInput {
            class_id: Some(class.into()),
            level: Some(level.into()),
            bot_character_id: Some(id),
        };
        assert_eq!(
            (
                resolve_profession_class(class, level, id),
                infer_role(&actor),
                is_summoner(&actor),
                should_rest_for_mana(&actor),
                needs_party_mana_recovery(&actor)
            ),
            (profession, role.as_str(), summoner, rest, recharge),
            "class {class}, level {level}, id {id}"
        );
    }
}

#[test]
fn every_bottle_mix_and_boundary_matches_js() {
    for (role, max, percent, flags, expected) in samples().stock {
        assert_eq!(expected.len(), 16);
        for (mask, code) in expected.bytes().enumerate() {
            let held = std::array::from_fn(|slot| ((mask >> slot) & 1) as f64);
            let selected = select_potion_index(
                held,
                max * percent / 100.,
                max,
                &role,
                role == "healer",
                flags & 1 != 0,
                flags & 2 != 0,
                flags & 4 != 0,
            );
            assert_eq!(
                selected.map_or(b'-', |i| b'0' + i as u8),
                code,
                "{role}, {percent}%, flags {flags}, bag {mask:04b}"
            );
        }
    }
}

#[test]
fn heal_scores_and_raid_triage_match_js() {
    for (missing, power, cost, ms, periodic, ticks, count, score, regular, tank) in
        samples().healing
    {
        let actual = party_heal_score(missing, 1000., power, cost, ms, periodic, ticks, count);
        assert!((score - actual).abs() < 1e-10);
        for (is_tank, priority) in [(false, regular), (true, tank)] {
            assert_eq!(
                party_heal_raid_priority((1000. - missing) / 1000., is_tank),
                priority.unwrap_or(f64::INFINITY)
            );
        }
    }
}

#[test]
fn js_reward_baseline_handles_level_gap_and_overhit_edges() {
    let data = samples();
    for (level, exp, sp) in data.levels {
        let (x, y) = mob_experience_rewards(834., 41., level, 10.);
        assert!(
            (exp - x).abs() < 1e-10 && (sp - y).abs() < 1e-10,
            "level {level}"
        );
    }
    for (eligible, damage, adjusted) in data.overhit {
        let hit = resolve_overhit(capture_overhit(eligible, damage, 40., 100.), 450.);
        assert_eq!(hit.adjusted_exp, adjusted);
    }
}

mod arrival;
mod negotiation;
mod tools;
mod wishes;
mod focus;
mod spot_values;
mod kit;
