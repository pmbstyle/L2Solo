use super::*;
use crate::game_server::bots::{profile, servitors::Life};

pub(super) fn owner(class_id: u32) -> LivingWorld {
    let mut living = team(&[10]);
    let b = &mut living.bots[0];
    b.level = 58;
    b.class_id = class_id;
    b.role = "mage".into();
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills = vec![
        (1111, 2, false),
        (1276, 1, false),
        (1127, 3, false),
        (1129, 1, false),
        (1154, 1, false),
        (13, 1, false),
        (299, 1, false),
        (22, 1, false),
        (1331, 1, true),
    ];
    profile::refresh(b, world(), kit, &[], true);
    b.mp = b.max_mp;
    b.hp = b.max_hp;
    living
}

#[test]
fn learned_spells_obey_class_corpse_mana_and_reuse() {
    for (class, corpse, ids) in [(14, false, [1276, 1111]), (13, true, [1154, 1129])] {
        let living = owner(class);
        let b = &living.bots[0];
        let kit = b
            .profile
            .as_ref()
            .unwrap()
            .tactics
            .servitors
            .as_deref()
            .unwrap();
        assert_eq!(kit.corpse, corpse);
        assert_eq!(kit.calls.iter().map(|c| c.id).collect::<Vec<_>>(), ids);
        assert_eq!(kit.choose(false, b.hp, b.mp, |_| true).unwrap().id, ids[0]);
        assert_eq!(
            kit.choose(false, b.hp, b.mp, |id| id != ids[0]).unwrap().id,
            ids[1]
        );
        assert!(kit.choose(false, b.hp, 0., |_| true).is_none());
        assert!(kit.choose(false, b.hp, b.mp, |_| false).is_none());
        assert_eq!(kit.choose(true, b.hp, b.mp, |_| true).unwrap().id, 1127);
    }
    assert!(
        owner(2).bots[0]
            .profile
            .as_ref()
            .unwrap()
            .tactics
            .servitors
            .is_none()
    );
}

#[test]
fn paid_windup_and_partial_lifetime_ticks_survive_checkpoint_and_clock_rewind() {
    let mut l = owner(14);
    let b = &mut l.bots[0];
    let spell = b
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .servitors
        .as_ref()
        .unwrap()
        .calls[0];
    let mut pet = Life::begin(world(), spell, 5000).unwrap();
    let release = pet.arrives;
    assert!(!pet.active(release - 1));
    pet.hp /= 2.;
    let mut reference = pet.clone();
    assert!(reference.elapse(world(), release + 1001, false));
    b.servitor = Some(pet);
    let json: Value = serde_json::from_str(&bot_life_row(b, 5001).stats_json).unwrap();
    let saved = Some(json["nativeServitor"].clone());
    assert!(Life::restore(saved.clone(), world(), 0, true).is_none());
    let mut resumed = Life::restore(saved, world(), 4000, false).unwrap();
    assert_eq!(resumed.arrives, release - 4000);
    for delta in [0, 33, 59, 102, 555, 768, 1001] {
        assert!(resumed.elapse(world(), release - 4000 + delta, false));
    }
    assert_eq!(
        (resumed.left, resumed.fraction),
        (reference.left, reference.fraction)
    );
    assert!((reference.hp - resumed.hp).abs() < 0.00001);
    assert!(!resumed.elapse(world(), release + 5_000_000, true));
}

fn run(l: &LivingWorld, now: i64) -> BotDelta {
    Job::solo(0)
        .resolve(&l.bots, world(), now, &RateProfile::default(), 78)
        .pop()
        .unwrap()
        .1
}

#[test]
fn summoned_once_tanks_and_attacks_across_an_interrupted_cast() {
    let mut l = owner(14);
    let full = run(&l, 31000);
    let half = run(&l, 1750);
    let b = &mut l.bots[0];
    assert_eq!(half.fight.pets.calls, 1);
    assert_eq!(half.fight.pets.hits, 0);
    assert!(half.mp < b.mp);
    assert!(half.fight.expenses.edits.is_empty());
    b.servitor = half.fight.pets.pet;
    b.hunt = half.fight.memory;
    b.hp = half.hp;
    b.mp = half.mp;
    b.last_resolved_ms = half.last_resolved_ms;
    let other = run(&l, 31000);
    assert_eq!(other.fight.pets.calls, 0);
    assert!(other.fight.pets.hits > 1);
    assert!(other.fight.pets.tanked > 0);
    assert_eq!(full.fight.pets.hits, other.fight.pets.hits);
    assert_eq!(full.fight.pets.tanked, other.fight.pets.tanked);
    assert_eq!(full.fight.hits, other.fight.hits);
    assert_eq!(full.progress, other.progress);
    assert!((full.mp - other.mp).abs() < 0.001);
}
#[test]
fn heal_lands_only_after_windup_cannot_revive_and_necro_needs_a_fresh_corpse() {
    let l = owner(13);
    let b = &l.bots[0];
    let mut f = Fighter::new(b, 31000);
    assert_eq!(f.tend(world(), 0, true), None);
    f.clock.corpse_until = 100;
    assert_eq!(f.tend(world(), 100, true), None);
    f.clock.corpse_until = 15_000;
    let done = f.tend(world(), 101, true).unwrap();
    assert_eq!(f.clock.corpse_until, 0);
    let p = f.delta.fight.pets.pet.as_mut().unwrap();
    p.hp = 1.;
    f.age_pet(world(), done, false);
    let after = f.tend(world(), done, true).unwrap();
    let pet = f.delta.fight.pets.pet.as_ref().unwrap();
    assert!(pet.heal > 0.);
    assert!(pet.hp < 2.);
    f.age_pet(world(), after - 1, true);
    let before = f.delta.fight.pets.pet.as_ref().unwrap().hp;
    f.age_pet(world(), after, true);
    assert!(f.delta.fight.pets.pet.as_ref().unwrap().hp > before + 1.);
    f.wound_pet(1_000_000., 0);
    f.age_pet(world(), after + 30_000, false);
    assert!(f.delta.fight.pets.pet.is_none());
    assert_eq!(f.delta.fight.pets.deaths, 1);
    assert_eq!(f.tend(world(), after, true), None);
}

#[test]
fn intermission_buffs_pay_one_cast_keep_release_and_never_take_a_combat_turn() {
    let mut l = owner(14);
    let b = &mut l.bots[0];
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills.push((1140, 1, false));
    profile::refresh(b, world(), kit, &[], true);
    let mut f = Fighter::new(b, 31000);
    let summon = f.prepare_pet(world(), 0).unwrap();
    f.age_pet(world(), summon, false);
    assert_eq!(f.tend(world(), summon, true), None);
    let initial = f.delta.mp;
    let release = f.prepare_pet(world(), summon).unwrap();
    assert!(release > summon && f.delta.mp < initial);
    let after = f.delta.mp;
    assert_eq!(f.prepare_pet(world(), release - 1), Some(release));
    assert_eq!(f.delta.mp, after);
    let p = f.delta.fight.pets.pet.as_ref().unwrap();
    assert_eq!(p.enchantments.len(), 1);
    assert_eq!(p.enchantments[0].release, release + f.epoch);
    let saved = serde_json::to_value(p).unwrap();
    let restored = Life::restore(Some(saved), world(), 0, false).unwrap();
    assert_eq!(restored.enchantments[0].release, p.enchantments[0].release);
    f.age_pet(world(), release, false);
    assert_eq!(f.prepare_pet(world(), release), None);
    assert_eq!(f.delta.fight.pets.buffs, 1);
    assert_eq!(f.delta.mp, after);
}
