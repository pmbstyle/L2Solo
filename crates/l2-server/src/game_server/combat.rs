//! Hot-world combat execution: target validation, melee approach & auto-attack loop,
//! NPC retaliation loop, shared `apply_damage`, and death/corpse transitions.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_attack, encode_auto_attack_start, encode_auto_attack_stop,
    encode_die, encode_move_to_pawn, encode_stop_move, encode_walk_and_run,
};
use l2_hot_combat_core::{
    action_stop_coords, attack_times, distance_2d, is_facing, is_within_range,
    movement_stop_radius, npc_collective_accur, npc_collective_evasion, position_context,
    resolve_melee_hit, MeleeAttacker, MeleeDefender,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_COMBAT};

use super::npc_world::{
    NPC_ATTACK_TIMEOUT_MS, NPC_CHASE_GIVEUP_RANGE, NPC_COMBAT_START_DELAY_MS,
};
use super::*;

const PLAYER_STANCE_IDLE_MS: u64 = 15_000;
const APPROACH_REPATH_INTERVAL_MS: u64 = 300;
const WORLD_CLIENT_VIEW_RADIUS: f64 = 6000.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct PlayerApproachState {
    pub target_id: u32,
    pub attack_range: f64,
    pub next_repath_ms: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PlayerPendingHit {
    pub target_id: u32,
    pub hit_at_ms: u64,
    pub damage: i32,
    pub landed: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PlayerCombatState {
    pub auto_target_id: Option<u32>,
    pub repeat_target_id: Option<u32>,
    pub swing_end_ms: u64,
    pub pending_hit: Option<PlayerPendingHit>,
    pub in_stance: bool,
    pub stance_expires_at_ms: u64,
}

impl PlayerCombatState {
    pub(super) fn reset(&mut self) {
        self.auto_target_id = None;
        self.repeat_target_id = None;
        self.swing_end_ms = 0;
        self.pending_hit = None;
        self.in_stance = false;
        self.stance_expires_at_ms = 0;
    }

    #[inline]
    pub(super) fn is_active(&self) -> bool {
        self.auto_target_id.is_some()
            || self.repeat_target_id.is_some()
            || self.swing_end_ms > 0
            || self.pending_hit.is_some()
            || self.in_stance
    }
}

/// Applies `damage` from `attacker_id` to `target_id` (NPC or player) in `WorldState`.
///
/// Updates live HP in `HotWorldEngine`, broadcasts `StatusUpdate` vitals to viewers,
/// triggers NPC combat retaliation (`AutoAttackStart`) when an attackable NPC survives,
/// and handles death (`Die`, corpse decay scheduling, respawn scheduling, and clearing
/// active combat/approaches targeting the dead entity).
///
/// Returns the actual HP damage dealt (`0` if target is missing, dead, or protected at 1 HP).
pub(super) fn apply_damage(
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    if state.npc_world.npcs.contains_key(&target_id) {
        return apply_damage_to_npc(state, attacker_id, target_id, damage, now_ms, outbound);
    }
    apply_damage_to_player(state, attacker_id, target_id, damage, now_ms, outbound)
}

fn apply_damage_to_npc(
    state: &mut WorldState,
    attacker_id: u32,
    npc_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    let (is_dead, is_killable, is_attackable, corpse_time_ms, blueprint) = {
        let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
            return 0;
        };
        (
            npc.dead,
            npc.template.is_killable(),
            npc.template.is_attackable(),
            npc.template.corpse_time_ms,
            npc.blueprint.clone(),
        )
    };
    if is_dead {
        return 0;
    }
    let Some(snap) = state.hot_world.get_entity(npc_id) else {
        return 0;
    };

    let min_hp = if is_killable { 0.0f32 } else { 1.0f32 };
    let dmg = damage.max(0) as f32;
    let new_hp = (snap.hp - dmg).max(min_hp);
    let hp_lost = (snap.hp - new_hp).max(0.0).round() as i32;

    let _ = state.hot_world.set_vitals(
        npc_id,
        new_hp,
        snap.max_hp,
        snap.mp,
        snap.max_mp,
        snap.cp,
        snap.max_cp,
    );

    let status_pkt = build_vitals_status_update(
        npc_id as i32,
        f64::from(new_hp),
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        0.0,
        0.0,
    );
    broadcast_to_npc_viewers(state, npc_id, Some(attacker_id), &status_pkt, outbound);

    if new_hp <= 0.0 {
        if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
            npc.dead = true;
            npc.state_attack = false;
            npc.state_run = false;
            npc.combat = None;
        }
        let _ = state
            .hot_world
            .set_flags(npc_id, snap.flags & !(FLAG_ALIVE | FLAG_COMBAT));

        // Clear active auto-attack/approach of any player targeting the slain NPC.
        for session in state.sessions.values_mut() {
            if session
                .player_approach
                .is_some_and(|a| a.target_id == npc_id)
            {
                session.player_approach = None;
            }
            if session.combat.auto_target_id == Some(npc_id) {
                session.combat.auto_target_id = None;
            }
            if session.combat.repeat_target_id == Some(npc_id) {
                session.combat.repeat_target_id = None;
            }
        }

        let die_pkt = encode_die(npc_id as i32, false, false, false, false);
        broadcast_to_npc_viewers(state, npc_id, Some(attacker_id), &die_pkt, outbound);

        state
            .npc_world
            .schedule_decay(npc_id, now_ms.saturating_add(corpse_time_ms));
        if let Some(bp) = blueprint {
            state.npc_world.schedule_respawn(bp, now_ms);
        }
        return hp_lost;
    }

    if is_attackable {
        enter_npc_combat(state, npc_id, attacker_id, now_ms, outbound);
    }

    hp_lost
}

fn apply_damage_to_player(
    state: &mut WorldState,
    attacker_id: u32,
    player_id: u32,
    damage: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    let Some(&target_conn) = state.char_to_conn.get(&i64::from(player_id)) else {
        return 0;
    };
    let Some(snap) = state.hot_world.get_entity(player_id) else {
        return 0;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        return 0;
    }

    let dmg = damage.max(0) as f32;
    let new_hp = (snap.hp - dmg).max(0.0);
    let hp_lost = (snap.hp - new_hp).max(0.0).round() as i32;
    let _ = state.hot_world.set_vitals(
        player_id,
        new_hp,
        snap.max_hp,
        snap.mp,
        snap.max_mp,
        snap.cp,
        snap.max_cp,
    );

    let status_pkt = build_vitals_status_update(
        player_id as i32,
        f64::from(new_hp),
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        f64::from(snap.cp),
        f64::from(snap.max_cp),
    );
    queue_send(&mut state.sessions, target_conn, &status_pkt, outbound);

    if new_hp <= 0.0 {
        let _ = state
            .hot_world
            .set_flags(player_id, snap.flags & !(FLAG_ALIVE | FLAG_COMBAT));
        let _ = state.hot_world.stop_movement(player_id);
        if let Some(session) = state.sessions.get_mut(&target_conn) {
            session.player_approach = None;
            session.combat.reset();
        }
        let die_pkt = encode_die(player_id as i32, false, false, false, false);
        broadcast_to_player_and_viewers(state, target_conn, &die_pkt, outbound);
        return hp_lost;
    }

    if attacker_id != player_id {
        enter_player_combat_stance(state, target_conn, now_ms, outbound);
    }
    hp_lost
}

fn enter_npc_combat(
    state: &mut WorldState,
    npc_id: u32,
    attacker_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let already_in_combat = {
        let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) else {
            return;
        };
        if npc.dead || !npc.template.is_attackable() {
            return;
        }
        if let Some(combat) = npc.combat.as_mut() {
            combat.combat_active_at_ms = now_ms;
            if combat.target_id == 0 {
                combat.target_id = attacker_id;
            }
            true
        } else {
            npc.state_run = true;
            npc.state_attack = true;
            npc.combat = Some(super::npc_world::NpcCombatState {
                target_id: attacker_id,
                combat_start_at_ms: now_ms.saturating_add(NPC_COMBAT_START_DELAY_MS),
                combat_active_at_ms: now_ms,
                swing_end_ms: 0,
                pending_hit: None,
            });
            false
        }
    };

    if already_in_combat {
        return;
    }

    if let Some(snap) = state.hot_world.get_entity(npc_id) {
        let _ = state
            .hot_world
            .set_flags(npc_id, snap.flags | FLAG_COMBAT);
    }
    state.npc_world.register_combat_npc(npc_id);

    let walk_pkt = encode_walk_and_run(npc_id as i32, 1);
    let stance_pkt = encode_auto_attack_start(npc_id as i32);
    broadcast_to_npc_viewers(state, npc_id, Some(attacker_id), &walk_pkt, outbound);
    broadcast_to_npc_viewers(state, npc_id, Some(attacker_id), &stance_pkt, outbound);
}

fn end_npc_fight(state: &mut WorldState, npc_id: u32, outbound: &mut Vec<OutboundCmd>) {
    let was_moving = state
        .hot_world
        .get_entity(npc_id)
        .is_some_and(|s| (s.flags & l2_hot_world_core::FLAG_MOVING) != 0);
    let _ = state.hot_world.stop_movement(npc_id);

    let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) else {
        return;
    };
    let head = npc.head;
    npc.combat = None;
    npc.state_attack = false;
    npc.state_run = false;

    if let Some(snap) = state.hot_world.get_entity(npc_id) {
        let _ = state
            .hot_world
            .set_flags(npc_id, snap.flags & !FLAG_COMBAT);
        if was_moving {
            let stop_pkt = encode_stop_move(
                npc_id as i32,
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
                head,
            );
            broadcast_to_npc_viewers(state, npc_id, None, &stop_pkt, outbound);
        }
    }

    let stop_stance_pkt = encode_auto_attack_stop(npc_id as i32);
    let walk_pkt = encode_walk_and_run(npc_id as i32, 0);
    broadcast_to_npc_viewers(state, npc_id, None, &stop_stance_pkt, outbound);
    broadcast_to_npc_viewers(state, npc_id, None, &walk_pkt, outbound);
}

fn enter_player_combat_stance(
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };
    let Some(actor_id) = session.actor.as_ref().map(|a| a.char_id as u32) else {
        return;
    };
    let already = session.combat.in_stance;
    session.combat.in_stance = true;
    session.combat.stance_expires_at_ms = now_ms.saturating_add(PLAYER_STANCE_IDLE_MS);
    if !already {
        if let Some(snap) = state.hot_world.get_entity(actor_id) {
            let _ = state
                .hot_world
                .set_flags(actor_id, snap.flags | FLAG_COMBAT);
        }
        let pkt = encode_auto_attack_start(actor_id as i32);
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    }
}

pub(super) fn cancel_player_attack_and_approach(
    state: &mut WorldState,
    conn_id: u64,
) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.player_approach = None;
        session.combat.auto_target_id = None;
        session.combat.repeat_target_id = None;
    }
}

impl GameRuntime {
    pub(super) fn on_attack_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        ctrl: bool,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let now_ms = state.wall_clock.now_ms();
        let Some((player_id, player_radius, attack_range, is_alive, already_approaching_same)) =
            state
                .sessions
                .get(&conn_id)
                .filter(|s| s.phase == ConnPhase::InWorld)
                .and_then(|s| {
                    let actor = s.actor.as_ref()?;
                    let pid = actor.char_id as u32;
                    let snap = state.hot_world.get_entity(pid)?;
                    let alive = (snap.flags & FLAG_ALIVE) != 0;
                    let approaching_same = u32::try_from(target_id)
                        .ok()
                        .is_some_and(|tid| s.player_approach.is_some_and(|a| a.target_id == tid));
                    Some((
                        pid,
                        actor.radius,
                        actor.combat.attack_range,
                        alive,
                        approaching_same,
                    ))
                })
        else {
            return;
        };

        if !is_alive {
            return;
        }

        let Ok(target_u32) = u32::try_from(target_id) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if already_approaching_same {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // Validate target exists as a visible, living, attackable NPC (or ignore/reject bogus IDs).
        let Some((npc_attackable, npc_dead, npc_radius, tx, ty, _tz)) = (|| {
            let session = state.sessions.get(&conn_id)?;
            if !session.known_npcs.contains(&target_u32) {
                return None;
            }
            let npc = state.npc_world.npcs.get(&target_u32)?;
            let tsnap = state.hot_world.get_entity(target_u32)?;
            Some((
                npc.template.is_attackable(),
                npc.dead,
                npc.template.radius,
                f64::from(tsnap.x),
                f64::from(tsnap.y),
                f64::from(tsnap.z),
            ))
        })() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if npc_dead || (!npc_attackable && !ctrl) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let Some(psnap) = state.hot_world.get_entity(player_id) else {
            return;
        };
        let px = f64::from(psnap.x);
        let py = f64::from(psnap.y);
        let _pz = f64::from(psnap.z);

        // If mid-swing, queue repeat target without interrupting the active swing.
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if session.combat.swing_end_ms > now_ms {
                session.combat.repeat_target_id = Some(target_u32);
                return;
            }
            session.player_approach = None;
        }

        if !is_within_range(px, py, player_radius, tx, ty, npc_radius, attack_range) {
            begin_player_approach(state, conn_id, player_id, target_u32, attack_range, now_ms, outbound);
            return;
        }

        let _ = state.hot_world.stop_movement(player_id);
        start_player_melee_swing(state, conn_id, player_id, target_u32, now_ms, outbound);
    }
}

fn begin_player_approach(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    attack_range: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return;
    };
    let Some((player_radius, run_speed, prev_head)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.radius, a.run_speed, a.head)))
    else {
        return;
    };
    let Some(target_radius) = state
        .npc_world
        .npcs
        .get(&target_id)
        .map(|n| n.template.radius)
    else {
        return;
    };

    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let pz = f64::from(psnap.z);
    let tx = f64::from(tsnap.x);
    let ty = f64::from(tsnap.y);
    let tz = f64::from(tsnap.z);

    let eff_range = l2_hot_combat_core::effective_range(player_radius, target_radius, attack_range);
    let move_radius = movement_stop_radius(eff_range);
    let (stop_x, stop_y, stop_z) =
        action_stop_coords(px, py, pz, tx, ty, tz, move_radius, true);

    let new_head = compute_l2_heading(tx - px, ty - py, prev_head);
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if let Some(actor) = session.actor.as_mut() {
            actor.head = new_head;
        }
        session.player_approach = Some(PlayerApproachState {
            target_id,
            attack_range,
            next_repath_ms: now_ms.saturating_add(APPROACH_REPATH_INTERVAL_MS),
        });
    }

    let _ = state.hot_world.set_destination(
        player_id,
        stop_x as f32,
        stop_y as f32,
        stop_z as f32,
        run_speed as f32,
    );

    let move_pkt = encode_move_to_pawn(
        player_id as i32,
        target_id as i32,
        move_radius.round() as i32,
        f64_to_i32(px),
        f64_to_i32(py),
        f64_to_i32(pz),
        f64_to_i32(tx),
        f64_to_i32(ty),
        f64_to_i32(tz),
    );
    broadcast_to_player_and_viewers(state, conn_id, &move_pkt, outbound);
}

fn start_player_melee_swing(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return;
    };
    let Some((combat_stats, _prev_head)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.combat, a.head)))
    else {
        return;
    };
    let Some((npc_dead, npc_tmpl, npc_head)) = state
        .npc_world
        .npcs
        .get(&target_id)
        .map(|n| (n.dead, Arc::clone(&n.template), n.head))
    else {
        return;
    };

    if npc_dead || (psnap.flags & FLAG_ALIVE) == 0 {
        return;
    }

    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let pz = f64::from(psnap.z);
    let tx = f64::from(tsnap.x);
    let ty = f64::from(tsnap.y);
    let tz = f64::from(tsnap.z);

    let timing = attack_times(
        f64::from(combat_stats.atk_spd),
        combat_stats.weapon_kind.is_bow(),
        combat_stats.reuse_delay,
        1.0,
    );

    let pos_ctx = position_context(px, py, tx, ty, npc_head, false);
    let facing = is_facing(tx, ty, npc_head, px, py, l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE);
    let attacker = MeleeAttacker {
        p_atk: combat_stats.p_atk,
        p_atk_rnd: combat_stats.p_atk_rnd,
        accur: combat_stats.accur,
        crit_rate: combat_stats.crit_rate,
        crit_damage_mul: 1.0,
        crit_damage_add: 0.0,
        bow: combat_stats.weapon_kind.is_bow(),
        soulshot: false,
        soulshot_grade_flag: 0,
    };
    let defender = MeleeDefender {
        p_def: npc_tmpl.p_def,
        evasion: npc_collective_evasion(f64::from(npc_tmpl.level), npc_tmpl.base_dex, npc_tmpl.evasion),
        shield_p_def: 0.0,
        shield_rate: 0.0,
        dex: npc_tmpl.base_dex,
        max_hp: f64::from(tsnap.max_hp),
        reflect_pct: 0.0,
    };

    let outcome = resolve_melee_hit(
        &attacker,
        &defender,
        pos_ctx,
        pz - tz,
        facing,
        1.0,
        &mut state.npc_world.rng,
    );

    let atk_pkt = encode_attack(
        player_id as i32,
        target_id as i32,
        outcome.damage,
        outcome.flags,
        f64_to_i32(px),
        f64_to_i32(py),
        f64_to_i32(pz),
        &[],
    );
    broadcast_to_player_and_viewers(state, conn_id, &atk_pkt, outbound);

    let draw_ms = timing.draw_ms.round().max(1.0) as u64;
    let cycle_ms = timing.cycle_ms.round().max(1.0) as u64;
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.combat.auto_target_id = Some(target_id);
        session.combat.repeat_target_id = None;
        session.combat.swing_end_ms = now_ms.saturating_add(cycle_ms);
        session.combat.pending_hit = Some(PlayerPendingHit {
            target_id,
            hit_at_ms: now_ms.saturating_add(draw_ms),
            damage: outcome.damage,
            landed: outcome.landed,
        });
    }
}

/// Advances player melee approaches/swings/stances and NPC retaliation combat at 32 Hz.
pub(super) fn tick_combat(
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    state.scratch_combat_conns.clear();
    for (&conn_id, session) in &state.sessions {
        if session.phase == ConnPhase::InWorld
            && (session.player_approach.is_some() || session.combat.is_active())
        {
            state.scratch_combat_conns.push(conn_id);
        }
    }

    let conn_count = state.scratch_combat_conns.len();
    for idx in 0..conn_count {
        let conn_id = state.scratch_combat_conns[idx];
        tick_player_combat(state, conn_id, now_ms, outbound);
    }

    tick_npc_combat(state, now_ms, outbound);
}

fn tick_player_combat(
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((player_id, player_radius, attack_range, approach_opt, pending_opt, swing_end_ms, in_stance, stance_exp)) =
        state.sessions.get(&conn_id).and_then(|s| {
            let a = s.actor.as_ref()?;
            Some((
                a.char_id as u32,
                a.radius,
                a.combat.attack_range,
                s.player_approach,
                s.combat.pending_hit,
                s.combat.swing_end_ms,
                s.combat.in_stance,
                s.combat.stance_expires_at_ms,
            ))
        })
    else {
        return;
    };

    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let player_alive = (psnap.flags & FLAG_ALIVE) != 0;

    // 1. Approach movement towards target
    if let Some(mut approach) = approach_opt {
        if !player_alive {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.player_approach = None;
            }
        } else if let Some((tsnap, t_dead, t_radius)) = state
            .npc_world
            .npcs
            .get(&approach.target_id)
            .and_then(|n| Some((state.hot_world.get_entity(approach.target_id)?, n.dead, n.template.radius)))
        {
            if t_dead {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.player_approach = None;
                }
                let _ = state.hot_world.stop_movement(player_id);
            } else {
                let dist = distance_2d(
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    f64::from(tsnap.x),
                    f64::from(tsnap.y),
                );
                if dist >= WORLD_CLIENT_VIEW_RADIUS {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.player_approach = None;
                    }
                    let _ = state.hot_world.stop_movement(player_id);
                } else if is_within_range(
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    player_radius,
                    f64::from(tsnap.x),
                    f64::from(tsnap.y),
                    t_radius,
                    approach.attack_range,
                ) {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.player_approach = None;
                    }
                    let _ = state.hot_world.stop_movement(player_id);
                    start_player_melee_swing(
                        state,
                        conn_id,
                        player_id,
                        approach.target_id,
                        now_ms,
                        outbound,
                    );
                    return;
                } else if now_ms >= approach.next_repath_ms {
                    approach.next_repath_ms = now_ms.saturating_add(APPROACH_REPATH_INTERVAL_MS);
                    begin_player_approach(
                        state,
                        conn_id,
                        player_id,
                        approach.target_id,
                        approach.attack_range,
                        now_ms,
                        outbound,
                    );
                }
            }
        } else {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.player_approach = None;
            }
            let _ = state.hot_world.stop_movement(player_id);
        }
    }

    // 2. Land pending swing damage at `draw_ms`
    if let Some(hit) = pending_opt {
        if now_ms >= hit.hit_at_ms {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.combat.pending_hit = None;
            }
            let target_ok = state.hot_world.get_entity(hit.target_id).is_some_and(|ts| {
                let d = distance_2d(
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    f64::from(ts.x),
                    f64::from(ts.y),
                );
                d < WORLD_CLIENT_VIEW_RADIUS
                    && state.npc_world.npcs.get(&hit.target_id).is_some_and(|n| !n.dead)
            });
            if player_alive && target_ok {
                if hit.landed && hit.damage > 0 {
                    let dealt = apply_damage(
                        state,
                        player_id,
                        hit.target_id,
                        hit.damage,
                        now_ms,
                        outbound,
                    );
                    if dealt > 0 {
                        enter_player_combat_stance(state, conn_id, now_ms, outbound);
                    }
                } else if state
                    .npc_world
                    .npcs
                    .get(&hit.target_id)
                    .is_some_and(|n| !n.dead && n.template.is_attackable())
                {
                    // Even a 0-dmg/miss triggers NPC aggression (`NpcAttacked`).
                    enter_npc_combat(state, hit.target_id, player_id, now_ms, outbound);
                }
            }
        }
    }

    // 3. Complete swing cycle at `cycle_ms` and chain next auto-attack swing
    if swing_end_ms > 0 && now_ms >= swing_end_ms {
        let next_target_opt = state.sessions.get_mut(&conn_id).and_then(|s| {
            s.combat.swing_end_ms = 0;
            s.combat.repeat_target_id.take().or(s.combat.auto_target_id)
        });
        if player_alive {
            if let Some(next_target_id) = next_target_opt {
                if let Some((tsnap, false, t_radius)) = state
                    .npc_world
                    .npcs
                    .get(&next_target_id)
                    .and_then(|n| Some((state.hot_world.get_entity(next_target_id)?, n.dead, n.template.radius)))
                {
                    let cur_psnap = state.hot_world.get_entity(player_id).unwrap_or(psnap);
                    let px = f64::from(cur_psnap.x);
                    let py = f64::from(cur_psnap.y);
                    let tx = f64::from(tsnap.x);
                    let ty = f64::from(tsnap.y);
                    if distance_2d(px, py, tx, ty) < WORLD_CLIENT_VIEW_RADIUS {
                        if is_within_range(px, py, player_radius, tx, ty, t_radius, attack_range) {
                            start_player_melee_swing(
                                state,
                                conn_id,
                                player_id,
                                next_target_id,
                                now_ms,
                                outbound,
                            );
                        } else {
                            begin_player_approach(
                                state,
                                conn_id,
                                player_id,
                                next_target_id,
                                attack_range,
                                now_ms,
                                outbound,
                            );
                        }
                    } else if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.combat.auto_target_id = None;
                    }
                } else if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.auto_target_id = None;
                }
            }
        } else if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.combat.auto_target_id = None;
        }
    }

    // 4. Expire idle combat stance after 15 s
    if in_stance && now_ms >= stance_exp {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.combat.in_stance = false;
        }
        if let Some(cur_psnap) = state.hot_world.get_entity(player_id) {
            let _ = state
                .hot_world
                .set_flags(player_id, cur_psnap.flags & !FLAG_COMBAT);
        }
        let stop_pkt = encode_auto_attack_stop(player_id as i32);
        broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
    }
}

fn tick_npc_combat(
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.npc_world.active_combat_npcs.is_empty() {
        return;
    }

    let mut i = 0;
    while i < state.npc_world.active_combat_npcs.len() {
        let npc_id = state.npc_world.active_combat_npcs[i];
        let keep = tick_single_npc_combat(state, npc_id, now_ms, outbound);
        if keep {
            i += 1;
        } else {
            state.npc_world.active_combat_set.remove(&npc_id);
            state.npc_world.active_combat_npcs.swap_remove(i);
        }
    }
}

fn tick_single_npc_combat(
    state: &mut WorldState,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((dead, tmpl, combat)) = state
        .npc_world
        .npcs
        .get(&npc_id)
        .and_then(|n| Some((n.dead, Arc::clone(&n.template), n.combat?)))
    else {
        return false;
    };
    if dead {
        return false;
    }
    let Some(nsnap) = state.hot_world.get_entity(npc_id) else {
        return false;
    };

    if now_ms < combat.combat_start_at_ms {
        return true;
    }

    let target_id = combat.target_id;
    let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) else {
        end_npc_fight(state, npc_id, outbound);
        return false;
    };
    let Some((tsnap, player_p_def, player_evasion, player_shield_p_def, player_shield_rate, player_dex, player_radius, player_head)) =
        state.sessions.get(&target_conn).and_then(|s| {
            let a = s.actor.as_ref()?;
            let ts = state.hot_world.get_entity(target_id)?;
            Some((
                ts,
                a.combat.p_def,
                a.combat.evasion,
                a.combat.shield_p_def,
                a.combat.shield_rate,
                a.combat.dex,
                a.radius,
                a.head,
            ))
        })
    else {
        end_npc_fight(state, npc_id, outbound);
        return false;
    };

    if (tsnap.flags & FLAG_ALIVE) == 0 {
        end_npc_fight(state, npc_id, outbound);
        return false;
    }

    let nx = f64::from(nsnap.x);
    let ny = f64::from(nsnap.y);
    let nz = f64::from(nsnap.z);
    if (nsnap.flags & l2_hot_world_core::FLAG_MOVING) != 0 {
        state.aoi_grid.upsert(npc_id, nx, ny);
    }
    let tx = f64::from(tsnap.x);
    let ty = f64::from(tsnap.y);
    let tz = f64::from(tsnap.z);
    let dist = distance_2d(nx, ny, tx, ty);

    if dist >= NPC_CHASE_GIVEUP_RANGE
        || now_ms.saturating_sub(combat.combat_active_at_ms) >= NPC_ATTACK_TIMEOUT_MS
    {
        end_npc_fight(state, npc_id, outbound);
        return false;
    }

    // Apply pending NPC melee hit if due
    if let Some(hit) = combat.pending_hit {
        if now_ms >= hit.hit_at_ms {
            if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(c) = n.combat.as_mut() {
                    c.pending_hit = None;
                }
            }
            if hit.landed && hit.damage > 0 && dist < WORLD_CLIENT_VIEW_RADIUS {
                apply_damage(state, npc_id, hit.target_id, hit.damage, now_ms, outbound);
                // Re-check if target died
                if state
                    .hot_world
                    .get_entity(target_id)
                    .is_some_and(|s| (s.flags & FLAG_ALIVE) == 0)
                {
                    end_npc_fight(state, npc_id, outbound);
                    return false;
                }
            }
        }
    }

    if now_ms < combat.swing_end_ms {
        return true;
    }

    let atk_range = f64::from(tmpl.atk_radius.max(0)).max(player_radius);
    let dist_3d = ((tx - nx).powi(2) + (ty - ny).powi(2) + (tz - nz).powi(2)).sqrt();
    if dist_3d <= atk_range + 1.0 {
        let _ = state.hot_world.stop_movement(npc_id);
        let new_head = compute_l2_heading(tx - nx, ty - ny, tmpl.level);
        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
            n.head = new_head;
        }
        let timing = attack_times(f64::from(tmpl.atk_spd), false, 0.0, 1.0);
        let pos_ctx = position_context(nx, ny, tx, ty, player_head, false);
        let facing = is_facing(
            tx,
            ty,
            player_head,
            nx,
            ny,
            l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE,
        );
        let attacker = MeleeAttacker {
            p_atk: tmpl.p_atk,
            p_atk_rnd: tmpl.p_atk_rnd,
            accur: npc_collective_accur(f64::from(tmpl.level), tmpl.base_dex, tmpl.accur),
            crit_rate: tmpl.crit,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            bow: false,
            soulshot: false,
            soulshot_grade_flag: 0,
        };
        let defender = MeleeDefender {
            p_def: player_p_def,
            evasion: player_evasion,
            shield_p_def: player_shield_p_def,
            shield_rate: player_shield_rate,
            dex: player_dex,
            max_hp: f64::from(tsnap.max_hp),
            reflect_pct: 0.0,
        };
        let outcome = resolve_melee_hit(
            &attacker,
            &defender,
            pos_ctx,
            nz - tz,
            facing,
            1.0,
            &mut state.npc_world.rng,
        );

        let atk_pkt = encode_attack(
            npc_id as i32,
            target_id as i32,
            outcome.damage,
            outcome.flags,
            f64_to_i32(nx),
            f64_to_i32(ny),
            f64_to_i32(nz),
            &[],
        );
        broadcast_to_npc_viewers(state, npc_id, Some(target_id), &atk_pkt, outbound);

        let draw_ms = timing.draw_ms.round().max(1.0) as u64;
        let cycle_ms = timing.cycle_ms.round().max(1.0) as u64;
        if let Some(n) = state.npc_world.npcs.get_mut(&npc_id) {
            if let Some(c) = n.combat.as_mut() {
                c.combat_active_at_ms = now_ms;
                c.swing_end_ms = now_ms.saturating_add(cycle_ms);
                c.pending_hit = Some(super::npc_world::NpcPendingHit {
                    target_id,
                    hit_at_ms: now_ms.saturating_add(draw_ms),
                    damage: outcome.damage,
                    landed: outcome.landed,
                });
            }
        }
    } else if (nsnap.flags & l2_hot_world_core::FLAG_MOVING) == 0 {
        // Approach player
        let (stop_x, stop_y, stop_z) =
            action_stop_coords(nx, ny, nz, tx, ty, tz, atk_range, false);
        let _ = state.hot_world.set_destination(
            npc_id,
            stop_x as f32,
            stop_y as f32,
            stop_z as f32,
            tmpl.run_spd as f32,
        );
        let move_pkt = encode_move_to_pawn(
            npc_id as i32,
            target_id as i32,
            atk_range.round() as i32,
            f64_to_i32(nx),
            f64_to_i32(ny),
            f64_to_i32(nz),
            f64_to_i32(tx),
            f64_to_i32(ty),
            f64_to_i32(tz),
        );
        broadcast_to_npc_viewers(state, npc_id, Some(target_id), &move_pkt, outbound);
    }

    true
}
