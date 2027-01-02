//! Giran Arena Manager duel runtime (`arena.duel_state_machine`,
//! `arena.buff_eligibility`, `arena.combat_isolation`).
//!
//! All state transitions, occupancy checks, buff eligibility, prepare timeout,
//! death outcomes, and pairwise combat isolation delegate to
//! `l2_hot_world_core::arena` as the single source of truth.

use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_delete_ob, encode_dest_selected, encode_die,
};
use l2_hot_combat_core::distance_2d;
use l2_hot_world_core::arena::{
    arena_duel_transition, arena_manager_heal_allowed, arena_prepare_timeout_fires,
    can_choose_arena_buff_mode, can_use_arena_manager, evaluate_arena_combat_isolation,
    evaluate_arena_duel_death, is_arena_buff_eligible, try_select_arena_duel, ArenaBuffInput,
    ArenaDuelAction, ArenaDuelState, ArenaInteractionInput,
};
use l2_hot_world_core::FLAG_ALIVE;
use l2_sim_clock::SimClock;
use l2_skills_core::skill_rules::{resolve_rule, SkillSemantic, StatValue};
use l2_world_data::restart::GIRAN_ARENA_RESTART;
use l2_world_data::zones::is_in_giran_arena;

use crate::data_loader::{LoadedWorldData, SkillDef};
use crate::persistence::WorldStore;

use super::effects::{
    apply_to_store, build_effect_from_semantic, next_expiry_ms,
    refresh_player_after_effect_change, serialize_effects_json,
};
use super::{
    build_char_info_packet, build_vitals_status_update,
    npc_dialog, queue_send, ConnPhase, EntitySpec, GameRuntime, OutboundCmd,
    PaperdollSlot, PlayerActorView, WorldState, PAPERDOLL_SLOTS,
};

/// Giran Arena Manager NPC template ID in `data/Npcs/Spawns/spawns.json`.
pub(super) const GIRAN_ARENA_MANAGER_SELF_ID: u32 = 8225;

/// Giran Arena spawn coordinates (both strictly inside `GIRAN_ARENA_BOUNDS`).
pub(super) const ARENA_PLAYER_SPAWN: (i32, i32, i32) = (73_000, 142_620, -3_700);
pub(super) const ARENA_OPPONENT_SPAWN: (i32, i32, i32) = (73_000, 142_900, -3_700);

/// Default arena buff duration (20 minutes).
const ARENA_BUFF_DURATION_MS: u64 = 1_200_000;

/// Ephemeral arena opponent defaults when no live bot template is chosen.
pub(super) const ARENA_OPPONENT_RADIUS: f64 = 9.0;
const ARENA_OPPONENT_HEIGHT: f64 = 23.0;
const ARENA_OPPONENT_SPEED: f64 = 120.0;
const ARENA_OPPONENT_DEFAULT_NAME: &str = "Arena Duelist";
const ARENA_OPPONENT_DEFAULT_HP: f64 = 1500.0;
const ARENA_OPPONENT_DEFAULT_MP: f64 = 500.0;
const ARENA_OPPONENT_DEFAULT_CP: f64 = 300.0;
const ARENA_OPPONENT_DEFAULT_PDEF: f64 = 150.0;
const ARENA_OPPONENT_DEFAULT_MDEF: f64 = 120.0;
const ARENA_OPPONENT_DEFAULT_EVASION: f64 = 90.0;
const ARENA_OPPONENT_DEFAULT_DEX: f64 = 30.0;

const BAD_ARENA_BUFF_STATS: &[&str] = &[
    "silentMoving",
    "stealth",
    "immobile",
    "relaxing",
    "blockAttack",
    "blockMove",
    "fakeDeath",
    "stun",
    "sleep",
    "root",
    "paralyze",
    "fear",
    "confusion",
    "mute",
    "physicalMute",
    "magicMute",
    "betray",
];

/// Player-selected automatic arena self-buff mode before entering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArenaBuffMode {
    None,
    SelfBuffs,
}

/// Active Giran Arena duel session owned by a single player.
#[derive(Debug, Clone)]
pub(super) struct ActiveArenaDuel {
    pub state: ArenaDuelState,
    pub player_id: u32,
    pub char_id: i64,
    pub opponent_id: u32,
    pub opponent_name: String,
    pub opponent_level: i32,
    pub opponent_class_id: u32,
    pub opponent_race: i32,
    pub opponent_sex: i32,
    pub opponent_max_hp: f64,
    pub opponent_max_mp: f64,
    pub opponent_max_cp: f64,
    pub opponent_cp: f64,
    pub entered_arena: bool,
    pub prepared_at_ms: u64,
    pub buff_mode: ArenaBuffMode,
    pub arena_death: bool,
    pub return_pos: Option<(i32, i32, i32, i32)>,
}

/// Returns `true` when `entity_id` is the ephemeral opponent of an active duel.
#[inline]
pub(super) fn is_arena_opponent(state: &WorldState, entity_id: u32) -> bool {
    state
        .arena_duel
        .as_ref()
        .is_some_and(|duel| duel.entered_arena && duel.opponent_id == entity_id)
}

/// Returns `true` when `entity_id` is alive and is the active ephemeral opponent.
pub(super) fn opponent_alive(state: &WorldState, entity_id: u32) -> bool {
    if !is_arena_opponent(state, entity_id) {
        return false;
    }
    state
        .hot_world
        .get_entity(entity_id)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0 && snap.hp > 0.0)
}

/// Keeps `duel.opponent_cp` in sync when an external AoE CP-damage skill hits the opponent.
pub(super) fn sync_opponent_cp(state: &mut WorldState, entity_id: u32, new_cp: f64) {
    if let Some(duel) = state.arena_duel.as_mut() {
        if duel.entered_arena && duel.opponent_id == entity_id {
            duel.opponent_cp = new_cp.clamp(0.0, duel.opponent_max_cp);
        }
    }
}

/// Returns `true` when `player_id` owns the currently active arena duel.
#[inline]
pub(super) fn is_duel_active_for_player(state: &WorldState, player_id: u32) -> bool {
    state
        .arena_duel
        .as_ref()
        .is_some_and(|duel| duel.player_id == player_id && duel.state != ArenaDuelState::None)
}

/// Returns `true` when `player_id` died inside an active arena duel.
#[inline]
pub(super) fn is_arena_death(state: &WorldState, player_id: u32) -> bool {
    state
        .arena_duel
        .as_ref()
        .is_some_and(|duel| duel.player_id == player_id && duel.arena_death)
}

/// Returns `(can_interact, suppress_consequences)` for an actor pair via
/// `l2_hot_world_core::arena::evaluate_arena_combat_isolation`.
pub(super) fn check_arena_interaction(state: &WorldState, a_id: u32, b_id: u32) -> (bool, bool) {
    let a_resolves = state.hot_world.get_entity(a_id).is_some();
    let b_resolves = state.hot_world.get_entity(b_id).is_some();
    let Some(duel) = state.arena_duel.as_ref() else {
        return evaluate_arena_combat_isolation(&ArenaInteractionInput {
            duel_active: false,
            state: ArenaDuelState::None,
            entered: false,
            a_arena_participant: false,
            b_arena_participant: false,
            a_resolves,
            b_resolves,
            a_ephemeral: false,
            b_ephemeral: false,
            a_eq_b: a_id == b_id,
        });
    };
    let a_is_participant = a_id == duel.player_id || a_id == duel.opponent_id;
    let b_is_participant = b_id == duel.player_id || b_id == duel.opponent_id;
    let a_ephemeral = a_id == duel.opponent_id;
    let b_ephemeral = b_id == duel.opponent_id;
    // Per C4Spec/PvpParty.lean, `duel_active` is the per-pair lookup
    // (`duelForActor(a) || duelForActor(b)`), never a global server freeze.
    let duel_active = a_is_participant || b_is_participant || a_ephemeral || b_ephemeral;
    evaluate_arena_combat_isolation(&ArenaInteractionInput {
        duel_active,
        state: duel.state,
        entered: duel.entered_arena,
        a_arena_participant: a_is_participant,
        b_arena_participant: b_is_participant,
        a_resolves,
        b_resolves,
        a_ephemeral,
        b_ephemeral,
        a_eq_b: a_id == b_id,
    })
}

/// `(dead, radius, x, y, z)` for combat attack requests on the ephemeral opponent.
pub(super) fn opponent_attack_target(
    state: &WorldState,
    entity_id: u32,
) -> Option<(bool, f64, f64, f64, f64)> {
    if !is_arena_opponent(state, entity_id) {
        return None;
    }
    let snap = state.hot_world.get_entity(entity_id)?;
    let dead = (snap.flags & FLAG_ALIVE) == 0 || snap.hp <= 0.0;
    Some((
        dead,
        ARENA_OPPONENT_RADIUS,
        f64::from(snap.x),
        f64::from(snap.y),
        f64::from(snap.z),
    ))
}

/// `(snapshot, dead, radius)` for approach / chained auto-attack lookups.
pub(super) fn opponent_approach_info(
    state: &WorldState,
    entity_id: u32,
) -> Option<(l2_hot_world_core::EntitySnapshot, bool, f64)> {
    if !is_arena_opponent(state, entity_id) {
        return None;
    }
    let snap = state.hot_world.get_entity(entity_id)?;
    let dead = (snap.flags & FLAG_ALIVE) == 0 || snap.hp <= 0.0;
    Some((snap, dead, ARENA_OPPONENT_RADIUS))
}

/// `(dead, head, p_def, evasion, dex)` for melee swing resolution.
pub(super) fn opponent_melee_target(
    state: &WorldState,
    entity_id: u32,
) -> Option<(bool, i32, f64, f64, f64)> {
    if !is_arena_opponent(state, entity_id) {
        return None;
    }
    let snap = state.hot_world.get_entity(entity_id)?;
    let dead = (snap.flags & FLAG_ALIVE) == 0 || snap.hp <= 0.0;
    Some((
        dead,
        0,
        ARENA_OPPONENT_DEFAULT_PDEF,
        ARENA_OPPONENT_DEFAULT_EVASION,
        ARENA_OPPONENT_DEFAULT_DEX,
    ))
}

/// `(level, m_def, p_def)` for skill damage resolution against the opponent.
pub(super) fn opponent_skill_defender(state: &WorldState, entity_id: u32) -> Option<(i32, f64, f64)> {
    let duel = state.arena_duel.as_ref()?;
    if !duel.entered_arena || duel.opponent_id != entity_id {
        return None;
    }
    Some((
        duel.opponent_level,
        ARENA_OPPONENT_DEFAULT_MDEF,
        ARENA_OPPONENT_DEFAULT_PDEF,
    ))
}

/// Handles player click (`Action`) on the ephemeral arena opponent.
pub(super) fn handle_opponent_click(
    state: &mut WorldState,
    conn_id: u64,
    target_id: u32,
    prev_target: Option<i32>,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(duel) = state.arena_duel.as_ref() else {
        return false;
    };
    if !duel.entered_arena || duel.opponent_id != target_id {
        return false;
    }
    let duel_char_id = duel.char_id;
    let opp_level = duel.opponent_level;
    let opp_cp = duel.opponent_cp;
    let opp_max_cp = duel.opponent_max_cp;
    let Some((self_char_id, self_level)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.level)))
    else {
        return true;
    };
    if self_char_id != duel_char_id {
        return true;
    }
    let Some(snap) = state.hot_world.get_entity(target_id) else {
        return true;
    };
    if prev_target == Some(target_id as i32) {
        return false; // caller routes second click to attack request
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.target_id = Some(target_id as i32);
        session.player_approach = None;
        session.skill_approach = None;
    }
    let lvl_diff = (i64::from(self_level) - i64::from(opp_level))
        .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
    let sel_pkt = encode_dest_selected(target_id as i32, lvl_diff);
    let status_pkt = build_vitals_status_update(
        target_id as i32,
        f64::from(snap.hp),
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        opp_cp,
        opp_max_cp,
    );
    queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
    queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
    true
}

/// Applies damage to the ephemeral arena opponent and handles `BotDeath`
/// (`Fighting -> Ready`, immediate revive) via `evaluate_arena_duel_death`.
#[cfg(test)]
pub(super) fn apply_damage_to_opponent(
    state: &mut WorldState,
    attacker_id: u32,
    opponent_id: u32,
    damage: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    apply_damage_to_opponent_with_pre_attack(
        state,
        attacker_id,
        opponent_id,
        damage,
        None,
        outbound,
    )
}

pub(super) fn apply_damage_to_opponent_with_pre_attack(
    state: &mut WorldState,
    attacker_id: u32,
    opponent_id: u32,
    damage: i32,
    pre_attack: Option<(u32, u32, &[u8])>,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    if damage <= 0 {
        return 0;
    }
    let (can_interact, _) = check_arena_interaction(state, attacker_id, opponent_id);
    if !can_interact {
        return 0;
    }
    let Some(snap) = state.hot_world.get_entity(opponent_id) else {
        return 0;
    };
    if (snap.flags & FLAG_ALIVE) == 0 || snap.hp <= 0.0 {
        return 0;
    }
    let Some((player_id, cp_now, max_cp)) = state.arena_duel.as_ref().and_then(|d| {
        (d.entered_arena && d.opponent_id == opponent_id)
            .then_some((d.player_id, d.opponent_cp, d.opponent_max_cp))
    }) else {
        return 0;
    };
    let dmg = f64::from(damage);
    let cp_absorbed = dmg.min(cp_now.max(0.0));
    let new_cp = (cp_now - cp_absorbed).max(0.0);
    let hp_dmg = (dmg - cp_absorbed).max(0.0);
    let old_hp = f64::from(snap.hp);
    let new_hp = (old_hp - hp_dmg).max(0.0);
    let hp_lost = (old_hp - new_hp).max(0.0).round() as i32;

    if let Some(duel) = state.arena_duel.as_mut() {
        duel.opponent_cp = new_cp;
    }
    let _ = state.hot_world.set_vitals(
        opponent_id,
        new_hp as f32,
        snap.max_hp,
        snap.mp,
        snap.max_mp,
        new_cp as f32,
        max_cp as f32,
    );
    let player_conn = state.char_to_conn.get(&i64::from(player_id)).copied();
    let status_pkt = build_vitals_status_update(
        opponent_id as i32,
        new_hp,
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        new_cp,
        max_cp,
    );
    if hp_lost > 0 || cp_absorbed > 0.0 {
        super::combat::emit_pre_attack(state, pre_attack, outbound);
    }
    if let Some(conn_id) = player_conn {
        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
    }

    if new_hp <= 0.0 {
        let outcome = evaluate_arena_duel_death(false);
        if let Some(next_state) = outcome.next_state {
            if let Some(duel) = state.arena_duel.as_mut() {
                duel.state = next_state;
            }
        }
        if let Some(conn_id) = player_conn {
            let die_pkt = encode_die(opponent_id as i32, false, false, false, false);
            queue_send(&mut state.sessions, conn_id, &die_pkt, outbound);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                if session.target_id == Some(opponent_id as i32) {
                    session.target_id = None;
                }
                if session
                    .player_approach
                    .as_ref()
                    .is_some_and(|a| a.target_id == opponent_id)
                {
                    session.player_approach = None;
                }
                if session
                    .skill_approach
                    .as_ref()
                    .is_some_and(|a| a.target_id == opponent_id)
                {
                    session.skill_approach = None;
                }
                session.combat.reset();
            }
        }
        if outcome.bot_revived {
            revive_opponent(state, outbound);
        }
    }
    hp_lost
}

/// Hooks player death into the arena duel state machine (`Fighting -> Finished`,
/// `arena_death = true`) via `evaluate_arena_duel_death(true)`.
pub(super) fn on_player_death(state: &mut WorldState, player_id: u32, attacker_id: u32) {
    let should_apply = state.arena_duel.as_ref().is_some_and(|duel| {
        duel.player_id == player_id
            && duel.opponent_id == attacker_id
            && duel.state == ArenaDuelState::Fighting
            && duel.entered_arena
    });
    if !should_apply {
        return;
    }
    let outcome = evaluate_arena_duel_death(true);
    if let (Some(duel), Some(next_state)) = (state.arena_duel.as_mut(), outcome.next_state) {
        duel.state = next_state;
        duel.arena_death = outcome.arena_death;
    }
}

/// Releases a finished arena duel when the player selects restart-to-town.
pub(super) fn release_on_restart(
    state: &mut WorldState,
    player_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(duel_state) = state
        .arena_duel
        .as_ref()
        .filter(|d| d.player_id == player_id)
        .map(|d| d.state)
    else {
        return;
    };
    let next = arena_duel_transition(duel_state, ArenaDuelAction::Release)
        .or_else(|| arena_duel_transition(duel_state, ArenaDuelAction::Leave));
    if next == Some(ArenaDuelState::None) {
        despawn_opponent_and_clear(state, outbound);
    }
}

/// Releases any arena duel owned by a disconnecting/restarting session.
pub(super) fn on_session_removed(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return;
    };
    let owns_duel = state
        .arena_duel
        .as_ref()
        .is_some_and(|duel| duel.char_id == char_id);
    if !owns_duel {
        return;
    }
    let duel_state = state.arena_duel.as_ref().map(|d| d.state).unwrap_or(ArenaDuelState::None);
    let next = arena_duel_transition(duel_state, ArenaDuelAction::Leave)
        .or_else(|| arena_duel_transition(duel_state, ArenaDuelAction::Release));
    if next == Some(ArenaDuelState::None) {
        despawn_opponent_and_clear(state, outbound);
    }
}

/// Expires prepared-but-unentered duels strictly after `ARENA_PREPARE_TIMEOUT_MS` (600_000 ms).
pub(super) fn tick_arena_duel(
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((duel_state, prepared_at_ms)) = state
        .arena_duel
        .as_ref()
        .map(|d| (d.state, d.prepared_at_ms))
    else {
        return;
    };
    let elapsed_ms = now_ms.saturating_sub(prepared_at_ms).min(i64::MAX as u64) as i64;
    if !arena_prepare_timeout_fires(duel_state, elapsed_ms) {
        return;
    }
    if arena_duel_transition(duel_state, ArenaDuelAction::Timeout) == Some(ArenaDuelState::None) {
        despawn_opponent_and_clear(state, outbound);
    }
}

/// Builds `ArenaBuffInput` from live `SkillDef` + `SkillSemantic` metadata.
pub(super) fn build_arena_buff_input(def: &SkillDef, semantic: &SkillSemantic) -> ArenaBuffInput {
    let is_toggle = semantic.operate_type.as_deref() == Some("toggle");
    let self_target = matches!(semantic.target.as_str(), "self" | "party" | "clan" | "ally")
        || semantic.source_target.as_deref() == Some("self");
    let buff_effect = semantic
        .effect
        .as_deref()
        .is_some_and(|e| !e.trim().is_empty())
        && semantic.effect_type.as_deref() == Some("buff");
    let effect_or_heal_pct =
        semantic.effect.is_some() || semantic.heal_power.is_some() || semantic.mana_power.is_some();
    let possession = semantic.stack_family.as_deref() == Some("possession");
    let dagger_focus = semantic.effect.as_deref() == Some("dagger_focus");
    let bad_stat = semantic.stats.iter().any(|(key, value)| {
        if BAD_ARENA_BUFF_STATS.contains(&key.as_str()) {
            return !matches!(value, StatValue::Bool(false));
        }
        match value {
            StatValue::Num(n) => {
                !n.is_finite() || *n < 0.0 || (key.ends_with("Mul") && *n < 1.0)
            }
            StatValue::Bool(_) | StatValue::Str(_) => false,
        }
    });
    let duration_ms = semantic
        .duration_ms
        .unwrap_or_else(|| f64::from(def.buff.max(0)) * 1000.0);
    let duration_positive = duration_ms > 0.0;
    let has_bonus = semantic.stats.iter().any(|(key, value)| match value {
        StatValue::Num(n) if n.is_finite() => {
            if key.ends_with("Mul") {
                *n > 1.0
            } else {
                *n > 0.0
            }
        }
        _ => false,
    });
    ArenaBuffInput {
        passive: def.passive,
        not_used_in_c4: semantic.not_used_in_c4,
        self_target,
        buff_effect,
        effect_or_heal_pct,
        toggle: is_toggle,
        self_effect: semantic.self_effect.is_some(),
        condition: semantic.condition.is_some(),
        possession,
        dagger_focus,
        bad_stat,
        duration_positive,
        has_bonus,
    }
}

/// Applies all eligible self-buffs from `session.known_skills` via `is_arena_buff_eligible`.
pub(super) fn apply_eligible_arena_buffs(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    let Some((char_id, known_skills)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        let mut skills: Vec<(u32, i32)> = s
            .known_skills
            .iter()
            .filter_map(|(&id, &(lvl, _))| u32::try_from(id).ok().map(|uid| (uid, lvl)))
            .collect();
        skills.sort_unstable_by_key(|&(id, _)| id);
        Some((actor.char_id, skills))
    }) else {
        return 0;
    };

    let now_ms = state.wall_clock.now_ms();
    let mut applied = 0usize;
    let mut next_seq = state.npc_world.next_effect_seq;
    for (skill_id, req_level) in known_skills {
        let Some(def) = world_data.skill_def(skill_id) else {
            continue;
        };
        let Some(level_def) = def.resolve_level_def(req_level) else {
            continue;
        };
        let semantic = resolve_rule(
            skill_id as i32,
            level_def.level,
            &def.name,
            level_def.power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );
        let input = build_arena_buff_input(def, &semantic);
        if !is_arena_buff_eligible(&input) {
            continue;
        }
        let duration_ms = semantic
            .duration_ms
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(|d| d.round() as u64)
            .or_else(|| (def.buff > 0).then(|| (def.buff as u64).saturating_mul(1000)))
            .unwrap_or(ARENA_BUFF_DURATION_MS);
        let Some(effect) = build_effect_from_semantic(
            skill_id,
            level_def.level,
            &def.name,
            duration_ms,
            &semantic,
            now_ms,
        ) else {
            continue;
        };
        let inserted = state
            .sessions
            .get_mut(&conn_id)
            .and_then(|s| apply_to_store(&mut s.effects, &mut next_seq, effect, now_ms));
        if inserted.is_some() {
            applied += 1;
        }
    }
    state.npc_world.next_effect_seq = next_seq;
    if applied > 0 {
        let effects_json = if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.next_effect_expiry_ms = next_expiry_ms(&s.effects);
            serialize_effects_json(&s.effects, now_ms)
        } else {
            return applied;
        };
        if let Ok(mut st) = store.lock() {
            let _ = st.save_character_effects(char_id, &effects_json);
        }
        refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, true, outbound,
        );
    }
    applied
}

/// Custom greeting for NPC `8225` (Giran Arena Manager) gated by `can_use_arena_manager`.
pub(super) fn on_npc_talk_arena(
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if npc_self_id != GIRAN_ARENA_MANAGER_SELF_ID {
        return false;
    }
    let Some((player_id, char_id)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.char_id as u32, a.char_id)))
    else {
        return true;
    };
    let (in_arena, distance) = manager_access_metrics(state, player_id, npc_object_id);
    if !can_use_arena_manager(in_arena, distance) {
        let html = "<html><body>Arena Manager:<br>You cannot use the Giran Arena Manager from inside the arena or from this distance.</body></html>";
        npc_dialog::send_npc_html(&mut state.sessions, conn_id, npc_object_id, html, outbound);
        return true;
    }
    let html = render_manager_html(state, char_id, None);
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

/// Handles `bypass arena <action> [args]` from the Giran Arena Manager dialog.
pub(super) fn handle_bypass_arena(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((player_id, char_id, talk_obj)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let obj = s
            .active_npc_talk
            .as_ref()
            .filter(|t| t.self_id == GIRAN_ARENA_MANAGER_SELF_ID)
            .map(|t| t.object_id);
        Some((actor.char_id as u32, actor.char_id, obj))
    }) else {
        return;
    };

    let dialog_id = talk_obj.unwrap_or(player_id);
    let action = parts.get(1).copied().unwrap_or("status");
    let now_ms = state.wall_clock.now_ms();
    let msg: Option<String> = match action {
        "select" => handle_select(state, player_id, char_id, talk_obj, parts.get(2).copied(), now_ms),
        "buff-mode" => handle_buff_mode(runtime, state, conn_id, player_id, char_id, talk_obj, parts.get(2).copied(), outbound),
        "heal" => handle_heal(state, conn_id, player_id, char_id, talk_obj, outbound),
        "enter" => handle_enter(runtime, state, conn_id, player_id, char_id, talk_obj, outbound),
        "go" => handle_go(state, char_id),
        "leave" => handle_leave(runtime, state, conn_id, player_id, char_id, outbound),
        "release" => handle_release(runtime, state, conn_id, player_id, char_id, outbound),
        _ => None,
    };

    let html = render_manager_html(state, char_id, msg.as_deref());
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, dialog_id, &html, outbound);
}

fn manager_access_metrics(state: &WorldState, player_id: u32, npc_object_id: u32) -> (bool, f64) {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return (true, f64::INFINITY);
    };
    let in_arena = is_in_giran_arena(f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
    let Some(nsnap) = state.hot_world.get_entity(npc_object_id) else {
        return (in_arena, f64::INFINITY);
    };
    let distance = distance_2d(
        f64::from(psnap.x),
        f64::from(psnap.y),
        f64::from(nsnap.x),
        f64::from(nsnap.y),
    );
    (in_arena, distance)
}

fn require_manager_access(
    state: &WorldState,
    player_id: u32,
    talk_obj: Option<u32>,
) -> Option<&'static str> {
    let Some(npc_obj) = talk_obj else {
        return Some("Speak with the Giran Arena Manager first.");
    };
    let (in_arena, distance) = manager_access_metrics(state, player_id, npc_obj);
    if !can_use_arena_manager(in_arena, distance) {
        return Some("Move closer to the Arena Manager outside the arena.");
    }
    None
}

fn handle_select(
    state: &mut WorldState,
    player_id: u32,
    char_id: i64,
    talk_obj: Option<u32>,
    bot_arg: Option<&str>,
    now_ms: u64,
) -> Option<String> {
    if let Some(msg) = require_manager_access(state, player_id, talk_obj) {
        return Some(msg.to_string());
    }
    let active_owner = state.arena_duel.as_ref().map(|d| d.char_id);
    let (_, refusal) = try_select_arena_duel(active_owner, char_id);
    if let Some(msg) = refusal {
        return Some(msg.to_string());
    }
    let Some(next_state) = arena_duel_transition(ArenaDuelState::None, ArenaDuelAction::Select)
    else {
        return Some("Cannot prepare arena duel right now.".to_string());
    };
    let opponent_id = allocate_arena_opponent_id(state);
    let requested_bot = bot_arg.and_then(|s| s.parse::<i64>().ok());
    let (name, level, class_id, race, sex, max_hp, max_mp) = requested_bot
        .and_then(|bid| super::bots::bot_arena_info(&state.sim.living, bid))
        .map(|info| {
            (
                info.name,
                info.tmpl.level,
                info.tmpl.class_id,
                info.tmpl.race,
                info.tmpl.sex,
                info.tmpl.max_hp,
                info.tmpl.max_mp,
            )
        })
        .unwrap_or_else(|| {
            let fallback_level = state
                .char_to_conn
                .get(&char_id)
                .and_then(|&cid| state.sessions.get(&cid)?.actor.as_ref().map(|a| a.level.max(1)))
                .unwrap_or(1);
            (
                ARENA_OPPONENT_DEFAULT_NAME.to_string(),
                fallback_level,
                0,
                0,
                0,
                ARENA_OPPONENT_DEFAULT_HP,
                ARENA_OPPONENT_DEFAULT_MP,
            )
        });
    state.arena_duel = Some(ActiveArenaDuel {
        state: next_state,
        player_id,
        char_id,
        opponent_id,
        opponent_name: name.clone(),
        opponent_level: level,
        opponent_class_id: class_id,
        opponent_race: race,
        opponent_sex: sex,
        opponent_max_hp: max_hp,
        opponent_max_mp: max_mp,
        opponent_max_cp: ARENA_OPPONENT_DEFAULT_CP,
        opponent_cp: ARENA_OPPONENT_DEFAULT_CP,
        entered_arena: false,
        prepared_at_ms: now_ms,
        buff_mode: ArenaBuffMode::None,
        arena_death: false,
        return_pos: None,
    });
    Some(format!("Prepared duel against {name} (Lv {level})."))
}

fn handle_buff_mode(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    char_id: i64,
    talk_obj: Option<u32>,
    mode_arg: Option<&str>,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<String> {
    if let Some(msg) = require_manager_access(state, player_id, talk_obj) {
        return Some(msg.to_string());
    }
    let Some(duel) = state.arena_duel.as_ref() else {
        return Some("No active arena duel.".to_string());
    };
    if duel.char_id != char_id || !can_choose_arena_buff_mode(duel.state, duel.entered_arena) {
        return Some("Buff mode can only be selected before entering the arena.".to_string());
    }
    let mode = match mode_arg {
        Some("none") => ArenaBuffMode::None,
        _ => ArenaBuffMode::SelfBuffs,
    };
    if let Some(duel_mut) = state.arena_duel.as_mut() {
        duel_mut.buff_mode = mode;
    }
    match mode {
        ArenaBuffMode::None => Some("Arena buff mode set to none.".to_string()),
        ArenaBuffMode::SelfBuffs => {
            let count = apply_eligible_arena_buffs(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                outbound,
            );
            Some(format!("Applied {count} eligible arena self-buff(s)."))
        }
    }
}

fn handle_heal(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    char_id: i64,
    talk_obj: Option<u32>,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<String> {
    if let Some(msg) = require_manager_access(state, player_id, talk_obj) {
        return Some(msg.to_string());
    }
    let Some(duel) = state.arena_duel.as_ref() else {
        return Some("No active arena duel.".to_string());
    };
    if duel.char_id != char_id || !arena_manager_heal_allowed(duel.state, duel.entered_arena) {
        return Some("Arena heal is only available before entering the arena.".to_string());
    }
    let Some(snap) = state.hot_world.get_entity(player_id) else {
        return None;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        return Some("You cannot be healed while dead.".to_string());
    }
    let _ = state.hot_world.set_vitals(
        player_id,
        snap.max_hp,
        snap.max_hp,
        snap.max_mp,
        snap.max_mp,
        snap.max_cp,
        snap.max_cp,
    );
    let status_pkt = build_vitals_status_update(
        player_id as i32,
        f64::from(snap.max_hp),
        f64::from(snap.max_hp),
        f64::from(snap.max_mp),
        f64::from(snap.max_mp),
        f64::from(snap.max_cp),
        f64::from(snap.max_cp),
    );
    queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
    Some("HP, MP, and CP fully restored.".to_string())
}

fn handle_enter(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    char_id: i64,
    talk_obj: Option<u32>,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<String> {
    if let Some(msg) = require_manager_access(state, player_id, talk_obj) {
        return Some(msg.to_string());
    }
    if !state
        .hot_world
        .get_entity(player_id)
        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
    {
        return Some("You cannot enter the arena while dead.".to_string());
    }
    let Some((cur_state, owner_id)) = state
        .arena_duel
        .as_ref()
        .map(|d| (d.state, d.char_id))
    else {
        return Some("No active arena duel.".to_string());
    };
    if owner_id != char_id {
        return Some("You do not own the active arena duel.".to_string());
    }
    let Some(next_state) = arena_duel_transition(cur_state, ArenaDuelAction::Enter) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return Some("Cannot enter the arena in the current state.".to_string());
    };
    let (ret_pos, head) = match (
        state.hot_world.get_entity(player_id),
        state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.head)),
    ) {
        (Some(snap), Some(head)) => (
            Some((snap.x.round() as i32, snap.y.round() as i32, snap.z.round() as i32, head)),
            head,
        ),
        _ => (None, 0),
    };
    if let Some(duel) = state.arena_duel.as_mut() {
        duel.state = next_state;
        duel.entered_arena = true;
        duel.return_pos = ret_pos;
    }
    teleport_player(
        runtime,
        state,
        conn_id,
        player_id,
        ARENA_PLAYER_SPAWN,
        head,
        outbound,
    );
    spawn_opponent_entity(state, conn_id, outbound);
    Some("Entered Giran Arena. Press Go when ready to fight!".to_string())
}

fn handle_go(state: &mut WorldState, char_id: i64) -> Option<String> {
    let Some((cur_state, owner_id)) = state
        .arena_duel
        .as_ref()
        .map(|d| (d.state, d.char_id))
    else {
        return Some("No active arena duel.".to_string());
    };
    if owner_id != char_id {
        return Some("You do not own the active arena duel.".to_string());
    }
    let Some(next_state) = arena_duel_transition(cur_state, ArenaDuelAction::Go) else {
        return Some("Cannot start the fight in the current state.".to_string());
    };
    if let Some(duel) = state.arena_duel.as_mut() {
        duel.state = next_state;
    }
    Some("Duel started! Fight!".to_string())
}

fn handle_leave(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<String> {
    let Some((cur_state, owner_id, entered, return_pos)) = state
        .arena_duel
        .as_ref()
        .map(|d| (d.state, d.char_id, d.entered_arena, d.return_pos))
    else {
        return Some("No active arena duel.".to_string());
    };
    if owner_id != char_id {
        return Some("You do not own the active arena duel.".to_string());
    }
    if arena_duel_transition(cur_state, ArenaDuelAction::Leave) != Some(ArenaDuelState::None) {
        return Some("Cannot leave in the current state.".to_string());
    }
    despawn_opponent_and_clear(state, outbound);
    if entered {
        let (rx, ry, rz, head) = return_pos.unwrap_or((
            GIRAN_ARENA_RESTART.0,
            GIRAN_ARENA_RESTART.1,
            GIRAN_ARENA_RESTART.2,
            0,
        ));
        teleport_player(runtime, state, conn_id, player_id, (rx, ry, rz), head, outbound);
    }
    Some("Left the Giran Arena duel.".to_string())
}

fn handle_release(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<String> {
    let Some((cur_state, owner_id, entered)) = state
        .arena_duel
        .as_ref()
        .map(|d| (d.state, d.char_id, d.entered_arena))
    else {
        return Some("No active arena duel.".to_string());
    };
    if owner_id != char_id {
        return Some("You do not own the active arena duel.".to_string());
    }
    if !state
        .hot_world
        .get_entity(player_id)
        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
    {
        return Some("Use Restart to Town to exit after dying in the arena.".to_string());
    }
    if arena_duel_transition(cur_state, ArenaDuelAction::Release) != Some(ArenaDuelState::None) {
        return Some("Cannot release in the current state.".to_string());
    }
    despawn_opponent_and_clear(state, outbound);
    if entered {
        teleport_player(runtime, state, conn_id, player_id, GIRAN_ARENA_RESTART, 0, outbound);
    }
    Some("Arena duel released.".to_string())
}

fn allocate_arena_opponent_id(state: &mut WorldState) -> u32 {
    for _ in 0..64 {
        let candidate = state.npc_world.allocate_id();
        if state.hot_world.get_entity(candidate).is_none()
            && !state.npc_world.npcs.contains_key(&candidate)
            && !state.char_to_conn.contains_key(&i64::from(candidate))
            && !super::bots::contains_bot_id(&state.sim.living, i64::from(candidate))
        {
            return candidate;
        }
    }
    state.npc_world.allocate_id()
}

fn build_opponent_view(duel: &ActiveArenaDuel) -> PlayerActorView {
    PlayerActorView {
        exp: 0,
        inventory_value: Default::default(),
        char_id: i64::from(duel.opponent_id),
        name: duel.opponent_name.clone(),
        title: "Arena Duelist".to_string(),
        class_id: duel.opponent_class_id as i32,
        race: duel.opponent_race,
        sex: duel.opponent_sex,
        level: duel.opponent_level,
        karma: 0,
        eval_score: 0,
        pvp_flag: 0,
        hair: 0,
        hair_color: 0,
        face: 0,
        head: 0,
        run_speed: ARENA_OPPONENT_SPEED as i32,
        walk_speed: 80,
        base_run_speed: ARENA_OPPONENT_SPEED as i32,
        base_walk_speed: 80,
        move_mult: 1.0,
        atk_spd_mult: 1.0,
        walking: false,
        moving: false,
        swim_speed: 50,
        cast_spd: 333,
        atk_spd: 300,
        radius: ARENA_OPPONENT_RADIUS,
        size: ARENA_OPPONENT_HEIGHT,
        cur_load: 0.0,
        max_load: 1000.0,
        expand_inventory_level: 0,
        clan_id: 0,
        clan_privileges: 0,
        clan_crest_id: 0,
        clan_large_crest_id: 0,
        clan_ally_id: 0,
        clan_ally_crest_id: 0,
        private_store_type: 0,
        seated: false,
        abnormal_mask: 0,
        paperdoll: [PaperdollSlot::default(); PAPERDOLL_SLOTS],
        #[cfg(feature = "bots")]
        pvp_potions: 0,
        combat: default_opponent_combat_stats(),
        hp_condition_thresholds: Vec::new(),
        hp_regen_per_s: 0.0,
        mp_regen_per_s: 0.0,
        cp_regen_per_s: 0.0,
        has_movement_conditioned_stats: false,
        weight_penalty: 0,
        gear_stats: super::stat_sources::GearCombatMultipliers::default(),
        is_noble: false,
        is_hero: false,
        mount_npc_id: 0,
        cubics: Vec::new(),
    }
}

fn default_opponent_combat_stats() -> l2_hot_combat_core::PlayerCombatStats {
    l2_hot_combat_core::PlayerCombatStats {
        p_atk: 0.0,
        p_atk_rnd: 0.0,
        m_atk: 0.0,
        p_def: ARENA_OPPONENT_DEFAULT_PDEF,
        m_def: ARENA_OPPONENT_DEFAULT_MDEF,
        accur: 90.0,
        evasion: ARENA_OPPONENT_DEFAULT_EVASION,
        crit_rate: 40.0,
        atk_spd: 300,
        cast_spd: 333,
        walk_speed: 80,
        run_speed: ARENA_OPPONENT_SPEED as i32,
        walk_speed_raw: 80.0,
        run_speed_raw: ARENA_OPPONENT_SPEED,
        swim_speed: 50,
        atk_spd_mult: 1.0,
        weapon_kind: l2_hot_combat_core::WeaponKind::Unarmed,
        attack_range: 40.0,
        reuse_delay: 0.0,
        shield_p_def: 0.0,
        shield_rate: 0.0,
        str: 40,
        crit_damage_mul: 1.0,
        crit_damage_add: 0.0,
        m_crit_rate_mul: 1.0,
        m_crit_rate_add: 0.0,
        gain_mp: 0.0,
        atk_count_max_add: 0.0,
        damage_modifiers: l2_hot_combat_core::DamageModifierStats::default(),
        absorb_dam: 0.0,
        reflect_dam: 0.0,
        gear_reflect_skill_magic: 0.0,
        gear_reflect_skill_physic: 0.0,
        men: 25,
        cancel_add: 0.0,
        dex: ARENA_OPPONENT_DEFAULT_DEX as i32,
        wit: 20,
        breath_add: 0.0,
        breath_mul: 1.0,
        fall_add: 0.0,
        fall_mul: 1.0,
        trans_dam_pct: 0.0,
        shield_def_angle: l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE,
        hit_main_target: false,
        skill_mastery: 0.0,
        skill_mastery_mul: 1.0,
        buff_vuln_mul: 1.0,
        debuff_vuln_mul: 1.0,
        cancel_vuln_mul: 1.0,
        cancel_debuff_vuln_mul: 1.0,
        atk_reuse_mul: 1.0,
    }
}

fn spawn_opponent_entity(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let Some(duel) = state.arena_duel.as_ref().cloned() else {
        return;
    };
    let _ = state.hot_world.upsert_entity(EntitySpec {
        entity_id: duel.opponent_id,
        flags: FLAG_ALIVE,
        hp: duel.opponent_max_hp as f32,
        max_hp: duel.opponent_max_hp as f32,
        mp: duel.opponent_max_mp as f32,
        max_mp: duel.opponent_max_mp as f32,
        cp: duel.opponent_max_cp as f32,
        max_cp: duel.opponent_max_cp as f32,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: ARENA_OPPONENT_SPAWN.0 as f32,
        y: ARENA_OPPONENT_SPAWN.1 as f32,
        z: ARENA_OPPONENT_SPAWN.2 as f32,
        move_speed: ARENA_OPPONENT_SPEED as f32,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    });
    if state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.pending_appear.is_some())
    {
        return;
    }
    let view = build_opponent_view(&duel);
    let char_info = build_char_info_packet(
        &view,
        ARENA_OPPONENT_SPAWN.0,
        ARENA_OPPONENT_SPAWN.1,
        ARENA_OPPONENT_SPAWN.2,
        false,
    );
    queue_send(&mut state.sessions, conn_id, &char_info, outbound);
}

/// Clears an active arena duel when its owner teleports outside Giran Arena via
/// any non-arena teleport (Gatekeeper, SoE, admin teleport, RestartPoint, etc.)
/// so no ghost opponent `CharInfo`/`StatusUpdate` is emitted on `Appearing (0x30)`.
pub(super) fn on_player_teleporting(
    state: &mut WorldState,
    char_id: i64,
    dest_x: i32,
    dest_y: i32,
    dest_z: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let should_clear = state.arena_duel.as_ref().is_some_and(|duel| {
        duel.char_id == char_id
            && duel.entered_arena
            && !is_in_giran_arena(f64::from(dest_x), f64::from(dest_y), f64::from(dest_z))
    });
    if should_clear {
        despawn_opponent_and_clear(state, outbound);
    }
}

/// Emits the active arena duel opponent's `CharInfo` (and `StatusUpdate`) once
/// the owner completes `Appearing` (`0x30`) after entering the arena.
pub(super) fn flush_pending_opponent_char_info(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(duel) = state.arena_duel.as_ref().cloned() else {
        return;
    };
    let in_arena = state.hot_world.get_entity(duel.player_id).is_some_and(|ps| {
        is_in_giran_arena(f64::from(ps.x), f64::from(ps.y), f64::from(ps.z))
    });
    if !duel.entered_arena
        || !in_arena
        || state.char_to_conn.get(&duel.char_id).copied() != Some(conn_id)
    {
        return;
    }
    let Some(snap) = state.hot_world.get_entity(duel.opponent_id) else {
        return;
    };
    let view = build_opponent_view(&duel);
    let char_info = build_char_info_packet(
        &view,
        snap.x.round() as i32,
        snap.y.round() as i32,
        snap.z.round() as i32,
        (snap.flags & FLAG_ALIVE) == 0,
    );
    let status = build_vitals_status_update(
        duel.opponent_id as i32,
        f64::from(snap.hp),
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        f64::from(snap.cp),
        f64::from(snap.max_cp),
    );
    queue_send(&mut state.sessions, conn_id, &char_info, outbound);
    queue_send(&mut state.sessions, conn_id, &status, outbound);
}

fn revive_opponent(state: &mut WorldState, outbound: &mut Vec<OutboundCmd>) {
    let Some(duel) = state.arena_duel.as_ref().cloned() else {
        return;
    };
    if let Some(duel_mut) = state.arena_duel.as_mut() {
        duel_mut.opponent_cp = duel_mut.opponent_max_cp;
    }
    let _ = state.hot_world.set_flags(duel.opponent_id, FLAG_ALIVE);
    let _ = state.hot_world.set_position(
        duel.opponent_id,
        ARENA_OPPONENT_SPAWN.0 as f32,
        ARENA_OPPONENT_SPAWN.1 as f32,
        ARENA_OPPONENT_SPAWN.2 as f32,
    );
    let _ = state.hot_world.set_vitals(
        duel.opponent_id,
        duel.opponent_max_hp as f32,
        duel.opponent_max_hp as f32,
        duel.opponent_max_mp as f32,
        duel.opponent_max_mp as f32,
        duel.opponent_max_cp as f32,
        duel.opponent_max_cp as f32,
    );
    if let Some(&conn_id) = state.char_to_conn.get(&duel.char_id) {
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.pending_appear.is_some())
        {
            return;
        }
        let view = build_opponent_view(&duel);
        let char_info = build_char_info_packet(
            &view,
            ARENA_OPPONENT_SPAWN.0,
            ARENA_OPPONENT_SPAWN.1,
            ARENA_OPPONENT_SPAWN.2,
            false,
        );
        let status = build_vitals_status_update(
            duel.opponent_id as i32,
            duel.opponent_max_hp,
            duel.opponent_max_hp,
            duel.opponent_max_mp,
            duel.opponent_max_mp,
            duel.opponent_max_cp,
            duel.opponent_max_cp,
        );
        queue_send(&mut state.sessions, conn_id, &char_info, outbound);
        queue_send(&mut state.sessions, conn_id, &status, outbound);
    }
}

fn despawn_opponent_and_clear(state: &mut WorldState, outbound: &mut Vec<OutboundCmd>) {
    let Some(duel) = state.arena_duel.take() else {
        return;
    };
    let _ = state.hot_world.remove_entity(duel.opponent_id);
    if let Some(&conn_id) = state.char_to_conn.get(&duel.char_id) {
        if duel.entered_arena {
            let del = encode_delete_ob(duel.opponent_id as i32);
            queue_send(&mut state.sessions, conn_id, &del, outbound);
        }
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if session.target_id == Some(duel.opponent_id as i32) {
                session.target_id = None;
            }
            if session
                .player_approach
                .as_ref()
                .is_some_and(|a| a.target_id == duel.opponent_id)
            {
                session.player_approach = None;
            }
            if session
                .skill_approach
                .as_ref()
                .is_some_and(|a| a.target_id == duel.opponent_id)
            {
                session.skill_approach = None;
            }
        }
    }
}

fn teleport_player(
    _runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    dest: (i32, i32, i32),
    _head: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = state.hot_world.stop_movement(player_id);
    let _ = state
        .hot_world
        .set_position(player_id, dest.0 as f32, dest.1 as f32, dest.2 as f32);
    state
        .aoi_grid
        .upsert(player_id, f64::from(dest.0), f64::from(dest.1));
    let head = state
        .sessions
        .get_mut(&conn_id)
        .map(|session| {
            session.target_id = None;
            session.player_approach = None;
            session.skill_approach = None;
            session.pickup_approach = None;
            session.combat.reset();
            session.actor.as_ref().map_or(0, |a| a.head)
        })
        .unwrap_or(0);
    super::teleport::begin_outbound_teleport(
        state,
        conn_id,
        i64::from(player_id),
        dest.0,
        dest.1,
        dest.2,
        head,
        false,
        outbound,
    );
}

fn render_manager_html(state: &WorldState, char_id: i64, notice: Option<&str>) -> String {
    let mut html = String::from("<html><body><font color=\"LEVEL\">Giran Arena Manager</font><br>");
    if let Some(msg) = notice {
        html.push_str(&format!(
            "<font color=\"FFCC66\">{}</font><br><br>",
            npc_dialog::html_esc(msg)
        ));
    }
    match state.arena_duel.as_ref() {
        None => {
            html.push_str("Arena status: <font color=\"66FF66\">Idle</font><br><br>");
            html.push_str(
                "<a action=\"bypass -h arena select\">Select Duel Opponent</a><br>",
            );
        }
        Some(duel) if duel.char_id != char_id => {
            html.push_str(&format!(
                "Arena status: <font color=\"FF6666\">Occupied</font> ({})<br>",
                duel.state.as_str()
            ));
        }
        Some(duel) => {
            html.push_str(&format!(
                "Arena status: {} vs {} (Lv {})<br><br>",
                duel.state.as_str(),
                npc_dialog::html_esc(&duel.opponent_name),
                duel.opponent_level
            ));
            match duel.state {
                ArenaDuelState::Prepared => {
                    html.push_str(
                        "<a action=\"bypass -h arena buff-mode self\">Apply Eligible Self-Buffs</a><br>",
                    );
                    html.push_str("<a action=\"bypass -h arena heal\">Restore HP/MP/CP</a><br>");
                    html.push_str("<a action=\"bypass -h arena enter\">Enter Arena</a><br>");
                    html.push_str("<a action=\"bypass -h arena leave\">Cancel Duel</a><br>");
                }
                ArenaDuelState::Ready => {
                    html.push_str("<a action=\"bypass -h arena go\">Go!</a><br>");
                    html.push_str("<a action=\"bypass -h arena leave\">Leave Arena</a><br>");
                }
                ArenaDuelState::Fighting => {
                    html.push_str("<a action=\"bypass -h arena leave\">Leave Arena</a><br>");
                }
                ArenaDuelState::Finished => {
                    html.push_str("<a action=\"bypass -h arena release\">Release Arena</a><br>");
                }
                ArenaDuelState::None => {}
            }
        }
    }
    html.push_str("</body></html>");
    html
}

#[cfg(test)]
mod tests {
    use super::super::{
        ConnSession, GameServerOptions, GroundItemWorld, NpcWorld, SessionAdmissionBook, WorldSim,
    };
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Condvar;
    use l2_c4_protocol::PacketReader;
    use l2_hot_world_core::{HotWorldEngine, MultiRateClock, DEFAULT_SPATIAL_CELL_SIZE};
    use l2_sim_clock::WallClock;
    use l2_spatial_core::SpatialGrid2D;

    static TEST_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_arena_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn test_runtime() -> (LocalTempDir, GameRuntime, u64, u32, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("arena");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store
            .ensure_account("headless_1", "test")
            .expect("create account 1");
        store
            .ensure_account("headless_2", "test")
            .expect("create account 2");
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let initial_world = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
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
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        let mut state = runtime.state.lock().unwrap();
        let manager_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: manager_id,
            flags: FLAG_ALIVE,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 73_579.0,
            y: 142_709.0,
            z: -3_768.0,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        let p1_id = add_player(&mut state, 1, 2_000_001, "headless-char-1", 73_579.0, 142_650.0, -3_768.0, manager_id);
        drop(state);
        (temp, runtime, 1, p1_id, manager_id)
    }

    fn add_player(
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        name: &str,
        x: f32,
        y: f32,
        z: f32,
        manager_id: u32,
    ) -> u32 {
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.active_npc_talk = Some(npc_dialog::ActiveNpcTalk {
            self_id: GIRAN_ARENA_MANAGER_SELF_ID,
            object_id: manager_id,
            name: "Arena Manager".to_string(),
            title: String::new(),
        });
        session.actor = Some(PlayerActorView {
            exp: 0,
            inventory_value: Default::default(),
            char_id,
            name: name.to_string(),
            title: String::new(),
            class_id: 0,
            race: 0,
            sex: 0,
            level: 40,
            karma: 0,
            eval_score: 0,
            pvp_flag: 0,
            hair: 0,
            hair_color: 0,
            face: 0,
            head: 0,
            run_speed: 120,
            walk_speed: 80,
            base_run_speed: 120,
            base_walk_speed: 80,
            move_mult: 1.0,
            atk_spd_mult: 1.0,
            walking: false,
            moving: false,
            swim_speed: 50,
            cast_spd: 333,
            atk_spd: 300,
            radius: 9.0,
            size: 23.0,
            cur_load: 0.0,
            max_load: 1000.0,
            expand_inventory_level: 0,
            clan_id: 0,
            clan_privileges: 0,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: 0,
            clan_ally_crest_id: 0,
            private_store_type: 0,
            seated: false,
            abnormal_mask: 0,
            paperdoll: [PaperdollSlot::default(); PAPERDOLL_SLOTS],
            #[cfg(feature = "bots")]
            pvp_potions: 0,
            combat: default_opponent_combat_stats(),
            hp_condition_thresholds: Vec::new(),
            hp_regen_per_s: 0.0,
            mp_regen_per_s: 0.0,
            cp_regen_per_s: 0.0,
            has_movement_conditioned_stats: false,
            weight_penalty: 0,
            gear_stats: crate::game_server::stat_sources::GearCombatMultipliers::default(),
            is_noble: false,
            is_hero: false,
            mount_npc_id: 0,
            cubics: Vec::new(),
        });
        state.sessions.insert(conn_id, session);
        state.char_to_conn.insert(char_id, conn_id);
        let entity_id = char_id as u32;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id,
            flags: FLAG_ALIVE,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
            cp: 200.0,
            max_cp: 200.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x,
            y,
            z,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        entity_id
    }

    fn decode_html(outbound: &[OutboundCmd]) -> String {
        for cmd in outbound {
            if let OutboundCmd::Send(_, frame) = cmd {
                if let Ok(body) = super::super::unframe_body(frame) {
                    if body.first() == Some(&0x0f) {
                        let mut r = PacketReader::new(body);
                        let _ = r.read_d();
                        return r.read_s().unwrap_or_default();
                    }
                }
            }
        }
        String::new()
    }

    #[test]
    fn arena_manager_distance_and_inside_arena_gates() {
        let (_temp, runtime, conn_id, p1_id, manager_id) = test_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();

        // Positive control: near manager outside arena -> opens dialog with Select link.
        assert!(on_npc_talk_arena(
            &mut state,
            conn_id,
            manager_id,
            GIRAN_ARENA_MANAGER_SELF_ID,
            &mut out
        ));
        let ok_html = decode_html(&out);
        assert!(ok_html.contains("bypass -h arena select"), "html={ok_html}");

        // Negative control 1: too far (> 250 units) -> refused.
        let _ = state.hot_world.set_position(p1_id, 73_900.0, 142_709.0, -3_768.0);
        out.clear();
        assert!(on_npc_talk_arena(
            &mut state,
            conn_id,
            manager_id,
            GIRAN_ARENA_MANAGER_SELF_ID,
            &mut out
        ));
        assert!(decode_html(&out).contains("cannot use"));

        // Negative control 2: inside arena -> refused even if close.
        let _ = state.hot_world.set_position(p1_id, 73_400.0, 142_709.0, -3_700.0);
        out.clear();
        assert!(on_npc_talk_arena(
            &mut state,
            conn_id,
            manager_id,
            GIRAN_ARENA_MANAGER_SELF_ID,
            &mut out
        ));
        assert!(decode_html(&out).contains("cannot use"));

        // Negative control 3: bypass select/heal/buff-mode/enter without active manager dialog refused.
        let _ = state.hot_world.set_position(p1_id, 73_579.0, 142_650.0, -3_768.0);
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = None;
        for action in ["select", "heal", "buff-mode", "enter"] {
            out.clear();
            handle_bypass_arena(&runtime, &mut state, conn_id, &["arena", action], &mut out);
            assert!(
                decode_html(&out).contains("Speak with the Giran Arena Manager"),
                "expected refusal without talk_obj for action={action}, got {}",
                decode_html(&out)
            );
        }
    }

    #[test]
    fn arena_single_occupancy_refusal_and_full_lifecycle() {
        let (_temp, runtime, c1, p1_id, manager_id) = test_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p2_id = add_player(
            &mut state,
            2,
            2_000_002,
            "headless-char-2",
            73_579.0,
            142_660.0,
            -3_768.0,
            manager_id,
        );
        let mut out = Vec::new();

        // Player 1 selects duel -> Prepared.
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "select"], &mut out);
        assert_eq!(state.arena_duel.as_ref().unwrap().state, ArenaDuelState::Prepared);
        let opp_id = state.arena_duel.as_ref().unwrap().opponent_id;

        // Negative control: Player 2 is refused with ARENA_OCCUPIED_REFUSAL.
        out.clear();
        handle_bypass_arena(&runtime, &mut state, 2, &["arena", "select"], &mut out);
        assert!(decode_html(&out).contains(l2_hot_world_core::arena::ARENA_OCCUPIED_REFUSAL));
        assert_eq!(state.arena_duel.as_ref().unwrap().player_id, p1_id);

        // Heal allowed in Prepared before enter.
        let _ = state.hot_world.set_vitals(p1_id, 100.0, 1000.0, 50.0, 500.0, 10.0, 200.0);
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "heal"], &mut out);
        let snap = state.hot_world.get_entity(p1_id).unwrap();
        assert_eq!(snap.hp, 1000.0);
        assert_eq!(snap.mp, 500.0);
        assert_eq!(snap.cp, 200.0);

        // Enter -> Ready, player teleported inside arena, ephemeral opponent spawned.
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "enter"], &mut out);
        assert_eq!(state.arena_duel.as_ref().unwrap().state, ArenaDuelState::Ready);
        assert!(state.arena_duel.as_ref().unwrap().entered_arena);
        let ps = state.hot_world.get_entity(p1_id).unwrap();
        assert!(is_in_giran_arena(f64::from(ps.x), f64::from(ps.y), f64::from(ps.z)));
        assert!(state.hot_world.get_entity(opp_id).is_some());

        // Negative control 1: heal & buff-mode refused while inside the arena (manager access gate).
        let _ = state.hot_world.set_vitals(p1_id, 250.0, 1000.0, 500.0, 500.0, 200.0, 200.0);
        out.clear();
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "heal"], &mut out);
        assert_eq!(state.hot_world.get_entity(p1_id).unwrap().hp, 250.0);
        assert!(decode_html(&out).contains("outside the arena"));
        out.clear();
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "buff-mode", "self"], &mut out);
        assert!(decode_html(&out).contains("outside the arena"));

        // Negative control 2: even beside the manager outside, entered_arena blocks heal & buff-mode.
        let _ = state.hot_world.set_position(p1_id, 73_579.0, 142_650.0, -3_768.0);
        out.clear();
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "heal"], &mut out);
        assert_eq!(state.hot_world.get_entity(p1_id).unwrap().hp, 250.0);
        assert!(decode_html(&out).contains("before entering"));
        out.clear();
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "buff-mode", "self"], &mut out);
        assert!(decode_html(&out).contains("before entering"));
        let _ = state.hot_world.set_position(
            p1_id,
            ARENA_PLAYER_SPAWN.0 as f32,
            ARENA_PLAYER_SPAWN.1 as f32,
            ARENA_PLAYER_SPAWN.2 as f32,
        );

        // Combat isolation before Go: Ready blocks both participant & third-party.
        assert_eq!(check_arena_interaction(&state, p1_id, opp_id), (false, true));
        assert_eq!(check_arena_interaction(&state, p2_id, p1_id), (false, false));

        // Go -> Fighting.
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "go"], &mut out);
        assert_eq!(state.arena_duel.as_ref().unwrap().state, ArenaDuelState::Fighting);
        // Positive control: participants interact with consequence suppression.
        assert_eq!(check_arena_interaction(&state, p1_id, opp_id), (true, true));
        // Negative control: third-party interference blocked.
        assert_eq!(check_arena_interaction(&state, p2_id, p1_id), (false, false));
        assert_eq!(check_arena_interaction(&state, p2_id, opp_id), (false, false));

        // BotDeath -> Ready + opponent revived at full HP/CP.
        apply_damage_to_opponent(&mut state, p1_id, opp_id, 5000, &mut out);
        assert_eq!(state.arena_duel.as_ref().unwrap().state, ArenaDuelState::Ready);
        let os = state.hot_world.get_entity(opp_id).unwrap();
        assert_eq!(os.hp, os.max_hp);
        assert!((os.flags & FLAG_ALIVE) != 0);

        // Go -> Fighting -> PlayerDeath -> Finished (arena_death = true) -> release -> None.
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "go"], &mut out);
        assert_eq!(state.arena_duel.as_ref().unwrap().state, ArenaDuelState::Fighting);
        on_player_death(&mut state, p1_id, opp_id);
        let d = state.arena_duel.as_ref().unwrap();
        assert_eq!(d.state, ArenaDuelState::Finished);
        assert!(d.arena_death);
        assert!(is_arena_death(&state, p1_id));

        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "release"], &mut out);
        assert!(state.arena_duel.is_none());
        assert!(state.hot_world.get_entity(opp_id).is_none());
    }

    #[test]
    fn arena_prepare_timeout_exact_boundary() {
        let (_temp, runtime, c1, _p1_id, _manager_id) = test_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();

        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "select"], &mut out);
        let start = state.arena_duel.as_ref().unwrap().prepared_at_ms;

        // Exact 600_000 ms stays Prepared.
        tick_arena_duel(&mut state, start + 600_000, &mut out);
        assert_eq!(
            state.arena_duel.as_ref().map(|d| d.state),
            Some(ArenaDuelState::Prepared)
        );

        // Strictly greater (600_001 ms) releases the duel.
        tick_arena_duel(&mut state, start + 600_001, &mut out);
        assert!(state.arena_duel.is_none());
    }

    #[test]
    fn arena_buff_eligibility_filters_live_skills() {
        let (_temp, runtime, c1, _p1_id, _manager_id) = test_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();

        // 77 = Attack Aura (eligible self-buff: pAtkMul 1.12)
        // 82 = Majesty (bad_stat: pEvasionRateAdd < 0)
        // 76 = Totem Spirit Bear (possession + runSpdMul < 1.0)
        // 110 = Ultimate Defense (bad_stat: immobile)
        // 355 = Focus Death (dagger_focus)
        // 141 = Weapon Mastery (passive)
        {
            let s = state.sessions.get_mut(&c1).unwrap();
            s.known_skills.insert(77, (1, false));
            s.known_skills.insert(82, (1, false));
            s.known_skills.insert(76, (1, false));
            s.known_skills.insert(110, (1, false));
            s.known_skills.insert(355, (1, false));
            s.known_skills.insert(141, (1, true));
        }

        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "select"], &mut out);
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "buff-mode", "self"], &mut out);

        let effects = &state.sessions.get(&c1).unwrap().effects;
        assert!(
            effects.iter().any(|e| e.id == 77),
            "expected Attack Aura (77) to be applied; got {:?}",
            effects.iter().map(|e| e.id).collect::<Vec<_>>()
        );
        assert!(!effects.iter().any(|e| e.id == 82));
        assert!(!effects.iter().any(|e| e.id == 76));
        assert!(!effects.iter().any(|e| e.id == 110));
        assert!(!effects.iter().any(|e| e.id == 355));
        assert!(!effects.iter().any(|e| e.id == 141));
    }

    #[test]
    fn arena_combat_isolation_unrelated_actors_passthrough() {
        let (_temp, runtime, _c1, p1_id, manager_id) = test_runtime();
        let state = runtime.state.lock().unwrap();
        assert_eq!(check_arena_interaction(&state, p1_id, manager_id), (true, false));
        assert_eq!(check_arena_interaction(&state, p1_id, p1_id), (false, false));
    }

    #[test]
    fn arena_combat_isolation_blocks_third_party_damage_and_releases_on_disconnect() {
        let (_temp, runtime, c1, p1_id, manager_id) = test_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p2_id = add_player(
            &mut state,
            2,
            2_000_002,
            "headless-char-2",
            73_000.0,
            142_640.0,
            -3_700.0,
            manager_id,
        );
        let mut out = Vec::new();

        // Unrelated actors remain free to interact across Ready, Fighting, and Finished.
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "select"], &mut out);
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "enter"], &mut out);
        let opp_id = state.arena_duel.as_ref().unwrap().opponent_id;
        assert_eq!(state.arena_duel.as_ref().unwrap().state, ArenaDuelState::Ready);
        assert_eq!(check_arena_interaction(&state, p2_id, manager_id), (true, false));

        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "go"], &mut out);
        assert_eq!(state.arena_duel.as_ref().unwrap().state, ArenaDuelState::Fighting);
        assert_eq!(check_arena_interaction(&state, p2_id, manager_id), (true, false));

        // Negative control: third-party damage against duel participant or opponent deals 0.
        let before_opp = state.hot_world.get_entity(opp_id).unwrap().hp;
        let dealt_opp = super::super::combat::apply_damage(&mut state, p2_id, opp_id, 200, 1000, &mut out);
        assert_eq!(dealt_opp, 0);
        assert_eq!(state.hot_world.get_entity(opp_id).unwrap().hp, before_opp);

        let before_p1 = state.hot_world.get_entity(p1_id).unwrap().hp;
        let dealt_p1 = super::super::combat::apply_damage(&mut state, p2_id, p1_id, 200, 1000, &mut out);
        assert_eq!(dealt_p1, 0);
        assert_eq!(state.hot_world.get_entity(p1_id).unwrap().hp, before_p1);

        // Positive control: duel participant damages ephemeral opponent normally.
        let dealt_ok = super::super::combat::apply_damage(&mut state, p1_id, opp_id, 400, 1000, &mut out);
        assert!(dealt_ok > 0, "expected positive damage dealt, got {dealt_ok}");

        // Finished state: unrelated actors still interact normally.
        on_player_death(&mut state, p1_id, opp_id);
        assert_eq!(state.arena_duel.as_ref().unwrap().state, ArenaDuelState::Finished);
        assert_eq!(check_arena_interaction(&state, p2_id, manager_id), (true, false));

        // Session removal (disconnect/restart/logout) cleanly releases the owned duel & despawns opponent.
        on_session_removed(&mut state, c1, &mut out);
        assert!(state.arena_duel.is_none());
        assert!(state.hot_world.get_entity(opp_id).is_none());
    }

    #[test]
    fn arena_death_restart_teleports_to_giran_arena_restart_and_releases() {
        let (_temp, runtime, c1, p1_id, _manager_id) = test_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();

        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "select"], &mut out);
        let before_enter_ms = state.wall_clock.now_ms();
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "enter"], &mut out);
        assert!(
            state.sessions[&c1].teleport_pending_until_ms
                >= before_enter_ms + super::super::teleport::TELEPORT_PENDING_TIMEOUT_MS,
            "arena enter must arm teleport_pending_until_ms"
        );
        let opp_id = state.arena_duel.as_ref().unwrap().opponent_id;
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "go"], &mut out);

        // Kill player in arena duel.
        let snap = state.hot_world.get_entity(p1_id).unwrap();
        let _ = state.hot_world.set_flags(p1_id, snap.flags & !FLAG_ALIVE);
        let _ = state.hot_world.set_vitals(p1_id, 0.0, snap.max_hp, snap.mp, snap.max_mp, 0.0, snap.max_cp);
        on_player_death(&mut state, p1_id, opp_id);
        assert!(is_arena_death(&state, p1_id));

        // Negative control: manual release while dead is refused so Restart to Town keeps arena_death.
        out.clear();
        handle_bypass_arena(&runtime, &mut state, c1, &["arena", "release"], &mut out);
        assert!(state.arena_duel.is_some());
        assert!(decode_html(&out).contains("Restart to Town"));

        // RestartPoint(0) routes to GIRAN_ARENA_RESTART and releases the duel.
        state.sessions.get_mut(&c1).unwrap().teleport_pending_until_ms = 0;
        let before_restart_ms = state.wall_clock.now_ms();
        runtime.on_restart_point(&mut state, c1, 0, &mut out);
        assert!(
            state.sessions[&c1].teleport_pending_until_ms
                >= before_restart_ms + super::super::teleport::TELEPORT_PENDING_TIMEOUT_MS,
            "arena RestartPoint must arm teleport_pending_until_ms"
        );
        assert!(state.arena_duel.is_none());
        assert!(state.hot_world.get_entity(opp_id).is_none());
        let after = state.hot_world.get_entity(p1_id).unwrap();
        assert_eq!(after.x.round() as i32, GIRAN_ARENA_RESTART.0);
        assert_eq!(after.y.round() as i32, GIRAN_ARENA_RESTART.1);
        assert_eq!(after.z.round() as i32, GIRAN_ARENA_RESTART.2);
        assert!((after.flags & FLAG_ALIVE) != 0);
    }
}
