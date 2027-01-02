use super::*;
use crate::{
    data_loader::SpawnPeriod,
    game_server::{
        npc_world::{NpcCombatState, SpawnBlueprint},
        teleport::tests::{setup_runtime, spawn_npc_in_world},
    },
};

fn monster(w: &LoadedWorldData) -> u32 {
    w.npc_templates
        .values()
        .filter(|t| {
            t.kind == "Monster"
                && !t.raid_boss
                && t.max_hp > 0.
                && !w.raid_minion_ids.contains(&t.self_id)
        })
        .map(|t| t.self_id)
        .min()
        .unwrap()
}
fn spawn(
    w: &LoadedWorldData,
    s: &mut WorldState,
    npc: u32,
    x: i32,
    z: i32,
    clan: &str,
    aggro: f32,
) -> u32 {
    let id = spawn_npc_in_world(w, s, npc, 120000 + x, 120000, -3000 + z);
    let n = s.npc_world.npcs.get_mut(&id).unwrap();
    Arc::make_mut(&mut n.template).hostile = aggro > 0.;
    n.blueprint = Some(Arc::new(SpawnBlueprint {
        template: Arc::clone(&n.template),
        fixed_coord: None,
        bounds: Arc::from([]),
        respawn_sec: 30,
        bias_sec: 0,
        period: SpawnPeriod::Always,
        aggro_radius: aggro,
        clan_name: Arc::from(clan),
        help_radius: 250.,
        has_spoils: false,
    }));
    id
}

#[test]
fn clan_and_hostility_share_one_slot_and_use_distinct_xy_and_z_boundaries() {
    let (_dir, r) = setup_runtime();
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let npc = monster(w);
    let id = spawn(w, &mut s, npc, 0, 0, "forest", 0.);
    let mut ids = vec![id];
    for (x, z, clan, aggro) in [
        (250, 600, "forest", 0.),
        (-900, -400, "", 900.),
        (100, 0, "forest", 800.),
        (251, 0, "forest", 0.),
        (250, 601, "forest", 0.),
        (0, 401, "other", 800.),
        (901, 0, "other", 900.),
        (88, 0, "", 0.),
    ] {
        ids.push(spawn(w, &mut s, npc, x, z, clan, aggro));
    }
    let helper = ids[1];
    assert_eq!(Pack::new(w, &s, &ids).size(&s, &s.npc_world.npcs[&id]), 4);
    for i in 0..64 {
        ids.push(spawn(w, &mut s, npc, 4000 - i * 7, 0, "forest", 900.));
    }
    ids.reverse();
    let pack = Pack::new(w, &s, &ids);
    assert!(pack.mobs.len() > LINEAR_LIMIT);
    assert_eq!(pack.size(&s, &s.npc_world.npcs[&id]), 4);
    // Stale handles and protected entities cannot inflate risk.
    let rogue = spawn(w, &mut s, npc, 10, 0, "forest", 1000.);
    Arc::make_mut(&mut s.npc_world.npcs.get_mut(&rogue).unwrap().template).raid_boss = true;
    ids.extend([rogue, u32::MAX]);
    s.npc_world.npcs.get_mut(&helper).unwrap().dead = true;
    assert_eq!(Pack::new(w, &s, &ids).size(&s, &s.npc_world.npcs[&id]), 3);
}

#[test]
fn leader_and_siblings_only_join_from_the_same_idle_scan() {
    let (_dir, r) = setup_runtime();
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let npc = monster(w);
    let lead = spawn(w, &mut s, npc, 0, 0, "clan", 500.);
    let a = spawn(w, &mut s, npc, 20, 0, "clan", 500.);
    let b = spawn(w, &mut s, npc, 1500, 0, "clan", 500.);
    let busy = spawn(w, &mut s, npc, 40, 0, "clan", 500.);
    let other = spawn(w, &mut s, npc, 50, 0, "", 0.);
    s.npc_world.npcs.get_mut(&busy).unwrap().combat = Some(NpcCombatState {
        target_id: 999,
        combat_start_at_ms: 0,
        combat_active_at_ms: 0,
        swing_end_ms: 1000,
        pending_hit: None,
        unreachable_since_ms: None,
    });
    for id in [a, b, busy] {
        s.npc_world.minion_leader_by_npc.insert(id, lead);
    }
    s.npc_world.minions_by_leader.insert(lead, vec![a, b, busy]);
    let ids = [lead, a, b, busy, other];
    let pack = Pack::new(w, &s, &ids);
    let members = |pack: &Pack, id| pack.size(&s, &s.npc_world.npcs[&id]);
    assert_eq!(members(&pack, lead), 3);
    assert_eq!(members(&pack, a), 3);
    assert_eq!(members(&pack, b), 3);
    assert_eq!(members(&pack, other), 2);
    assert_eq!(members(&Pack::new(w, &s, &[lead, a, busy]), a), 2);
    let mut many = ids.to_vec();
    for i in 0..48 {
        let child = spawn(w, &mut s, npc, 1000 + i, 0, "clan", 500.);
        s.npc_world.minion_leader_by_npc.insert(child, lead);
        many.push(child);
    }
    many.reverse();
    assert_eq!(Pack::new(w, &s, &many).size(&s, &s.npc_world.npcs[&a]), 51);
}
