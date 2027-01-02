use super::*;
use crate::game_server::{
    bots::{self, bot_visibility},
    teleport::tests::{setup_runtime, spawn_npc_in_world},
};
const X: i32 = 120000;
const Y: i32 = 120000;
const Z: i32 = -3000;

fn leader(world: &LoadedWorldData, db: &Arc<Mutex<WorldStore>>, s: &mut WorldState) -> i64 {
    s.sim.config.bot_population.enabled = true;
    s.sim.config.clan_simulation.enabled = true;
    s.sim.config.general.progression_preset = "x1".into();
    s.sim.config.general.quest_sp_rate = Some(1.);
    let l = &mut s.sim.living;
    l.initialized = true;
    let mut b = make_bot_with_class(
        world,
        &[],
        db,
        101,
        "human",
        101,
        Some(68),
        1000,
        78,
        Some(2),
        None,
        None,
    )
    .unwrap();
    b.activity = "hunting".into();
    b.phase = "cold".into();
    b.sp = 4_300_000;
    b.party_id = None;
    b.route.clear();
    b.hp = b.max_hp;
    b.mp = b.max_mp;
    (b.loc_x, b.loc_y, b.loc_z) = (X, Y, Z);
    (b.spot_x, b.spot_y, b.spot_z) = (X - 3000, Y, Z);
    let id = b.id;
    let clan = db.lock().unwrap().create_clan("Aspirants", id).unwrap().id;
    db.lock().unwrap().set_clan_level(clan, 4).unwrap();
    b.clan_id = clan;
    l.clans.push(SimClan {
        id: clan,
        level: 4,
        leader_id: id,
        members: vec![id],
        ..Default::default()
    });
    l.add_bot(b);
    l.save_on_close(world, db, 1500);
    id
}

fn put(b: &mut BotState, id: u32, count: i64) {
    let mut change = Bag::default();
    assert!(journal::award(&mut change, b, id, count));
    b.spend_bag(change)
}

fn cond(s: &WorldState) -> u32 {
    s.sim.living.bots[0]
        .ambition
        .as_ref()
        .expect("leader active")
        .cond
}

#[test]
fn only_a_leader_at_the_right_npc_can_talk_and_a_restart_does_not_reissue_loot() {
    let (_g, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let w = &r.world_data;
    let db = &r.store;
    let id = leader(w, db, &mut s);
    let mut out = vec![];
    spawn_npc_in_world(w, &mut s, 7760, X + 3000, Y, Z);
    s.sim.living.bots[0].level = 64;
    tick(w, db, &mut s, 2000, &mut out);
    assert!(!s.sim.living.bots[0].on_ambition());
    s.sim.living.bots[0].level = 65;
    tick(w, db, &mut s, 4000, &mut out);
    assert_eq!(cond(&s), 0);
    let b = &s.sim.living.bots[0];
    assert_eq!(b.activity, "traveling");
    assert_eq!(b.spare(3866), 0);
    s.sim.living.bots[0].phase = "cold".into();
    // Handoff starts the remaining cold leg at the actor's actual position.
    s.sim.living.service_hunters(w, 4100);
    assert_eq!(s.sim.living.bots[0].loc_x, X);
    s.sim.living.service_hunters(w, 104000);
    tick(w, db, &mut s, 104000, &mut out);
    assert_eq!(cond(&s), 1);
    assert_eq!(s.sim.living.bots[0].spare(3866), 1);
    let b = &mut s.sim.living.bots[0];
    let mut q = b.ambition.take().unwrap();
    assert!(!q.talk(b, 7760, "meet_martien", false, 1., 105000));
    assert!(!q.talk(b, 7760, "start", false, 1., 105000));
    assert!(q.talk(b, 7645, "meet_martien", false, 1., 105000));
    assert_eq!(b.spare(3866), 0);
    assert!(q.talk(b, 7761, "fritz", false, 1., 106000));
    q.owned.push((42, Spawn::Fritz));
    q.target = Some(42);
    b.ambition = Some(q);
    s.sim.living.save_on_close(w, db, 107000);
    let conn = rusqlite::Connection::open(db.lock().unwrap().db_path()).unwrap();
    let text: String = conn
        .query_row(
            "SELECT statsJson FROM bot_life_state WHERE characterId=?",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    let stats: Value = serde_json::from_str(&text).unwrap();
    let mut q = Journal::restore(Some(stats["nativeAmbition"].clone()), 2000, 105000).unwrap();
    let b = &mut s.sim.living.bots[0];
    assert_eq!(q.fritz, Some(0));
    assert!(q.owned.is_empty() && q.target.is_none());
    assert!(!q.talk(b, 7761, "fritz", false, 1., 2000));
    assert_eq!(b.spare(3840), 3);
    b.clan_id = 0;
    assert!(!q.talk(b, 7762, "lutz", false, 1., 3000));
    b.ambition = Some(q);
    tick(w, db, &mut s, 109000, &mut out);
    assert!(!s.sim.living.bots[0].on_ambition());
    assert!(s.sim.living.ambition.idle());
}

#[test]
fn real_ambushes_coffer_and_level_five_use_the_combat_and_warehouse_paths_once() {
    let (_g, r) = setup_runtime();
    let w = &r.world_data;
    let db = &r.store;
    let mut s = r.state.lock().unwrap();
    let id = leader(w, db, &mut s);
    for (_, npc) in AMBITION_NPC {
        if npc != 7765 {
            spawn_npc_in_world(w, &mut s, npc, X + 50, Y, Z);
        }
    }
    let keeper = spawn_npc_in_world(w, &mut s, 5181, X + 50, Y, Z);
    spawn_npc_in_world(w, &mut s, AMBITION_MANAGER_NPC, X + 60, Y, Z);
    let mut out = vec![];
    let mut now = 2000i64;
    let drive = |s: &mut WorldState, now: &mut i64, out: &mut Vec<OutboundCmd>| {
        *now += 2000;
        tick(w, db, s, *now, out);
        bot_visibility::sync_visible_bots(w, db, s, *now as u64, 2500., out);
    };
    drive(&mut s, &mut now, &mut out);
    assert_eq!(cond(&s), 1);
    assert!(s.sim.living.bot_visibility.is_tracked(id));
    drive(&mut s, &mut now, &mut out);
    assert_eq!(cond(&s), 2);
    // The two ordinary random-drop counters are covered by the core tests.
    // Preload only those stacks, never the guaranteed corpse or ambush drops.
    for item in [3841, 3842] {
        put(&mut s.sim.living.bots[0], item, 10)
    }
    for _ in 0..2 {
        drive(&mut s, &mut now, &mut out);
        for _ in 0..2 {
            drive(&mut s, &mut now, &mut out);
            let object = objective(&s.sim.living.bots[0]).expect("live Blitz Wyrm");
            assert_eq!(s.npc_world.npcs[&object].template.self_id, 5178);
            assert!(quest_target(&s, &s.sim.living.bots[0], object));
            assert!(bots::hot_bot_combat::is_huntable_mob(
                w, &s, id as u32, object, now as u64
            ));
            assert!(!bots::hot_bot_combat::is_huntable_mob(
                w,
                &s,
                (id + 1) as u32,
                object,
                now as u64
            ));
            assert!(bots::test_hit(
                w,
                db,
                &mut s,
                id,
                object,
                i32::MAX,
                false,
                now as u64,
                now as u64,
                &mut out
            ));
            assert!(!bots::test_hit(
                w,
                db,
                &mut s,
                id,
                object,
                i32::MAX,
                false,
                now as u64,
                now as u64,
                &mut out
            ));
        }
    }
    drive(&mut s, &mut now, &mut out);
    for item in [3839, 3840, 3841, 3842] {
        assert_eq!(s.sim.living.bots[0].spare(item), 10)
    }
    for n in 3..=5 {
        drive(&mut s, &mut now, &mut out);
        assert_eq!(cond(&s), n)
    }
    for item in [3844, 3846] {
        put(&mut s.sim.living.bots[0], item, 10)
    }
    for n in 6..=10 {
        drive(&mut s, &mut now, &mut out);
        assert_eq!(cond(&s), n)
    }
    let b = &mut s.sim.living.bots[0];
    put(b, 3847, 6);
    let mut q = b.ambition.take().unwrap();
    assert!(!q.talk(b, 7765, "coffer", false, 1., now));
    b.ambition = Some(q);
    drive(&mut s, &mut now, &mut out);
    assert_eq!(objective(&s.sim.living.bots[0]), Some(keeper));
    assert!(bots::hot_bot_combat::is_huntable_mob(
        w, &s, id as u32, keeper, now as u64
    ));
    assert!(bots::test_hit(
        w,
        db,
        &mut s,
        id,
        keeper,
        i32::MAX,
        false,
        now as u64,
        now as u64,
        &mut out
    ));
    for n in 11..=12 {
        drive(&mut s, &mut now, &mut out);
        assert_eq!(cond(&s), n)
    }
    let before = s.sim.living.bots[0].sp;
    drive(&mut s, &mut now, &mut out);
    assert_eq!(cond(&s), 13);
    assert_eq!(s.sim.living.bots[0].spare(3870), 1);
    assert_eq!(s.sim.living.bots[0].sp, before + 250000);
    s.sim.living.review_finances(w, db, now);
    assert_eq!(s.sim.living.clans[0].level, 4);
    drive(&mut s, &mut now, &mut out);
    assert_eq!(s.sim.living.clans[0].level, 5);
    assert_eq!(s.sim.living.bots[0].sp, before + 250000 - 3500000);
    assert_eq!(s.sim.living.work.ambition_seals, 1);
    assert_eq!(s.sim.living.work.ambition_drops, 4);
    assert_eq!(s.sim.living.work.clan_proofs, 1);
    for (_, item) in l2_clan_core::clan_rules_ext::AMBITION_ITEM {
        assert_eq!(s.sim.living.bots[0].spare(item), 0)
    }
    s.sim.living.save_on_close(w, db, now + 2000);
    assert!(
        !db.lock()
            .unwrap()
            .load_items(id)
            .unwrap()
            .iter()
            .any(|r| r.self_id == 3870)
    );
    assert_eq!(
        db.lock().unwrap().character_by_id(id).unwrap().sp,
        before + 250000 - 3500000
    );
}

#[test]
fn a_respawned_thunder_wyrm_replaces_the_old_object_in_an_ongoing_quest() {
    use crate::data_loader::{NpcSpawnCoord, SpawnPeriod};
    let (_g, r) = setup_runtime();
    let w = &r.world_data;
    let db = &r.store;
    let mut guard = r.state.lock().unwrap();
    let s = &mut *guard;
    leader(w, db, s);
    let mut out = vec![];
    for (_, npc) in AMBITION_NPC {
        if npc != 7765 {
            spawn_npc_in_world(w, s, npc, X + 50, Y, Z);
        }
    }
    let bp = Arc::new(npc_world::SpawnBlueprint {
        template: Arc::clone(&w.npc_templates[&243]),
        fixed_coord: Some(NpcSpawnCoord {
            loc_x: X + 80,
            loc_y: Y,
            loc_z: Z,
            head: 0,
        }),
        bounds: Arc::from([]),
        respawn_sec: 60,
        bias_sec: 0,
        period: SpawnPeriod::Always,
        aggro_radius: 0.,
        clan_name: Arc::from(""),
        help_radius: 0.,
        has_spoils: false,
    });
    let spawn = |s: &mut WorldState| {
        npc_world::spawn_instance_from_blueprint(
            &mut s.npc_world,
            &mut s.hot_world,
            &mut s.aoi_grid,
            &bp,
        )
        .unwrap()
        .0
    };
    let first = spawn(s);
    for now in [4000, 6000] {
        tick(w, db, s, now, &mut out);
        bot_visibility::sync_visible_bots(w, db, s, now as u64, 2500., &mut out);
    }
    assert_eq!(cond(s), 2);
    for (item, count) in [(3841, 10), (3842, 9)] {
        put(&mut s.sim.living.bots[0], item, count);
    }
    tick(w, db, s, 8000, &mut out);
    assert_eq!(objective(&s.sim.living.bots[0]), Some(first));
    s.npc_world.remove_npc_runtime_state(first);
    assert!(s.npc_world.clan_quest_sources[&243].is_empty());
    tick(w, db, s, 10000, &mut out);
    assert_eq!(objective(&s.sim.living.bots[0]), None);
    let next = spawn(s);
    assert_ne!(first, next);
    tick(w, db, s, 14000, &mut out);
    assert_eq!(objective(&s.sim.living.bots[0]), Some(next));
    assert_eq!(s.npc_world.clan_quest_sources[&243], [next]);
    assert_eq!(s.sim.living.bots[0].spare(3842), 9);
    s.npc_world.clear();
    assert!(s.npc_world.clan_quest_sources.is_empty());
}

#[test]
fn golem_death_returns_to_the_field_and_retries_the_same_attempt_after_cooldown() {
    let (_g, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let w = &r.world_data;
    let db = &r.store;
    leader(w, db, &mut s);
    let mut out = vec![];
    tick(w, db, &mut s, 2_000, &mut out);
    let b = &mut s.sim.living.bots[0];
    put(b, 3843, 1);
    let q = b.ambition.as_mut().unwrap();
    q.cond = 5;
    let attempt = q.attempt;
    bots::revival::mark_dead(b, 3_000);
    tick(w, db, &mut s, 3_100, &mut out);
    let b = &s.sim.living.bots[0];
    let retry = b.ambition.as_ref().unwrap().retry;
    assert!(b.dead && !b.on_ambition() && b.errand.is_none());
    assert!(retry > 3_100);
    assert_eq!(s.sim.living.work.ambition_deaths, 1);
    s.sim.living.restart_due(w, 12_000, 78);
    let b = &mut s.sim.living.bots[0];
    assert_eq!(b.activity, "traveling");
    b.phase = "cold".into();
    s.sim.living.service_hunters(w, 13_000);
    s.sim.living.service_hunters(w, 120_000);
    let l = &s.sim.living;
    assert_eq!(l.bots[0].activity, "hunting");
    assert!(!l.applicant(0, &l.clans[0], retry - 1));
    tick(w, db, &mut s, retry.max(121_000), &mut out);
    let b = &s.sim.living.bots[0];
    assert!(b.on_ambition());
    assert_eq!(b.ambition.as_ref().unwrap().attempt, attempt);
    assert_eq!(cond(&s), 5);
    assert_eq!(b.spare(3843), 1);
}

#[test]
fn a_leader_chooses_a_lone_giant_then_holds_the_pull_and_respects_competing_claims() {
    let (_g, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let w = &r.world_data;
    let db = &r.store;
    leader(w, db, &mut s);
    let mut out = vec![];
    tick(w, db, &mut s, 2_000, &mut out);
    let b = &mut s.sim.living.bots[0];
    put(b, 3843, 1);
    b.ambition.as_mut().unwrap().cond = 5;
    let scout = spawn_npc_in_world(w, &mut s, 656, X + 150, Y, Z);
    let group = spawn_npc_in_world(w, &mut s, 654, X + 200, Y, Z);
    let lone = spawn_npc_in_world(w, &mut s, 654, X - 1000, Y, Z);
    tick(w, db, &mut s, 6_000, &mut out);
    assert_eq!(objective(&s.sim.living.bots[0]), Some(lone));
    // A closer isolated soldier appears during the pull.
    let new = spawn_npc_in_world(w, &mut s, 654, X - 650, Y, Z);
    tick(w, db, &mut s, 8_000, &mut out);
    assert_eq!(objective(&s.sim.living.bots[0]), Some(lone));
    s.sim.living.bot_visibility.npc_claims.insert(lone, 88);
    tick(w, db, &mut s, 10_000, &mut out);
    assert_eq!(objective(&s.sim.living.bots[0]), Some(new));
    s.npc_world.remove_npc_runtime_state(new);
    s.npc_world.remove_npc_runtime_state(group);
    tick(w, db, &mut s, 12_000, &mut out);
    assert_eq!(objective(&s.sim.living.bots[0]), Some(scout));
}

#[test]
fn distant_quest_march_ends_outside_melee_and_inside_pull_range() {
    let (_g, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let w = &r.world_data;
    let db = &r.store;
    leader(w, db, &mut s);
    let mut out = vec![];
    tick(w, db, &mut s, 2000, &mut out);
    s.sim.living.bots[0].ambition.as_mut().unwrap().cond = 5;
    let id = spawn_npc_in_world(w, &mut s, 654, X + 5000, Y, Z);
    tick(w, db, &mut s, 6000, &mut out);
    assert_eq!(s.sim.living.bots[0].activity, "traveling");
    // No spectators. The first cold tick takes over the unfinished trip.
    s.sim.living.bots[0].phase = "cold".into();
    s.sim.living.service_hunters(w, 7_000);
    s.sim.living.service_hunters(w, 120_000);
    tick(w, db, &mut s, 121_000, &mut out);
    let b = &s.sim.living.bots[0];
    assert!((X + 3800..X + 4800).contains(&b.loc_x), "{}", b.loc_x);
    assert_eq!(objective(b), Some(id));
}
