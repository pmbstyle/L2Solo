use super::super::threat::{
    self as rule,
    Focus::{Stand, Strike},
};
use super::*;
use l2_cold_world_core::rng::FnRng;

#[test]
fn tank_controls_the_pull_then_the_first_maximum_and_finally_a_random_living_member() {
    let mut l = team(&[10, 0, 0, 0]);
    for (b, role) in l.bots.iter_mut().zip(["mage", "tank", "tank", "healer"]) {
        b.role = role.into();
    }
    let mut f: Vec<_> = l.bots.iter().map(|b| Fighter::new(b, 6000)).collect();
    let mut fixed = FnRng(|| panic!("no random draw while held"));
    f[0].clock.hate = 500.;
    f[3].clock.hate = 500.;
    assert_eq!(rule::focus(&mut f, 0, &mut fixed), Some(Strike(1, None)));
    f[1].delta.hp = 0.;
    assert_eq!(rule::focus(&mut f, 0, &mut fixed), Some(Strike(2, None)));
    f[2].delta.hp = 0.;
    assert_eq!(rule::focus(&mut f, 0, &mut fixed), Some(Strike(0, None)));
    f[3].clock.hate += 1.;
    assert_eq!(rule::focus(&mut f, 0, &mut fixed), Some(Strike(3, None)));
    f[0].clock.hate = 0.;
    f[3].clock.hate = 0.;
    assert_eq!(
        rule::focus(&mut f, 0, &mut FnRng(|| 0.59)),
        Some(Strike(3, None))
    );
    assert_eq!(f[3].clock.hate, 1.);
    assert_eq!(rule::focus(&mut f, 0, &mut fixed), Some(Strike(3, None)));
}

#[test]
fn ticks_build_only_the_casters_hate_and_cannot_claim_the_last_hp() {
    let mut l = team(&[10, 10]);
    for b in &mut l.bots {
        b.role = "mage".into();
    }
    let mut f: Vec<_> = l.bots.iter().map(|b| Fighter::new(b, 6000)).collect();
    let mut t = Target {
        hp: 71.,
        ..Default::default()
    };
    for (i, key) in ["poison", "bleed"].iter().enumerate() {
        t.dots.set(
            key,
            l.bots[i].id,
            Periodic {
                at: 3000,
                amount: 45.,
                interval: 3000,
                remaining: 2,
            },
        );
    }
    rule::tick_dots(&mut t, &mut f, 2999);
    assert_eq!(t.hp, 71.);
    rule::tick_dots(&mut t, &mut f, 3000);
    rule::tick_dots(&mut t, &mut f, 6000);
    assert_eq!(t.hp, 1.);
    assert_eq!((f[0].clock.hate, f[1].clock.hate), (45., 25.));
    assert_eq!(
        rule::focus(&mut f, 6000, &mut FnRng(|| 0.)),
        Some(Strike(0, None))
    );
}

#[test]
fn a_summon_can_tank_only_for_a_lone_owner_and_takes_the_positive_tie() {
    use crate::game_server::bots::servitors::Life;
    let l = super::servitors::owner(14);
    let b = &l.bots[0];
    let side = team(&[0]);
    let mut f = [Fighter::new(b, 6000), Fighter::new(&side.bots[0], 6000)];
    let call = f[0].p.tactics.servitors.as_ref().unwrap().calls[0];
    let mut p = Life::begin(world(), call, 1000).unwrap();
    p.arrives = 1000;
    p.ready = 2000;
    p.hate = 50.;
    let npc = p.npc;
    f[0].delta.fight.pets.pet = Some(p);
    f[0].clock.hate = 50.;
    f[1].clock.hate = 60.;
    let mut fixed = FnRng(|| 0.);
    assert_eq!(rule::focus(&mut f, 0, &mut fixed), Some(Strike(1, None)));
    f[1].delta.hp = 0.;
    assert_eq!(
        rule::focus(&mut f, 0, &mut fixed),
        Some(Strike(0, Some(npc)))
    );
    f[0].clock.hate = 51.;
    assert_eq!(rule::focus(&mut f, 0, &mut fixed), Some(Strike(0, None)));
    f[0].clock.hate = 0.;
    f[0].clock.ready = 700;
    f[0].delta.fight.pets.pet.as_mut().unwrap().hate = 0.;
    assert_eq!(rule::focus(&mut f, 0, &mut fixed), Some(Stand(700)));
}
