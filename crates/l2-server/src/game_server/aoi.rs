//! Area-of-interest refresh and visibility broadcast helpers (players and NPCs).

use super::bots::{
    arrived_bot_at, arrived_bots_len, clear_bot_target_refs, clear_desired_bots,
    compute_aoi_bot_diff, departed_bot_at, departed_bots_len, insert_desired_bot, is_tracked,
    queue_bot_arrival,
};
use super::*;

pub(super) fn live_char_info_for_session(
    state: &WorldState,
    conn_id: u64,
) -> Option<(i64, Vec<u8>)> {
    let session = state.sessions.get(&conn_id)?;
    let actor = session.actor.as_ref()?;
    let entity_id = actor.char_id as u32;
    let snap = state.hot_world.get_entity(entity_id)?;
    let x = f64_to_i32(f64::from(snap.x));
    let y = f64_to_i32(f64::from(snap.y));
    let z = f64_to_i32(f64::from(snap.z));
    let is_dead = (snap.flags & FLAG_ALIVE) == 0;
    let mut pkt = build_char_info_packet(actor, x, y, z, is_dead);
    let boat_id = state.sim.vehicles.boat_id_for_char(actor.char_id);
    if boat_id != 0 {
        super::vehicles::patch_entity_boat_id(&mut pkt, boat_id);
    }
    Some((actor.char_id, pkt))
}

/// Vertical window for NPC visibility. Multi-level catacombs sit ~1,700u
/// below the surface while normal hills/walls stay inside this window.
pub(super) const NPC_VISIBILITY_MAX_Z_DELTA: f64 = 1200.0;

pub(super) fn refresh_all_aoi(
    state: &mut WorldState,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    state.aoi_online_scratch.clear();
    for (&char_id, &conn_id) in &state.char_to_conn {
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.pending_appear.is_some())
        {
            continue;
        }
        if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
            state.aoi_online_scratch.push((
                conn_id,
                char_id,
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(snap.z),
            ));
        }
    }

    let now_ms = state.wall_clock.now_ms();
    let online_len = state.aoi_online_scratch.len();
    for idx in 0..online_len {
        let (conn_id, char_id, x, y, z) = state.aoi_online_scratch[idx];
        state.aoi_scratch_ids.clear();
        state
            .aoi_grid
            .query_radius_into(x, y, aoi_radius, &mut state.aoi_scratch_ids);

        state.aoi_desired_actors.clear();
        state.aoi_desired_npcs.clear();
        state.aoi_desired_ground_items.clear();
        clear_desired_bots(&mut state.sim.living);
        for &eid in &state.aoi_scratch_ids {
            let id_i64 = i64::from(eid);
            if id_i64 != char_id
                && state.char_to_conn.get(&id_i64).is_some_and(|&other_conn| {
                    state
                        .sessions
                        .get(&other_conn)
                        .is_some_and(|s| s.pending_appear.is_none())
                })
            {
                state.aoi_desired_actors.insert(id_i64);
            } else if is_tracked(&state.sim.living, id_i64) {
                insert_desired_bot(&mut state.sim.living, id_i64);
            } else if state.npc_world.npcs.contains_key(&eid)
                && state.npc_world.is_quest_spawn_visible_to(eid, char_id, now_ms)
            {
                let dz = state
                    .hot_world
                    .get_entity(eid)
                    .map(|s| (f64::from(s.z) - z).abs())
                    .unwrap_or(0.0);
                if dz <= NPC_VISIBILITY_MAX_Z_DELTA {
                    state.aoi_desired_npcs.insert(eid);
                }
            } else if state.ground_items.contains(eid) {
                state.aoi_desired_ground_items.insert(eid);
            }
        }

        // Newly visible actors & NPCs (collect only new arrivals into small scratch vecs)
        state.aoi_arrived_actors.clear();
        state.aoi_departed_actors.clear();
        state.aoi_arrived_npcs.clear();
        state.aoi_departed_npcs.clear();
        state.aoi_arrived_ground_items.clear();
        state.aoi_departed_ground_items.clear();
        if let Some(session) = state.sessions.get(&conn_id) {
            compute_aoi_bot_diff(&mut state.sim.living, &session.known_bots);
        }
        if let Some(session) = state.sessions.get(&conn_id) {
            for &other_id in &state.aoi_desired_actors {
                if !session.known_actors.contains(&other_id) {
                    state.aoi_arrived_actors.push(other_id);
                }
            }
            for &other_id in &session.known_actors {
                if !state.aoi_desired_actors.contains(&other_id) {
                    state.aoi_departed_actors.push(other_id);
                }
            }
            for &npc_id in &state.aoi_desired_npcs {
                if !session.known_npcs.contains(&npc_id) {
                    state.aoi_arrived_npcs.push(npc_id);
                }
            }
            for &npc_id in &session.known_npcs {
                if !state.aoi_desired_npcs.contains(&npc_id) {
                    state.aoi_departed_npcs.push(npc_id);
                }
            }
            for &ground_id in &state.aoi_desired_ground_items {
                if !session.known_ground_items.contains(&ground_id) {
                    state.aoi_arrived_ground_items.push(ground_id);
                }
            }
            for &ground_id in &session.known_ground_items {
                if !state.aoi_desired_ground_items.contains(&ground_id) {
                    state.aoi_departed_ground_items.push(ground_id);
                }
            }
        }

        for i in 0..state.aoi_arrived_actors.len() {
            let other_id = state.aoi_arrived_actors[i];
            let Some(&other_conn) = state.char_to_conn.get(&other_id) else {
                continue;
            };
            if let Some((_, other_ci)) = live_char_info_for_session(state, other_conn) {
                queue_send(&mut state.sessions, conn_id, &other_ci, outbound);
            }
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.known_actors.insert(other_id);
            }

            let other_needs_self = state
                .sessions
                .get(&other_conn)
                .is_some_and(|s| s.phase == ConnPhase::InWorld && !s.known_actors.contains(&char_id));
            if other_needs_self {
                if let Some((_, self_ci)) = live_char_info_for_session(state, conn_id) {
                    queue_send(&mut state.sessions, other_conn, &self_ci, outbound);
                }
                if let Some(other) = state.sessions.get_mut(&other_conn) {
                    other.known_actors.insert(char_id);
                }
            }
        }

        for i in 0..state.aoi_departed_actors.len() {
            let other_id = state.aoi_departed_actors[i];
            let del_other = encode_delete_ob(other_id as i32);
            queue_send(&mut state.sessions, conn_id, &del_other, outbound);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.known_actors.remove(&other_id);
            }

            if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                let other_had_self = state
                    .sessions
                    .get_mut(&other_conn)
                    .is_some_and(|s| s.known_actors.remove(&char_id));
                if other_had_self {
                    let del_self = encode_delete_ob(char_id as i32);
                    queue_send(&mut state.sessions, other_conn, &del_self, outbound);
                }
            }
        }

        // Bot arrivals: CharInfo + status + relation + store message + move.
        let arrived_bots_len = arrived_bots_len(&state.sim.living);
        for i in 0..arrived_bots_len {
            let bot_id = arrived_bot_at(&state.sim.living, i);
            let Some(entity) = u32::try_from(bot_id).ok() else {
                continue;
            };
            if state.hot_world.get_entity(entity).is_none() {
                continue;
            }
            queue_bot_arrival(state, conn_id, bot_id, outbound);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.known_bots.insert(bot_id);
            }
            #[cfg(feature = "bots")]
            super::bots::bot_visibility::threats::provocation::seen(state, bot_id, char_id);
        }
        // Bot departures: DeleteObject and clear any target/approach reference.
        let departed_bots_len = departed_bots_len(&state.sim.living);
        for i in 0..departed_bots_len {
            let bot_id = departed_bot_at(&state.sim.living, i);
            // The bot character became a live player: keep the actor entity and
            // target intact, only drop the stale bot bookkeeping/DeleteOb.
            if state.char_to_conn.contains_key(&bot_id) {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.known_bots.remove(&bot_id);
                }
                continue;
            }
            let del_bot = encode_delete_ob(bot_id as i32);
            queue_send(&mut state.sessions, conn_id, &del_bot, outbound);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.known_bots.remove(&bot_id);
                clear_bot_target_refs(session, bot_id);
            }
        }

        let now_ms = state.wall_clock.now_ms();
        let viewer_clan_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map_or(0, |a| a.clan_id);
        for i in 0..state.aoi_arrived_npcs.len() {
            let npc_id = state.aoi_arrived_npcs[i];
            let pkt = super::siege::build_siege_npc_info_packet(
                state,
                npc_id,
                viewer_clan_id,
                (x, y, z),
            )
            .or_else(|| {
                state.npc_world.npcs.get(&npc_id).and_then(|npc| {
                    let snap = state.hot_world.get_entity(npc_id)?;
                    let effs = state
                        .npc_world
                        .npc_effects
                        .get(&npc_id)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    Some(build_npc_info_packet_with_effects(
                        npc,
                        &snap,
                        show_monster_level,
                        effs,
                        now_ms,
                    ))
                })
            });
            if let Some(npc_pkt) = pkt {
                queue_send(&mut state.sessions, conn_id, &npc_pkt, outbound);
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.known_npcs.insert(npc_id);
                }
            }
        }

        for i in 0..state.aoi_departed_npcs.len() {
            let npc_id = state.aoi_departed_npcs[i];
            let del_npc = encode_delete_ob(npc_id as i32);
            queue_send(&mut state.sessions, conn_id, &del_npc, outbound);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.known_npcs.remove(&npc_id);
                if session.target_id == Some(npc_id as i32) {
                    session.target_id = None;
                }
            }
        }

        for i in 0..state.aoi_arrived_ground_items.len() {
            let ground_id = state.aoi_arrived_ground_items[i];
            if let Some(spawn_pkt) = state
                .ground_items
                .get(ground_id)
                .map(|g| g.spawn_packet())
            {
                queue_send(&mut state.sessions, conn_id, &spawn_pkt, outbound);
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.known_ground_items.insert(ground_id);
                }
            }
        }

        for i in 0..state.aoi_departed_ground_items.len() {
            let ground_id = state.aoi_departed_ground_items[i];
            let del_item = encode_delete_ob(ground_id as i32);
            queue_send(&mut state.sessions, conn_id, &del_item, outbound);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.known_ground_items.remove(&ground_id);
            }
        }

        super::siege::sync_door_aoi(state, conn_id, x, y, z, aoi_radius, outbound);
        super::clan_hall::sync_clan_hall_door_aoi(state, conn_id, x, y, z, aoi_radius, outbound);
        super::geodata::sync_garden_of_eva_door_aoi(state, conn_id, x, y, z, aoi_radius, outbound);
    }
}

/// Sends `NpcInfo` to every online player within `aoi_radius` when an NPC (re)spawns.
pub(super) fn notify_npc_spawned_to_nearby(
    state: &mut WorldState,
    npc_id: u32,
    npc_x: f64,
    npc_y: f64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if super::siege::is_passive_siege_structure(state, npc_id) {
        super::siege::notify_siege_structure_spawned_to_nearby(
            state, npc_id, npc_x, npc_y, aoi_radius, outbound,
        );
        return;
    }
    let now_ms = state.wall_clock.now_ms();
    let Some((pkt, npc_z)) = state.npc_world.npcs.get(&npc_id).and_then(|npc| {
        let snap = state.hot_world.get_entity(npc_id)?;
        let effs = state
            .npc_world
            .npc_effects
            .get(&npc_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        Some((
            build_npc_info_packet_with_effects(npc, &snap, show_monster_level, effs, now_ms),
            f64::from(snap.z),
        ))
    }) else {
        return;
    };

    let radius_sq = aoi_radius * aoi_radius;
    state.aoi_scratch_ids.clear();
    for (&char_id, _) in &state.char_to_conn {
        if let Some(psnap) = state.hot_world.get_entity(char_id as u32) {
            let dx = f64::from(psnap.x) - npc_x;
            let dy = f64::from(psnap.y) - npc_y;
            let dz = f64::from(psnap.z) - npc_z;
            if dx * dx + dy * dy <= radius_sq && dz.abs() <= NPC_VISIBILITY_MAX_Z_DELTA {
                state.aoi_scratch_ids.push(char_id as u32);
            }
        }
    }

    for i in 0..state.aoi_scratch_ids.len() {
        let cid = i64::from(state.aoi_scratch_ids[i]);
        if !state.npc_world.is_quest_spawn_visible_to(npc_id, cid, now_ms) {
            continue;
        }
        let Some(&conn_id) = state.char_to_conn.get(&cid) else {
            continue;
        };
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.pending_appear.is_some())
        {
            continue;
        }
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.known_npcs.insert(npc_id);
        }
    }
}

/// Broadcasts `payload` to every online player whose `known_npcs` includes `npc_id`
/// (plus `extra_player_id` if online and not yet in `known_npcs`).
pub(super) fn broadcast_to_npc_viewers(
    state: &mut WorldState,
    npc_id: u32,
    extra_player_id: Option<u32>,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    let extra_conn = extra_player_id.and_then(|pid| state.char_to_conn.get(&i64::from(pid)).copied());
    let mut sent_extra = false;
    for (&conn_id, session) in state.sessions.iter_mut() {
        if session.phase != ConnPhase::InWorld || session.pending_appear.is_some() {
            continue;
        }
        let is_extra = extra_conn == Some(conn_id);
        if session.known_npcs.contains(&npc_id) || is_extra {
            if is_extra {
                sent_extra = true;
            }
            if let Some(framed) = session.frame_outbound(payload) {
                outbound.push(OutboundCmd::Send(conn_id, framed));
            }
        }
    }
    let _ = sent_extra;
}

/// Broadcasts `payload` to all players in `known_actors` (excluding `conn_id` itself).
pub(super) fn broadcast_to_viewers(
    state: &mut WorldState,
    conn_id: u64,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    let neighbors_len = if let Some(s) = state.sessions.get(&conn_id) {
        state.aoi_arrived_actors.clear();
        state.aoi_arrived_actors.extend(s.known_actors.iter().copied());
        state.aoi_arrived_actors.len()
    } else {
        0
    };
    for i in 0..neighbors_len {
        let other_id = state.aoi_arrived_actors[i];
        if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
            if state
                .sessions
                .get(&other_conn)
                .is_some_and(|s| s.pending_appear.is_some())
            {
                continue;
            }
            queue_send(&mut state.sessions, other_conn, payload, outbound);
        }
    }
}

/// Broadcasts `payload` to the session at `conn_id` and all players in `known_actors`.
pub(super) fn broadcast_to_player_and_viewers(
    state: &mut WorldState,
    conn_id: u64,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    queue_send(&mut state.sessions, conn_id, payload, outbound);
    let neighbors_len = if let Some(s) = state.sessions.get(&conn_id) {
        state.aoi_arrived_actors.clear();
        state.aoi_arrived_actors.extend(s.known_actors.iter().copied());
        state.aoi_arrived_actors.len()
    } else {
        0
    };
    for i in 0..neighbors_len {
        let other_id = state.aoi_arrived_actors[i];
        if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
            if state
                .sessions
                .get(&other_conn)
                .is_some_and(|s| s.pending_appear.is_some())
            {
                continue;
            }
            queue_send(&mut state.sessions, other_conn, payload, outbound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_siege_core::catalog_data::GLUDIO_DEF;
    use l2_siege_core::rules::HEADQUARTERS;

    #[test]
    fn late_arriving_aoi_viewer_receives_0x8c_for_siege_structures_and_0x16_for_guards() {
        let (_tmp, runtime) = super::super::clan::tests::setup_clan_runtime("aoi_siege_0x8c");
        let mut state = runtime.state.lock().unwrap();
        let def_id =
            super::super::clan::tests::spawn_clan_player(&runtime, &mut state, 1, "aoi-def", "AoiDef", 60);
        let atk_id =
            super::super::clan::tests::spawn_clan_player(&runtime, &mut state, 2, "aoi-atk", "AoiAtk", 60);
        let (def_clan, atk_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("Defenders", def_id).unwrap();
            let c2 = st.create_clan("Attackers", atk_id).unwrap();
            st.set_clan_level(c2.id, 4).unwrap();
            (c1.id, c2.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = def_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        state.sim.sieges.push(super::super::siege::CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(def_clan),
            attacker_clan_id: Some(atk_clan),
            registrations: vec![(atk_clan, "attacker".to_string())],
            active: true,
            starts_at: 0,
            ends_at: 7_200_000,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });

        // Start players far away so structures spawn with zero initial viewers.
        let _ = state.hot_world.set_position(def_id as u32, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(atk_id as u32, -21_500.0, 115_500.0, -2_800.0);
        super::super::siege::ensure_castle_structures(&runtime.world_data, &mut state, 1);
        super::super::siege::spawn_castle_guards(&runtime.world_data, &mut state, 1, Some(10));

        let mut out = Vec::new();
        let hq_oid = super::super::siege::place_siege_hq(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            2,
            1,
            HEADQUARTERS as u32,
            true,
            &mut out,
        )
        .expect("leader places HQ");
        // Move attacker out of AoI and clear known_npcs so both players arrive late.
        state.sessions.get_mut(&1).unwrap().known_npcs.clear();
        state.sessions.get_mut(&2).unwrap().known_npcs.clear();
        out.clear();

        let artifact_oid = state.npc_world.siege_runtime.artifacts[&1][0].object_id;
        let life_tower_oid = state
            .npc_world
            .siege_runtime
            .towers
            .values()
            .find(|t| t.castle_id == 1 && t.is_life_tower)
            .expect("life tower")
            .object_id;
        let flame_tower_oid = state
            .npc_world
            .siege_runtime
            .towers
            .values()
            .find(|t| t.castle_id == 1 && !t.is_life_tower)
            .expect("flame tower")
            .object_id;
        let guard_oid = state
            .npc_world
            .siege_runtime
            .guards
            .iter()
            .filter_map(|g| g.object_id)
            .next()
            .expect("guard");

        // Mark the flame tower dead before the late viewer arrives to verify dead 0x8c on AoI entry.
        super::super::siege::on_siege_npc_killed(&mut state, flame_tower_oid, 1_000);

        // Move defender into Gludio castle keep/gate AoI (covers artifact, towers, and guards).
        let pos = GLUDIO_DEF.defender_restart;
        let _ = state.hot_world.set_position(
            def_id as u32,
            pos.loc_x as f32,
            pos.loc_y as f32,
            pos.loc_z as f32,
        );
        // Use a large AoI radius for this test so every Gludio structure & guard arrives in one refresh.
        refresh_all_aoi(&mut state, 12_000.0, false, &mut out);

        let packets_by_oid =
            |cmds: &[OutboundCmd], target_conn: u64| -> std::collections::HashMap<u32, Vec<(u8, Vec<u8>)>> {
                let mut map: std::collections::HashMap<u32, Vec<(u8, Vec<u8>)>> =
                    std::collections::HashMap::new();
                for cmd in cmds {
                if let OutboundCmd::Send(c, frame) = cmd {
                    if *c != target_conn {
                        continue;
                    }
                    let body = l2_c4_protocol::unframe_body(frame).unwrap();
                    if body.len() >= 5 && (body[0] == 0x8c || body[0] == 0x16) {
                        let oid = u32::from_le_bytes([body[1], body[2], body[3], body[4]]);
                        map.entry(oid).or_default().push((body[0], body.to_vec()));
                    }
                }
            }
            map
        };
        let def_pkts = packets_by_oid(&out, 1);

        // Holy Artifact -> 0x8c only
        let art_entries = def_pkts.get(&artifact_oid).expect("artifact arrived");
        assert_eq!(art_entries.len(), 1);
        assert_eq!(art_entries[0].0, 0x8c);
        let mut r = l2_c4_protocol::PacketReader::new(&art_entries[0].1);
        assert_eq!(r.read_d().unwrap() as u32, artifact_oid);
        assert_eq!(r.read_d().unwrap(), 1_007_250);
        assert_eq!(r.read_s().unwrap(), "");
        assert_eq!(r.read_d().unwrap(), 0); // is_attackable

        // Live Life Control Tower -> 0x8c only (defender sees is_attackable = 0)
        let life_entries = def_pkts.get(&life_tower_oid).expect("life tower arrived");
        assert_eq!(life_entries.len(), 1);
        assert_eq!(life_entries[0].0, 0x8c);
        let mut r = l2_c4_protocol::PacketReader::new(&life_entries[0].1);
        assert_eq!(r.read_d().unwrap() as u32, life_tower_oid);
        assert_eq!(r.read_d().unwrap(), 1_012_314);
        assert_eq!(r.read_s().unwrap(), "");
        assert_eq!(r.read_d().unwrap(), 0); // defender cannot attack own tower

        // Dead Flame Control Tower -> 0x8c only with dead ID 1012343, cur_hp = 0, is_attackable = 0
        let flame_entries = def_pkts.get(&flame_tower_oid).expect("flame tower arrived");
        assert_eq!(flame_entries.len(), 1);
        assert_eq!(flame_entries[0].0, 0x8c);
        let mut r = l2_c4_protocol::PacketReader::new(&flame_entries[0].1);
        assert_eq!(r.read_d().unwrap() as u32, flame_tower_oid);
        assert_eq!(r.read_d().unwrap(), 1_012_343);
        assert_eq!(r.read_s().unwrap(), "");
        assert_eq!(r.read_d().unwrap(), 0); // is_attackable
        for _ in 0..4 {
            let _ = r.read_d().unwrap();
        }
        for _ in 0..4 {
            let _ = r.read_f().unwrap();
        }
        let _max_hp = r.read_d().unwrap();
        assert_eq!(r.read_d().unwrap(), 0); // cur_hp
        assert_eq!(r.read_d().unwrap(), 2); // unit_kind

        // Siege HQ -> 0x8c only with cached clan name "Attackers" and is_attackable = 1 for defender
        let hq_entries = def_pkts.get(&hq_oid).expect("HQ arrived");
        assert_eq!(hq_entries.len(), 1);
        assert_eq!(hq_entries[0].0, 0x8c);
        let mut r = l2_c4_protocol::PacketReader::new(&hq_entries[0].1);
        assert_eq!(r.read_d().unwrap() as u32, hq_oid);
        assert_eq!(r.read_d().unwrap(), 1_012_024);
        assert_eq!(r.read_s().unwrap(), "Attackers");
        assert_eq!(r.read_d().unwrap(), 1);

        // Regular Siege Guard -> 0x16 only (negative control)
        let guard_entries = def_pkts.get(&guard_oid).expect("guard arrived");
        assert_eq!(guard_entries.len(), 1);
        assert_eq!(guard_entries[0].0, 0x16);

        // Calling notify_npc_spawned_to_nearby on a Holy Artifact also routes to 0x8c (never 0x16).
        out.clear();
        let art_snap = state.hot_world.get_entity(artifact_oid).unwrap();
        notify_npc_spawned_to_nearby(
            &mut state,
            artifact_oid,
            f64::from(art_snap.x),
            f64::from(art_snap.y),
            12_000.0,
            false,
            &mut out,
        );
        let direct_art = packets_by_oid(&out, 1);
        let entries = direct_art.get(&artifact_oid).expect("direct artifact notify");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, 0x8c);
    }
}
