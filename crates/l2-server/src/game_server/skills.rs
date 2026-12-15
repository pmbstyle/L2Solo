//! Hot-world skill casting: `SkillUse` validation, approach, `SkillStarted`,
//! `MagicSkillLaunched`, MP consumption, and magic damage execution.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_magic_skill_canceld,
    encode_magic_skill_launched, encode_move_to_pawn, encode_skill_duration_bar,
    encode_skill_started, encode_stop_move, ConsoleParam,
};
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_hot_combat_core::{
    action_stop_coords, calc_death_link_power, calc_fatal_power, calc_melee_damage,
    calc_skill_hit_time, calc_skill_mp_cost, calc_skill_reuse_ms, distance_2d, js_round,
    magic_critical_rate, movement_stop_radius, resolve_magic_skill_hit, MagicSkillAttacker,
    MagicSkillDefender,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};
use l2_skills_core::skill_rules::{resolve_rule, SkillSemantic};

use super::combat::{
    apply_damage, cancel_player_attack_and_approach, enter_npc_combat, enter_player_combat_stance,
    APPROACH_REPATH_INTERVAL_MS, WORLD_CLIENT_VIEW_RADIUS,
};
use super::*;

const CONSOLE_DEPLETED_MP: i32 = 24;
const CONSOLE_ACTOR_HIT: i32 = 35;
const CONSOLE_USED_SKILL: i32 = 46;
const CONSOLE_INCORRECT_TARGET: i32 = 109;
const MAGIC_LAUNCH_LEAD_THRESHOLD_MS: u64 = 420;
const MAGIC_LAUNCH_LEAD_MS: u64 = 400;

#[derive(Debug, Clone, Copy)]
pub(super) struct PlayerSkillApproach {
    pub skill_id: i32,
    pub target_id: u32,
    pub cast_range: f64,
    pub ctrl: bool,
    pub next_repath_ms: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PlayerActiveCast {
    pub skill_id: u32,
    pub skill_level: i32,
    pub target_id: u32,
    pub magic_skill: bool,
    pub mp_cost: f64,
    pub hp_cost: f64,
    pub power: f64,
    pub magic_level: f64,
    pub level_depend: f64,
    pub rolls_magic_level: bool,
    pub is_enemy_target: bool,
    pub is_damage_skill: bool,
    pub is_corpse_target: bool,
    pub launch_at_ms: Option<u64>,
    pub launched: bool,
    pub land_at_ms: u64,
    pub cool_end_ms: u64,
    pub landed: bool,
}

fn is_self_centered_skill(semantic: &SkillSemantic) -> bool {
    matches!(
        semantic.target.as_str(),
        "self" | "party" | "ally" | "corpse_ally"
    ) || semantic.source_target.as_deref() == Some("aura")
}

fn is_corpse_target_kind(target_kind: &str) -> bool {
    matches!(
        target_kind,
        "corpse_mob" | "corpse_player" | "corpse_pet" | "corpse_ally"
    )
}

fn is_damage_skill_type(skill_type: &str) -> bool {
    matches!(
        skill_type,
        "damage" | "damageEffect" | "deathLink" | "fatal"
    )
}

fn rolls_magic_level(semantic: &SkillSemantic, magic: bool) -> bool {
    let offensive = semantic.target != "self" && semantic.effect_type.as_deref() != Some("buff");
    magic
        && offensive
        && semantic.skill_type != "blow"
        && !matches!(
            semantic.skill_type.as_str(),
            "effect"
                | "damageEffect"
                | "cancel"
                | "bane"
                | "aggroRemove"
                | "aggroReduceChar"
        )
}

fn effective_skill_power(
    semantic: &SkillSemantic,
    base_power: f64,
    cur_hp: f64,
    max_hp: f64,
) -> f64 {
    match semantic.skill_type.as_str() {
        "deathLink" => calc_death_link_power(base_power, cur_hp, max_hp),
        "fatal" => calc_fatal_power(base_power, cur_hp, max_hp),
        _ => base_power,
    }
}

fn resolve_known_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    skill_id: i32,
) -> Option<(i32, crate::data_loader::SkillDef, crate::data_loader::SkillLevelDef, SkillSemantic)> {
    let skill_u32 = u32::try_from(skill_id).ok()?;
    let owned_skills = store.lock().ok()?.skills_for_character(char_id);
    let &(_, level, db_passive) = owned_skills.iter().find(|&&(id, _, _)| id == skill_id)?;
    let def = world_data.skill_def(skill_u32)?.clone();
    if db_passive || def.passive {
        return None;
    }
    let level_def = *def.resolve_level_def(level)?;
    let semantic = resolve_rule(
        skill_id,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    Some((level_def.level, def, level_def, semantic))
}

fn target_is_valid(
    state: &WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    semantic: &SkillSemantic,
    ctrl: bool,
) -> Result<(f64, f64, f64, f64), Option<i32>> {
    if target_id == player_id {
        let Some(psnap) = state.hot_world.get_entity(player_id) else {
            return Err(None);
        };
        if (psnap.flags & FLAG_ALIVE) == 0 {
            return Err(None);
        }
        return Ok((
            f64::from(psnap.x),
            f64::from(psnap.y),
            f64::from(psnap.z),
            0.0,
        ));
    }

    let Some(session) = state.sessions.get(&conn_id) else {
        return Err(None);
    };
    if session.known_npcs.contains(&target_id) {
        let Some(npc) = state.npc_world.npcs.get(&target_id) else {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        };
        let Some(tsnap) = state.hot_world.get_entity(target_id) else {
            return Err(None);
        };
        let corpse_target = is_corpse_target_kind(&semantic.target);
        if corpse_target != npc.dead {
            return Err(None);
        }
        if semantic.target == "enemy" && !npc.template.is_attackable() && !ctrl {
            return Err(None);
        }
        if semantic.undead_only && !npc.template.undead {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        return Ok((
            f64::from(tsnap.x),
            f64::from(tsnap.y),
            f64::from(tsnap.z),
            npc.template.radius,
        ));
    }

    let target_i64 = i64::from(target_id);
    if session.known_actors.contains(&target_i64) {
        let Some(tsnap) = state.hot_world.get_entity(target_id) else {
            return Err(None);
        };
        let dead = (tsnap.flags & FLAG_ALIVE) == 0;
        let corpse_target = is_corpse_target_kind(&semantic.target);
        if corpse_target != dead {
            return Err(None);
        }
        return Ok((
            f64::from(tsnap.x),
            f64::from(tsnap.y),
            f64::from(tsnap.z),
            0.0,
        ));
    }

    Err(None)
}

fn target_alive_for_cast(state: &WorldState, player_id: u32, target_id: u32, corpse_target: bool) -> bool {
    if target_id == player_id {
        return state
            .hot_world
            .get_entity(player_id)
            .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
    }
    if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        return state.hot_world.get_entity(target_id).is_some() && (npc.dead == corpse_target);
    }
    state
        .hot_world
        .get_entity(target_id)
        .is_some_and(|s| ((s.flags & FLAG_ALIVE) == 0) == corpse_target)
}

fn begin_skill_approach(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    skill_id: i32,
    target_id: u32,
    cast_range: f64,
    ctrl: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return;
    };
    let Some((run_speed, prev_head)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.run_speed, a.head)))
    else {
        return;
    };

    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let pz = f64::from(psnap.z);
    let tx = f64::from(tsnap.x);
    let ty = f64::from(tsnap.y);
    let tz = f64::from(tsnap.z);

    let move_radius = movement_stop_radius(cast_range);
    let (stop_x, stop_y, stop_z) = action_stop_coords(px, py, pz, tx, ty, tz, move_radius, true);

    let new_head = compute_l2_heading(tx - px, ty - py, prev_head);
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if let Some(actor) = session.actor.as_mut() {
            actor.head = new_head;
        }
        session.skill_approach = Some(PlayerSkillApproach {
            skill_id,
            target_id,
            cast_range,
            ctrl,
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

#[allow(clippy::too_many_arguments)]
fn begin_skill_cast(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    skill_id: u32,
    skill_level: i32,
    target_id: u32,
    def: &crate::data_loader::SkillDef,
    level_def: &crate::data_loader::SkillLevelDef,
    semantic: &SkillSemantic,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let Some((cast_spd, atk_spd)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.cast_spd, a.combat.atk_spd)))
    else {
        return;
    };

    let base_mp = semantic.mp_consume.unwrap_or(level_def.mp);
    let mp_cost = calc_skill_mp_cost(base_mp, 1.0, 1.0);
    if f64::from(psnap.mp) < mp_cost {
        let msg = encode_console_text(CONSOLE_DEPLETED_MP, &[]);
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        return;
    }

    let magic_skill = semantic.is_magic.unwrap_or(def.spell);
    let speed = if magic_skill {
        f64::from(cast_spd)
    } else {
        f64::from(atk_spd)
    };
    let base_hit_time = semantic.hit_time.unwrap_or(f64::from(def.hit_time));
    let hit_time_f64 =
        calc_skill_hit_time(base_hit_time, speed, magic_skill, false, semantic.static_hit_time);
    let hit_time_wire = js_num_to_wire_i32(hit_time_f64);
    let hit_time_ms = hit_time_f64.round().max(0.0) as u64;

    let base_reuse = semantic.reuse_time.unwrap_or(f64::from(def.reuse));
    let reuse_ms = calc_skill_reuse_ms(base_reuse, speed, semantic.static_reuse, 1.0, 1.0);
    let reuse_wire = reuse_ms.min(i64::from(i32::MAX) as u64) as i32;

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session
            .skill_reuse_until
            .insert(skill_id, now_ms.saturating_add(reuse_ms));
    }

    let px = f64_to_i32(f64::from(psnap.x));
    let py = f64_to_i32(f64::from(psnap.y));
    let pz = f64_to_i32(f64::from(psnap.z));

    let started_pkt = encode_skill_started(
        player_id as i32,
        target_id as i32,
        skill_id as i32,
        skill_level,
        hit_time_wire,
        reuse_wire,
        px,
        py,
        pz,
    );
    broadcast_to_player_and_viewers(state, conn_id, &started_pkt, outbound);

    let bar_pkt = encode_skill_duration_bar(hit_time_wire, 0, hit_time_wire);
    queue_send(&mut state.sessions, conn_id, &bar_pkt, outbound);

    let used_msg = encode_console_text(
        CONSOLE_USED_SKILL,
        &[ConsoleParam::Skill {
            id: skill_id as i32,
            level: skill_level,
        }],
    );
    queue_send(&mut state.sessions, conn_id, &used_msg, outbound);

    let launch_at_ms = if magic_skill && hit_time_ms > MAGIC_LAUNCH_LEAD_THRESHOLD_MS {
        Some(now_ms.saturating_add(hit_time_ms - MAGIC_LAUNCH_LEAD_MS))
    } else {
        None
    };
    let land_at_ms = now_ms.saturating_add(hit_time_ms);
    let cool_ms = if semantic.next_action_attack {
        let base_cool = semantic.cool_time.unwrap_or(0.0).max(0.0);
        if base_cool <= 0.0 || semantic.static_hit_time {
            base_cool.round().max(0.0) as u64
        } else {
            ((base_cool * 333.0) / speed.max(1.0)).floor().max(0.0) as u64
        }
    } else {
        0
    };

    let base_power = semantic.power.unwrap_or(level_def.power);
    let power = effective_skill_power(
        semantic,
        base_power,
        f64::from(psnap.hp),
        f64::from(psnap.max_hp),
    );
    let hp_cost = semantic.hp_consume.unwrap_or(level_def.hp).max(0.0);
    let is_enemy_target = semantic.target == "enemy";
    let is_damage_skill = is_damage_skill_type(&semantic.skill_type);
    let is_corpse_target = is_corpse_target_kind(&semantic.target);
    let magic_level = semantic.magic_level.unwrap_or(0.0);
    let level_depend = semantic.level_depend;
    let rolls_magic = rolls_magic_level(semantic, magic_skill);

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.combat.active_cast = Some(PlayerActiveCast {
            skill_id,
            skill_level,
            target_id,
            magic_skill,
            mp_cost,
            hp_cost,
            power,
            magic_level,
            level_depend,
            rolls_magic_level: rolls_magic,
            is_enemy_target,
            is_damage_skill,
            is_corpse_target,
            launch_at_ms,
            launched: false,
            land_at_ms,
            cool_end_ms: land_at_ms.saturating_add(cool_ms),
            landed: false,
        });
    }
}

pub(super) fn handle_skill_use_request(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    ctrl: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let Some((char_id, player_id, is_alive, is_moving, target_sel, is_blocked, reuse_until)) =
        state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let pid = actor.char_id as u32;
                let psnap = state.hot_world.get_entity(pid)?;
                let alive = (psnap.flags & FLAG_ALIVE) != 0;
                let moving = (psnap.flags & FLAG_MOVING) != 0;
                let blocked =
                    s.combat.active_cast.is_some() || s.combat.swing_end_ms > now_ms;
                let reuse_until = u32::try_from(skill_id)
                    .ok()
                    .and_then(|sid| s.skill_reuse_until.get(&sid).copied())
                    .unwrap_or(0);
                Some((
                    actor.char_id,
                    pid,
                    alive,
                    moving,
                    s.target_id,
                    blocked,
                    reuse_until,
                ))
            })
    else {
        return;
    };

    if !is_alive {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let Some((skill_level, def, level_def, semantic)) =
        resolve_known_skill(world_data, store, char_id, skill_id)
    else {
        return;
    };

    let skill_u32 = skill_id as u32;
    let self_centered = is_self_centered_skill(&semantic);
    let target_u32 = if self_centered {
        player_id
    } else {
        let Some(tid) = target_sel.and_then(|id| u32::try_from(id).ok()) else {
            return;
        };
        tid
    };

    if reuse_until > now_ms {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if is_blocked {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.combat.queued_skill = Some((skill_id, ctrl));
        }
        return;
    }

    cancel_player_attack_and_approach(state, conn_id);
    if is_moving {
        let _ = state.hot_world.stop_movement(player_id);
        if let (Some(psnap), Some(head)) = (
            state.hot_world.get_entity(player_id),
            state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.head)),
        ) {
            let stop_pkt = encode_stop_move(
                player_id as i32,
                f64_to_i32(f64::from(psnap.x)),
                f64_to_i32(f64::from(psnap.y)),
                f64_to_i32(f64::from(psnap.z)),
                head,
            );
            broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
        }
    }

    let (tx, ty, _tz, _target_radius) = match target_is_valid(
        state,
        conn_id,
        player_id,
        target_u32,
        &semantic,
        ctrl,
    ) {
        Ok(coords) => coords,
        Err(Some(caption_id)) => {
            let msg = encode_console_text(caption_id, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        Err(None) => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    };

    if !self_centered {
        let Some(psnap) = state.hot_world.get_entity(player_id) else {
            return;
        };
        let cast_range = semantic
            .cast_range
            .unwrap_or(f64::from(def.distance))
            .max(0.0);
        let dist = distance_2d(f64::from(psnap.x), f64::from(psnap.y), tx, ty);
        if dist > cast_range {
            begin_skill_approach(
                state,
                conn_id,
                player_id,
                skill_id,
                target_u32,
                cast_range,
                ctrl,
                now_ms,
                outbound,
            );
            return;
        }
    }

    // Geodata LOS decision: `l2-geodata-core` has no `.l2j` directory/file loader,
    // so when no geodata is loaded, JS `GeodataEngine.hasLineOfSight` returns `true`.
    begin_skill_cast(
        state,
        conn_id,
        player_id,
        skill_u32,
        skill_level,
        target_u32,
        &def,
        &level_def,
        &semantic,
        now_ms,
        outbound,
    );
}

pub(super) fn tick_player_skill_approach(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    player_alive: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(mut approach) = state.sessions.get(&conn_id).and_then(|s| s.skill_approach) else {
        return;
    };
    if !player_alive {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        return;
    }

    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return;
    };
    let Some((skill_level, def, level_def, semantic)) =
        resolve_known_skill(world_data, store, char_id, approach.skill_id)
    else {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let _ = state.hot_world.stop_movement(player_id);
        return;
    };

    let Ok((tx, ty, _tz, _)) = target_is_valid(
        state,
        conn_id,
        player_id,
        approach.target_id,
        &semantic,
        approach.ctrl,
    ) else {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let _ = state.hot_world.stop_movement(player_id);
        return;
    };

    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return;
    };
    let px = f64::from(psnap.x);
    let py = f64::from(psnap.y);
    let dist = distance_2d(px, py, tx, ty);
    if dist >= WORLD_CLIENT_VIEW_RADIUS {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let _ = state.hot_world.stop_movement(player_id);
        return;
    }

    if dist <= approach.cast_range {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.skill_approach = None;
        }
        let _ = state.hot_world.stop_movement(player_id);
        begin_skill_cast(
            state,
            conn_id,
            player_id,
            approach.skill_id as u32,
            skill_level,
            approach.target_id,
            &def,
            &level_def,
            &semantic,
            now_ms,
            outbound,
        );
    } else if now_ms >= approach.next_repath_ms {
        approach.next_repath_ms = now_ms.saturating_add(APPROACH_REPATH_INTERVAL_MS);
        begin_skill_approach(
            state,
            conn_id,
            player_id,
            approach.skill_id,
            approach.target_id,
            approach.cast_range,
            approach.ctrl,
            now_ms,
            outbound,
        );
    }
}

pub(super) fn tick_player_skill_cast(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    player_alive: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(mut cast) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.combat.active_cast)
    else {
        return;
    };

    if !player_alive {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.combat.active_cast = None;
            s.combat.queued_skill = None;
        }
        return;
    }

    if !cast.landed {
        if let Some(launch_at) = cast.launch_at_ms {
            if now_ms >= launch_at {
                cast.launch_at_ms = None;
                if !target_alive_for_cast(state, player_id, cast.target_id, cast.is_corpse_target) {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.combat.active_cast = None;
                    }
                    let cancel = encode_magic_skill_canceld(player_id as i32);
                    let fail = encode_action_failed();
                    broadcast_to_player_and_viewers(state, conn_id, &cancel, outbound);
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                let launched_pkt = encode_magic_skill_launched(
                    player_id as i32,
                    cast.skill_id as i32,
                    cast.skill_level,
                    &[cast.target_id as i32],
                );
                broadcast_to_player_and_viewers(state, conn_id, &launched_pkt, outbound);
                cast.launched = true;
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = Some(cast);
                }
            }
        }

        if now_ms >= cast.land_at_ms {
            let Some(psnap) = state.hot_world.get_entity(player_id) else {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                return;
            };
            let target_in_view = state.hot_world.get_entity(cast.target_id).is_some_and(|ts| {
                distance_2d(
                    f64::from(psnap.x),
                    f64::from(psnap.y),
                    f64::from(ts.x),
                    f64::from(ts.y),
                ) < WORLD_CLIENT_VIEW_RADIUS
            });
            if !target_in_view
                || !target_alive_for_cast(state, player_id, cast.target_id, cast.is_corpse_target)
            {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = None;
                }
                return;
            }

            if cast.magic_skill && !cast.launched {
                let launched_pkt = encode_magic_skill_launched(
                    player_id as i32,
                    cast.skill_id as i32,
                    cast.skill_level,
                    &[cast.target_id as i32],
                );
                broadcast_to_player_and_viewers(state, conn_id, &launched_pkt, outbound);
                cast.launched = true;
            }

            // Consume MP (and HP if any) + broadcast StatusUpdate vitals to caster
            let new_mp = (f64::from(psnap.mp) - cast.mp_cost).max(0.0) as f32;
            let new_hp = if cast.hp_cost > 0.0 {
                (f64::from(psnap.hp) - cast.hp_cost).max(1.0) as f32
            } else {
                psnap.hp
            };
            let _ = state.hot_world.set_vitals(
                player_id,
                new_hp,
                psnap.max_hp,
                new_mp,
                psnap.max_mp,
                psnap.cp,
                psnap.max_cp,
            );
            let status_pkt = build_vitals_status_update(
                player_id as i32,
                f64::from(new_hp),
                f64::from(psnap.max_hp),
                f64::from(new_mp),
                f64::from(psnap.max_mp),
                f64::from(psnap.cp),
                f64::from(psnap.max_cp),
            );
            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);

            if cast.is_damage_skill {
                apply_skill_damage(state, conn_id, player_id, &cast, now_ms, outbound);
            }

            if cast.cool_end_ms > now_ms {
                cast.landed = true;
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.combat.active_cast = Some(cast);
                }
                return;
            }

            finish_skill_cast(world_data, store, state, conn_id, &cast, now_ms, outbound);
        }
    } else if now_ms >= cast.cool_end_ms {
        finish_skill_cast(world_data, store, state, conn_id, &cast, now_ms, outbound);
    }
}

fn apply_skill_damage(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((attacker_level, combat_stats)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.level, a.combat)))
    else {
        return;
    };

    let (target_level, target_m_def, target_p_def, npc_attackable) =
        if let Some(npc) = state.npc_world.npcs.get(&cast.target_id) {
            (
                npc.template.level,
                npc.template.m_def,
                npc.template.p_def,
                npc.template.is_attackable(),
            )
        } else if let Some(&tconn) = state.char_to_conn.get(&i64::from(cast.target_id)) {
            let Some(ta) = state.sessions.get(&tconn).and_then(|s| s.actor.as_ref()) else {
                return;
            };
            (ta.level, ta.combat.m_def, ta.combat.p_def, false)
        } else {
            return;
        };

    let damage = if cast.magic_skill {
        let m_crit_rate = magic_critical_rate(
            1.0,
            0.0,
            combat_stats.wit,
            combat_stats.weapon_kind.is_armed(),
        );
        let outcome = resolve_magic_skill_hit(
            &MagicSkillAttacker {
                level: attacker_level,
                m_atk: combat_stats.m_atk,
                m_crit_rate,
                spiritshot: false,
                blessed_spiritshot: false,
            },
            &MagicSkillDefender {
                level: target_level,
                m_def: target_m_def,
            },
            cast.power,
            cast.magic_level,
            cast.level_depend,
            cast.rolls_magic_level,
            1.0,
            &mut state.npc_world.rng,
        );
        outcome.damage
    } else {
        let spread_roll = state.npc_world.rng.next_f64();
        let raw = calc_melee_damage(
            combat_stats.p_atk,
            combat_stats.p_atk_rnd,
            target_p_def,
            false,
            false,
            cast.power,
            1.0,
            0.0,
            spread_roll,
        );
        f64_to_i32(js_round(raw)).max(0)
    };

    if damage > 0 {
        let hit_msg = encode_console_text(
            CONSOLE_ACTOR_HIT,
            &[ConsoleParam::Int {
                kind: 1,
                value: damage,
            }],
        );
        queue_send(&mut state.sessions, conn_id, &hit_msg, outbound);
        apply_damage(state, player_id, cast.target_id, damage, now_ms, outbound);
    } else if cast.is_enemy_target && npc_attackable {
        enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
    }
}

fn finish_skill_cast(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    cast: &PlayerActiveCast,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let queued = state.sessions.get_mut(&conn_id).and_then(|s| {
        s.combat.active_cast = None;
        s.combat.queued_skill.take()
    });
    if cast.is_enemy_target {
        enter_player_combat_stance(state, conn_id, now_ms, outbound);
    }
    if let Some((next_skill_id, next_ctrl)) = queued {
        handle_skill_use_request(
            world_data,
            store,
            state,
            conn_id,
            next_skill_id,
            next_ctrl,
            outbound,
        );
    }
}
