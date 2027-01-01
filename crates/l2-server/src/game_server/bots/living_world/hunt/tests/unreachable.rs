use super::*;

#[test]
fn only_the_negative_final_answer_on_loaded_land_marks_a_solo_walk() {
    let mut l = team(&[0]);
    l.spots = build_spots(world());
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    let s = l
        .spots
        .iter()
        .find(|s| s.npc_level == 7. && s.habitat.ground.allows(&l.bots[0]))
        .unwrap();
    let origin = (s.x + 800, s.y, s.z);
    let goal = (s.x, s.y, s.z);
    let key = s.key.clone();
    let b = &mut l.bots[0];
    b.phase = "hot".into();
    (b.loc_x, b.loc_y, b.loc_z) = origin;
    let id = b.id;
    let (tx, rx) = std::sync::mpsc::channel();
    l.geodata_rx = Some(rx);
    l.last_tick_ms = 7000;
    let answer = |l: &mut LivingWorld, segment: bool, stale: bool, missing: bool| {
        let b = &mut l.bots[0];
        let s = l.hunt_index.saved(&l.spots, &key).unwrap();
        economy::travel_to_field(b, s, 7000);
        assert_eq!(bot_final_goal(b), goal);
        tx.send(GeodataResult {
            target: GeodataTarget::Bot { bot_id: id, goal },
            route: None,
            segment_to: segment.then_some((goal.0 + 400, goal.1, goal.2)),
            snap_epoch: b.geo_snap_epoch.wrapping_sub(u32::from(stale)),
            missing_regions: if missing { vec![(31, 31)] } else { vec![] },
        })
        .unwrap();
        l.drain_geodata_results();
    };
    answer(&mut l, false, false, false);
    assert_eq!(l.work.ground_unreachable, 0);
    for p in [goal, origin] {
        l.tick_geo_loaded.insert((
            l2_geodata_core::region_x_of(p.0),
            l2_geodata_core::region_y_of(p.1),
        ));
    }
    answer(&mut l, true, false, false);
    answer(&mut l, false, true, false);
    answer(&mut l, false, false, true);
    assert_eq!(l.work.ground_unreachable, 0);
    assert!(l.bots[0].errand.is_some());
    assert!(!l.bots[0].risk.avoids(&key));
    answer(&mut l, false, false, false);
    let b = &l.bots[0];
    assert!(b.risk.avoids(&key));
    assert_eq!(l.work.ground_unreachable, 1);
    assert_eq!((b.loc_x, b.loc_y, b.loc_z), origin);
    assert_eq!(b.activity, "hunting");
    assert!(b.errand.is_none());
    let data: serde_json::Value = serde_json::from_str(&bot_life_row(b, 7000).stats_json).unwrap();
    assert_eq!(data["spotMarks"][0]["reason"], "spot_unreachable");
    l.bots[0].risk.forget("arrived_town");
    assert!(!l.bots[0].risk.avoids(&key));
}
