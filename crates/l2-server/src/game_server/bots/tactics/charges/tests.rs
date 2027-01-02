use super::*;
use crate::game_server::{
    bots::{living_world::make_bot_with_class, tactics::Aim},
    teleport::tests::setup_runtime,
};
#[test]
fn the_first_charge_sets_the_deadline_and_a_spender_uses_the_full_starting_stack() {
    let gain = Flow {
        gain: 1,
        cap: 3,
        focus: true,
        ..Default::default()
    };
    let spend = Flow {
        need: 2,
        ..Default::default()
    };
    let mut s = Stack::default();
    assert_eq!(spend.resolve(&mut s, 10), None);
    for at in [20, 310, 460, 850] {
        assert_eq!(gain.resolve(&mut s, at), Some(1.));
    }
    assert_eq!(s.current(600_019), 3);
    assert_eq!(s.current(600_020), 0);
    let mut through: Stack =
        serde_json::from_str(&serde_json::to_string(&s.remaining(1000)).unwrap()).unwrap();
    assert_eq!(through.current(599_019), 3);
    through = through.remaining(599_000).absolute(5_000_000);
    assert_eq!(through.current(5_000_019), 3);
    assert_eq!(through.current(5_000_020), 0);
    assert_eq!(
        spend.resolve(&mut s, 900),
        Some(charge_damage_multiplier(3))
    );
    assert_eq!(s.current(900), 1);
    assert_eq!(spend.resolve(&mut s, 901), None);
    assert_eq!(scale(100., spend.factor(3)), 140.);
    assert_eq!(gain.resolve(&mut s, 600_020), Some(1.));
    assert_eq!(s.current(1_200_019), 1);
}

#[test]
fn a_real_fighter_can_only_plan_focus_when_its_learned_spender_is_worth_the_whole_cost() {
    let (_dir, rt) = setup_runtime();
    for (job, focus_id, harm_id) in [(2, 8, 6), (48, 50, 54)] {
        let b = make_bot_with_class(
            &rt.world_data,
            &[],
            &rt.store,
            100 + job as u64,
            "human",
            7,
            Some(64),
            1000,
            78,
            Some(job),
            None,
            None,
        )
        .unwrap();
        let p = b.profile.as_ref().unwrap();
        let k = &p.tactics;
        let prep = k.focus.as_ref().unwrap_or_else(|| {
            panic!(
                "class {job} gear {:?} attacks {:?} missing focus",
                p.weapon,
                k.attacks
                    .iter()
                    .map(|a| a.skill.skill_id)
                    .collect::<Vec<_>>()
            )
        });
        assert_eq!(prep.skill.skill_id, focus_id);
        assert!(prep.skill.mp_cost > 0. && prep.conditions.flow.cap > 0);
        let spender = k
            .attacks
            .iter()
            .find(|a| a.skill.skill_id == harm_id)
            .unwrap();
        let pick = |charges, mp, focus_ready| {
            k.choose_attack(
                &b,
                b.hp,
                mp,
                p.stats.p_atk,
                false,
                |id| id == harm_id || (focus_ready && id == focus_id),
                Aim {
                    charges,
                    pvp: true,
                    ..Default::default()
                },
            )
            .map(|a| a.skill.skill_id)
        };
        assert_eq!(pick(0, b.max_mp, true), Some(focus_id));
        assert_eq!(pick(0, b.max_mp, false), None);
        assert_eq!(pick(0, spender.skill.mp_cost, true), None);
        assert_eq!(pick(1, b.max_mp, false), Some(harm_id));
        assert_eq!(pick(1, spender.skill.mp_cost - 1., true), None);
    }
}
