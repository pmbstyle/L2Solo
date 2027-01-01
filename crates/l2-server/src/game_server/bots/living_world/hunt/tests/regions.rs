use super::*;

fn set_up(classes: &[u32]) -> LivingWorld {
    let mut l = team(classes);
    l.index_parties();
    l.spots = build_spots(world());
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    let s = l
        .spots
        .iter()
        .find(|s| s.npc_level == 7. && s.habitat.field != 0)
        .unwrap();
    for b in &mut l.bots {
        sync_bot_spot_location(b, s, true);
    }
    l
}

fn saved(b: &BotState) -> Value {
    serde_json::from_str(&bot_life_row(b, 5000).stats_json).unwrap()
}

#[test]
fn all_solo_outcomes_count_but_only_the_arrived_hunter_can_mark_a_field() {
    let mut l = set_up(&[0]);
    let b = &mut l.bots[0];
    let old = b.spot_id.clone();
    b.loc_x += 6400;
    assert!(!b.near_outcome(false, b.exp, 2000));
    b.deaths += 1;
    assert!(saved(b).get("spotRisk").is_none());
    b.loc_x -= 6400;
    assert!(!b.near_outcome(false, b.exp, 3000));
    b.deaths += 1;
    assert!(b.near_outcome(false, b.exp, 4000));
    b.deaths += 1;
    let s = saved(b);
    assert_eq!(s["fightsResolved"], 3);
    assert_eq!(s["spotRisk"]["windowFights"], 2.);
    assert_eq!(s["spotRisk"]["deathsAtEntry"], 1.);
    assert!(b.risk.avoids(&old));
    assert_eq!(b.risk.target(b.level), 3);
    let at = (b.loc_x, b.loc_y, b.loc_z);
    l.resolve_hunts(world(), &SimulationConfig::default(), 6000, false);
    let b = &l.bots[0];
    assert_eq!(l.work.risk_redirects, 1);
    assert_ne!(b.spot_id, old);
    assert!(b.mob_level <= 3.);
    assert_eq!(b.activity, "traveling");
    assert_eq!((b.loc_x, b.loc_y, b.loc_z), at);
    assert_eq!(l.work.npc_kills, 0, "a bot in transit cannot pull");
}

#[test]
fn losing_a_contest_moves_a_party_together_and_leaves_solo_history_alone() {
    let mut l = set_up(&[0, 0, 10]);
    let key = l.bots[0].spot_id.clone();
    l.contest_lost(2);
    assert!(l.avoids_with_party(&l.bots[0], &key));
    assert!(!l.bots[0].risk.avoids(&key));
    l.relocate_hunters(&[(2, true)], 3000);
    assert_eq!(l.work.risk_redirects, 3);
    for b in &l.bots {
        assert_eq!(b.spot_id, l.bots[0].spot_id);
        assert_ne!(b.spot_id, key);
        assert_eq!(b.activity, "traveling");
        assert!(b.errand.is_some());
        assert!(!b.risk.avoids(&key));
    }
    l.detach_bot_from_party(2);
    assert!(!l.avoids_with_party(&l.bots[0], &key));
}

#[test]
fn a_round_records_one_kill_for_a_party_and_no_failure_for_an_unfinished_slice() {
    let mut l = team(&[0, 0, 10]);
    l.index_parties();
    for b in &mut l.bots {
        b.mob_max_hp = 1.;
        b.mob_exp = 1.;
        b.next_resolve_ms = 16000;
    }
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.background_party_enabled = true;
    l.resolve_hunts(world(), &cfg, 16000, false);
    let wins = l.work.npc_kills;
    assert!(wins > 0);
    let m = &saved(&l.bots[0])["partySpotRisk"];
    assert_eq!(m["rounds"], 1);
    assert_eq!(m["spotRisk"]["windowWins"], wins as f64);
    for b in &l.bots {
        assert!(saved(b).get("spotRisk").is_none());
        let row = saved(b);
        assert_eq!(row["fightsWon"], b.kills);
        assert_eq!(row["lifelongKills"], b.kills);
        assert_eq!(row["economyClock"], 16000);
    }
    let mut lone = team(&[0]);
    lone.bots[0].mob_max_hp = 1.0e8;
    lone.bots[0].next_resolve_ms = 1100;
    lone.resolve_hunts(world(), &cfg, 1100, false);
    let out = saved(&lone.bots[0]);
    assert_eq!(out["stepCount"], 1);
    assert_eq!(out["fightsResolved"], 0);
    assert!(out.get("spotRisk").is_none());
}

fn refusing_party(local: bool) -> LivingWorld {
    let mut l = team(&[0, 0]);
    l.index_parties();
    let mut danger = build_spots(world())
        .into_iter()
        .find(|s| s.npc_level == 7. && s.habitat.field != 0)
        .unwrap();
    danger.npc_id = DEADLY;
    danger.npc_max_hp = 5000.;
    danger.key = format!("native_spot_{DEADLY}_0");
    danger.habitat.field = 1;
    danger.habitat.production = 100.;
    danger.habitat.pulls = Some(Arc::new(crate::game_server::bots::hunting_spots::Pulls {
        mean: 5.,
        weights: vec![(5., 1.)],
    }));
    let mut copy = danger.clone();
    copy.key = format!("native_spot_{DEADLY}_1");
    copy.habitat.field = 2;
    let mut safe = danger.clone();
    safe.npc_id = MOB;
    safe.key = format!("native_spot_{MOB}_2");
    if !local {
        safe.habitat.field = 3
    }
    safe.habitat.pulls = None;
    safe.x += 1300;
    // Place the next spawn six seconds beyond melee reach. Even a local
    // change must spend the walk across two separate scheduler slices.
    let p = l.bots[0].profile.as_ref().unwrap();
    safe.spacing = p.attack_range + p.run_speed * 6.;
    for b in &mut l.bots {
        sync_bot_spot_location(b, &danger, true);
        let p = b.profile.as_mut().unwrap();
        p.stats.p_atk = 250.;
        p.stats.p_def = 90.;
        p.stats.p_atk_rnd = 0.;
        p.accuracy = 100.;
        p.tactics.attacks.clear();
        b.hp = b.max_hp;
        b.mp = b.max_mp;
        b.buffs.review = u64::MAX;
    }
    l.spots = vec![danger, copy, safe];
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.earning_index = grounds::earning::Index::build(world(), &l.spots, RateProfile::default());
    l
}

#[test]
fn declining_a_pull_finds_another_species_without_charging_a_loss_or_warping() {
    let mut l = refusing_party(true);
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.background_party_enabled = true;
    let before = (l.bots[0].loc_x, l.bots[0].loc_y);
    let adena = l.bots[0].adena;
    l.resolve_hunts(world(), &cfg, 6000, false);
    assert_eq!(
        (
            l.work.declined_groups,
            l.work.retreats,
            l.work.local_prey_changes
        ),
        (1, 0, 2)
    );
    assert_eq!(l.work.npc_kills, 0);
    assert_eq!(l.bots[0].adena, adena);
    for b in &l.bots {
        assert_eq!(b.mob_id, MOB);
        assert_eq!((b.loc_x, b.loc_y), before);
        assert_eq!(saved(b)["fightsResolved"].as_u64().unwrap_or(0), 0);
        assert!(b.errand.is_none());
    }
    l.resolve_hunts(world(), &cfg, 11_000, false);
    assert_eq!(l.work.declined_groups, 1);
    assert_eq!(l.work.attacks, 0);
    assert_eq!(
        l.bots[0]
            .hunt
            .as_ref()
            .unwrap()
            .target
            .as_ref()
            .unwrap()
            .started,
        1_000
    );
    l.resolve_hunts(world(), &cfg, 16_000, false);
    assert!(l.work.attacks > 0);
}

#[test]
fn remote_replacement_has_a_real_trip_and_skips_the_second_unsafe_field() {
    let mut l = refusing_party(false);
    let before = l.bots[0].loc_x;
    l.find_prey(world(), 1, 6000);
    assert_eq!(l.work.safer_prey_trips, 2);
    for b in &l.bots {
        assert_eq!(b.spot_id, l.spots[2].key);
        assert_eq!(b.activity, "traveling");
        assert_eq!(b.loc_x, before);
        assert!(b.errand.is_some());
    }
}

#[test]
fn an_absent_peer_or_player_command_defers_the_search_and_does_not_reassign_the_party() {
    let mut l = refusing_party(false);
    l.bots[0].phase = "hot".into();
    l.find_prey(world(), 1, 6000);
    assert!(l.bots.iter().all(|b| b.mob_id == DEADLY));
    assert_eq!(l.bots[0].next_resolve_ms, 6000);
    assert!((21000..26000).contains(&l.bots[1].next_resolve_ms));
    l.bots[0].phase = "cold".into();
    l.bots[0]
        .extra_stats
        .insert("earning".into(), serde_json::json!({"command":true}));
    l.find_prey(world(), 1, 30000);
    assert!(l.bots.iter().all(|b| b.mob_id == DEADLY));
    assert_eq!(l.work.prey_waits, 2);
    assert_eq!(l.work.safer_prey_trips, 0);
}

#[test]
fn a_source_stall_and_a_deep_blue_move_are_one_shot_wakeups() {
    let mut l = set_up(&[0]);
    let b = &mut l.bots[0];
    b.party_id = None;
    b.activity = "hunting".into();
    b.extra_stats
        .insert("earning".into(), json!({"spotId":b.spot_id}));
    b.extra_stats
        .insert("equipmentPlan".into(), json!({"stall":{"kills":2}}));
    b.decisions.mind.clear(situations::ALL);
    b.level = 16;
    b.check_level(&mut l.trace, 15, world(), &l.hunt_index, &l.spots, 1000);
    assert_eq!(b.decisions.mind.woken, 0);
    b.level = 17;
    b.check_level(&mut l.trace, 16, world(), &l.hunt_index, &l.spots, 1500);
    assert_eq!(b.decisions.mind.woken, situations::EARNING);
    for i in 1..=3 {
        b.decisions.mind.clear(situations::ALL);
        let baseline = b.fight_facts();
        b.near_outcome(true, b.exp, 2000 * i);
        b.check_fight(&mut l.trace, baseline, 2000 * i);
        assert_eq!(
            b.decisions.mind.woken,
            if i == 2 {
                situations::BUILD | situations::GEAR
            } else {
                0
            }
        );
    }
}

#[test]
fn a_held_rebuff_is_not_repeated_during_one_outing_and_a_rest_releases_it() {
    let mut l = set_up(&[0]);
    let b = &mut l.bots[0];
    b.party_id = None;
    b.activity = "hunting".into();
    b.phase = "hot".into();
    b.decisions.mind.clear(situations::ALL);
    b.check_coverage(&mut l.trace, 2_000);
    assert!(!b.can_renew(2_000));
    assert_eq!(b.decisions.mind.woken, 0);
    b.rest_event(&mut l.trace, 2_200);
    assert_eq!(b.decisions.mind.woken, situations::REBUFF);
    assert!(b.can_renew(2_200));
    b.chose_rebuff(&mut l.trace, Rebuff::Provider(42), 2_300);
    b.check_coverage(&mut l.trace, 2_500);
    b.rest_event(&mut l.trace, 2_600);
    assert_eq!(b.decisions.mind.woken, 0);
    assert_eq!(
        saved(b)["rebuff"],
        json!({"via":"buffer","at":2300,"providerId":null,"done":true})
    );
    assert_eq!(saved(b)["buffed"], 0);
}

#[test]
fn pending_receipts_follow_the_accepted_actor_once_even_through_a_checkpoint() {
    use situations::{ALL, BUILD, Decisions, EARNING, Event};
    let mut l = set_up(&[0]);
    let b = &mut l.bots[0];
    b.decisions.mind.clear(ALL);
    let mut proposed = b.clone();
    proposed.post(Event::GoalDone);
    proposed.post(Event::Karma);
    proposed.post(Event::GoalDone);
    b.flush_outcomes(&mut l.trace, 3000);
    assert!(saved(b).get("nativeOutcomes").is_none());
    assert_eq!(b.decisions.mind.woken, 0);

    let mut image = saved(&proposed);
    assert_eq!(
        image["nativeOutcomes"],
        json!(["goal_done:goal", "karma_changed"])
    );
    image["nativeOutcomes"]
        .as_array_mut()
        .unwrap()
        .push(json!("unknown"));
    b.decisions = Decisions::restore(image.as_object_mut().unwrap());
    assert!(image.get("nativeOutcomes").is_none());
    b.flush_outcomes(&mut l.trace, 4000);
    assert!(saved(b).get("nativeOutcomes").is_none());
    assert_eq!(b.decisions.mind.woken, BUILD | EARNING);
    b.decisions.mind.clear(ALL);
    b.flush_outcomes(&mut l.trace, 4001);
    assert_eq!(b.decisions.mind.woken, 0);
}

#[test]
fn recorded_economics_survives_handoff_and_uses_a_legacy_kill_count_once() {
    use situations::Decisions;
    let mut l = set_up(&[0]);
    l.started_ms = 9000;
    l.bots[0].last_resolved_ms = 8500;
    let mut stats = json!({"frustration":0.6,"playedHours":2.5,"economyClock":3500});
    l.bots[0].decisions = Decisions::restore_life(stats.as_object_mut().unwrap(), 88);
    l.record_economy_round(world(), 0, 10000, 2, false);
    let mut image = saved(&l.bots[0]);
    assert_eq!(image["lifelongKills"], 90);
    assert_eq!(image["playedHours"], 2.5);
    assert_eq!(image["economyClock"], 10000);
    assert!((image["frustration"].as_f64().unwrap() - (0.6 - 2. / 90.)).abs() < 1e-12);
    let restored = Decisions::restore_life(image.as_object_mut().unwrap(), 120);
    assert!(image.get("lifelongKills").is_none());
    assert!(image.get("economyClock").is_none());
    l.bots[0].decisions = restored;
    l.knowledge_disabled = true;
    l.bots[0].phase = "hot".into();
    l.record_economy_round(world(), 0, 3_610_000, 1, false);
    let image = saved(&l.bots[0]);
    assert_eq!(image["lifelongKills"], 90);
    assert_eq!(image["playedHours"], 3.5);
    l.bots[0].phase = "cold".into();
    l.record_economy_round(world(), 0, 3_610_000, 0, true);
    let after = saved(&l.bots[0]);
    assert_eq!(after["playedHours"], 3.5);
    assert!(after["frustration"].as_f64().unwrap() > image["frustration"].as_f64().unwrap());
    let mut stats = json!({"lifelongKills":0,"economyClock":5000});
    assert_eq!(
        Decisions::restore_life(stats.as_object_mut().unwrap(), 88)
            .progress
            .lifelong_kills,
        0
    );
}
