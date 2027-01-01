use super::super::effects::Impact;
use super::*;
use l2_hot_combat_core::shots::LoadedShots;

type Case = (
    u32,
    i32,
    bool,
    String,
    [f64; 4],
    [f64; 3],
    i64,
    Option<(i64, u32, f64, i64)>,
);

#[derive(Deserialize)]
struct Reference {
    cases: Vec<Case>,
}

#[test]
fn cold_stuns_and_dots_match_the_js_land_oracle_for_each_trained_rank() {
    let samples: Reference = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-effects.json"
    )))
    .unwrap();
    assert_eq!(samples.cases.len(), 317);
    let w = world();
    let mut stats = ResultState::default();
    let mut changed = 0;
    for (id, rank, magic, key, [base, magic_level, depend, protected], chances, held, dot) in
        samples.cases
    {
        let def = w.skill_def(id).unwrap();
        let lv = def.resolve_level_def(rank).unwrap();
        let rule = w
            .attack_effects
            .get(id, rank)
            .unwrap_or_else(|| panic!("missing {id}/{rank}"));
        assert_eq!(rule.effect.as_ref(), Some(&key));
        assert_eq!(def.spell, magic);
        let plan = |all| Impact::resolve(rule, rank, lv.power, f64::from(def.buff), all, 100);
        // Probability on a possibly unmodelled effect remains auditable.
        let check = Impact::for_probability(rule).unwrap();
        let charged = LoadedShots {
            soulshot: !magic,
            spiritshot: magic,
            blessed_spiritshot: magic,
        };
        let protection = match check.resistance() {
            "stun" | "shock" | "paralyze" => 0.1,
            "bleed" => 0.5,
            _ => 1.,
        };
        for (idx, (shots, v)) in [
            (LoadedShots::default(), 1.),
            (charged, 1.),
            (LoadedShots::default(), protection),
        ]
        .into_iter()
        .enumerate()
        {
            let got = check.chance(magic, 64., 343., shots, 66., 135., (0., v));
            // Same JS inputs as the last mixed JS/native server. In particular
            // use its C4 success function for steep level differences. The
            // pre-port JS floor allowed even otherwise impossible rolls.
            let expected = l2_c4_rules_core::calc_skill_effect_success_rate(
                base,
                magic,
                343.,
                135.,
                idx == 1 && !magic,
                idx == 1 && magic,
                idx == 1 && magic,
                64.,
                66.,
                magic_level,
                depend,
                if idx == 2 { protected } else { 1. },
                l2_c4_rules_core::STAT_NONE,
                20,
            );
            assert!(
                (got - expected).abs() < 1e-7,
                "{id}/{rank} {idx}: {got} != {expected} (trait {})",
                check.resistance()
            );
            changed += usize::from((got - chances[idx]).abs() > 1e-7);
            if (id, rank, idx) == (100, 1, 0) {
                assert_eq!((got, chances[idx]), (5., 2.5));
            }
        }
        for all in [false, true] {
            let mut enemy = Target {
                hp: 100000.,
                ..Default::default()
            };
            if let Some(effect) = plan(all) {
                effect.apply(&mut enemy, 9, 100, &mut stats);
            }
            assert_eq!(
                enemy.ready,
                if all { held } else { 0 },
                "{id}/{rank} all={all}"
            );
            assert_eq!(enemy.dots.is_empty(), dot.is_none(), "{id}/{rank}");
            if let Some((first, n, value, interval)) = dot {
                let start = enemy.hp;
                enemy.dots.advance(&mut enemy.hp, first - 1);
                assert_eq!(enemy.hp, start);
                for i in 0..n {
                    enemy
                        .dots
                        .advance(&mut enemy.hp, first + i64::from(i) * interval);
                    assert_eq!(
                        enemy.hp,
                        start - value * f64::from(i + 1),
                        "{id}/{rank} tick {i}"
                    );
                }
                assert!(enemy.dots.is_empty());
            }
        }
    }
    eprintln!("JS inputs + C4 kernel: 951 rolls checked, {changed} differences from pre-C4 JS");
    assert_eq!(stats.cold_holds, 188);
    assert_eq!(stats.cold_periodic, 134);
}

#[test]
fn a_paid_archer_cast_can_cross_a_save_and_stops_only_the_target_it_hit() {
    use l2_cold_world_core::rng::FnRng;
    let mut living = team_at_level(&[9], 64);
    let b = &mut living.bots[0];
    let p = b.profile.as_mut().unwrap();
    p.tactics.attacks.retain(|s| s.skill.skill_id == 101);
    p.stats.p_atk = 20.;
    p.swing_ms = 1500;
    let arrow = p.ammo.arrow;
    b.bag.push(crate::persistence::AddItemSpec {
        self_id: arrow,
        amount: 2,
        slot: 0,
        name: String::new(),
        stackable: true,
        enchant: 0,
    });
    let mut fighters = [Fighter::new(b, 1000)];
    let mut enemy = Target {
        npc: MOB,
        hp: 1e7,
        ..Default::default()
    };
    let mob = actions::Opponent::new(&world().npc_templates[&MOB], world(), &enemy);
    let mut roll = FnRng(|| 0.001);
    actions::act(&mut fighters, 0, 0, &mob, &mut enemy, world(), &mut roll);
    let f = &mut fighters[0];
    let release = f.clock.ready;
    assert!(release > 0);
    assert_eq!(f.clock.cast.unwrap().id, 101);
    let mp = f.delta.mp;
    assert!(mp < b.mp);
    assert_eq!(f.delta.fight.cold_holds, 0);
    f.clock = serde_json::from_str(&serde_json::to_string(&f.clock).unwrap()).unwrap();
    actions::act(
        &mut fighters,
        0,
        release,
        &mob,
        &mut enemy,
        world(),
        &mut roll,
    );
    assert_eq!(fighters[0].delta.mp, mp);
    assert_eq!(fighters[0].delta.fight.expenses.amount(arrow), -1);
    assert_eq!(fighters[0].delta.fight.cold_holds, 1);
    assert_eq!(enemy.ready, release + 9000);
}

fn cast_from(npc: u32, target: &mut Target, f: &mut Fighter<'_>, at: i64) {
    let n = &world().npc_templates[&npc];
    target.npc = npc;
    let mut mob = actions::Opponent::new(n, world(), target);
    mob.act(
        world(),
        target,
        f,
        None,
        at,
        &mut l2_cold_world_core::rng::FnRng(|| 0.),
    );
}

fn caster() -> Target {
    Target {
        hp: 5000.,
        mp: 100_000.,
        debuff_at: -6000,
        ..Default::default()
    }
}

#[test]
fn mob_poison_waits_for_the_cast_and_an_interval_resists_gear_and_never_finishes_the_victim() {
    let mut l = team_at_level(&[0], 7);
    let b = &mut l.bots[0];
    b.profile.as_mut().unwrap().hp_regen = 0.;
    let mut f = Fighter::new(b, 1000);
    let mut mob = caster();
    // This spawn has a single poison, rank 6. Use its actual template,
    // combat catalogue, MP charge, cast speed, effect key and timer.
    cast_from(1157, &mut mob, &mut f, 100);
    let poison = &world().npc_combat_skills[&1157][0];
    assert_eq!((poison.self_id, poison.dot_damage), (4035, 44.));
    assert_eq!(mob.mp, 100_000. - poison.consumed_mp);
    assert_eq!(f.delta.fight.mob_debuffs, 1);
    assert_eq!(f.delta.hp, b.hp);
    let tick = mob.ready + poison.dot_interval_ms as i64;
    f.clock = serde_json::from_str(&serde_json::to_string(&f.clock).unwrap()).unwrap();
    f.regen(world(), 100, tick - 1, false, false, true);
    assert_eq!(f.delta.hp, b.hp);
    f.regen(world(), tick - 1, tick, false, false, true);
    assert_eq!(f.delta.hp, b.hp - 44.);
    f.delta.hp = 2.;
    f.regen(world(), tick, tick + 35000, false, false, true);
    assert_eq!(f.delta.hp, 1.);
    assert!(f.clock.dot.is_empty());

    // No "0 >= random() * 100" exception for 100% protection.
    let mut terms = l2_hot_combat_core::EffectStatModifiers::default();
    terms.apply_stat("poisonResist", 100.);
    b.profile.as_mut().unwrap().resist =
        crate::game_server::bots::profile::resist::Resistance::new(&terms);
    let mut f = Fighter::new(b, 1000);
    cast_from(1157, &mut caster(), &mut f, 0);
    assert_eq!(f.delta.fight.mob_debuffs, 0);
    assert!(f.clock.dot.is_empty());
}

#[test]
fn mob_hard_control_and_silence_use_template_duration_and_expire_after_a_partial_slice() {
    for (npc, duration) in [(959, 9000), (1060, 120_000), (844, 30000)] {
        let l = team(&[0]);
        let b = &l.bots[0];
        let mut f = Fighter::new(b, 1000);
        let mut mob = caster();
        f.delta.hp = 1e6;
        f.delta.max_hp = 1e6;
        cast_from(npc, &mut mob, &mut f, 100);
        let last = mob.ready + duration;
        assert_eq!(f.delta.fight.mob_debuffs, 1, "{npc}");
        assert!(mob.ready > 100);
        match npc {
            959 => assert_eq!((f.clock.ready, f.clock.disabled), (last, last)),
            1060 => assert_eq!(f.clock.silenced, last),
            _ => assert_eq!(f.clock.rooted, last),
        }
        let snapshot = f
            .complete(mob.ready + 1000, world(), 78)
            .fight
            .memory
            .unwrap();
        let remaining = snapshot
            .disabled
            .max(snapshot.silenced)
            .max(snapshot.rooted);
        assert_eq!(remaining, duration - 1000);
    }
}

#[test]
fn damaging_control_hits_on_resist_and_uses_one_payment_and_cooldown() {
    let world = world();
    let mut team = team(&[0]);
    let sk = &world.npc_combat_skills[&959][0];
    assert_eq!((sk.self_id, sk.power), (4073, 542.));
    let mut outcomes = Vec::new();
    for resist in [0., 100.] {
        let b = &mut team.bots[0];
        let mut terms = l2_hot_combat_core::EffectStatModifiers::default();
        terms.apply_stat("stunResist", resist);
        b.profile.as_mut().unwrap().resist =
            crate::game_server::bots::profile::resist::Resistance::new(&terms);
        let mut f = Fighter::new(b, 1000);
        let mut enemy = caster();
        f.delta.hp = 1e6;
        f.delta.max_hp = 1e6;
        cast_from(959, &mut enemy, &mut f, 100);
        assert!(f.delta.hp < 1e6 && f.delta.hp > 0.);
        assert_eq!(enemy.mp, 100_000. - sk.consumed_mp);
        assert_eq!(enemy.reuse.len(), 1);
        assert_eq!(f.clock.disabled > 0, resist == 0.);
        outcomes.push(f.delta.hp);
    }
    assert_eq!(outcomes[0], outcomes[1]);
}

#[test]
fn taking_over_a_pull_and_losing_sight_continue_the_same_control_and_poison() {
    let mut l = team_at_level(&[0], 7);
    let b = &mut l.bots[0];
    b.last_resolved_ms = 10_000;
    let mut m = Memory {
        disabled: 1700,
        rooted: 2500,
        silenced: 3000,
        target: Some(Box::new(caster())),
        ..Default::default()
    };
    m.dot.set(
        "poison",
        0,
        Periodic {
            at: 400,
            interval: 3000,
            remaining: 2,
            amount: 7.,
        },
    );
    m.release(b);
    assert!(b.hunt.is_none());
    assert!(!b.buffs.can_move(10_100) && !b.buffs.can_attack(10_100));
    assert!(b.buffs.can_attack(11_700) && !b.buffs.can_cast(11_700, true));
    assert_eq!(b.buffs.pulse_for(10_400, 7, 99., 200., true).0, -7.);
    b.last_resolved_ms = 10_600;
    Memory::import_timers(b);
    Memory::import_timers(b);
    let m = b.hunt.take().unwrap();
    assert!(m.target.is_none());
    assert_eq!(
        (m.ready, m.disabled, m.rooted, m.silenced),
        (1100, 1100, 1900, 2400)
    );
    assert_eq!(m.dot.next_at(), Some(2800));
    assert!(!b.buffs.has_pulses());
    m.release(b);
    assert_eq!(b.buffs.pulse_for(13_399, 7, 99., 200., true).0, 0.);
    assert_eq!(b.buffs.pulse_for(13_400, 7, 99., 200., true).0, -7.);
    assert_eq!(b.buffs.pulse_for(16_400, 7, 99., 200., true).0, 0.);
    assert!(b.buffs.can_move(13_400) && b.buffs.can_cast(13_400, true));
}

fn restriction(key: &str, end: u64) -> crate::game_server::effects::ActiveEffect {
    use crate::game_server::effects::landed_effect_from_rule;
    use l2_skills_core::skill_rules::resolve_rule;
    let w = world();
    let def = w.skill_def(1201).unwrap();
    let lv = def.resolve_level_def(1).unwrap();
    let rule = resolve_rule(
        1201,
        1,
        &def.name,
        lv.power,
        def.buff.into(),
        def.spell,
        def.distance.into(),
    );
    let mut e =
        landed_effect_from_rule(w, 1201, 1, &def.name, def.buff.into(), &rule, 1_000).unwrap();
    e.key = key.to_owned();
    e.category = key.to_owned();
    e.stack_family = None;
    e.expires_at_ms = Some(end);
    e
}

#[test]
fn a_root_delays_the_next_walk_but_an_existing_target_can_be_hit() {
    let mut l = team(&[0]);
    let b = &mut l.bots[0];
    assert!(b.buffs.receive_harm(restriction("root", 7000), false, 1000));
    assert!(
        b.buffs
            .receive_harm(restriction("silence", 50000), false, 1000)
    );
    let mut f = Fighter::new(b, 6000);
    assert_eq!(f.available_at(0, true), 6000);
    assert_eq!(f.available_at(0, false), 0);
    let mut t = caster();
    t.npc = MOB;
    let mob = actions::Opponent::new(&world().npc_templates[&MOB], world(), &t);
    actions::act(
        std::slice::from_mut(&mut f),
        0,
        0,
        &mob,
        &mut t,
        world(),
        &mut l2_cold_world_core::rng::FnRng(|| 0.),
    );
    assert!(t.hp < 5000.);
    assert!(f.clock.cast.is_none());
    let job = Job::solo(0);
    let result = job.resolve(&l.bots, world(), 6000, &RateProfile::default(), 78);
    assert_eq!(result[0].1.kills, 0);
    assert!(result[0].1.fight.memory.as_ref().unwrap().target.is_none());
    let after = job.resolve(&l.bots, world(), 8000, &RateProfile::default(), 78);
    assert!(after[0].1.fight.memory.as_ref().unwrap().target.is_some());
}

#[test]
fn real_damage_wakes_a_sleeping_background_target_and_stone_prevents_damage() {
    let mut l = team(&[0]);
    let b = &mut l.bots[0];
    assert!(
        b.buffs
            .receive_harm(restriction("sleep", 7000), false, 1000)
    );
    let mut f = Fighter::new(b, 6000);
    assert_eq!(f.available_at(0, false), 6000);
    let mut t = caster();
    cast_from(MOB, &mut t, &mut f, 100);
    assert!(f.delta.hp < b.hp);
    assert!(f.delta.fight.effects.is_some());
    assert!(f.book().can_attack(1100));
    assert_eq!(f.available_at(100, false), 0);
    assert!(
        !b.buffs.can_attack(1100),
        "background calculation is an isolated delta"
    );
    assert!(
        b.buffs
            .receive_harm(restriction("petrification", 8000), false, 1000)
    );
    let mut f = Fighter::new(b, 6000);
    assert_eq!(f.available_at(100, false), 7000);
    cast_from(MOB, &mut t, &mut f, 100);
    assert_eq!(f.delta.hp, b.hp);
    assert_eq!(f.delta.fight.incoming, 0);
}
