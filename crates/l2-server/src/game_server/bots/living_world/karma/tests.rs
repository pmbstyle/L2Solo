use super::*;
use crate::game_server::{GameRuntime, bots, clan::tests::setup_clan_runtime};

fn red(rt: &GameRuntime) -> BotState {
    let mut b = make_bot_with_class(
        &rt.world_data,
        &[],
        &rt.store,
        41,
        "human",
        41,
        Some(44),
        1_000,
        78,
        Some(2),
        None,
        None,
    )
    .unwrap();
    b.phase = "cold".into();
    b.activity = "hunting".into();
    b.errand = None;
    b.merchant_title = None;
    b.karma = 800;
    b.extra_stats
        .insert("nativeTally".into(), serde_json::json!([4, 2]));
    b
}

#[test]
fn visible_credit_updates_the_actor_without_losing_the_tally_on_restart() {
    let (_d, rt) = setup_clan_runtime("visible-wash");
    let mut s = rt.state.lock().unwrap();
    s.sim.config.bot_population.enabled = true;
    s.sim.config.bot_population.max_bots = 1;
    s.sim.config.bot_population.max_playing_population = 1;
    let mut b = red(&rt);
    b.phase = "hot".into();
    let id = b.id;
    let view = bots::bot_visibility::build_bot_view_no_store(&b, &rt.world_data);
    let l = &mut s.sim.living;
    l.initialized = true;
    l.add_bot(b);
    l.bot_visibility.insert_test_tracked(id);
    l.bot_visibility.insert_test_view(id, view);
    assert_eq!(bots::bot_view_karma(&s, id), 800);
    bots::award_bot_share(&rt.world_data, &mut s, id, 243, 2);
    assert_eq!(bots::bot_view_karma(&s, id), 800);
    bots::award_bot_share(&rt.world_data, &mut s, id, 487, 2);
    assert_eq!(bots::bot_view_karma(&s, id), 798);
    assert_eq!(s.sim.living.work.karma_washed_hot, 2);
    s.sim.living.save_on_close(&rt.world_data, &rt.store, 3000);
    assert_eq!(
        rt.store.lock().unwrap().bot_tallies().unwrap(),
        vec![(id, 4, 2, 798)]
    );
    let mut loaded = LivingWorld::default();
    loaded.initialize(&rt.world_data, &s.sim.config, &rt.store, 5000);
    let b = &loaded.bots[loaded.by_id[&id]];
    assert_eq!(b.karma, 798);
    assert_eq!(b.tally(), [4, 2]);
    assert_ne!(b.activity, "pk_hunting");
}

#[test]
fn earned_and_lost_experience_are_separate_even_in_a_losing_slice() {
    let mut b = super::super::tests::cold_progress_bot(45, 41., 3000., 200.);
    b.exp = 15_000;
    b.karma = 11;
    b.extra_stats.insert("pk".into(), serde_json::json!(3));
    // 780 earned then 1300 lost. Washing net XP would discard the win.
    assert_eq!(b.wash_award(14_480, 1_300), 3);
    assert_eq!(
        b.apply_wash(l2_cold_world_core::karma::death_karma_wash(
            b.karma, 1300, b.level, false
        )),
        5
    );
    assert_eq!(b.karma, 3);
    assert_eq!(b.wash_award(15_000, 0), 0);
    assert_eq!(b.wash_award(14_000, 0), 0);
    assert_eq!(b.wash_award(50_000, 0), 3);
    assert_eq!(b.karma, 0);
    assert_eq!(b.tally(), [0, 3]);
}

#[test]
fn walk_out_of_a_peace_zone_keep_the_party_and_do_not_shop_or_teleport() {
    let (_d, rt) = setup_clan_runtime("cold-wash");
    let w = &rt.world_data;
    let mut b = red(&rt);
    let origin = (83_396, 147_904, -3400);
    (b.loc_x, b.loc_y, b.loc_z) = origin;
    let mut l = LivingWorld::default();
    l.spots = build_spots(w);
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    let money = b.adena;
    let id = b.id;
    l.add_bot(b);
    l.bots[0].party_id = Some("native_party_25".into());
    l.route_karma(w, 0, 1000);
    assert_eq!(l.bots[0].activity, "hunting");
    assert_eq!(l.bots[0].party_id.as_deref(), Some("native_party_25"));
    l.bots[0].party_id = None;
    l.route_karma(w, 0, 2000);
    let b = &l.bots[0];
    assert_eq!(b.activity, "traveling");
    assert_eq!(l.work.karma_walks, 1);
    assert_eq!(b.adena, money);
    assert_eq!((b.loc_x, b.loc_y, b.loc_z), origin);
    let goal = (b.spot_x, b.spot_y, b.spot_z);
    assert!(b.errand.as_ref().unwrap().final_field_walk(goal));
    assert!((36.0..=44.).contains(&b.mob_level));
    assert!(
        !w.zones
            .is_in_peace_zone(goal.0.into(), goal.1.into(), Some(goal.2))
    );
    l.visit_suppliers(w, Some(&rt.store), 2500);
    assert!(l.bots[0].errand.is_some());
    l.visit_suppliers(w, Some(&rt.store), 2_000_000);
    let b = &l.bots[l.by_id[&id]];
    assert_eq!(b.activity, "hunting");
    assert_eq!((b.loc_x, b.loc_y, b.loc_z), goal);
    assert_eq!(b.adena, money);
    let spot = b.spot_id.clone();
    l.route_karma(w, 0, 2_001_000);
    assert_eq!(l.work.karma_walks, 1);
    let t = &l.bots[0];
    assert_eq!(t.activity, "hunting");
    assert!(
        t.spot_id == spot
            || l.hunt_index
                .arrivals(&l.spots, &spot)
                .any(|s| s.key == t.spot_id)
    );
}
