use super::*;
use crate::game_server::{
    bots::{self, bot_visibility},
    teleport::tests::{setup_runtime, spawn_npc_in_world},
};

fn boss(world: &LoadedWorldData, state: &mut WorldState, level: i32) -> u32 {
    let t = world
        .npc_templates
        .values()
        .filter(|t| {
            t.raid_boss
                && t.exp > 0.
                && t.is_attackable()
                && t.is_killable()
                && l2_world_data::spawn::grand_boss_respawn_hours(t.self_id).is_none()
        })
        .min_by_key(|n| ((n.level - level).abs(), n.self_id))
        .unwrap();
    use crate::{
        data_loader::{NpcSpawnCoord, SpawnPeriod},
        game_server::npc_world::{SpawnBlueprint, spawn_instance_from_blueprint},
    };
    let bp = Arc::new(SpawnBlueprint {
        template: Arc::clone(t),
        fixed_coord: Some(NpcSpawnCoord {
            loc_x: 120000,
            loc_y: 120000,
            loc_z: -3000,
            head: 0,
        }),
        bounds: Arc::from([]),
        respawn_sec: 3600,
        bias_sec: 0,
        period: SpawnPeriod::Always,
        aggro_radius: 0.,
        clan_name: Arc::from(""),
        help_radius: 0.,
        has_spoils: false,
    });
    spawn_instance_from_blueprint(
        &mut state.npc_world,
        &mut state.hot_world,
        &mut state.aoi_grid,
        &bp,
    )
    .unwrap()
    .0
}

/// Promote and cap tests drive a real NPC death through the ordinary damage
/// pipeline. Simulating the final hit isolates persistence from roster selection.
pub(in crate::game_server::bots::living_world) fn final_hit(
    living: &mut LivingWorld,
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    config: &SimulationConfig,
    id: i64,
) {
    let (_dir, runtime) = setup_runtime();
    let mut st = runtime.state.lock().unwrap();
    let slot = living.by_id[&id];
    let object = boss(world, &mut st, living.bots[slot].level);
    let b = &mut living.bots[slot];
    (b.loc_x, b.loc_y, b.loc_z) = (120_040, 120_000, -3000);
    let mut outgoing = vec![];
    st.sim.config = config.clone();
    st.sim.living = std::mem::take(living);
    let template = st.npc_world.npcs[&object].template.self_id;
    let b = &mut st.sim.living.bots[slot];
    b.activity = "raid".into();
    b.observing_raid = Some(template);
    // The fixture has no network client. Materialize the actor in range.
    st.sim.living.raid_fights.push(RaidFight {
        party_id: "test".into(),
        template,
        object,
        members: [id; 9],
        supplies: Default::default(),
        cooldown: 0,
        started: 1000,
        rally: None,
        ready: Some(1000),
        focus: Some(object),
        low_hp: 1.,
        last_progress: 1000,
        killed: false,
    });
    bot_visibility::sync_visible_bots(world, store, &mut st, 1500, 2500., &mut outgoing);
    assert!(bots::test_hit(
        world,
        store,
        &mut st,
        id,
        object,
        i32::MAX,
        false,
        1600,
        1600,
        &mut outgoing
    ));
    assert!(st.npc_world.npcs[&object].dead);
    assert!(st.sim.living.raid_fights[0].killed);
    assert!(!bots::test_hit(
        world,
        store,
        &mut st,
        id,
        object,
        i32::MAX,
        false,
        1601,
        1601,
        &mut outgoing
    ));
    *living = std::mem::take(&mut st.sim.living);
    living.raid_fights.clear();
    living.bots[slot].observing_raid = None;
    living.bots[slot].activity = "hunting".into();
}

fn group(w: &LoadedWorldData, db: &Arc<Mutex<WorldStore>>, s: &mut WorldState) -> [i64; 9] {
    s.sim.config.bot_population.enabled = true;
    s.sim.config.bot_population.opportunistic_raids_enabled = true;
    // This isolated map only contains one ordinary boss in the target band.
    s.sim
        .config
        .bot_population
        .opportunistic_raid_alive_fraction = 0.;
    let l = &mut s.sim.living;
    l.initialized = true;
    let classes = [4, 15, 15, 1, 1, 1, 1, 1, 1];
    std::array::from_fn(|i| {
        let mut b = make_bot_with_class(
            w,
            &[],
            db,
            100 + i as u64,
            "human",
            100 + i as u64,
            Some(28),
            1000,
            78,
            Some(classes[i]),
            None,
            None,
        )
        .unwrap();
        b.activity = "hunting".into();
        b.phase = "cold".into();
        b.merchant_title = None;
        b.adena = 100_000;
        b.bag.push(crate::persistence::AddItemSpec {
            self_id: 1463,
            name: "Soulshot: D-Grade".into(),
            amount: 500,
            enchant: 0,
            slot: 0,
            stackable: true,
        });
        b.hp = b.max_hp;
        b.mp = b.max_mp;
        (b.loc_x, b.loc_y, b.loc_z) = (118_000, 120_000, -3000);
        (b.spot_x, b.spot_y, b.spot_z) = (118_000, 120_000, -3000);
        let id = b.id;
        l.by_id.insert(id, l.bots.len());
        l.bots.push(b);
        id
    })
}

#[test]
fn wave21_review_raids_skips_blocked_boss_for_eligible_one() {
    let (_dir, runtime) = setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let w = &runtime.world_data;
    let members = group(w, &runtime.store, &mut s);
    let high = boss(w, &mut s, 55);
    let low = boss(w, &mut s, 25);
    let template = Arc::make_mut(&mut s.npc_world.npcs.get_mut(&low).unwrap().template);
    template.p_atk = 1.;
    template.max_hp = 500.;
    template.rev_hp = 0.;
    assert!(s.hot_world.set_vitals(low, 500., 500., 500., 500., 0., 0.));
    let now = s.epoch_now_ms();
    tick(w, &mut s, now, &[(1, 120_000., 120_000.)]);
    assert!(
        s.sim.living.raid_fights.is_empty(),
        "do not start on top of a player"
    );
    tick(w, &mut s, now + REVIEW, &[]);
    assert_eq!(s.sim.living.raid_fights.len(), 1);
    assert_eq!(s.sim.living.raid_fights[0].object, low);
    assert!(!s.npc_world.npcs[&high].dead);
    assert!(
        members
            .iter()
            .all(|id| s.sim.living.hunting_party(*id).unwrap().len() == 9)
    );
    let wallet = s.sim.living.bots[0].adena;
    tick(w, &mut s, now + REVIEW + MARCH + 1, &[]);
    assert!(!s.npc_world.npcs[&low].dead && s.sim.living.raid_fights.is_empty());
    assert_eq!(s.sim.living.bots[0].adena, wallet);
    assert_eq!(s.sim.living.work.raid_retreats, 1);
    assert!(
        s.sim
            .living
            .bots
            .iter()
            .all(|b| b.observing_raid.is_none() && b.party_id.is_none())
    );
}

#[test]
fn old_spawn_and_intervening_player_never_pay_raid_rewards() {
    let (_dir, runtime) = setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let w = &runtime.world_data;
    let members = group(w, &runtime.store, &mut s);
    let object = boss(w, &mut s, 25);
    let now = s.epoch_now_ms();
    start(&mut s, now, object, members);
    let old = std::sync::Arc::clone(&s.npc_world.npcs[&object].template);
    s.npc_world.remove_npc_runtime_state(object);
    assert!(!s.npc_world.raid_objects.contains(&object));
    let new = spawn_npc_in_world(w, &mut s, old.self_id, 120000, 120000, -3000);
    tick(w, &mut s, now + 1000, &[]);
    assert!(s.sim.living.raid_fights.is_empty());
    assert!(!s.npc_world.npcs[&new].dead);
    start(&mut s, now + 2000, new, members);
    s.npc_world
        .npc_damage_contrib
        .entry(new)
        .or_default()
        .insert(7, (20., 28.));
    tick(w, &mut s, now + 3000, &[]);
    assert_eq!(s.sim.living.work.raid_kills, 0);
    assert!(s.sim.living.raid_fights.is_empty());
    assert!(
        s.sim
            .living
            .bots
            .iter()
            .all(|b| b.kills == 0 && b.party_id.is_none())
    );
    assert_eq!(s.npc_world.npc_damage_contrib[&new][&7], (20., 28.));
}

#[test]
fn party_walks_in_pulls_with_tank_and_finishes_on_live_server_without_viewers() {
    let (_dir, runtime) = setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let (w, db) = (&runtime.world_data, &runtime.store);
    let members = group(w, db, &mut s);
    let object = boss(w, &mut s, 25);
    let t = Arc::make_mut(&mut s.npc_world.npcs.get_mut(&object).unwrap().template);
    t.p_atk = 1.;
    t.p_def = 95.;
    t.max_hp = 1500.;
    t.rev_hp = 0.;
    assert!(
        s.hot_world
            .set_vitals(object, 1500., 1500., 500., 500., 0., 0.)
    );
    let start = s.epoch_now_ms();
    tick(w, &mut s, start, &[]);
    assert_eq!(s.sim.living.work.raid_assemblies, 1);
    assert!(s.sim.living.bots.iter().all(|b| b.activity == "traveling"));
    let arrived = start + 25_000;
    s.sim.living.service_hunters(w, arrived);
    tick(w, &mut s, arrived, &[]);
    assert_eq!(s.sim.living.work.raid_pulls, 0);
    assert_eq!(s.sim.living.work.raid_rallies, 1);
    assert!(objective(&s, &s.sim.living.bots[0], arrived as u64).is_none());
    let mut out = vec![];
    bot_visibility::sync_visible_bots(w, db, &mut s, arrived as u64, 2500., &mut out);
    assert_eq!(s.sim.living.bot_visibility.tracked_len(), 9);
    let wall = s.now_ms();
    let before = s.sim.living.bots.iter().map(|b| b.exp).collect::<Vec<_>>();
    let mut pulled = false;
    let mut taunted = false;
    for delta in (0..90_000u64).step_by(100) {
        let now = arrived as u64 + delta;
        if delta % 1000 == 0 {
            tick(w, &mut s, now as i64, &[]);
            // Rebuild actor combat views invalidated by buffs, as in the server tick.
            bot_visibility::sync_visible_bots(w, db, &mut s, now, 2500., &mut out);
        }
        bots::hot_bot_combat::tick_bot_pve_combat(w, db, &mut s, now, wall + delta, &mut out);
        crate::game_server::combat::tick_combat(w, db, &mut s, wall + delta, &mut out);
        if !taunted && s.sim.living.work.hot_taunts > 0 {
            assert_eq!(
                s.npc_world.npcs[&object].combat.unwrap().target_id,
                members[0] as u32
            );
            assert!(s.npc_world.get_npc_hate(object, members[0] as u32) > 0.);
            assert_eq!(s.hot_world.get_entity(object).unwrap().hp, 1500.);
            assert_eq!(s.sim.living.bots[0].spare(1463), 500);
            taunted = true;
        }
        if !pulled
            && let Some(contrib) = s
                .npc_world
                .npc_damage_contrib
                .get(&object)
                .filter(|x| !x.is_empty())
        {
            assert!(delta >= PREPARE as u64);
            assert!(taunted || contrib.contains_key(&(members[0] as u32)));
            pulled = true;
        }
        if s.npc_world.npcs.get(&object).is_none_or(|n| n.dead) {
            tick(w, &mut s, now as i64, &[]);
            break;
        }
    }
    let l = &s.sim.living;
    assert!(
        pulled,
        "raid {:?} hp {:?} actors {:?}",
        l.raid_fights,
        s.hot_world.get_entity(object).map(|e| e.hp),
        l.bots
            .iter()
            .map(|b| (b.activity.as_str(), b.loc_x, b.hp, b.mp))
            .collect::<Vec<_>>()
    );
    assert!(taunted, "tank never used learned Aggression");
    assert!(
        l.work.hot_buffs > 0,
        "support must cast real skills during the rally"
    );
    assert_eq!(l.work.raid_pulls, 1);
    assert_eq!(l.work.raid_kills, 1);
    let pending = &s.npc_world.pending_respawns.iter()
        .find(|r| r.0.blueprint.template.raid_boss).unwrap().0;
    let due = s.sim.epoch_origin_ms + pending.at_ms as i64;
    assert_eq!(
        db.lock().unwrap().load_raid_boss_respawns().unwrap(),
        vec![(pending.blueprint.template.self_id, due)]
    );
    assert_eq!(l.work.raid_retreats, 0);
    assert_eq!(l.work.hot_npc_kills, 1);
    assert!(
        l.bots
            .iter()
            .zip(before)
            .all(|(b, exp)| b.exp > exp && b.observing_raid.is_none() && b.party_id.is_none())
    );
    assert!(l.raid_fights.is_empty() && l.parties.is_empty());
}

#[test]
fn leash_reset_clears_old_damage_and_roster_change_preserves_the_new_leader() {
    let (_dir, runtime) = setup_runtime();
    let w = &runtime.world_data;
    let mut s = runtime.state.lock().unwrap();
    let members = group(w, &runtime.store, &mut s);
    let object = boss(w, &mut s, 25);
    let now = s.epoch_now_ms();
    s.npc_world.record_npc_damage_contrib(object, 42, 25., 10.);
    assert!(busy(&s, object, &members));
    crate::game_server::npc_world::raid_boss_leash_reset_home(&mut s, object, &mut vec![]);
    assert!(!busy(&s, object, &members));
    start(&mut s, now, object, members);
    let b = &mut s.sim.living.bots[1];
    b.party_id = Some("player_group".into());
    b.activity = "party_companion".into();
    tick(w, &mut s, now + 1000, &[]);
    let b = &s.sim.living.bots[1];
    assert_eq!(b.party_id.as_deref(), Some("player_group"));
    assert_eq!(b.activity, "party_companion");
    assert!(b.observing_raid.is_none() && b.errand.is_none());
    assert!(s.sim.living.raid_fights.is_empty());
}

#[test]
fn companions_follow_live_raid_orders_respect_curse_and_yield_to_outsiders() {
    use crate::game_server::{ConnSession, bots::hot_bot_combat::is_huntable_mob};
    use l2_hot_world_core::EntitySpec;
    let (_dir, runtime) = setup_runtime();
    let w = &runtime.world_data;
    let mut s = runtime.state.lock().unwrap();
    let bot = group(w, &runtime.store, &mut s)[0];
    let boss = boss(w, &mut s, 25);
    let level = s.npc_world.npcs[&boss].template.level;
    let leader = 701;
    s.char_to_conn.insert(leader, 1);
    s.sessions.insert(1, ConnSession::new([0; 8]));
    s.sim
        .parties
        .insert_test_party(leader, 0, &[(leader, "Leader"), (bot, "Tank")]);
    let entity = EntitySpec {
        entity_id: leader as u32,
        flags: FLAG_ALIVE,
        x: 119900.,
        y: 120000.,
        z: -3000.,
        hp: 500.,
        max_hp: 500.,
        mp: 100.,
        max_mp: 100.,
        cp: 50.,
        max_cp: 50.,
        hp_regen: 0.,
        mp_regen: 0.,
        cp_regen: 0.,
        move_speed: 100.,
        aggro_radius: 0.,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    };
    s.hot_world.upsert_entity(entity).unwrap();
    let allowed = |s: &WorldState| is_huntable_mob(w, s, bot as u32, boss, 5_000);
    s.sim.living.bots[0].activity = "party_companion".into();
    assert!(!allowed(&s));
    s.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(boss);
    s.sim.living.bots[0].level = level + 8;
    assert!(allowed(&s));
    s.sim.living.bots[0].level += 1;
    assert!(!allowed(&s));
    s.sim.living.bots[0].level = level;
    s.char_to_conn.insert(702, 2);
    s.npc_world.record_npc_damage_contrib(boss, 702, 25., 500.);
    assert!(!allowed(&s));
    s.npc_world.npc_damage_contrib.clear();
    assert!(allowed(&s));
    s.hot_world.set_flags(leader as u32, 0);
    assert!(!allowed(&s));
}

#[test]
fn reserve_band_supply_trip_last_lot_and_pull_recheck() {
    for lost in [false, true] {
        let (_dir, runtime) = setup_runtime();
        let mut s = runtime.state.lock().unwrap();
        let (w, db) = (&runtime.world_data, &runtime.store);
        let ids = group(w, db, &mut s);
        let object = boss(w, &mut s, 25);
        let t = Arc::make_mut(&mut s.npc_world.npcs.get_mut(&object).unwrap().template);
        t.p_atk = 1.;
        t.p_def = 95.;
        t.max_hp = 1500.;
        t.rev_hp = 0.;
        assert!(
            s.hot_world
                .set_vitals(object, 1500., 1500., 500., 500., 0., 0.)
        );
        let mut crafter = make_bot_with_class(
            w,
            &[],
            db,
            132,
            "dwarf",
            132,
            Some(40),
            1000,
            78,
            Some(57),
            None,
            None,
        )
        .unwrap();
        crafter.activity = "crafting".into();
        crafter
            .extra_stats
            .insert("craftShop".into(), json!({"open":true}));
        (crafter.loc_x, crafter.loc_y, crafter.loc_z) = (118800, 120000, -3000);
        let shop = crafter.id;
        let cfg = s.sim.config.clone();
        let now = s.epoch_now_ms();
        let l = &mut s.sim.living;
        l.suppliers = economy::Suppliers::build(w);
        l.add_bot(crafter);
        l.refresh_workshops(w, &cfg, now);
        for &i in &[0, 3] {
            let b = &mut l.bots[i];
            assert_eq!(b.profile.as_ref().unwrap().ammo.rank, "d");
            let mut spent = crate::game_server::bots::loot::Bag::default();
            assert!(spent.spend(b, 1463, b.spare(1463)));
            b.spend_bag(spent);
        }
        let mut claims = economy::SupplyClaims::default();
        let first = &l.bots[0];
        let qty = l.bots[l.by_id[&shop]].spare(1463);
        let cost = i64::from(first.profile.as_ref().unwrap().ammo.soul);
        let mut bot = first.clone();
        bot.profile.as_mut().unwrap().max_load = 1_000_000.;
        bot.adena = 1_000_000;
        assert!(
            claims
                .plan(w, l, &bot, qty / cost, true, (120000, 120000, -3000), MARCH)
                .is_ok()
        );
        assert!(
            claims
                .plan(w, l, &l.bots[3], 5, true, (120000, 120000, -3000), MARCH)
                .is_err()
        );
        // No planning and no spending while the only boss is set aside for players.
        s.sim
            .config
            .bot_population
            .opportunistic_raid_alive_fraction = 0.5;
        tick(w, &mut s, now, &[]);
        assert_eq!(s.sim.living.work.raid_assemblies, 0);
        s.sim
            .config
            .bot_population
            .opportunistic_raid_alive_fraction = 0.;
        let now = now + REVIEW;
        tick(w, &mut s, now, &[]);
        let l = &mut s.sim.living;
        assert_eq!(l.work.raid_preparations, 1);
        assert_eq!(l.work.workshop_trades, 0);
        assert_eq!(l.work.raid_pulls, 0);
        if lost {
            let seller = &mut l.bots[l.by_id[&shop]];
            let mut debit = crate::game_server::bots::loot::Bag::default();
            assert!(debit.spend(seller, 1463, qty));
            seller.spend_bag(debit);
        }
        l.service_hunters(w, now + 20000);
        tick(w, &mut s, now + 20000, &[]);
        let l = &mut s.sim.living;
        if lost {
            assert_eq!(l.work.raid_retreats, 1);
            assert_eq!(l.work.raid_pulls, 0);
            assert_eq!(l.work.workshop_trades, 0);
            assert!(ids.iter().all(|id| l.bots[l.by_id[id]].party_id.is_none()));
            assert_eq!(l.bots[0].adena, 100_000);
            assert_eq!(
                l.bots[0].extra_stats["nativeRaidCooldownUntil"],
                now + 20000 + 1800000
            );
        } else {
            assert_eq!(l.work.workshop_trades, 2);
            assert!(l.bots[0].spare(1463) > 0 && l.bots[0].adena < 100_000);
            l.service_hunters(w, now + 40000);
            tick(w, &mut s, now + 40000, &[]);
            assert_eq!(s.sim.living.work.raid_pulls, 0);
            tick(w, &mut s, now + 40000 + PREPARE, &[]);
            assert_eq!(s.sim.living.work.raid_pulls, 1);
            assert_eq!(s.sim.living.next_raid_start_ms, now + 900_000);
        }
    }
}

#[test]
fn candidate_must_actually_rest_and_cannot_pull_with_an_unfunded_heal() {
    let (_dir, runtime) = setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let (w, db) = (&runtime.world_data, &runtime.store);
    let members = group(w, db, &mut s);
    let object = boss(w, &mut s, 25);
    let t = Arc::make_mut(&mut s.npc_world.npcs.get_mut(&object).unwrap().template);
    t.p_atk = 5.;
    t.p_def = 95.;
    t.max_hp = 4500.;
    t.rev_hp = 0.;
    assert!(
        s.hot_world
            .set_vitals(object, 4500., 4500., 500., 500., 0., 0.)
    );
    let now = s.epoch_now_ms();
    let healer = &mut s.sim.living.bots[1];
    healer.mp = 10.;
    let regen = healer.profile.as_ref().unwrap().mp_regen;
    assert!(regen > 0.);
    start(&mut s, now, object, members);
    assert_eq!(s.sim.living.bots[1].activity, "resting");
    // Mirror the real order. The living-world pass resets the hunting
    // window on non-hunters before the raid scheduler runs.
    let config = s.sim.config.clone();
    s.sim.living.wave = None;
    for step in 1..=10 {
        let at = now + step * 100;
        s.sim.living.tick(w, &config, db, at, &[]);
        tick(w, &mut s, at, &[]);
    }
    let after = s.sim.living.bots[1].mp;
    assert!(
        (after - (10. + regen * l2_stat_core::regen_state_multiplier(true, false))).abs() < 0.001
    );
    tick(w, &mut s, now + 1000, &[]);
    assert_eq!(s.sim.living.bots[1].mp, after);
    tick(w, &mut s, now + 600000, &[]);
    assert_eq!(s.sim.living.bots[1].activity, "traveling");
    let l = &mut s.sim.living;
    l.service_hunters(w, now + 640000);
    let f = l.raid_fights[0].clone();
    assert!(roster::admit(w, &s, &f).is_ok());
    for i in [1, 2] {
        let b = &mut s.sim.living.bots[i];
        b.mp = 0.;
        b.max_mp = 0.;
    }
    assert!(roster::admit(w, &s, &f).is_err());
    tick(w, &mut s, now + 640000, &[]);
    tick(w, &mut s, now + 640000 + RECOVER_WINDOW, &[]);
    assert_eq!(s.sim.living.work.raid_pulls, 0);
    assert_eq!(s.sim.living.work.raid_retreats, 1);
}

#[test]
fn approach_rotates_away_from_an_obstructed_tank_path() {
    let (_dir, runtime) = setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let center = (2500, 2500, -200);
    let plain = formation(&mut s.geodata, center, 0.).unwrap();
    let (x, y, _) = plain[0];
    let (ix, bytes) =
        crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(-200, 400, x, y);
    s.geodata.register_test_region(20, 18, ix, bytes).unwrap();
    let corrected = formation(&mut s.geodata, center, 0.).unwrap();
    assert_ne!(plain, corrected);
    for pt in corrected {
        assert_eq!(pt.2, -200);
        assert!(s.geodata.has_line_of_sight(pt, center));
    }
    assert!(s.geodata.can_walk_straight(corrected[0], center));
    assert!(formation(&mut s.geodata, (2500, 2500, 5000), 0.).is_none());
}

#[test]
fn projection_charges_only_the_disposable_preview_and_respects_the_cast_clock() {
    let (_dir, runtime) = setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let w = &runtime.world_data;
    let ids = group(w, &runtime.store, &mut s);
    let l = &s.sim.living;
    let party = ids.map(|id| &l.bots[l.by_id[&id]]);
    let before = party.map(|b| (b.mp, b.buffs.active.len(), b.buffs.cooldown.len()));
    assert!(hunt::preview_raid(w, party, 0, 1000, 0).is_none());
    let simulated = hunt::preview_raid(w, party, 0, 1000, BUFF_WINDOW as u64).unwrap();
    assert!(
        simulated
            .iter()
            .any(|b| b.mp < b.max_mp && !b.buffs.cooldown.is_empty())
    );
    assert!(simulated.iter().any(|b| !b.buffs.active.is_empty()));
    assert_eq!(
        before,
        party.map(|b| (b.mp, b.buffs.active.len(), b.buffs.cooldown.len()))
    );
}

mod epics;
