//! Area-of-interest refresh helpers.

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
    Some((
        actor.char_id,
        build_char_info_packet(actor, x, y, z, is_dead),
    ))
}

pub(super) fn refresh_all_aoi(
    state: &mut WorldState,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let online: Vec<(u64, i64, f64, f64)> = state
        .char_to_conn
        .iter()
        .filter_map(|(&char_id, &conn_id)| {
            let snap = state.hot_world.get_entity(char_id as u32)?;
            Some((conn_id, char_id, f64::from(snap.x), f64::from(snap.y)))
        })
        .collect();

    let mut scratch = Vec::new();
    for (conn_id, char_id, x, y) in online {
        state.aoi_grid.query_radius_into(x, y, aoi_radius, &mut scratch);
        let mut desired: HashSet<i64> = HashSet::with_capacity(scratch.len());
        for &eid in &scratch {
            let other_id = i64::from(eid);
            if other_id != char_id && state.char_to_conn.contains_key(&other_id) {
                desired.insert(other_id);
            }
        }

        let prev: HashSet<i64> = state
            .sessions
            .get(&conn_id)
            .map(|s| s.known_actors.clone())
            .unwrap_or_default();

        // Newly visible neighbors
        for &other_id in &desired {
            if prev.contains(&other_id) {
                continue;
            }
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

        // Departed neighbors
        for &other_id in &prev {
            if desired.contains(&other_id) {
                continue;
            }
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
    }
}
