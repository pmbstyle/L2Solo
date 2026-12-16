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
    cancel_player_attack_and_approach, enter_npc_combat, enter_player_combat_stance,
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
    pub is_effect_skill: bool,
    pub is_spoil: bool,
    pub is_sweep: bool,
    pub spoil_on_hit: bool,
    pub is_summon_skill: bool,
    pub summon_npc_template_id: u32,
    pub summon_item_id: u32,
    pub summon_item_count: i64,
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

fn is_effect_skill_type(skill_type: &str) -> bool {
    matches!(skill_type, "effect" | "damageEffect")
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

fn resolve_known_skill<'a>(
    world_data: &'a LoadedWorldData,
    session: &ConnSession,
    skill_id: i32,
) -> Option<(i32, &'a crate::data_loader::SkillDef, &'a crate::data_loader::SkillLevelDef, SkillSemantic)> {
    let skill_u32 = u32::try_from(skill_id).ok()?;
    let &(level, db_passive) = session.known_skills.get(&skill_id)?;
    let def = world_data.skill_def(skill_u32)?;
    if db_passive || def.passive {
        return None;
    }
    let level_def = def.resolve_level_def(level)?;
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
        if (semantic.target == "enemy" && semantic.source_target.as_deref() != Some("aura"))
            || is_corpse_target_kind(&semantic.target)
        {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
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
    let target_i64 = i64::from(target_id);
    if session.known_bots.contains(&target_i64) {
        // Bot targets: offensive skills only (bots have no effect store yet).
        if semantic.target != "enemy" {
            return Err(None);
        }
        // Neutral bots need an explicit Ctrl/force cast or a hostile relation.
        let viewer_clan = session.actor.as_ref().map(|a| a.clan_id).unwrap_or(0);
        if !ctrl
            && !super::bot_visibility::bot_relation_attackable(state, viewer_clan, target_i64)
        {
            return Err(None);
        }
        if semantic.undead_only {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
        let Some((x, y, z, radius)) = super::bot_visibility::bot_skill_target(state, target_id)
        else {
            return Err(None);
        };
        return Ok((x, y, z, radius));
    }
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
        if semantic.target == "friendly" && npc.template.is_attackable() {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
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

    if session.known_actors.contains(&target_i64) {
        if semantic.target == "enemy" {
            return Err(Some(CONSOLE_INCORRECT_TARGET));
        }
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
    let Some((run_speed, walk_speed, walking, prev_head)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            s.actor
                .as_ref()
                .map(|a| (a.run_speed, a.walk_speed, s.walking, a.head))
        })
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
        if walking { walk_speed } else { run_speed } as f32,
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
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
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
    let Some((actor_name, cast_spd, atk_spd, mods)) = state.sessions.get(&conn_id).and_then(|s| {
        let a = s.actor.as_ref()?;
        let mods = super::effects::compute_modifiers(&s.effects, now_ms);
        Some((a.name.clone(), a.cast_spd, a.combat.atk_spd, mods))
    }) else {
        return;
    };

    let base_mp = semantic.mp_consume.unwrap_or(level_def.mp);
    let magic_skill = semantic.is_magic.unwrap_or(def.spell);
    let mp_mul = if magic_skill {
        mods.magic_mp_consume_mul
    } else {
        mods.physical_mp_consume_mul
    };
    let mp_cost = calc_skill_mp_cost(base_mp, mp_mul, 1.0);
    if f64::from(psnap.mp) < mp_cost {
        let msg = encode_console_text(CONSOLE_DEPLETED_MP, &[]);
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        return;
    }

    let is_summon_skill = semantic.skill_type == "summon";
    let (summon_npc_template_id, summon_item_id, summon_item_count) = if is_summon_skill {
        match super::summon::validate_summon_use(
            world_data,
            store,
            state,
            i64::from(player_id),
            def,
            level_def,
            semantic,
        ) {
            Ok(v) => (v.npc_template_id, v.item_id, v.item_count),
            Err(reason) => {
                super::summon::send_summon_rejection(
                    state,
                    conn_id,
                    player_id as i32,
                    &actor_name,
                    reason,
                    outbound,
                );
                return;
            }
        }
    } else {
        (0, 0, 0)
    };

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

    let base_reuse = semantic
        .reuse_time
        .or_else(|| level_def.reuse.map(f64::from))
        .unwrap_or(f64::from(def.reuse));
    let (reuse_mul, reuse_div) = if magic_skill {
        (mods.m_reuse_mul, mods.m_reuse_div)
    } else {
        (mods.p_reuse_mul, mods.p_reuse_div)
    };
    let reuse_ms = calc_skill_reuse_ms(base_reuse, speed, semantic.static_reuse, reuse_mul, reuse_div);
    let reuse_wire = reuse_ms.min(i64::from(i32::MAX) as u64) as i32;

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session
            .skill_reuse_until
            .insert(skill_id, now_ms.saturating_add(reuse_ms));
        session
            .skill_reuse_duration_ms
            .insert(skill_id, reuse_ms);
        session.skill_reuse_level.insert(skill_id, skill_level);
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
    let is_effect_skill = is_effect_skill_type(&semantic.skill_type);
    let is_spoil = semantic.skill_type == "spoil";
    let is_sweep = semantic.skill_type == "sweep";
    let spoil_on_hit = semantic.spoil_on_hit;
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
            is_effect_skill,
            is_spoil,
            is_sweep,
            spoil_on_hit,
            is_summon_skill,
            summon_npc_template_id,
            summon_item_id,
            summon_item_count,
            is_corpse_target,
            launch_at_ms,
            launched: false,
            land_at_ms,
            cool_end_ms: land_at_ms.saturating_add(cool_ms),
            landed: false,
        });
    }
}

/// Interrupts an in-flight cast (JS `Attack.abortCast`): clears the cast and
/// queued action state, broadcasts `MagicSkillCanceled` (0x49) and sends
/// `ActionFailed` to the caster. Returns `true` when a cast was in flight.
pub(super) fn interrupt_player_cast(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((player_id, was_casting)) = state.sessions.get(&conn_id).and_then(|session| {
        let actor = session.actor.as_ref()?;
        Some((
            actor.char_id as u32,
            session.combat.active_cast.is_some(),
        ))
    }) else {
        return false;
    };
    if !was_casting {
        return false;
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.combat.active_cast = None;
        session.combat.queued_skill = None;
        session.combat.queued_move = None;
    }
    let cancel = encode_magic_skill_canceld(player_id as i32);
    broadcast_to_player_and_viewers(state, conn_id, &cancel, outbound);
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    true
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
    let Some((player_id, is_alive, is_moving, target_sel, is_blocked, reuse_until)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let pid = actor.char_id as u32;
            let psnap = state.hot_world.get_entity(pid)?;
            let alive = (psnap.flags & FLAG_ALIVE) != 0;
            let moving = (psnap.flags & FLAG_MOVING) != 0;
            let blocked = s.combat.active_cast.is_some() || s.combat.swing_end_ms > now_ms;
            let reuse_until = u32::try_from(skill_id)
                .ok()
                .and_then(|sid| s.skill_reuse_until.get(&sid).copied())
                .unwrap_or(0);
            Some((pid, alive, moving, s.target_id, blocked, reuse_until))
        })
    else {
        return;
    };

    if !is_alive {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let Some((skill_level, def, level_def, semantic)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| resolve_known_skill(world_data, s, skill_id))
    else {
        return;
    };

    // C4 Weight Penalty Lv3+ (skill 4270 physical/magic mute) blocks casts,
    // matching EffectRestrictions.canCast.
    if super::stat_sources::weight_penalty_blocks_combat_for(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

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
            session.combat.queued_move = None;
            session.combat.queued_skill = Some((skill_id, ctrl));
        }
        return;
    }

    // Validate the target before stopping movement or cancelling an active
    // attack/approach: an invalid target must leave existing combat state alone.
    let (tx, ty, tz, _target_radius) = match target_is_valid(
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

    // C4 peace-zone refusal (`SkillExec.handleUser`): an enemy skill against a
    // playable bot is refused when the caster or target stands in a peace zone
    // (checked after the Ctrl/relation permission gate, before cast start).
    let target_is_bot = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.known_bots.contains(&i64::from(target_u32)))
        && super::bot_visibility::is_bot_id(state, target_u32);
    if target_is_bot && semantic.target == "enemy" {
        if let Some(psnap) = state.hot_world.get_entity(player_id) {
            if super::pvp::refuse_peace_zone_attack(
                world_data,
                state,
                conn_id,
                player_id,
                (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z)),
                (tx, ty, tz),
                outbound,
            ) {
                return;
            }
        }
    }

    // Spoil/Sweeper pre-cast gates (`SpoilSweep.castSpoil/castSweep` send
    // ActionFailed before any SkillStarted when the target is ineligible).
    if semantic.skill_type == "spoil"
        && !super::spoil_sweep::can_spoil(state, target_u32)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if semantic.skill_type == "sweep"
        && !super::spoil_sweep::validate_sweep_cast_target(state, player_id, target_u32)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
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
        world_data,
        store,
        state,
        conn_id,
        player_id,
        skill_u32,
        skill_level,
        target_u32,
        def,
        level_def,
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

    let Some((skill_level, def, level_def, semantic)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| resolve_known_skill(world_data, s, approach.skill_id))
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
            world_data,
            store,
            state,
            conn_id,
            player_id,
            approach.skill_id as u32,
            skill_level,
            approach.target_id,
            def,
            level_def,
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

            if cast.is_spoil {
                super::spoil_sweep::land_spoil(
                    world_data,
                    store,
                    state,
                    conn_id,
                    player_id,
                    cast.skill_id,
                    cast.skill_level,
                    cast.magic_level,
                    cast.target_id,
                    now_ms,
                    outbound,
                );
            } else if cast.is_sweep {
                super::spoil_sweep::land_sweep(
                    world_data, store, state, conn_id, player_id, cast.target_id, outbound,
                );
            } else if cast.is_summon_skill {
                let char_id = i64::from(player_id);
                if state.npc_world.active_summon_for_owner(char_id).is_some()
                    || !super::summon::consume_summon_items(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        cast.summon_item_id,
                        cast.summon_item_count,
                        outbound,
                    )
                {
                    if let Some(s) = state.sessions.get_mut(&conn_id) {
                        s.combat.active_cast = None;
                    }
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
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
            if (new_hp - psnap.hp).abs() > f32::EPSILON {
                super::items::refresh_player_conditional_stats_after_hp_change(
                    world_data,
                    store,
                    state,
                    conn_id,
                    super::items::HpRefreshChange {
                        old_hp: f64::from(psnap.hp),
                        new_hp: f64::from(new_hp),
                        send_status_update: false,
                    },
                    outbound,
                );
            }

            // C4 flags the attacker at an offensive skill's landing, resisted or
            // not (`Attack.applyRemoteCastEffect` -> `PvpFlag.attack`).
            if cast.is_enemy_target {
                super::pvp::mark_attack_on_bot(
                    world_data,
                    store,
                    state,
                    conn_id,
                    player_id,
                    cast.target_id,
                    now_ms,
                    outbound,
                );
            }

            if cast.is_summon_skill {
                if let Some((def, level_def)) = world_data
                    .skill_def(cast.skill_id)
                    .and_then(|d| d.resolve_level_def(cast.skill_level).map(|ld| (d, ld)))
                {
                    let aoi_radius = state.npc_world.aoi_radius;
                    super::summon::place_summon(
                        world_data,
                        state,
                        conn_id,
                        i64::from(player_id),
                        def,
                        level_def,
                        cast.summon_npc_template_id,
                        now_ms,
                        aoi_radius,
                        outbound,
                    );
                }
            } else if cast.is_damage_skill {
                apply_skill_damage(
                    world_data, store, state, conn_id, player_id, &cast, now_ms, outbound,
                );
            }
            if cast.is_effect_skill {
                super::effects::apply_skill_effect_to_target(
                    world_data,
                    store,
                    state,
                    player_id,
                    cast.target_id,
                    cast.skill_id,
                    cast.skill_level,
                    now_ms,
                    state.npc_world.show_monster_level,
                    outbound,
                );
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

#[allow(clippy::too_many_arguments)]
fn apply_skill_damage(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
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
        } else if let Some((level, m_def, p_def)) =
            super::bot_visibility::bot_skill_defender(state, cast.target_id)
        {
            (level, m_def, p_def, false)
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
        super::combat::apply_damage_with_stats(
            world_data,
            store,
            state,
            player_id,
            cast.target_id,
            damage,
            now_ms,
            outbound,
        );
    } else if cast.is_enemy_target && npc_attackable {
        enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
        super::combat::notify_social_aggro(state, cast.target_id, player_id, now_ms, outbound);
    } else if cast.is_enemy_target {
        if super::bot_visibility::is_bot_id(state, cast.target_id) {
            super::bot_visibility::notify_bot_attacked(state, cast.target_id, player_id);
        } else if npc_attackable {
            enter_npc_combat(state, cast.target_id, player_id, now_ms, outbound);
            super::combat::notify_social_aggro(state, cast.target_id, player_id, now_ms, outbound);
        }
    }
    // Spoil Crush (`spoil_on_hit`): after the hit resolves, a surviving
    // unspoiled target rolls the same C4 Spoil chance.
    if cast.spoil_on_hit {
        super::spoil_sweep::try_spoil_crush(
            state,
            conn_id,
            cast.skill_id,
            cast.magic_level,
            cast.target_id,
            now_ms,
            outbound,
        );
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
    let (queued_skill, queued_move) = state
        .sessions
        .get_mut(&conn_id)
        .map(|s| {
            s.combat.active_cast = None;
            (s.combat.queued_skill.take(), s.combat.queued_move.take())
        })
        .unwrap_or((None, None));
    if cast.is_enemy_target {
        enter_player_combat_stance(state, conn_id, now_ms, outbound);
    }
    if let Some((dst_x, dst_y, dst_z)) = queued_move {
        super::movement::start_player_move_to(state, conn_id, dst_x, dst_y, dst_z, outbound);
    } else if let Some((next_skill_id, next_ctrl)) = queued_skill {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{
        NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, SpawnPeriod,
    };
    use crate::persistence::{ItemRecord, NewCharacterSpec, NewSkillSpec, WorldStore};
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn mystic_test_world(mob_hp: f64, mob_x: i32) -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, u32, u32) {
        let mut world_data = LoadedWorldData::minimal_builtin();
        let mob_tmpl = NpcTemplate {
            self_id: 5198,
            display_id: None,
            kind: "Monster".to_string(),
            name: "Gremlin".to_string(),
            title: String::new(),
            level: 1,
            hostile: false,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 9.0,
            p_atk_rnd: 30.0,
            p_def: 39.0,
            m_atk: 3.0,
            m_def: 32.0,
            accur: 4.75,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 278,
            cast_spd: 253,
            atk_radius: 40,
            walk_spd: 22,
            run_spd: 55,
            max_hp: mob_hp,
            max_mp: 44.0,
            rev_hp: 3.16,
            rev_mp: 0.91,
            corpse_time_ms: 500,
            radius: 10.0,
            size: 15.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp: 29.0,
            sp: 2,
            undead: false,
        };
        world_data.add_test_npc(
            mob_tmpl,
            NpcSpawnArea {
                self_id: "ti_mystic_mob".to_string(),
                bounds: Vec::new(),
                spawns: vec![NpcSpawnDef {
                    self_id: 5198,
                    name: "Gremlin".to_string(),
                    coords: vec![NpcSpawnCoord {
                        loc_x: mob_x,
                        loc_y: 248250,
                        loc_z: -3568,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 10,
                    bias_sec: 0,
                    period: SpawnPeriod::Always,
                }],
            },
        );

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(11);
        assert_eq!(
            spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid),
            1
        );
        let mob_id = *npc_world.npcs.keys().next().unwrap();

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!(
            "l2_skills_unit_{}_{nanos}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        let _ = std::fs::remove_file(&db_path);

        store.ensure_account("headless_3", "").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_3".to_string(),
                name: "WireMystic3".to_string(),
                class_id: 10,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 159.58,
                max_hp: 159.58,
                mp: 58.4,
                max_mp: 58.4,
                cp: 63.83,
                max_cp: 63.83,
                loc_x: -90600,
                loc_y: 248250,
                loc_z: -3568,
                starter_items: Vec::new(),
                starter_skills: vec![NewSkillSpec {
                    self_id: 1177,
                    name: "Wind Strike".to_string(),
                    passive: false,
                    level: 1,
                }],
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let player_id = ch.id as u32;
        let mut ch_rec = store.character_by_id(ch.id).unwrap();
        ch_rec.items.push(ItemRecord {
            id: 4_000_001,
            self_id: 6,
            name: "Apprentice's Wand".to_string(),
            amount: 1,
            equipped: true,
            slot: 7,
            enchant: 0,
            class1: 0,
            class2: 0,
        });
        let (_, view) = build_user_info_and_view(&ch_rec, &world_data, 0);

        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 159.58,
                max_hp: 159.58,
                mp: 58.4,
                max_mp: 58.4,
                cp: 63.83,
                max_cp: 63.83,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: -90600.0,
                y: 248250.0,
                z: -3568.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_id, -90600.0, 248250.0);

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.known_npcs.insert(mob_id);
        session.known_skills.insert(1177, (1, false));
        session.target_id = Some(mob_id as i32);

        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(ch.id, 1u64);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
            ground_items: GroundItemWorld::new(),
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

        (world_data, Arc::new(Mutex::new(store)), state, player_id, mob_id)
    }

    fn packets_of(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn skill_use_checks_mp_reuse_launch_damage_and_kill() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(62.0, -90400);

        // 1. Unknown skill ID is ignored silently (no disconnect, no SkillStarted)
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 99_999, false, &mut out);
        assert!(out.is_empty());

        // 2. Negative control: depleted MP sends ConsoleText(24) and does not start cast
        state.hot_world.set_vitals(player_id, 159.58, 159.58, 5.0, 58.4, 63.83, 63.83);
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.len(), 1);
        assert_eq!(pkts[0][0], 0x64);
        assert_eq!(PacketReader::new(&pkts[0]).read_d().unwrap(), CONSOLE_DEPLETED_MP);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // 3. Sufficient MP starts Wind Strike cast: SkillStarted (0x48), SkillDurationBar (0x6d), ConsoleText(46)
        state.hot_world.set_vitals(player_id, 159.58, 159.58, 58.4, 58.4, 63.83, 63.83);
        out.clear();
        let t0 = state.wall_clock.now_ms();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let pkts = packets_of(&out);
        let ops: Vec<u8> = pkts.iter().map(|p| p[0]).collect();
        assert_eq!(ops, vec![0x48, 0x6d, 0x64]);
        let mut sr = PacketReader::new(&pkts[0]);
        assert_eq!(sr.read_d().unwrap(), player_id as i32);
        assert_eq!(sr.read_d().unwrap(), mob_id as i32);
        assert_eq!(sr.read_d().unwrap(), 1177);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 3999);
        assert_eq!(sr.read_d().unwrap(), 6000);

        // 4. Negative control: reuse blocks immediate recast with ActionFailed (0x25)
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        assert_eq!(packets_of(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);

        // 5. At hitTime - 400 ms (3600 ms): MagicSkillLaunched (0x76) is emitted
        out.clear();
        tick_combat(&world_data, &store, &mut state, t0 + 3600, &mut out);
        let launch_pkts = packets_of(&out);
        assert!(launch_pkts.iter().any(|p| p[0] == 0x76));

        // 6. At hitTime (4000 ms): MP consumed (58.4 - 9 = 49.4), StatusUpdate emitted, damage kills mob (Die 0x06)
        out.clear();
        tick_combat(&world_data, &store, &mut state, t0 + 4000, &mut out);
        let land_pkts = packets_of(&out);
        let land_ops: Vec<u8> = land_pkts.iter().map(|p| p[0]).collect();
        assert!(land_ops.contains(&0x0e)); // StatusUpdate for MP + target HP
        assert!(land_ops.contains(&0x06)); // Die for slain mob
        assert!(land_ops.contains(&0x2b)); // AutoAttackStart combat stance
        assert!((state.hot_world.get_entity(player_id).unwrap().mp - 49.4).abs() < 0.05);
        assert!(state.npc_world.npcs.get(&mob_id).unwrap().dead);
    }

    #[test]
    fn out_of_range_skill_triggers_approach_then_casts_in_range() {
        let (world_data, store, mut state, player_id, mob_id) = mystic_test_world(62.0, -89500);
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x60]); // MoveToPawn
        assert!(state.sessions.get(&1).unwrap().skill_approach.is_some());

        // Move player into 600 range and tick -> starts cast
        state.hot_world.set_position(player_id, -90000.0, 248250.0, -3568.0);
        out.clear();
        let t = state.wall_clock.now_ms() + 100;
        tick_combat(&world_data, &store, &mut state, t, &mut out);
        let ops: Vec<u8> = packets_of(&out).iter().map(|p| p[0]).collect();
        assert!(ops.contains(&0x48)); // SkillStarted
        assert!(state.sessions.get(&1).unwrap().skill_approach.is_none());
        assert_eq!(state.sessions.get(&1).unwrap().combat.active_cast.unwrap().target_id, mob_id);
    }

    #[test]
    fn enemy_skill_rejects_self_and_other_players_and_uses_session_skill_cache() {
        let (world_data, store, mut state, player_id, _) = mystic_test_world(62.0, -90400);
        let other_player_id = player_id + 1;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: other_player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 40.0,
                max_cp: 40.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: -90500.0,
                y: 248250.0,
                z: -3568.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.char_to_conn.insert(i64::from(other_player_id), 2);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_actors
            .insert(i64::from(other_player_id));

        // 1. Enemy skill targeting self is rejected with ConsoleText(109) + ActionFailed(0x25)
        state.sessions.get_mut(&1).unwrap().target_id = Some(player_id as i32);
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, false, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x64, 0x25]);
        assert_eq!(PacketReader::new(&pkts[0]).read_d().unwrap(), CONSOLE_INCORRECT_TARGET);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());

        // 2. Enemy skill targeting another player is rejected (even with ctrl = true)
        state.sessions.get_mut(&1).unwrap().target_id = Some(other_player_id as i32);
        out.clear();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1177, true, &mut out);
        let pkts = packets_of(&out);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x64, 0x25]);
        assert_eq!(PacketReader::new(&pkts[0]).read_d().unwrap(), CONSOLE_INCORRECT_TARGET);
        assert!(state.sessions.get(&1).unwrap().combat.active_cast.is_none());
    }
}
