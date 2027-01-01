use super::*;
fn spot(i: usize, x: i32, npc_id: u32) -> BotSpot {
    BotSpot {
        habitat: Default::default(),
        key: format!("native_spot_test_{i}"),
        npc_id,
        x,
        y: 120_000,
        z: -3000,
        npc_name: "field".into(),
        npc_level: 55.,
        npc_exp: 100.,
        npc_sp: 10.,
        npc_max_hp: 2500.,
        spacing: 250.,
    }
}
fn fields(l: &mut LivingWorld) -> SimulationConfig {
    let mut c = SimulationConfig::default();
    c.bot_population.enabled = true;
    c.bot_population.background_party_enabled = true;
    c.bot_population.party_max_size = 5;
    c.clan_simulation.enabled = true;
    c.clan_wars.enabled = true;
    l.spots = vec![spot(0, 120_000, 20117), spot(1, 125_000, 12079)];
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    for (i, b) in l.bots.iter_mut().enumerate() {
        b.role = ["healer", "tank", "dps", "buffer", "mage"][i % 5].into();
        b.phase = "cold".into();
        b.level = 55;
        b.mp = b.max_mp;
        b.hp = b.max_hp;
        b.loc_x = 120_000;
        b.loc_y = 120_000;
        b.loc_z = -3000;
        b.route.clear();
        b.kill_progress = 0.;
        b.activity = "hunting".into();
        b.merchant_title = None;
        b.errand = None;
        sync_bot_spot_location(b, &l.spots[0], false);
    }
    l.restore_campaigns(1500);
    c
}

fn publish(l: &mut LivingWorld, now: i64) {
    for (i, b) in l.bots.iter().enumerate() {
        l.campaign.track(i, b)
    }
    l.observe_war(l.clans[0].id, now, 900_000, &[]);
}

#[test]
fn no_omniscient_dispatch_live_visibility_range_height_ttl_and_bilateral_authority() {
    let (_g, db, w, mut l) = super::social::pair(5);
    let c = fields(&mut l);
    let (a, b) = (l.clans[0].id, l.clans[1].id);
    let leader = l.clans[0].leader_id;
    for target in &mut l.bots[5..] {
        target.loc_x = 120901;
    }
    publish(&mut l, 2000);
    assert_eq!(l.reported_strength(leader, b, 2000, 900_000), 0);
    l.bots[5].loc_x = 120_900;
    l.bots[5].loc_z = -2799;
    publish(&mut l, 2100);
    assert_eq!(l.reported_strength(leader, b, 2100, 900_000), 0);
    l.bots[5].loc_z = -2800;
    l.bots[5].phase = "hot".into();
    publish(&mut l, 2200);
    assert_eq!(l.reported_strength(leader, b, 2200, 900_000), 0);
    l.bots[5].phase = "cold".into();
    publish(&mut l, 2300);
    assert_eq!(l.reported_strength(leader, b, 2300, 900_000), 1);
    assert_eq!(l.reported_strength(leader, b, 902300, 900_000), 0);
    l.save_on_close(&w, &db, 2400);
    l.project_wars(&HashSet::from([(a, b)]));
    l.advance_campaigns(&w, &c, &db, 3000);
    assert_eq!(l.work.war_expeditions, 0);
    // The world still sees an old mutual declaration but the DB already has peace.
    l.project_wars(&HashSet::from([(a, b), (b, a)]));
    l.advance_campaigns(&w, &c, &db, 9000);
    assert!(
        l.bots
            .iter()
            .all(|b| b.errand.is_none() && b.party_id.is_none())
    );
    assert_eq!(l.work.clan_refusals, 1);
    for (from, to) in [(a, b), (b, a)] {
        db.lock()
            .unwrap()
            .declare_clan_war(from, to, 10000)
            .unwrap();
    }
    l.advance_campaigns(&w, &c, &db, 15000);
    assert_eq!(l.work.war_expeditions, 1);
    assert_eq!(l.parties.len(), 1);
    assert_eq!(l.hunting_party(leader).unwrap().len(), 5);
    assert!(l.bots[..5].iter().all(|b| b.clan_duty()
        && b.war_patrol()
        && b.activity == "traveling"
        && b.loc_x == 120000));
    assert_eq!(
        total(
            &db,
            "SELECT COUNT(*) FROM bot_life_state WHERE json_extract(statsJson,'$.nativeClanDuty')=partyId"
        ),
        5
    );
    l.service_hunters(&w, 90000);
    assert!(
        l.bots[..5]
            .iter()
            .all(|b| b.activity == "hunting" && b.loc_x == 120900)
    );
    l.restore_campaigns(91000);
    l.parties.clear();
    l.restore_hunting_parties();
    l.project_wars(&HashSet::from([(a, b)]));
    l.advance_campaigns(&w, &c, &db, 95000);
    assert_eq!(l.work.clan_returns, 0);
    assert!(
        l.bots[..5]
            .iter()
            .all(|b| b.clan_duty() && b.errand.is_some())
    );
    l.advance_campaigns(&w, &c, &db, 1_300_000);
    assert_eq!(l.work.clan_returns, 0, "a deadline is not a teleport");
    l.service_hunters(&w, 1_301_000);
    l.advance_campaigns(&w, &c, &db, 1_302_000);
    assert_eq!(l.work.clan_returns, 1);
    assert!(
        l.bots[..5]
            .iter()
            .all(|b| !b.clan_duty() && b.loc_x == 120000)
    );
    assert_eq!(l.hunting_party(leader).unwrap().len(), 5);
}

#[test]
fn queen_expedition_uses_real_roles_and_route_no_timeout_rewards_or_companion_takeover() {
    let (_g, db, w, mut l) = setup(2, 5);
    let c = fields(&mut l);
    l.bots[1].activity = "party_companion".into();
    l.advance_campaigns(&w, &c, &db, 5000);
    assert_eq!(l.work.mark_expeditions, 0, "no tank");
    l.bots[1].activity = "resting".into();
    l.bots[1].hp = l.bots[1].max_hp * 0.5;
    l.advance_campaigns(&w, &c, &db, 11000);
    assert_eq!(l.work.mark_expeditions, 0, "tank still recovering");
    l.bots[1].hp = l.bots[1].max_hp;
    l.bots[4].activity = "party_companion".into();
    l.bots[1].loc_x = 83000; // stale town position cannot become the saved return point
    l.advance_campaigns(&w, &c, &db, 17000);
    assert_eq!(l.work.mark_expeditions, 1, "recovered tank can join");
    let team = &l.parties[0].members;
    assert_eq!(team.len(), 4);
    assert!(
        l.bots[..4]
            .iter()
            .all(|b| b.clan_duty() && b.mob_id == 12079 && b.errand.is_some())
    );
    assert!(l.bots[4].party_id.is_none() && !l.bots[4].clan_duty());
    l.service_hunters(&w, 800000);
    l.advance_campaigns(&w, &c, &db, 921000);
    assert!(
        l.bots[..4]
            .iter()
            .all(|b| b.mob_id == 20117 && b.spare(1419) == 0)
    );
    l.service_hunters(&w, 1_400_000);
    l.advance_campaigns(&w, &c, &db, 1_401_000);
    assert!(
        l.bots[..4]
            .iter()
            .all(|b| !b.clan_duty() && b.loc_x == 120000)
    );
    assert_eq!(l.work.clan_returns, 1);
    assert_eq!(
        total(&db, "SELECT COUNT(*) FROM items WHERE selfId=1419"),
        0
    );
}
