use super::*;
use crate::game_server::{
    bots::{bot_visibility::threats, companions::orders::Motion, hot_bot_combat::defense},
    clan::tests::{setup_clan_runtime, spawn_clan_player},
};

fn hostile(runtime: &GameRuntime, s: &mut WorldState, id: i64) -> i64 {
    let actor = spawn_clan_player(runtime, s, 2, "hostile", "Hostile", 35);
    s.sessions.get_mut(&2).unwrap().known_bots.insert(id);
    assert!(
        s.hot_world
            .set_position(actor as u32, 120300., 120000., -3000.)
    );
    assert!(threats::hit(None, s, LEADER.into(), actor, 10100));
    actor
}

#[test]
fn paid_heal_survives_a_party_attack_and_is_released_only_once() {
    let (_dir, r) = setup_clan_runtime("pvp-care");
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 16, 80., 800.);
    let i = s.sim.living.by_id[&id];
    let mut out = vec![];
    assert!(tick(
        &r.world_data,
        &r.store,
        &mut s,
        i,
        10000,
        10000,
        &mut out
    ));
    let release = s.sim.living.bot_visibility.pve[&id]
        .care
        .cast
        .as_ref()
        .unwrap()
        .release;
    let paid = s.sim.living.bots[i].mp;
    hostile(&r, &mut s, id);
    assert!(s.sim.living.bot_visibility.defending(id));
    for t in [release - 1, release, release + 1] {
        assert_eq!(defense::busy(&mut s, i, t), t <= release);
        tick_single_bot_pve(
            &r.world_data,
            &r.store,
            &mut s,
            id,
            t,
            t,
            &mut out,
            &mut BotPveBudget::unlimited(),
        );
        assert_eq!(
            s.hot_world.get_entity(LEADER).unwrap().hp > 80.,
            t >= release
        );
    }
    assert_eq!(s.sim.living.bots[i].mp, paid);
    assert_eq!(s.sim.living.work.hot_heals, 1);
    assert!(!s.sim.living.bot_visibility.pve[&id].casting());
}

#[test]
fn defence_reserves_direct_healing_at_the_js_threshold_and_ignores_routine_recharge() {
    let (_dir, r) = setup_clan_runtime("pvp-healer");
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 30, 700., 1.);
    let i = s.sim.living.by_id[&id];
    hostile(&r, &mut s, id);
    let mut out = vec![];
    assert!(!defend(&r.world_data, &r.store, &mut s, i, 11000, &mut out));
    assert!(
        s.hot_world
            .set_vitals(LEADER, 699., 1000., 1., 1000., 0., 0.)
    );
    assert!(defend(&r.world_data, &r.store, &mut s, i, 11200, &mut out));
    let cast = s.sim.living.bot_visibility.pve[&id]
        .care
        .cast
        .as_ref()
        .unwrap();
    assert_eq!(cast.target, LEADER as i64);
    assert!(!cast.spell.mana);
    assert!(defense::busy(&mut s, i, 11201));
}

#[test]
fn pursuit_advances_one_leg_stops_on_hold_and_obeys_the_leash() {
    let (_dir, r) = setup_clan_runtime("pvp-chase");
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 2, 1000., 1000.);
    let i = s.sim.living.by_id[&id];
    let enemy = hostile(&r, &mut s, id) as u32;
    let mut out = vec![];
    let mut budget = defense::Budget::default();
    assert_eq!(
        defense::pursue(&mut s, i, enemy, 11000, &mut budget, &mut out),
        PVE_MOVE_STEP_INTERVAL_MS
    );
    let advanced = s.sim.living.bots[i].loc_x;
    assert!(advanced > 120000 && advanced < 120100, "{advanced}");
    assert_eq!(
        advanced as f32,
        s.hot_world.get_entity(id as u32).unwrap().x
    );
    assert!(s.sim.living.bot_visibility.pve[&id].steps().1);
    s.sim
        .living
        .bot_visibility
        .orders
        .order(id, LEADER.into(), Motion::Hold);
    defense::pursue(&mut s, i, enemy, 11200, &mut budget, &mut out);
    assert!(!s.sim.living.bot_visibility.pve[&id].steps().1);
    assert_eq!(s.sim.living.bots[i].loc_x, advanced);
    s.sim
        .living
        .bot_visibility
        .orders
        .order(id, LEADER.into(), Motion::Follow);
    assert!(s.hot_world.set_position(enemy, 121300., 120000., -3000.));
    defense::pursue(&mut s, i, enemy, 11400, &mut budget, &mut out);
    assert_eq!(s.sim.living.bots[i].loc_x, advanced);
    assert_eq!(s.sim.living.bots[i].target_x, advanced);
}

#[test]
fn emergency_mp_prefers_a_healer_and_lands_only_once_above_the_caster_reserve() {
    assert!(!triage::can_share(400., 1000., 50.));
    assert!(triage::can_share(401., 1000., 50.));
    let (_dir, r) = setup_clan_runtime("pvp-mana");
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 42, 1000., 1.);
    let slot = s.sim.living.by_id[&id];
    let bishop = spawn_clan_player(&r, &mut s, 3, "bishop", "Bishop", 58);
    let actor = s.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap();
    actor.class_id = 16;
    let mut wizard = actor.clone();
    wizard.class_id = 12;
    wizard.char_id = LEADER.into();
    s.sessions.get_mut(&1).unwrap().actor = Some(wizard);
    assert!(
        s.hot_world
            .set_position(bishop as u32, 120045., 120000., -3000.)
    );
    assert!(
        s.hot_world
            .set_vitals(bishop as u32, 200., 200., 20., 100., 0., 0.)
    );
    s.sim.parties = Default::default();
    s.sim.parties.insert_test_party(
        LEADER.into(),
        0,
        &[(LEADER.into(), "Lead"), (id, "Heal"), (bishop, "Bishop")],
    );
    hostile(&r, &mut s, id);
    assert_eq!(
        choose_restore(&s, slot, 10500, Some(&[])).unwrap().0,
        LEADER as i64
    );
    assert!(
        s.hot_world
            .set_vitals(bishop as u32, 200., 200., 19., 100., 0., 0.)
    );
    assert_eq!(
        choose_restore(&s, slot, 10500, Some(&[])).unwrap().0,
        bishop
    );
    assert!(
        s.hot_world
            .set_vitals(LEADER, 699., 1000., 1., 1000., 0., 0.)
    );
    let (t, spell) = choose_restore(&s, slot, 10500, Some(&[])).unwrap();
    assert_eq!(t, LEADER as i64);
    assert!(!spell.mana);
    assert!(
        s.hot_world
            .set_vitals(LEADER, 700., 1000., 1., 1000., 0., 0.)
    );
    let mut out = vec![];
    assert!(defend(
        &r.world_data,
        &r.store,
        &mut s,
        slot,
        11000,
        &mut out
    ));
    let paid = s.sim.living.bots[slot].mp;
    let cast = s.sim.living.bot_visibility.pve[&id]
        .care
        .cast
        .as_ref()
        .unwrap();
    assert_eq!(cast.target, bishop);
    assert!(cast.spell.mana);
    let release = cast.release;
    for t in [release - 1, release, release + 1] {
        tick_single_bot_pve(
            &r.world_data,
            &r.store,
            &mut s,
            id,
            t,
            t,
            &mut out,
            &mut BotPveBudget::unlimited(),
        );
        assert_eq!(
            s.hot_world.get_entity(bishop as u32).unwrap().mp > 19.,
            t >= release
        );
    }
    assert_eq!(s.sim.living.bots[slot].mp, paid);
    assert_eq!(s.sim.living.work.hot_recharges, 1);
}

#[test]
fn healers_share_claims_only_for_wounded_recipients_during_the_js_window() {
    let (_dir, r) = setup_clan_runtime("pvp-claims");
    let mut s = r.state.lock().unwrap();
    let a = companion(&r, &mut s, 16, 110., 900.);
    let b = numbered(&r, &mut s, 16, 110., 900., 334);
    s.sim.parties = Default::default();
    s.sim.parties.insert_test_party(
        LEADER.into(),
        0,
        &[(LEADER.into(), "Lead"), (a, "One"), (b, "Two")],
    );
    let i = s.sim.living.by_id[&a];
    let j = s.sim.living.by_id[&b];
    let mut out = vec![];
    assert!(defend(&r.world_data, &r.store, &mut s, i, 10000, &mut out));
    let heal = s.sim.living.bot_visibility.pve[&a]
        .care
        .cast
        .as_ref()
        .unwrap();
    assert_eq!(heal.target, LEADER as i64);
    let mut spell = heal.spell;
    let end = 10000
        + if spell.ticks > 0 {
            250
        } else {
            spell.ms.max(1500) as u64
        };
    assert!(choose_restore(&s, j, end - 1, Some(&[])).is_none());
    assert_eq!(
        choose_restore(&s, j, end, Some(&[])).unwrap().0,
        LEADER as i64
    );
    spell.group = true;
    spell.ticks = 3;
    spell.clan_only = false;
    assert!(
        s.hot_world
            .set_vitals(a as u32, 500., 1000., 900., 1000., 0., 0.)
    );
    triage::reserve(&mut s, i, LEADER.into(), spell, end);
    assert!(choose_restore(&s, j, end + 249, Some(&[])).is_none());
    assert_eq!(
        choose_restore(&s, j, end + 250, Some(&[])).unwrap().0,
        LEADER as i64
    );
    assert!(
        s.hot_world
            .set_vitals(b as u32, 80., 1000., 900., 1000., 0., 0.)
    );
    assert_eq!(choose_restore(&s, j, end + 249, Some(&[])).unwrap().0, b);
}

#[test]
fn pvp_triage_matches_js_for_both_players_in_a_mixed_party() {
    type Row = (i32, u16, u16, u16, u16, u16, i32);
    #[derive(serde::Deserialize)]
    struct Fixture {
        triage: Vec<Row>,
    }
    let rows = serde_json::from_str::<Fixture>(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-care.json"
    )))
    .unwrap()
    .triage;
    assert_eq!(rows.len(), 432);
    let (_dir, r) = setup_clan_runtime("pvp-mixed");
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 42, 1000., 1.);
    let slot = s.sim.living.by_id[&id];
    let bishop = spawn_clan_player(&r, &mut s, 3, "bishop", "Bishop", 60);
    let actor = s.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap();
    actor.class_id = 16;
    let mut leader = actor.clone();
    leader.char_id = LEADER.into();
    s.sessions.get_mut(&1).unwrap().actor = Some(leader);
    assert!(
        s.hot_world
            .set_position(bishop as u32, 120045., 120000., -3000.)
    );
    s.sim.parties = Default::default();
    s.sim.parties.insert_test_party(
        LEADER.into(),
        0,
        &[(LEADER.into(), "Lead"), (bishop, "Bishop"), (id, "Heal")],
    );
    let recharge = s.sim.living.bots[slot]
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .restores
        .iter()
        .find(|a| a.id == 1013)
        .unwrap()
        .cost as f32;
    for row in rows {
        let (cls, lh, bh, lm, bm, reserve, want) = row;
        s.sessions
            .get_mut(&1)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .class_id = cls;
        assert!(s.hot_world.set_vitals(
            id as u32,
            1000.,
            1000.,
            f32::from(reserve) + recharge,
            1000.,
            0.,
            0.
        ));
        assert!(
            s.hot_world
                .set_vitals(LEADER, lh.into(), 1000., lm.into(), 1000., 0., 0.)
        );
        assert!(
            s.hot_world
                .set_vitals(bishop as u32, bh.into(), 1000., bm.into(), 1000., 0., 0.)
        );
        let result = choose_restore(&s, slot, 12345, Some(&[]));
        let got = result.map_or(0, |(t, skill)| {
            let member = if t == i64::from(LEADER) {
                1
            } else {
                assert_eq!(t, bishop);
                2
            };
            if skill.mana { -member } else { member }
        });
        assert_eq!(got, want, "{row:?} {result:?}");
    }
}

#[test]
fn pvp_stance_counts_distinct_live_aggressors_after_party_damage() {
    let (_dir, r) = setup_clan_runtime("pvp-pressure");
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 5, 1000., 1000.);
    let i = s.sim.living.by_id[&id];
    let me = member(&s, id, id).unwrap();
    assert!(s.hot_world.set_vitals(
        id as u32,
        0.4 * me.max_hp,
        me.max_hp,
        me.mp,
        me.max_mp,
        0.,
        0.
    ));
    let first = hostile(&r, &mut s, id);
    assert!(threats::hit(None, &mut s, LEADER.into(), first, 10200));
    assert_eq!(threats::pressure(&s, id, 10200), 1);
    let second = spawn_clan_player(&r, &mut s, 3, "opponent", "Opponent", 36);
    s.sessions.get_mut(&3).unwrap().known_bots.insert(id);
    assert!(
        s.hot_world
            .set_position(second as u32, 120190., 120000., -3000.)
    );
    assert!(threats::hit(None, &mut s, LEADER.into(), second, 10300));
    assert_eq!(threats::pressure(&s, id, 10300), 2);
    // A paladin with ready heals will tend wounds before selfAction.
    // Put those skills on reuse to exercise the next branch.
    assert_eq!(choose_restore(&s, i, 10400, Some(&[])).unwrap().0, id);
    let b = &mut s.sim.living.bots[i];
    for h in &b.profile.as_ref().unwrap().tactics.restores {
        b.buffs.reserve(h.id, 10300, 3000);
    }
    assert!(defense::support_party(
        &r.world_data,
        &r.store,
        &mut s,
        i,
        10400,
        &mut vec![]
    ));
    assert_eq!(
        s.sim.living.bot_visibility.pve[&id]
            .care
            .buff
            .as_ref()
            .unwrap()
            .spell
            .template
            .id,
        110
    );
}
