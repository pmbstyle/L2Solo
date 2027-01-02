use super::*;
use crate::game_server::tests::TempDirGuard;
use std::sync::OnceLock;

fn world() -> &'static Arc<LoadedWorldData> {
    static W: OnceLock<Arc<LoadedWorldData>> = OnceLock::new();
    W.get_or_init(|| {
        Arc::new(
            LoadedWorldData::load_from_dir(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
            )
            .unwrap(),
        )
    })
}

#[test]
fn stage_kill_counts_come_from_the_same_game_data_as_knowledge_learning() {
    let table = Index::build(world(), &[], RateProfile::default());
    let js: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-spot-world.json"
    )))
    .unwrap();
    for s in js["stages"].as_array().unwrap() {
        let level = s["minLevel"].as_i64().unwrap() as i32;
        assert_eq!(table.half_life(level), s["halfLife"].as_f64(), "at {level}");
    }
}

#[test]
fn a_real_solo_earning_search_travels_without_a_reward_and_respects_commands() {
    let w = world();
    let guard = TempDirGuard::new("earning");
    let mut store = WorldStore::open(&guard.path.join("world.sqlite"))
        .unwrap()
        .0;
    store.set_world_data(std::sync::Arc::clone(w));
    let store = Arc::new(Mutex::new(store));
    let mut l = LivingWorld::default();
    l.spots = build_spots(w);
    l.earning_index = Index::build(w, &l.spots, RateProfile::default());
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.suppliers = economy::Suppliers::build(w);
    l.suppliers.progression_cap = 78;
    l.hunt_prices.refresh(&l.suppliers, &l.market_counters);
    let mut b = make_bot_with_class(
        w,
        &[],
        &store,
        250,
        "human",
        9,
        Some(32),
        1000,
        78,
        Some(1),
        None,
        None,
    )
    .unwrap();
    b.adena = 500_000;
    b.kills = 18;
    b.phase = "cold".into();
    b.activity = "hunting".into();
    b.merchant_title = None;
    b.party_id = None;
    // No previous personal income, wish packet or funding gap.
    b.extra_stats.insert(
        "earning".into(),
        json!({"command":true,"spotId":"player","at":500}),
    );
    b.spot_id = "missing".into();
    let wealth = (b.adena, b.exp, b.kills, b.loc_x, b.loc_y);
    l.add_bot(b);
    let now = 1_000_000;
    let mut room = 1usize;
    assert!(!l.review_earning(w, 0, now, &mut room));
    l.bots[0].extra_stats.remove("earning");
    l.bots[0].party_id = Some("team".into());
    assert!(!l.review_earning(w, 0, now, &mut room));
    l.bots[0].party_id = None;
    l.bots[0].phase = "hot".into();
    assert!(!l.review_earning(w, 0, now, &mut room));
    l.bots[0].phase = "cold".into();
    l.bots[0].kill_progress = 0.2;
    assert!(!l.review_earning(w, 0, now, &mut room));
    l.bots[0].kill_progress = 0.;
    assert_eq!(room, 1);
    assert!(l.review_earning(w, 0, now, &mut room));
    assert_eq!(
        (room, l.work.earning_reviews, l.work.earning_moves),
        (0, 1, 1)
    );
    assert!((1..=LIMIT as u64).contains(&l.work.earning_candidates));
    let b = &l.bots[0];
    let p = &b.extra_stats["earning"];
    assert!(p["income"].as_f64().unwrap() > 0.);
    assert!(p["earning"].as_f64().unwrap() >= p["income"].as_f64().unwrap());
    assert_eq!(p["spotId"], b.spot_id);
    assert!(l.hunt_index.saved(&l.spots, &b.spot_id).is_some());
    assert_eq!(b.activity, "traveling");
    assert!(b.errand.is_some());
    assert_eq!((b.adena, b.exp, b.kills, b.loc_x, b.loc_y), wealth);
}
