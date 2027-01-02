use super::*;
use crate::game_server::{
    bots::{bot_visibility, living_world},
    npc_world::NpcCombatState,
    teleport::tests::{setup_runtime, spawn_npc_in_world},
};

const NOW: u64 = 10_000;

fn actor(rt: &GameRuntime, s: &mut WorldState, index: u64, class: u32) -> i64 {
    let mut b = living_world::make_bot_with_class(
        &rt.world_data,
        &[],
        &rt.store,
        index,
        "human",
        index,
        Some(60),
        1000,
        78,
        Some(class),
        None,
        None,
    )
    .unwrap();
    b.activity = "party_companion".into();
    b.phase = "hot".into();
    b.merchant_title = None;
    (b.loc_x, b.loc_y, b.loc_z) = (119_600, 120_000, -3000);
    b.hp = b.max_hp;
    b.mp = b.max_mp;
    let id = b.id;
    let view = bot_visibility::build_bot_view_no_store(&b, &rt.world_data);
    let t = l2_hot_world_core::EntitySpec {
        entity_id: id as u32,
        flags: FLAG_ALIVE,
        x: b.loc_x as f32,
        y: b.loc_y as f32,
        z: b.loc_z as f32,
        hp: b.hp as f32,
        max_hp: b.max_hp as f32,
        mp: b.mp as f32,
        max_mp: b.max_mp as f32,
        cp: 0.,
        max_cp: 0.,
        hp_regen: 0.,
        mp_regen: 0.,
        cp_regen: 0.,
        move_speed: 120.,
        aggro_radius: 0.,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    };
    s.hot_world.upsert_entity(t).unwrap();
    s.sessions.get_mut(&1).unwrap().known_bots.insert(id);
    let l = &mut s.sim.living;
    l.initialized = true;
    l.add_bot(b);
    l.bot_visibility.insert_test_tracked(id);
    l.bot_visibility.insert_test_view(id, view);
    l.bot_visibility.pve.insert(id, Default::default());
    id
}

struct Group {
    lead: i64,
    tank: i64,
    dps: i64,
    heal: i64,
    boss: u32,
    pid: u64,
}

fn fixture(rt: &GameRuntime, s: &mut WorldState) -> Group {
    with_fighter(rt, s, 2)
}

fn with_fighter(rt: &GameRuntime, s: &mut WorldState, class: u32) -> Group {
    let lead = crate::game_server::clan::tests::spawn_clan_player(rt, s, 1, "pilot", "Pilot", 60);
    shift(s, lead, 119600);
    let tank = actor(rt, s, 337, 5);
    let heal = actor(rt, s, 338, 16);
    let dps = actor(rt, s, 339, class);
    let pid = s.sim.parties.insert_test_party(
        lead,
        0,
        &[
            (lead, "Leader"),
            (tank, "Tank"),
            (heal, "Heal"),
            (dps, "Dps"),
        ],
    );
    let w = &rt.world_data;
    let t = w
        .npc_templates
        .values()
        .filter(|t| {
            t.raid_boss
                && t.exp > 0.
                && t.is_attackable()
                && t.is_killable()
                && l2_world_data::spawn::grand_boss_respawn_hours(t.self_id).is_none()
        })
        .min_by_key(|t| ((t.level - 60).abs(), t.self_id))
        .unwrap();
    let boss = spawn_npc_in_world(w, s, t.self_id, 120000, 120000, -3000);
    let c = s.sessions.get_mut(&1).unwrap();
    c.party_id = Some(pid);
    c.target_id = Some(boss as i32);
    c.known_npcs.insert(boss);
    Group {
        lead,
        tank,
        dps,
        heal,
        boss,
        pid,
    }
}

fn aggro(s: &mut WorldState, npc: u32, target: i64) {
    s.npc_world.npcs.get_mut(&npc).unwrap().combat = Some(NpcCombatState {
        target_id: target as u32,
        combat_start_at_ms: NOW,
        combat_active_at_ms: NOW,
        swing_end_ms: 0,
        pending_hit: None,
        unreachable_since_ms: None,
    });
}

fn check<'a>(w: &LoadedWorldData, s: &'a mut WorldState, now: u64) -> &'a Board {
    prepare(w, s, now, &mut vec![]);
    &s.sim.living.bot_visibility.party_raids
}

fn shift(s: &mut WorldState, id: i64, x: i32) {
    assert!(
        s.hot_world
            .set_position(id as u32, x as f32, 120000., -3000.)
    );
    if let Some(&slot) = s.sim.living.by_id.get(&id) {
        s.sim.living.bots[slot].loc_x = x;
    }
}
fn vitals(s: &mut WorldState, id: i64, ratio: f64) {
    let l = &mut s.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    b.hp = b.max_hp * ratio;
    b.dead = ratio <= 0.;
    s.hot_world
        .set_flags(id as u32, if b.dead { 0 } else { FLAG_ALIVE });
    s.hot_world.set_vitals(
        id as u32,
        b.hp as f32,
        b.max_hp as f32,
        b.mp as f32,
        b.max_mp as f32,
        0.,
        0.,
    );
}

#[test]
fn selection_is_not_a_damage_order_until_the_tank_holds_the_live_object() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        lead,
        tank,
        dps,
        heal,
        boss,
        pid,
    } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    shift(&mut s, lead, 119099);
    assert!(check(w, &mut s, NOW).fights.is_empty());
    shift(&mut s, lead, 119100);
    let b = check(w, &mut s, NOW + 1);
    assert_eq!(b.fights[&pid].phase, Phase::Opening);
    assert_eq!(b.order(tank).unwrap().goal, Goal::Attack(boss));
    assert_eq!(b.order(dps).unwrap().goal, Goal::Wait);
    assert_eq!(b.order(heal).unwrap().target(), None);
    // Cancel while the tank is only moving towards the target.
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&tank)
        .unwrap()
        .target_npc_id = Some(boss);
    s.sessions.get_mut(&1).unwrap().target_id = None;
    assert!(check(w, &mut s, NOW + 2).commands.is_empty());
    assert!(!is_huntable_mob(w, &s, tank as u32, boss, NOW + 3));
    s.sessions.get_mut(&1).unwrap().target_id = Some(boss as i32);
    aggro(&mut s, boss, lead);
    let b = check(w, &mut s, NOW + 100);
    assert_eq!(b.fights[&pid].phase, Phase::Combat);
    assert_eq!(b.order(dps).unwrap().goal, Goal::Wait);
    assert!(b.order(tank).unwrap().taunt);
    assert_eq!(
        check(w, &mut s, NOW + 6099).order(dps).unwrap().goal,
        Goal::Wait
    );
    assert_eq!(
        check(w, &mut s, NOW + 6100).order(dps).unwrap().goal,
        Goal::Attack(boss)
    );
    aggro(&mut s, boss, dps);
    assert_eq!(
        check(w, &mut s, NOW + 6200).order(dps).unwrap().goal,
        Goal::Wait
    );
    aggro(&mut s, boss, tank);
    let b = check(w, &mut s, NOW + 6300);
    assert_eq!(b.order(dps).unwrap().goal, Goal::Attack(boss));
    assert!(!b.order(tank).unwrap().taunt);
    assert!(b.order(heal).unwrap().target().is_none());
}

#[test]
fn opening_waits_for_recovery_regroup_and_resurrection_and_respects_pull_off() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        lead,
        tank,
        dps,
        heal,
        boss,
        ..
    } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    s.sim.living.bot_visibility.orders.set_rules(
        lead,
        &[tank, heal, dps],
        Rules {
            pull: Pull::Off,
            ..Default::default()
        },
    );
    assert!(check(w, &mut s, NOW).commands.is_empty());
    s.sim
        .living
        .bot_visibility
        .orders
        .set_rules(lead, &[tank, heal, dps], Rules::default());
    vitals(&mut s, tank, 0.54);
    assert_eq!(
        check(w, &mut s, NOW + 1).order(tank).unwrap().goal,
        Goal::Recover
    );
    vitals(&mut s, tank, 0.56);
    shift(&mut s, dps, 118600);
    let b = check(w, &mut s, NOW + 2);
    assert!(matches!(b.order(dps).unwrap().goal, Goal::Approach(..)));
    assert_eq!(b.order(tank).unwrap().target(), None);
    shift(&mut s, dps, 119600);
    vitals(&mut s, dps, 0.);
    assert_eq!(
        check(w, &mut s, NOW + 3).order(tank).unwrap().target(),
        None
    );
    vitals(&mut s, dps, 0.5);
    let b = check(w, &mut s, NOW + 4);
    assert_eq!(b.order(tank).unwrap().target(), Some(boss));
    assert_eq!(b.order(dps).unwrap().goal, Goal::Recover);
    aggro(&mut s, boss, tank);
    assert_eq!(
        check(w, &mut s, NOW + 5).order(dps).unwrap().goal,
        Goal::Recover
    );
    vitals(&mut s, dps, 0.66);
    assert_eq!(
        check(w, &mut s, NOW + 6).order(dps).unwrap().goal,
        Goal::Attack(boss)
    );
}

#[test]
fn lost_tank_retreat_does_not_heal_or_repull_the_selected_boss() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        lead,
        tank,
        dps,
        heal,
        boss,
        pid,
    } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    aggro(&mut s, boss, tank);
    let hp = s.hot_world.get_entity(boss).unwrap().hp;
    assert_eq!(check(w, &mut s, NOW).fights[&pid].tank, Some(tank));
    vitals(&mut s, tank, 0.);
    aggro(&mut s, boss, heal);
    let b = check(w, &mut s, NOW + 1);
    assert_eq!(b.fights[&pid].phase, Phase::Retreat);
    assert!(matches!(b.order(dps).unwrap().goal, Goal::Escape(_)));
    assert!(!b.order(heal).unwrap().aid);
    let before = point(&s, dps as u32).unwrap();
    for at in (NOW + 10..NOW + 820).step_by(120) {
        tick_bot_pve_combat(w, &rt.store, &mut s, at, at, &mut vec![]);
    }
    assert!(point(&s, dps as u32).unwrap().0 < before.0);
    s.npc_world.npcs.get_mut(&boss).unwrap().combat = None;
    for id in [lead, dps, heal] {
        shift(&mut s, id, 118000);
    }
    let b = check(w, &mut s, NOW + 900);
    assert!(b.fights.is_empty() && b.commands.is_empty());
    assert_eq!(b.blocked[&pid], (lead, boss));
    for id in [lead, dps, heal] {
        shift(&mut s, id, 119600);
    }
    vitals(&mut s, tank, 1.);
    assert!(check(w, &mut s, NOW + 1000).commands.is_empty());
    assert_eq!(s.hot_world.get_entity(boss).unwrap().hp, hp);
    s.sessions.get_mut(&1).unwrap().target_id = None;
    check(w, &mut s, NOW + 1100);
    s.sessions.get_mut(&1).unwrap().target_id = Some(boss as i32);
    assert_eq!(
        check(w, &mut s, NOW + 1200).order(tank).unwrap().target(),
        Some(boss)
    );
}

fn guard(w: &LoadedWorldData, s: &mut WorldState, boss: u32, heals: bool) -> u32 {
    let t = w
        .npc_templates
        .values()
        .filter(|t| {
            t.is_killable()
                && t.is_attackable()
                && !t.raid_boss
                && t.exp > 0.
                && t.self_id != 5181
                && w.npc_combat_skills.get(&t.self_id).is_some_and(|skills| {
                    skills
                        .iter()
                        .any(|v| v.category == l2_world_data::SKILL_CAT_HEAL)
                }) == heals
        })
        .min_by_key(|t| ((t.level - 60).abs(), t.self_id))
        .unwrap();
    let id = spawn_npc_in_world(w, s, t.self_id, 119920, 120000, -3000);
    s.npc_world
        .minions_by_leader
        .entry(boss)
        .or_default()
        .push(id);
    s.npc_world.minion_leader_by_npc.insert(id, boss);
    id
}

fn sleep(s: &mut WorldState, id: u32) {
    s.npc_world.npc_effects.insert(
        id,
        vec![crate::game_server::effects::ActiveEffect {
            key: "sleep".into(),
            id: 1069,
            level: 1,
            name: "Sleep".into(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "sleep".into(),
            stack_family: None,
            stack_order: 1.,
            dispellable: true,
            toggle: false,
            stats: vec![],
            conditional_stats: vec![],
            bool_stats: vec![],
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_playable: false,
            source_id: 0,
            expires_at_ms: None,
            sequence: 1,
        }],
    );
}

#[test]
fn priority_for_healing_guard_and_no_accidental_wake_up() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        tank,
        dps,
        heal,
        boss,
        ..
    } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    let a = guard(w, &mut s, boss, false);
    let h = guard(w, &mut s, boss, true);
    s.sessions.get_mut(&1).unwrap().target_id = Some(a as i32);
    let b = check(w, &mut s, NOW);
    assert_eq!(b.order(tank).unwrap().target(), Some(boss));
    assert_eq!(b.order(dps).unwrap().target(), None);
    aggro(&mut s, boss, tank);
    let b = check(w, &mut s, NOW + 50);
    assert_eq!(b.order(tank).unwrap().target(), Some(boss));
    assert_eq!(b.order(dps).unwrap().target(), Some(h));
    assert_eq!(b.order(heal).unwrap().target(), None);
    assert!(is_huntable_mob(w, &s, dps as u32, h, NOW + 50));
    assert!(!super::super::offense::controlled_guard(&s, boss));
    sleep(&mut s, h);
    assert!(super::super::offense::controlled_guard(&s, boss));
    assert!(super::super::offense::controlled_guard(&s, a));
    assert!(!is_huntable_mob(w, &s, dps as u32, h, NOW + 51));
    assert_eq!(
        check(w, &mut s, NOW + 100).order(dps).unwrap().target(),
        Some(a)
    );
    sleep(&mut s, a);
    assert_eq!(
        check(w, &mut s, NOW + 150).order(dps).unwrap().target(),
        Some(boss)
    );
    s.npc_world.npc_effects.remove(&h);
    assert_eq!(
        check(w, &mut s, NOW + 200).order(dps).unwrap().target(),
        Some(h)
    );
    let l = &mut s.sim.living;
    l.bots[l.by_id[&dps]].level = 79;
    assert!(!check(w, &mut s, NOW + 250).order(dps).unwrap().aid);
    s.npc_world.npcs.get_mut(&boss).unwrap().dead = true;
    assert!(check(w, &mut s, NOW + 300).commands.is_empty());
}

#[test]
fn recent_hits_survive_target_change_and_expire_without_reusing_contributions() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        lead,
        tank,
        dps,
        boss,
        pid,
        ..
    } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    s.sessions.get_mut(&1).unwrap().target_id = None;
    let now = s.epoch_now_ms().max(0) as u64;
    record(&mut s, tank as u32, boss);
    s.npc_world
        .record_npc_damage_contrib(boss, lead as u32, 60., 100.);
    assert!(check(w, &mut s, now).commands.is_empty());
    assert!(!is_huntable_mob(w, &s, dps as u32, boss, now));
    record(&mut s, lead as u32, boss);
    let start = s.sim.living.bot_visibility.party_raids.recent[&lead].at;
    assert_eq!(check(w, &mut s, start).fights[&pid].phase, Phase::Combat);
    assert_eq!(
        check(w, &mut s, start + 6000).order(dps).unwrap().target(),
        Some(boss)
    );
    let b = check(w, &mut s, start + 15001);
    assert_eq!(b.fights[&pid].phase, Phase::Disengaged);
    assert!(b.commands.is_empty() && b.recent.is_empty());
    assert!(!is_huntable_mob(w, &s, dps as u32, boss, start + 15001));
    aggro(&mut s, boss, tank);
    let b = check(w, &mut s, start + 16000);
    assert_eq!(b.fights[&pid].phase, Phase::Combat);
    assert_eq!(b.order(dps).unwrap().target(), Some(boss));
    s.npc_world.npcs.get_mut(&boss).unwrap().combat = None;
    assert!(check(w, &mut s, start + 32000).commands.is_empty());
    assert!(check(w, &mut s, start + 47000).fights.is_empty());
}

#[test]
fn live_ai_aggro_healing_and_damage_use_normal_server_combat() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        lead,
        tank,
        dps,
        heal,
        boss,
        ..
    } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    // A Paladin also knows Holy Blessing. Ask the fighters to leave this
    // patient to the Bishop so the test checks the healer's own reach.
    for actor in [tank, dps] {
        let l = &mut s.sim.living;
        for spell in &l.bots[l.by_id[&actor]].profile.as_ref().unwrap().tactics.restores {
            l.bot_visibility.orders.set_preference(lead, actor, tank, spell.id, Some(false));
        }
    }
    let before = s.hot_world.get_entity(boss).unwrap().hp;
    let mut wounded = false;
    let mut healed = false;
    let mut dealt = false;
    let mut out = vec![];
    for at in (NOW..NOW + 45000).step_by(125) {
        bot_visibility::sync_visible_bots(w, &rt.store, &mut s, at, 3200., &mut out);
        tick_bot_pve_combat(w, &rt.store, &mut s, at, at, &mut out);
        if activity::victim(&s, boss) == Some(tank) && !wounded {
            assert!(
                s.sim.living.work.hot_taunts > 0
                    || s.hot_world.get_entity(boss).unwrap().hp < before
            );
            assert!(
                at - NOW <= 5000,
                "raid opener was starved by out-of-combat skills"
            );
            shift(&mut s, heal, 118100);
            vitals(&mut s, tank, 0.78);
            wounded = true;
        }
        let t = s.hot_world.get_entity(tank as u32).unwrap();
        // Passive regeneration while the healer closes a 1500-unit gap
        // is not proof that the requested cast reached the tank.
        if wounded && t.hp / t.max_hp > 0.79 && s.sim.living.work.hot_heals > 0 {
            healed = true;
        }
        if s.npc_world
            .npc_damage_contrib
            .get(&boss)
            .is_some_and(|c| c.contains_key(&(dps as u32)))
        {
            dealt = true;
        }
        if healed && dealt {
            break;
        }
    }
    assert!(
        wounded,
        "the tank did not open: {:?}",
        s.sim.living.bot_visibility.party_raids.order(tank)
    );
    assert!(dealt, "the fighter did not assist");
    assert!(
        healed,
        "the healer did not close range and heal: {:?}, {:?}",
        point(&s, heal as u32),
        s.sim.living.bot_visibility.party_raids.order(heal)
    );
    assert!(
        point(&s, heal as u32).unwrap().0 > 118100,
        "healer did not move"
    );
    assert!(s.sim.living.work.hot_heals > 0);
    assert!(!s.npc_world.npc_damage_contrib[&boss].contains_key(&(heal as u32)));
    assert!(s.hot_world.get_entity(boss).unwrap().hp < before);
}

fn lines(w: &LoadedWorldData, s: &mut WorldState, at: u64) -> Vec<(i64, String)> {
    use l2_c4_protocol::{PacketReader, unframe_body};
    s.sim.manual_now_ms = Some(at);
    let mut out = vec![];
    prepare(w, s, at, &mut out);
    out.iter()
        .filter_map(|cmd| {
            let OutboundCmd::Send(1, pkt) = cmd else {
                return None;
            };
            let data = unframe_body(pkt).unwrap();
            if data.first() != Some(&0x4a) {
                return None;
            }
            let mut r = PacketReader::new(&data);
            let speaker = r.read_d().unwrap() as i64;
            assert_eq!(r.read_d().unwrap(), party::CHAT_PARTY);
            let _ = r.read_s().unwrap();
            Some((speaker, r.read_s().unwrap()))
        })
        .collect()
}

#[test]
fn raid_callouts_yield_to_emergencies_and_only_participants_celebrate() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        tank,
        dps,
        heal,
        boss,
        ..
    } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    s.sim.config.bot_population.speech_language = "ru".into();
    aggro(&mut s, boss, tank);
    assert!(lines(w, &mut s, NOW).is_empty());
    s.hot_world.set_vitals(boss, 74., 100., 100., 100., 0., 0.);
    assert!(lines(w, &mut s, NOW + 7000).is_empty());
    vitals(&mut s, heal, 0.3);
    assert!(lines(w, &mut s, NOW + 8000).is_empty());
    vitals(&mut s, heal, 1.);
    let hp = lines(w, &mut s, NOW + 9000);
    assert_eq!(hp.len(), 1);
    assert_eq!(hp[0].0, dps);
    assert!(
        hp[0].1.contains("74%") && hp[0].1.chars().any(|c| ('а'..='я').contains(&c)),
        "{:?}",
        hp
    );
    assert!(lines(w, &mut s, NOW + 17000).is_empty());
    s.npc_world
        .record_npc_damage_contrib(boss, dps as u32, 60., 26.);
    defeated(&mut s, boss);
    s.npc_world.npc_damage_contrib.remove(&boss);
    s.npc_world.npcs.get_mut(&boss).unwrap().dead = true;
    let first = lines(w, &mut s, NOW + 19000);
    assert_eq!(first.len(), 1);
    assert!(lines(w, &mut s, NOW + 26000).is_empty());
    let reply = lines(w, &mut s, NOW + 27000);
    assert_eq!(reply.len(), 1);
    assert_ne!(first[0].0, reply[0].0);
    assert!(lines(w, &mut s, NOW + 39000).is_empty());
    assert!(s.sim.living.bot_visibility.party_raids.voices.is_empty());
}

#[test]
fn no_victory_for_a_different_command_or_after_leadership_loss() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group { tank, boss, .. } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    aggro(&mut s, boss, tank);
    assert!(lines(w, &mut s, NOW).is_empty());
    s.npc_world
        .record_npc_damage_contrib(boss, 99101, 60., 100.);
    defeated(&mut s, boss);
    s.npc_world.npcs.get_mut(&boss).unwrap().dead = true;
    assert!(lines(w, &mut s, NOW + 1000).is_empty());
    assert!(s.sim.living.bot_visibility.party_raids.voices.is_empty());
    s.npc_world.npcs.get_mut(&boss).unwrap().dead = false;
    assert!(lines(w, &mut s, NOW + 2000).is_empty());
    s.char_to_conn.clear();
    assert!(lines(w, &mut s, NOW + 11000).is_empty());
    let board = &s.sim.living.bot_visibility.party_raids;
    assert!(board.fights.is_empty() && board.voices.is_empty() && board.commands.is_empty());
}

#[test]
fn auxiliary_waits_for_main_contact_and_cannot_attack_from_a_distant_hold() {
    use crate::game_server::bots::companions::{direct, orders::Motion};
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        lead,
        tank,
        boss,
        pid,
        ..
    } = fixture(&rt, &mut s);
    let w = &rt.world_data;
    let aux = actor(&rt, &mut s, 440, 2);
    let p = s.sim.parties.insert_test_squad(pid, aux, 1);
    s.sim.living.bot_visibility.orders.set_rules(
        lead,
        &[aux],
        Rules {
            pull: Pull::Off,
            ..Default::default()
        },
    );
    let order = check(w, &mut s, NOW).order(aux).unwrap();
    assert!(order.preparing && order.target().is_none());
    s.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(boss);
    assert_eq!(
        check(w, &mut s, NOW + 200).order(aux).unwrap().target(),
        None
    );
    aggro(&mut s, boss, tank);
    let order = check(w, &mut s, NOW + 300).order(aux).unwrap();
    assert_eq!(order.target(), Some(boss));
    assert!(!order.taunt && !order.preparing);
    assert!(is_huntable_mob(w, &s, aux as u32, boss, NOW + 300));
    assert_eq!(s.sim.parties.members_of(p).unwrap(), &[aux]);
    shift(&mut s, aux, 118800);
    direct(&mut s, aux, lead, Motion::Hold);
    assert!(!is_huntable_mob(w, &s, aux as u32, boss, NOW + 300));
    assert_eq!(
        check(w, &mut s, NOW + 400).order(aux).unwrap().target(),
        None
    );
    direct(&mut s, aux, lead, Motion::Follow);
    assert_eq!(
        check(w, &mut s, NOW + 500).order(aux).unwrap().target(),
        Some(boss)
    );
    vitals(&mut s, tank, 0.);
    aggro(&mut s, boss, aux);
    assert!(matches!(
        check(w, &mut s, NOW + 600).order(aux).unwrap().goal,
        Goal::Escape(_)
    ));
}

#[test]
fn second_tank_rescues_the_healer_before_taking_over_for_the_dead_main_tank() {
    let (_d, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let Group {
        lead,
        tank,
        dps: off,
        heal,
        boss,
        pid,
    } = with_fighter(&rt, &mut s, 5);
    let w = &rt.world_data;
    s.sim.living.bot_visibility.orders.set_rules(
        lead,
        &[tank, off, heal],
        Rules {
            pull: Pull::Member(tank),
            ..Default::default()
        },
    );
    let add = guard(w, &mut s, boss, false);
    let priority = guard(w, &mut s, boss, true);
    aggro(&mut s, boss, tank);
    aggro(&mut s, add, heal);
    let board = check(w, &mut s, NOW);
    assert_eq!(board.fights[&pid].focus, Some(priority));
    let order = board.order(off).unwrap();
    assert_eq!(order.target(), Some(add));
    assert!(order.taunt);
    let mut out = vec![];
    tick_single_bot_pve(
        w,
        &rt.store,
        &mut s,
        off,
        NOW,
        NOW,
        &mut out,
        &mut BotPveBudget::unlimited(),
    );
    let paid = s.sim.living.bot_visibility.pve[&off].pending_skill.unwrap();
    assert_eq!(paid.taunt_target(), Some(add));
    let after = s.hot_world.get_entity(off as u32).unwrap().mp;
    let at = paid.land_at_ms;
    let b = check(w, &mut s, at);
    assert!(b.order(off).unwrap().taunt);
    assert_eq!(b.order(off).unwrap().target(), Some(add));
    tick_single_bot_pve(
        w,
        &rt.store,
        &mut s,
        off,
        at,
        at,
        &mut out,
        &mut BotPveBudget::unlimited(),
    );
    assert_eq!(s.sim.living.work.hot_taunts, 1);
    assert_eq!(s.hot_world.get_entity(off as u32).unwrap().mp, after);
    assert_eq!(activity::victim(&s, add), Some(off));
    aggro(&mut s, add, heal);
    assert!(!check(w, &mut s, at + 150).order(off).unwrap().taunt);
    vitals(&mut s, tank, 0.);
    aggro(&mut s, boss, off);
    let b = check(w, &mut s, at + 200);
    assert_eq!(b.fights[&pid].phase, Phase::Combat);
    assert_eq!(b.fights[&pid].tank, Some(off));
    assert_eq!(b.order(off).unwrap().target(), Some(boss));
}
