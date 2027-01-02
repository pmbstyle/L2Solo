use super::*;
#[test]
fn a_visible_hunter_starts_a_walk_before_scanning_another_room() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let ([a, b], _) = team(&r, &mut s, 0);
    let l = &mut s.sim.living;
    for id in [a, b] {
        l.bots[l.by_id[&id]].party_id = None;
    }
    l.spots = hunting_spots::build_spots(&r.world_data);
    l.hunt_index = hunting_spots::HuntingSpots::build(&l.spots, 78);
    let i = l.by_id[&a];
    let bot = &mut l.bots[i];
    let room = l
        .spots
        .iter()
        .find(|s| s.npc_level >= 50. && !s.habitat.ground.allows(bot))
        .unwrap();
    bot.ground = room.habitat.ground;
    bot.spot_id = room.key.clone();
    let loc = (bot.loc_x, bot.loc_y, bot.loc_z);
    for now in (1000..=3000).step_by(100) {
        tick(&r, &mut s, &[a], now);
        if s.sim.living.bots[i].activity == "traveling" {
            break;
        }
    }
    let l = &s.sim.living;
    assert_eq!(l.bots[i].activity, "traveling");
    assert!(l.bots[i].errand.is_some());
    assert!(l.bots[i].ground.allows(&l.bots[i]));
    assert_eq!((l.bots[i].loc_x, l.bots[i].loc_y, l.bots[i].loc_z), loc);
    assert_eq!(l.work.target_scans, 0);
    assert!(!l.bot_visibility.is_pve_active(a));
}
