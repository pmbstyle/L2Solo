use super::*;
use crate::game_server::{bots::tactics::blow, skills::roll_lethal};
use l2_skills_core::skill_rules::LethalDef;

#[test]
fn dagger_and_archer_ranks_keep_the_native_gates_and_lethal_formula() {
    for (job, skill) in [
        (8, 263),
        (23, 321),
        (36, 321),
        (93, 344),
        (101, 344),
        (108, 344),
        (92, 343),
        (102, 343),
        (109, 343),
    ] {
        let l = team_at_level(&[job], 78);
        let bot = &l.bots[0];
        let p = bot.profile.as_ref().unwrap();
        let a = p
            .tactics
            .attacks
            .iter()
            .find(|a| a.skill.skill_id == skill)
            .unwrap_or_else(|| {
                panic!(
                    "job {job} weapon {:?} expected {skill}, got {:?}",
                    p.weapon,
                    p.tactics
                        .attacks
                        .iter()
                        .map(|a| a.skill.skill_id)
                        .collect::<Vec<_>>()
                )
            });
        assert_eq!(a.conditions.blow.is_some(), skill != 343);
        assert_eq!(
            matches!(a.conditions.lethal, Some(LethalDef::KillChance(c)) if c == if skill == 343 { 2. } else { 6. }),
            skill >= 343
        );
        if skill >= 343 {
            assert_eq!(a.skill.magic_level, 76.);
        }
        if let Some(spec) = a.conditions.blow {
            let chance = blow::forecast(spec, bot, p.stats.dex);
            if skill == 344 {
                assert_eq!(chance, 1.)
            } else {
                assert!(chance > 0. && chance <= 0.8);
            }
        }
    }
}

#[test]
fn paid_rear_cast_cannot_hit_in_a_heading_free_fight_but_deadly_blow_can() {
    let l = team_at_level(&[8], 64);
    let b = &l.bots[0];
    let p = b.profile.as_ref().unwrap();
    let a = |id| {
        *p.tactics
            .attacks
            .iter()
            .find(|a| a.skill.skill_id == id)
            .unwrap()
    };
    for (id, expected) in [(30, false), (263, true)] {
        let attack = a(id);
        let mut rng = FastRng::from_seed(37);
        let mut hits = 0;
        for _ in 0..100 {
            let mut f = vec![Fighter::new(b, 1000)];
            let mut t = Target {
                npc: MOB,
                hp: 1e6,
                ..Default::default()
            };
            let foe = actions::Opponent::new(&world().npc_templates[&MOB], world(), &t);
            f[0].clock.cast = Some(casts::Paid::new(
                id,
                attack.skill.level,
                0,
                Default::default(),
            ));
            let mp = f[0].delta.mp;
            actions::act(&mut f, 0, 1000, &foe, &mut t, world(), &mut rng);
            assert_eq!(mp, f[0].delta.mp);
            assert_eq!(f[0].delta.fight.blow_attacks, 1);
            assert_eq!(f[0].delta.fight.blows_landed, u32::from(t.hp < 1e6));
            hits += f[0].delta.fight.blows_landed;
        }
        assert_eq!(hits > 0, expected);
        assert!(hits < 100);
    }
}

#[test]
fn lethal_caps_existing_hp_and_cp_and_never_revives_a_corpse() {
    let mut r = FastRng::from_seed(42);
    let mut roll = |hp, cp| {
        roll_lethal(
            LethalDef::HalfKillChance(100.),
            76.,
            78.,
            60.,
            hp,
            2000.,
            cp,
            &mut r,
        )
    };
    assert_eq!(roll(1900., 700.).unwrap().hp_after, 1000.);
    let hurt = roll(250., 0.).unwrap();
    assert_eq!((hurt.hp_after, hurt.cp_after), (250., 0.));
    assert!(roll(0., 0.).is_none());
    assert!(roll(1., 0.).is_none());
    let low = (0..2000)
        .find_map(|_| {
            roll_lethal(
                LethalDef::SourceFormula,
                76.,
                78.,
                72.,
                1000.,
                2000.,
                0.,
                &mut r,
            )
        })
        .unwrap();
    assert_eq!((low.hp_after, low.cp_after), (1., 0.));
}
