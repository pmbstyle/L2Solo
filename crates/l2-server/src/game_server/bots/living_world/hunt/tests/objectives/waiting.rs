use super::*;

pub(super) const EASY: u32 = 940107;
pub(super) const SUBSTITUTE: u32 = 940108;

#[test]
fn waiting_and_paused_requests_follow_the_js_resolver() {
    let fixture: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-wait.json"
    )))
    .unwrap();
    let cases = fixture.as_array().unwrap();
    let mut l = field();
    let b = &mut l.bots[0];
    for row in cases {
        b.party_id = row[0].as_bool().unwrap().then(|| "team".into());
        let paused = row[2].as_bool().unwrap().then_some("supply");
        b.extra_stats.insert(
            REQUEST.into(),
            json!({"materialParty":row[1],"suspendedFor":paused,"priority":row[3],"status":row[4]}),
        );
        b.extra_stats.insert(
            PLAN.into(),
            json!({"partyNeed":row[5],"requiresParty":row[6]}),
        );
        assert_eq!(b.waiting_for_hunt(), row[7].as_bool().unwrap(), "{row}");
    }
    assert_eq!(cases.len(), 432);
}

fn pending() -> (LivingWorld, SimulationConfig) {
    let mut l = request_both(arrange(team_at_level(&[2, 2, 92], 45)));
    for b in &mut l.bots[1..] {
        b.activity = "town".into();
    }
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.background_party_enabled = true;
    (l, cfg)
}

fn alternative(l: &mut LivingWorld, id: u32) {
    let mut s = materials::spot(id, 7, 2);
    s.npc_level = 41.;
    l.spots.push(s);
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.index_order_sources(world(), RateProfile::default());
    l.earning_index = grounds::earning::Index::build(world(), &l.spots, RateProfile::default());
}

#[test]
fn no_solo_camp_holds_the_next_pull_and_does_not_bank_world_time() {
    let (mut l, cfg) = pending();
    l.resolve_hunts(world(), &cfg, 121000, false);
    assert_eq!(l.work.party_wait_holds, 1);
    assert_eq!(l.work.attacks, 0);
    assert_eq!(l.bots[0].last_resolved_ms, 121000);
    assert_eq!(l.bots[0].extra_stats[REQUEST]["attempts"], 0);
    assert_eq!(l.bots[0].extra_stats[PLAN]["targetProgress"]["resolves"], 0);
    l.bots[1].activity = "hunting".into();
    l.last_tick_ms = 121001;
    l.form_hunts(2, Some(world()));
    assert_eq!(l.work.gear_hunt_teams, 1);
    assert!(!l.bots[0].waiting_for_hunt());
    l.resolve_hunts(world(), &cfg, 121002, false);
    assert_eq!(l.work.npc_kills, 0);
}

#[test]
fn blocked_personal_request_recovers_even_without_a_matching_attempt() {
    let (mut l, _) = pending();
    let start = l.bots[0].extra_stats[REQUEST]["requestedAt"].as_i64().unwrap();
    let before = l.bots[0].adena;
    assert!(l.route_waiter(world(), 0, start + 299_999));
    assert_eq!(l.bots[0].extra_stats[REQUEST]["attempts"], 0);
    assert!(l.route_waiter(world(), 0, start + 300_000));
    let b = &l.bots[0];
    assert!(!b.waiting_for_hunt());
    assert!(!b.direct_hunt());
    assert_eq!(b.extra_stats["nativeGearRecovery"][0]["reason"], "party_route_unavailable");
    assert_eq!(b.adena, before);
    assert_eq!(l.work.gear_hunt_funded, 0);
    assert_eq!(l.work.npc_kills, 0);
}

#[test]
fn future_request_after_clock_reset_gets_one_new_wait_window() {
    let (mut l, _) = pending();
    l.bots[0].extra_stats.get_mut(REQUEST).unwrap()["requestedAt"] = json!(99_000_000);
    l.route_waiter(world(), 0, 6000);
    assert_eq!(l.bots[0].extra_stats[REQUEST]["requestedAt"], 6000);
    l.route_waiter(world(), 0, 306_000);
    assert!(!l.bots[0].waiting_for_hunt());
}

#[test]
fn personal_wait_deadline_leaves_material_and_clan_requests_alone() {
    for (key, value) in [("materialParty", json!(true)), ("clanGoalKey", json!("clan-1"))] {
        let (mut l, _) = pending();
        l.bots[0].extra_stats.get_mut(REQUEST).unwrap()[key] = value;
        l.route_waiter(world(), 0, 900_000);
        assert!(l.bots[0].direct_hunt());
        assert!(l.bots[0].extra_stats.contains_key(REQUEST));
        assert_eq!(l.work.gear_hunt_failures, 0);
    }
}

#[test]
fn waiting_uses_real_travel_and_an_ordinary_kill_never_counts_for_the_contract() {
    let (mut l, cfg) = pending();
    alternative(&mut l, EASY);
    let original = l.bots[0].extra_stats[REQUEST].clone();
    let x = l.bots[0].loc_x;
    l.resolve_hunts(world(), &cfg, 6000, false);
    assert_eq!(l.work.party_wait_moves, 1);
    assert_eq!(l.work.party_wait_source_moves, 0);
    assert_eq!(l.bots[0].activity, "traveling");
    assert_eq!(l.bots[0].loc_x, x);
    assert_eq!(l.bots[0].mob_id, EASY);
    assert_eq!(l.bots[0].waiting_prey(), Some(DROPPER));
    assert_eq!(l.work.npc_kills, 0);
    let b = &mut l.bots[0];
    b.errand = None;
    b.activity = "hunting".into();
    sync_bot_spot_location(b, &l.spots[1], true);
    reset_bot_resolve_window(b, 120000);
    l.resolve_hunts(world(), &cfg, 137000, false);
    assert!(l.work.npc_kills > 0);
    assert_eq!(l.bots[0].extra_stats[REQUEST], original);
    assert_eq!(l.bots[0].extra_stats[PLAN]["targetProgress"]["resolves"], 0);
    assert_eq!(l.bots[0].extra_stats[PLAN]["next"]["npcId"], DROPPER);
    assert_eq!(l.bots[0].spare(HELM), 0);
}

#[test]
fn discovering_an_equippable_safe_source_keeps_the_primary_request_until_real_delivery() {
    // The supplied C-grade weapon is a bow. Only the archer treats it
    // as a usable bridge to a solo source.
    let mut l = request_both(arrange(team_at_level(&[92, 2, 92], 45)));
    alternative(&mut l, SUBSTITUTE);
    let b = &mut l.bots[0];
    b.complete_c_kit();
    b.profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .retain(|r| r.self_id != HELM);
    let ready = economy::readiness(world(), b).unwrap();
    assert!(gear::solo_safe_at_level(&ready, 41.));
    let original = b.extra_stats[REQUEST].clone();
    // The old route has been excluded from the solo search.
    l.spots.remove(0);
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.index_order_sources(world(), RateProfile::default());
    l.earning_index = grounds::earning::Index::build(world(), &l.spots, RateProfile::default());
    assert!(l.route_waiter(world(), 0, 6000));
    assert_eq!(l.work.party_wait_source_moves, 1);
    assert_eq!(l.bots[0].mob_id, SUBSTITUTE);
    assert_eq!(l.bots[0].extra_stats[REQUEST], original);
    assert_eq!(l.bots[0].spare(HELM), 0);
}
