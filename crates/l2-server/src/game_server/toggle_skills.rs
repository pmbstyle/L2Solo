//! C4 toggle skill lifecycle (`ToggleSkills.js`): activation/deactivation without
//! a cast, initial MP, periodic MP/HP upkeep (`EffectTicker` manaDot/healthDot),
//! Relax seated/stop-at-full-HP rules, Fake Death / Silent Move / relaxing state
//! and relogin cleanup (CharacterStatus drops toggles).

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_change_wait_type, encode_console_text, encode_revive,
    encode_speak,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};
use l2_skills_core::skill_rules::{normalize_key, resolve_rule, SkillSemantic, StatValue};

use super::*;

const CONSOLE_DEPLETED_MP: i32 = 24;
const DEFAULT_TOGGLE_INTERVAL_MS: f64 = 3000.0;

/// Per-skill toggle upkeep state. Lives beside the persisted `ActiveEffect` so
/// the effect store stays the single source of truth for stat/icon packets.
#[derive(Clone, Debug)]
pub(super) struct ToggleState {
    pub skill_id: u32,
    pub level: i32,
    pub key: String,
    pub interval_ms: u64,
    pub next_tick_ms: u64,
    pub mana_consume: f64,
    pub health_consume: f64,
    pub mana_per_level: bool,
    pub requires_seated: bool,
    pub stop_at_full_hp: bool,
    /// Read by `is_silent_moving` (NPC aggro sweep, TON14/L2Solo#427).
    pub silent_moving: bool,
    pub fake_death: bool,
    /// Read by `is_relaxing` (seated regen;
    /// https://github.com/TON14/L2Solo/issues/297).
    #[allow(dead_code)]
    pub relaxing: bool,
}

fn bool_stat(semantic: &SkillSemantic, key: &str) -> bool {
    semantic
        .stats
        .iter()
        .any(|(name, value)| name == key && matches!(value, StatValue::Bool(true)))
}

fn toggle_effect_key(semantic: &SkillSemantic, name: &str) -> String {
    semantic
        .effect
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| normalize_key(name))
}

fn toggle_is_active(session: &ConnSession, skill_id: u32, key: &str) -> bool {
    session
        .effects
        .iter()
        .any(|effect| effect.toggle && effect.id == skill_id && effect.key == key)
}

/// Whether an active toggle effect carrying `flag` is on the actor.
fn active_toggle_flag(session: &ConnSession, flag: fn(&ToggleState) -> bool) -> bool {
    session.toggle_states.iter().any(|entry| {
        flag(entry)
            && session
                .effects
                .iter()
                .any(|effect| effect.toggle && effect.id == entry.skill_id)
    })
}

/// `Fake Death` state (`EffectRestrictions.canMove/canAttack/canCast`).
pub(super) fn is_fake_dead(session: &ConnSession) -> bool {
    active_toggle_flag(session, |entry| entry.fake_death)
}

/// `Silent Move` / `Rest of Chameleon` stealth state (`NpcAggro`,
/// TON14/L2Solo#427 aggro sweep).
pub(super) fn is_silent_moving(session: &ConnSession) -> bool {
    active_toggle_flag(session, |entry| entry.silent_moving)
}

/// `Relax` / `Rest of Chameleon` resting state (seated regen;
/// https://github.com/TON14/L2Solo/issues/297).
#[allow(dead_code)]
pub(super) fn is_relaxing(session: &ConnSession) -> bool {
    active_toggle_flag(session, |entry| entry.relaxing)
}

/// Shared attack / movement gate: rejects an action while the actor is fake-dead.
pub(super) fn reject_fake_dead_action(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let fake_dead = state.sessions.get(&conn_id).is_some_and(is_fake_dead);
    if !fake_dead {
        return false;
    }
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    true
}

fn reject_action(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
}

fn broadcast_wait_type(
    state: &mut WorldState,
    conn_id: u64,
    wait_type: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, x, y, z)) = state.sessions.get(&conn_id).and_then(|session| {
        let actor = session.actor.as_ref()?;
        let snap = state.hot_world.get_entity(actor.char_id as u32)?;
        Some((
            actor.char_id,
            f64_to_i32(f64::from(snap.x)),
            f64_to_i32(f64::from(snap.y)),
            f64_to_i32(f64::from(snap.z)),
        ))
    }) else {
        return;
    };
    let pkt = encode_change_wait_type(char_id as i32, wait_type, x, y, z);
    broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
}

/// `ToggleSkills.startFakeDeath`: drop the current action, stop movement and
/// broadcast `ChangeWaitType 2`.
fn start_fake_death(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.combat.active_cast = None;
        session.combat.clear_pending_hits();
        session.combat.swing_end_ms = 0;
        session.combat.in_stance = false;
    }
    super::combat::cancel_player_attack_and_approach(state, conn_id);
    let info = state.sessions.get(&conn_id).and_then(|session| {
        let actor = session.actor.as_ref()?;
        let snap = state.hot_world.get_entity(actor.char_id as u32)?;
        Some((
            actor.char_id as u32,
            actor.head,
            (snap.flags & FLAG_MOVING) != 0,
            f64_to_i32(f64::from(snap.x)),
            f64_to_i32(f64::from(snap.y)),
            f64_to_i32(f64::from(snap.z)),
        ))
    });
    let mut player_id = None;
    if let Some((id, head, moving, x, y, z)) = info {
        player_id = Some(id);
        let _ = state.hot_world.stop_movement(id);
        if moving {
            let stop = encode_stop_move(id as i32, x, y, z, head);
            broadcast_to_player_and_viewers(state, conn_id, &stop, outbound);
        }
    }
    // ToggleSkills.startFakeDeath aborts every NPC fighting the actor
    // (`abortCombatState({ preserveAggro: true })`); Rust NPCs keep no hate
    // list yet, so ending the fight preserves any future re-engagement.
    if let Some(id) = player_id {
        super::combat::end_npc_fights_targeting(state, id, outbound);
    }
    broadcast_wait_type(state, conn_id, 2, outbound);
}

/// `ToggleSkills.stopFakeDeath`: `ChangeWaitType 3` + `Revive`.
fn stop_fake_death(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    broadcast_wait_type(state, conn_id, 3, outbound);
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref().map(|actor| actor.char_id))
    else {
        return;
    };
    let revive = encode_revive(char_id as i32);
    broadcast_to_player_and_viewers(state, conn_id, &revive, outbound);
}

/// Reconstructs `session.toggle_states` from restored toggle effects on login
/// so persistent toggles keep draining MP/HP and preserving stat modifiers.
pub(super) fn rebuild_toggle_states_from_effects(
    world_data: &LoadedWorldData,
    session: &mut ConnSession,
    now_ms: u64,
) {
    session.toggle_states.clear();
    for eff in &session.effects {
        if !eff.toggle {
            continue;
        }
        let Some(def) = world_data.skill_def(eff.id) else {
            continue;
        };
        let Some(level_def) = def
            .resolve_level_def(eff.level)
            .or_else(|| def.level_defs.iter().max_by_key(|lv| lv.level))
        else {
            continue;
        };
        let semantic = resolve_rule(
            eff.id as i32,
            level_def.level,
            &def.name,
            level_def.power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );
        let interval_ms = semantic
            .toggle_interval_ms
            .filter(|v| v.is_finite())
            .unwrap_or(DEFAULT_TOGGLE_INTERVAL_MS)
            .max(1.0)
            .round() as u64;
        let relaxing = bool_stat(&semantic, "relaxing");
        session.toggle_states.push(ToggleState {
            skill_id: eff.id,
            level: eff.level.max(1),
            key: eff.key.clone(),
            interval_ms,
            next_tick_ms: now_ms.saturating_add(interval_ms),
            mana_consume: semantic.toggle_mp_consume.unwrap_or(0.0).max(0.0),
            health_consume: semantic.toggle_hp_consume.unwrap_or(0.0).max(0.0),
            mana_per_level: semantic.toggle_mp_per_level,
            requires_seated: relaxing,
            stop_at_full_hp: semantic.stop_at_full_hp,
            silent_moving: bool_stat(&semantic, "silentMoving"),
            fake_death: bool_stat(&semantic, "fakeDeath"),
            relaxing,
        });
    }
}

/// Drops toggle states whose effect left the store outside the toggle path
/// (death, dispel, displacement), sending Fake Death stop packets when needed.
fn reconcile_toggle_states(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let fake_death_ended = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        let mut ended = false;
        let mut kept = Vec::with_capacity(session.toggle_states.len());
        for entry in session.toggle_states.drain(..) {
            let still_active = session
                .effects
                .iter()
                .any(|effect| effect.toggle && effect.id == entry.skill_id && effect.key == entry.key);
            if still_active {
                kept.push(entry);
            } else if entry.fake_death {
                ended = true;
            }
        }
        session.toggle_states = kept;
        ended
    };
    if fake_death_ended {
        stop_fake_death(state, conn_id, outbound);
    }
}

/// `ToggleSkills.syncEquipment`: after an equipment/stat refresh, switches off any
/// active toggle whose weapon/shield requirement no longer holds (e.g. Fist Fury
/// after the DualFist is swapped out, Shield Fortress after the shield is removed).
/// JS sends refresh packets only here (no `ActionFailed`).
pub(super) fn sync_toggle_equipment(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let (invalid, fake_death_ended) = {
        let Some(session) = state.sessions.get(&conn_id) else {
            return;
        };
        if session.toggle_states.is_empty() {
            return;
        }
        let Some(actor) = session.actor.as_ref() else {
            return;
        };
        let mut invalid = Vec::new();
        let mut fake_death_ended = false;
        for entry in &session.toggle_states {
            let Some(def) = world_data.skill_def(entry.skill_id) else {
                continue;
            };
            let Some(level_def) = def
                .resolve_level_def(entry.level)
                .or_else(|| def.level_defs.iter().max_by_key(|level| level.level))
            else {
                continue;
            };
            let semantic = resolve_rule(
                entry.skill_id as i32,
                level_def.level,
                &def.name,
                level_def.power,
                f64::from(def.buff),
                def.spell,
                f64::from(def.distance),
            );
            if !super::skill_requirements::toggle_requirements_met(world_data, actor, &semantic) {
                if entry.fake_death {
                    fake_death_ended = true;
                }
                invalid.push(entry.skill_id);
            }
        }
        (invalid, fake_death_ended)
    };
    if invalid.is_empty() {
        return;
    }
    let now_ms = state.wall_clock.now_ms();
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session
            .effects
            .retain(|effect| !(effect.toggle && invalid.contains(&effect.id)));
        session
            .toggle_states
            .retain(|entry| !invalid.contains(&entry.skill_id));
        session.next_effect_expiry_ms = super::effects::next_expiry_ms(&session.effects);
    }
    if fake_death_ended {
        stop_fake_death(state, conn_id, outbound);
    }
    super::effects::refresh_player_after_effect_change(
        world_data, store, state, conn_id, now_ms, true, outbound,
    );
}

/// `ToggleSkills.handleRequest`: re-cast turns an active toggle off; otherwise it
/// activates. Returns `true` for every toggle-skill request and for any action
/// blocked while Fake Death is active.
pub(super) fn handle_toggle_request(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let (player_id, alive, resolved) = {
        let Some(session) = state
            .sessions
            .get(&conn_id)
            .filter(|session| session.phase == ConnPhase::InWorld)
        else {
            return false;
        };
        let Some(actor) = session.actor.as_ref() else {
            return false;
        };
        let player_id = actor.char_id as u32;
        let alive = state
            .hot_world
            .get_entity(player_id)
            .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
        let resolved = super::skills::resolve_known_skill(world_data, session, skill_id);
        (player_id, alive, resolved)
    };
    if !alive {
        // The normal SkillUse flow sends ActionFailed for a dead actor.
        return false;
    }
    let Some((skill_level, def, _, semantic)) = resolved else {
        return false;
    };
    if semantic.operate_type.as_deref() != Some("toggle") {
        return reject_fake_dead_action(state, conn_id, outbound);
    }
    let skill_u32 = skill_id as u32;
    let key = toggle_effect_key(&semantic, &def.name);
    let active = state
        .sessions
        .get(&conn_id)
        .is_some_and(|session| toggle_is_active(session, skill_u32, &key));
    if active {
        deactivate_toggle(world_data, store, state, conn_id, skill_u32, &key, outbound);
        return true;
    }
    // Wyvern riders may deactivate an already-active toggle above, but cannot
    // activate any new toggle mid-flight.
    if state
        .sessions
        .get(&conn_id)
        .is_some_and(|session| session.mount_npc_id == l2_siege_core::rules::WYVERN_NPC_ID)
    {
        let reject_pkt = encode_speak(
            player_id as i32,
            0,
            "",
            "Skills cannot be used while riding a wyvern.",
        );
        queue_send(&mut state.sessions, conn_id, &reject_pkt, outbound);
        reject_action(state, conn_id, outbound);
        return true;
    }
    // A disabled toggle (notably Fake Death) can only be switched off; other
    // toggles wait until the actor is restored.
    if state.sessions.get(&conn_id).is_some_and(is_fake_dead) {
        reject_action(state, conn_id, outbound);
        return true;
    }
    // C4 SkillRequest runs EffectRestrictions.canCast before ToggleSkills
    // activates a toggle: control, silence and magic mute block activation; an
    // active toggle above can still be switched off. Toggles are not physical
    // attack skills, so physicalMute does not block them (JS canCast parity).
    let blocked = state.sessions.get(&conn_id).is_some_and(|session| {
        let imp = super::effects::player_impairments(session, state.wall_clock.now_ms());
        imp.disabled || imp.silenced || imp.magic_muted
    });
    if blocked {
        reject_action(state, conn_id, outbound);
        return true;
    }
    activate_toggle(
        world_data,
        store,
        state,
        conn_id,
        player_id,
        skill_u32,
        skill_level,
        &def.name,
        &semantic,
        &key,
        outbound,
    );
    true
}

#[allow(clippy::too_many_arguments)]
fn activate_toggle(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    skill_id: u32,
    skill_level: i32,
    name: &str,
    semantic: &SkillSemantic,
    key: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let Some((snap, seated, busy, requirements_ok)) = state.sessions.get(&conn_id).and_then(|session| {
        let actor = session.actor.as_ref()?;
        let snap = state.hot_world.get_entity(player_id)?;
        let requirements_ok =
            super::skill_requirements::toggle_requirements_met(world_data, actor, semantic);
        let busy = (snap.flags & FLAG_MOVING) != 0
            || session.combat.active_cast.is_some()
            || session.combat.swing_end_ms > now_ms
            || session.skill_approach.is_some();
        Some((snap, actor.seated, busy, requirements_ok))
    }) else {
        return;
    };

    // ToggleSkills.matchesRequirements: weapon mask + shield only.
    if !requirements_ok {
        reject_action(state, conn_id, outbound);
        return;
    }
    if semantic.stop_at_full_hp && f64::from(snap.hp) >= f64::from(snap.max_hp) {
        reject_action(state, conn_id, outbound);
        return;
    }
    let relaxing = bool_stat(semantic, "relaxing");
    if relaxing && !seated {
        // A relaxing skill sits the body; refused while a cast or movement plays.
        if busy {
            reject_action(state, conn_id, outbound);
            return;
        }
        super::private_store::set_posture(state, conn_id, true, outbound);
    }
    let initial_mp = semantic.mp_initial_consume.unwrap_or(0.0).max(0.0);
    let current_mp = f64::from(snap.mp);
    if initial_mp > 0.0 && current_mp < initial_mp {
        let msg = encode_console_text(CONSOLE_DEPLETED_MP, &[]);
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        reject_action(state, conn_id, outbound);
        return;
    }
    // Shared effect builder: a toggle has no expiry and keeps its bool stats
    // (fakeDeath / silentMoving / relaxing) for the effect store.
    let Some(effect) =
        super::effects::build_effect_from_semantic(skill_id, skill_level, name, 0, semantic, now_ms)
    else {
        reject_action(state, conn_id, outbound);
        return;
    };
    let mut next_seq = state.npc_world.next_effect_seq;
    let removed = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        super::effects::apply_to_store(&mut session.effects, &mut next_seq, effect, now_ms)
    };
    state.npc_world.next_effect_seq = next_seq;
    if removed.is_none() {
        reject_action(state, conn_id, outbound);
        return;
    }
    if initial_mp > 0.0 {
        let new_mp = (current_mp - initial_mp).max(0.0) as f32;
        let _ = state.hot_world.set_vitals(
            player_id,
            snap.hp,
            snap.max_hp,
            new_mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
    }
    let interval_ms = semantic
        .toggle_interval_ms
        .unwrap_or(DEFAULT_TOGGLE_INTERVAL_MS)
        .max(1.0)
        .round() as u64;
    let entry = ToggleState {
        skill_id,
        level: skill_level.max(1),
        key: key.to_string(),
        interval_ms,
        next_tick_ms: now_ms.saturating_add(interval_ms),
        mana_consume: semantic.toggle_mp_consume.unwrap_or(0.0).max(0.0),
        health_consume: semantic.toggle_hp_consume.unwrap_or(0.0).max(0.0),
        mana_per_level: semantic.toggle_mp_per_level,
        requires_seated: relaxing,
        stop_at_full_hp: semantic.stop_at_full_hp,
        silent_moving: bool_stat(semantic, "silentMoving"),
        fake_death: bool_stat(semantic, "fakeDeath"),
        relaxing,
    };
    let fake_death = entry.fake_death;
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.toggle_states.push(entry);
        session.next_effect_expiry_ms = super::effects::next_expiry_ms(&session.effects);
    }
    // A displaced toggle (same stack family) loses its state; Fake Death starts
    // after the effect is in the store.
    reconcile_toggle_states(state, conn_id, outbound);
    if fake_death {
        start_fake_death(state, conn_id, outbound);
    }
    super::effects::refresh_player_after_effect_change(
        world_data, store, state, conn_id, now_ms, true, outbound,
    );
}

fn deactivate_toggle(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    key: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let fake_death_ended = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        let had_fake_death = session
            .toggle_states
            .iter()
            .any(|entry| entry.skill_id == skill_id && entry.fake_death);
        session
            .effects
            .retain(|effect| !(effect.toggle && effect.id == skill_id && effect.key == key));
        session.toggle_states.retain(|entry| entry.skill_id != skill_id);
        session.next_effect_expiry_ms = super::effects::next_expiry_ms(&session.effects);
        had_fake_death
    };
    if fake_death_ended {
        stop_fake_death(state, conn_id, outbound);
    }
    super::effects::refresh_player_after_effect_change(
        world_data, store, state, conn_id, now_ms, true, outbound,
    );
    // ToggleSkills.deactivate reports the off switch with ActionFailed.
    reject_action(state, conn_id, outbound);
}

/// Per-tick toggle upkeep: reconcile states, drain MP/HP, auto-off when the
/// upkeep cannot be paid or a seated/full-HP condition no longer holds.
pub(super) fn tick_toggle_state(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let conns: Vec<u64> = state.sessions.keys().copied().collect();
    for &conn_id in &conns {
        let Some(session) = state.sessions.get(&conn_id) else {
            continue;
        };
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let alive = session
            .actor
            .as_ref()
            .and_then(|actor| state.hot_world.get_entity(actor.char_id as u32))
            .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
        if !alive {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.toggle_states.clear();
            }
            continue;
        }
        reconcile_toggle_states(state, conn_id, outbound);
    }
    for &conn_id in &conns {
        loop {
            let due = state
                .sessions
                .get(&conn_id)
                .filter(|session| session.phase == ConnPhase::InWorld)
                .and_then(|session| {
                    session
                        .toggle_states
                        .iter()
                        .filter(|entry| entry.next_tick_ms <= now_ms)
                        .min_by_key(|entry| entry.next_tick_ms)
                        .cloned()
                });
            let Some(entry) = due else {
                break;
            };
            process_toggle_tick(world_data, store, state, conn_id, &entry, now_ms, outbound);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_toggle_tick(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    entry: &ToggleState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((alive, seated, char_level, hp, max_hp, mp, max_mp, cp, max_cp)) =
        state.sessions.get(&conn_id).and_then(|session| {
            let actor = session.actor.as_ref()?;
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            Some((
                (snap.flags & FLAG_ALIVE) != 0,
                actor.seated,
                actor.level,
                f64::from(snap.hp),
                f64::from(snap.max_hp),
                f64::from(snap.mp),
                f64::from(snap.max_mp),
                f64::from(snap.cp),
                f64::from(snap.max_cp),
            ))
        })
    else {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.toggle_states.retain(|state| state.skill_id != entry.skill_id);
        }
        return;
    };
    if !alive {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.toggle_states.retain(|state| state.skill_id != entry.skill_id);
        }
        return;
    }
    let mp_amount = l2_c4_rules_core::toggle_mp_drain(
        char_level,
        entry.mana_consume,
        entry.mana_per_level,
        entry.interval_ms as f64,
    );
    let hp_amount = entry.health_consume.max(0.0);
    let stop = l2_c4_rules_core::should_stop_toggle(
        entry.requires_seated,
        seated,
        hp,
        max_hp,
        mp,
        mp_amount,
        hp_amount,
        entry.stop_at_full_hp,
    );
    if stop {
        let fake_death = entry.fake_death;
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session
                .effects
                .retain(|effect| !(effect.toggle && effect.id == entry.skill_id));
            session.toggle_states.retain(|state| state.skill_id != entry.skill_id);
            session.next_effect_expiry_ms = super::effects::next_expiry_ms(&session.effects);
        }
        if fake_death {
            stop_fake_death(state, conn_id, outbound);
        }
        super::effects::refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, true, outbound,
        );
        return;
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if let Some(state_entry) = session
            .toggle_states
            .iter_mut()
            .find(|state| state.skill_id == entry.skill_id)
        {
            state_entry.next_tick_ms = now_ms.saturating_add(entry.interval_ms);
        }
    }
    let new_mp = if mp_amount > 0.0 {
        (mp - mp_amount).max(0.0)
    } else {
        mp
    };
    let new_hp = if hp_amount > 0.0 {
        (hp - hp_amount).max(1.0)
    } else {
        hp
    };
    let changed = (new_mp - mp).abs() > 1e-9 || (new_hp - hp).abs() > 1e-9;
    if !changed {
        return;
    }
    let Some(player_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref().map(|actor| actor.char_id as u32))
    else {
        return;
    };
    let _ = state.hot_world.set_vitals(
        player_id,
        new_hp as f32,
        max_hp as f32,
        new_mp as f32,
        max_mp as f32,
        cp as f32,
        max_cp as f32,
    );
    // EffectTicker.applyManaDamage/applyHealthDot send only StatusUpdate.
    let status = build_vitals_status_update(
        player_id as i32,
        new_hp,
        max_hp,
        new_mp,
        max_mp,
        cp,
        max_cp,
    );
    queue_send(&mut state.sessions, conn_id, &status, outbound);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chameleon_rest_296_rules_require_seated_and_silent_moving() {
        let sem = resolve_rule(296, 1, "Rest of Chameleon", 0.0, 0.0, false, 0.0);
        assert_eq!(sem.operate_type.as_deref(), Some("toggle"));
        assert!(bool_stat(&sem, "relaxing"), "skill 296 must require seated posture");
        assert!(bool_stat(&sem, "silentMoving"), "skill 296 must grant silentMoving (p_avoid_agro)");
        assert!(sem.toggle_mp_consume.unwrap_or(0.0) > 0.0);
        assert!(
            l2_c4_rules_core::should_stop_toggle(true, false, 100.0, 100.0, 100.0, 2.0, 0.0, false),
            "chameleon rest must stop when standing up"
        );
        assert!(
            !l2_c4_rules_core::should_stop_toggle(true, true, 100.0, 100.0, 100.0, 2.0, 0.0, false),
            "chameleon rest must keep running while seated with MP"
        );
        assert!(
            l2_c4_rules_core::should_stop_toggle(true, true, 100.0, 100.0, 1.0, 2.0, 0.0, false),
            "chameleon rest must stop when MP is insufficient"
        );
    }
}
