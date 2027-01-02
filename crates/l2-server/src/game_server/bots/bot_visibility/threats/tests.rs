use super::*;
use crate::game_server::{
    bots::companions::dialogue::tests::{gear::party as gather, gifts::setup},
    clan::tests::{setup_clan_runtime, spawn_clan_player},
    combat::apply_damage,
};
pub(super) const BASELINE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/bot-threats.json"
));

#[test]
fn shared_focus_matches_js_across_all_control_modes_and_the_half_hp_boundary() {
    let data: serde_json::Value = serde_json::from_str(BASELINE).unwrap();
    let cases = data["samples"].as_array().unwrap();
    assert_eq!(cases.len(), 221);
    let mut focus = Focus::default();
    for case in cases {
        let (at, count, attack, sleep, fear, claim, health, values, answer): (
            u64,
            usize,
            i64,
            i64,
            i64,
            i64,
            i64,
            [f64; 3],
            i64,
        ) = serde_json::from_value(case.clone()).unwrap();
        let candidates = (0..count).map(|i| {
            let id = 11 + i as i64;
            Candidate {
                id,
                power: values[i],
                threatens_support: health < 50 && id == attack,
                protected: [sleep, fear, claim].contains(&id),
            }
        });
        assert_eq!(focus.choose(candidates, at).unwrap_or(0), answer, "{case}");
    }
}

pub(super) fn fixture(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64, i64, i64) {
    let (id, leader, _) = setup(rt, s);
    gather(s, id, leader);
    let a = spawn_clan_player(rt, s, 2, "aggressor", "Aggressor", 5);
    let b = spawn_clan_player(rt, s, 3, "heavy", "Heavy", 60);
    for (c, item) in [(2, a), (3, b)] {
        s.sessions.get_mut(&c).unwrap().known_bots.insert(id);
        s.sessions.get_mut(&c).unwrap().pvp_flag_until_ms = u64::MAX / 2;
        assert_eq!(s.char_to_conn[&item], c);
    }
    for (offset, key) in [leader, id, a, b].into_iter().enumerate() {
        assert!(
            s.hot_world
                .set_position(key as u32, 44000. + offset as f32 * 12., 99800., -2100.)
        );
    }
    (id, leader, a, b)
}
fn hp(s: &mut WorldState, id: i64, value: f32) {
    let a = s.hot_world.get_entity(id as u32).unwrap();
    s.hot_world
        .set_vitals(id as u32, value, a.max_hp, a.mp, a.max_mp, a.cp, a.max_cp);
}
fn slept(s: &mut WorldState, conn: u64, now: u64) {
    let mut sem = resolve_rule(1069, 1, "Sleep", 0., 5000., true, 500.);
    sem.effect = Some("sleep".into());
    sem.effect_type = Some("debuff".into());
    let mut e = effects::build_effect_from_semantic(1069, 1, "Sleep", 5000, &sem, now).unwrap();
    e.category = "sleep".into();
    e.expires_at_ms = Some(now + 5000);
    s.sessions.get_mut(&conn).unwrap().effects.push(e);
}

#[test]
fn a_players_companion_wakes_on_cp_damage_and_defends_against_the_killing_blow() {
    let (_dir, rt) = setup_clan_runtime("pvp-party-damage");
    let mut s = rt.state.lock().unwrap();
    let (id, leader, first, other) = fixture(&rt, &mut s);
    let now = s.epoch_now_ms() as u64;
    let mut out = Vec::new();
    assert_eq!(
        apply_damage(&mut s, first as u32, leader as u32, 10, 100, &mut out),
        0
    );
    let v = &s.sim.living.bot_visibility;
    assert!(v.retaliation.contains_key(&id));
    assert_eq!(v.retaliation[&id].attacker_char_id, first);
    assert!(v.defense.members[&id].contains(first, now));
    assert!(!v.defense.members[&id].contains(other, now));
    assert!(apply_damage(&mut s, other as u32, leader as u32, 10000, 101, &mut out) > 0);
    assert!(s.sim.living.bot_visibility.defense.members[&id].contains(other, now));
    slept(&mut s, 2, 200);
    assert_eq!(
        select(None, &mut s, id, now + 1000, 250, first),
        Some(other)
    );
}

#[test]
fn target_changes_follow_endangered_support_but_never_stale_victims_or_controlled_enemies() {
    let (_dir, rt) = setup_clan_runtime("pvp-focus-sleep");
    let mut s = rt.state.lock().unwrap();
    let (id, leader, weak, strong) = fixture(&rt, &mut s);
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .class_id = 16;
    hp(&mut s, leader, 90.);
    assert!(hit(None, &mut s, id, weak, 2000));
    assert!(hit(None, &mut s, leader, strong, 2010));
    assert_eq!(select(None, &mut s, id, 2300, 100, strong), Some(weak));
    s.sessions.get_mut(&3).unwrap().target_id = Some(leader as i32);
    assert_eq!(select(None, &mut s, id, 2400, 200, weak), Some(strong));
    slept(&mut s, 3, 250);
    assert!(!can_release(None, &s, id, strong, 2500, 300));
    assert_eq!(select(None, &mut s, id, 2500, 300, strong), Some(weak));
    slept(&mut s, 2, 350);
    assert_eq!(select(None, &mut s, id, 2600, 351, weak), None);
    assert!(s.sim.living.bot_visibility.is_retaliating(id));
    assert_eq!(select(None, &mut s, id, 8100, 5350, weak), Some(strong));
    assert_eq!(select(None, &mut s, id, 17011, 12000, weak), None);
    assert!(!s.sim.living.bot_visibility.is_retaliating(id));
}

#[test]
fn friendly_fire_town_borders_and_separate_floors_do_not_call_a_defender() {
    let (_dir, rt) = setup_clan_runtime("pvp-assist-range");
    let mut s = rt.state.lock().unwrap();
    let (id, leader, a, b) = fixture(&rt, &mut s);
    assert!(!hit(None, &mut s, id, leader, 900));
    for c in [1, 2] {
        s.sessions
            .get_mut(&c)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .clan_id = 42
    }
    assert!(!hit(None, &mut s, id, a, 1000));
    assert!(s.hot_world.set_position(id as u32, 44000., 99800., -290.));
    hit(None, &mut s, leader, b, 1100);
    assert!(!s.sim.living.bot_visibility.is_retaliating(id));
    assert!(s.hot_world.set_position(id as u32, 44000., 99800., -2100.));
    assert!(s.hot_world.set_position(b as u32, 83460., 147900., -3400.));
    assert!(!hit(Some(&rt.world_data), &mut s, leader, b, 1200));
    assert!(!s.sim.living.bot_visibility.is_retaliating(id));
}

#[test]
fn javascript_combat_strength_counts_mana_only_for_the_correct_classes() {
    let (_dir, rt) = setup_clan_runtime("pvp-roles");
    let mut s = rt.state.lock().unwrap();
    let (_, _, enemy, _) = fixture(&rt, &mut s);
    let data: serde_json::Value = serde_json::from_str(BASELINE).unwrap();
    s.hot_world
        .set_vitals(enemy as u32, 35., 100., 70., 100., 5., 10.);
    let snap = position(&s, enemy).unwrap();
    let mut view = player(&s, enemy).unwrap().actor.clone().unwrap();
    view.level = 55;
    view.combat.p_atk = 0.;
    view.combat.m_atk = 0.;
    view.combat.atk_spd = 0;
    view.combat.cast_spd = 0;
    view.combat.p_def = 0.;
    view.combat.m_def = 0.;
    for row in data["power"].as_array().unwrap() {
        let (class, mana, strength): (i32, bool, f64) =
            serde_json::from_value(row.clone()).unwrap();
        view.class_id = class;
        assert_eq!(
            l2_bot_ops_core::bot_roles::should_rest_for_mana(&power::role(&view)),
            mana
        );
        let got = power::value(None, &s, &view, &snap);
        assert!(
            (got - strength).abs() < 0.0001,
            "{class} got {got}, expected {strength}"
        );
    }
}

#[test]
fn chaotic_self_defence_is_personal_and_the_permission_is_checked_again_on_release() {
    let (_dir, rt) = setup_clan_runtime("red-defence");
    let mut s = rt.state.lock().unwrap();
    let (id, leader, a, other) = fixture(&rt, &mut s);
    let i = s.sim.living.by_id[&id];
    s.sessions.get_mut(&2).unwrap().pvp_flag_until_ms = 0;
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .karma = 100;
    assert!(hit(None, &mut s, leader, a, 1000));
    assert_eq!(select(None, &mut s, id, 1200, 1200, a), None);
    s.sim.living.bots[i].karma = 100;
    assert!(hit(None, &mut s, id, a, 2000));
    assert_eq!(select(None, &mut s, id, 2200, 2200, a), Some(a));
    assert!(can_release(None, &s, id, a, 2220, 2220));
    assert!(!can_release(None, &s, id, other, 2220, 2220));
    s.sim.living.bots[i].karma = 0;
    assert!(!can_release(None, &s, id, a, 2300, 2300));
    s.sessions
        .get_mut(&2)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .karma = 50;
    assert!(can_release(None, &s, id, a, 2400, 2400));
}
