use super::super::tests::fixture;
use super::*;
use crate::game_server::bots::hot_bot_combat::defense;
use crate::game_server::{
    bots::profile,
    clan::tests::setup_clan_runtime,
    skills::{CastLandingKind, Dispel},
};

fn train(w: &LoadedWorldData, s: &mut WorldState, id: i64, skills: &[i32]) {
    let l = &mut s.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    let mut kit = b.profile.as_ref().unwrap().kit.clone();
    kit.skills = skills.iter().map(|&id| (id, 1, false)).collect();
    profile::refresh(b, w, kit, &[], true);
    let view = build_bot_view_no_store(b, w);
    l.bot_visibility.insert_test_view(id, view);
    let a = s.hot_world.get_entity(id as u32).unwrap();
    s.hot_world.set_vitals(
        id as u32,
        b.hp as f32,
        b.max_hp as f32,
        b.mp as f32,
        b.max_mp as f32,
        a.cp,
        a.max_cp,
    );
}

fn haste(now: u64) -> effects::ActiveEffect {
    let sem = resolve_rule(1086, 1, "Haste", 0., 60000., true, 400.);
    let mut e = effects::build_effect_from_semantic(1086, 1, "Haste", 60000, &sem, now).unwrap();
    e.expires_at_ms = Some(now + 60000);
    e
}

#[test]
fn sleep_is_shared_by_the_party_and_never_burns_mana_on_the_only_damage_target() {
    let (_dir, rt) = setup_clan_runtime("pvp-reserve-sleep");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let (id, _, a, b) = fixture(&rt, &mut s);
    let now = s.epoch_now_ms() as u64;
    let wall = s.now_ms();
    assert_eq!(
        w.attack_effects.control(1069, 1).unwrap().effect.as_deref(),
        Some("sleep")
    );
    assert!(w.attack_effects.control(1072, 1).is_none());
    train(w, &mut s, id, &[1069]);
    assert!(hit(None, &mut s, id, a, now));
    assert!(choose(w, &mut s, id, a, false, now, wall).is_none());
    assert_eq!(choose(w, &mut s, id, a, true, now, wall).unwrap().target, a);
    assert!(hit(None, &mut s, id, b, now));
    let cast = choose(w, &mut s, id, a, false, now, wall).unwrap();
    assert_eq!(cast.target, b);
    let owner = cast.owner;
    cast.reserve(w, &mut s, id, now);
    assert!(choose(w, &mut s, id, a, false, now + 500, wall).is_none());
    assert!(can_release(Some(w), &s, id, b, now + 500, wall));
    let slots = &mut s
        .sim
        .living
        .bot_visibility
        .defense
        .claims
        .get_mut(&owner)
        .unwrap()[0];
    assert!(slots.covers(b, 1072, Some("sleep"), now + 7999));
    assert!(!slots.covers(b, 1069, Some("sleep"), now + 8000));
    // The exact same pending attack by another party member must be cancelled.
    slots.caster += 1;
    assert!(!can_release(Some(w), &s, id, b, now + 500, wall));
    assert_eq!(select(Some(w), &mut s, id, now + 500, wall, b), Some(a));
    assert_eq!(
        choose(w, &mut s, id, a, false, now + 8000, wall)
            .unwrap()
            .target,
        b
    );
    let snap = position(&s, id).unwrap();
    s.hot_world.set_vitals(
        id as u32,
        snap.hp,
        snap.max_hp,
        0.,
        snap.max_mp,
        snap.cp,
        snap.max_cp,
    );
    assert!(choose(w, &mut s, id, a, false, now + 8000, wall).is_none());
}

#[test]
fn bane_removes_only_real_haste_and_returns_to_a_bot_through_magic_mirror() {
    let (_dir, rt) = setup_clan_runtime("pvp-bane-mirror");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let (id, leader, a, _) = fixture(&rt, &mut s);
    let now = s.epoch_now_ms() as u64;
    let wall = s.now_ms();
    train(w, &mut s, id, &[1350]);
    assert!(hit(None, &mut s, id, a, now));
    assert!(choose(w, &mut s, id, a, false, now, wall).is_none());
    s.sessions.get_mut(&2).unwrap().effects.push(haste(wall));
    let cast = choose(w, &mut s, id, a, false, now, wall).unwrap();
    assert_eq!(cast.attack.skill.skill_id, 1350);
    let mut out = vec![];
    let mut bane = |s: &mut WorldState, src: i64, dst: i64| {
        skills::dispel(
            w,
            &rt.store,
            s,
            src as u32,
            Dispel {
                skill_id: 1350,
                skill_level: 1,
                target_id: dst as u32,
                force: true,
                area_radius: 0.,
                landing_kind: CastLandingKind::Bane,
                is_enemy_target: true,
                is_seed_skill: false,
                magic_level: 0., magic_skill: true,
            },
            wall,
            &mut out,
        )
    };
    // Seed 1 passes the base roll but misses pAtkSpeedUp (97.1 >= 90).
    // Seed 3 passes both, including the extra reflection roll.
    s.npc_world.rng = l2_hot_combat_core::CombatRng::new(1);
    assert_eq!(bane(&mut s, id, a), 0);
    assert!(s.sessions[&2].effects.iter().any(|e| e.id == 1086));
    s.npc_world.rng = l2_hot_combat_core::CombatRng::new(3);
    assert_eq!(bane(&mut s, id, a), 1);
    assert!(choose(w, &mut s, id, a, false, now, wall).is_none());
    let i = s.sim.living.by_id[&id];
    s.sim.living.bots[i].buffs.receive(haste(now), now);
    assert_eq!(bane(&mut s, leader, id), 0);
    s.npc_world.rng = l2_hot_combat_core::CombatRng::new(3);
    assert_eq!(bane(&mut s, a, id), 1);
    assert!(s.sim.living.bots[i].buffs.active.is_empty());
    s.sim.living.bots[i].buffs.receive(haste(now), now);
    let mut mirror = haste(wall);
    mirror.key = "mirror".into();
    mirror.id = 351;
    mirror.stats = vec![("reflectSkillMagic".into(), 100.)];
    mirror.dispellable = false;
    s.sessions
        .get_mut(&2)
        .unwrap()
        .effects
        .extend([mirror, haste(wall)]);
    s.npc_world.rng = l2_hot_combat_core::CombatRng::new(3);
    assert_eq!(bane(&mut s, id, a), 1);
    assert!(s.sim.living.bots[i].buffs.active.is_empty());
    assert!(s.sessions[&2].effects.iter().any(|e| e.id == 1086));
}

#[test]
fn control_follows_js_for_c4_silence_sleep_root_cancel_and_both_banes() {
    let (_dir, rt) = setup_clan_runtime("pvp-js-control");
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let _ = fixture(&rt, &mut s);
    let wall = s.now_ms();
    let rows: serde_json::Value = serde_json::from_str(super::super::tests::BASELINE).unwrap();
    let cases = rows["control"].as_array().unwrap();
    assert_eq!(cases.len(), 192);
    let mut yes = 0;
    for case in cases {
        let (skill, class, focus, flee, buff, cast): (u32, i32, bool, bool, bool, bool) =
            serde_json::from_value(case.clone()).unwrap();
        let sem = w
            .attack_effects
            .control(skill, 1)
            .unwrap_or_else(|| panic!("missing {case}"));
        let p = s.sessions.get_mut(&2).unwrap();
        p.actor.as_mut().unwrap().class_id = class;
        p.effects.clear();
        if buff {
            p.effects.push(haste(wall));
        }
        assert_eq!(useful(sem, skill, p, focus, flee, wall), cast, "{case}");
        yes += u32::from(cast);
    }
    assert_eq!(yes, 84);
}

#[test]
fn paid_root_and_ice_bolt_reach_a_target_with_full_cp_exactly_once() {
    for skill in [1201, 1184] {
        let (_dir, rt) = setup_clan_runtime(&format!("pvp-control-release-{skill}"));
        let w = &rt.world_data;
        let mut s = rt.state.lock().unwrap();
        let (id, _, a, _) = fixture(&rt, &mut s);
        let now = s.epoch_now_ms() as u64;
        let wall = s.now_ms();
        let i = s.sim.living.by_id[&id];
        s.npc_world.rng = l2_hot_combat_core::CombatRng::new(3);
        s.sim.living.bots[i].role = "mage".into();
        train(w, &mut s, id, &[skill]);
        s.hot_world
            .set_vitals(a as u32, 200., 200., 50., 50., 50000., 50000.);
        let source = position(&s, id).unwrap();
        // Stand beyond the kiting threshold, in spell range.
        s.hot_world
            .set_position(a as u32, source.x + 420., source.y, source.z);
        assert!(hit(None, &mut s, id, a, now));
        let mut out = vec![];
        let mut step = |s: &mut WorldState, t: u64| {
            tick_single_bot_retaliation(
                Some((w, &rt.store)),
                s,
                id,
                t,
                wall + (t - now),
                &mut out,
                &mut defense::Budget::default(),
            )
        };
        let issue = now + 1000;
        step(&mut s, issue);
        let pending = s.sim.living.bot_visibility.retaliation[&id]
            .pending
            .as_ref()
            .unwrap_or_else(|| panic!("skill {skill} did not start"))
            .clone();
        assert_eq!(pending.skill.skill_id, skill as u32);
        assert!(pending.skill.mp_cost > 0.);
        assert!(pending.land_at_ms > issue);
        assert_eq!(
            position(&s, id).unwrap().mp,
            (f64::from(source.mp) - pending.skill.mp_cost) as f32
        );
        step(&mut s, pending.land_at_ms - 1);
        assert_eq!(s.sim.living.work.pvp_spells, 0);
        // The fighter equipment penalty makes this spell outlast the threat.
        let at = pending.land_at_ms;
        assert!(
            can_release(Some(w), &s, id, a, at, wall + (at - now)),
            "skill {skill} elapsed {} target no longer valid, source {:?}, target {:?}",
            at - now,
            position(&s, id),
            position(&s, a)
        );
        assert!(
            pending.effect_range >= 420.,
            "skill {skill} range {}",
            pending.effect_range
        );
        assert!(s.sim.living.bots[i].buffs.can_attack(at));
        step(&mut s, at);
        if at - now > MEMORY_MS {
            assert!(!can_release(Some(w), &s, id, a, at, wall + (at - now)));
        }
        assert_eq!(
            s.sim.living.work.pvp_spells,
            1,
            "skill {skill} elapsed {} failed {} source {:?} target {:?}",
            at - now,
            s.sim.living.work.pvp_failed_casts,
            position(&s, id),
            position(&s, a)
        );
        assert_eq!(s.sim.living.work.pvp_controls, u64::from(skill == 1201));
        let target = position(&s, a).unwrap();
        assert_eq!(target.hp, 200.);
        assert_eq!(target.cp < 50000., skill == 1184);
        assert_eq!(s.sim.living.work.hot_debuff_rolls, 1);
        assert_eq!(
            position(&s, id).unwrap().mp,
            (f64::from(source.mp) - pending.skill.mp_cost) as f32
        );
        assert!(
            s.sim.living.bot_visibility.retaliation[&id]
                .pending
                .is_none()
        );
    }
}
