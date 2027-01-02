use super::super::super::{
    fight::Action,
    tests::{add, sync},
};
use super::*;
use crate::game_server::{
    GameRuntime, bots::living_world::make_bot_with_class, clan::tests::spawn_clan_player,
};
use l2_siege_core::tactics::layout;

fn start(
    rt: &GameRuntime,
    s: &mut WorldState,
    classes: &[u32],
    point: Point,
) -> (i64, i64, Vec<i64>) {
    s.sim.manual_now_ms = Some(10000);
    let now = s.epoch_now_ms();
    let leader = spawn_clan_player(rt, s, 1, "general", "General", 70);
    let clan = rt
        .store
        .lock()
        .unwrap()
        .create_clan("Terns", leader)
        .unwrap()
        .id;
    s.sim.config.bot_population.enabled = true;
    s.sim.config.sieges.enabled = true;
    s.sim.config.sieges.bot_sieges = true;
    s.sim.living.initialized = true;
    s.hot_world.set_position(
        leader as u32,
        point.0 as f32,
        point.1 as f32,
        point.2 as f32,
    );
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = clan;
    castle::ensure_castles_initialized(&mut s.sim, &rt.store, now);
    let c = &mut s.sim.sieges[0];
    c.active = true;
    c.starts_at = now - 2000;
    c.ends_at = now + 7_200_000;
    c.registrations = vec![(clan, "attacker".into())];
    {
        let mut db = rt.store.lock().unwrap();
        db.set_clan_level(clan, 4).unwrap();
        db.save_castle_siege_registrations(1, &c.registrations)
            .unwrap();
        db.begin_castle_defense(book::window(c), None, now).unwrap();
    }
    castle::ensure_castle_doors(s, 1);
    castle::ensure_castle_structures(&rt.world_data, s, 1);
    let mut members = vec![(leader, "General")];
    let mut ids = Vec::new();
    for (index, &class) in classes.iter().enumerate() {
        let seq = 870 + index as u64;
        let mut b = make_bot_with_class(
            &rt.world_data,
            &[],
            &rt.store,
            seq,
            "human",
            seq,
            Some(70),
            now,
            78,
            Some(class),
            None,
            None,
        )
        .unwrap();
        assert!(
            rt.store
                .lock()
                .unwrap()
                .add_clan_member(b.id, clan, 0)
                .unwrap()
        );
        (b.loc_x, b.loc_y, b.loc_z) = point;
        b.clan_id = clan;
        b.activity = "party_companion".into();
        b.phase = "hot".into();
        b.party_id = None;
        b.merchant_title = None;
        b.afk_shop = None;
        b.karma = 0;
        b.hp = b.max_hp;
        b.mp = b.max_mp;
        crate::game_server::bots::living_world::stop_bot_movement(&mut b, now);
        ids.push(b.id);
        members.push((b.id, "Wing"));
        s.sim.living.add_bot(b);
    }
    let main = s.sim.parties.insert_test_party(leader, 3, &members);
    s.sessions.get_mut(&1).unwrap().party_id = Some(main);
    (leader, clan, ids)
}
fn step(rt: &GameRuntime, s: &mut WorldState, time: u64) -> Vec<crate::game_server::OutboundCmd> {
    s.sim.manual_now_ms = Some(time);
    let now = s.epoch_now_ms();
    let mut out = Vec::new();
    super::super::super::tick_with_output(&rt.world_data, &rt.store, s, now, &mut out);
    sync(rt, s, now);
    out
}
fn action(rt: &GameRuntime, s: &mut WorldState, id: i64, time: u64) {
    s.sim.manual_now_ms = Some(time);
    let idx = s.sim.living.by_id[&id];
    s.sim.living.bot_visibility.pve.entry(id).or_default();
    let now = s.epoch_now_ms();
    assert!(skills::act(
        &rt.world_data,
        &rt.store,
        s,
        idx,
        now as u64,
        &mut vec![]
    ));
}
fn command(rt: &GameRuntime, s: &mut WorldState, args: &[&str]) -> wire::Snapshot {
    snapshot(rt, s, 1, 1, args, None)
}

#[test]
fn captain_breaks_second_leaf_then_orders_a_guarded_post_without_losing_companions() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let gate = layout(1).unwrap().door(19210002).unwrap();
    let (leader, _, ids) = start(&rt, &mut s, &[2, 16], gate.strike);
    let id = ids[0];
    let msg = command(&rt, &mut s, &["now", "attack", "door-19210002", "main"]);
    assert_eq!(msg.message, "Order issued.");
    step(&rt, &mut s, 12000);
    assert_eq!(s.sim.living.bots[0].activity, "siege");
    let oid = goals::door(&s, gate.id).unwrap().object_id;
    let d = s.sim.living.siege.member(id).unwrap();
    assert_eq!(d.action, Action::Door(oid));
    assert_eq!(s.sim.living.siege.group(id), Some(ids.as_slice()));
    let hp = goals::door(&s, gate.id).unwrap().hp;
    let twin = goals::door(&s, gate.sibling.unwrap()).unwrap().hp;
    action(&rt, &mut s, id, 12100);
    assert!(goals::door(&s, gate.id).unwrap().hp < hp);
    assert_eq!(goals::door(&s, gate.sibling.unwrap()).unwrap().hp, twin);
    assert!(castle::apply_damage_to_door(&mut s, id as u32, oid, i32::MAX, &mut vec![]) > 0);
    step(&rt, &mut s, 13000);
    assert!(command(&rt, &mut s, &[]).orders.is_empty());
    assert_eq!(
        command(&rt, &mut s, &["now", "hold", "artifact-7250", "main"]).orders[0].id,
        2
    );
    step(&rt, &mut s, 14000);
    assert!(s.sim.living.siege.commanded(id));
    assert!(s.sim.living.companion(id));
    let party = s.sessions[&1].party_id.unwrap();
    assert_eq!(
        s.sim.parties.members_of(party).unwrap(),
        &[leader, id, ids[1]]
    );
    s.sim.sieges[0].active = false;
    step(&rt, &mut s, 14100);
    assert!(!s.sim.living.siege.commanded(id));
    assert!(
        s.sim
            .living
            .bots
            .iter()
            .all(|b| b.activity == "party_companion")
    );
}

#[test]
fn backup_deploys_once_after_shortage_and_stop_dismisses_only_the_engine() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let gate = layout(1).unwrap().door(19210001).unwrap();
    let pad = goals::pos(gate.route.unwrap().golem_deploy.unwrap());
    let (_, _, ids) = start(&rt, &mut s, &[57, 57, 2], pad);
    let crew = [ids[0].to_string(), ids[1].to_string()];
    let args = ["now", "golem", "door-19210001", "main", &crew[0], &crew[1]];
    let report = command(&rt, &mut s, &args);
    assert!(report.message.contains("needs"), "{}", report.message);
    assert_eq!(report.orders.len(), 1);
    let backup = ids[1];
    add(&mut s.sim.living.bots[1], 1459, 300);
    add(&mut s.sim.living.bots[1], 2131, 70);
    let amount = s.sim.living.bots[1].spare(1459);
    step(&rt, &mut s, 12000);
    assert!(matches!(
        s.sim.living.siege.member(backup).unwrap().action,
        Action::Engine(_, _)
    ));
    action(&rt, &mut s, backup, 12500);
    let status = command(&rt, &mut s, &[]);
    assert_eq!(status.parties[0].members[2].action, "siege_summon:300000");
    assert!(status.message.is_empty(), "{}", status.message);
    step(&rt, &mut s, 312500);
    action(&rt, &mut s, backup, 312500);
    assert!(s.npc_world.active_summon_for_owner(backup).is_some());
    assert!(s.sim.living.bots[1].spare(1459) < amount);
    assert_eq!(
        command(&rt, &mut s, &["stop", "1"]).message,
        "Order stopped."
    );
    step(&rt, &mut s, 313000);
    assert!(s.npc_world.active_summon_for_owner(backup).is_none());
    assert!(s.sim.living.companion(backup));
}

#[test]
fn one_call_for_ranged_help_then_the_reinforcing_archer_clears_the_post() {
    use super::super::super::tests::equip;
    use crate::game_server::party::{self, PartyRemovalReason};
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let gate = layout(1).unwrap().door(19210001).unwrap();
    let (x, y, z) = gate.outside;
    let (_, clan, ids) = start(&rt, &mut s, &[2, 9], gate.outside);
    let main = s.sessions[&1].party_id.unwrap();
    assert!(!party::remove_member_from_party(
        &mut s,
        main,
        ids[1],
        PartyRemovalReason::Expelled,
        &mut vec![]
    ));
    let aux = s.sim.parties.insert_test_squad(main, ids[1], clan);
    let archer = &mut s.sim.living.bots[1];
    archer.activity = "party_companion".into();
    equip(
        &rt.world_data,
        archer,
        &[4828, 2376, 2379, 2415, 5714, 5730],
    );
    castle::spawn_castle_guards(&rt.world_data, &mut s, 1, Some(1));
    let g = &mut s.npc_world.siege_runtime.guards[0];
    (g.x, g.y, g.z) = ((x + 80).into(), y.into(), (z + 210).into());
    let guard = g.object_id.unwrap();
    assert!(
        s.hot_world
            .set_position(guard, (x + 80) as f32, y as f32, (z + 210) as f32)
    );
    let command1 = command(&rt, &mut s, &["now", "clear", "door-19210001", "main"]);
    assert_eq!(command1.message, "Order issued.");
    let alerts = step(&rt, &mut s, 12000);
    assert_eq!(alerts.len(), 1);
    let m = s.sim.living.siege.member(ids[0]).unwrap();
    assert_eq!(m.status, "siege_waiting_for_ranged");
    assert!(step(&rt, &mut s, 13000).is_empty());
    let reinforcements = command(&rt, &mut s, &["reinforce", "1", "p1"]);
    assert_eq!(reinforcements.message, "Reinforcements assigned.");
    assert!(step(&rt, &mut s, 13010).is_empty());
    let m = s.sim.living.siege.member(ids[1]).unwrap();
    assert_eq!(m.action, Action::Npc(guard));
    assert_eq!(m.status, "siege_clearing_approach");
    assert!(s.sim.living.companion(ids[0]));
    assert!(s.sim.living.companion(ids[1]));
    assert!(
        !command(&rt, &mut s, &[])
            .encode()
            .contains("needs ranged support")
    );
    party::tick_party(&mut s, 13500, &mut vec![]);
    assert!(s.sim.parties.squad(aux).is_some());
    let now = s.epoch_now_ms();
    castle::on_siege_npc_killed(&mut s, guard, now as u64);
    assert!(step(&rt, &mut s, 14000).is_empty());
    assert!(command(&rt, &mut s, &[]).orders.is_empty());
    assert_eq!(s.sim.parties.members_of(aux).unwrap(), &ids[1..]);
}

#[test]
fn expulsion_during_deployment_cancels_the_cast_without_spending_or_abandoning_the_rest() {
    use crate::game_server::party::{self, PartyRemovalReason};
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let gate = layout(1).unwrap().door(19210001).unwrap();
    let pad = goals::pos(gate.route.unwrap().golem_deploy.unwrap());
    let (_, _, ids) = start(&rt, &mut s, &[57, 2], pad);
    add(&mut s.sim.living.bots[0], 1459, 300);
    add(&mut s.sim.living.bots[0], 2131, 70);
    let stock = s.sim.living.bots[0].spare(1459);
    let main = s.sessions[&1].party_id.unwrap();
    assert_eq!(
        command(
            &rt,
            &mut s,
            &["now", "golem", "door-19210001", "main", &ids[0].to_string()]
        )
        .message,
        "Order issued."
    );
    step(&rt, &mut s, 11000);
    action(&rt, &mut s, ids[0], 11100);
    assert!(s.sim.living.siege.member(ids[0]).unwrap().cast.is_some());
    assert!(!party::remove_member_from_party(
        &mut s,
        main,
        ids[0],
        PartyRemovalReason::Expelled,
        &mut vec![]
    ));
    assert!(!s.sim.living.companion(ids[0]));
    assert!(s.sim.living.siege.member(ids[0]).is_none());
    step(&rt, &mut s, 311500);
    assert!(s.npc_world.active_summon_for_owner(ids[0]).is_none());
    assert_eq!(s.sim.living.bots[0].spare(1459), stock);
    assert_eq!(
        s.sim.living.siege.member(ids[1]).unwrap().status,
        "siege_waiting_for_engineer"
    );
    assert_eq!(command(&rt, &mut s, &[]).orders.len(), 1);
}

#[test]
fn assembling_defenders_hold_the_field_then_share_a_post_and_never_follow_into_town() {
    use crate::game_server::party;
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let gate = layout(1).unwrap().door(19210001).unwrap();
    let (leader, clan, ids) = start(&rt, &mut s, &[2], gate.outside);
    let c = &mut s.sim.sieges[0];
    c.active = false;
    let original = c.starts_at;
    c.starts_at += 30000;
    c.registrations = vec![(clan, "defender".into()), (clan + 1, "attacker".into())];
    step(&rt, &mut s, 12000);
    let m = s.sim.living.siege.member(ids[0]).unwrap();
    assert_eq!(m.status, "siege_assembling");
    assert_eq!(m.action, Action::Wait);
    let c = &mut s.sim.sieges[0];
    c.starts_at = original;
    c.active = true;
    let model = command(&rt, &mut s, &["now", "hold", "door-19210002", "main"]);
    assert!(model.defending);
    assert_eq!(model.message, "Order issued.");
    step(&rt, &mut s, 13100);
    let b = &s.sim.living.bots[0];
    let dest = (b.target_x, b.target_y, b.target_z);
    assert!(fight::distance(dest, gate.post.unwrap()) < 70.);
    s.hot_world.set_position(leader as u32, 0., 0., 0.);
    party::tick_party(&mut s, 13400, &mut vec![]);
    let b = &s.sim.living.bots[0];
    assert_eq!(dest, (b.target_x, b.target_y, b.target_z));
    assert_eq!(fight::location(b), gate.outside);
    s.char_to_conn.remove(&leader);
    step(&rt, &mut s, 13500);
    assert!(s.sim.living.siege.member(ids[0]).is_none());
}

#[test]
fn committed_commands_remain_readable_while_checkpointing_but_no_new_order_leaks_out() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    let gate = layout(1).unwrap().door(19210001).unwrap();
    start(&rt, &mut s, &[2], gate.outside);
    s.sim.inventory_reader = Some(rt.store.lock().unwrap().inventory_reader().unwrap());
    assert_eq!(
        command(&rt, &mut s, &["now", "attack", "door-19210001", "main"])
            .orders
            .len(),
        1
    );
    s.sim.living.siege.commands.ledgers.clear();
    let writer = rt.store.lock().unwrap();
    let snapshot = command(&rt, &mut s, &[]);
    assert!(snapshot.registered && snapshot.active && snapshot.ready);
    assert_eq!(snapshot.orders.len(), 1);
    assert!(
        command(&rt, &mut s, &["stop", "1"])
            .message
            .contains("busy")
    );
    assert_eq!(command(&rt, &mut s, &[]).orders.len(), 1);
    drop(writer);
    assert!(command(&rt, &mut s, &["stop", "1"]).orders.is_empty());
}
