use super::*;
fn dungeon(l: &mut LivingWorld) {
    l.spots = build_spots(world());
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    let catacomb = l
        .spots
        .iter()
        .find(|s| s.key.contains(":catacomb_") || s.key.contains(":necropolis_"))
        .or_else(|| {
            l.spots
                .iter()
                .find(|s| !s.habitat.ground.allows(&l.bots[0]) && s.npc_level > 30.)
        })
        .unwrap();
    let b = &mut l.bots[0];
    sync_bot_spot_location(b, catacomb, true);
    b.next_resolve_ms = 5000;
    assert!(!b.ground.allows(b));
}

#[test]
fn unfit_solo_leaves_the_dungeon_once_without_paying_for_a_kill_in_transit() {
    let mut l = team(&[0]);
    dungeon(&mut l);
    let b = &l.bots[0];
    let from = (b.loc_x, b.loc_y, b.loc_z);
    let original = b.spot_id.clone();
    l.resolve_hunts(world(), &SimulationConfig::default(), 6000, false);
    let b = &l.bots[0];
    assert_eq!(l.work.ground_evacuations, 1);
    assert_eq!(b.activity, "traveling");
    assert_ne!(b.spot_id, original);
    assert!(b.risk.evacuating);
    assert!(b.ground.allows(b));
    assert_eq!((b.loc_x, b.loc_y, b.loc_z), from);
    l.resolve_hunts(world(), &SimulationConfig::default(), 12000, false);
    assert_eq!(l.work.ground_evacuations, 1);
    assert_eq!(l.work.npc_kills, 0);
}

#[test]
fn an_empty_map_never_pays_for_waiting_and_does_not_interrupt_a_fight() {
    let mut l = team(&[0]);
    dungeon(&mut l);
    let spot = l.bots[0].spot_id.clone();
    l.hunt_index = Default::default();
    l.spots.clear();
    let cfg = SimulationConfig::default();
    for i in 1..=3 {
        let now = i * 60000;
        l.resolve_hunts(world(), &cfg, now, false);
        let b = &l.bots[0];
        assert_eq!(b.spot_id, spot);
        assert_eq!(b.last_resolved_ms, now);
        assert_eq!(b.kill_progress, 0.);
        assert!(b.next_resolve_ms > now);
    }
    assert_eq!(l.work.ground_waits, 3);
    assert_eq!(l.work.npc_kills, 0);

    let mut running = team(&[0]);
    running.bots[0].mob_max_hp = 1.0e8;
    running.bots[0].next_resolve_ms = 1100;
    running.resolve_hunts(world(), &cfg, 1100, false);
    let old = running.bots[0].spot_id.clone();
    let member = &mut running.bots[0];
    member.ground = l.bots[0].ground;
    assert!(!member.ground.allows(member));
    member.kill_progress = 0.25;
    member.next_resolve_ms = 6000;
    running.resolve_hunts(world(), &cfg, 6000, false);
    assert_eq!(running.bots[0].spot_id, old);
    assert_eq!(running.work.ground_waits, 0);
    assert_eq!(running.work.ground_evacuations, 0);
}
