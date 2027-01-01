use super::super::fixtures::{CORPSE, hunter};
use super::*;
use crate::game_server::{
    bots::hunting_spots,
    teleport::tests::{setup_runtime, spawn_npc_in_world},
};

fn team(r: &GameRuntime, s: &mut WorldState, dx: i32) -> ([i64; 2], u32) {
    formation(r, s, [0, dx])
}

fn formation<const N: usize>(
    r: &GameRuntime,
    s: &mut WorldState,
    offsets: [i32; N],
) -> ([i64; N], u32) {
    let ids = std::array::from_fn(|i| hunter(r, s, offsets[i], 112 + i as u64));
    let a = ids[0];
    let l = &mut s.sim.living;
    let mob = r
        .world_data
        .npc_templates
        .values()
        .filter(|t| hunting_spots::huntable(t, "") && t.level >= l.bots[l.by_id[&a]].level - 12)
        .min_by_key(|t| (t.level, t.self_id))
        .unwrap()
        .self_id;
    for id in ids {
        let b = &mut l.bots[l.by_id[&id]];
        b.phase = "cold".into();
        b.mob_id = mob;
        b.spot_id = "open_field".into();
        b.buffs.review = u64::MAX;
        (b.spot_x, b.spot_y, b.spot_z) = CORPSE;
        b.merchant_title = None;
        b.party_id = None;
        b.clan_id = 0;
    }
    l.form_parties(N as u8);
    // Equal roles can now join by persona score. Keep the anchor and check
    // every slot, independent of the order in which we tick the followers.
    let party = l.hunting_party(a).unwrap();
    assert_eq!(party[0], a);
    assert_eq!(party.len(), N);
    assert!(ids.iter().all(|id| party.contains(id)));
    for id in ids {
        l.bots[l.by_id[&id]].phase = "hot".into();
    }
    (ids, mob)
}

fn tick(r: &GameRuntime, s: &mut WorldState, ids: &[i64], now: u64) {
    prepare(&r.world_data, s, ids, now);
    for &id in ids {
        tick_single_bot_pve(
            &r.world_data,
            &r.store,
            s,
            id,
            now,
            now,
            &mut Vec::new(),
            &mut BotPveBudget::unlimited(),
        );
    }
}

#[test]
fn follower_walks_back_then_the_leader_alone_searches_at_most_every_five_seconds() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let ([a, b], _) = team(&r, &mut s, 1600);
    tick(&r, &mut s, &[b, a], 1000);
    assert_eq!(s.sim.living.work.target_scans, 0);
    let x = s.hot_world.get_entity(b as u32).unwrap().x;
    assert!(x < 121600. && x > 121000., "first actual walk step {x}");
    for now in (1100..=16000).step_by(100) {
        tick(&r, &mut s, &[b, a], now);
    }
    let work = &s.sim.living.work;
    assert_eq!(work.regroups, 1);
    assert!((1..=3).contains(&work.field_searches));
    assert!(work.target_scans > 0 && work.target_scans <= 12);
    assert!(s.hot_world.get_entity(b as u32).unwrap().x < 120700.);
    assert_eq!(s.hot_world.get_entity(a as u32).unwrap().x, 120000.);
}

#[test]
fn leader_target_is_shared_and_an_attack_on_a_resting_follower_interrupts_recovery() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let ([a, b], mob) = team(&r, &mut s, 210);
    let target = spawn_npc_in_world(&r.world_data, &mut s, mob, 120800, 120000, -3000);
    tick(&r, &mut s, &[b, a], 1000);
    tick(&r, &mut s, &[b, a], 1100);
    let l = &s.sim.living;
    assert_eq!(l.work.target_scans, 1);
    assert_eq!(l.bot_visibility.pve[&a].target_npc_id, Some(target));
    assert_eq!(l.bot_visibility.pve[&b].target_npc_id, Some(target));
    assert_eq!(l.work.party_assists, 1);
    s.npc_world.npcs.get_mut(&target).unwrap().dead = true;
    let i = s.sim.living.by_id[&b];
    s.sim.living.bots[i].hp = 10.;
    let _ = s
        .hot_world
        .set_vitals(b as u32, 10., 1000., 100., 100., 0., 0.);
    // The two gladiators may already have started Focus Sonic on approach.
    // A shared rest must wait for each paid action to finish.
    let end = [a, b]
        .iter()
        .filter_map(|id| {
            s.sim.living.bot_visibility.pve[id]
                .pending_skill
                .map(|cast| cast.land_at_ms)
        })
        .max();
    let rest = if let Some(end) = end {
        let release = end.max(1300);
        tick(&r, &mut s, &[a, b], release);
        assert!(s.sim.living.work.focus_casts > 0);
        release + 100
    } else {
        1300
    };
    tick(&r, &mut s, &[a, b], rest);
    assert!(s.sim.living.bot_visibility.pve[&a].resting);
    assert!(s.sim.living.bot_visibility.pve[&b].resting);
    let danger = spawn_npc_in_world(&r.world_data, &mut s, mob, 120600, 120000, -3000);
    s.npc_world.npcs.get_mut(&danger).unwrap().combat = Some(npc_world::NpcCombatState {
        target_id: b as u32,
        combat_start_at_ms: rest,
        combat_active_at_ms: rest,
        swing_end_ms: rest + 1700,
        pending_hit: None,
        unreachable_since_ms: None,
    });
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&b)
        .unwrap()
        .last_attacker = Some(danger);
    tick(&r, &mut s, &[a, b], rest + 200);
    for id in [a, b] {
        let p = &s.sim.living.bot_visibility.pve[&id];
        assert!(!p.resting);
        assert_eq!(p.target_npc_id, Some(danger));
    }
}

#[test]
fn far_destination_is_a_walk_before_a_pull_and_is_not_retried_immediately() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let ([a, b], mob) = team(&r, &mut s, 0);
    let [lo, hi] = (-3000i16).to_le_bytes();
    s.geodata
        .register_test_region(
            l2_geodata_core::region_x_of(CORPSE.0),
            l2_geodata_core::region_y_of(CORPSE.1),
            vec![0; l2_geodata_core::L2J_REGION_BLOCKS],
            vec![0, lo, hi],
        )
        .unwrap();
    let target = spawn_npc_in_world(&r.world_data, &mut s, mob, 122800, 120000, -3000);
    tick(&r, &mut s, &[a, b], 1000);
    let l = &s.sim.living;
    assert_eq!(l.work.target_scans, 1);
    assert_eq!(l.work.wide_scans, 1);
    assert_eq!(l.work.field_searches, 1);
    assert_eq!(l.work.field_destinations, 1);
    assert_eq!(l.work.field_surfaces, 1);
    assert!(l.bot_visibility.pve[&a].target_npc_id.is_none());
    let x = s.hot_world.get_entity(a as u32).unwrap().x;
    assert!(x > 120000. && x < 120300., "first step {x}");
    for now in (1100..=20000).step_by(100) {
        tick(&r, &mut s, &[a, b], now);
        if s.sim.living.bot_visibility.pve[&a].target_npc_id.is_some() {
            break;
        }
    }
    assert_eq!(
        s.sim.living.bot_visibility.pve[&a].target_npc_id,
        Some(target)
    );
    assert_eq!(s.sim.living.work.field_searches, 1);
}

#[test]
fn the_same_creature_has_different_outcomes_for_a_single_pull_and_an_overwhelming_pack() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (ids, mob) = team(&r, &mut s, 0);
    prepare(&r.world_data, &mut s, &ids, 1000);
    let mut gate = safety::Gate::new(&r.world_data, &s, ids[0]).unwrap();
    let t = &r.world_data.npc_templates[&mob];
    let target = spawn_npc_in_world(&r.world_data, &mut s, mob, 120800, 120000, -3000);
    assert!(
        gate.accepts(&r.world_data, &s, target, &[target]),
        "ordinary {}",
        t.name
    );
    assert!(!gate.can_hunt(mob, 100));
    let mut ids_near = vec![target];
    for _ in 1..100 {
        let other = spawn_npc_in_world(&r.world_data, &mut s, mob, 120800, 120000, -3000);
        std::sync::Arc::make_mut(&mut s.npc_world.npcs.get_mut(&other).unwrap().template)
            .hostile = true;
        ids_near.push(other);
    }
    let mut next_scan = safety::Gate::new(&r.world_data, &s, ids[0]).unwrap();
    assert!(!next_scan.accepts(&r.world_data, &s, target, &ids_near));
}

#[test]
fn lone_hunter_roams_successfully_and_suspends_backoff_on_damage() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let ([a, b], mob) = team(&r, &mut s, 0);
    for id in [a, b] {
        let i = s.sim.living.by_id[&id];
        s.sim.living.bots[i].party_id = None;
    }
    let [lo, hi] = (-3000i16).to_le_bytes();
    s.geodata
        .register_test_region(
            l2_geodata_core::region_x_of(CORPSE.0),
            l2_geodata_core::region_y_of(CORPSE.1),
            vec![0; l2_geodata_core::L2J_REGION_BLOCKS],
            vec![0, lo, hi],
        )
        .unwrap();
    for now in (1000..=16000).step_by(100) {
        tick(&r, &mut s, &[a], now);
    }
    let l = &s.sim.living;
    assert!(l.bot_visibility.field_orders.is_empty());
    assert!(!l.bot_visibility.is_pve_active(a));
    assert!(l.work.target_scans <= 7);
    assert!(l.work.wide_scans <= l.work.target_scans);
    assert_eq!(l.work.wide_scans, l.work.field_searches);
    assert!((1..=3).contains(&l.work.field_searches));
    let far = spawn_npc_in_world(&r.world_data, &mut s, mob, 122800, 120000, -3000);
    for now in (16100..=23000).step_by(100) {
        tick(&r, &mut s, &[a], now);
        if s.sim.living.bot_visibility.is_pve_active(a) {
            break;
        }
    }
    assert!(s.sim.living.bot_visibility.is_pve_active(a));
    assert!(s.hot_world.get_entity(a as u32).unwrap().x > 120000.);
    assert_eq!(s.sim.living.work.field_destinations, 1);
    let near = spawn_npc_in_world(&r.world_data, &mut s, mob, 120500, 120000, -3000);
    let mut gate = safety::Gate::new(&r.world_data, &s, a).unwrap();
    assert!(gate.accepts(&r.world_data, &s, near, &[near, far]));
    assert!(!gate.can_hunt(mob, 100));
    s.npc_world.npcs.get_mut(&near).unwrap().combat = Some(npc_world::NpcCombatState {
        target_id: a as u32,
        combat_start_at_ms: 23000,
        combat_active_at_ms: 23000,
        swing_end_ms: 25000,
        pending_hit: None,
        unreachable_since_ms: None,
    });
    let p = s.sim.living.bot_visibility.pve.get_mut(&a).unwrap();
    p.last_attacker = Some(near);
    p.next_scan_ms = 30000;
    p.resting = true;
    tick(&r, &mut s, &[a], 23100);
    let p = &s.sim.living.bot_visibility.pve[&a];
    assert_eq!(p.target_npc_id, Some(near));
    assert!(!p.resting);
    assert!(!p.journey.as_ref().unwrap().moving());
    assert_eq!(s.sim.living.work.party_assists, 0);
}

#[test]
fn all_nine_including_the_last_slot_assist_after_one_search() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (ids, mob) = formation(&r, &mut s, [0, -20, 20, 40, -40, 60, -60, 80, -80]);
    let target = spawn_npc_in_world(&r.world_data, &mut s, mob, 120900, 120000, -3000);
    tick(&r, &mut s, &ids, 1000);
    tick(&r, &mut s, &ids, 1100);
    let l = &s.sim.living;
    assert_eq!(l.work.target_scans, 1);
    assert_eq!(l.work.party_assists, 8);
    for id in ids {
        assert_eq!(l.bot_visibility.pve[&id].target_npc_id, Some(target));
    }
}

#[test]
fn followers_split_on_the_run_and_abandon_a_blocked_flank() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let ([leader, a, b], _) = formation(&r, &mut s, [0, -600, -600]);
    let heading = (121000, 120000, -3000);
    s.sim.living.bot_visibility.pve.get_mut(&leader).unwrap().last_move_target = Some(heading);
    for now in (1000..=2500).step_by(100) {
        tick(&r, &mut s, &[b, a], now);
    }
    let pos = |id: i64| support::point(&s.hot_world.get_entity(id as u32).unwrap());
    assert!(pos(a).0 > 119400 && pos(b).0 > 119400);
    assert!((pos(a).1 - 120000) * (pos(b).1 - 120000) < 0);

    let mob = (121000, 120000, -3000);
    let order = s.sim.living.bot_visibility.field_orders[&a];
    let opening = super::super::formation::Opening::new(order, a, 42, 1000);
    s.sim.living.bot_visibility.pve.get_mut(&a).unwrap().opening = Some(opening);
    let attack = super::super::formation::approach;
    let far = attack(&mut s, a, CORPSE, mob, 500., false, 3000).unwrap();
    assert_ne!(far.1, CORPSE.1);
    assert!(attack(&mut s, a, (120600, 120000, -3000), mob, 500., true, 3100).is_none());
    assert!(s.sim.living.bot_visibility.pve[&a].opening.is_none());

    // Cold hunters can all become visible at the exact same coordinates
    // already in spell range. Split the stack without running to max range.
    let close = (120400, 120000, -3000);
    s.sim.living.bot_visibility.pve.get_mut(&a).unwrap().opening = Some(opening);
    let side = attack(&mut s, a, CORPSE, close, 500., true, 3200).unwrap();
    assert!((35.0..105.0).contains(&distance(side, CORPSE)));
    assert!(distance(side, close) < 400.);
    assert!(attack(&mut s, a, CORPSE, close, 500., true, 4400).is_none());

    // Reject all optional flank cells. The normal chase, not another
    // pathfinder or a blacklist entry, must decide how to reach the mob.
    let [lo, hi] = (-3000i16).to_le_bytes();
    s.geodata.register_test_region(
        l2_geodata_core::region_x_of(CORPSE.0),
        l2_geodata_core::region_y_of(CORPSE.1),
        vec![0; l2_geodata_core::L2J_REGION_BLOCKS],
        vec![0, lo, hi],
    ).unwrap();
    s.geodata.replace_ground_step_filter(Some(std::sync::Arc::new(|_, y, _, _| {
        (y - CORPSE.1).abs() <= 16
    })));
    s.sim.living.bot_visibility.pve.get_mut(&a).unwrap().opening = Some(opening);
    assert!(attack(&mut s, a, CORPSE, mob, 64., false, 4500).is_none());
    assert!(s.geodata.can_walk_straight(CORPSE, mob));
    assert!(s.sim.living.bot_visibility.pve[&a].opening.is_none());
}

#[test]
fn party_approach_separates_feet_and_staggers_same_class_hunters() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (ids, mob) = formation(&r, &mut s, [0; 9]);
    // No skills to disguise synchronized starts or overlapping melee stops.
    for id in ids {
        let l = &mut s.sim.living;
        l.bots[l.by_id[&id]].profile.as_mut().unwrap().tactics = Default::default();
    }
    let target = spawn_npc_in_world(&r.world_data, &mut s, mob, 120900, 120000, -3000);
    let _ = s.hot_world.set_vitals(target, 100000., 100000., 0., 0., 0., 0.);
    let mut starts = [0; 9];
    let mut attacks = [0; 9];
    let mut last = [CORPSE; 9];
    let mut lanes = [0; 9];
    for now in (1000..=14000).step_by(100) {
        tick(&r, &mut s, &ids, now);
        for (i, id) in ids.iter().enumerate() {
            let pos = support::point(&s.hot_world.get_entity(*id as u32).unwrap());
            let p = &s.sim.living.bot_visibility.pve[id];
            if starts[i] == 0 && pos != CORPSE { starts[i] = now; }
            if now == 4000 { lanes[i] = pos.1 - CORPSE.1; }
            assert!(distance(last[i], pos) < 50., "jump at {now}: {i} -> {pos:?}");
            if attacks[i] != 0 {
                assert_eq!(last[i], pos, "repositioned mid-fight");
            } else if p.next_action_ms > now && p.target_npc_id == Some(target) {
                attacks[i] = now;
            }
            last[i] = pos;
        }
    }
    let mut gap = f64::INFINITY;
    for (i, p) in last.iter().enumerate() {
        for q in &last[..i] { gap = gap.min(distance(*p, *q)); }
    }
    eprintln!("starts={starts:?} lanes={lanes:?} attacks={attacks:?} positions={last:?} minimum={gap}");
    assert!(!starts.contains(&0) && !attacks.contains(&0));
    assert!(starts.into_iter().collect::<std::collections::HashSet<_>>().len() >= 3);
    assert!(lanes.iter().min().unwrap() < &-40 && lanes.iter().max().unwrap() > &40);
    assert!(gap >= 24.);
    assert_eq!(s.sim.living.work.target_scans, 1);
}

#[test]
fn only_live_rewarded_members_share_a_kill_not_a_failed_attempt_or_distant_peer() {
    use crate::game_server::bots::living_world::Interaction;
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let ([a, b, c], mob) = formation(&r, &mut s, [0, 200, 3200]);
    let target = spawn_npc_in_world(&r.world_data, &mut s, mob, 120500, 120000, -3000);
    let hit = |s: &mut WorldState, damage: i32, at: u64| {
        rewards::apply_hit(
            &r.world_data,
            &r.store,
            s,
            a,
            target,
            damage,
            false,
            at,
            at,
            &mut vec![],
        )
    };
    assert!(!hit(&mut s, 1, 2000));
    assert_eq!(s.sim.living.work.hunt_memories, 0);
    assert!(hit(&mut s, 2_000_000, 3000));
    assert!(!hit(&mut s, 2_000_000, 4000));
    let l = &s.sim.living;
    assert_eq!(l.work.hunt_memories, 2);
    assert_eq!(l.work.shared_hunts, 1);
    assert_eq!(
        l.bots[l.by_id[&a]].last_interaction(b).unwrap().0,
        Interaction::HuntedTogether
    );
    assert_eq!(
        l.bots[l.by_id[&b]].last_interaction(a).unwrap().0,
        Interaction::HuntedTogether
    );
    assert!(l.bots[l.by_id[&c]].last_interaction(a).is_none());
    assert!(l.bots[l.by_id[&a]].last_interaction(c).is_none());
}

#[test]
fn mine_follower_stops_with_the_group_even_when_the_leaders_cell_cannot_be_reached() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/Geodata");
    if !dir.join("24_12.l2j").is_file() {
        return;
    }
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let ([a, b], _) = team(&r, &mut s, 0);
    s.geodata = crate::game_server::geodata::NativeGeodata::new(dir);
    let here = (142333, -171663, 352);
    let goal = (141993, -172608, 352);
    assert!(!s.geodata.can_walk_straight(here, goal));
    assert!(
        s.geodata
            .find_path_with_options(here, goal, PVE_FIND_PATH_MAX_NODES, 32., 96.)
            .is_none()
    );
    for (id, (x, y, z)) in [(a, goal), (b, here)] {
        s.hot_world
            .set_position(id as u32, x as f32, y as f32, z as f32);
        let l = &mut s.sim.living;
        let bot = &mut l.bots[l.by_id[&id]];
        (bot.loc_x, bot.loc_y, bot.loc_z) = (x, y, z);
    }
    let mut end = here;
    for now in (1000..=20000).step_by(100) {
        tick(&r, &mut s, &[b], now);
        let p = support::point(&s.hot_world.get_entity(b as u32).unwrap());
        assert!(distance(p, end) < 100., "no teleport from {end:?} to {p:?}");
        assert!(
            s.geodata.can_walk_straight(end, p),
            "crossed wall from {end:?} to {p:?}"
        );
        end = p;
        if distance(end, goal) <= 460. {
            break;
        }
    }
    assert!(distance(end, goal) <= 460., "stuck at {end:?}");
    assert_eq!(s.sim.living.work.hunt_route_failures, 0);
    assert_eq!(s.sim.living.work.regroups, 1);
}

mod grounds;
