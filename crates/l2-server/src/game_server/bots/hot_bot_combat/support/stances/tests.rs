use super::super::tests::companion;
use super::*;
use crate::game_server::clan::tests::setup_clan_runtime;

#[test]
fn learned_class_responses_match_js_at_each_threshold_and_when_another_effect_is_active() {
    type Row = (u32, u16, u32, bool, bool, u32, u32, u16, u32);
    #[derive(serde::Deserialize)]
    struct Fixture {
        stances: Vec<Row>,
    }
    let rows = serde_json::from_str::<Fixture>(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-care.json"
    )))
    .unwrap()
    .stances;
    assert_eq!(rows.len(), 576);
    for class in [5, 46] {
        let (_dir, r) = setup_clan_runtime("class-support");
        let mut s = r.state.lock().unwrap();
        let id = companion(&r, &mut s, class, 1000., 1000.);
        let i = s.sim.living.by_id[&id];
        let b = &s.sim.living.bots[i];
        let plan = &b.profile.as_ref().unwrap().tactics;
        let ids = plan.buffs.iter().map(|a| a.template.id).collect::<Vec<_>>();
        let expected = if class == 5 {
            &[82, 110][..]
        } else {
            &[121, 139, 176][..]
        };
        assert!(
            expected.iter().all(|x| ids.contains(x)),
            "class {class}: {ids:?}"
        );
        assert!(plan.class_stance);
        let mut me = member(&s, id, id).unwrap();
        me.max_hp = 1000.;
        me.max_mp = 1000.;
        for &row in rows.iter().filter(|r| r.0 == class) {
            let (_, hp, active, raid, anchored, blocked, effect, mp, want) = row;
            me.hp = hp.into();
            me.mp = mp.into();
            let b = &mut s.sim.living.bots[i];
            b.buffs = Default::default();
            if blocked > 0 {
                b.buffs.reserve(blocked, 1000, 2000);
            }
            if effect > 0 {
                let spell = b
                    .profile
                    .as_ref()
                    .unwrap()
                    .tactics
                    .buffs
                    .iter()
                    .find(|a| a.template.id == effect)
                    .unwrap();
                assert!(b.buffs.land(spell, id, 1000));
            }
            let received = match choose(
                &s,
                i,
                &me,
                Fight {
                    active,
                    raid,
                    anchored,
                },
                1200,
            ) {
                None => 0,
                Some(Action::Roar(h)) => h.id,
                Some(Action::Stance(b, _)) => b.template.id,
            };
            assert_eq!(received, want, "{row:?}");
        }
    }
}

#[test]
fn ultimate_defense_locks_movement_on_release_and_expires_with_the_stat_bonus() {
    let (_dir, r) = setup_clan_runtime("class-tank");
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 5, 1000., 1000.);
    let i = s.sim.living.by_id[&id];
    let mut me = member(&s, id, id).unwrap();
    me.hp = me.max_hp * 0.4;
    s.sim.living.bots[i].hp = me.hp.into();
    assert!(s.hot_world.set_vitals(
        id as u32, me.hp, me.max_hp, me.mp, me.max_mp, me.cp, me.max_cp
    ));
    let mut out = Vec::new();
    let mut target = s.hot_world.get_entity(super::super::tests::LEADER).unwrap();
    target.x = me.x + 20.;
    // The raid qualifies as pressure even with a single boss.
    assert!(pve(
        &r.world_data,
        &r.store,
        &mut s,
        i,
        &me,
        &target,
        true,
        true,
        10000,
        &mut out
    ));
    let pending = s.sim.living.bot_visibility.pve[&id]
        .care
        .buff
        .as_ref()
        .unwrap();
    assert_eq!(pending.spell.template.id, 110);
    let end = pending.release;
    assert!(s.sim.living.bots[i].buffs.can_move(end - 1));
    assert!(tick(&r.world_data, &r.store, &mut s, i, end, end, &mut out));
    let b = &s.sim.living.bots[i];
    assert!(!b.buffs.can_move(end));
    assert!(!b.buffs.can_move(end + 29999));
    assert!(b.buffs.can_move(end + 30000));
    assert!(b.mp < me.mp as f64);
    assert!(!b.buffs.available(110, end));
    assert!(b.buffs.active.iter().any(|e| e.id == 110 && e.has_stats()));
}

#[test]
fn battle_roar_shares_one_reuse_and_releases_healing_with_its_max_hp_buff() {
    let (_dir, r) = setup_clan_runtime("class-roar");
    let mut s = r.state.lock().unwrap();
    let id = companion(&r, &mut s, 46, 1000., 1000.);
    let i = s.sim.living.by_id[&id];
    let mut me = member(&s, id, id).unwrap();
    me.hp = me.max_hp * 0.4;
    s.sim.living.bots[i].hp = me.hp.into();
    assert!(s.hot_world.set_vitals(
        id as u32, me.hp, me.max_hp, me.mp, me.max_mp, me.cp, me.max_cp
    ));
    let mut out = Vec::new();
    assert!(cast(
        &r.world_data,
        &r.store,
        &mut s,
        i,
        me,
        Fight {
            active: 1,
            raid: false,
            anchored: true
        },
        10000,
        &mut out
    ));
    let pending = s.sim.living.bot_visibility.pve[&id]
        .care
        .cast
        .as_ref()
        .unwrap();
    assert_eq!(pending.spell.id, 121);
    let end = pending.release;
    let heal = pending.spell;
    let paid = member(&s, id, id).unwrap();
    assert_eq!(paid.hp, me.hp);
    assert!(paid.mp < me.mp);
    assert!(tick(&r.world_data, &r.store, &mut s, i, end, end, &mut out));
    let b = &s.sim.living.bots[i];
    assert!(b.buffs.active.iter().any(|e| e.id == 121));
    assert!(!b.buffs.available(121, end));
    let after = member(&s, id, id).unwrap();
    assert_eq!(after.mp, paid.mp);
    assert!(after.hp > me.hp);
    assert!(b.max_hp as f32 > me.max_hp);
    assert_eq!(after.max_hp, b.max_hp as f32);
    let expected = paid.hp as f64 + heal.amount(after.max_hp as f64);
    assert!((after.hp as f64 - expected).abs() < 0.01);
    assert_eq!(s.sim.living.work.hot_heals, 1);
}
