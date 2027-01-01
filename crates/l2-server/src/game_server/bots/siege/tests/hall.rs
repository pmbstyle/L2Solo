use super::*;
use fight::Action;
use goals::Leg;

fn arrive(s: &mut WorldState) -> goals::Hall {
    let a = &mut s.sim.living.siege.armies[0];
    let (step, room) = a
        .march
        .legs
        .iter()
        .enumerate()
        .find_map(|(i, leg)| match leg {
            Leg::Seal(h) => Some((i, *h)),
            _ => None,
        })
        .expect("Gludio hall");
    a.departed = true;
    for m in &mut a.members {
        m.progress = step;
        m.gathered = true;
        m.cast = None;
    }
    room
}
fn ids(s: &WorldState) -> [i64; 3] {
    [0, 1, 2].map(|idx| s.sim.living.bots[idx].id)
}

#[test]
fn engraving_waits_twelve_seconds_for_the_medic_but_never_waits_for_a_dead_one() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 3, &[5, 16, 2]);
    assemble(&rt, &mut s, clan, now);
    let h = arrive(&mut s);
    let [lead, medic, helper] = ids(&s);
    shift(&mut s, lead, h.point);
    shift(&mut s, helper, h.point);
    shift(&mut s, medic, h.cover);
    assert!(fight::distance(h.cover, h.point) > 250.);
    for dt in [1000, 12000] {
        tick(&rt.world_data, &rt.store, &mut s, now + dt);
        let m = s.sim.living.siege.member(lead).unwrap();
        assert_eq!(m.action, Action::Wait);
        assert_eq!(m.seal_wait.unwrap().1, now + 1000);
    }
    tick(&rt.world_data, &rt.store, &mut s, now + 13000);
    assert!(matches!(
        s.sim.living.siege.member(lead).unwrap().action,
        Action::Seal(_)
    ));
    s.sim.living.siege.member_mut(lead).unwrap().seal_wait = None;
    // Make this a real casualty. A bare "dead" flag with a zero deadline
    // would trigger an immediate return from town before the next order.
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(1));
    let guard = s.npc_world.siege_runtime.guards[0].object_id.unwrap();
    lethal(&rt, &mut s, 1, guard, 24_000);
    assert!(s.sim.living.bots[1].respawn_at_ms > now + 14_000);
    tick(&rt.world_data, &rt.store, &mut s, now + 14000);
    assert!(matches!(
        s.sim.living.siege.member(lead).unwrap().action,
        Action::Seal(_)
    ));
}
#[test]
fn sweep_keeps_a_finisher_then_releases_the_clan_lord_and_ignores_the_teleport_room() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 3, &[5, 16, 2]);
    assemble(&rt, &mut s, clan, now);
    let h = arrive(&mut s);
    assert!(h.teleport.is_some());
    let [lead, medic, helper] = ids(&s);
    for id in [lead, medic, helper] {
        shift(&mut s, id, h.point)
    }
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(2));
    let [a, b] = [0, 1].map(|idx| s.npc_world.siege_runtime.guards[idx].object_id.unwrap());
    s.hot_world.set_position(
        a,
        h.point.0 as f32 + 60.,
        h.point.1 as f32,
        h.point.2 as f32,
    );
    let zone = rt
        .world_data
        .castle_services
        .castle(1)
        .unwrap()
        .mass_bounds
        .unwrap();
    s.hot_world.set_position(
        b,
        ((zone[0] + zone[3]) * 0.5) as f32,
        ((zone[1] + zone[4]) * 0.5) as f32,
        ((zone[2] + zone[5]) * 0.5) as f32,
    );
    tick(&rt.world_data, &rt.store, &mut s, now + 1000);
    for id in [lead, medic] {
        assert_eq!(s.sim.living.siege.member(id).unwrap().action, Action::Wait)
    }
    assert_eq!(s.sim.living.siege.target(helper), Some(a));
    castle::on_siege_npc_killed(&mut s, a, 2000);
    tick(&rt.world_data, &rt.store, &mut s, now + 2000);
    assert!(matches!(
        s.sim.living.siege.member(lead).unwrap().action,
        Action::Seal(_)
    ));
}

#[test]
fn returning_from_a_chase_advances_past_only_an_opened_gate_on_the_correct_floor() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 3, &[5, 16, 2]);
    assemble(&rt, &mut s, clan, now);
    let id = s.npc_world.siege_runtime.door_by_catalog_id[&19210005];
    let legs = &s.sim.living.siege.armies[0].march.legs;
    let i = legs
        .iter()
        .position(|leg| matches!(leg, Leg::Gate { door: 19210005, .. }))
        .unwrap();
    let inside = (-18089, 110361, -2560);
    assert_eq!(goals::passed(&s, legs, i - 2, inside), None);
    s.npc_world.siege_runtime.doors.get_mut(&id).unwrap().hp = 0;
    let legs = &s.sim.living.siege.armies[0].march.legs;
    assert_eq!(goals::passed(&s, legs, i - 2, inside), Some(i + 2));
    assert_eq!(
        goals::passed(&s, legs, i - 1, (-18139, 110263, -2560)),
        Some(i + 2)
    );
    assert_eq!(
        goals::passed(&s, legs, i - 1, (-18139, 110610, -2560)),
        None
    );
    assert_eq!(
        goals::passed(&s, legs, i - 1, (-18089, 110361, -2176)),
        None
    );
}

#[test]
fn wounded_archer_above_the_stairs_does_not_displace_a_reachable_guard_for_melee() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 3, &[5, 9, 2]);
    let mut bow = B.to_vec();
    bow[0] = 4828;
    equip(&rt.world_data, &mut s.sim.living.bots[1], &bow);
    assemble(&rt, &mut s, clan, now);
    let h = arrive(&mut s);
    let [_, archer, melee] = ids(&s);
    for id in [archer, melee] {
        shift(&mut s, id, h.point)
    }
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(2));
    let [a, b] = [0, 1].map(|idx| s.npc_world.siege_runtime.guards[idx].object_id.unwrap());
    let (x, y, z) = h.point;
    s.hot_world
        .set_position(a, x as f32 + 80., y as f32, z as f32 + 210.);
    s.hot_world
        .set_position(b, x as f32 + 250., y as f32, z as f32);
    assert!(s.hot_world.set_vitals(a, 1., 10_000., 0., 0., 0., 0.));
    assert!(screen::reach(&s.sim.living.bots[1], now as u64) > 225.);
    assert!(s.geodata.has_line_of_sight(h.point, (x + 80, y, z + 210)));
    let mut screen = screen::Screen::default();
    screen.collect(&s, &s.sim.living.siege.armies[0]);
    assert_eq!(screen.in_hall(&mut s, h, None, melee, now).1.unwrap().0, b);
    assert_eq!(screen.in_hall(&mut s, h, None, archer, now).1.unwrap().0, a);
}
