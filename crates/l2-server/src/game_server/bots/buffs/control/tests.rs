use super::*;
use crate::game_server::bots::recovery::Periodic;
use crate::game_server::teleport::tests::setup_runtime;

fn harm(w: &LoadedWorldData, id: u32, from_npc: bool, at: u64) -> ActiveEffect {
    let def = if from_npc {
        w.npc_skill_def(id)
    } else {
        w.skill_def(id)
    }
    .unwrap();
    let lv = def.resolve_level_def(1).unwrap();
    let rule = resolve_rule(
        id as i32,
        1,
        &def.name,
        lv.power,
        def.buff.into(),
        def.spell,
        def.distance.into(),
    );
    let mut e =
        effects::landed_effect_from_rule(w, id, 1, &def.name, def.buff.into(), &rule, at).unwrap();
    e.source_id = 771;
    e
}

#[test]
fn npc_poison_keeps_its_original_rank_timer_and_final_tick_after_reopen() {
    let (_dir, runtime) = setup_runtime();
    let w = &runtime.world_data;
    let mut b = Book::default();
    let e = harm(w, 4320, true, 1000);
    assert_eq!(e.expires_at_ms, Some(31_000));
    assert!(b.receive_harm(e, true, 1000));
    assert_eq!(b.pulse_for(3999, 7, 100., 200., true).0, 0.);
    assert_eq!(b.pulse_for(4000, 7, 100., 200., true), (-12., 0., vec![]));
    let save = b.snapshot(4200).unwrap();
    let mut b = Book::restore(w, Some(&save), 4400, 0);
    assert_eq!(b.snapshot(4400).unwrap(), save);
    assert_eq!(b.active[0].expires_at_ms, Some(31_000));
    for n in 2..=10 {
        let due = 1000 + n * 3000;
        assert_eq!(b.pulse_for(due - 1, 7, 100., 200., true).0, 0.);
        assert_eq!(b.pulse_for(due, 7, 100., 200., true), (-12., 0., vec![]));
        assert_eq!(b.pulse_for(due, 7, 100., 200., true).0, 0.);
    }
    assert!(b.expire(31_000));
    assert!(!b.has_pulses());
    assert!(b.harm.is_none());
    let mut late = Book::restore(w, Some(&save), 25_000, 0);
    assert_eq!(late.pulse_for(25_000, 7, 30., 200., true).0, -12.);
    assert_eq!(late.pulse_for(28_000, 7, 2., 200., true).0, -1.);
    assert_eq!(late.pulse_for(31_000, 7, 1., 200., true).0, 0.);
    assert!(Book::restore(w, Some(&save), 31_000, 0).active.is_empty());
}

#[test]
fn sleep_wakes_independently_of_root_and_control_expires_before_the_next_sweep() {
    let (_dir, runtime) = setup_runtime();
    let w = &runtime.world_data;
    let mut b = Book::default();
    let mut root = harm(w, 1201, false, 100);
    root.expires_at_ms = Some(9100);
    assert!(b.receive_harm(root, false, 100));
    assert!(!b.can_move(101));
    assert!(b.can_attack(101) && b.can_cast(101, true));
    let sleep = harm(w, 4046, true, 1000);
    assert!(b.receive_harm(sleep, true, 1000));
    assert!(!b.can_attack(1001));
    assert!(b.wake());
    assert!(!b.wake());
    assert!(b.can_attack(1001));
    assert!(!b.can_move(1001));
    let save = b.snapshot(1200).unwrap();
    let mut copy = Book::restore(w, Some(&save), 500, 700);
    assert!(!copy.can_move(8399));
    assert!(copy.can_move(8400));
    assert!(copy.expire(8400));
    let mut mute = harm(w, 1064, false, 8500);
    mute.key = "mute".into();
    mute.category = "mental".into();
    mute.bool_stats = vec![("physicalMute".to_owned(), true)];
    assert!(copy.receive_harm(mute, false, 8500));
    assert!(copy.can_attack(8501) && copy.can_cast(8501, true));
    assert!(!copy.can_cast(8501, false));
    copy.on_death(8502);
    assert!(copy.can_cast(8502, false));
}

#[test]
fn unresolved_pull_clocks_survive_rewind_and_live_poison_replaces_only_its_own_key() {
    let (_dir, runtime) = setup_runtime();
    let w = &runtime.world_data;
    let mut b = Book::default();
    let mut carry = Carry {
        disabled: 700,
        rooted: 1200,
        silenced: 1400,
        ..Default::default()
    };
    for key in ["bleed", "poison"] {
        carry.dot.set(
            key,
            0,
            Periodic {
                at: 300,
                interval: 3000,
                remaining: 3,
                amount: 5.,
            },
        );
    }
    b.carry(carry, 10000);
    let saved = b.snapshot(10100).unwrap();
    let mut b = Book::restore(w, Some(&saved), 100, 10000);
    assert!(!b.can_attack(699) && b.can_attack(700));
    assert!(!b.can_move(1199) && b.can_move(1200));
    assert!(!b.can_cast(1399, true) && b.can_cast(1400, true));
    assert_eq!(b.pulse_for(300, 7, 99., 200., true).0, -10.);
    assert!(b.receive_harm(harm(w, 4320, true, 400), true, 400));
    assert_eq!(b.pulse_for(3300, 7, 99., 200., false).0, -5.);
    assert_eq!(b.pulse_for(3400, 7, 99., 200., false).0, -12.);
    let carry = b.take_carried(3500).unwrap();
    assert_eq!(carry.dot.next_at(), Some(2800));
    assert_eq!(b.pulse_for(6300, 7, 99., 200., false).0, 0.);
    b.on_death(6301);
    assert!(b.snapshot(6301).is_none());
}
