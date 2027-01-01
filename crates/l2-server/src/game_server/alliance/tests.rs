use super::*;
use crate::game_server::clan::tests::{setup_clan_runtime, spawn_clan_player};
use l2_hot_world_core::{EntitySpec, FLAG_REAL_PLAYER};

fn target(rt: &GameRuntime, s: &mut WorldState, conn: u64, npc: u32) {
    let id = s.sessions[&conn].actor.as_ref().unwrap().char_id;
    let object = s
        .npc_world
        .npcs
        .iter()
        .find(|(_, n)| n.template.self_id == npc)
        .map(|(oid, _)| *oid)
        .unwrap_or_else(|| {
            npc_world::spawn_quest_npc(&rt.world_data, s, id, 0, npc, 1, 1, 1, 0, &mut Vec::new())
                .unwrap()
        });
    s.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(npc_dialog::ActiveNpcTalk {
        self_id: npc,
        object_id: object,
        name: "Quest NPC".into(),
        title: String::new(),
    });
}
pub(in crate::game_server) fn command(
    rt: &GameRuntime,
    s: &mut WorldState,
    conn: u64,
    npc: u32,
    op: &str,
) {
    target(rt, s, conn, npc);
    quests::handle_bypass_quest(rt, s, conn, &["quest", "501", op], &mut Vec::new());
}
pub(in crate::game_server) fn enter(rt: &GameRuntime, s: &mut WorldState, leader: i64, conn: u64) {
    s.char_to_conn.insert(leader, conn);
    s.hot_world
        .upsert_entity(EntitySpec {
            entity_id: leader as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 200.,
            max_hp: 200.,
            mp: 100.,
            max_mp: 100.,
            cp: 80.,
            max_cp: 80.,
            hp_regen: 1.,
            mp_regen: 1.,
            cp_regen: 1.,
            x: 0.,
            y: 0.,
            z: 0.,
            move_speed: 120.,
            aggro_radius: 0.,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        })
        .unwrap();
    target(rt, s, conn, 7756);
}
fn members(rt: &GameRuntime, s: &mut WorldState, clan: i64) -> [i64; 3] {
    let members = [2u64, 3, 4].map(|conn| {
        let name = ["Aron", "Beryl", "Cyrus"][conn as usize - 2];
        let id = spawn_clan_player(rt, s, conn, name, name, 1);
        assert!(
            rt.store
                .lock()
                .unwrap()
                .add_clan_member(id, clan, 0)
                .unwrap()
        );
        s.sessions
            .get_mut(&conn)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .clan_id = clan;
        id
    });
    for (slot, id) in members.iter().enumerate() {
        command(rt, s, 1, 7759, &format!("assign_{slot}_{id}"));
    }
    command(rt, s, 1, 7759, &format!("choose_blood_{}", members[0]));
    command(rt, s, 1, 7759, "ritual");
    assert_eq!(s.sim.alliance.trials[&clan].stage, Stage::Loyalty);
    for (i, &id) in members.iter().enumerate() {
        command(rt, s, i as u64 + 2, 7757, "pledge");
        assert!(!alive(s, id));
    }
    for (i, &id) in members.iter().enumerate() {
        let target = id as u32;
        let snap = s.hot_world.get_entity(target).unwrap();
        s.hot_world.set_vitals(
            target,
            snap.max_hp,
            snap.max_hp,
            snap.max_mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        s.hot_world.set_flags(target, snap.flags | FLAG_ALIVE);
        command(rt, s, i as u64 + 2, 7759, "deliver");
        assert!(s.sim.alliance.trials[&clan].members[i].loyalty_delivered);
    }
    command(rt, s, 1, 7759, "poison");
    assert_eq!(s.sim.alliance.trials[&clan].stage, Stage::Gathering);
    assert!(
        s.sessions[&1]
            .effects
            .iter()
            .any(|e| e.key == "clan_alliance_poison" && !e.dispellable)
    );
    members
}

fn hit(rt: &GameRuntime, s: &mut WorldState, actor: i64, object: u32) {
    let hp = s.hot_world.get_entity(object).unwrap().hp;
    let damage = combat::apply_damage_with_stats(
        &rt.world_data,
        &rt.store,
        s,
        actor as u32,
        object,
        hp.ceil() as i32 + 100,
        s.wall_clock.now_ms(),
        &mut Vec::new(),
    );
    assert!(
        damage > 0,
        "{} hp {hp}",
        s.npc_world.npcs[&object].template.self_id
    );
}

pub(in crate::game_server) fn earn_voucher(
    rt: &GameRuntime,
    s: &mut WorldState,
    leader: i64,
    clan: i64,
) {
    let team = members(rt, s, clan);
    s.npc_world.rng = l2_hot_combat_core::CombatRng::new(501);
    for (i, h) in ALLIANCE_HERBS.iter().enumerate() {
        let id = team[i];
        for _ in 0..64 {
            let object = npc_world::spawn_quest_npc(
                &rt.world_data,
                s,
                id,
                500,
                h.npc_id,
                20,
                20,
                0,
                0,
                &mut vec![],
            )
            .unwrap();
            hit(rt, s, id, object);
            npc_world::despawn_quest_npc(s, object, &mut vec![]);
            if s.sim.alliance.trials[&clan].members[i].herb {
                break;
            }
        }
        assert!(
            s.sim.alliance.trials[&clan].members[i].herb,
            "missing {}",
            h.name
        );
    }
    s.npc_world.rng = l2_hot_combat_core::CombatRng::new(501);
    command(rt, s, 2, 7758, "chests");
    let mut ids: Vec<_> = s
        .npc_world
        .quest_spawns
        .iter()
        .filter(|(_, meta)| meta.quest_id == 501)
        .map(|(k, _)| *k)
        .collect();
    assert_eq!(ids.len(), 16);
    ids.sort_unstable();
    let win = s.sim.alliance.trials[&clan]
        .chests
        .as_ref()
        .unwrap()
        .winning_types
        .clone()
        .unwrap();
    s.hot_world
        .set_position(team[0] as u32, 102250., 103300., -3500.);
    for oid in ids {
        assert_eq!(s.hot_world.get_entity(oid).unwrap().hp, 1.);
        assert!(chests::ticket(s, team[1], oid).is_none());
        if !win.contains(&s.npc_world.npcs[&oid].template.self_id) {
            continue;
        }
        hit(rt, s, team[0], oid);
        if s.sim.alliance.trials[&clan].chests.as_ref().unwrap().bingo >= 4 {
            break;
        }
    }
    assert_eq!(
        s.sim.alliance.trials[&clan].chests.as_ref().unwrap().bingo,
        4
    );
    assert_eq!(
        s.npc_world
            .quest_spawns
            .values()
            .filter(|m| m.quest_id == 501)
            .count(),
        0
    );
    s.hot_world.set_position(team[0] as u32, 0., 0., 0.);
    command(rt, s, 2, 7758, "blood");
    assert!(s.sim.alliance.trials[&clan].blood_obtained);
    for conn in 2..=4 {
        command(rt, s, conn, 7759, "deliver");
    }
    command(rt, s, 1, 7759, "cure");
    assert_eq!(s.sim.alliance.trials[&clan].stage, Stage::Cured);
    let item = rt
        .store
        .lock()
        .unwrap()
        .load_items(leader)
        .unwrap()
        .into_iter()
        .find(|it| it.self_id == 3889)
        .unwrap();
    rt.on_use_item(s, 1, item.id as i32, &mut vec![]);
    assert!(
        !s.sessions[&1]
            .effects
            .iter()
            .any(|e| e.key == "clan_alliance_poison")
    );
    assert!(s.sim.alliance.trials[&clan].antidote_used);
    target(rt, s, 1, 7756);
}

#[test]
fn npc_distance_and_ownership_then_lethal_poison_and_cleanup() {
    let (_temp, rt) = setup_clan_runtime("lethal-trial");
    let mut s = rt.state.lock().unwrap();
    let id = spawn_clan_player(&rt, &mut s, 1, "leader", "Lord", 50);
    let clan = {
        let mut db = rt.store.lock().unwrap();
        let clan = db.create_clan("Allied", id).unwrap().id;
        db.set_clan_level(clan, 3).unwrap();
        clan
    };
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = clan;
    s.hot_world.set_position(id as u32, 300., 0., 0.);
    command(&rt, &mut s, 1, 7756, "accept");
    assert!(s.sim.alliance.trials.is_empty());
    s.hot_world.set_position(id as u32, 0., 0., 0.);
    command(&rt, &mut s, 1, 7757, "accept");
    assert!(s.sim.alliance.trials.is_empty());
    command(&rt, &mut s, 1, 7756, "accept");
    let _ = members(&rt, &mut s, clan);
    let before = s.hot_world.get_entity(id as u32).unwrap();
    let now = s.epoch_now_ms();
    tick(&rt.world_data, &rt.store, &mut s, now + 1000, &mut vec![]);
    let after = s.hot_world.get_entity(id as u32).unwrap();
    assert_eq!((after.hp, after.cp), (before.hp - 50., before.cp));
    tick(&rt.world_data, &rt.store, &mut s, now + 120000, &mut vec![]);
    assert!(!alive(&s, id));
    assert!(s.sim.alliance.trials.is_empty());
    assert!(rt.store.lock().unwrap().player_trials().unwrap().is_empty());
    assert!(
        rt.store
            .lock()
            .unwrap()
            .load_items(id)
            .unwrap()
            .iter()
            .all(|r| r.self_id != 3872)
    );
}

#[test]
fn restoring_the_trial_keeps_the_layout_and_deadline_and_never_respawns_a_spent_slot() {
    let (_tmp, rt) = setup_clan_runtime("reload-chests");
    let mut s = rt.state.lock().unwrap();
    let leader = spawn_clan_player(&rt, &mut s, 1, "lord", "Kaiser", 64);
    let clan = {
        let mut st = rt.store.lock().unwrap();
        let id = st.create_clan("Summit", leader).unwrap().id;
        st.set_clan_level(id, 3).unwrap();
        id
    };
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = clan;
    command(&rt, &mut s, 1, 7756, "accept");
    let ids = members(&rt, &mut s, clan);
    let now = s.wall_clock.now_ms();
    let snapshot = effects::serialize_effects_json(&s.sessions[&1].effects, now);
    assert!(!snapshot.contains(POISON_KEY));
    let start = s.sim.alliance.trials[&clan].poisoned_at;
    s.sessions.get_mut(&1).unwrap().effects.clear();
    s.sim.alliance = Board::default();
    for _ in 0..2 {
        connected(&rt.world_data, &rt.store, &mut s, leader, &mut vec![])
    }
    assert_eq!(s.sim.alliance.trials[&clan].poisoned_at, start);
    assert_eq!(
        s.sessions[&1]
            .effects
            .iter()
            .filter(|e| e.key == POISON_KEY)
            .count(),
        1
    );
    command(&rt, &mut s, 2, 7758, "chests");
    let layout = |s: &WorldState| {
        let mut v: Vec<_> = s
            .sim
            .alliance
            .chests
            .iter()
            .map(|(&id, t)| (t.slot, s.npc_world.npcs[&id].template.self_id))
            .collect();
        v.sort_unstable();
        v
    };
    let mut before = layout(&s);
    assert_eq!(before.len(), 16);
    let obj = s
        .sim
        .alliance
        .chests
        .iter()
        .find(|(_, t)| t.slot == 8)
        .map(|(&id, _)| id)
        .unwrap();
    s.hot_world
        .set_position(ids[0] as u32, 102250., 103300., -3500.);
    hit(&rt, &mut s, ids[0], obj);
    let round = s.sim.alliance.trials[&clan].chests.clone().unwrap();
    assert_eq!(round.kills, vec![8]);
    npc_world::clear_quest_spawns_for_owner(&mut s, ids[0], Some(QUEST_ID), None, &mut vec![]);
    s.sim.alliance = Board::default();
    assert!(load(&rt.world_data, &rt.store, &mut s, &mut vec![]));
    before.retain(|v| v.0 != 8);
    assert_eq!(layout(&s), before);
    assert_eq!(s.sim.alliance.trials[&clan].chests.as_ref(), Some(&round));
    assert!(chests::ticket(&s, ids[0], obj).is_none());
}
