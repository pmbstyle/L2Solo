use super::*;

#[test]
fn first_charge_lifetime_is_shared_across_both_handoffs_checkpoint_and_death() {
    let mut l = team_at_level(&[48], 64);
    let b = &mut l.bots[0];
    let gain = b
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .focus
        .as_ref()
        .unwrap()
        .conditions
        .flow;
    gain.resolve(&mut b.buffs.charges, 1000);
    gain.resolve(&mut b.buffs.charges, 1500);
    b.last_resolved_ms = 2000;
    Memory::import_timers(b);
    assert!(b.buffs.charges.empty());
    let json = serde_json::to_string(&b.hunt).unwrap();
    b.hunt = serde_json::from_str(&json).unwrap();
    let m = b.hunt.as_mut().unwrap();
    assert_eq!(m.charges.current(598999), 2);
    assert_eq!(m.charges.current(599000), 0);
    m.charges = m.charges.remaining(12000);
    b.last_resolved_ms += 12000;
    reset_bot_resolve_window(b, 14000);
    assert_eq!(b.buffs.charges.current(600999), 2);
    assert_eq!(b.buffs.charges.current(601000), 0);
    let stats: serde_json::Value =
        serde_json::from_str(&bot_life_row(b, 14000).stats_json).unwrap();
    let value = stats.get("nativeCharges");
    let replay = Stack::restore(value, 4000, 10000);
    assert_eq!(replay.current(590999), 2);
    assert_eq!(replay.current(591000), 0);
    assert!(Stack::restore(value, 601000, 0).empty());
    b.buffs.on_death(15000);
    assert!(b.buffs.charges.empty());
    Memory::import_timers(b);
    assert!(b.hunt.as_ref().is_none_or(|m| m.charges.empty()));
}

#[test]
fn cold_focus_pays_once_per_cast_and_a_spender_requires_a_live_charge_at_impact() {
    for (job, id, spender, expired) in [(2, 8, 6, false), (48, 50, 54, false), (48, 50, 54, true)] {
        let mut l = team_at_level(&[job], 64);
        let b = &mut l.bots[0];
        let p = b.profile.as_mut().unwrap();
        p.tactics.attacks.retain(|a| a.skill.skill_id == spender);
        let prep = **p.tactics.focus.as_ref().unwrap();
        let strike = p.tactics.attacks[0];
        // Make the attack worth its preparation, even on the training mob.
        p.stats.p_atk = 35.;
        p.swing_ms = 1500;
        let mut f = vec![Fighter::new(b, 1000)];
        let mut target = Target {
            npc: MOB,
            hp: 1e6,
            ..Default::default()
        };
        let foe = actions::Opponent::new(&world().npc_templates[&MOB], world(), &target);
        let mut rng = FastRng::from_seed(5);
        let mut step = |f: &mut Vec<Fighter<'_>>, t: &mut Target| {
            let at = f[0].clock.ready;
            actions::act(f, 0, at, &foe, t, world(), &mut rng);
        };
        step(&mut f, &mut target);
        assert_eq!(f[0].clock.cast.unwrap().id, id);
        assert!(f[0].clock.charges.empty());
        assert!(f[0].delta.fight.expenses.is_empty());
        assert_eq!(b.mp - f[0].delta.mp, prep.skill.mp_cost);
        f[0].clock = serde_json::from_str(&serde_json::to_string(&f[0].clock).unwrap()).unwrap();
        step(&mut f, &mut target);
        assert_eq!(f[0].clock.charges.current(10000), 1);
        assert_eq!(f[0].delta.fight.focus_casts, 1);
        assert_eq!(target.hp, 1e6);
        step(&mut f, &mut target);
        assert_eq!(f[0].clock.cast.unwrap().id, spender);
        let mp = f[0].delta.mp;
        assert_eq!(b.mp - mp, prep.skill.mp_cost + strike.skill.mp_cost);
        if expired {
            f[0].clock.ready += 600001;
        }
        step(&mut f, &mut target);
        assert_eq!(f[0].clock.charges.current(f[0].clock.ready as u64), 0);
        assert_eq!(f[0].delta.mp, mp);
        assert_eq!(target.hp < 1e6, !expired);
        assert_eq!(f[0].delta.fight.charge_spenders, u32::from(!expired));
    }
}
