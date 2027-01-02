use super::*;
#[test]
fn news_is_local_until_the_next_seller_visit_and_expires_with_the_hold() {
    let (_dir, _db, mut l) = scene(&[0, 0]);
    let spots = build_spots(data());
    let s = spots.iter().find(|v| v.habitat.field > 0).unwrap();
    let field = s.habitat.field;
    let mut holder = l.unit(data(), 1, NOW);
    holder.members.push(holder.members[0].clone());
    let map = &mut l.contests.holds;
    let listener = &mut l.bots[0];
    for _ in 0..4 {
        map.observe(field, 1.5, std::iter::once(&holder), &mut l.work);
    }
    map.heard(listener, &mut l.work);
    assert!(!map.repels(listener, s, 0));
    map.observe(field, 1.5, std::iter::once(&holder), &mut l.work);
    assert_eq!(l.work.spot_held, 1);
    assert!(!map.repels(listener, s, 0));
    map.heard(listener, &mut l.work);
    assert!(map.repels(listener, s, 0));
    assert!(!map.repels(listener, s, field));
    listener.party_id = Some("g".into());
    assert!(!map.repels(listener, s, 0));
    listener.party_id = None;
    map.clear_arrival(field, 0.81, &mut l.work);
    assert!(map.repels(listener, s, 0));
    map.clear_arrival(field, 0.8, &mut l.work);
    assert!(!map.repels(listener, s, 0));
    assert_eq!(l.work.spot_cleared, 1);
    for _ in 0..6 {
        map.observe(field, 2., std::iter::once(&holder), &mut l.work);
    }
    assert_eq!(l.work.spot_held, 2);
    assert!(!map.repels(listener, s, 0));
    map.heard(listener, &mut l.work);
    assert!(map.repels(listener, s, 0));
}
#[test]
fn ordinary_destination_is_not_a_command_and_party_uses_present_members() {
    let (_dir, _db, mut l) = scene(&[0, 0, 0]);
    l.bots[0].risk.step = 17;
    assert!(l.unit(data(), 0, NOW).holds.is_none());
    assert_eq!(l.contest_step(&l.bots[0]), 17);
    l.bots[0].risk.evacuating = true;
    assert_eq!(l.unit(data(), 0, NOW).holds.as_deref(), Some("evacuation"));
    l.bots[0]
        .extra_stats
        .insert("earning".into(), json!({"command":true}));
    assert_eq!(l.unit(data(), 0, NOW).holds.as_deref(), Some("commanded"));
    l.parties.push(SimParty {
        id: "g".into(),
        members: l.bots.iter().map(|b| b.id).collect(),
    });
    for b in &mut l.bots {
        b.party_id = Some("g".into());
    }
    l.index_parties();
    l.bots[0].level = 45;
    l.bots[1].level = 37;
    l.bots[2].dead = true;
    let unit = l.unit(data(), 0, NOW);
    assert_eq!(unit.level, 41.);
    assert_eq!(unit.size, 2.);
    assert!(unit.holds.is_none());
    assert_eq!(l.contest_step(&l.bots[0]), 0);
}
#[test]
fn a_crowd_may_force_a_solo_to_leave_even_when_pvp_is_disabled() {
    let (_dir, _db, mut l) = scene(&[0, 0, 0, 0, 0, 0, 0, 0]);
    let mut cfg = config(8);
    cfg.bot_population.cold_competition_pvp_enabled = false;
    let h = Habitat {
        field: 1,
        density: 1,
        species: 1,
        room: 1,
        production: 100.,
        ..Default::default()
    };
    for b in &mut l.bots {
        b.mob_id = 21;
    }
    let peers = [1, 2, 3, 4, 5, 6, 7];
    l.bots[0]
        .extra_stats
        .insert("earning".into(), json!({"command":true}));
    assert!(!l.meet(data(), 0, &peers, h.clone(), NOW, &cfg));
    assert_eq!(l.work.spot_avoidances, 0);
    l.bots[0].extra_stats.remove("earning");
    assert!(!l.meet(data(), 0, &peers, h, NOW, &cfg));
    assert_eq!(l.work.spot_avoidances, 1);
    assert!(l.bots[0].risk.avoids("same"));
    assert_eq!(l.work.feud_starts, 0);
    assert_eq!(l.work.spot_noted, 2);
    l.bots[1].phase = "hot".into();
    assert!(l.bots[1].standing_at_contest(data(), NOW));
    assert!(!l.bots[1].available_for_contest(data(), NOW));
}

#[test]
fn a_loss_marks_the_whole_room_and_one_real_departure_not_each_anchor() {
    let (_dir, _db, mut l) = scene(&[0, 0]);
    l.spots = build_spots(data());
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    let s = l
        .spots
        .iter()
        .find(|s| {
            s.npc_level > 35.
                && s.npc_level < 44.
                && l.hunt_index
                    .arrivals(&l.spots, &s.key)
                    .any(|other| other.npc_id != s.npc_id)
        })
        .unwrap();
    let (key, field) = (s.key.clone(), s.habitat.field);
    for b in &mut l.bots {
        sync_bot_spot_location(b, s, false);
    }
    l.bots[0].extra_stats.insert(
        "earning".into(),
        json!({"command":true,"by":2,"spotId":key,"at":NOW,"shots":true,"earning":41}),
    );
    l.lost_command(0, 1, NOW - 1);
    assert_eq!(l.bots[0].extra_stats["earning"]["command"], true);
    l.yield_ground(data(), 0, 1, NOW);
    let b = &l.bots[0];
    assert_eq!(l.work.spot_command_lost, 1);
    assert_eq!(l.work.spot_exits, 1);
    assert_eq!(l.work.spot_exit_waits, 0);
    assert_eq!(b.activity, "traveling");
    let held = &b.extra_stats["earning"];
    assert!(held.get("by").is_none() && held.get("command").is_none());
    assert_eq!(held["earning"], 41);
    assert_eq!(held["shots"], true);
    assert_ne!(
        l.hunt_index
            .saved(&l.spots, &b.spot_id)
            .unwrap()
            .habitat
            .field,
        field
    );
    assert!(
        l.hunt_index
            .arrivals(&l.spots, &key)
            .all(|x| !b.risk.permits(&l.hunt_index, &l.spots, b.level, x))
    );
    assert_eq!(l.contests.notice.len(), 1);
    l.publish_contests(&mut HashMap::new(), &HashMap::new(), false, &mut Vec::new());
    assert!(l.contests.notice.is_empty());
    assert_eq!(l.work.spot_command_told, 0);
}
#[test]
fn busy_group_waits_after_a_loss_and_keeps_the_current_encounter() {
    let (_dir, _db, mut l) = scene(&[0, 0]);
    l.spots = build_spots(data());
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.parties.push(SimParty {
        id: "g".into(),
        members: l.bots.iter().map(|b| b.id).collect(),
    });
    for b in &mut l.bots {
        b.party_id = Some("g".into());
    }
    l.index_parties();
    l.bots[1].kill_progress = 0.55;
    l.yield_ground(data(), 0, 0, NOW);
    assert_eq!(l.work.spot_exit_waits, 1);
    assert_eq!(l.work.spot_exits, 0);
    assert!(l.avoids_with_party(&l.bots[0], "same"));
    l.relocate_hunters(&[(0, true)], NOW + 1000);
    assert_eq!(l.bots[1].kill_progress, 0.55);
    assert!(l.bots.iter().all(|b| b.activity == "hunting"));
    l.bots[1].kill_progress = 0.;
    l.relocate_hunters(&[(0, true)], NOW + 2000);
    assert!(
        l.bots
            .iter()
            .all(|b| b.activity == "traveling" && b.spot_id == l.bots[0].spot_id)
    );
}
