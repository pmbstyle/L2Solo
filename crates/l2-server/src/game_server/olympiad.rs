//! C4 Noblesse grant/status, Grand Olympiad competition, and Hero lifecycle
//! runtime (`noblesse.grant_and_status`, `olympiad.competition`,
//! `olympiad.hero_selection_and_status`).
//!
//! All eligibility, window, point-transfer, exchange, standby-bonus, Hero
//! selection, Hero status lifecycle, weapon-flag, and season-reset rules
//! delegate directly to `l2_siege_core::olympiad` as the single source of truth.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_ex_olympiad_match_end,
    encode_ex_olympiad_mode, encode_ex_olympiad_spelled_info, encode_ex_olympiad_user_info,
    encode_observation_mode, encode_observation_return, encode_revive,
    encode_teleport_to_location,
    ConsoleParam,
};
use l2_hot_world_core::FLAG_ALIVE;
use l2_sim_clock::SimClock;
use l2_quest_core::third_profession::by_third_class;
use l2_siege_core::olympiad::{
    hero_weapon_item_flags, noblesse_available_on_class, olympiad_eligible,
    olympiad_point_exchange, olympiad_window_open, NoblesseParams, OlympiadEntry, OlympiadParams,
    NOBLESSE_SKILL_IDS,
};

use crate::data_loader::LoadedWorldData;
use crate::persistence::{NewSkillSpec, OlympiadCycleSettlement, WorldStore};

use super::effects::{clear_effects_preserving_henna, collect_packet_effect_triples, refresh_player_after_effect_change};
use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::send_npc_html;
use super::packets::inventory_limit;
use super::skills_list::build_skills_list_packet;
use super::{
    broadcast_to_player_and_viewers, build_vitals_status_update, queue_send, refresh_all_aoi,
    ConnPhase, GameRuntime, OutboundCmd, WorldState,
};

/// C4 Grand Olympiad Manager NPC template ID (`data/Npcs/c4_goddard_rune.json`).
pub(super) const GRAND_OLYMPIAD_MANAGER_NPC_ID: u32 = 8688;
/// C4 Monument of Heroes NPC template ID (`data/Npcs/c4_goddard_rune.json`).
pub(super) const MONUMENT_OF_HEROES_NPC_ID: u32 = 8690;

/// C4 Noblesse Gate Pass item ID and display name.
pub(super) const NOBLESSE_GATE_PASS_ITEM_ID: u32 = 6651;
pub(super) const NOBLESSE_GATE_PASS_NAME: &str = "Noblesse Gate Pass";
pub(super) const NOBLESSE_GATE_PASS_UNIT_WEIGHT: f64 = 0.0;

/// Maximum 3D interaction distance to Grand Olympiad Manager / Monument of Heroes.
pub(super) const OLYMPIAD_NPC_TALK_RANGE: f64 = 250.0;

/// Default Olympiad point-transfer divisor (`min(w, l) / 3`).
pub(super) const OLYMPIAD_DEFAULT_DIVISOR: i64 = 3;

const SYSMSG_S1_S2: i32 = 614;
const OLYMPIAD_CYCLE_DURATION_MS: i64 = 30 * 86_400 * 1_000;
const NOBLESSE_PATH_QUEST_ID: i32 = 247;

/// The 11 C4 Hero weapons (`6611..=6621`), matching `l2_items_core::equipment_skills_data`.
pub(super) const OLYMPIAD_HERO_WEAPONS: &[(i64, &str)] = &[
    (6611, "Infinity Blade"),
    (6612, "Infinity Cleaver"),
    (6613, "Infinity Axe"),
    (6614, "Infinity Rod"),
    (6615, "Infinity Crusher"),
    (6616, "Infinity Scepter"),
    (6617, "Infinity Stinger"),
    (6618, "Infinity Fang"),
    (6619, "Infinity Bow"),
    (6620, "Infinity Wing"),
    (6621, "Infinity Spear"),
];

/// Olympiad stadium `(ax, ay, az, bx, by, bz)` spawn coordinate pairs.
pub(super) const OLYMPIAD_STADIUMS: &[(i32, i32, i32, i32, i32, i32)] = &[
    (-20_814, -21_189, -3_030, -20_814, -21_689, -3_030),
    (-120_324, -225_077, -3_331, -120_324, -225_577, -3_331),
    (-102_495, -209_023, -3_331, -102_495, -209_523, -3_331),
    (-120_156, -207_378, -3_331, -120_156, -207_878, -3_331),
];

/// Returns the canonical display name for a C4 Hero weapon ID (`6611..=6621`).
pub(super) fn hero_weapon_name(item_id: i64) -> Option<&'static str> {
    OLYMPIAD_HERO_WEAPONS
        .iter()
        .find(|&&(id, _)| id == item_id)
        .map(|&(_, name)| name)
}

/// Returns `true` when `self_id` is a C4 Hero weapon (`6611..=6621`) with trade blocked.
#[inline]
pub(super) fn is_hero_weapon_untradeable(self_id: u32) -> bool {
    hero_weapon_item_flags(i64::from(self_id)).is_some_and(|f| f.trade == 0)
}

/// Returns `true` when `self_id` is a C4 Hero weapon (`6611..=6621`) with drop blocked.
#[inline]
pub(super) fn is_hero_weapon_undroppable(self_id: u32) -> bool {
    hero_weapon_item_flags(i64::from(self_id)).is_some_and(|f| f.drop == 0)
}

/// Returns `true` when `self_id` is a C4 Hero weapon (`6611..=6621`) with destruction blocked.
#[inline]
pub(super) fn is_hero_weapon_indestructible(self_id: u32) -> bool {
    hero_weapon_item_flags(i64::from(self_id)).is_some_and(|f| f.destruct == 0)
}

/// Returns `true` when `self_id` is a C4 Hero weapon (`6611..=6621`) with enchanting blocked.
#[inline]
pub(super) fn is_hero_weapon_unenchantable(self_id: u32) -> bool {
    hero_weapon_item_flags(i64::from(self_id)).is_some_and(|f| f.enchant == 0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OlympiadMatchPhase {
    Prep,
    Fighting,
}

#[derive(Clone, Debug)]
pub(super) struct OlympiadMatch {
    pub id: u64,
    pub cycle: i64,
    pub fight_type: &'static str,
    pub stadium_idx: usize,
    pub char_a_id: i64,
    pub char_b_id: i64,
    pub return_a: (i32, i32, i32, i32),
    pub return_b: (i32, i32, i32, i32),
    pub damage_a: f64,
    pub damage_b: f64,
    pub started_at_ms: u64,
    pub started_epoch_ms: i64,
    pub phase: OlympiadMatchPhase,
    pub defeated_char_id: Option<i64>,
    pub disconnected_char_id: Option<i64>,
    pub last_countdown_sec: Option<i64>,
    pub hud_dirty: bool,
}

#[derive(Clone, Debug)]
pub(super) struct OlympiadSpectator {
    pub char_id: i64,
    pub match_id: u64,
    pub return_pos: (i32, i32, i32, i32),
}

/// Runtime Grand Olympiad & Hero cache stored in `WorldSim`.
#[derive(Clone, Debug)]
pub(super) struct OlympiadState {
    pub classed_queue: Vec<(i64, i32)>,
    pub non_classed_queue: Vec<i64>,
    pub matches: Vec<OlympiadMatch>,
    pub spectators: Vec<OlympiadSpectator>,
    pub next_match_id: u64,
    /// Active Hero aura cache (`heroes.abilities_active == true`).
    pub active_heroes: HashSet<i64>,
    /// Noblesse status cache (`olympiad_nobles.is_noblesse == true`).
    pub noblesse_chars: HashSet<i64>,
    /// Hero standby Gate Pass promotion toggle.
    pub promotion_enabled: bool,
    /// Optional minute-of-day override for deterministic scheduling/tests.
    pub window_minute_override: Option<i64>,
    /// Olympiad point-transfer divisor (`min(w, l) / divisor`).
    pub divisor: i64,
    /// Optional params override (defaults to `OlympiadParams::default()`).
    pub params: OlympiadParams,
    /// Optional Noblesse grant params override.
    pub noblesse_params: NoblesseParams,
    /// Whether SQLite hero/noblesse caches and cycle deadline have been hydrated.
    pub caches_hydrated: bool,
    /// Cached epoch ms at which the active monthly Olympiad cycle rolls over.
    pub cycle_end_ms: Option<i64>,
}

impl Default for OlympiadState {
    fn default() -> Self {
        Self {
            classed_queue: Vec::new(),
            non_classed_queue: Vec::new(),
            matches: Vec::new(),
            spectators: Vec::new(),
            next_match_id: 1,
            active_heroes: HashSet::new(),
            noblesse_chars: HashSet::new(),
            promotion_enabled: false,
            window_minute_override: None,
            divisor: OLYMPIAD_DEFAULT_DIVISOR,
            params: OlympiadParams::default(),
            noblesse_params: NoblesseParams::default(),
            caches_hydrated: false,
            cycle_end_ms: None,
        }
    }
}

/// Returns current UTC minute-of-day in `[0, 1440)`.
fn current_minute_of_day(state: &WorldState) -> i64 {
    if let Some(m) = state.sim.olympiad.window_minute_override {
        return m;
    }
    let epoch_secs = (state.epoch_now_ms() / 1000).rem_euclid(86_400);
    epoch_secs / 60
}

#[inline]
pub(super) fn is_window_open(state: &WorldState) -> bool {
    olympiad_window_open(
        current_minute_of_day(state),
        state.sim.config.olympiad.window_start_hour,
        state.sim.config.olympiad.window_end_hour,
    )
}

#[inline]
pub(super) fn is_active_hero(state: &WorldState, char_id: i64) -> bool {
    state.sim.olympiad.active_heroes.contains(&char_id)
}

#[inline]
pub(super) fn is_noblesse(state: &WorldState, char_id: i64) -> bool {
    state.sim.olympiad.noblesse_chars.contains(&char_id)
}

/// Returns `true` when `char_id` is currently inside an active Olympiad match.
#[inline]
pub(super) fn is_in_active_olympiad_match(state: &WorldState, char_id: i64) -> bool {
    state
        .sim
        .olympiad
        .matches
        .iter()
        .any(|m| m.char_a_id == char_id || m.char_b_id == char_id)
}

/// Returns `true` when `char_id` is in the `Prep` countdown phase of an active Olympiad match.
#[inline]
pub(super) fn is_in_olympiad_prep(state: &WorldState, char_id: i64) -> bool {
    state.sim.olympiad.matches.iter().any(|m| {
        m.phase == OlympiadMatchPhase::Prep && (m.char_a_id == char_id || m.char_b_id == char_id)
    })
}

/// Returns `true` when `char_id` is currently observing an Olympiad match.
#[inline]
pub(super) fn is_spectator(state: &WorldState, char_id: i64) -> bool {
    state.sim.olympiad.spectators.iter().any(|s| s.char_id == char_id)
}

/// Returns `true` when `char_id` is locked in Olympiad (fighting or observing).
#[inline]
pub(super) fn is_olympiad_locked(state: &WorldState, char_id: i64) -> bool {
    is_in_active_olympiad_match(state, char_id) || is_spectator(state, char_id)
}

/// Returns `true` when `char_id` is queued for any Olympiad competition.
#[inline]
pub(super) fn is_queued(state: &WorldState, char_id: i64) -> bool {
    state
        .sim
        .olympiad
        .classed_queue
        .iter()
        .any(|&(id, _)| id == char_id)
        || state.sim.olympiad.non_classed_queue.contains(&char_id)
}

/// Returns `Some((can_interact, suppress_consequences))` when either actor is in an
/// Olympiad match, or `None` when neither actor participates in any match.
pub(super) fn check_olympiad_interaction(
    state: &WorldState,
    a_id: u32,
    b_id: u32,
) -> Option<(bool, bool)> {
    let a = i64::from(a_id);
    let b = i64::from(b_id);
    if is_spectator(state, a) || is_spectator(state, b) {
        return Some((false, true));
    }
    let mut a_match: Option<&OlympiadMatch> = None;
    let mut b_match: Option<&OlympiadMatch> = None;
    for m in &state.sim.olympiad.matches {
        if m.char_a_id == a || m.char_b_id == a {
            a_match = Some(m);
        }
        if m.char_a_id == b || m.char_b_id == b {
            b_match = Some(m);
        }
    }
    match (a_match, b_match) {
        (None, None) => None,
        (Some(ma), Some(mb)) if ma.id == mb.id => {
            if a == b {
                Some((true, true))
            } else {
                Some((ma.phase == OlympiadMatchPhase::Fighting, true))
            }
        }
        _ => Some((false, true)),
    }
}

/// Accumulates damage dealt during an active Olympiad `Fighting` match for timeout tiebreak.
pub(super) fn on_player_damage(
    state: &mut WorldState,
    attacker_id: u32,
    target_id: u32,
    damage: i32,
) {
    if damage <= 0 || attacker_id == target_id {
        return;
    }
    let atk = i64::from(attacker_id);
    let tgt = i64::from(target_id);
    for m in &mut state.sim.olympiad.matches {
        if m.phase != OlympiadMatchPhase::Fighting {
            continue;
        }
        if m.char_a_id == atk && m.char_b_id == tgt {
            m.damage_a += f64::from(damage);
            m.hud_dirty = true;
            return;
        }
        if m.char_b_id == atk && m.char_a_id == tgt {
            m.damage_b += f64::from(damage);
            m.hud_dirty = true;
            return;
        }
    }
}

/// Records defeat when a player dies inside an active Olympiad match.
pub(super) fn on_player_death(state: &mut WorldState, player_id: u32, _attacker_id: u32) {
    let cid = i64::from(player_id);
    for m in &mut state.sim.olympiad.matches {
        if m.defeated_char_id.is_none() && (m.char_a_id == cid || m.char_b_id == cid) {
            m.defeated_char_id = Some(cid);
            return;
        }
    }
}

/// Removes a disconnecting player from queues and marks active match forfeit.
pub(super) fn on_session_removed(state: &mut WorldState, conn_id: u64) {
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return;
    };
    state
        .sim
        .olympiad
        .classed_queue
        .retain(|&(id, _)| id != char_id);
    state
        .sim
        .olympiad
        .non_classed_queue
        .retain(|&id| id != char_id);
    if let Some(pos) = state
        .sim
        .olympiad
        .spectators
        .iter()
        .position(|s| s.char_id == char_id)
    {
        let spec = state.sim.olympiad.spectators.remove(pos);
        let entity_id = char_id as u32;
        let _ = state.hot_world.stop_movement(entity_id);
        let _ = state.hot_world.set_position(
            entity_id,
            spec.return_pos.0 as f32,
            spec.return_pos.1 as f32,
            spec.return_pos.2 as f32,
        );
        state
            .aoi_grid
            .upsert(entity_id, f64::from(spec.return_pos.0), f64::from(spec.return_pos.1));
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if let Some(actor) = session.actor.as_mut() {
                actor.head = spec.return_pos.3;
            }
        }
    }
    for m in &mut state.sim.olympiad.matches {
        if m.disconnected_char_id.is_none() && (m.char_a_id == char_id || m.char_b_id == char_id) {
            m.disconnected_char_id = Some(char_id);
        }
    }
}

/// Hydrates runtime hero/noblesse caches from SQLite for one character on login.
pub(super) fn sync_char_caches_from_store(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
) {
    let Ok(st) = store.lock() else {
        eprintln!("[olympiad] failed to lock WorldStore for cache sync char_id={char_id}");
        return;
    };
    match st.olympiad_noble(char_id) {
        Ok(Some(row)) if row.is_noblesse => {
            state.sim.olympiad.noblesse_chars.insert(char_id);
        }
        Ok(_) => {
            state.sim.olympiad.noblesse_chars.remove(&char_id);
        }
        Err(err) => {
            eprintln!("[olympiad] failed to query olympiad_nobles for char_id={char_id}: {err}");
        }
    }
    match st.hero_by_char(char_id) {
        Ok(Some(row)) if row.abilities_active => {
            state.sim.olympiad.active_heroes.insert(char_id);
        }
        Ok(_) => {
            state.sim.olympiad.active_heroes.remove(&char_id);
        }
        Err(err) => {
            eprintln!("[olympiad] failed to query heroes for char_id={char_id}: {err}");
        }
    }
}

/// Hydrates all active hero & noblesse IDs from SQLite into memory caches.
pub(super) fn sync_all_caches_from_store(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
) {
    let Ok(st) = store.lock() else {
        eprintln!("[olympiad] failed to lock WorldStore for full cache sync");
        return;
    };
    match st.list_heroes() {
        Ok(heroes) => {
            state.sim.olympiad.active_heroes = heroes
                .into_iter()
                .filter(|h| h.abilities_active)
                .map(|h| h.char_id)
                .collect();
        }
        Err(err) => {
            eprintln!("[olympiad] failed to list heroes for cache sync: {err}");
        }
    }
    match st.list_olympiad_nobles() {
        Ok(nobles) => {
            state.sim.olympiad.noblesse_chars = nobles
                .into_iter()
                .filter(|n| n.is_noblesse)
                .map(|n| n.char_id)
                .collect();
        }
        Err(err) => {
            eprintln!("[olympiad] failed to list olympiad nobles for cache sync: {err}");
        }
    }
}

fn send_system_text(
    state: &mut WorldState,
    conn_id: u64,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_console_text(SYSMSG_S1_S2, &[ConsoleParam::Text(text)]);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn send_olympiad_html(
    state: &mut WorldState,
    conn_id: u64,
    npc_obj: u32,
    body: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let html = format!("<html><body>{body}</body></html>");
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

fn fail_olympiad(
    state: &mut WorldState,
    conn_id: u64,
    npc_obj: u32,
    msg: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    send_olympiad_html(state, conn_id, npc_obj, msg, outbound);
    send_system_text(state, conn_id, msg, outbound);
    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
}

/// Validates full NPC interaction guards:
/// `ConnPhase::InWorld`, `FLAG_ALIVE`, `!session_is_busy`, matching NPC template ID,
/// NPC exists and alive, 3D distance `<= OLYMPIAD_NPC_TALK_RANGE` (`250.0`).
fn verify_olympiad_npc_access(
    state: &WorldState,
    conn_id: u64,
    expected_npc_self_id: u32,
) -> Result<(i64, u32, i32, i32, i32, i32, f64), &'static str> {
    let Some(session) = state.sessions.get(&conn_id) else {
        return Err("Session unavailable.");
    };
    if session.phase != ConnPhase::InWorld {
        return Err("You are not in the world.");
    }
    let Some(actor) = session.actor.as_ref() else {
        return Err("Character unavailable.");
    };
    let player_id = actor.char_id as u32;
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return Err("Character position unavailable.");
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return Err("You cannot use Olympiad services while dead.");
    }
    let busy = session.combat.is_active()
        || actor.private_store_type != 0
        || session.active_trade.is_some()
        || session.active_merchant_trade.is_some()
        || session.active_enchant_item.is_some();
    if busy {
        return Err("You cannot use Olympiad services while busy.");
    }
    let Some(talk) = session.active_npc_talk.as_ref() else {
        return Err("Speak with the Olympiad NPC first.");
    };
    if talk.self_id != expected_npc_self_id {
        return Err("This NPC does not offer that service.");
    }
    let Some(npc) = state.npc_world.npcs.get(&talk.object_id) else {
        return Err("NPC is no longer available.");
    };
    if npc.dead || npc.template.self_id != expected_npc_self_id {
        return Err("NPC is unavailable.");
    }
    let Some(nsnap) = state.hot_world.get_entity(talk.object_id) else {
        return Err("NPC position unavailable.");
    };
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = f64::from(psnap.z) - f64::from(nsnap.z);
    if dx * dx + dy * dy + dz * dz > OLYMPIAD_NPC_TALK_RANGE * OLYMPIAD_NPC_TALK_RANGE {
        return Err("You are too far from the NPC.");
    }
    Ok((
        actor.char_id,
        talk.object_id,
        actor.level,
        actor.class_id,
        actor.race,
        actor.expand_inventory_level,
        actor.max_load,
    ))
}

fn verify_talk_npc_distance(
    state: &WorldState,
    conn_id: u64,
    npc_object_id: u32,
    expected_npc_self_id: u32,
) -> Result<i64, &'static str> {
    let Some(session) = state.sessions.get(&conn_id) else {
        return Err("Session unavailable.");
    };
    if session.phase != ConnPhase::InWorld {
        return Err("You are not in the world.");
    }
    let Some(actor) = session.actor.as_ref() else {
        return Err("Character unavailable.");
    };
    let Some(psnap) = state.hot_world.get_entity(actor.char_id as u32) else {
        return Err("Character position unavailable.");
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return Err("You cannot use Olympiad services while dead.");
    }
    let Some(npc) = state.npc_world.npcs.get(&npc_object_id) else {
        return Err("NPC is no longer available.");
    };
    if npc.dead || npc.template.self_id != expected_npc_self_id {
        return Err("NPC is unavailable.");
    }
    let Some(nsnap) = state.hot_world.get_entity(npc_object_id) else {
        return Err("NPC position unavailable.");
    };
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = f64::from(psnap.z) - f64::from(nsnap.z);
    if dx * dx + dy * dy + dz * dz > OLYMPIAD_NPC_TALK_RANGE * OLYMPIAD_NPC_TALK_RANGE {
        return Err("You are too far from the NPC.");
    }
    Ok(actor.char_id)
}

fn build_noblesse_skill_specs(world_data: &LoadedWorldData) -> Vec<NewSkillSpec> {
    NOBLESSE_SKILL_IDS
        .iter()
        .map(|&id| {
            let (name, passive) = world_data
                .skill_def(id as u32)
                .map(|d| (d.name.clone(), d.passive))
                .unwrap_or_else(|| (format!("Noblesse Skill {id}"), matches!(id, 325..=327)));
            NewSkillSpec {
                self_id: id as u32,
                name,
                passive,
                level: 1,
            }
        })
        .collect()
}

/// Evaluates and grants Noblesse status if eligible (`evaluate_noblesse_grant`),
/// persists `olympiad_nobles.is_noblesse = 1` + `NOBLESSE_SKILL_IDS`, updates the
/// in-memory noblesse cache, and refreshes `UserInfo`/`CharInfo`/`SkillsList` on grant.
pub(super) fn grant_noblesse_if_eligible(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    subclass_level: i64,
    path_quest_done: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> io::Result<(bool, bool)> {
    let Some((char_id, class_id, char_name)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.class_id, a.name.clone())))
    else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "session unavailable"));
    };
    let third_class = by_third_class(class_id).is_some();
    let specs = build_noblesse_skill_specs(world_data);
    let now_ms = state.epoch_now_ms();
    let params: NoblesseParams = state.sim.olympiad.noblesse_params;
    let (eligible, granted, _row) = {
        let mut st = store
            .lock()
            .map_err(|_| io::Error::new(io::ErrorKind::Other, "store lock poisoned"))?;
        st.grant_noblesse_atomic(
            &params,
            char_id,
            class_id,
            &char_name,
            subclass_level,
            third_class,
            path_quest_done,
            &specs,
            now_ms,
        )?
    };
    if granted && noblesse_available_on_class(true, true, false) {
        state.sim.olympiad.noblesse_chars.insert(char_id);
        let learned: Vec<(i32, i32, bool)> = store
            .lock()
            .ok()
            .map(|st| st.skills_for_character(char_id))
            .unwrap_or_default();
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            for &(sid, lvl, passive) in &learned {
                session.known_skills.insert(sid, (lvl, passive));
            }
        }
        let skills_pkt = build_skills_list_packet(&learned, &[]);
        queue_send(&mut state.sessions, conn_id, &skills_pkt, outbound);
        refresh_actor_equipment_and_stats(
            world_data, store, state, conn_id, true, true, false, outbound,
        );
    }
    Ok((eligible, granted))
}

fn render_manager_html(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
    msg: Option<&str>,
) -> String {
    let window_open = is_window_open(state);
    let queued = is_queued(state, char_id);
    let (noble_str, points_str, record_str, can_exchange) = match store.lock() {
        Ok(st) => match st.olympiad_noble(char_id) {
            Ok(Some(row)) if row.is_noblesse => {
                let (can_ex, ex_pts, passes) = olympiad_point_exchange(row.olympiad_points);
                let ex_label = if can_ex {
                    format!("Yes ({ex_pts} pts -&gt; {passes} Gate Passes)")
                } else {
                    "No (requires &gt; 40 points)".to_string()
                };
                (
                    "Yes",
                    row.olympiad_points.to_string(),
                    format!(
                        "{} matches ({} W / {} L)",
                        row.competitions_done, row.competitions_won, row.competitions_lost
                    ),
                    ex_label,
                )
            }
            Ok(_) => ("No", "0".into(), "N/A".into(), "No".into()),
            Err(err) => {
                eprintln!("[olympiad] failed to read noble status for {char_id}: {err}");
                ("Error", "?".into(), "Error".into(), "Error".into())
            }
        },
        Err(_) => ("Error", "?".into(), "Error".into(), "Error".into()),
    };
    let notice = msg
        .map(|m| format!("<font color=\"LEVEL\">{}</font><br1>", super::npc_dialog::html_esc(m)))
        .unwrap_or_default();
    let mut out = format!(
        "Grand Olympiad Manager:<br>{notice}\
         Competition Window: {}<br1>\
         Noblesse: {noble_str}<br1>\
         Olympiad Points: {points_str}<br1>\
         Record: {record_str}<br1>\
         Queued: {}<br1>\
         Gate Pass Exchange: {can_exchange}<br><br>",
        if window_open { "OPEN" } else { "CLOSED" },
        if queued { "Yes" } else { "No" },
    );
    out.push_str(
        "<a action=\"bypass -h olympiad register-classed\">Join Classed Competition</a><br1>\
         <a action=\"bypass -h olympiad register-nonclassed\">Join Non-Classed Competition</a><br1>\
         <a action=\"bypass -h olympiad unregister\">Cancel Registration</a><br1>\
         <a action=\"bypass -h olympiad exchange\">Exchange Points for Noblesse Gate Passes</a><br1>\
         <a action=\"bypass -h olympiad standby-bonus\">Claim Hero Standby Bonus</a><br1>\
         <a action=\"bypass -h olympiad request-noblesse\">Verify Noblesse Status</a><br1>\
         <a action=\"bypass -h olympiad matches\">Observe Active Matches</a><br1>\
         <a action=\"bypass -h olympiad status\">Refresh Status</a>",
    );
    out
}

fn render_monument_html(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    msg: Option<&str>,
) -> String {
    let notice = msg
        .map(|m| format!("<font color=\"LEVEL\">{}</font><br1>", super::npc_dialog::html_esc(m)))
        .unwrap_or_default();
    let mut out = format!("Monument of Heroes:<br>{notice}");
    match store.lock() {
        Ok(st) => {
            match st.list_heroes() {
                Ok(heroes) if heroes.is_empty() => {
                    out.push_str("No current Heroes have been selected.<br>");
                }
                Ok(heroes) => {
                    out.push_str("Current Heroes:<br1>");
                    for h in &heroes {
                        let status = if h.abilities_active {
                            "Active"
                        } else if h.stand_by {
                            "Standby"
                        } else {
                            "Inactive"
                        };
                        out.push_str(&format!(
                            "{} (class {}, cycle {}, wins {}, {status})<br1>",
                            super::npc_dialog::html_esc(&h.char_name),
                            h.class_id,
                            h.cycle,
                            h.win_count
                        ));
                    }
                    out.push_str("<br>");
                }
                Err(err) => {
                    eprintln!("[olympiad] failed to list heroes: {err}");
                    out.push_str("Unable to load hero list.<br>");
                }
            }
            if let Ok(Some(me)) = st.hero_by_char(char_id) {
                if me.stand_by {
                    out.push_str(
                        "<a action=\"bypass -h olympiad activate\">Activate Hero Status</a><br1>",
                    );
                }
                if me.weapon_item_id.is_some() {
                    out.push_str(
                        "<a action=\"bypass -h olympiad return-weapon\">Return Hero Weapon</a><br1>",
                    );
                } else {
                    out.push_str("Claim a Hero Weapon:<br1>");
                    for &(id, name) in OLYMPIAD_HERO_WEAPONS {
                        out.push_str(&format!(
                            "<a action=\"bypass -h olympiad claim-weapon {id}\">{name}</a><br1>"
                        ));
                    }
                }
            }
        }
        Err(_) => {
            out.push_str("Unable to access hero records.<br>");
        }
    }
    out.push_str("<a action=\"bypass -h olympiad heroes\">Refresh Heroes</a>");
    out
}

/// Custom NPC greeting for `8688` (Grand Olympiad Manager) and `8690` (Monument of Heroes).
pub(super) fn on_npc_talk_olympiad(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if npc_self_id != GRAND_OLYMPIAD_MANAGER_NPC_ID && npc_self_id != MONUMENT_OF_HEROES_NPC_ID {
        return false;
    }
    let char_id = match verify_talk_npc_distance(state, conn_id, npc_object_id, npc_self_id) {
        Ok(cid) => cid,
        Err(msg) => {
            fail_olympiad(state, conn_id, npc_object_id, msg, outbound);
            return true;
        }
    };
    let html = if npc_self_id == GRAND_OLYMPIAD_MANAGER_NPC_ID {
        render_manager_html(store, state, char_id, None)
    } else {
        render_monument_html(store, char_id, None)
    };
    send_olympiad_html(state, conn_id, npc_object_id, &html, outbound);
    true
}

/// Handles `bypass olympiad <action> [args]` from NPCs `8688` and `8690`.
pub(super) fn handle_bypass_olympiad(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let action = parts.get(1).copied().unwrap_or("status");
    if action == "observe-end" {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| (s.phase == ConnPhase::InWorld).then_some(s.actor.as_ref()?.char_id))
        else {
            return;
        };
        if let Some(pos) = state.sim.olympiad.spectators.iter().position(|s| s.char_id == char_id) {
            let spec = state.sim.olympiad.spectators.remove(pos);
            let ret_pkt = encode_observation_return(spec.return_pos.0, spec.return_pos.1, spec.return_pos.2);
            queue_send(&mut state.sessions, conn_id, &ret_pkt, outbound);
            let mode_pkt = encode_ex_olympiad_mode(0);
            queue_send(&mut state.sessions, conn_id, &mode_pkt, outbound);
            teleport_olympiad_actor(&runtime.world_data, &runtime.store, state, char_id, spec.return_pos, outbound);
            refresh_all_aoi(state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, outbound);
            send_system_text(state, conn_id, "You have left Olympiad observation mode.", outbound);
        } else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
        return;
    }
    let is_monument_action = matches!(
        action,
        "heroes" | "activate" | "claim-weapon" | "return-weapon"
    );
    let expected_npc = if is_monument_action {
        MONUMENT_OF_HEROES_NPC_ID
    } else {
        GRAND_OLYMPIAD_MANAGER_NPC_ID
    };

    let (char_id, npc_obj, level, class_id, race, expand_inv_level, max_load) =
        match verify_olympiad_npc_access(state, conn_id, expected_npc) {
            Ok(info) => info,
            Err(msg) => {
                let obj = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.object_id))
                    .unwrap_or(0);
                fail_olympiad(state, conn_id, obj, msg, outbound);
                return;
            }
        };

    let now_ms = state.epoch_now_ms();
    let max_slots = inventory_limit(race, expand_inv_level).max(0) as usize;

    let msg: Result<String, String> = match action {
        "status" => Ok(String::new()),
        "matches" => {
            let mut html = String::from("Active Olympiad Matches:<br>");
            if state.sim.olympiad.matches.is_empty() {
                html.push_str("No matches are currently in progress.<br>");
            } else {
                for m in &state.sim.olympiad.matches {
                    html.push_str(&format!(
                        "<a action=\"bypass -h olympiad observe {}\">Match #{} ({}, Stadium {})</a><br1>",
                        m.id,
                        m.id,
                        m.fight_type,
                        m.stadium_idx + 1,
                    ));
                }
            }
            html.push_str("<br><a action=\"bypass -h olympiad status\">Back</a>");
            send_olympiad_html(state, conn_id, npc_obj, &html, outbound);
            return;
        }
        "observe" => {
            let Some(match_id) = parts.get(2).and_then(|s| s.parse::<u64>().ok()) else {
                fail_olympiad(state, conn_id, npc_obj, "Invalid match ID.", outbound);
                return;
            };
            if is_olympiad_locked(state, char_id) || is_queued(state, char_id) {
                fail_olympiad(state, conn_id, npc_obj, "You cannot observe while queued, fighting, or already observing.", outbound);
                return;
            }
            if state.sessions.get(&conn_id).is_some_and(|s| s.in_rift) {
                fail_olympiad(state, conn_id, npc_obj, "You cannot observe the Olympiad from inside the Dimensional Rift.", outbound);
                return;
            }
            let Some(m) = state.sim.olympiad.matches.iter().find(|m| m.id == match_id).cloned() else {
                fail_olympiad(state, conn_id, npc_obj, "That Olympiad match is no longer active.", outbound);
                return;
            };
            let Some(return_pos) = player_pos_and_head(state, char_id) else {
                fail_olympiad(state, conn_id, npc_obj, "Unable to capture return position.", outbound);
                return;
            };
            let (ax, ay, az, bx, by, _bz) = OLYMPIAD_STADIUMS[m.stadium_idx];
            let ox = (ax + bx) / 2;
            let oy = (ay + by) / 2;
            let oz = az + 40;
            state.sim.olympiad.spectators.push(OlympiadSpectator {
                char_id,
                match_id: m.id,
                return_pos,
            });
            teleport_olympiad_actor(&runtime.world_data, &runtime.store, state, char_id, (ox, oy, oz, 0), outbound);
            refresh_all_aoi(state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, outbound);
            let obs_pkt = encode_observation_mode(ox, oy, oz);
            queue_send(&mut state.sessions, conn_id, &obs_pkt, outbound);
            let mode_pkt = encode_ex_olympiad_mode(3);
            queue_send(&mut state.sessions, conn_id, &mode_pkt, outbound);
            send_match_hud_to_conn(state, &m, conn_id, outbound);
            let html = "Observing Grand Olympiad match.<br><a action=\"bypass -h olympiad observe-end\">Leave Observation</a>";
            send_olympiad_html(state, conn_id, npc_obj, html, outbound);
            return;
        }
        "heroes" => Ok(String::new()),
        "register-classed" | "register-nonclassed" => {
            let classed = action == "register-classed";
            handle_register(
                &runtime.store,
                state,
                char_id,
                level,
                class_id,
                classed,
            )
        }
        "unregister" => {
            let before = is_queued(state, char_id);
            state
                .sim
                .olympiad
                .classed_queue
                .retain(|&(id, _)| id != char_id);
            state
                .sim
                .olympiad
                .non_classed_queue
                .retain(|&id| id != char_id);
            if before {
                Ok("You have been removed from the Grand Olympiad queue.".to_string())
            } else {
                Err("You are not registered for the Grand Olympiad.".to_string())
            }
        }
        "request-noblesse" => {
            let path_done = runtime
                .store
                .lock()
                .ok()
                .map(|st| match st.quests_for_character(char_id) {
                    Ok(qs) => qs
                        .iter()
                        .any(|q| q.quest_id == NOBLESSE_PATH_QUEST_ID && q.state == "completed"),
                    Err(err) => {
                        eprintln!("[olympiad] failed to read quests for char_id={char_id}: {err}");
                        false
                    }
                })
                .unwrap_or(false);
            match grant_noblesse_if_eligible(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                i64::from(level),
                path_done,
                outbound,
            ) {
                Ok((_elig, true)) => Ok("Noblesse status confirmed.".to_string()),
                Ok((_elig, false)) => {
                    Err("You do not meet the Noblesse requirements (level 75+ and Path to Noblesse).".to_string())
                }
                Err(err) => {
                    eprintln!("[olympiad] request-noblesse failed for char_id={char_id}: {err}");
                    Err(err.to_string())
                }
            }
        }
        "exchange" => {
            let res = runtime.store.lock().map_err(|_| "Store lock failed.".to_string()).and_then(
                |mut st| {
                    st.exchange_olympiad_points_atomic(
                        char_id,
                        NOBLESSE_GATE_PASS_ITEM_ID,
                        NOBLESSE_GATE_PASS_NAME,
                        max_slots,
                        max_load,
                        NOBLESSE_GATE_PASS_UNIT_WEIGHT,
                        now_ms,
                    )
                    .map_err(|err| {
                        eprintln!("[olympiad] exchange failed for char_id={char_id}: {err}");
                        err.to_string()
                    })
                },
            );
            match res {
                Ok((pts, passes)) => {
                    refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        true,
                        false,
                        true,
                        outbound,
                    );
                    Ok(format!(
                        "Exchanged {pts} Olympiad points for {passes} Noblesse Gate Passes."
                    ))
                }
                Err(e) => Err(e),
            }
        }
        "standby-bonus" => {
            let promotion_enabled = state.sim.olympiad.promotion_enabled;
            let res = runtime.store.lock().map_err(|_| "Store lock failed.".to_string()).and_then(
                |mut st| {
                    st.claim_hero_standby_bonus_atomic(
                        char_id,
                        promotion_enabled,
                        NOBLESSE_GATE_PASS_ITEM_ID,
                        NOBLESSE_GATE_PASS_NAME,
                        max_slots,
                        now_ms,
                    )
                    .map_err(|err| {
                        eprintln!("[olympiad] standby bonus failed for char_id={char_id}: {err}");
                        err.to_string()
                    })
                },
            );
            match res {
                Ok(passes) => {
                    refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        true,
                        false,
                        true,
                        outbound,
                    );
                    Ok(format!("Claimed {passes} Noblesse Gate Passes."))
                }
                Err(e) => Err(e),
            }
        }
        "activate" => {
            let res = runtime.store.lock().map_err(|_| "Store lock failed.".to_string()).and_then(
                |mut st| {
                    st.activate_hero_at_monument_atomic(char_id, now_ms)
                        .map_err(|err| {
                            eprintln!("[olympiad] activate hero failed for char_id={char_id}: {err}");
                            err.to_string()
                        })
                },
            );
            match res {
                Ok(row) => {
                    if row.abilities_active {
                        state.sim.olympiad.active_heroes.insert(char_id);
                    }
                    refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        true,
                        true,
                        false,
                        outbound,
                    );
                    Ok("Hero status activated! Your aura now shines across the realm.".to_string())
                }
                Err(e) => Err(e),
            }
        }
        "claim-weapon" => {
            let Some(item_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                fail_olympiad(state, conn_id, npc_obj, "Invalid Hero weapon selection.", outbound);
                return;
            };
            let Some(wname) = hero_weapon_name(item_id) else {
                fail_olympiad(state, conn_id, npc_obj, "Invalid Hero weapon ID.", outbound);
                return;
            };
            let res = runtime.store.lock().map_err(|_| "Store lock failed.".to_string()).and_then(
                |mut st| {
                    st.grant_hero_weapon_atomic(char_id, item_id, wname, max_slots, now_ms)
                        .map_err(|err| {
                            eprintln!(
                                "[olympiad] grant hero weapon {item_id} failed for char_id={char_id}: {err}"
                            );
                            err.to_string()
                        })
                },
            );
            match res {
                Ok(_) => {
                    refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        true,
                        false,
                        true,
                        outbound,
                    );
                    Ok(format!("You have received {wname}."))
                }
                Err(e) => Err(e),
            }
        }
        "return-weapon" => {
            let res = runtime.store.lock().map_err(|_| "Store lock failed.".to_string()).and_then(
                |mut st| {
                    st.return_hero_weapon_atomic(char_id, now_ms).map_err(|err| {
                        eprintln!(
                            "[olympiad] return hero weapon failed for char_id={char_id}: {err}"
                        );
                        err.to_string()
                    })
                },
            );
            match res {
                Ok(row) => {
                    if !row.abilities_active {
                        state.sim.olympiad.active_heroes.remove(&char_id);
                    }
                    refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        true,
                        true,
                        true,
                        outbound,
                    );
                    Ok("Your Hero weapon has been returned and Hero status placed on standby."
                        .to_string())
                }
                Err(e) => Err(e),
            }
        }
        _ => Err("Unknown Olympiad action.".to_string()),
    };

    match msg {
        Ok(text) => {
            let opt = (!text.is_empty()).then_some(text.as_str());
            let html = if is_monument_action {
                render_monument_html(&runtime.store, char_id, opt)
            } else {
                render_manager_html(&runtime.store, state, char_id, opt)
            };
            send_olympiad_html(state, conn_id, npc_obj, &html, outbound);
            if let Some(m) = opt {
                send_system_text(state, conn_id, m, outbound);
            }
        }
        Err(err_text) => {
            let html = if is_monument_action {
                render_monument_html(&runtime.store, char_id, Some(&err_text))
            } else {
                render_manager_html(&runtime.store, state, char_id, Some(&err_text))
            };
            send_olympiad_html(state, conn_id, npc_obj, &html, outbound);
            send_system_text(state, conn_id, &err_text, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

fn handle_register(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    level: i32,
    class_id: i32,
    classed: bool,
) -> Result<String, String> {
    if !is_window_open(state) {
        return Err("The Grand Olympiad competition window is currently closed.".to_string());
    }
    if is_in_active_olympiad_match(state, char_id) {
        return Err("You are already in an Olympiad match.".to_string());
    }
    if is_spectator(state, char_id) {
        return Err("You cannot register while observing an Olympiad match.".to_string());
    }
    if is_queued(state, char_id) {
        return Err("You are already registered for the Grand Olympiad.".to_string());
    }
    let noble = store
        .lock()
        .map_err(|_| "Store lock failed.".to_string())?
        .olympiad_noble(char_id)
        .map_err(|err| {
            eprintln!("[olympiad] failed to read noble row for char_id={char_id}: {err}");
            "Failed to verify Olympiad eligibility.".to_string()
        })?;
    let Some(row) = noble else {
        return Err("Only Noblesse characters may enter the Grand Olympiad.".to_string());
    };
    let entry = OlympiadEntry {
        id: char_id.to_string(),
        noblesse: row.is_noblesse,
        third_class: by_third_class(class_id).is_some(),
        main_class: i64::from(class_id) == row.class_id,
        level: i64::from(level),
        class_id: row.class_id,
        points: row.olympiad_points,
        match_count: row.competitions_done,
        wins: row.competitions_won,
    };
    if !olympiad_eligible(&state.sim.olympiad.params, &entry) {
        return Err("You do not meet the Grand Olympiad eligibility requirements.".to_string());
    }
    if classed {
        state.sim.olympiad.classed_queue.push((char_id, class_id));
        Ok("Registered for the Grand Olympiad (Classed).".to_string())
    } else {
        state.sim.olympiad.non_classed_queue.push(char_id);
        Ok("Registered for the Grand Olympiad (Non-Classed).".to_string())
    }
}

fn first_free_stadium(matches: &[OlympiadMatch]) -> Option<usize> {
    (0..OLYMPIAD_STADIUMS.len()).find(|&idx| !matches.iter().any(|m| m.stadium_idx == idx))
}

fn player_pos_and_head(state: &WorldState, char_id: i64) -> Option<(i32, i32, i32, i32)> {
    let conn_id = *state.char_to_conn.get(&char_id)?;
    let head = state.sessions.get(&conn_id)?.actor.as_ref()?.head;
    let snap = state.hot_world.get_entity(char_id as u32)?;
    Some((
        snap.x.round() as i32,
        snap.y.round() as i32,
        snap.z.round() as i32,
        head,
    ))
}

fn restore_full_vitals_and_revive(
    state: &mut WorldState,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let entity_id = char_id as u32;
    let Some(snap) = state.hot_world.get_entity(entity_id) else {
        return;
    };
    let was_dead = (snap.flags & FLAG_ALIVE) == 0;
    let _ = state
        .hot_world
        .set_flags(entity_id, snap.flags | FLAG_ALIVE);
    let _ = state.hot_world.set_vitals(
        entity_id,
        snap.max_hp,
        snap.max_hp,
        snap.max_mp,
        snap.max_mp,
        snap.max_cp,
        snap.max_cp,
    );
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
        if was_dead {
            let rev = encode_revive(entity_id as i32);
            broadcast_to_player_and_viewers(state, conn_id, &rev, outbound);
        }
        let status = build_vitals_status_update(
            entity_id as i32,
            f64::from(snap.max_hp),
            f64::from(snap.max_hp),
            f64::from(snap.max_mp),
            f64::from(snap.max_mp),
            f64::from(snap.max_cp),
            f64::from(snap.max_cp),
        );
        queue_send(&mut state.sessions, conn_id, &status, outbound);
    }
}

fn teleport_olympiad_actor(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    dest: (i32, i32, i32, i32),
    outbound: &mut Vec<OutboundCmd>,
) {
    let entity_id = char_id as u32;
    let _ = state.hot_world.stop_movement(entity_id);
    let _ = state
        .hot_world
        .set_position(entity_id, dest.0 as f32, dest.1 as f32, dest.2 as f32);
    state
        .aoi_grid
        .upsert(entity_id, f64::from(dest.0), f64::from(dest.1));
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
        let _ = super::vehicles::on_player_teleported(state, conn_id, outbound);
        let old_ch_doors: Vec<u32> = state
            .sessions
            .get_mut(&conn_id)
            .map(|session| {
                if let Some(actor) = session.actor.as_mut() {
                    actor.head = dest.3;
                }
                session.target_id = None;
                session.player_approach = None;
                session.skill_approach = None;
                session.pickup_approach = None;
                session.combat.reset();
                session.known_ch_doors.drain().collect()
            })
            .unwrap_or_default();
        let pkt = encode_teleport_to_location(entity_id as i32, dest.0, dest.1, dest.2, dest.3);
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
        for door_id in old_ch_doors {
            let del_door = super::encode_delete_ob(door_id as i32);
            queue_send(&mut state.sessions, conn_id, &del_door, outbound);
        }
        let wall_now_ms = l2_sim_clock::SimClock::now_ms(&state.wall_clock);
        super::movement::sync_environmental_zones(
            world_data,
            store,
            state,
            conn_id,
            dest.0,
            dest.1,
            dest.2,
            wall_now_ms,
            outbound,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn build_fighter_hud_packets(
    state: &WorldState,
    char_id: i64,
    side: u8,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let conn_id = *state.char_to_conn.get(&char_id)?;
    let session = state.sessions.get(&conn_id)?;
    let actor = session.actor.as_ref()?;
    let snap = state.hot_world.get_entity(char_id as u32)?;
    let user_pkt = encode_ex_olympiad_user_info(
        side,
        char_id as i32,
        &actor.name,
        actor.class_id,
        snap.hp.max(0.0).round() as i32,
        snap.max_hp.max(1.0).round() as i32,
        snap.cp.max(0.0).round() as i32,
        snap.max_cp.max(0.0).round() as i32,
    );
    let now_u64 = state.wall_clock.now_ms();
    let triples = collect_packet_effect_triples(&session.effects, now_u64, true, 24);
    let mut effects = Vec::with_capacity(triples.len() / 3);
    for chunk in triples.chunks_exact(3) {
        effects.push((chunk[0], chunk[1].clamp(0, i32::from(i16::MAX)) as i16, chunk[2]));
    }
    let spelled_pkt = encode_ex_olympiad_spelled_info(char_id as i32, &effects);
    Some((user_pkt, spelled_pkt))
}

fn send_match_hud_to_conn(
    state: &mut WorldState,
    m: &OlympiadMatch,
    target_conn: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let p_a = build_fighter_hud_packets(state, m.char_a_id, 1);
    let p_b = build_fighter_hud_packets(state, m.char_b_id, 2);
    for pkt in [p_a, p_b].into_iter().flatten() {
        queue_send(&mut state.sessions, target_conn, &pkt.0, outbound);
        queue_send(&mut state.sessions, target_conn, &pkt.1, outbound);
    }
}

fn broadcast_match_hud(
    state: &mut WorldState,
    m: &OlympiadMatch,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut targets = Vec::new();
    if let Some(&ca) = state.char_to_conn.get(&m.char_a_id) {
        targets.push(ca);
    }
    if let Some(&cb) = state.char_to_conn.get(&m.char_b_id) {
        targets.push(cb);
    }
    for spec in &state.sim.olympiad.spectators {
        if spec.match_id == m.id {
            if let Some(&cs) = state.char_to_conn.get(&spec.char_id) {
                targets.push(cs);
            }
        }
    }
    let p_a = build_fighter_hud_packets(state, m.char_a_id, 1);
    let p_b = build_fighter_hud_packets(state, m.char_b_id, 2);
    for target_conn in targets {
        for pkt in [p_a.as_ref(), p_b.as_ref()].into_iter().flatten() {
            queue_send(&mut state.sessions, target_conn, &pkt.0, outbound);
            queue_send(&mut state.sessions, target_conn, &pkt.1, outbound);
        }
    }
}

fn cleanse_fighter_buffs(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(&conn_id) = state.char_to_conn.get(&char_id) else {
        return;
    };
    let had_any = state.sessions.get_mut(&conn_id).is_some_and(|s| {
        if clear_effects_preserving_henna(&mut s.effects) {
            s.next_effect_expiry_ms = None;
            true
        } else {
            false
        }
    });
    if had_any {
        refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, true, outbound,
        );
    }
}

fn start_match(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    fight_type: &'static str,
    char_a_id: i64,
    char_b_id: i64,
    stadium_idx: usize,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let (Some(mut ret_a), Some(mut ret_b)) = (
        player_pos_and_head(state, char_a_id),
        player_pos_and_head(state, char_b_id),
    ) else {
        return;
    };
    if let Some(&ca) = state.char_to_conn.get(&char_a_id) {
        if let Some((kx, ky, kz)) = super::vehicles::on_player_teleported(state, ca, outbound) {
            ret_a = (kx, ky, kz, ret_a.3);
        }
    }
    if let Some(&cb) = state.char_to_conn.get(&char_b_id) {
        if let Some((kx, ky, kz)) = super::vehicles::on_player_teleported(state, cb, outbound) {
            ret_b = (kx, ky, kz, ret_b.3);
        }
    }
    let cycle = store
        .lock()
        .ok()
        .and_then(|st| st.olympiad_current_cycle().ok())
        .unwrap_or(1);
    let (ax, ay, az, bx, by, bz) = OLYMPIAD_STADIUMS[stadium_idx];
    let match_id = state.sim.olympiad.next_match_id;
    state.sim.olympiad.next_match_id = match_id.saturating_add(1);
    let epoch_now = state.epoch_now_ms();
    let m = OlympiadMatch {
        id: match_id,
        cycle,
        fight_type,
        stadium_idx,
        char_a_id,
        char_b_id,
        return_a: ret_a,
        return_b: ret_b,
        damage_a: 0.0,
        damage_b: 0.0,
        started_at_ms: now_ms,
        started_epoch_ms: epoch_now,
        phase: OlympiadMatchPhase::Prep,
        defeated_char_id: None,
        disconnected_char_id: None,
        last_countdown_sec: None,
        hud_dirty: false,
    };
    let match_snapshot = m.clone();
    state.sim.olympiad.matches.push(m);
    cleanse_fighter_buffs(world_data, store, state, char_a_id, now_ms, outbound);
    cleanse_fighter_buffs(world_data, store, state, char_b_id, now_ms, outbound);
    for cid in [char_a_id, char_b_id] {
        if super::summon::clear_cubics_for_char(Some(store), state, cid, false, now_ms) {
            if let Some(&conn_id) = state.char_to_conn.get(&cid) {
                let _ = super::items::refresh_actor_equipment_and_stats(
                    world_data, store, state, conn_id, true, true, false, outbound,
                );
            }
        }
    }
    restore_full_vitals_and_revive(state, char_a_id, outbound);
    restore_full_vitals_and_revive(state, char_b_id, outbound);
    teleport_olympiad_actor(world_data, store, state, char_a_id, (ax, ay, az, 0), outbound);
    teleport_olympiad_actor(world_data, store, state, char_b_id, (bx, by, bz, 32768), outbound);
    refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    let mode_pkt = encode_ex_olympiad_mode(1);
    let prep_secs = state.sim.config.olympiad.prep_seconds;
    let notice = format!(
        "Olympiad match begins! You have {prep_secs} seconds to prepare."
    );
    if let Some(&ca) = state.char_to_conn.get(&char_a_id) {
        queue_send(&mut state.sessions, ca, &mode_pkt, outbound);
        send_system_text(state, ca, &notice, outbound);
    }
    if let Some(&cb) = state.char_to_conn.get(&char_b_id) {
        queue_send(&mut state.sessions, cb, &mode_pkt, outbound);
        send_system_text(state, cb, &notice, outbound);
    }
    broadcast_match_hud(state, &match_snapshot, outbound);
}

fn settle_and_return_matches(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    finished: Vec<(OlympiadMatch, Option<i64>, &'static str)>,
    divisor: i64,
    epoch_now: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if finished.is_empty() {
        return;
    }
    let mut teleported = false;
    for (m, winner, reason) in finished {
        let settle_res = store
            .lock()
            .map_err(|_| io::Error::new(io::ErrorKind::Other, "store lock poisoned"))
            .and_then(|mut st| {
                st.settle_olympiad_match_atomic(
                    m.cycle,
                    m.fight_type,
                    m.char_a_id,
                    m.char_b_id,
                    winner,
                    divisor,
                    m.started_epoch_ms,
                    epoch_now,
                )
            });
        let summary = match settle_res {
            Ok((delta, _w_after, _l_after)) => match winner {
                Some(w) => {
                    format!("Olympiad match ended ({reason}): winner={w}, delta={delta} pts.")
                }
                None => format!("Olympiad match ended in a draw ({reason})."),
            },
            Err(err) => {
                eprintln!(
                    "[olympiad] match settlement FAILED (match_id={}, a={}, b={}, winner={winner:?}): {err}",
                    m.id, m.char_a_id, m.char_b_id
                );
                format!("Olympiad match settlement error: {err}")
            }
        };
        let end_pkt = encode_ex_olympiad_match_end();
        let exit_mode = encode_ex_olympiad_mode(0);
        for (cid, ret) in [(m.char_a_id, m.return_a), (m.char_b_id, m.return_b)] {
            if state.char_to_conn.contains_key(&cid) {
                restore_full_vitals_and_revive(state, cid, outbound);
                teleport_olympiad_actor(world_data, store, state, cid, ret, outbound);
                teleported = true;
                if let Some(&conn_id) = state.char_to_conn.get(&cid) {
                    queue_send(&mut state.sessions, conn_id, &end_pkt, outbound);
                    queue_send(&mut state.sessions, conn_id, &exit_mode, outbound);
                    send_system_text(state, conn_id, &summary, outbound);
                }
            }
        }
        let mut keep_specs = Vec::new();
        for spec in std::mem::take(&mut state.sim.olympiad.spectators) {
            if spec.match_id == m.id {
                if let Some(&sc) = state.char_to_conn.get(&spec.char_id) {
                    let ret_obs = encode_observation_return(
                        spec.return_pos.0,
                        spec.return_pos.1,
                        spec.return_pos.2,
                    );
                    queue_send(&mut state.sessions, sc, &end_pkt, outbound);
                    queue_send(&mut state.sessions, sc, &ret_obs, outbound);
                    queue_send(&mut state.sessions, sc, &exit_mode, outbound);
                    teleport_olympiad_actor(world_data, store, state, spec.char_id, spec.return_pos, outbound);
                    teleported = true;
                    send_system_text(state, sc, &summary, outbound);
                }
            } else {
                keep_specs.push(spec);
            }
        }
        state.sim.olympiad.spectators = keep_specs;
    }
    if teleported {
        refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    }
}

fn pop_classed_pair(queue: &mut Vec<(i64, i32)>) -> Option<(i64, i64)> {
    let mut seen: HashMap<i32, usize> = HashMap::new();
    for (idx, &(_, cid)) in queue.iter().enumerate() {
        if let Some(&first_idx) = seen.get(&cid) {
            let b = queue.remove(idx).0;
            let a = queue.remove(first_idx).0;
            return Some((a, b));
        }
        seen.insert(cid, idx);
    }
    None
}

/// Drives Olympiad cache hydration, matchmaking, prep -> fighting transition,
/// settlement/cleanup, and monthly cycle rollover.
pub(super) fn tick_olympiad(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let epoch_now = state.epoch_now_ms();
    if !state.sim.olympiad.caches_hydrated {
        sync_all_caches_from_store(store, state);
        if let Ok(mut st) = store.lock() {
            match st.ensure_olympiad_cycle_end_ms(epoch_now.saturating_add(OLYMPIAD_CYCLE_DURATION_MS)) {
                Ok(end_ms) => state.sim.olympiad.cycle_end_ms = Some(end_ms),
                Err(err) => eprintln!("[olympiad] failed to initialize cycle_end_ms: {err}"),
            }
        }
        state.sim.olympiad.caches_hydrated = true;
    }
    if let Some(end_ms) = state.sim.olympiad.cycle_end_ms {
        if epoch_now >= end_ms {
            match settle_olympiad_cycle(
                world_data,
                store,
                state,
                aoi_radius,
                show_monster_level,
                outbound,
            ) {
                Ok(settlement) => {
                    state.sim.olympiad.cycle_end_ms =
                        Some(epoch_now.saturating_add(OLYMPIAD_CYCLE_DURATION_MS));
                    eprintln!(
                        "[olympiad] settled cycle {} -> {} ({} new heroes, {} cleared)",
                        settlement.completed_cycle,
                        settlement.new_cycle,
                        settlement.new_hero_ids.len(),
                        settlement.cleared_hero_ids.len()
                    );
                }
                Err(err) => {
                    eprintln!("[olympiad] cycle rollover FAILED: {err}");
                }
            }
        }
    }

    // Drop offline characters from queues before pairing.
    let online: HashSet<i64> = state.char_to_conn.keys().copied().collect();
    state
        .sim
        .olympiad
        .classed_queue
        .retain(|&(id, _)| online.contains(&id));
    state
        .sim
        .olympiad
        .non_classed_queue
        .retain(|id| online.contains(id));

    // Matchmaking only while competition window is open.
    if is_window_open(state) {
        while let Some(stadium_idx) = first_free_stadium(&state.sim.olympiad.matches) {
            if let Some((a, b)) = pop_classed_pair(&mut state.sim.olympiad.classed_queue) {
                start_match(
                    world_data,
                    store,
                    state,
                    "classed",
                    a,
                    b,
                    stadium_idx,
                    now_ms,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
            } else if state.sim.olympiad.non_classed_queue.len() >= 2 {
                let a = state.sim.olympiad.non_classed_queue.remove(0);
                let b = state.sim.olympiad.non_classed_queue.remove(0);
                start_match(
                    world_data,
                    store,
                    state,
                    "non_classed",
                    a,
                    b,
                    stadium_idx,
                    now_ms,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
            } else {
                break;
            }
        }
    }

    let prep_ms = (state.sim.config.olympiad.prep_seconds.max(1) as u64).saturating_mul(1000);
    let total_ms = prep_ms.saturating_add(
        (state.sim.config.olympiad.match_seconds.max(1) as u64).saturating_mul(1000),
    );
    let divisor = state.sim.olympiad.divisor;

    let mut finished: Vec<(OlympiadMatch, Option<i64>, &'static str)> = Vec::new();
    let mut started_fighting: Vec<OlympiadMatch> = Vec::new();
    let mut countdown_msgs: Vec<(i64, i64, i64)> = Vec::new();
    let mut hud_updates: Vec<OlympiadMatch> = Vec::new();

    let mut remaining = Vec::with_capacity(state.sim.olympiad.matches.len());
    for mut m in std::mem::take(&mut state.sim.olympiad.matches) {
        let elapsed = now_ms.saturating_sub(m.started_at_ms);
        if let Some(dead) = m.defeated_char_id {
            let winner = if dead == m.char_a_id {
                m.char_b_id
            } else {
                m.char_a_id
            };
            finished.push((m, Some(winner), "defeat"));
        } else if let Some(dc) = m.disconnected_char_id {
            let winner = if dc == m.char_a_id {
                m.char_b_id
            } else {
                m.char_a_id
            };
            finished.push((m, Some(winner), "disconnect"));
        } else if elapsed >= total_ms {
            let winner = if m.damage_a > m.damage_b {
                Some(m.char_a_id)
            } else if m.damage_b > m.damage_a {
                Some(m.char_b_id)
            } else {
                None
            };
            finished.push((m, winner, "timeout"));
        } else {
            if m.phase == OlympiadMatchPhase::Prep {
                if elapsed >= prep_ms {
                    m.phase = OlympiadMatchPhase::Fighting;
                    m.hud_dirty = false;
                    started_fighting.push(m.clone());
                } else {
                    let rem_sec = prep_ms.saturating_sub(elapsed).div_ceil(1000) as i64;
                    let milestone = matches!(rem_sec, 40 | 30 | 20 | 10 | 5 | 4 | 3 | 2 | 1);
                    if milestone && m.last_countdown_sec != Some(rem_sec) {
                        m.last_countdown_sec = Some(rem_sec);
                        countdown_msgs.push((m.char_a_id, m.char_b_id, rem_sec));
                    }
                }
            } else if m.hud_dirty {
                m.hud_dirty = false;
                hud_updates.push(m.clone());
            }
            remaining.push(m);
        }
    }
    state.sim.olympiad.matches = remaining;

    for (a, b, rem_sec) in countdown_msgs {
        let msg = format!("The match will start in {rem_sec} second(s).");
        if let Some(&ca) = state.char_to_conn.get(&a) {
            send_system_text(state, ca, &msg, outbound);
        }
        if let Some(&cb) = state.char_to_conn.get(&b) {
            send_system_text(state, cb, &msg, outbound);
        }
    }

    for m in started_fighting {
        let msg = "Fight!";
        if let Some(&ca) = state.char_to_conn.get(&m.char_a_id) {
            send_system_text(state, ca, msg, outbound);
        }
        if let Some(&cb) = state.char_to_conn.get(&m.char_b_id) {
            send_system_text(state, cb, msg, outbound);
        }
        broadcast_match_hud(state, &m, outbound);
    }

    for m in hud_updates {
        broadcast_match_hud(state, &m, outbound);
    }

    settle_and_return_matches(
        world_data,
        store,
        state,
        finished,
        divisor,
        epoch_now,
        aoi_radius,
        show_monster_level,
        outbound,
    );
}

/// Runs the monthly Olympiad cycle rollover atomically: drains and settles/cancels
/// all active matches first so no stale-cycle match writes into the reset season,
/// clears queues, impounds previous cycle hero weapons (`6611..=6621`), updates
/// hero caches, and refreshes online affected characters.
pub(super) fn settle_olympiad_cycle(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> io::Result<OlympiadCycleSettlement> {
    let params = state.sim.olympiad.params;
    let divisor = state.sim.olympiad.divisor;
    let now_ms = state.epoch_now_ms();
    // Drain and conclude any in-flight matches before resetting the season.
    let active_matches = std::mem::take(&mut state.sim.olympiad.matches);
    if !active_matches.is_empty() {
        let concluding: Vec<(OlympiadMatch, Option<i64>, &'static str)> = active_matches
            .into_iter()
            .map(|m| {
                let winner = if let Some(dead) = m.defeated_char_id {
                    Some(if dead == m.char_a_id { m.char_b_id } else { m.char_a_id })
                } else if let Some(dc) = m.disconnected_char_id {
                    Some(if dc == m.char_a_id { m.char_b_id } else { m.char_a_id })
                } else {
                    None
                };
                (m, winner, "cycle_end")
            })
            .collect();
        settle_and_return_matches(
            world_data,
            store,
            state,
            concluding,
            divisor,
            now_ms,
            aoi_radius,
            show_monster_level,
            outbound,
        );
    }
    let settlement = {
        let mut st = store
            .lock()
            .map_err(|_| io::Error::new(io::ErrorKind::Other, "store lock poisoned"))?;
        st.settle_olympiad_cycle_atomic(&params, now_ms)?
    };
    state.sim.olympiad.classed_queue.clear();
    state.sim.olympiad.non_classed_queue.clear();
    for cid in &settlement.cleared_hero_ids {
        state.sim.olympiad.active_heroes.remove(cid);
    }
    let mut refresh_ids: HashSet<i64> = HashSet::new();
    refresh_ids.extend(settlement.cleared_hero_ids.iter().copied());
    refresh_ids.extend(settlement.impounded_weapon_chars.iter().copied());
    for cid in refresh_ids {
        if let Some(&conn_id) = state.char_to_conn.get(&cid) {
            let send_items = settlement.impounded_weapon_chars.contains(&cid);
            refresh_actor_equipment_and_stats(
                world_data,
                store,
                state,
                conn_id,
                true,
                true,
                send_items,
                outbound,
            );
        }
    }
    Ok(settlement)
}

/// Builds a `(is_noble, is_hero)` pair for `PlayerStatContext`.
#[inline]
pub(super) fn actor_noble_hero_flags(state: &WorldState, char_id: i64) -> (bool, bool) {
    (is_noblesse(state, char_id), is_active_hero(state, char_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::packets::PlayerStatContext;
    use crate::game_server::npc_world::{NpcInstance, NpcWorld};
    use crate::game_server::{
        ActiveNpcTalk, ConnSession, EntitySpec, GameServerOptions, GroundItemWorld,
        SessionAdmissionBook, WorldSim, DEFAULT_SPATIAL_CELL_SIZE,
    };
    use crate::persistence::{AddItemSpec, NewCharacterSpec};
    use l2_c4_protocol::entity_responses::{
        encode_user_info, USER_INFO_F64S_LEN, USER_INFO_INTS_LEN,
    };
    use l2_hot_world_core::{HotWorldEngine, MultiRateClock};
    use l2_siege_core::olympiad::{OLYMPIAD_MATCH_SECONDS, OLYMPIAD_PREP_SECONDS};
    use l2_sim_clock::WallClock;
    use l2_spatial_core::SpatialGrid2D;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Condvar;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    struct LocalTempDir {
        path: std::path::PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2solo_olympiad_{tag}_{}_{seq}",
                std::process::id()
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

    fn test_runtime(tag: &str) -> (LocalTempDir, GameRuntime, u32, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new(tag);
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        for acc in ["headless_1", "headless_2", "headless_3", "headless_4"] {
            store.ensure_account(acc, "test").unwrap();
        }
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut world = WorldState {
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
        world.sim.olympiad.window_minute_override = Some(1200); // 20:00 (open)

        let mgr_tpl = Arc::clone(
            world_data
                .npc_templates
                .get(&GRAND_OLYMPIAD_MANAGER_NPC_ID)
                .expect("Grand Olympiad Manager template 8688 must exist in C4 data"),
        );
        let mon_tpl = Arc::clone(
            world_data
                .npc_templates
                .get(&MONUMENT_OF_HEROES_NPC_ID)
                .expect("Monument of Heroes template 8690 must exist in C4 data"),
        );
        assert_eq!(mgr_tpl.name, "Grand Olympiad Manager");
        assert_eq!(mon_tpl.name, "Monument of Heroes");
        let mgr_obj = spawn_oly_npc(&mut world, mgr_tpl, 147_472.0, -55_232.0, -2_728.0);
        let mon_obj = spawn_oly_npc(&mut world, mon_tpl, 147_408.0, -55_232.0, -2_728.0);

        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (temp, runtime, mgr_obj, mon_obj)
    }

    fn spawn_oly_npc(
        state: &mut WorldState,
        template: Arc<crate::data_loader::NpcTemplate>,
        x: f32,
        y: f32,
        z: f32,
    ) -> u32 {
        let obj_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: obj_id,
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
            x,
            y,
            z,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.aoi_grid.upsert(obj_id, f64::from(x), f64::from(y));
        state.npc_world.npcs.insert(
            obj_id,
            NpcInstance {
                id: obj_id,
                template,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: x as i32,
                home_y: y as i32,
                home_z: z as i32,
            },
        );
        obj_id
    }

    fn seed_player(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        account: &str,
        name: &str,
        level: i32,
        class_id: i32,
        x: f32,
        y: f32,
        z: f32,
    ) -> i64 {
        let ch = runtime
            .store
            .lock()
            .unwrap()
            .create_character(NewCharacterSpec {
                username: account.to_string(),
                name: name.to_string(),
                class_id,
                race: 0,
                sex: 0,
                hair: 0,
                hair_color: 0,
                face: 0,
                level,
                hp: 2000.0,
                max_hp: 2000.0,
                mp: 1000.0,
                max_mp: 1000.0,
                cp: 1000.0,
                max_cp: 1000.0,
                loc_x: x as i32,
                loc_y: y as i32,
                loc_z: z as i32,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .expect("create char");
        let entity_id = ch.id as u32;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id,
            flags: FLAG_ALIVE,
            hp: 2000.0,
            max_hp: 2000.0,
            mp: 1000.0,
            max_mp: 1000.0,
            cp: 1000.0,
            max_cp: 1000.0,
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
        state.aoi_grid.upsert(entity_id, f64::from(x), f64::from(y));
        let ctx = PlayerStatContext {
            expand_inventory_level: 0,
            use_computed_stats: true,
            private_store_type: 0,
            seated: false,
            walking: false,
            moving: false,
            mods: &l2_hot_combat_core::EffectStatModifiers::default(),
            abnormal_mask: 0,
            effects: &[],
            now_ms: state.wall_clock.now_ms(),
            pvp_flag: 0,
            siege_relation: 0,
            is_noble: is_noblesse(state, ch.id),
            is_hero: is_active_hero(state, ch.id),
            is_night: state.npc_world.last_is_night,
            mount_npc_id: 0,
            cubics: &[],
        };
        let (_, view, _, _, _) =
            super::super::packets::build_user_info_and_view_with_context(&ch, &runtime.world_data, &ctx);
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some(account.to_string());
        session.actor = Some(view);
        state.sessions.insert(conn_id, session);
        state.char_to_conn.insert(ch.id, conn_id);
        ch.id
    }

    fn set_talk(state: &mut WorldState, conn_id: u64, npc_obj: u32, npc_self_id: u32, name: &str) {
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: npc_self_id,
            object_id: npc_obj,
            name: name.to_string(),
            title: String::new(),
        });
    }

    fn action_failed_count(outbound: &[OutboundCmd]) -> usize {
        outbound
            .iter()
            .filter(|cmd| match cmd {
                OutboundCmd::Send(_, bytes) => bytes.len() >= 3 && bytes[2] == 0x25,
                _ => false,
            })
            .count()
    }

    /// `send_npc_html` always emits one trailing `ActionFailed` (`0x25`) per C4 convention;
    /// error paths explicitly emit a second `ActionFailed` after `SystemMessage`.
    fn has_action_failed(outbound: &[OutboundCmd]) -> bool {
        action_failed_count(outbound) >= 2
    }

    fn read_noble_hero(pkt: &[u8]) -> (u8, u8) {
        let marker = 0x00ff_ffffu32.to_le_bytes();
        let pos = pkt
            .windows(4)
            .rposition(|w| w == marker)
            .expect("name_color marker 0x00ffffff");
        (pkt[pos - 15], pkt[pos - 14])
    }

    fn find_opcode_payloads(outbound: &[OutboundCmd], conn_id: u64, opcode: u8) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, bytes) if *cid == conn_id && bytes.len() >= 3 && bytes[2] == opcode => {
                    Some(bytes[2..].to_vec())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn noblesse_grant_eligibility_and_idempotence() {
        let (_tmp, runtime, _, _) = test_runtime("noblesse");
        let mut state = runtime.state.lock().unwrap();
        let cid = seed_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "HeadlessChar1",
            76,
            88,
            147_470.0,
            -55_232.0,
            -2_728.0,
        );
        let mut out = Vec::new();
        // Negative: level 74
        let (elig, granted) =
            grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 74, true, &mut out)
                .unwrap();
        assert_eq!((elig, granted), (false, false));
        assert!(!is_noblesse(&state, cid));

        // Negative: path quest missing
        let (elig, granted) =
            grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 75, false, &mut out)
                .unwrap();
        assert_eq!((elig, granted), (false, false));
        assert!(!is_noblesse(&state, cid));

        // Positive: level 75 + path quest done
        let (elig, granted) =
            grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 75, true, &mut out)
                .unwrap();
        assert_eq!((elig, granted), (true, true));
        assert!(is_noblesse(&state, cid));
        {
            let st = runtime.store.lock().unwrap();
            let row = st.olympiad_noble(cid).unwrap().expect("noble row");
            assert!(row.is_noblesse);
            assert_eq!(row.olympiad_points, l2_siege_core::olympiad::OLYMPIAD_INITIAL_POINTS);
            let skills = st.skills_for_character(cid);
            assert_eq!(skills.len(), NOBLESSE_SKILL_IDS.len());
        }
        // UserInfo noble byte is 1!
        let ui = find_opcode_payloads(&out, 1, 0x04);
        assert!(!ui.is_empty(), "expected UserInfo after Noblesse grant");
        let last_ui = ui.last().unwrap();
        assert_eq!(read_noble_hero(last_ui).0, 1, "UserInfo noble flag must be 1");

        // Idempotent re-grant even when caller passes level 74 / quest false.
        let (elig, granted) =
            grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 74, false, &mut out)
                .unwrap();
        assert_eq!((elig, granted), (false, true));
        assert_eq!(runtime.store.lock().unwrap().skills_for_character(cid).len(), NOBLESSE_SKILL_IDS.len());
        assert!(noblesse_available_on_class(true, false, true));
        assert!(!noblesse_available_on_class(false, true, true));
    }

    #[test]
    fn olympiad_manager_bypass_guards_and_registration() {
        let (_tmp, runtime, mgr_obj, mon_obj) = test_runtime("guards");
        let mut state = runtime.state.lock().unwrap();
        let c1 = seed_player(
            &runtime, &mut state, 1, "headless_1", "HeadlessChar1", 76, 88, 147_472.0, -55_232.0, -2_728.0,
        );
        let c2 = seed_player(
            &runtime, &mut state, 2, "headless_2", "HeadlessChar2", 75, 88, 147_472.0, -55_232.0, -2_728.0,
        );
        let c3 = seed_player(
            &runtime, &mut state, 3, "headless_3", "HeadlessChar3", 76, 2, 147_472.0, -55_232.0, -2_728.0,
        );
        let mut out = Vec::new();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 75, true, &mut out).unwrap();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 2, 75, true, &mut out).unwrap();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 3, 75, true, &mut out).unwrap();

        // Wrong NPC (talking to monument for manager action).
        set_talk(&mut state, 1, mon_obj, MONUMENT_OF_HEROES_NPC_ID, "Monument of Heroes");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        assert!(has_action_failed(&out), "wrong NPC must fail");
        assert!(!is_queued(&state, c1));

        // Too far (3D distance > 250 via Z).
        set_talk(&mut state, 1, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        let _ = state.hot_world.set_position(c1 as u32, 147_472.0, -55_232.0, -2_470.0); // dz = 258
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        assert!(has_action_failed(&out), "3D distance > 250 must fail");
        let _ = state.hot_world.set_position(c1 as u32, 147_472.0, -55_232.0, -2_728.0);

        // Dead player.
        let _ = state.hot_world.set_flags(c1 as u32, 0);
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        assert!(has_action_failed(&out), "dead player must fail");
        let _ = state.hot_world.set_flags(c1 as u32, FLAG_ALIVE);

        // Busy player (private store).
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        assert!(has_action_failed(&out), "busy player must fail");
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 0;

        // Closed competition window (19:59).
        state.sim.olympiad.window_minute_override = Some(1199);
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        assert!(has_action_failed(&out), "closed window must fail");
        state.sim.olympiad.window_minute_override = Some(1200);

        // Level 75 noble rejected (Olympiad requires 76).
        set_talk(&mut state, 2, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 2, &["olympiad", "register-nonclassed"], &mut out);
        assert!(has_action_failed(&out), "level 75 must fail Olympiad entry");
        assert!(!is_queued(&state, c2));

        // Non-3rd-class Lv76 noble rejected.
        set_talk(&mut state, 3, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 3, &["olympiad", "register-nonclassed"], &mut out);
        assert!(has_action_failed(&out), "non-3rd-class must fail Olympiad entry");
        assert!(!is_queued(&state, c3));

        // Positive control: eligible Lv76 3rd-class noble registers & unregisters.
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-classed"], &mut out);
        assert!(!has_action_failed(&out), "eligible noble must register");
        assert!(is_queued(&state, c1));

        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "unregister"], &mut out);
        assert!(!has_action_failed(&out));
        assert!(!is_queued(&state, c1));
    }

    #[test]
    fn match_lifecycle_defeat_disconnect_timeout_and_point_conservation() {
        let (_tmp, runtime, mgr_obj, _) = test_runtime("match");
        let mut state = runtime.state.lock().unwrap();
        let a = seed_player(
            &runtime, &mut state, 1, "headless_1", "HeadlessChar1", 76, 88, 147_472.0, -55_232.0, -2_728.0,
        );
        let b = seed_player(
            &runtime, &mut state, 2, "headless_2", "HeadlessChar2", 76, 88, 147_472.0, -55_232.0, -2_728.0,
        );
        let outsider = seed_player(
            &runtime, &mut state, 3, "headless_3", "HeadlessChar3", 76, 88, 147_472.0, -55_232.0, -2_728.0,
        );
        let mut out = Vec::new();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 75, true, &mut out).unwrap();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 2, 75, true, &mut out).unwrap();
        set_talk(&mut state, 1, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        set_talk(&mut state, 2, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-classed"], &mut out);
        handle_bypass_olympiad(&runtime, &mut state, 2, &["olympiad", "register-classed"], &mut out);

        let aoi_r = runtime.opts.aoi_radius;
        let show_lvl = runtime.opts.show_monster_level;
        // Seed initial town AOI so outsider and fighters see each other before teleport.
        refresh_all_aoi(&mut state, aoi_r, show_lvl, &mut out);
        assert!(state.sessions[&1].known_actors.contains(&outsider), "a sees outsider in town");
        assert!(state.sessions[&3].known_actors.contains(&a), "outsider sees a in town");

        // Positive control outside match: trade request works before entering stadium.
        out.clear();
        runtime.on_trade_request(&mut state, 1, outsider as i32, &mut out);
        assert_eq!(action_failed_count(&out), 0, "trade request allowed outside Olympiad");
        if let Some(s) = state.sessions.get_mut(&1) {
            s.outgoing_trade_request = None;
        }
        if let Some(s) = state.sessions.get_mut(&3) {
            s.pending_trade_request = None;
        }

        let t0 = 10_000u64;
        out.clear();
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0, aoi_r, show_lvl, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert!(is_in_active_olympiad_match(&state, a));
        assert!(is_in_active_olympiad_match(&state, b));
        assert!(is_in_olympiad_prep(&state, a));

        // Stadium AOI mutual visibility & town viewer cleared.
        assert!(state.sessions[&1].known_actors.contains(&b), "a sees b in stadium");
        assert!(state.sessions[&2].known_actors.contains(&a), "b sees a in stadium");
        assert!(!state.sessions[&1].known_actors.contains(&outsider), "a dropped town outsider");
        assert!(!state.sessions[&3].known_actors.contains(&a), "town outsider dropped a");
        assert!(!state.sessions[&3].known_actors.contains(&b), "town outsider dropped b");

        // Trade request, gatekeeper teleport, and Prep movement blocked while in match.
        out.clear();
        runtime.on_trade_request(&mut state, 1, b as i32, &mut out);
        assert_eq!(action_failed_count(&out), 1, "trade request blocked in Olympiad");

        let gk_tpl = Arc::clone(
            runtime
                .world_data
                .npc_templates
                .get(&8275)
                .expect("Gatekeeper Tatiana 8275"),
        );
        let gk_obj = spawn_oly_npc(&mut state, gk_tpl, 147_472.0, -55_232.0, -2_728.0);
        set_talk(&mut state, 1, gk_obj, 8275, "Tatiana");
        out.clear();
        super::super::teleport::handle_bypass_gatekeeper_teleport(
            &runtime,
            &mut state,
            1,
            &["gatekeeper-teleport", "132"],
            &mut out,
        );
        assert_eq!(action_failed_count(&out), 1, "gatekeeper teleport blocked in Olympiad");
        set_talk(&mut state, 1, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");

        let (sx, sy) = {
            let s = state.hot_world.get_entity(a as u32).unwrap();
            (s.x, s.y)
        };
        out.clear();
        super::super::movement::start_player_move_to(
            &mut state,
            1,
            sx as i32 + 200,
            sy as i32,
            -3030,
            &runtime.world_data.water_zones,
            &mut out,
        );
        assert!(out.is_empty(), "movement blocked during Olympiad Prep");

        // Prep blocks participant combat and blocks outsiders.
        assert_eq!(check_olympiad_interaction(&state, a as u32, b as u32), Some((false, true)));
        assert_eq!(check_olympiad_interaction(&state, outsider as u32, a as u32), Some((false, true)));

        // Advance past prep (45s) -> Fighting!
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0 + (OLYMPIAD_PREP_SECONDS as u64) * 1000, aoi_r, show_lvl, &mut out);
        assert!(!is_in_olympiad_prep(&state, a));
        assert_eq!(check_olympiad_interaction(&state, a as u32, b as u32), Some((true, true)));
        assert_eq!(check_olympiad_interaction(&state, outsider as u32, a as u32), Some((false, true)));

        // Positive control: movement allowed during Fighting.
        out.clear();
        super::super::movement::start_player_move_to(
            &mut state,
            1,
            sx as i32 + 200,
            sy as i32,
            -3030,
            &runtime.world_data.water_zones,
            &mut out,
        );
        assert!(!out.is_empty(), "movement allowed during Olympiad Fighting");

        // Combat defeat -> A wins, B defeated.
        on_player_damage(&mut state, a as u32, b as u32, 500);
        on_player_death(&mut state, b as u32, a as u32);
        let _ = state.hot_world.set_flags(b as u32, 0);
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0 + 50_000, aoi_r, show_lvl, &mut out);
        assert!(state.sim.olympiad.matches.is_empty());
        assert_ne!(state.hot_world.get_entity(b as u32).unwrap().flags & FLAG_ALIVE, 0, "loser revived");
        // Town viewer restored after return teleport.
        assert!(state.sessions[&3].known_actors.contains(&a), "outsider sees a again after return");
        assert!(state.sessions[&3].known_actors.contains(&b), "outsider sees b again after return");
        {
            let st = runtime.store.lock().unwrap();
            let na = st.olympiad_noble(a).unwrap().unwrap();
            let nb = st.olympiad_noble(b).unwrap().unwrap();
            // 18 vs 18, divisor 3 => delta 6 => A=24, B=12 (sum 36 conserved!)
            assert_eq!(na.olympiad_points, 24);
            assert_eq!(nb.olympiad_points, 12);
            assert_eq!(na.olympiad_points + nb.olympiad_points, 36);
            assert_eq!((na.competitions_done, na.competitions_won, na.competitions_lost), (1, 1, 0));
            assert_eq!((nb.competitions_done, nb.competitions_won, nb.competitions_lost), (1, 0, 1));
            let fights = st.list_olympiad_fights(None).unwrap();
            assert_eq!(fights.len(), 1);
            assert_eq!(fights[0].winner_id, Some(a));
            assert_eq!(fights[0].point_delta, 6);
            assert_eq!(fights[0].fight_type, "classed");
        }

        // Second match: timeout with damage tiebreak (B deals more -> B wins).
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        handle_bypass_olympiad(&runtime, &mut state, 2, &["olympiad", "register-nonclassed"], &mut out);
        let t1 = 100_000u64;
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t1, aoi_r, show_lvl, &mut out);
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t1 + (OLYMPIAD_PREP_SECONDS as u64) * 1000, aoi_r, show_lvl, &mut out);
        on_player_damage(&mut state, a as u32, b as u32, 100);
        on_player_damage(&mut state, b as u32, a as u32, 400);
        tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            t1 + ((OLYMPIAD_PREP_SECONDS + OLYMPIAD_MATCH_SECONDS) as u64) * 1000,
            aoi_r,
            show_lvl,
            &mut out,
        );
        {
            let st = runtime.store.lock().unwrap();
            let na = st.olympiad_noble(a).unwrap().unwrap();
            let nb = st.olympiad_noble(b).unwrap().unwrap();
            // min(24, 12) / 3 = 4 => B=16, A=20
            assert_eq!((na.olympiad_points, nb.olympiad_points), (20, 16));
            assert_eq!(st.list_olympiad_fights(None).unwrap().len(), 2);
        }

        // Third match: exact tie timeout -> draw (no point delta).
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        handle_bypass_olympiad(&runtime, &mut state, 2, &["olympiad", "register-nonclassed"], &mut out);
        let t2 = 500_000u64;
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t2, aoi_r, show_lvl, &mut out);
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t2 + (OLYMPIAD_PREP_SECONDS as u64) * 1000, aoi_r, show_lvl, &mut out);
        tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            t2 + ((OLYMPIAD_PREP_SECONDS + OLYMPIAD_MATCH_SECONDS) as u64) * 1000,
            aoi_r,
            show_lvl,
            &mut out,
        );
        {
            let st = runtime.store.lock().unwrap();
            let na = st.olympiad_noble(a).unwrap().unwrap();
            let nb = st.olympiad_noble(b).unwrap().unwrap();
            assert_eq!((na.olympiad_points, nb.olympiad_points), (20, 16));
            let fights = st.list_olympiad_fights(None).unwrap();
            assert_eq!(fights.len(), 3);
            assert_eq!(fights[2].winner_id, None);
            assert_eq!(fights[2].point_delta, 0);
        }

        // Fourth match: disconnect forfeit -> A disconnects, B wins.
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        handle_bypass_olympiad(&runtime, &mut state, 2, &["olympiad", "register-nonclassed"], &mut out);
        let t3 = 900_000u64;
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t3, aoi_r, show_lvl, &mut out);
        on_session_removed(&mut state, 1);
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t3 + 1_000, aoi_r, show_lvl, &mut out);
        {
            let st = runtime.store.lock().unwrap();
            let na = st.olympiad_noble(a).unwrap().unwrap();
            let nb = st.olympiad_noble(b).unwrap().unwrap();
            // min(20, 16) / 3 = 5 => A=15, B=21
            assert_eq!((na.olympiad_points, nb.olympiad_points), (15, 21));
        }
    }

    #[test]
    fn gate_pass_exchange_and_rollbacks() {
        let (_tmp, runtime, mgr_obj, _) = test_runtime("exchange");
        let mut state = runtime.state.lock().unwrap();
        let c1 = seed_player(
            &runtime, &mut state, 1, "headless_1", "HeadlessChar1", 76, 88, 147_472.0, -55_232.0, -2_728.0,
        );
        let mut out = Vec::new();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 75, true, &mut out).unwrap();
        set_talk(&mut state, 1, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");

        // Verify <= 40 rejected via bypass (points currently 18).
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "exchange"], &mut out);
        assert!(has_action_failed(&out), "points <= 40 must be rejected");
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.olympiad_noble(c1).unwrap().unwrap().olympiad_points, 18);
            assert!(st.character_by_id(c1).unwrap().items.is_empty());
        }

        let temp2 = LocalTempDir::new("exchange_db");
        let (mut st, _) = WorldStore::open(&temp2.path.join("world.sqlite")).unwrap();
        st.ensure_account("headless_1", "test").unwrap();
        let ch = st
            .create_character(NewCharacterSpec {
                username: "headless_1".into(),
                name: "HeadlessChar1".into(),
                class_id: 88,
                race: 0,
                sex: 0,
                hair: 0,
                hair_color: 0,
                face: 0,
                level: 76,
                hp: 1000.0,
                max_hp: 1000.0,
                mp: 1000.0,
                max_mp: 1000.0,
                cp: 1000.0,
                max_cp: 1000.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        st.ensure_olympiad_noble_atomic(ch.id, 88, "HeadlessChar1", true, 1).unwrap();
        let set_pts = |db_path: &Path, cid: i64, pts: i64| {
            let conn = rusqlite::Connection::open(db_path).unwrap();
            conn.execute(
                "UPDATE olympiad_nobles SET olympiad_points = ?1 WHERE char_id = ?2",
                rusqlite::params![pts, cid],
            )
            .unwrap();
        };
        let dbp = temp2.path.join("world.sqlite");

        set_pts(&dbp, ch.id, 40);
        assert!(st.exchange_olympiad_points_atomic(ch.id, NOBLESSE_GATE_PASS_ITEM_ID, NOBLESSE_GATE_PASS_NAME, 80, 1000.0, 0.0, 2).is_err());
        assert_eq!(st.olympiad_noble(ch.id).unwrap().unwrap().olympiad_points, 40);

        // Overweight rollback
        set_pts(&dbp, ch.id, 41);
        assert!(st.exchange_olympiad_points_atomic(ch.id, NOBLESSE_GATE_PASS_ITEM_ID, NOBLESSE_GATE_PASS_NAME, 80, 100.0, 1.0, 2).is_err());
        assert_eq!(st.olympiad_noble(ch.id).unwrap().unwrap().olympiad_points, 41);

        // Full inventory rollback (1 non-pass item occupying slot 1 of 1).
        st.add_item(
            ch.id,
            AddItemSpec {
                self_id: 1,
                name: "Short Sword".into(),
                amount: 1,
                enchant: 0,
                slot: 0,
                stackable: false,
            },
        )
        .unwrap();
        assert!(st.exchange_olympiad_points_atomic(ch.id, NOBLESSE_GATE_PASS_ITEM_ID, NOBLESSE_GATE_PASS_NAME, 1, 1000.0, 0.0, 2).is_err(), "full bag must reject and roll back");
        assert_eq!(st.olympiad_noble(ch.id).unwrap().unwrap().olympiad_points, 41);

        // Positive control: enough slots credits 41_000 Gate Passes and debits 41 pts.
        assert!(st.exchange_olympiad_points_atomic(ch.id, NOBLESSE_GATE_PASS_ITEM_ID, NOBLESSE_GATE_PASS_NAME, 80, 1000.0, 0.0, 2).is_ok());
        assert_eq!(st.olympiad_noble(ch.id).unwrap().unwrap().olympiad_points, 0);
        set_pts(&dbp, ch.id, 2500);
        assert!(st.exchange_olympiad_points_atomic(ch.id, NOBLESSE_GATE_PASS_ITEM_ID, NOBLESSE_GATE_PASS_NAME, 80, 1000.0, 0.0, 3).is_ok());
        assert_eq!(st.olympiad_noble(ch.id).unwrap().unwrap().olympiad_points, 500);
        let pass_total: i64 = st
            .character_by_id(ch.id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == NOBLESSE_GATE_PASS_ITEM_ID)
            .map(|i| i.amount)
            .sum();
        assert_eq!(pass_total, 2_041_000);

        // Existing Gate Pass stack near i32::MAX requires an extra slot for overflow.
        {
            let conn = rusqlite::Connection::open(&dbp).unwrap();
            conn.execute(
                "UPDATE items SET amount = ?1 WHERE characterId = ?2 AND selfId = ?3",
                rusqlite::params![i64::from(i32::MAX) - 10, ch.id, i64::from(NOBLESSE_GATE_PASS_ITEM_ID)],
            )
            .unwrap();
        }
        set_pts(&dbp, ch.id, 41); // 41_000 passes > 10 room => needs 1 extra slot (used_slots = 2).
        assert!(
            st.exchange_olympiad_points_atomic(
                ch.id,
                NOBLESSE_GATE_PASS_ITEM_ID,
                NOBLESSE_GATE_PASS_NAME,
                2,
                1000.0,
                0.0,
                4,
            )
            .is_err(),
            "overflow past i32::MAX must reject when no extra slot exists"
        );
        assert_eq!(st.olympiad_noble(ch.id).unwrap().unwrap().olympiad_points, 41);
        assert!(
            st.exchange_olympiad_points_atomic(
                ch.id,
                NOBLESSE_GATE_PASS_ITEM_ID,
                NOBLESSE_GATE_PASS_NAME,
                3,
                1000.0,
                0.0,
                5,
            )
            .is_ok(),
            "overflow past i32::MAX must succeed when extra slot is available"
        );
        assert_eq!(st.olympiad_noble(ch.id).unwrap().unwrap().olympiad_points, 0);
        let pass_rows: Vec<i64> = st
            .character_by_id(ch.id)
            .unwrap()
            .items
            .into_iter()
            .filter(|i| i.self_id == NOBLESSE_GATE_PASS_ITEM_ID)
            .map(|i| i.amount)
            .collect();
        assert_eq!(pass_rows.len(), 2);
        assert_eq!(pass_rows.iter().sum::<i64>(), i64::from(i32::MAX) - 10 + 41_000);
    }

    #[test]
    fn monthly_cycle_monument_hero_aura_weapons_and_policy_flags() {
        let (tmp, runtime, mgr_obj, mon_obj) = test_runtime("hero_lifecycle");
        let mut state = runtime.state.lock().unwrap();
        let h1 = seed_player(
            &runtime, &mut state, 1, "headless_1", "HeadlessChar1", 76, 88, 147_408.0, -55_232.0, -2_728.0,
        );
        let h2 = seed_player(
            &runtime, &mut state, 2, "headless_2", "HeadlessChar2", 76, 88, 147_408.0, -55_232.0, -2_728.0,
        );
        let t1 = seed_player(
            &runtime, &mut state, 3, "headless_3", "HeadlessChar3", 76, 89, 147_408.0, -55_232.0, -2_728.0,
        );
        let t2 = seed_player(
            &runtime, &mut state, 4, "headless_4", "HeadlessChar4", 76, 89, 147_408.0, -55_232.0, -2_728.0,
        );
        let mut out = Vec::new();
        for conn in 1..=4 {
            grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, conn, 75, true, &mut out).unwrap();
        }
        // Populate points & matches:
        // class 88: h1 (300 pts, 6 matches, 3 wins) beats h2 (150 pts, 5 matches, 2 wins)
        // class 89: exact tie t1 vs t2 (200 pts, 5 matches) -> NO hero!
        {
            let conn = rusqlite::Connection::open(tmp.path.join("world.sqlite")).unwrap();
            for (cid, pts, done, won) in [
                (h1, 300, 6, 3),
                (h2, 150, 5, 2),
                (t1, 200, 5, 2),
                (t2, 200, 5, 3),
            ] {
                conn.execute(
                    "UPDATE olympiad_nobles SET olympiad_points = ?1, competitions_done = ?2, \
                     competitions_won = ?3 WHERE char_id = ?4",
                    rusqlite::params![pts, done, won, cid],
                )
                .unwrap();
            }
        }

        let aoi_r = runtime.opts.aoi_radius;
        let show_lvl = runtime.opts.show_monster_level;
        // Seed an active match before cycle rollover; rollover must settle/clear it before reset.
        state.sim.olympiad.matches.push(OlympiadMatch {
            id: 99,
            cycle: 1,
            fight_type: "non_classed",
            stadium_idx: 0,
            char_a_id: h1,
            char_b_id: h2,
            return_a: (147_408, -55_232, -2_728, 0),
            return_b: (147_408, -55_232, -2_728, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: 1,
            started_epoch_ms: 1,
            phase: OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
        });
        let settlement = settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            aoi_r,
            show_lvl,
            &mut out,
        )
        .unwrap();
        assert!(
            state.sim.olympiad.matches.is_empty(),
            "cycle rollover must drain active matches before resetting season"
        );
        assert_eq!(
            runtime.store.lock().unwrap().list_olympiad_fights(Some(1)).unwrap().len(),
            1,
            "drained match must be recorded in completed cycle 1"
        );
        assert_eq!(settlement.completed_cycle, 1);
        assert_eq!(settlement.new_cycle, 2);
        assert_eq!(settlement.new_hero_ids, vec![h1], "class 89 exact tie must yield no hero");
        {
            let st = runtime.store.lock().unwrap();
            let n1 = st.olympiad_noble(h1).unwrap().unwrap();
            assert_eq!((n1.olympiad_points, n1.previous_point, n1.hero_win_count, n1.competitions_done), (0, 300, 1, 0));
            let n2 = st.olympiad_noble(h2).unwrap().unwrap();
            assert_eq!((n2.olympiad_points, n2.previous_point, n2.hero_win_count), (0, 150, 0));
            assert!(st.hero_by_char(t1).unwrap().is_none());
            assert!(st.hero_by_char(t2).unwrap().is_none());
            let hr = st.hero_by_char(h1).unwrap().expect("h1 hero row");
            assert!(hr.stand_by && !hr.abilities_active && hr.weapon_item_id.is_none());
        }

        // Non-hero rejected at Monument of Heroes.
        set_talk(&mut state, 2, mon_obj, MONUMENT_OF_HEROES_NPC_ID, "Monument of Heroes");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 2, &["olympiad", "activate"], &mut out);
        assert!(has_action_failed(&out), "non-hero activate must fail");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 2, &["olympiad", "claim-weapon", "6611"], &mut out);
        assert!(has_action_failed(&out), "non-hero weapon claim must fail");

        // Standby bonus gate (disabled vs enabled vs duplicate).
        set_talk(&mut state, 1, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "standby-bonus"], &mut out);
        assert!(has_action_failed(&out), "promotion disabled must reject standby bonus");
        state.sim.olympiad.promotion_enabled = true;
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "standby-bonus"], &mut out);
        assert!(!has_action_failed(&out), "promotion enabled must grant standby bonus");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "standby-bonus"], &mut out);
        assert!(has_action_failed(&out), "duplicate standby bonus claim must fail");

        // Activate Hero at Monument -> hero aura byte == 1 in UserInfo!
        set_talk(&mut state, 1, mon_obj, MONUMENT_OF_HEROES_NPC_ID, "Monument of Heroes");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "activate"], &mut out);
        assert!(!has_action_failed(&out));
        assert!(is_active_hero(&state, h1));
        let uis = find_opcode_payloads(&out, 1, 0x04);
        let ui = uis.last().expect("UserInfo emitted on activate");
        assert_eq!(read_noble_hero(ui).1, 1, "UserInfo hero aura byte must be 1");

        // Sanity check direct encode_user_info matches tail layout.
        let mut raw_ui = [0i32; USER_INFO_INTS_LEN];
        raw_ui[93] = 1;
        let encoded = encode_user_info(&raw_ui, &[0.0; USER_INFO_F64S_LEN], "a", "b", &[]);
        assert_eq!(read_noble_hero(&encoded).1, 1);

        // Hero weapon claim (6611), invalid ID rejected, duplicate rejected!
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "claim-weapon", "6610"], &mut out);
        assert!(has_action_failed(&out), "6610 is not a hero weapon");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "claim-weapon", "6611"], &mut out);
        assert!(!has_action_failed(&out), "6611 claim must succeed");
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "claim-weapon", "6612"], &mut out);
        assert!(has_action_failed(&out), "duplicate hero weapon claim must fail");

        // Hero weapon item policy flags (positive control on normal sword 1).
        for wid in 6611u32..=6621 {
            assert!(is_hero_weapon_untradeable(wid));
            assert!(is_hero_weapon_undroppable(wid));
            assert!(is_hero_weapon_indestructible(wid));
            assert!(is_hero_weapon_unenchantable(wid));
            assert!(l2_siege_core::olympiad::is_hero_weapon_id(i64::from(wid)));
        }
        assert!(!is_hero_weapon_untradeable(1));
        assert!(!is_hero_weapon_undroppable(1));
        assert!(!is_hero_weapon_indestructible(1));
        assert!(!is_hero_weapon_unenchantable(1));
        assert!(!l2_siege_core::olympiad::is_hero_weapon_id(1));

        // Real handler contract test: on_trash_item rejects Hero weapon 6611 while allowing normal sword 1.
        let (hero_wpn_db_id, normal_sword_db_id) = {
            let mut st = runtime.store.lock().unwrap();
            let sword = st
                .add_item(
                    h1,
                    AddItemSpec {
                        self_id: 1,
                        name: "Short Sword".into(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap()
                .pop()
                .unwrap();
            let hwpn = st
                .character_by_id(h1)
                .unwrap()
                .items
                .into_iter()
                .find(|i| i.self_id == 6611)
                .unwrap();
            (hwpn.id, sword.id)
        };
        out.clear();
        runtime.on_trash_item(&mut state, 1, hero_wpn_db_id as i32, 1, &mut out);
        assert_eq!(action_failed_count(&out), 1, "on_trash_item must emit ActionFailed for Hero weapon 6611");
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(h1)
                .unwrap()
                .items
                .iter()
                .any(|i| i.id == hero_wpn_db_id),
            "Hero weapon 6611 must remain in inventory"
        );
        out.clear();
        runtime.on_trash_item(&mut state, 1, normal_sword_db_id as i32, 1, &mut out);
        assert_eq!(action_failed_count(&out), 0, "on_trash_item positive control on sword 1");
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(h1)
                .unwrap()
                .items
                .iter()
                .all(|i| i.id != normal_sword_db_id),
            "normal sword 1 must be deleted"
        );

        // Real handler contract test: NPC sell rejects Hero weapon 6611 while accepting normal sword 1.
        let sell_sword_id = {
            let mut st = runtime.store.lock().unwrap();
            let sword = st
                .add_item(
                    h1,
                    AddItemSpec {
                        self_id: 1,
                        name: "Short Sword".into(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap()
                .pop()
                .unwrap();
            let hwpn = st
                .character_by_id(h1)
                .unwrap()
                .items
                .into_iter()
                .find(|i| i.id == hero_wpn_db_id)
                .unwrap();
            assert!(!super::super::shop::can_sell_item(&runtime.world_data, &hwpn));
            assert!(super::super::shop::can_sell_item(&runtime.world_data, &sword));
            sword.id
        };
        let lector_tpl = Arc::clone(
            runtime
                .world_data
                .npc_templates
                .get(&7001)
                .expect("Merchant Lector 7001"),
        );
        let lector_obj = spawn_oly_npc(&mut state, lector_tpl, 147_408.0, -55_232.0, -2_728.0);
        set_talk(&mut state, 1, lector_obj, 7001, "Lector");
        let mut sell_items = HashMap::new();
        sell_items.insert(hero_wpn_db_id, (6611u32, 100i64));
        sell_items.insert(sell_sword_id, (1u32, 100i64));
        state.sessions.get_mut(&1).unwrap().active_npc_sell_shop =
            Some(super::super::shop::ActiveNpcSellShop {
                npc_self_id: 7001,
                npc_object_id: lector_obj,
                items: sell_items,
            });
        out.clear();
        runtime.on_sell(
            &mut state,
            1,
            Some(vec![hero_wpn_db_id as i32, 6611, 1]),
            &mut out,
        );
        assert_eq!(action_failed_count(&out), 1, "on_sell must reject Hero weapon 6611");
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(h1)
                .unwrap()
                .items
                .iter()
                .any(|i| i.id == hero_wpn_db_id),
            "Hero weapon 6611 must remain after rejected sell"
        );
        // Positive control: sell normal sword 1.
        let mut sell_ok = HashMap::new();
        sell_ok.insert(sell_sword_id, (1u32, 100i64));
        state.sessions.get_mut(&1).unwrap().active_npc_sell_shop =
            Some(super::super::shop::ActiveNpcSellShop {
                npc_self_id: 7001,
                npc_object_id: lector_obj,
                items: sell_ok,
            });
        out.clear();
        runtime.on_sell(
            &mut state,
            1,
            Some(vec![sell_sword_id as i32, 1, 1]),
            &mut out,
        );
        assert_eq!(action_failed_count(&out), 0, "on_sell positive control on sword 1");
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(h1)
                .unwrap()
                .items
                .iter()
                .all(|i| i.id != sell_sword_id),
            "normal sword 1 must be sold"
        );
        set_talk(&mut state, 1, mon_obj, MONUMENT_OF_HEROES_NPC_ID, "Monument of Heroes");

        // Cycle boundary rollover impounds old hero weapon & clears active aura!
        let next_settlement = settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            aoi_r,
            show_lvl,
            &mut out,
        )
        .unwrap();
        assert_eq!(next_settlement.cleared_hero_ids, vec![h1]);
        assert_eq!(next_settlement.impounded_weapon_chars, vec![h1]);
        assert!(!is_active_hero(&state, h1));
        {
            let st = runtime.store.lock().unwrap();
            assert!(st.hero_by_char(h1).unwrap().is_none());
            assert!(st
                .character_by_id(h1)
                .unwrap()
                .items
                .iter()
                .all(|i| !l2_siege_core::olympiad::is_hero_weapon_id(i64::from(i.self_id))));
        }

        // Return-weapon path on a fresh hero cycle (non-empty weapon impound -> standby).
        {
            let conn = rusqlite::Connection::open(tmp.path.join("world.sqlite")).unwrap();
            conn.execute(
                "UPDATE olympiad_nobles SET olympiad_points = 250, competitions_done = 5, \
                 competitions_won = 2 WHERE char_id = ?1",
                rusqlite::params![h1],
            )
            .unwrap();
        }
        settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            aoi_r,
            show_lvl,
            &mut out,
        )
        .unwrap();
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "activate"], &mut out);
        assert!(!has_action_failed(&out));
        assert!(is_active_hero(&state, h1));
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "claim-weapon", "6621"], &mut out);
        assert!(!has_action_failed(&out));
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "return-weapon"], &mut out);
        assert!(!has_action_failed(&out));
        assert!(!is_active_hero(&state, h1), "returning weapon disables abilities");
        let st = runtime.store.lock().unwrap();
        let hr = st.hero_by_char(h1).unwrap().expect("still hero in standby");
        assert!(hr.stand_by && !hr.abilities_active && hr.weapon_item_id.is_none());
    }

    #[test]
    fn olympiad_blocks_queued_boarding_and_detaches_sailing_passenger() {
        let (_tmp, runtime, mgr_obj, _) = test_runtime("boat_detach");
        let mut state = runtime.state.lock().unwrap();
        let a = seed_player(
            &runtime, &mut state, 1, "headless_1", "HeadlessChar1", 76, 88, -96_041.0, 261_133.0, -3_484.0,
        );
        let b = seed_player(
            &runtime, &mut state, 2, "headless_2", "HeadlessChar2", 76, 88, -96_041.0, 261_133.0, -3_484.0,
        );
        let outsider = seed_player(
            &runtime, &mut state, 3, "headless_3", "HeadlessChar3", 76, 88, -96_041.0, 261_133.0, -3_484.0,
        );
        let mut out = Vec::new();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 75, true, &mut out).unwrap();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 2, 75, true, &mut out).unwrap();
        // Move Grand Olympiad Manager near dock so registration passes talk-distance guard.
        if let Some(npc) = state.npc_world.npcs.get_mut(&mgr_obj) {
            npc.home_x = -96_041;
            npc.home_y = 261_133;
            npc.home_z = -3_484;
        }
        let _ = state.hot_world.set_position(mgr_obj, -96_041.0, 261_133.0, -3_484.0);
        set_talk(&mut state, 1, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "register-nonclassed"], &mut out);
        assert!(is_queued(&state, a));

        // 1. Queued Noblesse cannot board a docked boat.
        out.clear();
        runtime.on_get_on_vehicle(&mut state, 1, super::super::vehicles::BOAT_TI_GLUDIN_ID, 0, 0, 0, &mut out);
        assert_eq!(action_failed_count(&out), 1, "queued Olympiad player must be rejected from boarding");
        assert_eq!(state.sim.vehicles.boat_id_for_char(a), 0);

        // Positive control: unqueued outsider can board the same docked boat.
        out.clear();
        runtime.on_get_on_vehicle(&mut state, 3, super::super::vehicles::BOAT_TI_GLUDIN_ID, 10, -10, 0, &mut out);
        assert_eq!(state.sim.vehicles.boat_id_for_char(outsider), super::super::vehicles::BOAT_TI_GLUDIN_ID);

        // 2. Defense-in-depth: if a player with a ticket is already aboard a sailing boat when
        //    start_match fires, detach them, emit GetOffVehicle (0x5d), save dry-land kick_pos
        //    as return_a, and ensure subsequent tick_vehicles leaves them inside the stadium.
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "unregister"], &mut out);
        assert!(!is_queued(&state, a));
        {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                a,
                AddItemSpec {
                    self_id: 1074,
                    name: "Boat Ticket: Talking Island to Gludin".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        out.clear();
        runtime.on_get_on_vehicle(&mut state, 1, super::super::vehicles::BOAT_TI_GLUDIN_ID, 25, -15, 0, &mut out);
        assert_eq!(state.sim.vehicles.boat_id_for_char(a), super::super::vehicles::BOAT_TI_GLUDIN_ID);

        // Advance boat past dock wait and sail westward into mid-ocean.
        super::super::vehicles::tick_vehicles(&runtime.world_data, &runtime.store, &mut state, 61_000, 0.5, &mut out);
        for step in 1..=20 {
            super::super::vehicles::tick_vehicles(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                61_000 + step * 500,
                0.5,
                &mut out,
            );
        }
        let sea_snap = state.hot_world.get_entity(a as u32).unwrap();
        assert!(sea_snap.x < -98_000.0, "expected sailing player westward over ocean, got x={}", sea_snap.x);

        // Queue both fighters directly to exercise start_match even if registration was raced.
        state.sim.olympiad.non_classed_queue.push(a);
        state.sim.olympiad.non_classed_queue.push(b);
        out.clear();
        tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            100_000,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        );
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert_eq!(state.sim.vehicles.boat_id_for_char(a), 0, "Olympiad start_match must detach passenger");
        let get_off_pkts = find_opcode_payloads(&out, 1, 0x5d);
        assert_eq!(get_off_pkts.len(), 1, "detached passenger must receive GetOffVehicle (0x5d)");
        let ret_a = state.sim.olympiad.matches[0].return_a;
        assert_eq!(
            (ret_a.0, ret_a.1, ret_a.2),
            (-96_041, 261_133, -3_484),
            "return_a must be dry-land TI dock kick_pos, not mid-ocean boat coords"
        );
        let (ax, ay, az, _, _, _) = OLYMPIAD_STADIUMS[0];
        let stad_snap = state.hot_world.get_entity(a as u32).unwrap();
        assert!((stad_snap.x - ax as f32).abs() < 1.0 && (stad_snap.y - ay as f32).abs() < 1.0 && (stad_snap.z - az as f32).abs() < 1.0);

        // Subsequent boat ticks must NOT pull the Olympiad fighter back over the ocean.
        out.clear();
        super::super::vehicles::tick_vehicles(&runtime.world_data, &runtime.store, &mut state, 72_000, 1.0, &mut out);
        let after_tick = state.hot_world.get_entity(a as u32).unwrap();
        assert!((after_tick.x - ax as f32).abs() < 1.0 && (after_tick.y - ay as f32).abs() < 1.0, "tick_vehicles moved stadium fighter to ({}, {})", after_tick.x, after_tick.y);

        // Active Olympiad fighter also cannot board even if teleported next to a boat.
        out.clear();
        runtime.on_get_on_vehicle(&mut state, 1, super::super::vehicles::BOAT_TI_GLUDIN_ID, 0, 0, 0, &mut out);
        assert_eq!(action_failed_count(&out), 1, "active Olympiad fighter must be rejected from boarding");
        assert_eq!(state.sim.vehicles.boat_id_for_char(a), 0);
    }

    #[test]
    fn olympiad_spectator_disconnect_restores_return_pos_and_guards() {
        let (_tmp, runtime, mgr_obj, _) = test_runtime("spec_dc");
        let mut state = runtime.state.lock().unwrap();
        let return_pos = (147_472, -55_232, -2_728, 12_345);
        let spec_char = seed_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "HeadlessChar1",
            76,
            88,
            return_pos.0 as f32,
            return_pos.1 as f32,
            return_pos.2 as f32,
        );
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().head = return_pos.3;
        set_talk(&mut state, 1, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        state.sim.olympiad.matches.push(OlympiadMatch {
            id: 7,
            cycle: 1,
            fight_type: "non-classed",
            char_a_id: 999_001,
            char_b_id: 999_002,
            stadium_idx: 0,
            return_a: return_pos,
            return_b: return_pos,
            started_at_ms: 1_000,
            started_epoch_ms: 1_000,
            damage_a: 0.0,
            damage_b: 0.0,
            phase: OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
        });

        let mut out = Vec::new();
        // Negative: in_rift blocks observe.
        state.sessions.get_mut(&1).unwrap().in_rift = true;
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "observe", "7"], &mut out);
        assert!(!is_spectator(&state, spec_char), "in_rift player must not observe");
        state.sessions.get_mut(&1).unwrap().in_rift = false;

        // Negative: dead blocks observe.
        out.clear();
        let snap0 = state.hot_world.get_entity(spec_char as u32).unwrap();
        let _ = state.hot_world.set_flags(spec_char as u32, snap0.flags & !FLAG_ALIVE);
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "observe", "7"], &mut out);
        assert!(!is_spectator(&state, spec_char), "dead player must not observe");
        let _ = state.hot_world.set_flags(spec_char as u32, snap0.flags | FLAG_ALIVE);

        // Negative: active trade blocks observe.
        out.clear();
        state.sessions.get_mut(&1).unwrap().active_trade = Some(crate::game_server::trade::ActiveTrade {
            partner_char_id: 888_888,
            items: Vec::new(),
            confirmed: false,
        });
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "observe", "7"], &mut out);
        assert!(!is_spectator(&state, spec_char), "trading player must not observe");
        state.sessions.get_mut(&1).unwrap().active_trade = None;

        // Positive: observe moves spectator into stadium center and locks Olympiad state.
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "observe", "7"], &mut out);
        assert!(is_spectator(&state, spec_char));
        assert!(is_olympiad_locked(&state, spec_char));
        let in_arena = state.hot_world.get_entity(spec_char as u32).unwrap();
        let (ax, ay, az, bx, by, _) = OLYMPIAD_STADIUMS[0];
        assert!((in_arena.x - ((ax + bx) / 2) as f32).abs() < 2.0);
        assert!((in_arena.y - ((ay + by) / 2) as f32).abs() < 2.0);
        assert!((in_arena.z - (az + 40) as f32).abs() < 2.0);

        // Negative: register while observing is refused.
        let reg_res = handle_register(&runtime.store, &mut state, spec_char, 76, 88, false);
        assert!(reg_res.is_err(), "spectator must not register for Olympiad");

        // Disconnect restores hot_world position and actor.head before session persistence.
        on_session_removed(&mut state, 1);
        assert!(!is_spectator(&state, spec_char));
        assert!(!is_olympiad_locked(&state, spec_char));
        let restored = state.hot_world.get_entity(spec_char as u32).unwrap();
        assert!((restored.x - return_pos.0 as f32).abs() < 1.0);
        assert!((restored.y - return_pos.1 as f32).abs() < 1.0);
        assert!((restored.z - return_pos.2 as f32).abs() < 1.0);
        assert_eq!(state.sessions[&1].actor.as_ref().unwrap().head, return_pos.3);
    }

    #[test]
    fn olympiad_spectator_movement_blocked_and_pos_not_persisted() {
        let (_tmp, runtime, mgr_obj, _) = test_runtime("spec_move_guard");
        let mut state = runtime.state.lock().unwrap();
        let return_pos = (147_472, -55_232, -2_728, 12_345);
        let spec_char = seed_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "HeadlessChar1",
            76,
            88,
            return_pos.0 as f32,
            return_pos.1 as f32,
            return_pos.2 as f32,
        );
        {
            let mut st = runtime.store.lock().unwrap();
            st.record_location(spec_char, return_pos.0, return_pos.1, return_pos.2, return_pos.3, true)
                .unwrap();
        }
        state
            .last_committed_pos
            .insert(spec_char, (return_pos.0, return_pos.1, return_pos.2));
        set_talk(&mut state, 1, mgr_obj, GRAND_OLYMPIAD_MANAGER_NPC_ID, "Grand Olympiad Manager");
        state.sim.olympiad.matches.push(OlympiadMatch {
            id: 9,
            cycle: 1,
            fight_type: "non-classed",
            char_a_id: 999_101,
            char_b_id: 999_102,
            stadium_idx: 0,
            return_a: return_pos,
            return_b: return_pos,
            started_at_ms: 1_000,
            started_epoch_ms: 1_000,
            damage_a: 0.0,
            damage_b: 0.0,
            phase: OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
        });

        let ops_of = |cmds: &[OutboundCmd]| -> Vec<u8> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(_, frame) => {
                        l2_c4_protocol::unframe_body(frame).ok().and_then(|b| b.first().copied())
                    }
                    _ => None,
                })
                .collect()
        };
        let db_loc = |rt: &GameRuntime, cid: i64| -> (i32, i32, i32) {
            let st = rt.store.lock().unwrap();
            let ch = st.character_by_id(cid).unwrap();
            (ch.loc_x, ch.loc_y, ch.loc_z)
        };

        let mut out = Vec::new();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "observe", "9"], &mut out);
        assert!(is_spectator(&state, spec_char));
        let (ax, ay, az, bx, by, _) = OLYMPIAD_STADIUMS[0];
        let (ox, oy, oz) = ((ax + bx) / 2, (ay + by) / 2, az + 40);

        // Negative 1: start_player_move_to blocked with no emitted packets.
        out.clear();
        assert!(!super::super::movement::start_player_move_to(
            &mut state,
            1,
            ox + 200,
            oy,
            oz,
            &runtime.world_data.water_zones,
            &mut out,
        ));
        assert!(out.is_empty(), "start_player_move_to must stay silent for spectator");

        // Negative 2: on_move_to_location (0x01) rejected with ActionFailed (0x25).
        out.clear();
        runtime.on_move_to_location(&mut state, 1, ox + 200, oy, oz, &mut out);
        let move_ops = ops_of(&out);
        assert!(move_ops.contains(&0x25) && !move_ops.contains(&0x01), "got {move_ops:?}");

        // Negative 3: on_stop_move (0x36) rejected with ActionFailed (0x25); pos & SQLite untouched.
        out.clear();
        runtime.on_stop_move(&mut state, 1, ox + 40, oy, oz, 0, &mut out);
        let stop_ops = ops_of(&out);
        assert!(stop_ops.contains(&0x25) && !stop_ops.contains(&0x47), "got {stop_ops:?}");
        let snap_after_stop = state.hot_world.get_entity(spec_char as u32).unwrap();
        assert!((snap_after_stop.x - ox as f32).abs() < 1.0);
        assert!((snap_after_stop.y - oy as f32).abs() < 1.0);
        assert_eq!(db_loc(&runtime, spec_char), (return_pos.0, return_pos.1, return_pos.2));

        // Negative 4: on_validate_position (0x48) returns early; pos & SQLite untouched.
        out.clear();
        runtime.on_validate_position(&mut state, 1, ox + 64, oy, oz, 0, 0, &mut out);
        assert!(out.is_empty(), "on_validate_position must return early for spectator");
        let snap_after_val = state.hot_world.get_entity(spec_char as u32).unwrap();
        assert!((snap_after_val.x - ox as f32).abs() < 1.0);
        assert!((snap_after_val.y - oy as f32).abs() < 1.0);
        assert_eq!(db_loc(&runtime, spec_char), (return_pos.0, return_pos.1, return_pos.2));

        // Positive control: leaving observation restores movement and SQLite persistence.
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "observe-end"], &mut out);
        assert!(!is_spectator(&state, spec_char));

        out.clear();
        runtime.on_move_to_location(&mut state, 1, return_pos.0 + 100, return_pos.1, return_pos.2, &mut out);
        let pos_move_ops = ops_of(&out);
        assert!(pos_move_ops.contains(&0x01) && !pos_move_ops.contains(&0x25), "got {pos_move_ops:?}");

        out.clear();
        runtime.on_stop_move(&mut state, 1, return_pos.0 + 80, return_pos.1, return_pos.2, 0, &mut out);
        let pos_stop_ops = ops_of(&out);
        assert!(pos_stop_ops.contains(&0x47) && !pos_stop_ops.contains(&0x25), "got {pos_stop_ops:?}");
        assert_eq!(db_loc(&runtime, spec_char), (return_pos.0 + 80, return_pos.1, return_pos.2));

        out.clear();
        runtime.on_validate_position(&mut state, 1, return_pos.0 + 120, return_pos.1, return_pos.2, 0, 0, &mut out);
        let snap_after_pos_val = state.hot_world.get_entity(spec_char as u32).unwrap();
        assert!((snap_after_pos_val.x - (return_pos.0 + 120) as f32).abs() < 1.0);
    }

    #[test]
    fn teleport_olympiad_actor_drains_ch_doors_and_syncs_env_zones() {
        let (_tmp, runtime, _, _) = test_runtime("env_sync");
        let mut wd = LoadedWorldData::minimal_builtin();
        wd.env_zones.mother_tree.push(l2_world_data::zones::MotherTreeZoneDef {
            id: 1,
            name: "test_oly_mt".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(
                -4000,
                -2000,
                vec![
                    l2_world_data::zones::ZonePoint { x: 147_000, y: -56_000 },
                    l2_world_data::zones::ZonePoint { x: 148_000, y: -56_000 },
                    l2_world_data::zones::ZonePoint { x: 148_000, y: -54_000 },
                    l2_world_data::zones::ZonePoint { x: 147_000, y: -54_000 },
                ],
            ),
            affected_race: None,
            hp_regen_bonus: 2.0,
            mp_regen_bonus: 1.0,
            enter_msg_id: 114,
            leave_msg_id: 115,
        });
        let wd = Arc::new(wd);
        runtime.store.lock().unwrap().set_world_data(Arc::clone(&wd));
        let mut state = runtime.state.lock().unwrap();
        let a = seed_player(
            &runtime, &mut state, 1, "headless_1", "OlyEnvA", 76, 88, 147_472.0, -55_232.0, -2_728.0,
        );
        let door_oid = 600_044u32;
        state.sessions.get_mut(&1).unwrap().known_ch_doors.insert(door_oid);
        let now_ms = l2_sim_clock::SimClock::now_ms(&state.wall_clock);
        let mut out = Vec::new();
        super::super::movement::sync_environmental_zones(
            &wd, &runtime.store, &mut state, 1, 147_472, -55_232, -2_728, now_ms, &mut out,
        );
        assert_eq!(state.sessions[&1].env_mother_tree, Some((1, 2.0, 1.0, 115)));
        state.sessions.get_mut(&1).unwrap().env_swamp_move_mul = 0.5;

        // Teleport into Olympiad stadium: clears CH doors, Mother Tree, and swamp slow.
        out.clear();
        let (ax, ay, az, _, _, _) = OLYMPIAD_STADIUMS[0];
        teleport_olympiad_actor(&wd, &runtime.store, &mut state, a, (ax, ay, az, 0), &mut out);
        assert!(state.sessions[&1].known_ch_doors.is_empty(), "known_ch_doors must drain on Olympiad teleport");
        assert!(state.sessions[&1].env_mother_tree.is_none(), "env_mother_tree must clear entering stadium");
        assert_eq!(state.sessions[&1].env_swamp_move_mul, 1.0, "env_swamp_move_mul must clear entering stadium");
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| b.len() >= 5 && b[0] == 0x12 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32))),
            "expected DeleteObject (0x12) for drained CH door"
        );

        // Return to Mother Tree town: re-syncs Mother Tree and emits SystemMessage 114.
        out.clear();
        teleport_olympiad_actor(&wd, &runtime.store, &mut state, a, (147_472, -55_232, -2_728, 0), &mut out);
        assert_eq!(state.sessions[&1].env_mother_tree, Some((1, 2.0, 1.0, 115)));
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| b.len() >= 5 && b[0] == 0x64 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 114))),
            "expected SystemMessage 114 on return to Mother Tree"
        );
    }

    #[test]
    fn start_match_cleanses_all_cubics_including_save_on_exit() {
        let (_tmp, runtime, _mgr, _mon) = test_runtime("oly_cubics");
        let mut state = runtime.state.lock().unwrap();
        { let mut st = runtime.store.lock().unwrap(); st.ensure_account("oly_ca", "pw").unwrap(); st.ensure_account("oly_cb", "pw").unwrap(); }
        let a = seed_player(&runtime, &mut state, 1, "oly_ca", "OlyCubA", 78, 10, 83400.0, 147943.0, -3404.0);
        let b = seed_player(&runtime, &mut state, 2, "oly_cb", "OlyCubB", 78, 12, 83450.0, 147943.0, -3404.0);
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        let def67 = runtime.world_data.skill_def(67).unwrap();
        let ld67 = def67.resolve_level_def(1).unwrap();
        let def4338 = runtime.world_data.skill_def(4338).unwrap();
        let ld4338 = def4338.resolve_level_def(1).unwrap();
        assert!(super::super::summon::place_cubic(&runtime.world_data, &runtime.store, &mut state, 1, a, def67, ld67, 3, now_ms, &mut out));
        assert!(super::super::summon::place_cubic(&runtime.world_data, &runtime.store, &mut state, 2, b, def4338, ld4338, 3, now_ms, &mut out));
        assert_eq!(super::super::summon::active_cubic_ids(&state, 1), vec![3]);
        assert_eq!(super::super::summon::active_cubic_ids(&state, 2), vec![3]);
        out.clear();
        start_match(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            "non_classed",
            a,
            b,
            0,
            now_ms + 1_000,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        );
        assert!(super::super::summon::active_cubic_ids(&state, 1).is_empty(), "regular cubic must be cleansed on Olympiad start");
        assert!(super::super::summon::active_cubic_ids(&state, 2).is_empty(), "save_on_exit cubic must be cleansed on Olympiad start");
        // Verify refreshed UserInfo (0x04) sent to both combatants.
        assert!(!find_opcode_payloads(&out, 1, 0x04).is_empty());
        assert!(!find_opcode_payloads(&out, 2, 0x04).is_empty());
    }
}
