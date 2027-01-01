use super::*;
use crate::game_server::{
    GameRuntime,
    bots::{living_world::make_bot_with_class, profile},
    teleport::tests::setup_runtime,
};
use crate::persistence::ItemRecord;
mod finance;
mod hall;

// Same classes, grade split, and equipment as test_castle_siege.js. Every
// spell is learned by the server's class tree, not injected into the plan.
const CLASSES: [u32; 27] = [
    5, 57, 57, 30, 17, 21, 34, 46, 33, 43, 9, 9, 12, 12, 40, 40, 17, 9, 33, 16, 2, 46, 5, 2, 34,
    17, 46,
];
const B: &[u32] = &[79, 2376, 2379, 2415, 5714, 5730];
const C: &[u32] = &[135, 356, 2414, 2462, 2438];

pub(super) fn equip(w: &LoadedWorldData, b: &mut BotState, gear: &[u32]) {
    let mut kit = b.profile.as_ref().unwrap().kit.clone();
    kit.items.retain(|i| !i.equipped);
    for &id in gear {
        let info = w.static_world.get_item(id).unwrap();
        kit.items.push(ItemRecord {
            id: -(id as i64),
            self_id: id,
            name: String::new(),
            amount: 1,
            enchant: 0,
            equipped: true,
            slot: info.slot as i32,
            class1: 0,
            class2: 0,
        });
    }
    profile::refresh(b, w, kit, &[], true);
    b.hp = b.max_hp;
    b.mp = b.max_mp;
}

pub(super) fn company(
    rt: &GameRuntime,
    s: &mut WorldState,
    level: i32,
    grades: usize,
    classes: &[u32],
) -> i64 {
    make_company(rt, s, level, Some(grades), classes)
}

fn make_company(
    rt: &GameRuntime,
    s: &mut WorldState,
    level: i32,
    grades: Option<usize>,
    classes: &[u32],
) -> i64 {
    let w = &rt.world_data;
    let now = s.epoch_now_ms();
    s.sim.config.bot_population.enabled = true;
    s.sim.config.sieges.enabled = true;
    s.sim.config.sieges.bot_sieges = true;
    castle::ensure_castles_initialized(&mut s.sim, &rt.store, now);
    let l = &mut s.sim.living;
    l.initialized = true;
    let mut c = SimClan {
        level: 4,
        ..Default::default()
    };
    c.name = format!("Siege{}", l.clans.len());
    let first = l.bots.len();
    for (i, &class) in classes.iter().enumerate() {
        let seq = 401 + l.bots.len() as u64;
        let mut b = make_bot_with_class(
            w,
            &[],
            &rt.store,
            seq,
            "human",
            seq,
            Some(level),
            now,
            78,
            Some(class),
            None,
            None,
        )
        .unwrap();
        b.activity = "hunting".into();
        b.phase = "cold".into();
        b.party_id = None;
        b.route.clear();
        b.afk_shop = None;
        b.merchant_title = None;
        b.karma = 0;
        b.adena = 4_000_000;
        (b.loc_x, b.loc_y, b.loc_z) = (-16240, 116360, -3144);
        (b.spot_x, b.spot_y, b.spot_z) = (-15800, 116900, -3144);
        super::super::living_world::stop_bot_movement(&mut b, now);
        let mut db = rt.store.lock().unwrap();
        if i == 0 {
            c.leader_id = b.id;
            c.id = db.create_clan(&c.name, b.id).unwrap().id;
            db.set_clan_level(c.id, 4).unwrap();
            db.conn_execute_for_test(&format!("INSERT OR REPLACE INTO clan_simulation_clans(clanId,mode,createdAt,updatedAt) VALUES({},'autonomous',1,1)",c.id));
        } else {
            assert!(db.add_clan_member(b.id, c.id, 0).unwrap());
        }
        b.clan_id = c.id;
        c.members.push(b.id);
        l.add_bot(b);
    }
    let id = c.id;
    l.clans.push(c);
    l.save_on_close(w, &rt.store, now);
    if let Some(grades) = grades {
        for (i, b) in l.bots[first..].iter_mut().enumerate() {
            equip(w, b, if i < grades { B } else { C });
        }
    }
    id
}
fn in_window(s: &mut WorldState, now: i64) {
    for c in &mut s.sim.sieges {
        c.starts_at = now + if c.id == 1 { 7_200_000 } else { 7 * 86_400_000 };
        c.ends_at = c.starts_at + 7_200_000;
        c.active = false;
        c.lead_ms = 60_000;
        c.registrations.clear();
    }
}

#[test]
fn mixed_gear_gludio_passes_dion_fails_then_filing_roundtrips_and_late_mixed_clan_is_refused() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let id = company(&rt, &mut s, 65, 12, &CLASSES);
    let l = &s.sim.living;
    let r = Roster::read(&rt.world_data, l, &l.clans[0]).unwrap();
    let total: f64 = r.members.iter().map(|m| m.strength).sum();
    assert!(
        (total - 20.25).abs() < 1e-8,
        "strength {total}, {:?}",
        r.members
    );
    let levels = strength_requirements(|id| rt.world_data.npc_templates.get(&id).map(|n| n.level));
    assert!((levels[5] - 35.81734317343175).abs() < 1e-8, "{levels:?}");
    let plan = r
        .attack(campaign(1).unwrap(), levels[1], 7_200_000)
        .unwrap_or_else(|| panic!("{:?}", r.members));
    assert_eq!(plan.parties.len(), 3);
    assert_eq!(plan.engineers.len(), 2);
    assert!(
        r.attack(campaign(2).unwrap(), levels[2], 7_200_000)
            .is_none()
    );
    in_window(&mut s, now);
    {
        let _writer = rt.store.lock().unwrap();
        tick(&rt.world_data, &rt.store, &mut s, now);
        assert!(s.sim.sieges[0].registrations.is_empty());
    }
    tick(&rt.world_data, &rt.store, &mut s, now + 250);
    assert_eq!(
        s.sim.sieges[0].registrations,
        [(id, "attacker".to_string())]
    );
    let mut fresh = crate::game_server::simulation::WorldSim::new(s.sim.config.clone(), 0);
    castle::ensure_castles_initialized(&mut fresh, &rt.store, now + 1_000);
    assert_eq!(fresh.sieges[0].registrations, s.sim.sieges[0].registrations);
    let human =
        crate::game_server::clan::tests::spawn_clan_player(&rt, &mut s, 1, "human", "Human", 68);
    assert!(
        rt.store
            .lock()
            .unwrap()
            .add_clan_member(human, id, 0)
            .unwrap()
    );
    s.sim.sieges[0].registrations.clear();
    rt.store
        .lock()
        .unwrap()
        .save_castle_siege_registrations(1, &[])
        .unwrap();
    tick(&rt.world_data, &rt.store, &mut s, now + 60_000);
    assert!(
        s.sim.sieges[0].registrations.is_empty(),
        "a new human member invalidates cached admission"
    );
}

#[test]
fn olympiad_bots_skip_both_attacker_and_defender_muster() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let attacker = company(&rt, &mut s, 65, 2, &[5, 2]);
    let defender = company(&rt, &mut s, 65, 2, &[5, 2]);
    s.sim.sieges[0].owner_clan_id = Some(defender);
    for i in [1, 3] {
        let bot = &mut s.sim.living.bots[i];
        bot.activity = "olympiad".into();
        bot.route = vec![(12345, 67890, 0)];
    }
    assemble(&rt, &mut s, attacker, now);
    // The director admits at most one clan per tick.
    tick(&rt.world_data, &rt.store, &mut s, now + 1000);
    let l = &s.sim.living;
    for i in [0, 2] {
        let leader = &l.bots[i];
        assert_eq!(leader.activity, "siege");
        assert!(l.siege.group(leader.id).is_some());
        let absent = &l.bots[i + 1];
        assert_eq!(absent.activity, "olympiad");
        assert_eq!(absent.route, [(12345, 67890, 0)]);
        assert!(l.siege.group(absent.id).is_none());
    }
}

pub(super) fn assemble(rt: &GameRuntime, s: &mut WorldState, id: i64, now: i64) {
    in_window(s, now);
    let c = &mut s.sim.sieges[0];
    assert_eq!(c.id, 1);
    c.active = true;
    c.starts_at = now - 1_000;
    c.ends_at = now + 7_200_000;
    c.registrations.push((id, "attacker".into()));
    castle::ensure_castle_doors(s, 1);
    castle::ensure_castle_structures(&rt.world_data, s, 1);
    tick(&rt.world_data, &rt.store, s, now);
    sync(rt, s, now);
}

pub(super) fn sync(rt: &GameRuntime, s: &mut WorldState, now: i64) {
    crate::game_server::bots::sync_visible_bots(
        &rt.world_data,
        &rt.store,
        s,
        now as u64,
        2400.,
        &mut Vec::new(),
    );
}

pub(super) fn shift(s: &mut WorldState, id: i64, p: (i32, i32, i32)) {
    let idx = s.sim.living.by_id[&id];
    let b = &mut s.sim.living.bots[idx];
    (b.loc_x, b.loc_y, b.loc_z) = p;
    assert!(
        s.hot_world
            .set_position(id as u32, p.0 as f32, p.1 as f32, p.2 as f32)
    );
}

#[test]
fn autonomous_commander_uses_live_artifact_permissions_and_sqlite_even_without_a_viewer() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 4, &[5, 16, 2, 17]);
    let lead = s.sim.living.bots[0].id;
    let member = s.sim.living.bots[1].id;
    s.sim.living.bots[2].activity = "party_companion".into();
    s.sim.living.bots[3].activity = "merchant".into();
    assemble(&rt, &mut s, clan, now);
    assert!(s.sessions.is_empty());
    assert_eq!(s.sim.living.siege.assigned.len(), 2);
    assert!(s.sim.living.siege.group(lead).unwrap().contains(&member));
    let mut out = Vec::new();
    let actor = castle::SiegeCaster::Bot(lead as u32);
    let other = castle::SiegeCaster::Bot(member as u32);
    let hq = rules::HEADQUARTERS as u32;
    let seal = rules::SEAL as u32;
    let artifact = s.npc_world.siege_runtime.artifacts[&1][0].object_id;
    let outer = s.npc_world.siege_runtime.door_by_catalog_id[&19210001];
    let validate = |s: &mut WorldState, caster, id, target| {
        castle::validate_siege_skill_target_for(&rt.world_data, &rt.store, s, caster, id, target)
            .is_ok()
    };
    assert!(!validate(&mut s, other, hq, 0));
    assert!(validate(&mut s, actor, hq, 0));
    castle::apply_siege_skill_landing_for(
        &rt.world_data,
        &rt.store,
        &mut s,
        actor,
        hq,
        0,
        &mut out,
    )
    .unwrap();
    assert!(castle::has_alive_hq_for_clan(&s, 1, clan));
    assert!(!validate(&mut s, actor, hq, 0));
    assert!(!validate(&mut s, actor, seal, artifact));
    shift(&mut s, lead, (-18113, 108032, -2480));
    assert!(
        !validate(&mut s, actor, seal, artifact),
        "an intact outer gate blocks the seal"
    );
    shift(&mut s, member, (-18416, 113093, -2768));
    assert!(castle::apply_damage_to_door(&mut s, member as u32, outer, i32::MAX, &mut out) > 0);
    assert!(
        !validate(&mut s, actor, seal, artifact),
        "life towers still protect the route"
    );
    let towers: Vec<_> = s
        .npc_world
        .siege_runtime
        .towers
        .values()
        .filter(|t| t.is_life_tower)
        .map(|t| t.object_id)
        .collect();
    assert!(!towers.is_empty());
    for tower in towers {
        castle::on_siege_npc_killed(&mut s, tower, now as u64);
    }
    assert!(validate(&mut s, actor, seal, artifact));
    s.sim.living.bots[0].dead = true;
    assert!(
        castle::apply_siege_skill_landing_for(
            &rt.world_data,
            &rt.store,
            &mut s,
            actor,
            seal,
            artifact,
            &mut out
        )
        .is_err()
    );
    assert_eq!(s.sim.sieges[0].owner_clan_id, None);
    s.sim.living.bots[0].dead = false;
    castle::apply_siege_skill_landing_for(
        &rt.world_data,
        &rt.store,
        &mut s,
        actor,
        seal,
        artifact,
        &mut out,
    )
    .unwrap();
    assert_eq!(s.sim.sieges[0].owner_clan_id, Some(clan));
    assert!(s.sim.sieges[0].registrations.is_empty());
    assert!(s.npc_world.siege_runtime.guards.is_empty());
    assert!(!castle::has_alive_hq_for_clan(&s, 1, clan));
    assert!(!s.npc_world.siege_runtime.doors[&outer].is_destroyed());
    let mut fresh = crate::game_server::simulation::WorldSim::new(s.sim.config.clone(), 0);
    castle::ensure_castles_initialized(&mut fresh, &rt.store, now + 1_000);
    assert_eq!(fresh.sieges[0].owner_clan_id, Some(clan));
    tick(&rt.world_data, &rt.store, &mut s, now + 1_000);
    assert_eq!(
        s.sim.living.siege.armies[0].side,
        castle::SiegeFaction::Defender
    );
    let end = s.sim.sieges[0].ends_at;
    tick(&rt.world_data, &rt.store, &mut s, end);
    sync(&rt, &mut s, end);
    assert!(s.sim.living.siege.armies.is_empty());
    assert!(s.sim.living.siege.assigned.is_empty());
    assert_eq!(s.sim.living.bots[0].activity, "hunting");
    assert_eq!(s.sim.living.bots[2].activity, "party_companion");
    assert_eq!(s.sim.living.bots[3].activity, "merchant");
    assert!(!s.sim.living.bot_visibility.is_tracked(lead));
}

pub(super) fn add(b: &mut BotState, item: u32, count: i64) {
    b.bag.push(crate::persistence::AddItemSpec {
        self_id: item,
        amount: count,
        stackable: true,
        slot: 0,
        enchant: 0,
        name: String::new(),
    })
}

fn run_second(rt: &GameRuntime, s: &mut WorldState, at: u64) {
    let w = &rt.world_data;
    let db = &rt.store;
    s.sim.manual_now_ms = Some(at);
    let now = s.epoch_now_ms();
    crate::game_server::bots::tick_living_world(w, db, &mut s.sim, now, &[], &[]);
    tick(w, db, s, now);
    sync(rt, s, now);
    for i in 0..4 {
        let t = at + 250 * i;
        s.sim.manual_now_ms = Some(t);
        let epoch = s.epoch_now_ms() as u64;
        crate::game_server::combat::tick_combat(w, db, s, t, &mut Vec::new());
        super::super::hot_bot_combat::tick_bot_pve_combat(w, db, s, epoch, t, &mut Vec::new());
    }
}

fn describe(s: &WorldState, id: i64) -> String {
    let l = &s.sim.living;
    let b = &l.bots[l.by_id[&id]];
    let Some(m) = l.siege.member(id) else {
        return format!("{id} {} absent", b.activity);
    };
    let pos = fight::location(b);
    let target = (b.target_x, b.target_y, b.target_z);
    let pve = l
        .bot_visibility
        .pve
        .get(&id)
        .map(|p| (p.target_npc_id, p.next_action_ms, p.casting()));
    let hp = m
        .action
        .npc()
        .and_then(|id| s.hot_world.get_entity(id).map(|n| (n.hp, n.x, n.y, n.z)));
    format!(
        "{} {} {pos:?} ->{target:?} hp={:.0} mp={:.0} step {} {:?} cast={} pve={pve:?} npc={hp:?}",
        id,
        b.activity,
        b.hp,
        b.mp,
        m.progress,
        m.action,
        m.cast.is_some()
    )
}

#[test]
fn unobserved_clan_walks_from_camp_through_both_gates_and_towers_and_finishes_a_timed_seal() {
    gludio(true);
}

#[test]
#[ignore = "full unscaled 2h siege, run explicitly during bot balance checks"]
fn standard_gludio_doors_require_real_swing_cycles() {
    gludio(false);
}
fn gludio(quick: bool) {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let now = s.epoch_now_ms();
    let clan = if quick {
        company(&rt, &mut s, 65, 9, &CLASSES[..9])
    } else {
        company(&rt, &mut s, 65, 12, &CLASSES)
    };
    let l = &mut s.sim.living;
    l.wave = None;
    l.next_clan_review_ms = i64::MAX;
    l.next_persist_ms = i64::MAX;
    let lead = l.bots[0].id;
    add(&mut l.bots[0], 2131, 300);
    let count = l.bots[0].spare(2131);
    assemble(&rt, &mut s, clan, now);
    let rt_siege = &mut s.npc_world.siege_runtime;
    if quick {
        for door in rt_siege.doors.values_mut() {
            door.hp = 500
        }
    }
    let outer = rt_siege.door_by_catalog_id[&19210001];
    let inner = rt_siege.door_by_catalog_id[&19210005];
    let mut milestones = [None; 5];
    let mut destroyed = 0;
    for sec in 0..if quick { 2_000 } else { 7195 } {
        run_second(&rt, &mut s, 10_000 + sec * 1000);
        let sr = &s.npc_world.siege_runtime;
        if sec % 600 == 599 {
            eprintln!(
                "t={sec}, outer={} inner={} {} swings={}",
                sr.doors[&outer].hp,
                sr.doors[&inner].hp,
                describe(&s, lead),
                s.sim.living.work.hot_swings
            );
        }
        destroyed = destroyed.max(
            sr.towers
                .values()
                .filter(|t| t.castle_id == 1 && t.is_life_tower && !t.alive)
                .count(),
        );
        let checkpoints = [
            castle::has_alive_hq_for_clan(&s, 1, clan),
            sr.doors[&outer].is_destroyed(),
            sr.doors[&inner].is_destroyed(),
            s.sim
                .living
                .siege
                .member(lead)
                .is_some_and(|m| m.progress > 5 && m.cast.is_some()),
            s.sim.sieges[0].owner_clan_id == Some(clan),
        ];
        for (event, done) in milestones.iter_mut().zip(checkpoints) {
            if done && event.is_none() {
                *event = Some(sec)
            }
        }
        if milestones[4].is_some() {
            break;
        }
    }
    let diagnostic = || {
        s.sim
            .living
            .bots
            .iter()
            .take(5)
            .map(|b| describe(&s, b.id))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(
        milestones.iter().all(|m| m.is_some()),
        "{milestones:?}\n{}",
        diagnostic()
    );
    let [hq, outer, inner, seal, won] = milestones.map(Option::unwrap);
    assert!(
        hq >= 4 && outer > hq && inner > outer && seal > inner && won >= seal + 179,
        "{milestones:?}"
    );
    assert_eq!(s.sim.living.bots[0].spare(2131), count - 300);
    assert_eq!(destroyed, 3, "all three life towers fell before capture");
    assert_eq!(
        s.npc_world
            .siege_runtime
            .towers
            .values()
            .filter(|t| t.castle_id == 1 && t.is_life_tower && t.alive)
            .count(),
        3,
        "the new owner gets fresh crystals"
    );
    assert!(s.sessions.is_empty());
    eprintln!("Gludio siege times in seconds {milestones:?}");
}

#[test]
fn garrison_scans_by_weapon_radius_checks_grace_leash_and_cancels_swing_on_capture() {
    use crate::game_server::combat::{enter_guard_combat, tick_combat};
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 9, &CLASSES[..9]);
    assemble(&rt, &mut s, clan, now);
    let id = s.sim.living.bots[0].id;
    let target = id as u32;
    assert_eq!(
        castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(1)),
        1
    );
    let g = s.npc_world.siege_runtime.guards[0].clone();
    let guard = g.object_id.unwrap();
    let p = (g.x as i32, g.y as i32, g.z as i32);
    let mut out = vec![];
    let near = (p.0 + 6, p.1, p.2);
    shift(&mut s, id, near);
    assert!(castle::guards::may_hit(&s, guard, target));
    castle::guards::acquire(&mut s, 19_999, &mut out);
    assert!(s.npc_world.npcs[&guard].combat.is_none(), "spawn grace");
    let range = s.npc_world.npcs[&guard].template.atk_radius;
    shift(&mut s, id, (p.0, p.1, p.2 + range + 110));
    castle::guards::acquire(&mut s, 20_000, &mut out);
    assert!(s.npc_world.npcs[&guard].combat.is_none(), "floor");
    shift(&mut s, id, (p.0, p.1 + 1801, p.2));
    assert!(!castle::guards::may_hit(&s, guard, target));
    enter_guard_combat(&mut s, guard, target, 20_000, &mut out);
    assert!(
        s.npc_world.npcs[&guard].combat.is_none(),
        "leash also applies to retaliation"
    );
    shift(&mut s, id, near);
    s.sim.sieges[0].registrations.clear();
    enter_guard_combat(&mut s, guard, target, 20_000, &mut out);
    assert!(s.npc_world.npcs[&guard].combat.is_none(), "civilian");
    s.sim.sieges[0]
        .registrations
        .push((clan, "attacker".into()));
    let health = s.sim.living.bots[0].hp;
    let mut swung = false;
    for i in 0..100 {
        tick_combat(
            &rt.world_data,
            &rt.store,
            &mut s,
            20_000 + i * 250,
            &mut out,
        );
        let c = s.npc_world.npcs[&guard]
            .combat
            .expect("eligible guard must engage");
        assert_eq!(c.target_id, target);
        if s.sim.living.bots[0].hp < health && c.pending_hit.is_some() {
            swung = true;
            break;
        }
    }
    assert!(
        swung,
        "guard must damage an unobserved attacker and begin another swing"
    );
    let before = s.sim.living.bots[0].hp;
    s.sim.sieges[0].owner_clan_id = Some(clan);
    assert!(!castle::guards::may_hit(&s, guard, target));
    tick_combat(&rt.world_data, &rt.store, &mut s, 60_000, &mut out);
    assert!(s.npc_world.npcs[&guard].combat.is_none(), "new owner");
    assert_eq!(s.sim.living.bots[0].hp, before);
    assert!(out.is_empty());
}

fn lethal(rt: &GameRuntime, s: &mut WorldState, idx: usize, guard: u32, at: u64) {
    s.sim.manual_now_ms = Some(at);
    let b = &s.sim.living.bots[idx];
    let (target, before) = (b.id as u32, b.exp);
    let ctx = super::super::revival::penalty_context(&rt.world_data, s, idx, guard);
    assert!(ctx.siege_participant && ctx.killer_siege_npc);
    assert!(
        crate::game_server::combat::apply_damage_with_stats(
            &rt.world_data,
            &rt.store,
            s,
            guard,
            target,
            100000,
            at,
            &mut vec![]
        ) > 0
    );
    let b = &s.sim.living.bots[idx];
    assert!(b.dead);
    assert_eq!(b.exp, before);
    assert_eq!(b.respawn_at_ms, s.epoch_now_ms() + 12_000);
}

#[test]
fn delayed_restart_uses_only_a_surviving_flag_then_the_real_town_exit() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 2, &[5, 2]);
    let lead = s.sim.living.bots[0].id;
    let member = s.sim.living.bots[1].id;
    assemble(&rt, &mut s, clan, now);
    castle::apply_siege_skill_landing_for(
        &rt.world_data,
        &rt.store,
        &mut s,
        castle::SiegeCaster::Bot(lead as u32),
        rules::HEADQUARTERS as u32,
        0,
        &mut vec![],
    )
    .unwrap();
    let (&flag, _) = s
        .npc_world
        .siege_runtime
        .hq_by_object_id
        .iter()
        .find(|(_, owner)| **owner == (1, clan))
        .unwrap();
    let field = (-18416, 113093, -2768);
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(1));
    let guard = s.npc_world.siege_runtime.guards[0].object_id.unwrap();
    for i in 0..2 {
        let at = 10_000 + i * 20_000;
        let t = now + i as i64 * 20_000;
        shift(&mut s, member, field);
        lethal(&rt, &mut s, 1, guard, at);
        let flag_pos =
            castle::can_restart_at_hq(&s, clan, field.0.into(), field.1.into(), field.2.into())
                .unwrap();
        if i == 1 {
            castle::on_siege_npc_killed(&mut s, flag, at + 6000);
        }
        tick(&rt.world_data, &rt.store, &mut s, t + 11_999);
        assert!(s.sim.living.bots[1].dead);
        s.sim.manual_now_ms = Some(at + 12_000);
        crate::game_server::bots::tick_living_world(
            &rt.world_data,
            &rt.store,
            &mut s.sim,
            t + 12_000,
            &[],
            &[],
        );
        assert!(
            s.sim.living.bots[1].dead,
            "generic restart cannot bypass the siege"
        );
        tick(&rt.world_data, &rt.store, &mut s, t + 12_000);
        sync(&rt, &mut s, t + 12_000);
        let b = &s.sim.living.bots[1];
        let expected = if i == 0 {
            flag_pos
        } else {
            (-80752, 149776, -3040)
        };
        assert_eq!(fight::location(b), expected);
        assert_eq!(b.activity, "siege");
        assert!(!b.dead && (b.hp - b.max_hp * 0.7).abs() <= 1.);
        let snap = s.hot_world.get_entity(member as u32).unwrap();
        assert_ne!(snap.flags & l2_hot_world_core::FLAG_ALIVE, 0);
        assert_eq!((snap.x as i32, snap.y as i32, snap.z as i32), expected);
    }
}

#[test]
fn captured_defenders_use_timed_shared_mass_platform_and_never_transport_a_corpse() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 3, &[5, 2, 17]);
    assemble(&rt, &mut s, clan, now);
    let w = &rt.world_data;
    let service = w.castle_services.castle(1).unwrap();
    let n = service.npcs.iter().find(|n| n.role == "mass").unwrap();
    let post = (n.loc_x, n.loc_y, n.loc_z);
    let a = service.mass_arrival.unwrap();
    let arrival = ((a[0] + a[2]) / 2, (a[1] + a[3]) / 2, a[4]);
    // The clan changes sides during the 12 seconds spent dead.
    castle::spawn_castle_guards(w, &mut s, 1, Some(1));
    let guard = s.npc_world.siege_runtime.guards[0].object_id.unwrap();
    for idx in [1, 2] {
        lethal(&rt, &mut s, idx, guard, 10_000);
    }
    s.sim.sieges[0].owner_clan_id = Some(clan);
    s.sim.manual_now_ms = Some(22_000);
    tick(w, &rt.store, &mut s, now + 12_000);
    assert_eq!(fight::location(&s.sim.living.bots[1]), post);
    let due = s.npc_world.siege_runtime.pending_mass_teleports[&1].execute_at_ms;
    assert_eq!(due, 22_000 + castle::mass_teleporter_delay_ms(&s, 1));
    assert!(due > 22_000);
    tick(w, &rt.store, &mut s, now + 13_000);
    assert_eq!(
        s.npc_world.siege_runtime.pending_mass_teleports[&1].execute_at_ms,
        due
    );
    super::super::revival::mark_dead(&mut s.sim.living.bots[2], now + 13_001);
    s.sim.manual_now_ms = Some(due);
    castle::tick_siege_structures(w, &rt.store, &mut s, due, &mut vec![]);
    assert_eq!(fight::location(&s.sim.living.bots[1]), arrival);
    assert_eq!(fight::location(&s.sim.living.bots[2]), post);
    assert!(s.npc_world.siege_runtime.pending_mass_teleports.is_empty());
}

#[test]
#[ignore = "full C4 tick replay with the real Gludio garrison"]
fn full_gludio_garrison() {
    garrison_battle(false, &CLASSES);
}

#[test]
#[ignore = "full C4 tick replay with native loadouts and installed Geodata"]
fn equipped_gludio_garrison() {
    garrison_battle(true, &CLASSES);
}

fn with_map(rt: &GameRuntime, s: &mut WorldState) {
    let dir = std::env::var_os("L2NODE_GEODATA_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/Geodata")
        });
    assert!(
        dir.join("19_21.l2j").is_file(),
        "Gludio geodata not installed"
    );
    let geo = crate::game_server::geodata::NativeGeodata::new(dir.clone());
    super::super::set_geodata_shared(&mut s.sim.living, geo.shared_cache(), geo.shared_barriers());
    s.geodata = geo;
    s.sim.config.geodata_dir = dir;
    let sim = &mut s.sim;
    sim.living.start_worker_threads(&sim.config, &rt.store);
}

fn provision(s: &mut WorldState) {
    let l = &mut s.sim.living;
    let a = &l.siege.armies[0];
    for m in &a.members {
        let b = &mut l.bots[l.by_id[&m.id]];
        let mut orders = Vec::new();
        a.needs(b, m, false, &mut orders);
        for o in orders {
            let missing = o.target - b.spare(o.id);
            if missing > 0 {
                add(b, o.id, missing)
            }
        }
    }
}

#[test]
#[ignore = "full five-party clan with 40 deployed characters, real C4 structures, guards and installed Geodata"]
fn capacity_gludio_garrison() {
    let mut classes = CLASSES.to_vec();
    classes.extend([5, 16, 34, 17, 40, 40, 9, 24, 24, 2, 12, 30, 9]);
    assert_eq!(
        classes.len(),
        l2_clan_core::rules::member_limit(4.) as usize
    );
    garrison_battle(true, &classes);
}

fn garrison_battle(equipped: bool, classes: &[u32]) {
    let (_dir, rt) = setup_runtime();
    let lead;
    let clan;
    let start = 10_000;
    {
        let mut s = rt.state.lock().unwrap();
        s.sim.manual_now_ms = Some(start);
        let now = s.epoch_now_ms();
        clan = if equipped {
            with_map(&rt, &mut s);
            make_company(&rt, &mut s, 78, None, classes)
        } else {
            company(&rt, &mut s, 65, 12, &CLASSES)
        };
        let l = &mut s.sim.living;
        l.wave = None;
        l.next_clan_review_ms = i64::MAX;
        l.next_persist_ms = i64::MAX;
        lead = l.bots[0].id;
        add(&mut l.bots[0], 2131, 300);
        assemble(&rt, &mut s, clan, now);
        if equipped {
            provision(&mut s);
            let a = &s.sim.living.siege.armies[0];
            eprintln!(
                "Roster {} parties={:?}",
                a.members.len(),
                a.parties.iter().map(Vec::len).collect::<Vec<_>>()
            );
            s.sim.living.siege.armies[0].march = Default::default();
        }
        for (idx, b) in s.sim.living.bots.iter().enumerate().take(10) {
            let p = b.profile.as_ref().unwrap();
            eprintln!(
                "#{} {} {} lv{} HP={:.0} MP={:.0} weapon={:?} range={:.0} p.atk={:.0} p.def={:.0} magic={} taunt={} heal={}",
                idx,
                b.class_id,
                b.role,
                b.level,
                b.max_hp,
                b.max_mp,
                p.weapon,
                p.attack_range,
                p.stats.p_atk,
                p.stats.p_def,
                p.tactics.attacks.len(),
                p.tactics.aggression.is_some(),
                p.tactics.restores.len()
            );
        }
    }
    let mut peak = 0;
    let mut fought = false;
    let mut breaches = 0;
    for sec in 0..7195 {
        for offset in [0, 250, 500, 750] {
            rt.state.lock().unwrap().sim.manual_now_ms = Some(start + 1000 * sec + offset);
            rt.tick_step(0.25);
        }
        let s = rt.state.lock().unwrap();
        let r = &s.npc_world.siege_runtime;
        let l = &s.sim.living;
        let work = &l.work;
        let lost = r.guards.iter().filter(|g| g.dead).count();
        peak = peak.max(lost);
        fought |= work.hot_npc_hits > 0;
        let won = s.sim.sieges[0].owner_clan_id == Some(clan);
        let fallen = r.doors.values().filter(|d| d.is_destroyed()).count();
        if sec % 300 == 59 || won || breaches != fallen || sec == 7194 {
            let deaths = l.bots.iter().map(|b| b.deaths).sum::<u64>();
            if equipped {
                let b = &l.bots[0];
                let hp = r
                    .towers
                    .values()
                    .filter(|t| t.castle_id == 1)
                    .map(|t| {
                        (
                            t.tower_id,
                            s.hot_world.get_entity(t.object_id).map(|e| e.hp as i32),
                        )
                    })
                    .collect::<Vec<_>>();
                eprintln!(
                    "towers={hp:?} waypoints={} end={:?}",
                    b.route.len(),
                    b.route.last()
                );
            }
            if equipped && let Some(a) = l.siege.armies.first() {
                let eng = a
                    .members
                    .iter()
                    .find(|m| m.engineer)
                    .map(|m| describe(&s, m.id))
                    .unwrap_or_default();
                eprintln!(
                    "front={} machine={} engines={} engineer={eng}",
                    a.march.front,
                    a.march.machine,
                    s.npc_world
                        .summons
                        .values()
                        .filter(|p| p.weapon.is_some())
                        .count()
                );
            }
            let hp = |door: &u32| r.doors[&r.door_by_catalog_id[door]].hp;
            eprintln!(
                "T={sec}s won={won} outer={} inner={} mob hits={} dead guards={lost}/{} bot deaths={deaths} raised={} {}",
                hp(&19210001),
                hp(&19210005),
                work.hot_npc_hits,
                r.guards.len(),
                work.resurrections,
                describe(&s, lead)
            );
        }
        breaches = fallen;
        if won {
            break;
        }
    }
    assert!(fought, "guards should engage live invaders");
    assert!(peak > 0, "no guards fell to the attackers");
    if equipped {
        let s = rt.state.lock().unwrap();
        let won = s.sim.sieges[0].owner_clan_id == Some(clan);
        if classes.len() == l2_clan_core::rules::member_limit(4.) as usize {
            assert!(
                won,
                "a full equipped clan should be able to seal Gludio against the native garrison"
            );
        }
        assert!(
            won || (goals::open(&s, 19_210_001)
                && goals::tower(&s, 1, 1).is_none()
                && goals::open(&s, 19_210_005)),
            "equipped attackers should reach the inner yard on the installed map"
        );
    }
}

#[test]
fn siege_bishop_completes_a_resurrection_instead_of_restarting_the_ally() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 3, &[5, 16, 2]);
    let victim = s.sim.living.bots[2].id;
    let healer = s.sim.living.bots[1].id;
    assemble(&rt, &mut s, clan, now);
    assert!(s.sim.living.siege.group(healer).unwrap().contains(&victim));
    let field = fight::location(&s.sim.living.bots[2]);
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(1));
    let guard = s.npc_world.siege_runtime.guards[0].object_id.unwrap();
    lethal(&rt, &mut s, 2, guard, 10_000);
    // Begin just before the deadline. The caster must still own the corpse.
    s.sim.manual_now_ms = Some(21_750);
    let epoch = s.epoch_now_ms() as u64;
    super::super::hot_bot_combat::tick_bot_pve_combat(
        &rt.world_data,
        &rt.store,
        &mut s,
        epoch,
        21_750,
        &mut vec![],
    );
    let until = s
        .sim
        .living
        .bot_visibility
        .pve
        .get(&healer)
        .and_then(|p| p.raising(victim, 1))
        .unwrap_or_else(|| panic!("no resurrection: {}", describe(&s, healer)));
    assert!(until > epoch + 250);
    s.sim.manual_now_ms = Some(22_000);
    tick(&rt.world_data, &rt.store, &mut s, now + 12_000);
    assert!(s.sim.living.bots[2].dead);
    let wall = 21_750 + until - epoch;
    s.sim.manual_now_ms = Some(wall);
    super::super::hot_bot_combat::tick_bot_pve_combat(
        &rt.world_data,
        &rt.store,
        &mut s,
        until,
        wall,
        &mut vec![],
    );
    assert!(!s.sim.living.bots[2].dead);
    assert_eq!(fight::location(&s.sim.living.bots[2]), field);
    assert_eq!(s.sim.living.work.resurrections, 1);
}

#[test]
fn active_siege_regen_takes_one_native_pulse_without_catchup_or_resurrection() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10_000);
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 2, &[5, 16]);
    assemble(&rt, &mut s, clan, now);
    let caster = &s.sim.living.bots[1];
    let id = caster.id;
    let hp = caster.max_hp;
    let mp = caster.max_mp;
    let p = caster.profile.as_ref().unwrap();
    let rates = (p.hp_regen, p.mp_regen);
    assert!(rates.0 > 0. && rates.1 > 0.);
    let mut out = vec![];
    super::super::aid::write_vitals(&mut s, id as u32, hp * 0.8, mp * 0.3, 0., &mut out);
    let recover = |s: &mut WorldState, t| {
        super::super::recovery::visible(s, 1, (now + t) as u64, &mut vec![])
    };
    recover(&mut s, 2999);
    assert!((s.sim.living.bots[1].mp - mp * 0.3).abs() < 0.01);
    recover(&mut s, 3000);
    let b = &s.sim.living.bots[1];
    let multiplier = if b.move_ends_ms > now { 0.7 } else { 1.1 };
    assert!((b.hp - hp * 0.8 - rates.0 * 3. * multiplier).abs() < 0.01);
    let current = b.mp;
    assert!((current - mp * 0.3 - rates.1 * 3. * multiplier).abs() < 0.01);
    recover(&mut s, 3000);
    assert_eq!(s.sim.living.bots[1].mp, current);
    recover(&mut s, 30000);
    let snap = s.hot_world.get_entity(id as u32).unwrap();
    assert!((snap.mp as f64 - current - rates.1 * 3. * multiplier).abs() < 0.01);
    super::super::revival::mark_dead(&mut s.sim.living.bots[1], now + 30000);
    recover(&mut s, 33000);
    assert_eq!(s.sim.living.bots[1].hp, 0.);
}

#[test]
fn guard_commitments_spread_after_two_and_keep_heavy_fighters_off_battlements() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 5, &[5, 2, 2, 2, 2]);
    assemble(&rt, &mut s, clan, now);
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(2));
    let [a, b] = [0, 1].map(|idx| s.npc_world.siege_runtime.guards[idx].object_id.unwrap());
    let here = (-18416, 113093, -2768);
    for i in 1..5 {
        let id = s.sim.living.bots[i].id;
        shift(&mut s, id, here);
    }
    for (id, dx) in [(a, 50.), (b, 90.)] {
        s.hot_world
            .set_position(id, here.0 as f32 + dx, here.1 as f32, here.2 as f32);
    }
    let mut screen = screen::Screen::default();
    screen.collect(&s, &s.sim.living.siege.armies[0]);
    let area = Some([-19000., 112000., -3300., -17000., 114000., -2000.]);
    for (idx, guard) in [(1, a), (2, a), (3, b), (4, b)] {
        let m = assembly::Member {
            id: s.sim.living.bots[idx].id,
            ..Default::default()
        };
        let picked = screen.choose(&mut s, idx, &m, area, now);
        assert_eq!(picked, Some(guard));
        screen.assign(None, picked);
    }
    for id in [a, b] {
        s.hot_world
            .set_position(id, here.0 as f32, here.1 as f32, here.2 as f32 + 470.);
    }
    screen.collect(&s, &s.sim.living.siege.armies[0]);
    let m = assembly::Member {
        id: s.sim.living.bots[1].id,
        ..Default::default()
    };
    assert_eq!(screen.choose(&mut s, 1, &m, area, now), None);
}

#[test]
fn siege_supplies_travel_and_charge_only_the_current_roster_at_the_real_npc() {
    for keep in [true, false] {
        let (_dir, rt) = setup_runtime();
        let mut s = rt.state.lock().unwrap();
        let w = &rt.world_data;
        let store = &rt.store;
        let now = s.epoch_now_ms();
        s.sim.config.bot_population.enabled = true;
        let config = s.sim.config.clone();
        s.sim.living.initialize(w, &config, store, now);
        let clan = company(&rt, &mut s, 65, 2, &[5, 16]);
        let l = &mut s.sim.living;
        l.wave = None;
        l.next_clan_review_ms = i64::MAX;
        l.next_raid_review_ms = i64::MAX;
        l.next_party_ms = i64::MAX;
        l.next_persist_ms = i64::MAX;
        let b = &mut l.bots[0];
        (b.loc_x, b.loc_y, b.loc_z) = (83500, 148500, -3400);
        b.current_region = "Giran".into();
        b.town = "Giran".into();
        add(b, 2131, 57);
        let stock = b.spare(2131);
        let id = b.id;
        in_window(&mut s, now);
        s.sim.sieges[0]
            .registrations
            .push((clan, "attacker".into()));
        tick(w, store, &mut s, now);
        let l = &mut s.sim.living;
        let slot = l.by_id[&id];
        let b = &mut l.bots[slot];
        let ticket = b.errand.as_deref().expect("early supply trip");
        assert_eq!(ticket.purchase_item(), Some(2131));
        assert_eq!(ticket.purpose(), "Siege supplies");
        let saved = serde_json::to_string(ticket).unwrap();
        b.errand = Some(serde_json::from_str(&saved).unwrap());
        assert_eq!(b.spare(2131), stock);
        let before = b.adena;
        if !keep {
            s.sim.sieges[0].registrations.clear();
            tick(w, store, &mut s, now + 500);
        }
        for dt in 1..=30 {
            let at = now + dt * 10_000;
            crate::game_server::bots::tick_living_world(w, store, &mut s.sim, at, &[], &[]);
            if s.sim.living.bots[slot].errand.is_none() {
                break;
            }
        }
        let l = &s.sim.living;
        let b = &l.bots[slot];
        assert!(b.errand.is_none(), "supply should finish by arrival");
        if keep {
            assert_eq!(
                b.spare(2131),
                300,
                "partial stock counts, no repeated purchase"
            );
            assert!(b.adena < before);
            let spent = before - b.adena;
            assert_eq!(spent % (300 - stock), 0);
            eprintln!("Bought {} C gemstones for {} adena", 300 - stock, spent);
        } else {
            assert_eq!(b.spare(2131), stock);
            assert_eq!(b.adena, before, "withdrawn clan loses its buying mandate");
        }
    }
}

#[test]
fn single_engineer_provisions_two_real_attempts_and_combines_flag_cost() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 3, &[57, 16, 2]);
    assemble(&rt, &mut s, clan, now);
    let l = &s.sim.living;
    let b = &l.bots[0];
    let start = s.sim.sieges[0].starts_at;
    assert!(roster::skill(b, 13).is_some());
    let mut d = std::mem::take(&mut s.sim.living.siege);
    let a = &mut d.armies[0];
    let b = &s.sim.living.bots[0];
    for m in &mut a.members {
        m.deployed = false;
        m.engineer = m.id == b.id;
    }
    let limit = |item| d.supply_limit(b, 1, clan, start, item, start - 1000);
    assert_eq!(limit(1459), Some(600));
    assert_eq!(limit(2131), Some(3100));
    assert_eq!(limit(736), Some(1));
    assert_eq!(limit(1460), None);
    assert_eq!(d.supply_limit(b, 1, clan, start, 1459, start), None);
}

#[test]
fn destroyed_flag_and_over_eighty_percent_outside_for_a_minute_withdraws_atomically() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 5, &[5, 57, 2, 17, 9]);
    assemble(&rt, &mut s, clan, now);
    s.sim.sieges[0].registrations.push((927, "attacker".into()));
    rt.store
        .lock()
        .unwrap()
        .save_castle_siege_registrations(1, &s.sim.sieges[0].registrations)
        .unwrap();
    let mut d = std::mem::take(&mut s.sim.living.siege);
    let a = &mut d.armies[0];
    let hq = castle::SiegeHqState {
        clan_name: String::new(),
        hit_at: None,
        fallen_at: None,
        x: 0.,
        y: 0.,
        z: 0.,
        alive: false,
    };
    s.npc_world.siege_runtime.hqs.insert((1, clan), hq);
    s.npc_world
        .siege_runtime
        .former_owners
        .insert(1, vec![clan, 928]);
    let camp = goals::pos(a.route.camp);
    for i in 0..5 {
        restart::teleport(&mut s.sim.living, i, restart::town(1), now)
    }
    assert!(!a.withdraw_if_lost(&mut s, &rt.store, now));
    assert!(!a.withdraw_if_lost(&mut s, &rt.store, now + 59_999));
    restart::teleport(&mut s.sim.living, 0, camp, now + 60_000);
    assert!(
        !a.withdraw_if_lost(&mut s, &rt.store, now + 60_000),
        "one of five has returned"
    );
    restart::teleport(&mut s.sim.living, 0, restart::town(1), now + 61_000);
    assert!(!a.withdraw_if_lost(&mut s, &rt.store, now + 61_000));
    assert!(!a.withdraw_if_lost(&mut s, &rt.store, now + 120_999));
    {
        let _busy = rt.store.lock().unwrap();
        assert!(!a.withdraw_if_lost(&mut s, &rt.store, now + 121_000));
        assert_eq!(s.sim.sieges[0].registrations.len(), 2);
        assert!(s.npc_world.siege_runtime.hqs.contains_key(&(1, clan)));
    }
    s.sim.living.siege = d;
    tick(&rt.world_data, &rt.store, &mut s, now + 122_000);
    assert!(s.sim.living.siege.armies.is_empty());
    assert!(!s.npc_world.siege_runtime.hqs.contains_key(&(1, clan)));
    assert_eq!(s.npc_world.siege_runtime.former_owners[&1], [928]);
    assert!(s.sim.living.bots.iter().all(|b| b.activity != "siege"));
    assert_eq!(
        s.sim.sieges[0].registrations,
        [(927, "attacker".to_string())]
    );
    let regs = rt
        .store
        .lock()
        .unwrap()
        .load_castle_siege_registrations()
        .unwrap();
    assert_eq!(regs[&1], s.sim.sieges[0].registrations);
}

#[test]
fn leader_without_a_flag_gets_the_full_rally_deadline_and_resets_it_on_return() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 2, &[5, 2]);
    assemble(&rt, &mut s, clan, now);
    let mut d = std::mem::take(&mut s.sim.living.siege);
    let a = &mut d.armies[0];
    let m = a.members.iter_mut().find(|m| m.id == a.leader).unwrap();
    m.gathered = false;
    m.journey.started = Some(now + 1000);
    let i = s.sim.living.by_id[&a.leader];
    restart::teleport(&mut s.sim.living, i, restart::town(1), now);
    assert!(!a.withdraw_if_lost(&mut s, &rt.store, now));
    assert!(!a.withdraw_if_lost(&mut s, &rt.store, now + 660_999));
    restart::teleport(
        &mut s.sim.living,
        i,
        goals::pos(a.route.camp),
        now + 661_000,
    );
    assert!(!a.withdraw_if_lost(&mut s, &rt.store, now + 661_000));
    restart::teleport(&mut s.sim.living, i, restart::town(1), now + 662_000);
    assert!(!a.withdraw_if_lost(&mut s, &rt.store, now + 1_260_999));
    assert!(a.withdraw_if_lost(&mut s, &rt.store, now + 1_261_000));
}

#[test]
fn rival_flag_blocks_bot_structure_damage_and_cannot_be_rebuilt_or_attacked_by_its_own_clan() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let left = company(&rt, &mut s, 65, 2, &[5, 2]);
    let right = company(&rt, &mut s, 65, 2, &[5, 2]);
    let a = s.sim.living.bots[0].id as u32;
    let b = s.sim.living.bots[2].id as u32;
    assemble(&rt, &mut s, left, now);
    s.sim.sieges[0]
        .registrations
        .push((right, "attacker".to_owned()));
    tick(&rt.world_data, &rt.store, &mut s, now + 1000);
    sync(&rt, &mut s, now + 1000);
    let hp = |s: &mut WorldState, caster| {
        castle::apply_siege_skill_landing_for(
            &rt.world_data,
            &rt.store,
            s,
            castle::SiegeCaster::Bot(caster),
            rules::HEADQUARTERS as u32,
            0,
            &mut vec![],
        )
    };
    hp(&mut s, b).unwrap();
    let flag = *s
        .npc_world
        .siege_runtime
        .hq_by_object_id
        .keys()
        .next()
        .unwrap();
    let hit = |s: &mut WorldState, id, target, dmg| {
        crate::game_server::combat::apply_damage_to_npc_from_bot(
            &rt.world_data,
            &rt.store,
            s,
            id,
            target,
            dmg,
            now as u64 + 2000,
            &mut vec![],
            None,
            false,
            None,
        ).dealt
    };
    let rt_siege = &s.npc_world.siege_runtime;
    let tower = rt_siege
        .towers
        .values()
        .find(|t| t.is_life_tower)
        .unwrap()
        .object_id;
    let door = rt_siege.door_by_catalog_id[&19210001];
    assert_eq!(hit(&mut s, b, flag, 100), 0);
    assert_eq!(hit(&mut s, a, tower, 100), 0);
    assert_eq!(
        castle::apply_damage_to_door(&mut s, a, door, 100, &mut vec![]),
        0
    );
    assert!(hit(&mut s, a, flag, i32::MAX) > 0);
    assert!(!castle::has_alive_hq_for_clan(&s, 1, right));
    assert!(hp(&mut s, b).is_err(), "destroyed flags cannot be rebuilt");
    assert_eq!(hit(&mut s, a, tower, 100), 100);
    assert_eq!(
        castle::apply_damage_to_door(&mut s, a, door, 100, &mut vec![]),
        100
    );
    s.npc_world.siege_runtime.doors.get_mut(&door).unwrap().open = true;
    assert_eq!(
        castle::apply_damage_to_door(&mut s, a, door, 100, &mut vec![]),
        0
    );
    s.sim.sieges[0].owner_clan_id = Some(left);
    assert_eq!(
        hit(&mut s, a, tower, 100),
        0,
        "a pending attack must recheck ownership"
    );
    s.sim.sieges[0].active = false;
    assert_eq!(hit(&mut s, b, tower, 100), 0);
}

#[test]
fn competing_companies_space_their_camps_and_choose_the_nearest_flag_before_the_gate() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let left = company(&rt, &mut s, 65, 2, &[5, 2]);
    let right = company(&rt, &mut s, 65, 2, &[5, 2]);
    let lb = s.sim.living.bots[1].id;
    let rb = s.sim.living.bots[2].id;
    assemble(&rt, &mut s, left, now);
    s.sim.sieges[0]
        .registrations
        .push((right, "attacker".to_owned()));
    tick(&rt.world_data, &rt.store, &mut s, now + 1000);
    sync(&rt, &mut s, now + 1000);
    let camps: Vec<_> = s
        .sim
        .living
        .siege
        .armies
        .iter()
        .map(|a| a.roads.camp.unwrap())
        .collect();
    assert_eq!(camps.len(), 2);
    assert!(fight::distance(camps[0], camps[1]) >= 2000.);
    // Isolate the flag route. A hostile escort in our camp takes precedence.
    let escort = s.sim.living.bots[3].id;
    shift(&mut s, escort, camps[1]);
    shift(&mut s, rb, camps[1]);
    castle::apply_siege_skill_landing_for(
        &rt.world_data,
        &rt.store,
        &mut s,
        castle::SiegeCaster::Bot(rb as u32),
        rules::HEADQUARTERS as u32,
        0,
        &mut vec![],
    )
    .unwrap();
    let rival = rivals::Flag::nearest(&s, 1, left, camps[0]).unwrap();
    assert_eq!(rival.clan, right);
    assert_eq!(rival.at, camps[1]);
    assert!(rivals::Flag::nearest(&s, 1, right, camps[1]).is_none());
    tick(&rt.world_data, &rt.store, &mut s, now + 2000);
    let m = s.sim.living.siege.member(lb).unwrap();
    assert_eq!(m.action, fight::Action::Wait);
    let b = &s.sim.living.bots[1];
    assert!(fight::distance((b.target_x, b.target_y, b.target_z), rival.at) < 500.);
    shift(&mut s, lb, camps[1]);
    tick(&rt.world_data, &rt.store, &mut s, now + 3000);
    assert_eq!(s.sim.living.siege.target(lb), Some(rival.id));
    assert!(target_allowed(&s, &s.sim.living.bots[1], rival.id));
    castle::on_siege_npc_killed(&mut s, rival.id, now as u64 + 4000);
    assert!(!target_allowed(&s, &s.sim.living.bots[1], rival.id));
    tick(&rt.world_data, &rt.store, &mut s, now + 5000);
    assert_ne!(s.sim.living.siege.target(lb), Some(rival.id));
}

fn dueling_clans(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64, [i64; 4]) {
    s.sim.manual_now_ms = Some(1000);
    let now = s.epoch_now_ms();
    let left = company(rt, s, 65, 2, &[12, 5]);
    let right = company(rt, s, 65, 2, &[17, 9]);
    let ids = std::array::from_fn(|i| s.sim.living.bots[i].id);
    assemble(rt, s, left, now);
    s.sim.sieges[0]
        .registrations
        .push((right, "attacker".to_owned()));
    s.sim.manual_now_ms = Some(2000);
    tick(&rt.world_data, &rt.store, s, now + 1000);
    sync(rt, s, now + 1000);
    for (i, id) in ids.into_iter().enumerate() {
        shift(s, id, (-16240 + 20 * (i as i32), 116360, -3144));
        let m = s.sim.living.siege.member_mut(id).unwrap();
        m.gathered = true;
        m.cast = None;
        m.action = fight::Action::Wait;
        let v = &mut s.sim.living.bot_visibility;
        v.end_siege(id);
        v.pve.remove(&id);
    }
    (left, right, ids)
}

#[test]
fn two_autonomous_clans_pressure_the_healer_and_trade_real_pvp_damage_without_a_viewer() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let (left, right, ids) = dueling_clans(&rt, &mut s);
    let [mage, _, healer, _] = ids;
    assert!(s.sessions.is_empty());
    s.sim.manual_now_ms = Some(3000);
    let now = s.epoch_now_ms();
    tick(&rt.world_data, &rt.store, &mut s, now);
    let v = &s.sim.living.bot_visibility;
    assert_eq!(v.focus(mage), Some(healer));
    let total = |s: &WorldState| {
        ids.iter()
            .map(|&id| {
                let p = s.hot_world.get_entity(id as u32).unwrap();
                p.hp + p.cp
            })
            .sum::<f32>()
    };
    let before = total(&s);
    for t in (3000..=10_000).step_by(250) {
        s.sim.manual_now_ms = Some(t);
        super::super::bot_visibility::tick_bot_combat_with_stats(
            &rt.world_data,
            &rt.store,
            &mut s,
            &mut vec![],
        );
    }
    assert!(total(&s) < before, "no attacks reached the actors");
    assert!(s.sim.living.bots.iter().all(|b| b.karma == 0));
    s.sim.sieges[0].owner_clan_id = Some(left);
    s.sim.sieges[0].registrations = vec![(right, "defender".into())];
    s.npc_world.siege_runtime.original_owners.insert(1, left);
    let before = total(&s);
    for t in (10_250..=17_000).step_by(250) {
        s.sim.manual_now_ms = Some(t);
        super::super::bot_visibility::tick_bot_combat_with_stats(
            &rt.world_data,
            &rt.store,
            &mut s,
            &mut vec![],
        );
    }
    assert!(total(&s) >= before);
    assert!(
        ids.into_iter()
            .all(|k| s.sim.living.bot_visibility.focus(k).is_none())
    );
}

#[test]
fn a_paid_siege_spell_keeps_its_target_and_fizzles_when_the_victim_leaves_the_battlefield() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let (_, _, [mage, _, healer, other]) = dueling_clans(&rt, &mut s);
    let now = s.epoch_now_ms();
    let mana = s.sim.living.bots[0].mp;
    let vitality = |s: &WorldState, id: i64| {
        let p = s.hot_world.get_entity(id as u32).unwrap();
        p.hp + p.cp
    };
    let peer = vitality(&s, other);
    let target = vitality(&s, healer);
    s.sim
        .living
        .bot_visibility
        .skirmish(mage, Some(healer), now);
    for t in (2000..=3500).step_by(100) {
        s.sim.manual_now_ms = Some(t);
        super::super::bot_visibility::tick_bot_combat_with_stats(
            &rt.world_data,
            &rt.store,
            &mut s,
            &mut vec![],
        );
        if s.sim.living.bot_visibility.retaliation_casting(mage) {
            break;
        }
    }
    assert!(s.sim.living.bot_visibility.retaliation_casting(mage));
    let paid = s.sim.living.bots[0].mp;
    assert!(paid < mana);
    let failures = s.sim.living.work.pvp_failed_casts;
    s.sim
        .living
        .bot_visibility
        .skirmish(mage, Some(other), now + 2000);
    shift(&mut s, healer, restart::town(1));
    s.sim.manual_now_ms = Some(9000);
    // Only land the committed spell here. The full world tick also applies passive MP regen.
    super::super::bot_visibility::tick_bot_combat(&mut s, &mut vec![]);
    assert_eq!(vitality(&s, healer), target);
    assert_eq!(vitality(&s, other), peer);
    assert_eq!(s.sim.living.bots[0].mp, paid);
    assert_eq!(s.sim.living.work.pvp_failed_casts, failures + 1);
}

#[test]
fn a_damaged_flag_recalls_reserve_and_one_more_movable_party_for_thirty_seconds() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(1000);
    let now = s.epoch_now_ms();
    let left = company(&rt, &mut s, 65, 4, &[5, 9, 2, 12]);
    let right = company(&rt, &mut s, 65, 2, &[5, 9]);
    let left_ids: Vec<_> = s.sim.living.bots[..4].iter().map(|b| b.id).collect();
    let rider = s.sim.living.bots[4].id as u32;
    assemble(&rt, &mut s, left, now);
    s.sim.sieges[0]
        .registrations
        .push((right, "attacker".to_owned()));
    s.sim.manual_now_ms = Some(2000);
    tick(&rt.world_data, &rt.store, &mut s, now + 1000);
    sync(&rt, &mut s, now + 1000);
    castle::apply_siege_skill_landing_for(
        &rt.world_data,
        &rt.store,
        &mut s,
        castle::SiegeCaster::Bot(left_ids[0] as u32),
        rules::HEADQUARTERS as u32,
        0,
        &mut vec![],
    )
    .unwrap();
    let flag = *s
        .npc_world
        .siege_runtime
        .hq_by_object_id
        .keys()
        .next()
        .unwrap();
    assert!(
        crate::game_server::combat::apply_damage_to_npc_from_bot(
            &rt.world_data,
            &rt.store,
            &mut s,
            rider,
            flag,
            100,
            2000,
            &mut vec![],
            None,
            false,
            None
        ).dealt > 0
    );
    let hit = s.npc_world.siege_runtime.hqs[&(1, left)].hit_at.unwrap();
    for (i, &id) in left_ids.iter().enumerate() {
        shift(&mut s, id, (-18416 + i as i32 * 20, 113093, -2768));
    }
    let mut d = std::mem::take(&mut s.sim.living.siege);
    d.observe(&rt.world_data, &s);
    let a = &mut d.armies[0];
    a.parties = left_ids.iter().map(|id| vec![*id]).collect();
    for m in &mut a.members {
        m.party = left_ids.iter().position(|&id| id == m.id).unwrap();
        m.engineer = m.party == 1;
        m.reserve = m.party == 3;
    }
    let recalled = |a: &mut assembly::Army, at, raid| {
        let order = a.relief(&s, &d.field, at, false, raid);
        let mut ids: Vec<_> = a
            .members
            .iter()
            .filter(|m| order.guard(m).is_some())
            .map(|m| m.party)
            .collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(recalled(a, hit, false), vec![2, 3]);
    assert_eq!(recalled(a, hit + 20_001, false), vec![2]);
    assert!(recalled(a, hit + 30_000, false).is_empty());
    assert!(recalled(a, hit, true).is_empty());
}

#[test]
fn destroying_one_crystal_prevents_respawn_at_its_own_posts_only() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 65, 2, &[5, 16]);
    assemble(&rt, &mut s, clan, now);
    let mut out = Vec::new();
    castle::tick_siege_structures(&rt.world_data, &rt.store, &mut s, 15000, &mut out);
    let r = &s.npc_world.siege_runtime;
    let near = goals::tower(&s, 1, 1).unwrap();
    let far = goals::tower(&s, 1, 3).unwrap();
    let slot = |t| {
        r.guards
            .iter()
            .position(|g| g.life_tower == Some(t))
            .unwrap()
    };
    let (left, right) = (slot(near), slot(far));
    let (key_a, key_b) = (
        r.guards[left].object_id.unwrap(),
        r.guards[right].object_id.unwrap(),
    );
    castle::on_siege_npc_killed(&mut s, key_a, 16000);
    castle::on_siege_npc_killed(&mut s, key_b, 16000);
    castle::on_siege_npc_killed(&mut s, near, 17000);
    assert!(!castle::all_life_towers_dead(&s, 1));
    let g = &mut s.npc_world.siege_runtime.guards;
    g[left].respawn_at_ms = 18000;
    g[right].respawn_at_ms = 18000;
    castle::tick_siege_structures(&rt.world_data, &rt.store, &mut s, 18000, &mut out);
    let g = &s.npc_world.siege_runtime.guards;
    assert!(g[left].dead && g[left].object_id.is_none());
    assert!(!g[right].dead && g[right].object_id.is_some_and(|id| id != key_b));
}

#[test]
fn a_single_tank_draws_gate_guards_while_the_team_holds_and_replaces_him_on_death() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 70, 3, &[5, 16, 5]);
    assemble(&rt, &mut s, clan, now);
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(2));
    let mut d = std::mem::take(&mut s.sim.living.siege);
    let a = &mut d.armies[0];
    let post = &a.route.approaches[0].defenses[0];
    let mut screen = screen::Screen::default();
    for m in &mut a.members {
        m.gathered = true;
        shift(&mut s, m.id, goals::pos(post.point));
    }
    let first = s.sim.living.bots[0].id;
    let other = s.sim.living.bots[2].id;
    let order = |s: &mut WorldState, screen: &mut screen::Screen, i: usize| {
        let b = &s.sim.living.bots[i];
        let m = a.members.iter().find(|m| m.id == b.id).unwrap();
        screen.clear_approach(s, i, m, post, now)
    };
    screen.collect(&s, a);
    assert!(matches!(
        order(&mut s, &mut screen, 0),
        Some(fight::Order::Act(fight::Action::Npc(_)))
    ));
    assert!(matches!(
        order(&mut s, &mut screen, 1),
        Some(fight::Order::Move(_))
    ));
    assert!(matches!(
        order(&mut s, &mut screen, 2),
        Some(fight::Order::Move(_))
    ));
    s.sim.living.bots[0].dead = true;
    assert_ne!(first, other);
    screen.collect(&s, a);
    assert!(matches!(
        order(&mut s, &mut screen, 2),
        Some(fight::Order::Act(fight::Action::Npc(_)))
    ));
}

#[test]
fn hate_aura_needs_two_threats_pays_once_and_rechecks_the_circle_before_flipping_hate() {
    use crate::game_server::combat::enter_guard_combat;
    let (_tmp, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10000);
    let now = s.epoch_now_ms();
    let clan = company(&rt, &mut s, 70, 3, &[5, 16, 2]);
    assemble(&rt, &mut s, clan, now);
    assert_eq!(
        castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(3)),
        3
    );
    let [a, b, c] = [0, 1, 2].map(|idx| s.npc_world.siege_runtime.guards[idx].object_id.unwrap());
    let tank = s.sim.living.bots[0].id;
    let healer = s.sim.living.bots[1].id;
    let origin = (-18416, 113105, -2768);
    for id in [tank, healer] {
        shift(&mut s, id, origin);
    }
    for id in [a, b, c] {
        assert!(s.hot_world.set_position(
            id,
            origin.0 as f32,
            origin.1 as f32 + 30.,
            origin.2 as f32
        ));
        s.aoi_grid
            .upsert(id, f64::from(origin.0), f64::from(origin.1) + 30.);
    }
    let mut out = Vec::new();
    for id in [a, b] {
        enter_guard_combat(&mut s, id, healer as u32, 20_000, &mut out);
    }
    let target = |s: &WorldState, id| s.npc_world.npcs[&id].combat.map(|v| i64::from(v.target_id));
    assert_eq!(target(&s, a), Some(healer));
    assert_eq!(target(&s, b), Some(healer));
    assert_eq!(target(&s, c), None);
    s.sim.living.siege.member_mut(tank).unwrap().action = fight::Action::Npc(a);
    for b in &mut s.sim.living.bots {
        b.buffs.review = u64::MAX;
    }
    let mp = s.sim.living.bots[0].mp;
    let skill = *s.sim.living.bots[0]
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .hate_aura
        .as_deref()
        .expect("learned Hate Aura");
    let tick = |s: &mut WorldState, t: u64| {
        s.sim.manual_now_ms = Some(t);
        let at = s.epoch_now_ms() as u64;
        super::super::hot_bot_combat::tick_bot_pve_combat(
            &rt.world_data,
            &rt.store,
            s,
            at,
            t,
            &mut vec![],
        );
    };
    tick(&mut s, 20_000);
    let paid = mp - skill.skill.mp_cost;
    assert!(
        (s.sim.living.bots[0].mp - paid).abs() < 0.01,
        "{}",
        describe(&s, tank)
    );
    assert!(
        !s.sim.living.bots[0]
            .buffs
            .available(18, s.epoch_now_ms() as u64)
    );
    assert_eq!(target(&s, a), Some(healer));
    s.hot_world
        .set_position(b, origin.0 as f32, origin.1 as f32 + 280., origin.2 as f32);
    tick(&mut s, 20_000 + skill.ms as u64 + 1);
    assert_eq!(target(&s, a), Some(tank));
    assert_eq!(target(&s, b), Some(healer));
    assert_eq!(target(&s, c), None);
    assert_eq!(s.sim.living.work.hot_taunts, 1);
    assert!((s.sim.living.bots[0].mp - paid).abs() < 0.01);
    // After reuse, one loose guard is insufficient. The other is already
    // on the tank, and the idle one must not be dragged into the fight.
    s.hot_world
        .set_position(b, origin.0 as f32, origin.1 as f32 + 30., origin.2 as f32);
    s.sim.living.siege.member_mut(tank).unwrap().action = fight::Action::Npc(b);
    tick(&mut s, 40_000);
    assert!(
        s.sim.living.bots[0]
            .buffs
            .available(18, s.epoch_now_ms() as u64)
    );
    assert!(
        !s.sim.living.bots[0]
            .buffs
            .available(28, s.epoch_now_ms() as u64)
    );
}

#[test]
#[ignore = "real Gludio levels and the two breached gates, installed Geodata"]
fn crystal_route_leaves_the_courtyard_and_reuses_only_a_walkable_join() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    with_map(&rt, &mut s);
    let g = &mut s.geodata;
    let goal = goals::pos(campaign(1).unwrap().crystals[0].point);
    let from = (-18168, 108984, -2480);
    // Leave the second leaves, service doors, and walls closed.
    g.set_siege_mask(1, 0b111101110);
    assert!(
        g.find_path_with_options(from, goal, 24000, 48., 80.)
            .is_none()
    );
    let mut paths = navigation::SiegeRoutes::default();
    let route = paths.path(g, from, goal).unwrap();
    assert!(route.iter().any(|p| p.1 > 110526));
    let follower = (-18184, 108984, -2480);
    let joined = paths.path(g, follower, goal).unwrap();
    assert!(route.ends_with(&joined));
    assert!(g.can_walk_straight(follower, joined[0]));
    assert!(fight::distance(*joined.last().unwrap(), goal) < 56.);
    g.set_siege_mask(1, 0x1ff);
    assert!(
        paths.path(g, from, goal).is_none(),
        "the gate closed behind the leader"
    );
}

#[test]
#[ignore = "real Gludio gate layers, seal stair and installed Geodata"]
fn return_from_crystal_reenters_yard_and_approaches_the_seal_on_its_floor() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    with_map(&rt, &mut s);
    let g = &mut s.geodata;
    g.set_siege_mask(1, 0b111101110);
    let mut paths = navigation::SiegeRoutes::default();
    let from = (-18201, 110544, -2560);
    let goal = (-18159, 108118, -2568);
    let points = paths.path(g, from, goal).unwrap();
    let mut prev = from;
    for p in points {
        assert!(g.can_walk_straight(prev, p), "{prev:?} -> {p:?}");
        prev = p;
    }
    assert!(fight::distance(prev, goal) <= 84.);
    let seal = campaign(1).unwrap().steps.iter().find_map(|step| match step {
        l2_siege_core::campaign::Objective::Seal { point, artifact, .. } =>
            Some(goals::seal_approach(1, *artifact, *point)),
        _ => None,
    }).expect("Gludio seal");
    let artifact = (-18113, 107972, -2480);
    let route = paths.path(g, prev, seal)
        .unwrap_or_else(|| panic!("no route from {prev:?} to seal approach {seal:?}"));
    let end = *route.last().unwrap();
    assert!(
        fight::distance(end, artifact) <= rules::SEAL_OF_RULER_MAX_DISTANCE as f64,
        "{route:?}"
    );
    assert!(g.has_line_of_sight(end, artifact));
    g.set_siege_mask(1, 0x1ff);
    assert!(!g.can_walk_straight(from, (-18180, 110200, -2512)));
    assert!(paths.path(g, from, goal).is_none());
}
