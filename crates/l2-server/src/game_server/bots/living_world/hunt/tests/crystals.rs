use super::*;
use crate::persistence::ItemRecord;
use l2_cold_world_core::rng::SliceRng;

fn prepared() -> (LivingWorld, u32) {
    let w = world();
    let mut l = team(&[0, 0]);
    let npc = w
        .souls
        .sources
        .values()
        .filter(|s| s.cap == 10)
        .map(|s| s.npc)
        .min()
        .unwrap();
    for b in &mut l.bots {
        b.mob_id = npc;
        b.level = 45;
        b.mp = 1000.;
        b.max_mp = 1000.;
        b.extra_stats.insert("soulCrystalQuest".into(), json!(true));
        let item = |id, self_id, equipped, slot| ItemRecord {
            id,
            self_id,
            amount: 1,
            enchant: 0,
            equipped,
            slot,
            class1: 0,
            class2: 0,
            name: w.item_wire[&self_id].name.clone(),
        };
        let p = b.profile.as_mut().unwrap();
        p.kit.items.retain(|r| !matches!(r.slot, 7 | 14));
        p.kit.items.push(item(91, 72, true, 7));
        p.kit.items.push(item(92, 4640, false, 0));
        b.extra_stats
            .insert("soulCrystalGoal".into(), json!([91, "1005:2"]));
    }
    (l, npc)
}
fn target(npc: u32) -> Target {
    Target {
        npc,
        hp: 2500.,
        ..Default::default()
    }
}

#[test]
fn a_paid_mark_requires_half_health_mp_reserve_last_hit_and_the_same_object() {
    let (mut l, npc) = prepared();
    let w = world();
    let mut f = Fighter::new(&l.bots[0], 6000);
    let mut t = target(npc);
    t.hp = 2500.1;
    assert!(!soul::try_cast(w, &mut f, &mut t, 0));
    t.hp = 2500.;
    f.delta.mp = 275.;
    assert!(!soul::try_cast(w, &mut f, &mut t, 0));
    f.delta.mp = 276.;
    assert!(soul::try_cast(w, &mut f, &mut t, 0));
    assert_eq!(
        (f.delta.mp, f.clock.ready, f.delta.fight.skills),
        (250., 1200, 1)
    );
    assert_eq!(cooldown(&f.clock.reuse, 2096), 3000);
    assert!(!soul::try_cast(w, &mut f, &mut t, 1400));
    let mut rng = SliceRng::new(&[0.2, 0.95], 0.5);
    let mut other = Fighter::new(&l.bots[1], 6000);
    let saved = serde_json::to_string(&t).unwrap();
    let t: Target = serde_json::from_str(&saved).unwrap();
    soul::resolve(w, &mut other, &t, 1600, &mut rng);
    soul::resolve(w, &mut f, &t, 1199, &mut rng);
    assert_eq!(rng.used(), 0);
    l.bots[0]
        .profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .last_mut()
        .unwrap()
        .id = 93;
    let mut f = Fighter::new(&l.bots[0], 7000);
    soul::resolve(w, &mut f, &t, 1200, &mut rng);
    assert_eq!(rng.used(), 0);
    assert_eq!(f.delta.fight.soul_rolls, 0);
}

#[test]
fn a_second_kill_in_one_slice_uses_the_advanced_stage_and_a_break_stops_casts() {
    let (mut l, npc) = prepared();
    let w = world();
    let mut f = Fighter::new(&l.bots[0], 5000);
    let mut t = target(npc);
    let mut rng = SliceRng::new(&[0.21, 0.99], 0.5);
    assert!(soul::try_cast(w, &mut f, &mut t, 0));
    soul::resolve(w, &mut f, &t, 1200, &mut rng);
    assert_eq!(f.delta.fight.soul_growth, 1);
    let mut t = target(npc);
    assert!(!soul::try_cast(w, &mut f, &mut t, 2999));
    assert!(soul::try_cast(w, &mut f, &mut t, 3000));
    assert_eq!(t.marks[0].from, 4641);
    soul::resolve(w, &mut f, &t, 4200, &mut rng);
    assert_eq!(rng.used(), 2);
    assert_eq!(f.delta.fight.soul_breaks, 1);
    assert!(!soul::try_cast(w, &mut f, &mut target(npc), 6000));
    let expenses = f.delta.fight.expenses;
    let b = &mut l.bots[0];
    let original = b.profile.as_ref().unwrap().kit.items.clone();
    let mut first = expenses.clone();
    first.souls.truncate(1);
    b.spend_bag(expenses);
    b.finish_async_bag(first.clone());
    assert_eq!(b.spare(4663), 1);
    assert_eq!(b.bag.souls.len(), 1);
    let mut old = original;
    first.hide_reservations(&mut old);
    b.bag.hide_reservations(&mut old);
    assert_eq!(old.last().unwrap().self_id, 4663);
}

#[test]
fn target_unloaded_mid_cast_keeps_only_the_unspent_time_and_cannot_reroll() {
    let (mut l, npc) = prepared();
    l.bots.truncate(1);
    let bot = &mut l.bots[0];
    bot.hunt = Some(Box::new(Memory {
        target: Some(Box::new(Target {
            roster: hash64(bot.id as u64),
            npc,
            hp: 1.,
            ready: 5000,
            ..Default::default()
        })),
        ..Default::default()
    }));
    let job = Job::solo(0);
    let w = world();
    let run = |l: &LivingWorld, now| {
        job.resolve(&l.bots, w, now, &RateProfile::default(), 78)
            .pop()
            .unwrap()
            .1
    };
    let first = run(&l, 1700);
    assert_eq!(first.fight.soul_casts, 1);
    let memory = first.fight.memory.unwrap();
    assert_eq!(memory.target.as_ref().unwrap().marks[0].complete, 500);
    let encoded = serde_json::to_string(&memory).unwrap();
    l.bots[0].hunt = Some(serde_json::from_str(&encoded).unwrap());
    l.bots[0].last_resolved_ms = 1700;
    let second = run(&l, 2100);
    assert_eq!((second.fight.soul_casts, second.fight.soul_rolls), (0, 0));
    assert_eq!(
        second.fight.memory.unwrap().target.unwrap().marks[0].complete,
        100
    );
}
