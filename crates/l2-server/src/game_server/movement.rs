//! Movement handlers (move, stop, validate position).

use super::*;

pub(super) fn start_player_move_to(
    state: &mut WorldState,
    conn_id: u64,
    dst_x: i32,
    dst_y: i32,
    dst_z: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, run_speed, walk_speed, walking, prev_head, neighbors)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            s.actor.as_ref().map(|a| {
                (
                    a.char_id,
                    a.run_speed,
                    a.walk_speed,
                    s.walking,
                    a.head,
                    s.known_actors.iter().copied().collect::<Vec<_>>(),
                )
            })
        })
    else {
        return;
    };

    let entity_id = char_id as u32;
    let Some(snap) = state.hot_world.get_entity(entity_id) else {
        return;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        return;
    }
    let cur_x = f64_to_i32(f64::from(snap.x));
    let cur_y = f64_to_i32(f64::from(snap.y));
    let cur_z = f64_to_i32(f64::from(snap.z));
    // Native hot path has no geodata/water loader yet; delegate through the
    // single pure helper so the contract stays unified once loaded.
    let (dst_x, dst_y, dst_z) = l2_world_data::movement::resolve_player_move_destination(
        &l2_world_data::movement::PlayerMoveDestInput {
            from_x: cur_x,
            from_y: cur_y,
            from_z: cur_z,
            to_x: dst_x,
            to_y: dst_y,
            dst_z: f64::from(dst_z),
            size: 0.0,
            has_geo_from: false,
            has_geo_to: false,
            start_cell_z: cur_z,
            end_cell_z: dst_z,
            can_walk_straight: true,
            flying: false,
            state_water: false,
            in_water: false,
            boat: false,
            boat_id: 0,
        },
    );

    let new_head = compute_l2_heading(
        f64::from(dst_x) - f64::from(cur_x),
        f64::from(dst_y) - f64::from(cur_y),
        prev_head,
    );
    if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
        actor.head = new_head;
    }
    cancel_player_attack_and_approach(state, conn_id);

    let _ = state.hot_world.set_destination(
        entity_id,
        dst_x as f32,
        dst_y as f32,
        dst_z as f32,
        if walking { walk_speed } else { run_speed } as f32,
    );

    let move_pkt = encode_move_to_location(
        char_id as i32,
        dst_x,
        dst_y,
        dst_z,
        cur_x,
        cur_y,
        cur_z,
    );
    queue_send(&mut state.sessions, conn_id, &move_pkt, outbound);
    for other_id in neighbors {
        if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
            queue_send(&mut state.sessions, other_conn, &move_pkt, outbound);
        }
    }
}

impl GameRuntime {
    pub(super) fn on_move_to_location(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        // Fake Death blocks movement (EffectRestrictions.canMove).
        if super::toggle_skills::reject_fake_dead_action(state, conn_id, outbound) {
            return;
        }
        let now_ms = state.wall_clock.now_ms();
        let Some((char_id, is_blocked)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let a = s.actor.as_ref()?;
                let blocked = s.combat.active_cast.is_some()
                    || s.combat.swing_end_ms > now_ms
                    || a.seated
                    || a.private_store_type != 0;
                Some((a.char_id, blocked))
            })
        else {
            return;
        };

        // C4 Weight Penalty Lv4 (skill 4270 immobile): movement is rejected
        // with ActionFailed, matching EffectRestrictions.canMove.
        if super::stat_sources::weight_penalty_blocks_move_for(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if !coords_within_world_bounds(dst_x, dst_y, dst_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // C4 control/root/immobile disables locomotion; a rooted character is
        // refused a move request instead of walking out of the root.
        let impairments = state
            .sessions
            .get(&conn_id)
            .map(|s| super::effects::player_impairments(s, now_ms))
            .unwrap_or_default();
        if !l2_hot_combat_core::can_move(&impairments) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if is_blocked {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.combat.repeat_target_id = None;
                session.combat.queued_skill = None;
                session.combat.queued_move = Some((dst_x, dst_y, dst_z));
            }
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        start_player_move_to(state, conn_id, dst_x, dst_y, dst_z, outbound);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_stop_move(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, neighbors)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor
                    .as_ref()
                    .map(|a| (a.char_id, s.known_actors.iter().copied().collect::<Vec<_>>()))
            })
        else {
            return;
        };

        if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));

        let _ = state.hot_world.stop_movement(entity_id);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.pickup_approach = None;
        }

        let (within_tol, _) = l2_world_data::movement::stop_move_tolerance_check(
            (cur_x, cur_y, cur_z),
            (loc_x, loc_y, loc_z),
        );

        let (stop_x, stop_y, stop_z, stop_head) = if within_tol {
            let _ = state
                .hot_world
                .set_position(entity_id, loc_x as f32, loc_y as f32, loc_z as f32);
            state
                .aoi_grid
                .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));
            if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
                actor.head = head;
            }
            (loc_x, loc_y, loc_z, head)
        } else {
            let cur_head = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.head))
                .unwrap_or(head);
            (cur_x, cur_y, cur_z, cur_head)
        };

        if state.last_committed_pos.get(&char_id).copied() != Some((stop_x, stop_y, stop_z)) {
            if let Ok(mut st) = self.store.lock() {
                let _ = st.record_location(char_id, stop_x, stop_y, stop_z, stop_head, true);
            }
            state
                .last_committed_pos
                .insert(char_id, (stop_x, stop_y, stop_z));
        }

        let stop_pkt = encode_stop_move(char_id as i32, stop_x, stop_y, stop_z, stop_head);
        queue_send(&mut state.sessions, conn_id, &stop_pkt, outbound);
        for other_id in neighbors {
            if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                queue_send(&mut state.sessions, other_conn, &stop_pkt, outbound);
            }
        }
        refresh_all_aoi(
            state,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            outbound,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_validate_position(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, current_head)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.head)))
        else {
            return;
        };

        if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));
        let now_ms = state.wall_clock.now_ms();

        // C4 `ValidatePosition.consume` pre-checks: teleport pending, immobile
        // (dead/seated/private store/Fake Death/root/disable/immobile effect and
        // the player Weight Penalty Lv4 `immobile` effect) and the fall cooldown.
        // Native teleports are synchronous and the hot server has no flying
        // state, so those two inputs are always false here.
        let (dead, fake_dead, effects_can_move, seated, private_store, falling_until_ms) =
            match state.sessions.get(&conn_id) {
                Some(session) => {
                    let actor = session.actor.as_ref();
                    (
                        (snap.flags & FLAG_ALIVE) == 0,
                        super::toggle_skills::is_fake_dead(session),
                        l2_hot_combat_core::can_move(&super::effects::player_impairments(
                            session, now_ms,
                        )),
                        actor.is_some_and(|a| a.seated),
                        actor.is_some_and(|a| a.private_store_type != 0),
                        session.falling_until_ms,
                    )
                }
                None => return,
            };
        let gates = l2_world_data::movement::ValidatePositionGates {
            teleport_pending: false,
            dead,
            fake_dead,
            effects_can_move,
            seated,
            private_store,
            weight_penalty_immobile:
                super::stat_sources::weight_penalty_blocks_move_for(state, conn_id),
            falling_until_ms,
            flying: false,
        };
        match l2_world_data::movement::validate_position_decision(
            &gates,
            (cur_x, cur_y, cur_z),
            (loc_x, loc_y, loc_z),
            now_ms,
        ) {
            l2_world_data::movement::ValidatePositionDecision::Accept => {}
            l2_world_data::movement::ValidatePositionDecision::IgnoreTeleportPending
            | l2_world_data::movement::ValidatePositionDecision::FallingCooldown => return,
            l2_world_data::movement::ValidatePositionDecision::Immobile { send_stop } => {
                if !send_stop {
                    // Within 16 XY / 64 Z: a passive acknowledgement, not a new
                    // action; JS sends nothing (no ActionFailed).
                    return;
                }
                // `EffectRestrictions.stopMovement`: stop server movement and
                // broadcast StopMove at the authoritative position. An immobile
                // report never updates the position.
                let _ = state.hot_world.stop_movement(entity_id);
                let stop_pkt =
                    encode_stop_move(char_id as i32, cur_x, cur_y, cur_z, current_head);
                broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
                return;
            }
        }

        let (within_tol, _) = l2_world_data::movement::stop_move_tolerance_check(
            (cur_x, cur_y, cur_z),
            (loc_x, loc_y, loc_z),
        );

        let (reply_x, reply_y, reply_z) = if within_tol {
            let _ = state
                .hot_world
                .set_position(entity_id, loc_x as f32, loc_y as f32, loc_z as f32);
            state
                .aoi_grid
                .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));
            if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
                actor.head = head;
            }
            let moved_far = match state.last_committed_pos.get(&char_id).copied() {
                Some((px, py, pz)) => {
                    l2_world_data::movement::dist_sq_3d((px, py, pz), (loc_x, loc_y, loc_z))
                        >= DURABLE_MOVE_STEP_SQ
                }
                None => true,
            };
            if moved_far {
                if let Ok(mut st) = self.store.lock() {
                    let _ = st.record_location(char_id, loc_x, loc_y, loc_z, head, false);
                }
            }
            (loc_x, loc_y, loc_z)
        } else {
            (cur_x, cur_y, cur_z)
        };

        let pkt = encode_validate_location(char_id as i32, reply_x, reply_y, reply_z, head);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}
