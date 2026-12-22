//! Movement handlers (move, stop, validate position).

use super::*;
use l2_c4_protocol::game_responses::{
    encode_console_text, encode_skill_duration_bar, ConsoleParam,
};

const CONSOLE_FALL_DAMAGE: i32 = 296;
const CONSOLE_DROWN_DAMAGE: i32 = 297;
const BREATH_GAUGE_COLOR: i32 = 2;

/// Synchronizes a player's C4 water-zone submersion state and `SetupGauge`
/// breath bar (`0x6d`, color `2`). Entering water computes breath duration once
/// from `compute_drowning_params(max_hp, breath_mul, breath_add)`; leaving or
/// dying clears the timers and sends gauge `0`.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_water_state(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    x: i32,
    y: i32,
    z: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, was_in_water, breath_mul, breath_add)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            Some((
                actor.char_id,
                s.in_water,
                actor.combat.breath_mul,
                actor.combat.breath_add,
            ))
        })
    else {
        return;
    };
    let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
        return;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        if was_in_water {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_water = false;
                session.drown_at_ms = None;
                session.next_drown_tick_ms = None;
            }
            let pkt = encode_skill_duration_bar(0, BREATH_GAUGE_COLOR, 0);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        return;
    }

    let submerged = l2_world_data::zones::point_in_water_zones(&world_data.water_zones, x, y, z);
    if submerged && !was_in_water {
        let params = l2_world_data::zones::compute_drowning_params(
            f64::from(snap.max_hp),
            breath_mul,
            breath_add,
        );
        let duration_u64 = params.duration_ms.max(0) as u64;
        let duration_i32 = duration_u64.min(i32::MAX as u64) as i32;
        let deadline = now_ms.saturating_add(duration_u64);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.in_water = true;
            session.drown_at_ms = Some(deadline);
            session.next_drown_tick_ms = Some(deadline);
        }
        let pkt = encode_skill_duration_bar(duration_i32, BREATH_GAUGE_COLOR, duration_i32);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    } else if !submerged && was_in_water {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.in_water = false;
            session.drown_at_ms = None;
            session.next_drown_tick_ms = None;
        }
        let pkt = encode_skill_duration_bar(0, BREATH_GAUGE_COLOR, 0);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

/// Applies due 1 Hz drowning damage ticks to submerged `InWorld` players whose
/// breath gauge has expired. Drowning bypasses CP, emits `StatusUpdate` and
/// `ConsoleText` 297, and triggers player death if HP reaches 0.
pub(super) fn tick_drowning(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let due: Vec<(u64, i64, f64, f64)> = state
        .sessions
        .iter()
        .filter_map(|(&conn_id, s)| {
            if s.phase != ConnPhase::InWorld || !s.in_water {
                return None;
            }
            if !s.next_drown_tick_ms.is_some_and(|t| t <= now_ms) {
                return None;
            }
            let actor = s.actor.as_ref()?;
            Some((
                conn_id,
                actor.char_id,
                actor.combat.breath_mul,
                actor.combat.breath_add,
            ))
        })
        .collect();

    for (conn_id, char_id, breath_mul, breath_add) in due {
        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_water = false;
                session.drown_at_ms = None;
                session.next_drown_tick_ms = None;
            }
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_water = false;
                session.drown_at_ms = None;
                session.next_drown_tick_ms = None;
            }
            let pkt = encode_skill_duration_bar(0, BREATH_GAUGE_COLOR, 0);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            continue;
        }

        let params = l2_world_data::zones::compute_drowning_params(
            f64::from(snap.max_hp),
            breath_mul,
            breath_add,
        );
        let new_hp = (f64::from(snap.hp) - params.tick_damage_raw).max(0.0) as f32;
        let _ = state.hot_world.set_vitals(
            entity_id,
            new_hp,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        let status_pkt = build_vitals_status_update(
            char_id as i32,
            f64::from(new_hp),
            f64::from(snap.max_hp),
            f64::from(snap.mp),
            f64::from(snap.max_mp),
            f64::from(snap.cp),
            f64::from(snap.max_cp),
        );
        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);

        let console_dmg = params.console_damage.clamp(1, i64::from(i32::MAX)) as i32;
        let msg_pkt = encode_console_text(
            CONSOLE_DROWN_DAMAGE,
            &[ConsoleParam::Int {
                kind: 1,
                value: console_dmg,
            }],
        );
        queue_send(&mut state.sessions, conn_id, &msg_pkt, outbound);

        if new_hp <= 0.0 {
            let _ = state
                .hot_world
                .set_flags(entity_id, snap.flags & !(FLAG_ALIVE | FLAG_COMBAT));
            let _ = state.hot_world.stop_movement(entity_id);
            let _ = super::death::on_player_died(
                world_data, store, state, conn_id, entity_id, entity_id, now_ms, outbound,
            );
            let mut had_effects = false;
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_water = false;
                session.drown_at_ms = None;
                session.next_drown_tick_ms = None;
                session.player_approach = None;
                session.combat.reset();
                if !session.effects.is_empty() {
                    session.effects.clear();
                    session.next_effect_expiry_ms = None;
                    session.pending_death_effect_recompute = true;
                    had_effects = true;
                }
            }
            let gauge_pkt = encode_skill_duration_bar(0, BREATH_GAUGE_COLOR, 0);
            queue_send(&mut state.sessions, conn_id, &gauge_pkt, outbound);
            if had_effects {
                let empty_abn = super::effects::build_abnormal_status_update_packet(&[], now_ms);
                let empty_sb = super::effects::build_short_buff_status_update_packet(&[], now_ms);
                queue_send(&mut state.sessions, conn_id, &empty_abn, outbound);
                queue_send(&mut state.sessions, conn_id, &empty_sb, outbound);
            }
            super::skill_requirements::clear_charges(state, conn_id, outbound);
            let die_pkt = encode_die(entity_id as i32, false, false, false, false);
            broadcast_to_player_and_viewers(state, conn_id, &die_pkt, outbound);
            super::summon::unsummon_for_owner_with_store(state, char_id, Some(store), outbound);
        } else {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.next_drown_tick_ms = Some(now_ms.saturating_add(params.tick_ms.max(1) as u64));
            }
            if (snap.hp - new_hp).abs() > f32::EPSILON {
                super::items::refresh_player_conditional_stats_after_hp_change(
                    world_data,
                    store,
                    state,
                    conn_id,
                    super::items::HpRefreshChange {
                        old_hp: f64::from(snap.hp),
                        new_hp: f64::from(new_hp),
                        send_status_update: false,
                    },
                    outbound,
                );
            }
        }
    }
}

pub(super) fn start_player_move_to(
    state: &mut WorldState,
    conn_id: u64,
    dst_x: i32,
    dst_y: i32,
    dst_z: i32,
    water_zones: &[l2_world_data::zones::WaterZone],
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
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
        return false;
    };

    let entity_id = char_id as u32;
    let Some(snap) = state.hot_world.get_entity(entity_id) else {
        return false;
    };
    if (snap.flags & FLAG_ALIVE) == 0
        || super::olympiad::is_in_olympiad_prep(state, char_id)
    {
        return false;
    }
    let cur_x = f64_to_i32(f64::from(snap.x));
    let cur_y = f64_to_i32(f64::from(snap.y));
    let cur_z = f64_to_i32(f64::from(snap.z));
    let actor_size = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.size)
        .unwrap_or(0.0);
    // Skip synchronous `.l2j` region loads when distance exceeds the geodata
    // destination-check cap (`resolve_player_move_destination` ignores geo there).
    let move_dist = (f64::from(dst_x) - f64::from(cur_x)).hypot(f64::from(dst_y) - f64::from(cur_y));
    let within_geo_cap =
        move_dist.is_finite() && move_dist <= l2_world_data::movement::PLAYER_MOVE_GEO_MAX_DISTANCE;
    let has_geo_from = within_geo_cap && state.geodata.has_region_for(cur_x, cur_y);
    let has_geo_to = within_geo_cap && state.geodata.has_region_for(dst_x, dst_y);
    let start_cell_z = if has_geo_from {
        state.geodata.floor_z(cur_x, cur_y, cur_z).unwrap_or(cur_z)
    } else {
        cur_z
    };
    let end_cell_z = if has_geo_to {
        state.geodata.floor_z(dst_x, dst_y, dst_z).unwrap_or(dst_z)
    } else {
        dst_z
    };
    // Reject moves whose destination lies inside an in-memory virtual obstacle
    // (zero disk I/O, even for long moves or water) or, on land within the
    // geodata cap, on a closed cell (nswe == 0) or cliff-mismatched Z layer.
    // Water-zone destinations bypass only the 128-unit floor Z-delta check
    // (C4 water volumes routinely exceed 128 units depth) while still
    // rejecting closed wall cells (`nswe == 0`) and virtual obstacles; dry-land
    // destinations always enforce the 128-unit Z-delta even if `session.in_water`.
    let in_water_zone =
        l2_world_data::zones::point_in_water_zones(water_zones, dst_x, dst_y, dst_z);
    let max_z_diff = if in_water_zone { u32::MAX } else { 128 };
    if state.geodata.is_in_virtual_obstacle(dst_x, dst_y)
        || (within_geo_cap
            && !state
                .geodata
                .is_walkable_stand_point_with_z_diff(dst_x, dst_y, dst_z, max_z_diff))
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }
    let can_walk_straight = if has_geo_from && has_geo_to {
        state
            .geodata
            .can_walk_straight((cur_x, cur_y, start_cell_z), (dst_x, dst_y, end_cell_z))
    } else {
        true
    };
    let (dst_x, dst_y, dst_z) = l2_world_data::movement::resolve_player_move_destination(
        &l2_world_data::movement::PlayerMoveDestInput {
            from_x: cur_x,
            from_y: cur_y,
            from_z: cur_z,
            to_x: dst_x,
            to_y: dst_y,
            dst_z: f64::from(dst_z),
            // Only apply collision-height offset when geodata is loaded to snap back to floor_z;
            // without `.l2j` regions, adding `actor.size` unconditionally floats characters upward.
            size: if has_geo_from && has_geo_to { actor_size } else { 0.0 },
            has_geo_from,
            has_geo_to,
            start_cell_z,
            end_cell_z,
            can_walk_straight,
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
    true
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

        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));
        if start_player_move_to(
            state,
            conn_id,
            dst_x,
            dst_y,
            dst_z,
            &self.world_data.water_zones,
            outbound,
        ) {
            super::fishing::cancel_fishing(
                state,
                conn_id,
                "Fishing cancelled because you moved.",
                outbound,
            );
        }
        sync_water_state(
            &self.world_data,
            state,
            conn_id,
            cur_x,
            cur_y,
            cur_z,
            now_ms,
            outbound,
        );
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
        let now_ms = state.wall_clock.now_ms();
        sync_water_state(
            &self.world_data,
            state,
            conn_id,
            stop_x,
            stop_y,
            stop_z,
            now_ms,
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
        vehicle_id: i32,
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

        let (has_geodata, target_z) = if within_tol {
            let has_geodata = state.geodata.has_region_for(loc_x, loc_y);
            let in_water_zone = l2_world_data::zones::point_in_water_zones(
                &self.world_data.water_zones,
                loc_x,
                loc_y,
                loc_z,
            );
            let state_water = state.sessions.get(&conn_id).is_some_and(|s| s.in_water);
            let can_check = l2_world_data::movement::can_check_underground(
                false,
                state_water,
                false,
                vehicle_id,
                has_geodata,
                in_water_zone,
            );
            let snapped_z = if can_check {
                if let Some(floor_z) = state.geodata.floor_z(loc_x, loc_y, loc_z) {
                    match l2_world_data::movement::underground_snap(
                        true,
                        cur_z,
                        loc_z,
                        floor_z,
                        effects_can_move,
                    ) {
                        l2_world_data::movement::UndergroundSnapOutcome::Blocked { .. } => {
                            let _ = state.hot_world.stop_movement(entity_id);
                            let stop_pkt = encode_stop_move(
                                char_id as i32,
                                cur_x,
                                cur_y,
                                cur_z,
                                current_head,
                            );
                            broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
                            return;
                        }
                        l2_world_data::movement::UndergroundSnapOutcome::Snapped {
                            corrected_z,
                        } => corrected_z,
                        l2_world_data::movement::UndergroundSnapOutcome::NotApplicable
                        | l2_world_data::movement::UndergroundSnapOutcome::NoSnap => loc_z,
                    }
                } else {
                    loc_z
                }
            } else {
                loc_z
            };
            (has_geodata, snapped_z)
        } else {
            (false, loc_z)
        };

        let (reply_x, reply_y, reply_z) = if within_tol {
            let _ = state
                .hot_world
                .set_position(entity_id, loc_x as f32, loc_y as f32, target_z as f32);
            state
                .aoi_grid
                .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));
            if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
                actor.head = head;
            }
            let moved_far = match state.last_committed_pos.get(&char_id).copied() {
                Some((px, py, pz)) => {
                    l2_world_data::movement::dist_sq_3d((px, py, pz), (loc_x, loc_y, target_z))
                        >= DURABLE_MOVE_STEP_SQ
                }
                None => true,
            };
            if moved_far {
                if let Ok(mut st) = self.store.lock() {
                    let _ = st.record_location(char_id, loc_x, loc_y, target_z, head, false);
                }
            }
            (loc_x, loc_y, target_z)
        } else {
            (cur_x, cur_y, cur_z)
        };

        if within_tol {
            let fall_params = state.sessions.get(&conn_id).and_then(|s| {
                let a = s.actor.as_ref()?;
                Some((a.combat.fall_add, a.combat.fall_mul, s.falling_until_ms))
            });
            if let (Some((fall_add, fall_mul, falling_until_ms)), Some(cur_snap)) =
                (fall_params, state.hot_world.get_entity(entity_id))
            {
                match l2_world_data::movement::evaluate_fall(
                    &l2_world_data::movement::FallInput {
                        previous_z: cur_z,
                        next_z: reply_z,
                        max_hp: f64::from(cur_snap.max_hp),
                        current_hp: f64::from(cur_snap.hp),
                        fall_add,
                        fall_mul,
                        has_geodata,
                        dead: (cur_snap.flags & FLAG_ALIVE) == 0,
                        flying: false,
                        falling_until_ms,
                        now_ms,
                    },
                ) {
                    l2_world_data::movement::FallOutcome::Fall {
                        damage,
                        hp_after,
                        system_message_296,
                        cooldown_until_ms,
                    } => {
                        if let Some(session) = state.sessions.get_mut(&conn_id) {
                            session.falling_until_ms = cooldown_until_ms;
                        }
                        let new_hp = hp_after.max(0.0) as f32;
                        if (new_hp - cur_snap.hp).abs() > f32::EPSILON {
                            let _ = state.hot_world.set_vitals(
                                entity_id,
                                new_hp,
                                cur_snap.max_hp,
                                cur_snap.mp,
                                cur_snap.max_mp,
                                cur_snap.cp,
                                cur_snap.max_cp,
                            );
                            let status_pkt = build_vitals_status_update(
                                char_id as i32,
                                f64::from(new_hp),
                                f64::from(cur_snap.max_hp),
                                f64::from(cur_snap.mp),
                                f64::from(cur_snap.max_mp),
                                f64::from(cur_snap.cp),
                                f64::from(cur_snap.max_cp),
                            );
                            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
                            super::items::refresh_player_conditional_stats_after_hp_change(
                                &self.world_data,
                                &self.store,
                                state,
                                conn_id,
                                super::items::HpRefreshChange {
                                    old_hp: f64::from(cur_snap.hp),
                                    new_hp: f64::from(new_hp),
                                    send_status_update: false,
                                },
                                outbound,
                            );
                        }
                        if system_message_296 {
                            let msg_pkt = encode_console_text(
                                CONSOLE_FALL_DAMAGE,
                                &[ConsoleParam::Int {
                                    kind: 1,
                                    value: damage.clamp(0, i64::from(i32::MAX)) as i32,
                                }],
                            );
                            queue_send(&mut state.sessions, conn_id, &msg_pkt, outbound);
                        }
                    }
                    l2_world_data::movement::FallOutcome::Inactive
                    | l2_world_data::movement::FallOutcome::Cooldown => {}
                }
            }
        }

        let pkt = encode_validate_location(char_id as i32, reply_x, reply_y, reply_z, head);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        sync_water_state(
            &self.world_data,
            state,
            conn_id,
            reply_x,
            reply_y,
            reply_z,
            now_ms,
            outbound,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_to_location_wires_geodata_floor_wall_block_and_actor_size() {
        let mut geo = geodata::NativeGeodata::new(std::path::PathBuf::new());
        let (idx, bytes) = geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 300, 100);
        geo.register_test_region(20, 18, idx, bytes).unwrap();
        // Clear line on y=400 stays walkable; line through wall at (300, 100) is blocked.
        assert!(geo.has_region_for(100, 100));
        assert_eq!(geo.floor_z(100, 100, -180), Some(-200));
        assert!(!geo.can_walk_straight((100, 100, -200), (500, 100, -200)));
        assert!(geo.can_walk_straight((100, 400, -200), (500, 400, -200)));
        // Blocked straight line leaves `to_z = dst_z + size` (-177) unchanged;
        // clear straight line snaps destination Z to geodata floor `end_cell_z` (-200).
        let blocked = l2_world_data::movement::resolve_player_move_destination(
            &l2_world_data::movement::PlayerMoveDestInput {
                from_x: 100,
                from_y: 100,
                from_z: -200,
                to_x: 500,
                to_y: 100,
                dst_z: -200.0,
                size: 23.0,
                has_geo_from: true,
                has_geo_to: true,
                start_cell_z: -200,
                end_cell_z: -200,
                can_walk_straight: false,
                flying: false,
                state_water: false,
                in_water: false,
                boat: false,
                boat_id: 0,
            },
        );
        assert_eq!(blocked, (500, 100, -177));
        let clear = l2_world_data::movement::resolve_player_move_destination(
            &l2_world_data::movement::PlayerMoveDestInput {
                from_x: 100,
                from_y: 400,
                from_z: -200,
                to_x: 500,
                to_y: 400,
                dst_z: -200.0,
                size: 23.0,
                has_geo_from: true,
                has_geo_to: true,
                start_cell_z: -200,
                end_cell_z: -200,
                can_walk_straight: true,
                flying: false,
                state_water: false,
                in_water: false,
                boat: false,
                boat_id: 0,
            },
        );
        assert_eq!(clear, (500, 400, -200));
    }

    #[test]
    fn start_player_move_to_rejects_obelisk_and_cliff_z_with_positive_control() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = super::super::tests::TempDirGuard::new("move_stand_point");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "HeadlessMover".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 80.0,
                max_hp: 80.0,
                mp: 30.0,
                max_mp: 30.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: -84_600,
                loc_y: 244_300,
                loc_z: -3_730,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let char_id = ch.id;
        let (_, view) = build_user_info_and_view(&ch, &world_data, 0);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let conn_id = 7u64;
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.actor = Some(view);
        state.sessions.insert(conn_id, sess);
        state.char_to_conn.insert(char_id, conn_id);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: -84_600.0,
            y: 244_300.0,
            z: -3_730.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        let opcode_of = |cmds: &[OutboundCmd]| -> Vec<u8> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(_, frame) => unframe_body(frame).ok().and_then(|b| b.first().copied()),
                    _ => None,
                })
                .collect()
        };

        // 1. Move straight into Talking Island Center Obelisk (17_25) -> ActionFailed (0x25), no MoveToLocation (0x01).
        let mut out_obs = Vec::new();
        let accepted_obs = start_player_move_to(
            &mut state,
            conn_id,
            -84_260,
            242_980,
            -3_730,
            &[],
            &mut out_obs,
        );
        let ops_obs = opcode_of(&out_obs);
        assert!(!accepted_obs);
        assert!(ops_obs.contains(&0x25), "expected ActionFailed for obelisk move, got {ops_obs:?}");
        assert!(!ops_obs.contains(&0x01), "must not emit MoveToLocation into obelisk");

        // 2. Positive control: open TI plaza move succeeds with MoveToLocation (0x01).
        let mut out_ok = Vec::new();
        let accepted_ok = start_player_move_to(
            &mut state,
            conn_id,
            -84_500,
            244_300,
            -3_730,
            &[],
            &mut out_ok,
        );
        let ops_ok = opcode_of(&out_ok);
        assert!(accepted_ok);
        assert!(ops_ok.contains(&0x01) && !ops_ok.contains(&0x25), "expected MoveToLocation for open TI plaza, got {ops_ok:?}");

        // 3. Loaded flat region (20, 18) at z = -200: cliff-mismatched dst_z = +200 rejected; z = -200 allowed.
        let (idx, bytes) = geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 900, 900);
        state.geodata.register_test_region(20, 18, idx, bytes).unwrap();
        let _ = state.hot_world.set_position(char_id as u32, 100.0, 100.0, -200.0);

        let mut out_cliff = Vec::new();
        let accepted_cliff = start_player_move_to(&mut state, conn_id, 200, 100, 200, &[], &mut out_cliff);
        let ops_cliff = opcode_of(&out_cliff);
        assert!(!accepted_cliff);
        assert!(ops_cliff.contains(&0x25) && !ops_cliff.contains(&0x01), "expected ActionFailed for cliff Z mismatch, got {ops_cliff:?}");

        let mut out_flat = Vec::new();
        let accepted_flat = start_player_move_to(&mut state, conn_id, 200, 100, -200, &[], &mut out_flat);
        let ops_flat = opcode_of(&out_flat);
        assert!(accepted_flat);
        assert!(ops_flat.contains(&0x01) && !ops_flat.contains(&0x25), "expected MoveToLocation on valid loaded floor, got {ops_flat:?}");

        // 4. Deep-water positive control + closed-wall negative control:
        //    Inside a WaterZone, seabed Z = -200 vs surface click dst_z = +400 (>128)
        //    must succeed on an open cell, while a complex block cell with nswe == 0
        //    at (600, 600) inside the same WaterZone must still be rejected.
        {
            let mut idx_w = vec![0i32; 256 * 256];
            let fz = (-200i16).to_le_bytes();
            let mut bytes_w = vec![0u8, fz[0], fz[1]];
            let wall_off = bytes_w.len() as i32;
            bytes_w.push(1u8); // complex block
            let raw_closed = (((-200i16) << 1) as u16) & 0xfff0; // exact z = -200, nswe = 0
            for _ in 0..64 {
                bytes_w.extend_from_slice(&raw_closed.to_le_bytes());
            }
            let bx = (600i32.rem_euclid(32768) >> 7) as usize;
            let by = (600i32.rem_euclid(32768) >> 7) as usize;
            idx_w[(bx << 8) + by] = wall_off;
            state.geodata.register_test_region(20, 18, idx_w, bytes_w).unwrap();
        }
        let deep_water = [l2_world_data::zones::WaterZone {
            id: 1,
            shape: l2_world_data::zones::WaterZoneShape::Cuboid,
            min_x: 0,
            max_x: 1000,
            min_y: 0,
            max_y: 1000,
            min_z: -500,
            max_z: 600,
        }];
        let mut out_water = Vec::new();
        let accepted_water = start_player_move_to(
            &mut state,
            conn_id,
            200,
            100,
            400,
            &deep_water,
            &mut out_water,
        );
        let ops_water = opcode_of(&out_water);
        assert!(accepted_water);
        assert!(ops_water.contains(&0x01) && !ops_water.contains(&0x25), "deep water move must not be blocked, got {ops_water:?}");

        let mut out_water_wall = Vec::new();
        let accepted_water_wall = start_player_move_to(
            &mut state,
            conn_id,
            600,
            600,
            -200,
            &deep_water,
            &mut out_water_wall,
        );
        let ops_water_wall = opcode_of(&out_water_wall);
        assert!(!accepted_water_wall, "closed nswe==0 cell inside WaterZone must be rejected");
        assert!(ops_water_wall.contains(&0x25) && !ops_water_wall.contains(&0x01), "expected ActionFailed for closed water wall, got {ops_water_wall:?}");

        // Dry-land cliff destination is rejected even when session.in_water is true.
        state.sessions.get_mut(&conn_id).unwrap().in_water = true;
        let mut out_swim = Vec::new();
        let accepted_swim = start_player_move_to(&mut state, conn_id, 200, 100, 400, &[], &mut out_swim);
        let ops_swim = opcode_of(&out_swim);
        assert!(!accepted_swim, "dry-land cliff move must be rejected even if session.in_water");
        assert!(ops_swim.contains(&0x25) && !ops_swim.contains(&0x01), "expected ActionFailed for dry-land cliff while swimming, got {ops_swim:?}");
        state.sessions.get_mut(&conn_id).unwrap().in_water = false;

        // 5. Long move (>9900 units) into Talking Island obelisk is still rejected with zero disk load.
        let _ = state.hot_world.set_position(char_id as u32, -84_260.0, 260_000.0, -3_730.0);
        let mut out_far = Vec::new();
        let accepted_far = start_player_move_to(
            &mut state,
            conn_id,
            -84_260,
            242_980,
            -3_730,
            &[],
            &mut out_far,
        );
        let ops_far = opcode_of(&out_far);
        assert!(!accepted_far);
        assert!(ops_far.contains(&0x25) && !ops_far.contains(&0x01), "long obelisk move must be rejected, got {ops_far:?}");
    }
}
