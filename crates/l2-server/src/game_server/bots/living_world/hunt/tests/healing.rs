use super::*;
use crate::game_server::bots::{
    profile,
    tactics::{
        Tactics,
        healing::{Pace, Patient},
    },
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reference {
    class_id: u32,
    level: i32,
    learned: Vec<(i32, i32)>,
    mana: bool,
    decisions: Vec<[i64; 10]>,
}

#[test]
fn every_js_self_healer_chooses_the_same_combat_gap_and_rest_spells() {
    let kits: Vec<Reference> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-heals.json"
    )))
    .unwrap();
    let mut l = team(&[10]);
    let b = &mut l.bots[0];
    let mut count = 0;
    let mut bad = Vec::new();
    for kit in kits {
        b.class_id = kit.class_id;
        b.level = kit.level;
        let mut p = b.profile.take().unwrap();
        p.kit.skills = kit.learned.iter().map(|&(id, r)| (id, r, false)).collect();
        p.tactics = Tactics::compile(world(), b, &p.kit, 300, 345, 20, 30);
        p.gain_hp = 1.1;
        let seated = l2_stat_core::regen_state_multiplier(true, false);
        p.hp_regen = 4. / seated;
        p.mp_regen = 6. / seated;
        for case in kit.decisions {
            let [hp, mp, mob, at, healed, delay, combat, gap, sitting, wait] = case;
            let actor = Patient {
                profile: &p,
                hp: hp as f64,
                mp: mp as f64,
                max_hp: 2400.,
                max_mp: 900.,
            };
            let mut start = Pace::new(0, 2400., 9000.);
            start.healed = healed as f64;
            let hit = actor.fight(start, at, mob as f64, |_| Some(delay));
            let ready = actor.between(false, |_| Some(delay));
            let rest = actor.between(true, |_| Some(delay));
            let got = [
                hit.map_or(0, |h| h.id as i64),
                ready.map_or(0, |v| v.0.id as i64),
                rest.map_or(0, |v| v.0.id as i64),
                rest.map_or(0, |v| v.1),
            ];
            if got != [combat, gap, sitting, wait] || p.tactics.sits_for_mana(false) != kit.mana {
                bad.push((
                    kit.class_id,
                    case,
                    got,
                    kit.mana,
                    p.tactics.sits_for_mana(false),
                ));
            }
            count += 1;
        }
        b.profile = Some(p);
    }
    assert_eq!(count, 868);
    assert!(
        bad.is_empty(),
        "{} different actions: {:?}",
        bad.len(),
        &bad[..bad.len().min(8)]
    );
}

fn alone(skill: i32, rank: i32) -> LivingWorld {
    let mut l = team_at_level(&[10], 60);
    let b = &mut l.bots[0];
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills = vec![(skill, rank, false)];
    kit.items.retain(|i| i.equipped);
    profile::refresh(b, world(), kit, &[], true);
    b.hp = b.max_hp * 0.28;
    b.mp = b.max_mp;
    l
}

#[test]
fn between_pulls_the_owner_stands_until_an_affordable_heal_then_pays_once_across_reload() {
    let mut l = alone(1011, 6);
    let b = &mut l.bots[0];
    let heal = b.profile.as_ref().unwrap().tactics.restores[0];
    let old = b.mp;
    let mut f = Fighter::new(b, 6100);
    set_cooldown(&mut f.clock.reuse, heal.id, 300);
    assert_eq!(f.recover_before_pull(0, false), None);
    assert_eq!(f.recover_before_pull(0, true), Some(300));
    assert_eq!(f.delta.mp, old);
    b.hunt = Some(f.clock);
    let first = Job::solo(0)
        .resolve(&l.bots, world(), 1301, &RateProfile::default(), 78)
        .pop()
        .unwrap()
        .1;
    assert_eq!(first.fight.between_heals, 1);
    assert_eq!(first.fight.incoming, 0);
    assert!((old - first.mp - heal.cost).abs() < 0.05);
    let paid = first.fight.memory.unwrap();
    assert!(paid.ready > 0);
    assert_eq!(paid.cast.unwrap().id, heal.id);
    let b = &mut l.bots[0];
    b.hp = first.hp;
    b.mp = first.mp;
    b.last_resolved_ms = 1301;
    b.hunt = Some(serde_json::from_slice(&serde_json::to_vec(&paid).unwrap()).unwrap());
    let release = 1301 + paid.ready;
    let before = Job::solo(0)
        .resolve(&l.bots, world(), release, &RateProfile::default(), 78)
        .pop()
        .unwrap()
        .1;
    let after = Job::solo(0)
        .resolve(&l.bots, world(), release + 1, &RateProfile::default(), 78)
        .pop()
        .unwrap()
        .1;
    assert!((after.hp - before.hp - heal.power).abs() < 0.05);
    assert_eq!(after.fight.between_heals, 0);
    assert!(after.mp >= first.mp);
}

#[test]
fn survival_forecast_respects_paid_healing_mute_and_the_cost_of_sacrificing_hp() {
    let l = alone(1011, 6);
    let mut f = Fighter::new(&l.bots[0], 6000);
    let mut t = Target {
        hp: 1500.,
        ..Default::default()
    };
    assert!(f.self_heal(&mut t, 0).is_none());
    f.delta.hp -= 10.;
    t.hp = 1499.;
    // A quick hit would erase the entire heal during casting. The same
    // loss spread over five seconds warrants a sustainable recovery.
    assert!(f.self_heal(&mut t, 10).is_none());
    assert!(
        f.self_heal(&mut t, 5000).is_some(),
        "{:?}, {} / {}, {}",
        f.p.tactics.restores,
        f.delta.hp,
        f.delta.max_hp,
        f.delta.mp
    );
    f.clock.silenced = 5200;
    assert!(f.self_heal(&mut t, 5100).is_none());
    assert!(f.recover_before_pull(5100, true).is_none());
    t.hp = 1.;
    assert!(f.self_heal(&mut t, 5200).is_none());
    let s = alone(69, 1);
    let b = &s.bots[0];
    let mut paid = Fighter::new(b, 6000);
    assert!(
        paid.p
            .tactics
            .restores
            .iter()
            .any(|h| h.id == 69 && h.hp_cost > 0.)
    );
    assert!(!paid.p.tactics.heals_solo);
    assert!(paid.recover_before_pull(0, true).is_none());
}
