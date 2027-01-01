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

use l2_c4_protocol::ex_responses::{encode_ex_hero_list, HeroListEntry};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_observation_mode, encode_observation_return,
    encode_revive, ConsoleParam,
};
use l2_c4_protocol::olympiad::{
    encode_ex_olympiad_match_end, encode_ex_olympiad_mode, encode_ex_olympiad_spelled_info,
    encode_ex_olympiad_user_info,
};
use l2_hot_world_core::FLAG_ALIVE;
use l2_quest_core::third_profession::by_third_class;
use l2_sim_clock::SimClock;
use l2_siege_core::olympiad::{
    hero_weapon_item_flags, is_hero_circlet_id, is_noblesse_tiara_id,
    noblesse_available_on_class, olympiad_eligible, olympiad_match_win_gate_passes,
    olympiad_month_bounds_utc, olympiad_point_exchange, olympiad_points_at_day,
    olympiad_queue_can_start, olympiad_window_open, NoblesseParams, OlympiadEntry, OlympiadParams,
    GRAND_OLYMPIAD_MANAGER_NPC_ID, MONUMENT_OF_HEROES_NPC_ID, NOBLESSE_GATE_PASS_ITEM_ID,
    NOBLESSE_SKILL_IDS, OLYMPIAD_ARENA_COUNT, OLYMPIAD_CLASSED_PRIORITY_CAP,
    OLYMPIAD_INITIAL_POINTS, OLYMPIAD_NON_CLASSED_PRIORITY_CAP, OLYMPIAD_WEEKLY_BONUS_COUNT,
    OLYMPIAD_WEEKLY_POINTS, OLYMPIAD_WINDOW_END_HOUR, OLYMPIAD_WINDOW_START_HOUR,
    OLYMPIAD_WIN_TRANSFER_DIVISOR,
};

use crate::data_loader::LoadedWorldData;
use crate::persistence::{NewSkillSpec, OlympiadCycleSettlement, WorldStore};

use super::effects::collect_packet_effect_triples;
use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::send_npc_html;
use super::packets::inventory_limit;
use super::skills_list::build_skills_list_packet;
use super::{
    broadcast_to_player_and_viewers, build_vitals_status_update, queue_send, refresh_all_aoi,
    ConnPhase, GameRuntime, OutboundCmd, WorldState,
};

/// C4 Noblesse Gate Pass display name and unit weight.
pub(super) const NOBLESSE_GATE_PASS_NAME: &str = "Noblesse Gate Pass";
pub(super) const NOBLESSE_GATE_PASS_UNIT_WEIGHT: f64 = 0.0;

/// Maximum 3D interaction distance to Grand Olympiad Manager / Monument of Heroes.
pub(super) const OLYMPIAD_NPC_TALK_RANGE: f64 = 250.0;

const SYSMSG_S1_S2: i32 = 614;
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

/// Canonical 22 C4 Grand Olympiad stadiums:
/// `(ax, ay, az, bx, by, bz, sx, sy, sz)` for side A, side B, and spectator spawns.
#[allow(clippy::type_complexity)]
pub(super) const OLYMPIAD_STADIUMS: &[(i32, i32, i32, i32, i32, i32, i32, i32, i32)] = &[
    (-21_453, -21_058, -3_051, -20_254, -21_058, -3_051, -20_854, -21_058, -3_051),
    (-110_508, -218_674, -3_357, -109_311, -218_674, -3_357, -109_910, -218_674, -3_357),
    (-120_939, -225_041, -3_357, -119_718, -225_041, -3_357, -120_329, -225_041, -3_357),
    (-127_235, -218_275, -3_357, -126_041, -218_275, -3_357, -126_638, -218_275, -3_357),
    (-115_162, -213_201, -3_357, -113_968, -213_201, -3_357, -114_565, -213_201, -3_357),
    (-120_870, -207_398, -3_357, -119_718, -207_398, -3_357, -120_294, -207_398, -3_357),
    (-103_125, -209_047, -3_357, -101_933, -209_047, -3_357, -102_529, -209_047, -3_357),
    (-110_237, -201_243, -3_357, -109_022, -201_243, -3_357, -109_630, -201_243, -3_357),
    (-88_209, -257_844, -3_356, -86_981, -257_844, -3_356, -87_595, -257_844, -3_356),
    (-94_489, -251_053, -3_356, -93_289, -251_053, -3_356, -93_889, -251_053, -3_356),
    (-77_780, -251_509, -3_356, -76_544, -251_509, -3_356, -77_162, -251_509, -3_356),
    (-82_415, -246_024, -3_356, -81_206, -246_024, -3_356, -81_811, -246_024, -3_356),
    (-88_165, -240_165, -3_356, -86_949, -240_165, -3_356, -87_557, -240_165, -3_356),
    (-70_382, -241_831, -3_356, -69_178, -241_831, -3_356, -69_780, -241_831, -3_356),
    (-77_470, -234_008, -3_356, -76_268, -234_008, -3_356, -76_869, -234_008, -3_356),
    (-88_267, -225_058, -3_357, -86_867, -225_058, -3_357, -87_567, -225_058, -3_357),
    (-94_466, -218_294, -3_357, -93_239, -218_294, -3_357, -93_853, -218_294, -3_357),
    (-77_777, -218_734, -3_357, -76_525, -218_734, -3_357, -77_151, -218_734, -3_357),
    (-82_459, -213_232, -3_357, -81_115, -213_232, -3_357, -81_787, -213_232, -3_357),
    (-88_166, -207_433, -3_357, -86_918, -207_433, -3_357, -87_542, -207_433, -3_357),
    (-77_493, -201_268, -3_357, -76_245, -201_268, -3_357, -76_869, -201_268, -3_357),
    (-70_392, -209_137, -3_357, -69_176, -209_137, -3_357, -69_784, -209_137, -3_357),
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

/// Returns `true` when `self_id` is the C4 Noblesse Tiara (`7694`).
#[inline]
pub(super) fn is_noblesse_tiara(self_id: u32) -> bool {
    is_noblesse_tiara_id(i64::from(self_id))
}

/// Returns `true` when `self_id` is the C4 Wings of Destiny Circlet (`6842`).
#[inline]
pub(super) fn is_hero_circlet(self_id: u32) -> bool {
    is_hero_circlet_id(i64::from(self_id))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OlympiadMatchPhase {
    PreNotice,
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
    pub last_vitals_a: (i32, i32, i32, i32),
    pub last_vitals_b: (i32, i32, i32, i32),
}

#[derive(Clone, Debug)]
pub(super) struct OlympiadSpectator {
    pub match_id: Option<u64>,
    pub stadium_idx: usize,
    pub return_pos: (i32, i32, i32, i32),
    pub observation_mode: bool,
}

/// Runtime Grand Olympiad & Hero cache stored in `WorldSim`.
#[derive(Clone, Debug)]
pub(super) struct OlympiadState {
    pub classed_queue: Vec<(i64, i32)>,
    pub non_classed_queue: Vec<i64>,
    pub matches: Vec<OlympiadMatch>,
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
    /// Active spectators mapped `char_id -> OlympiadSpectator`.
    pub spectators: HashMap<i64, OlympiadSpectator>,
    /// Whether the non-classed queue crossed the min-5 start threshold and is draining.
    pub non_classed_matching_active: bool,
    /// Class IDs whose classed queues crossed the min-5 start threshold and are draining.
    pub classed_matching_active: HashSet<i32>,
    /// Cached epoch ms at which the active monthly Olympiad cycle started (1st of month UTC).
    pub cycle_start_ms: Option<i64>,
    /// Cached epoch ms at which the active monthly Olympiad cycle rolls over.
    pub cycle_end_ms: Option<i64>,
    /// Cached epoch ms origin for accelerated `weekSeconds` bonus schedule.
    pub bonus_origin_ms: Option<i64>,
    /// Last applied weekly bonus step (`0..=4`).
    pub weekly_bonus_step: i64,
}

impl Default for OlympiadState {
    fn default() -> Self {
        Self {
            classed_queue: Vec::new(),
            non_classed_queue: Vec::new(),
            matches: Vec::new(),
            next_match_id: 1,
            active_heroes: HashSet::new(),
            noblesse_chars: HashSet::new(),
            promotion_enabled: false,
            window_minute_override: None,
            divisor: OLYMPIAD_WIN_TRANSFER_DIVISOR,
            params: OlympiadParams::default(),
            noblesse_params: NoblesseParams::default(),
            caches_hydrated: false,
            spectators: HashMap::new(),
            non_classed_matching_active: false,
            classed_matching_active: HashSet::new(),
            cycle_start_ms: None,
            cycle_end_ms: None,
            bonus_origin_ms: None,
            weekly_bonus_step: 0,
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
    let (start_h, end_h) = if state.sim.config.olympiad.window_end_hour > state.sim.config.olympiad.window_start_hour {
        (state.sim.config.olympiad.window_start_hour, state.sim.config.olympiad.window_end_hour)
    } else {
        (OLYMPIAD_WINDOW_START_HOUR, OLYMPIAD_WINDOW_END_HOUR)
    };
    olympiad_window_open(current_minute_of_day(state), start_h, end_h)
}

#[inline]
pub(super) fn is_active_hero(state: &WorldState, char_id: i64) -> bool {
    state.sim.olympiad.active_heroes.contains(&char_id)
}

#[inline]
pub(super) fn is_noblesse(state: &WorldState, char_id: i64) -> bool {
    state.sim.olympiad.noblesse_chars.contains(&char_id)
}

/// Returns `true` when `char_id` is currently inside an active stadium Olympiad match (`Prep` or `Fighting`).
#[inline]
pub(super) fn is_in_active_olympiad_match(state: &WorldState, char_id: i64) -> bool {
    state
        .sim
        .olympiad
        .matches
        .iter()
        .any(|m| m.phase != OlympiadMatchPhase::PreNotice && (m.char_a_id == char_id || m.char_b_id == char_id))
}

/// Returns `true` when `char_id` is assigned to any Olympiad match, including `PreNotice`.
#[inline]
pub(super) fn is_assigned_to_olympiad_match(state: &WorldState, char_id: i64) -> bool {
    state
        .sim
        .olympiad
        .matches
        .iter()
        .any(|m| m.char_a_id == char_id || m.char_b_id == char_id)
}

/// Clears active-matching hysteresis flags when queue depth drops below pairable count.
pub(super) fn reconcile_queue_flags(oly: &mut OlympiadState) {
    if oly.non_classed_queue.len() < 2 {
        oly.non_classed_matching_active = false;
    }
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for &(_, cid) in &oly.classed_queue {
        *counts.entry(cid).or_insert(0) += 1;
    }
    oly.classed_matching_active
        .retain(|cid| counts.get(cid).copied().unwrap_or(0) >= 2);
}

#[inline]
pub(super) fn is_spectating(state: &WorldState, char_id: i64) -> bool {
    state.sim.olympiad.spectators.contains_key(&char_id)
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
    state.sim.olympiad.spectators.contains_key(&char_id)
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
        if m.phase == OlympiadMatchPhase::PreNotice {
            continue;
        }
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
    reconcile_queue_flags(&mut state.sim.olympiad);
    let mut restore_pos_and_head = state
        .sim
        .olympiad
        .spectators
        .remove(&char_id)
        .map(|spec| spec.return_pos);
    for m in &mut state.sim.olympiad.matches {
        if m.char_a_id == char_id || m.char_b_id == char_id {
            if m.disconnected_char_id.is_none() {
                m.disconnected_char_id = Some(char_id);
            }
            if m.phase != OlympiadMatchPhase::PreNotice {
                restore_pos_and_head = Some(if m.char_a_id == char_id {
                    m.return_a
                } else {
                    m.return_b
                });
            }
        }
    }
    if let Some(ret) = restore_pos_and_head {
        if let Ok(entity_id) = u32::try_from(char_id) {
            let _ = state.hot_world.stop_movement(entity_id);
            let _ = state
                .hot_world
                .set_position(entity_id, ret.0 as f32, ret.1 as f32, ret.2 as f32);
            state
                .aoi_grid
                .upsert(entity_id, f64::from(ret.0), f64::from(ret.1));
        }
        if let Some(actor) = state
            .sessions
            .get_mut(&conn_id)
            .and_then(|s| s.actor.as_mut())
        {
            actor.head = ret.3;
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
    let pkt = encode_console_text(
        SYSMSG_S1_S2,
        &[ConsoleParam::Text(text), ConsoleParam::Text("")],
    );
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

pub(super) fn build_noblesse_skill_specs(world_data: &LoadedWorldData) -> Vec<NewSkillSpec> {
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

fn sync_player_skills_from_store(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let learned: Vec<(i32, i32, bool)> = store
        .lock()
        .ok()
        .map(|st| st.skills_for_character(char_id))
        .unwrap_or_default();
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.known_skills.clear();
        for &(sid, lvl, passive) in &learned {
            session.known_skills.insert(sid, (lvl, passive));
        }
    }
    let skills_pkt = build_skills_list_packet(&learned, &[]);
    queue_send(&mut state.sessions, conn_id, &skills_pkt, outbound);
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
    grant_noblesse_inner(
        world_data,
        store,
        state,
        char_id,
        class_id,
        &char_name,
        subclass_level,
        path_quest_done,
        Some(conn_id),
        outbound,
    )
}

/// Evaluates and grants Noblesse status for `char_id` without requiring an active
/// TCP session (used by autonomous cold bots as well as online players).
/// Updates `state.sim.olympiad.noblesse_chars` on commit and only emits client
/// refresh packets when `char_id` is currently online in `state.char_to_conn`.
#[cfg(feature = "bots")]
#[allow(clippy::too_many_arguments)]
pub(super) fn grant_noblesse_for_char_if_eligible(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    class_id: i32,
    char_name: &str,
    subclass_level: i64,
    path_quest_done: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> io::Result<(bool, bool)> {
    let notify_conn_id = state.char_to_conn.get(&char_id).copied();
    grant_noblesse_inner(
        world_data,
        store,
        state,
        char_id,
        class_id,
        char_name,
        subclass_level,
        path_quest_done,
        notify_conn_id,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
fn grant_noblesse_inner(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    class_id: i32,
    char_name: &str,
    subclass_level: i64,
    path_quest_done: bool,
    notify_conn_id: Option<u64>,
    outbound: &mut Vec<OutboundCmd>,
) -> io::Result<(bool, bool)> {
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
            char_name,
            subclass_level,
            third_class,
            path_quest_done,
            &specs,
            now_ms,
        )?
    };
    if granted && noblesse_available_on_class(true, true, false) {
        if let Some(conn_id) = notify_conn_id {
            notify_noblesse_granted(world_data, store, state, conn_id, char_id, outbound);
        } else {
            state.sim.olympiad.noblesse_chars.insert(char_id);
        }
    }
    Ok((eligible, granted))
}

/// Refreshes in-memory noblesse cache, known skills, `SkillsList`, and actor stats
/// after an atomic `olympiad_nobles.is_noblesse = 1` commit.
pub(super) fn notify_noblesse_granted(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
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
        world_data, store, state, conn_id, true, true, true, outbound,
    );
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
         <a action=\"bypass -h olympiad watch-list\">Watch Matches</a><br1>\
         <a action=\"bypass -h olympiad request-noblesse\">Verify Noblesse Status</a><br1>\
         <a action=\"bypass -h olympiad matches\">Observe Active Matches</a><br1>\
         <a action=\"bypass -h olympiad status\">Refresh Status</a>",
    );
    out
}

fn render_monument_html(
    store: &Arc<Mutex<WorldStore>>,
    _state: &WorldState,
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
                        if !h.words.is_empty() {
                            out.push_str(&format!(
                                "&nbsp;&nbsp;\"{}\"<br1>",
                                super::npc_dialog::html_esc(&h.words)
                            ));
                        }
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

fn build_hero_list_packet(store: &Arc<Mutex<WorldStore>>) -> Result<Vec<u8>, String> {
    let st = store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?;
    let heroes = st
        .list_heroes()
        .map_err(|e| format!("list heroes failed: {e}"))?;
    let rows: Vec<(String, i32, String, i32, String, i32, i32)> = heroes
        .into_iter()
        .map(|h| {
            let clan = st
                .character_by_id(h.char_id)
                .filter(|c| c.clan_id > 0)
                .and_then(|c| st.clan_by_id(c.clan_id));
            let (clan_name, clan_crest_id, ally_name, ally_crest_id) = match clan {
                Some(c) => (c.name, c.crest_id, c.ally_name, c.ally_crest_id),
                None => (String::new(), 0, String::new(), 0),
            };
            (
                h.char_name,
                h.class_id as i32,
                clan_name,
                clan_crest_id,
                ally_name,
                ally_crest_id,
                i32::try_from(h.win_count.max(0)).unwrap_or(i32::MAX),
            )
        })
        .collect();
    let entries: Vec<HeroListEntry<'_>> = rows
        .iter()
        .map(
            |(name, class_id, clan_name, clan_crest_id, ally_name, ally_crest_id, count)| {
                HeroListEntry {
                    name,
                    class_id: *class_id,
                    clan_name,
                    clan_crest_id: *clan_crest_id,
                    ally_name,
                    ally_crest_id: *ally_crest_id,
                    count: *count,
                }
            },
        )
        .collect();
    Ok(encode_ex_hero_list(&entries))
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
        render_monument_html(store, state, char_id, None)
    };
    send_olympiad_html(state, conn_id, npc_object_id, &html, outbound);
    true
}

fn render_matches_html(state: &WorldState, near_manager: bool) -> String {
    let mut html = String::from("Active Olympiad Matches:<br>");
    if state.sim.olympiad.matches.is_empty() {
        html.push_str("No matches are currently in progress.<br>");
    } else {
        for m in &state.sim.olympiad.matches {
            if near_manager {
                html.push_str(&format!(
                    "<a action=\"bypass -h olympiad observe {}\">Match #{} ({}, Stadium {})</a><br1>",
                    m.id,
                    m.id,
                    m.fight_type,
                    m.stadium_idx + 1,
                ));
            } else {
                html.push_str(&format!(
                    "Match #{} ({}, Stadium {})<br1>",
                    m.id,
                    m.fight_type,
                    m.stadium_idx + 1,
                ));
            }
        }
    }
    if near_manager {
        html.push_str("<br><a action=\"bypass -h olympiad status\">Back</a>");
    } else {
        html.push_str("<br>Speak with the Grand Olympiad Manager to observe a match.");
    }
    html
}

impl GameRuntime {
    /// Handles `ExWriteHeroWords` (`0xd0:0x000c`): lets active heroes persist or clear
    /// their proclamation directly in `heroes.words`.
    pub(super) fn on_ex_write_hero_words(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        raw_words: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };
        if !is_active_hero(state, char_id) {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let cleaned: String = raw_words
            .chars()
            .filter(|ch| !ch.is_control())
            .take(128)
            .collect();
        let trimmed = cleaned.trim();
        let persisted = {
            let Ok(mut st) = self.store.lock() else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            st.update_hero_words(char_id, trimmed)
        };
        match persisted {
            Ok(true) => {
                let msg = if trimmed.is_empty() {
                    "Hero words cleared."
                } else {
                    "Hero words updated."
                };
                send_system_text(state, conn_id, msg, outbound);
            }
            Ok(false) => {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
            Err(err) => {
                eprintln!("[olympiad] failed to persist hero words for char_id={char_id}: {err}");
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
        }
    }

    /// Handles `ExOlympiadMatchList` (`0xd0:0x0013`): displays active matches via HTML dialog,
    /// rendering clickable observe links only when beside Grand Olympiad Manager NPC `8688`.
    pub(super) fn on_ex_olympiad_match_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((actor_obj, talk_obj)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                Some((
                    actor.char_id as u32,
                    s.active_npc_talk.as_ref().map(|t| t.object_id),
                ))
            })
        else {
            return;
        };
        let near_manager =
            verify_olympiad_npc_access(state, conn_id, GRAND_OLYMPIAD_MANAGER_NPC_ID).is_ok();
        let html = render_matches_html(state, near_manager);
        send_olympiad_html(state, conn_id, talk_obj.unwrap_or(actor_obj), &html, outbound);
    }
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
    if action == "observe-end" || action == "leave-spectate" {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| (s.phase == ConnPhase::InWorld).then_some(s.actor.as_ref()?.char_id))
        else {
            return;
        };
        if let Some(spec) = state.sim.olympiad.spectators.remove(&char_id) {
            queue_send(&mut state.sessions, conn_id, &encode_ex_olympiad_match_end(), outbound);
            if spec.observation_mode {
                let ret_pkt = encode_observation_return(spec.return_pos.0, spec.return_pos.1, spec.return_pos.2);
                queue_send(&mut state.sessions, conn_id, &ret_pkt, outbound);
            }
            queue_send(&mut state.sessions, conn_id, &encode_ex_olympiad_mode(0), outbound);
            teleport_olympiad_actor(&runtime.world_data, &runtime.store, state, char_id, spec.return_pos, outbound);
            refresh_all_aoi(state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, outbound);
            let msg = if action == "observe-end" {
                "You have left Olympiad observation mode."
            } else {
                "You have left Olympiad spectator mode."
            };
            send_system_text(state, conn_id, msg, outbound);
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
            let html = render_matches_html(state, true);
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
            let (ax, ay, az, bx, by, _bz, _, _, _) = OLYMPIAD_STADIUMS[m.stadium_idx];
            let ox = (ax + bx) / 2;
            let oy = (ay + by) / 2;
            let oz = az + 40;
            state.sim.olympiad.spectators.insert(
                char_id,
                OlympiadSpectator {
                    match_id: Some(m.id),
                    stadium_idx: m.stadium_idx,
                    return_pos,
                    observation_mode: true,
                },
            );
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
        "heroes" => {
            match build_hero_list_packet(&runtime.store) {
                Ok(pkt) => queue_send(&mut state.sessions, conn_id, &pkt, outbound),
                Err(err) => {
                    eprintln!("l2-server: olympiad ExHeroList failed: {err}");
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                }
            }
            Ok(String::new())
        }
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
            reconcile_queue_flags(&mut state.sim.olympiad);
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
            // Canonical C4 (olympiad-noblesse.json hero-skill-exclusion-audit):
            // post-C4 active Hero skills [395, 396, 1374, 1375, 1376] are NOT granted in C4.
            match activate_hero_for_char(&runtime.store, state, char_id, now_ms) {
                Ok(_) => {
                    sync_player_skills_from_store(&runtime.store, state, conn_id, char_id, outbound);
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
                    sync_player_skills_from_store(&runtime.store, state, conn_id, char_id, outbound);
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
        "watch-list" => {
            let mut html = String::from("Grand Olympiad Stadiums:<br>");
            for idx in 0..OLYMPIAD_ARENA_COUNT {
                let status = match state
                    .sim
                    .olympiad
                    .matches
                    .iter()
                    .find(|m| m.stadium_idx == idx)
                {
                    Some(m) if m.phase == OlympiadMatchPhase::Fighting => "Playing",
                    Some(m) if m.phase == OlympiadMatchPhase::Prep => "Preparing",
                    Some(_) => "Starting",
                    None => "Standby",
                };
                html.push_str(&format!(
                    "<a action=\"bypass -h olympiad spectate {}\">Stadium {} - {status}</a><br1>",
                    idx + 1,
                    idx + 1
                ));
            }
            html.push_str("<br><a action=\"bypass -h olympiad status\">Back</a>");
            send_olympiad_html(state, conn_id, npc_obj, &html, outbound);
            return;
        }
        "spectate" => {
            let Some(stadium_num) = parts.get(2).and_then(|s| s.parse::<usize>().ok()) else {
                fail_olympiad(state, conn_id, npc_obj, "Invalid stadium number.", outbound);
                return;
            };
            if !(1..=OLYMPIAD_ARENA_COUNT).contains(&stadium_num) {
                fail_olympiad(state, conn_id, npc_obj, "Stadium ID must be between 1 and 22.", outbound);
                return;
            }
            if is_queued(state, char_id) || is_assigned_to_olympiad_match(state, char_id) || is_spectating(state, char_id) {
                fail_olympiad(state, conn_id, npc_obj, "Cannot spectate while queued, assigned to a match, or already spectating.", outbound);
                return;
            }
            if state.sessions.get(&conn_id).is_some_and(|s| s.in_rift) {
                fail_olympiad(state, conn_id, npc_obj, "You cannot spectate the Olympiad from inside the Dimensional Rift.", outbound);
                return;
            }
            let stadium_idx = stadium_num - 1;
            let Some(ret) = player_pos_and_head(state, char_id) else {
                fail_olympiad(state, conn_id, npc_obj, "Unable to enter spectator mode.", outbound);
                return;
            };
            let active_match_id = state
                .sim
                .olympiad
                .matches
                .iter()
                .find(|m| m.stadium_idx == stadium_idx)
                .map(|m| m.id);
            let (_, _, _, _, _, _, sx, sy, sz) = OLYMPIAD_STADIUMS[stadium_idx];
            state.sim.olympiad.spectators.insert(
                char_id,
                OlympiadSpectator {
                    match_id: active_match_id,
                    stadium_idx,
                    return_pos: ret,
                    observation_mode: false,
                },
            );
            teleport_olympiad_actor(&runtime.world_data, &runtime.store, state, char_id, (sx, sy, sz, 0), outbound);
            refresh_all_aoi(state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_ex_olympiad_mode(3), outbound);
            if let Some(m) = state
                .sim
                .olympiad
                .matches
                .iter()
                .find(|m| m.stadium_idx == stadium_idx && m.phase != OlympiadMatchPhase::PreNotice)
                .cloned()
            {
                send_olympiad_user_and_spelled(state, conn_id, 1, m.char_a_id, outbound);
                send_olympiad_user_and_spelled(state, conn_id, 2, m.char_b_id, outbound);
            }
            return;
        }
        _ => Err("Unknown Olympiad action.".to_string()),
    };

    match msg {
        Ok(text) => {
            let opt = (!text.is_empty()).then_some(text.as_str());
            let html = if is_monument_action {
                render_monument_html(&runtime.store, state, char_id, opt)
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
                render_monument_html(&runtime.store, state, char_id, Some(&err_text))
            } else {
                render_manager_html(&runtime.store, state, char_id, Some(&err_text))
            };
            send_olympiad_html(state, conn_id, npc_obj, &html, outbound);
            send_system_text(state, conn_id, &err_text, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

/// Activates a standby Hero at the Monument of Heroes via
/// `WorldStore::activate_hero_at_monument_atomic` (zero post-C4 active Hero
/// skills) and updates `state.sim.olympiad.active_heroes`. Online callers emit
/// skill/equipment refresh packets afterward; cold bots skip packet emission.
pub(super) fn activate_hero_for_char(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    now_ms: i64,
) -> Result<crate::persistence::HeroRow, String> {
    let row = store
        .lock()
        .map_err(|_| "Store lock failed.".to_string())?
        .activate_hero_at_monument_atomic(char_id, &[], now_ms)
        .map_err(|err| {
            eprintln!("[olympiad] activate hero failed for char_id={char_id}: {err}");
            err.to_string()
        })?;
    if row.abilities_active {
        state.sim.olympiad.active_heroes.insert(char_id);
    }
    Ok(row)
}

/// Validates whether an existing `olympiad_nobles` row meets the active C4
/// Grand Olympiad entry rules (`olympiad_eligible`).
pub(super) fn is_entry_row_eligible(
    state: &WorldState,
    char_id: i64,
    level: i32,
    class_id: i32,
    row: &crate::persistence::OlympiadNobleRow,
) -> bool {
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
    olympiad_eligible(&state.sim.olympiad.params, &entry)
}

/// Validates window, queue/match/spectator locks, persisted Noblesse row, and
/// C4 entry eligibility for `char_id`.
pub(super) fn check_olympiad_entry_eligible(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
    level: i32,
    class_id: i32,
) -> Result<(), String> {
    if !is_window_open(state) {
        return Err("The Grand Olympiad competition window is currently closed.".to_string());
    }
    if is_assigned_to_olympiad_match(state, char_id) {
        return Err("You are already assigned to an Olympiad match.".to_string());
    }
    if is_spectating(state, char_id) {
        return Err("You cannot register while spectating an Olympiad match.".to_string());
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
    if !is_entry_row_eligible(state, char_id, level, class_id, &row) {
        return Err("You do not meet the Grand Olympiad eligibility requirements.".to_string());
    }
    Ok(())
}

fn handle_register(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    level: i32,
    class_id: i32,
    classed: bool,
) -> Result<String, String> {
    check_olympiad_entry_eligible(store, state, char_id, level, class_id)?;
    if classed {
        state.sim.olympiad.classed_queue.push((char_id, class_id));
        #[cfg(feature = "bots")]
        super::bots::cold_olympiad::reset_hvb_pair_throttle(state);
        Ok("Registered for the Grand Olympiad (Classed).".to_string())
    } else {
        state.sim.olympiad.non_classed_queue.push(char_id);
        #[cfg(feature = "bots")]
        super::bots::cold_olympiad::reset_hvb_pair_throttle(state);
        Ok("Registered for the Grand Olympiad (Non-Classed).".to_string())
    }
}

pub(super) fn first_free_stadium(matches: &[OlympiadMatch]) -> Option<usize> {
    (0..OLYMPIAD_STADIUMS.len()).find(|&idx| !matches.iter().any(|m| m.stadium_idx == idx))
}

// Intentionally restricted to live TCP sessions in `char_to_conn`: cold bot-vs-bot
// matches run unspectated in `bots::cold_olympiad` so online players are never
// paired against headless bots lacking stadium combat AI.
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
    _world_data: &LoadedWorldData,
    _store: &Arc<Mutex<WorldStore>>,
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
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if let Some(actor) = session.actor.as_mut() {
                actor.head = dest.3;
            }
            session.target_id = None;
            session.player_approach = None;
            session.skill_approach = None;
            session.pickup_approach = None;
            session.combat.reset();
        }
        super::teleport::begin_outbound_teleport(
            state,
            conn_id,
            char_id,
            dest.0,
            dest.1,
            dest.2,
            dest.3,
            false,
            outbound,
        );
    }
}

#[allow(clippy::cast_possible_truncation)]
#[inline]
fn round_f32_to_i32(v: f32) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    v.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32
}

fn actor_vitals_tuple(state: &WorldState, char_id: i64) -> (i32, i32, i32, i32) {
    u32::try_from(char_id)
        .ok()
        .and_then(|eid| state.hot_world.get_entity(eid))
        .map(|s| {
            (
                round_f32_to_i32(s.hp),
                round_f32_to_i32(s.max_hp),
                round_f32_to_i32(s.cp),
                round_f32_to_i32(s.max_cp),
            )
        })
        .unwrap_or((0, 0, 0, 0))
}

fn send_olympiad_user_info(
    state: &mut WorldState,
    recipient_conn: u64,
    side: u8,
    subject_char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(subject_oid) = i32::try_from(subject_char_id) else {
        return;
    };
    let (name, class_id, cur_hp, max_hp, cur_cp, max_cp) =
        if let Some(subject_conn) = state.char_to_conn.get(&subject_char_id).copied() {
            let Some((name, class_id)) = state
                .sessions
                .get(&subject_conn)
                .and_then(|s| s.actor.as_ref().map(|a| (a.name.clone(), a.class_id)))
            else {
                return;
            };
            let (cur_hp, max_hp, cur_cp, max_cp) = actor_vitals_tuple(state, subject_char_id);
            (name, class_id, cur_hp, max_hp, cur_cp, max_cp)
        } else {
            #[cfg(feature = "bots")]
            {
                let Some(hud) = super::bots::cold_olympiad::bot_hud_snapshot(state, subject_char_id)
                else {
                    return;
                };
                hud
            }
            #[cfg(not(feature = "bots"))]
            {
                return;
            }
        };
    let pkt = encode_ex_olympiad_user_info(
        side,
        subject_oid,
        &name,
        class_id,
        cur_hp,
        max_hp,
        cur_cp,
        max_cp,
    );
    queue_send(&mut state.sessions, recipient_conn, &pkt, outbound);
}

fn send_olympiad_spelled_info(
    state: &mut WorldState,
    recipient_conn: u64,
    subject_char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Ok(subject_oid) = i32::try_from(subject_char_id) else {
        return;
    };
    let entries: Vec<(i32, u16, i32)> =
        if let Some(subject_conn) = state.char_to_conn.get(&subject_char_id).copied() {
            let now_wall = state.wall_clock.now_ms();
            state
                .sessions
                .get(&subject_conn)
                .map(|s| {
                    let flat =
                        super::effects::collect_packet_effect_triples(&s.effects, now_wall, false, 20);
                    flat.chunks_exact(3)
                        .map(|c| {
                            let dat =
                                u16::try_from(c[1].clamp(0, i32::from(u16::MAX))).unwrap_or(u16::MAX);
                            (c[0], dat, c[2])
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            #[cfg(feature = "bots")]
            {
                if !super::bots::cold_olympiad::is_hvb_bot_active(state, subject_char_id) {
                    return;
                }
                Vec::new()
            }
            #[cfg(not(feature = "bots"))]
            {
                return;
            }
        };
    let pkt = encode_ex_olympiad_spelled_info(subject_oid, &entries);
    queue_send(&mut state.sessions, recipient_conn, &pkt, outbound);
}

fn send_olympiad_user_and_spelled(
    state: &mut WorldState,
    recipient_conn: u64,
    side: u8,
    subject_char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    send_olympiad_user_info(state, recipient_conn, side, subject_char_id, outbound);
    send_olympiad_spelled_info(state, recipient_conn, subject_char_id, outbound);
}

fn cleanse_player_for_olympiad(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some((gid, _)) = state.sim.parties.group_for_char(char_id) {
        super::party::remove_member_from_party(
            state,
            gid,
            char_id,
            super::party::PartyRemovalReason::Left,
            outbound,
        );
    }
    super::summon::unsummon_for_owner_with_store(state, char_id, Some(store), outbound);
    let unequipped_hero = match store.lock() {
        Ok(mut st) => match st.unequip_hero_weapons_atomic(char_id) {
            Ok(unequipped) => unequipped,
            Err(err) => {
                eprintln!(
                    "[olympiad] failed to unequip hero weapons for char_id={char_id}: {err}"
                );
                false
            }
        },
        Err(_) => {
            eprintln!(
                "[olympiad] store lock poisoned while unequipping hero weapons for char_id={char_id}"
            );
            false
        }
    };
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
        let now_wall = state.wall_clock.now_ms();
        let cleared = state.sessions.get_mut(&conn_id).is_some_and(|s| {
            let changed = super::effects::clear_effects_preserving_henna(&mut s.effects);
            if changed {
                s.next_effect_expiry_ms = None;
            }
            changed
        });
        if cleared {
            super::effects::refresh_player_after_effect_change(
                world_data, store, state, conn_id, now_wall, true, outbound,
            );
            let empty_pkt = super::effects::build_abnormal_status_update_packet(&[], now_wall);
            queue_send(&mut state.sessions, conn_id, &empty_pkt, outbound);
        }
        if unequipped_hero {
            refresh_actor_equipment_and_stats(
                world_data, store, state, conn_id, true, true, true, outbound,
            );
        }
    }
}

fn spectators_of_stadium(state: &WorldState, stadium_idx: usize) -> Vec<i64> {
    state
        .sim
        .olympiad
        .spectators
        .iter()
        .filter_map(|(&cid, spec)| (spec.stadium_idx == stadium_idx).then_some(cid))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn begin_stadium_prep(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    m: &mut OlympiadMatch,
    prep_seconds: i64,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(spec) = state.sim.olympiad.spectators.remove(&m.char_a_id) {
        m.return_a = spec.return_pos;
    } else if let Some(ra) = player_pos_and_head(state, m.char_a_id) {
        m.return_a = ra;
    }
    if let Some(&ca) = state.char_to_conn.get(&m.char_a_id) {
        if let Some((kx, ky, kz)) = super::vehicles::on_player_teleported(state, ca, outbound) {
            m.return_a = (kx, ky, kz, m.return_a.3);
        }
    }
    if let Some(spec) = state.sim.olympiad.spectators.remove(&m.char_b_id) {
        m.return_b = spec.return_pos;
    } else if let Some(rb) = player_pos_and_head(state, m.char_b_id) {
        m.return_b = rb;
    }
    if let Some(&cb) = state.char_to_conn.get(&m.char_b_id) {
        if let Some((kx, ky, kz)) = super::vehicles::on_player_teleported(state, cb, outbound) {
            m.return_b = (kx, ky, kz, m.return_b.3);
        }
    }
    let (ax, ay, az, bx, by, bz, _, _, _) = OLYMPIAD_STADIUMS[m.stadium_idx];
    let now_wall = state.wall_clock.now_ms();
    #[cfg(feature = "bots")]
    let b_is_hvb_bot = super::bots::cold_olympiad::is_hvb_bot_in_match(state, m.id, m.char_b_id);
    #[cfg(not(feature = "bots"))]
    let b_is_hvb_bot = false;
    // C4 protocol 656 does not reset skill reuse timers on Olympiad entry;
    // buffs, summons, cubics, parties, mounts, and Hero weapons are cleared and
    // HP/MP/CP are restored to full. Skip `cleanse_player_for_olympiad` for an
    // H-vs-B bot so `prepare_hvb_bot_for_stadium` performs the single Hero-weapon
    // unequip and invalidates any cached bot view atomically.
    cleanse_player_for_olympiad(world_data, store, state, m.char_a_id, outbound);
    if !b_is_hvb_bot {
        cleanse_player_for_olympiad(world_data, store, state, m.char_b_id, outbound);
    }
    for cid in [m.char_a_id, m.char_b_id] {
        if b_is_hvb_bot && cid == m.char_b_id {
            continue;
        }
        if super::summon::clear_cubics_for_char(Some(store), state, cid, false, now_wall) {
            if let Some(&conn_id) = state.char_to_conn.get(&cid) {
                let _ = super::items::refresh_actor_equipment_and_stats(
                    world_data, store, state, conn_id, true, true, false, outbound,
                );
            }
        }
    }
    restore_full_vitals_and_revive(state, m.char_a_id, outbound);
    teleport_olympiad_actor(world_data, store, state, m.char_a_id, (ax, ay, az, 0), outbound);
    if b_is_hvb_bot {
        #[cfg(feature = "bots")]
        super::bots::cold_olympiad::prepare_hvb_bot_for_stadium(
            world_data,
            store,
            state,
            m.id,
            m.char_b_id,
            (bx, by, bz),
            now_ms,
            aoi_radius,
            outbound,
        );
    } else {
        restore_full_vitals_and_revive(state, m.char_b_id, outbound);
        teleport_olympiad_actor(world_data, store, state, m.char_b_id, (bx, by, bz, 32768), outbound);
    }
    #[cfg(not(feature = "bots"))]
    let _ = now_ms;
    refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    m.phase = OlympiadMatchPhase::Prep;
    m.last_countdown_sec = None;
    m.hud_dirty = false;
    m.last_vitals_a = actor_vitals_tuple(state, m.char_a_id);
    m.last_vitals_b = actor_vitals_tuple(state, m.char_b_id);

    let notice = format!(
        "Olympiad match begins! You have {prep_seconds} seconds to prepare."
    );
    if let Some(&ca) = state.char_to_conn.get(&m.char_a_id) {
        queue_send(&mut state.sessions, ca, &encode_ex_olympiad_mode(1), outbound);
        send_system_text(state, ca, &notice, outbound);
    }
    if let Some(&cb) = state.char_to_conn.get(&m.char_b_id) {
        queue_send(&mut state.sessions, cb, &encode_ex_olympiad_mode(2), outbound);
        send_system_text(state, cb, &notice, outbound);
    }
    broadcast_match_hud(state, m, outbound);
}

#[allow(clippy::too_many_arguments)]
fn build_fighter_hud_packets(
    state: &WorldState,
    char_id: i64,
    side: u8,
) -> Option<(Vec<u8>, Vec<u8>)> {
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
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
            effects.push((
                chunk[0],
                u16::try_from(chunk[1].clamp(0, i32::from(u16::MAX))).unwrap_or(u16::MAX),
                chunk[2],
            ));
        }
        let spelled_pkt = encode_ex_olympiad_spelled_info(char_id as i32, &effects);
        return Some((user_pkt, spelled_pkt));
    }
    #[cfg(feature = "bots")]
    {
        let (name, class_id, cur_hp, max_hp, cur_cp, max_cp) =
            super::bots::cold_olympiad::bot_hud_snapshot(state, char_id)?;
        let user_pkt = encode_ex_olympiad_user_info(
            side,
            char_id as i32,
            &name,
            class_id,
            cur_hp,
            max_hp,
            cur_cp,
            max_cp,
        );
        let spelled_pkt = encode_ex_olympiad_spelled_info(char_id as i32, &[]);
        Some((user_pkt, spelled_pkt))
    }
    #[cfg(not(feature = "bots"))]
    {
        None
    }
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
    for (&spec_cid, spec) in &state.sim.olympiad.spectators {
        if spec.match_id == Some(m.id) || spec.stadium_idx == m.stadium_idx {
            if let Some(&cs) = state.char_to_conn.get(&spec_cid) {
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
    let (Some(ret_a), Some(ret_b)) = (
        player_pos_and_head(state, char_a_id),
        player_pos_and_head(state, char_b_id),
    ) else {
        return;
    };
    let cycle = store
        .lock()
        .ok()
        .and_then(|st| st.olympiad_current_cycle().ok())
        .unwrap_or(1);
    let match_id = state.sim.olympiad.next_match_id;
    state.sim.olympiad.next_match_id = match_id.saturating_add(1);
    let epoch_now = state.epoch_now_ms();
    let pre_notice_secs = state.sim.config.olympiad.pre_notice_seconds.max(0);
    let prep_secs = state.sim.config.olympiad.prep_seconds.max(0);
    let mut m = OlympiadMatch {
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
        phase: OlympiadMatchPhase::PreNotice,
        defeated_char_id: None,
        disconnected_char_id: None,
        last_countdown_sec: None,
        hud_dirty: false,
        last_vitals_a: (0, 0, 0, 0),
        last_vitals_b: (0, 0, 0, 0),
    };
    if pre_notice_secs > 0 {
        let notice = format!(
            "You will be moved to the Grand Olympiad Stadium in {pre_notice_secs} second(s)."
        );
        if let Some(&ca) = state.char_to_conn.get(&char_a_id) {
            send_system_text(state, ca, &notice, outbound);
        }
        if let Some(&cb) = state.char_to_conn.get(&char_b_id) {
            send_system_text(state, cb, &notice, outbound);
        }
    } else {
        begin_stadium_prep(
            world_data,
            store,
            state,
            &mut m,
            prep_secs,
            now_ms,
            aoi_radius,
            show_monster_level,
            outbound,
        );
    }
    state.sim.olympiad.matches.push(m);
}

/// Starts a solo human-vs-bot Olympiad match through the same `OlympiadMatch`
/// lifecycle (`PreNotice -> Prep -> Fighting`), registering bot state via
/// `cold_olympiad::record_hvb_match_before_prep` before `begin_stadium_prep`.
#[cfg(feature = "bots")]
#[allow(clippy::too_many_arguments)]
pub(super) fn start_hvb_match(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    fight_type: &'static str,
    human_char_id: i64,
    bot_char_id: i64,
    bot_return: (i32, i32, i32, i32),
    stadium_idx: usize,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u64> {
    let ret_a = player_pos_and_head(state, human_char_id)?;
    let cycle = store
        .lock()
        .ok()
        .and_then(|st| st.olympiad_current_cycle().ok())
        .unwrap_or(1);
    let match_id = state.sim.olympiad.next_match_id;
    state.sim.olympiad.next_match_id = match_id.saturating_add(1);
    let epoch_now = state.epoch_now_ms();
    let pre_notice_secs = state.sim.config.olympiad.pre_notice_seconds.max(0);
    let prep_secs = state.sim.config.olympiad.prep_seconds.max(0);
    if !super::bots::cold_olympiad::record_hvb_match_before_prep(
        state,
        match_id,
        human_char_id,
        bot_char_id,
        stadium_idx,
        now_ms,
    ) {
        return None;
    }
    let mut m = OlympiadMatch {
        id: match_id,
        cycle,
        fight_type,
        stadium_idx,
        char_a_id: human_char_id,
        char_b_id: bot_char_id,
        return_a: ret_a,
        return_b: bot_return,
        damage_a: 0.0,
        damage_b: 0.0,
        started_at_ms: now_ms,
        started_epoch_ms: epoch_now,
        phase: OlympiadMatchPhase::PreNotice,
        defeated_char_id: None,
        disconnected_char_id: None,
        last_countdown_sec: None,
        hud_dirty: false,
        last_vitals_a: (0, 0, 0, 0),
        last_vitals_b: (0, 0, 0, 0),
    };
    if pre_notice_secs > 0 {
        let notice = format!(
            "You will be moved to the Grand Olympiad Stadium in {pre_notice_secs} second(s)."
        );
        if let Some(&ca) = state.char_to_conn.get(&human_char_id) {
            send_system_text(state, ca, &notice, outbound);
        }
    } else {
        begin_stadium_prep(
            world_data,
            store,
            state,
            &mut m,
            prep_secs,
            now_ms,
            aoi_radius,
            show_monster_level,
            outbound,
        );
    }
    state.sim.olympiad.matches.push(m);
    Some(match_id)
}

/// Atomically settles one Olympiad match (`classed` / `non_classed`) using the
/// canonical C4 point-transfer divisor and `olympiad_match_win_gate_passes` reward,
/// without touching sessions or hot-world state. Shared by live stadium matches and
/// unspectated cold bot-vs-bot matches.
#[allow(clippy::too_many_arguments)]
pub(super) fn settle_match_record_atomic(
    store: &Arc<Mutex<WorldStore>>,
    cycle: i64,
    fight_type: &str,
    char_a_id: i64,
    char_b_id: i64,
    winner_id: Option<i64>,
    divisor: i64,
    started_epoch_ms: i64,
    ended_epoch_ms: i64,
) -> (i64, io::Result<(i64, i64, i64)>) {
    let win_gate_passes = winner_id
        .map(|_| olympiad_match_win_gate_passes(fight_type))
        .unwrap_or(0);
    let reward = (win_gate_passes > 0).then_some((
        NOBLESSE_GATE_PASS_ITEM_ID,
        NOBLESSE_GATE_PASS_NAME,
        win_gate_passes,
    ));
    let settle_res = store
        .lock()
        .map_err(|_| io::Error::new(io::ErrorKind::Other, "store lock poisoned"))
        .and_then(|mut st| {
            st.settle_olympiad_match_with_reward_atomic(
                cycle,
                fight_type,
                char_a_id,
                char_b_id,
                winner_id,
                divisor,
                started_epoch_ms,
                ended_epoch_ms,
                reward,
            )
        });
    (win_gate_passes, settle_res)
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
        let entered_stadium = m.phase != OlympiadMatchPhase::PreNotice;
        let (win_gate_passes, settle_res) = settle_match_record_atomic(
            store,
            m.cycle,
            m.fight_type,
            m.char_a_id,
            m.char_b_id,
            winner,
            divisor,
            m.started_epoch_ms,
            epoch_now,
        );
        let reward_awarded = settle_res.is_ok() && win_gate_passes > 0;
        let summary = match settle_res {
            Ok((delta, _w_after, _l_after)) => match winner {
                Some(w) if win_gate_passes > 0 => {
                    format!(
                        "Olympiad match ended ({reason}): winner={w}, delta={delta} pts, +{win_gate_passes} Noblesse Gate Passes."
                    )
                }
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
        if reward_awarded {
            if let Some(wid) = winner {
                if let Some(&wc) = state.char_to_conn.get(&wid) {
                    refresh_actor_equipment_and_stats(
                        world_data, store, state, wc, true, false, true, outbound,
                    );
                }
            }
        }
        let end_pkt = encode_ex_olympiad_match_end();
        let exit_mode = encode_ex_olympiad_mode(0);
        #[cfg(feature = "bots")]
        let (is_hvb_match, hvb_bot_teleported) =
            super::bots::cold_olympiad::restore_hvb_bot_after_match(
                world_data,
                store,
                state,
                m.id,
                m.char_b_id,
                entered_stadium,
                aoi_radius,
                outbound,
            );
        #[cfg(feature = "bots")]
        if hvb_bot_teleported {
            teleported = true;
        }
        #[cfg(not(feature = "bots"))]
        let is_hvb_match = false;
        for (cid, ret) in [(m.char_a_id, m.return_a), (m.char_b_id, m.return_b)] {
            if is_hvb_match && cid == m.char_b_id {
                continue;
            }
            if state.char_to_conn.contains_key(&cid) {
                if entered_stadium {
                    restore_full_vitals_and_revive(state, cid, outbound);
                    teleport_olympiad_actor(world_data, store, state, cid, ret, outbound);
                    teleported = true;
                }
                if let Some(&conn_id) = state.char_to_conn.get(&cid) {
                    queue_send(&mut state.sessions, conn_id, &end_pkt, outbound);
                    queue_send(&mut state.sessions, conn_id, &exit_mode, outbound);
                    send_system_text(state, conn_id, &summary, outbound);
                }
            }
        }
        let matching_specs: Vec<i64> = state
            .sim
            .olympiad
            .spectators
            .iter()
            .filter_map(|(&cid, spec)| {
                (spec.match_id == Some(m.id) || spec.stadium_idx == m.stadium_idx).then_some(cid)
            })
            .collect();
        for spec_cid in matching_specs {
            if let Some(spec) = state.sim.olympiad.spectators.remove(&spec_cid) {
                if let Some(&sc) = state.char_to_conn.get(&spec_cid) {
                    queue_send(&mut state.sessions, sc, &end_pkt, outbound);
                    if spec.observation_mode {
                        let ret_obs = encode_observation_return(
                            spec.return_pos.0,
                            spec.return_pos.1,
                            spec.return_pos.2,
                        );
                        queue_send(&mut state.sessions, sc, &ret_obs, outbound);
                    }
                    queue_send(&mut state.sessions, sc, &exit_mode, outbound);
                    send_system_text(state, sc, &summary, outbound);
                }
                teleport_olympiad_actor(world_data, store, state, spec_cid, spec.return_pos, outbound);
                teleported = true;
            }
        }
    }
    #[cfg(feature = "bots")]
    super::bots::cold_olympiad::reset_hvb_pair_throttle(state);
    if teleported {
        refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    }
}

fn pop_non_classed_pair(
    queue: &mut Vec<i64>,
    matching_active: &mut bool,
    min_participants: usize,
) -> Option<(i64, i64)> {
    if !olympiad_queue_can_start(queue.len(), *matching_active, min_participants) {
        return None;
    }
    *matching_active = true;
    let a = queue.remove(0);
    let b = queue.remove(0);
    if queue.len() < 2 {
        *matching_active = false;
    }
    Some((a, b))
}

fn pop_classed_pair(
    queue: &mut Vec<(i64, i32)>,
    active_classes: &mut HashSet<i32>,
    min_participants: usize,
) -> Option<(i64, i64)> {
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for &(_, cid) in queue.iter() {
        *counts.entry(cid).or_insert(0) += 1;
    }
    active_classes.retain(|cid| counts.get(cid).copied().unwrap_or(0) >= 2);
    let mut seen: HashMap<i32, usize> = HashMap::new();
    for (idx, &(_, cid)) in queue.iter().enumerate() {
        let len = counts.get(&cid).copied().unwrap_or(0);
        let is_active = active_classes.contains(&cid);
        if !olympiad_queue_can_start(len, is_active, min_participants) {
            continue;
        }
        if let Some(&first_idx) = seen.get(&cid) {
            active_classes.insert(cid);
            let b = queue.remove(idx).0;
            let a = queue.remove(first_idx).0;
            if len.saturating_sub(2) < 2 {
                active_classes.remove(&cid);
            }
            return Some((a, b));
        }
        seen.insert(cid, idx);
    }
    None
}

/// Drives Olympiad cache hydration, calendar bounds, weekly `+3` bonus, min-5 matchmaking,
/// `PreNotice -> Prep -> Fighting` transitions, live `ExOlympiad*` packets, and rollover.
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
    let cfg = state.sim.config.olympiad.clone();
    if !state.sim.olympiad.caches_hydrated {
        sync_all_caches_from_store(store, state);
        let (default_start, default_end) = olympiad_month_bounds_utc(epoch_now);
        if let Ok(mut st) = store.lock() {
            match st.ensure_olympiad_cycle_window_ms(default_start, default_end) {
                Ok((s_ms, e_ms, step)) => {
                    state.sim.olympiad.cycle_start_ms = Some(s_ms);
                    state.sim.olympiad.cycle_end_ms = Some(e_ms);
                    state.sim.olympiad.weekly_bonus_step = step;
                }
                Err(err) => eprintln!("[olympiad] failed to initialize cycle window: {err}"),
            }
        }
        if cfg.cycle_seconds > 0 {
            state.sim.olympiad.cycle_start_ms = Some(epoch_now);
            state.sim.olympiad.cycle_end_ms =
                Some(epoch_now.saturating_add(cfg.cycle_seconds.saturating_mul(1_000)));
        }
        if cfg.week_seconds > 0 {
            state.sim.olympiad.bonus_origin_ms = Some(epoch_now);
        }
        state.sim.olympiad.caches_hydrated = true;
    }

    // Weekly +3 bonus schedule driven by `olympiad_points_at_day` (`7/14/21/28`, max 4 steps).
    let (bonus_origin, week_ms) = if cfg.week_seconds > 0 {
        let origin = *state.sim.olympiad.bonus_origin_ms.get_or_insert(epoch_now);
        (origin, cfg.week_seconds.saturating_mul(1_000))
    } else {
        (
            state
                .sim
                .olympiad
                .cycle_start_ms
                .unwrap_or_else(|| olympiad_month_bounds_utc(epoch_now).0),
            7 * 86_400_000,
        )
    };
    if week_ms > 0 {
        let elapsed_weeks = (epoch_now.saturating_sub(bonus_origin) / week_ms).max(0);
        let simulated_days = elapsed_weeks.saturating_mul(7);
        let expected_pts = olympiad_points_at_day(
            simulated_days,
            OLYMPIAD_WEEKLY_POINTS,
            OLYMPIAD_WEEKLY_BONUS_COUNT,
        );
        let target_step = ((expected_pts - OLYMPIAD_INITIAL_POINTS) / OLYMPIAD_WEEKLY_POINTS)
            .clamp(0, OLYMPIAD_WEEKLY_BONUS_COUNT);
        if target_step > state.sim.olympiad.weekly_bonus_step {
            if let Ok(mut st) = store.lock() {
                match st.apply_olympiad_weekly_bonus_atomic(
                    target_step,
                    OLYMPIAD_WEEKLY_POINTS,
                    epoch_now,
                ) {
                    Ok(new_step) => state.sim.olympiad.weekly_bonus_step = new_step,
                    Err(err) => eprintln!("[olympiad] weekly bonus update failed: {err}"),
                }
            }
        }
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
                    let (next_start, next_end) = if cfg.cycle_seconds > 0 {
                        (
                            epoch_now,
                            epoch_now.saturating_add(cfg.cycle_seconds.saturating_mul(1_000)),
                        )
                    } else {
                        let (month_start, next_end) = olympiad_month_bounds_utc(epoch_now);
                        (epoch_now.max(month_start), next_end)
                    };
                    state.sim.olympiad.cycle_start_ms = Some(next_start);
                    state.sim.olympiad.cycle_end_ms = Some(next_end);
                    state.sim.olympiad.weekly_bonus_step = 0;
                    if cfg.week_seconds > 0 {
                        state.sim.olympiad.bonus_origin_ms = Some(epoch_now);
                    }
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

    // Drop offline characters from live queues before pairing (cold bot-vs-bot
    // matches run unspectated in `bots::cold_olympiad` so live humans are never
    // paired with headless bots).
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
        .retain(|id| online.contains(&id));
    reconcile_queue_flags(&mut state.sim.olympiad);

    let min_p = cfg.min_participants.max(2);
    if is_window_open(state) {
        while let Some(stadium_idx) = first_free_stadium(&state.sim.olympiad.matches) {
            let active_nc = state
                .sim
                .olympiad
                .matches
                .iter()
                .filter(|m| m.fight_type == "non_classed")
                .count();
            let active_c = state
                .sim
                .olympiad
                .matches
                .iter()
                .filter(|m| m.fight_type == "classed")
                .count();
            let nc_len = state.sim.olympiad.non_classed_queue.len();
            let nc_active = state.sim.olympiad.non_classed_matching_active;
            if active_nc < OLYMPIAD_NON_CLASSED_PRIORITY_CAP
                && olympiad_queue_can_start(nc_len, nc_active, min_p)
            {
                if let Some((a, b)) = pop_non_classed_pair(
                    &mut state.sim.olympiad.non_classed_queue,
                    &mut state.sim.olympiad.non_classed_matching_active,
                    min_p,
                ) {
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
            } else if active_c < OLYMPIAD_CLASSED_PRIORITY_CAP {
                if let Some((a, b)) = pop_classed_pair(
                    &mut state.sim.olympiad.classed_queue,
                    &mut state.sim.olympiad.classed_matching_active,
                    min_p,
                ) {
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
                } else if let Some((a, b)) = pop_non_classed_pair(
                    &mut state.sim.olympiad.non_classed_queue,
                    &mut state.sim.olympiad.non_classed_matching_active,
                    min_p,
                ) {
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
            } else if let Some((a, b)) = pop_non_classed_pair(
                &mut state.sim.olympiad.non_classed_queue,
                &mut state.sim.olympiad.non_classed_matching_active,
                min_p,
            ) {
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
            } else if let Some((a, b)) = pop_classed_pair(
                &mut state.sim.olympiad.classed_queue,
                &mut state.sim.olympiad.classed_matching_active,
                min_p,
            ) {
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
            } else {
                break;
            }
        }
    } else {
        state.sim.olympiad.non_classed_matching_active = false;
        state.sim.olympiad.classed_matching_active.clear();
    }

    // Human-vs-human pairing always runs first above. When a lone human remains
    // waiting in a pool and bots are enabled, pair against an eligible Noblesse
    // bot without stealing any human from a multi-human pool.
    #[cfg(feature = "bots")]
    super::bots::cold_olympiad::try_pair_solo_humans_with_bots(
        world_data,
        store,
        state,
        now_ms,
        aoi_radius,
        show_monster_level,
        outbound,
    );

    // Drive active human-vs-bot matches while `state.sim.olympiad.matches` is
    // intact so combat hooks (`check_olympiad_interaction`, `on_player_damage`,
    // `on_player_death`) see the live match.
    #[cfg(feature = "bots")]
    super::bots::cold_olympiad::tick_human_vs_bot_matches(
        world_data,
        store,
        state,
        now_ms,
        aoi_radius,
        outbound,
    );

    let pre_ms = u64::try_from(cfg.pre_notice_seconds.max(0))
        .unwrap_or(0)
        .saturating_mul(1000);
    let prep_ms = u64::try_from(cfg.prep_seconds.max(0))
        .unwrap_or(0)
        .saturating_mul(1000);
    let total_ms = pre_ms
        .saturating_add(prep_ms)
        .saturating_add(u64::try_from(cfg.match_seconds.max(1)).unwrap_or(1).saturating_mul(1000));
    let divisor = state.sim.olympiad.divisor;

    let mut finished: Vec<(OlympiadMatch, Option<i64>, &'static str)> = Vec::new();
    let mut enter_prep: Vec<usize> = Vec::new();
    let mut started_fighting: Vec<OlympiadMatch> = Vec::new();
    let mut countdown_msgs: Vec<(i64, i64, i64)> = Vec::new();
    let mut hud_updates: Vec<OlympiadMatch> = Vec::new();
    let mut vitals_updates: Vec<(usize, i64, i64, bool, bool)> = Vec::new();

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
            if m.phase == OlympiadMatchPhase::PreNotice && elapsed >= pre_ms {
                enter_prep.push(remaining.len());
            } else if m.phase == OlympiadMatchPhase::Prep {
                let prep_end = pre_ms.saturating_add(prep_ms);
                if elapsed >= prep_end {
                    m.phase = OlympiadMatchPhase::Fighting;
                    m.hud_dirty = false;
                    m.last_vitals_a = actor_vitals_tuple(state, m.char_a_id);
                    m.last_vitals_b = actor_vitals_tuple(state, m.char_b_id);
                    started_fighting.push(m.clone());
                } else {
                    let rem_sec = prep_end.saturating_sub(elapsed).div_ceil(1000) as i64;
                    let milestone = matches!(rem_sec, 40 | 30 | 20 | 10 | 5 | 4 | 3 | 2 | 1);
                    if milestone && m.last_countdown_sec != Some(rem_sec) {
                        m.last_countdown_sec = Some(rem_sec);
                        countdown_msgs.push((m.char_a_id, m.char_b_id, rem_sec));
                    }
                }
            } else if m.phase == OlympiadMatchPhase::Fighting {
                let va = actor_vitals_tuple(state, m.char_a_id);
                let vb = actor_vitals_tuple(state, m.char_b_id);
                let ch_a = va != m.last_vitals_a;
                let ch_b = vb != m.last_vitals_b;
                if m.hud_dirty {
                    m.hud_dirty = false;
                    m.last_vitals_a = va;
                    m.last_vitals_b = vb;
                    hud_updates.push(m.clone());
                } else if ch_a || ch_b {
                    m.last_vitals_a = va;
                    m.last_vitals_b = vb;
                    vitals_updates.push((m.stadium_idx, m.char_a_id, m.char_b_id, ch_a, ch_b));
                }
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

    for idx in enter_prep {
        let mut m = state.sim.olympiad.matches[idx].clone();
        begin_stadium_prep(
            world_data,
            store,
            state,
            &mut m,
            cfg.prep_seconds.max(0),
            now_ms,
            aoi_radius,
            show_monster_level,
            outbound,
        );
        state.sim.olympiad.matches[idx] = m;
    }

    for (stadium_idx, a, b, ch_a, ch_b) in vitals_updates {
        if ch_a {
            if let Some(&cb) = state.char_to_conn.get(&b) {
                send_olympiad_user_info(state, cb, 1, a, outbound);
            }
            for spec_cid in spectators_of_stadium(state, stadium_idx) {
                if let Some(&cs) = state.char_to_conn.get(&spec_cid) {
                    send_olympiad_user_info(state, cs, 1, a, outbound);
                }
            }
        }
        if ch_b {
            if let Some(&ca) = state.char_to_conn.get(&a) {
                send_olympiad_user_info(state, ca, 2, b, outbound);
            }
            for spec_cid in spectators_of_stadium(state, stadium_idx) {
                if let Some(&cs) = state.char_to_conn.get(&spec_cid) {
                    send_olympiad_user_info(state, cs, 2, b, outbound);
                }
            }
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
    // Drain any in-flight cold bot-vs-bot matches into the completing cycle and
    // flush pending bot-life snapshots before evaluating Heroes and resetting points.
    super::bots::drain_cold_olympiad_before_cycle_settlement(store, state, now_ms);
    let settlement = {
        let mut st = store
            .lock()
            .map_err(|_| io::Error::new(io::ErrorKind::Other, "store lock poisoned"))?;
        st.settle_olympiad_cycle_atomic(&params, now_ms)?
    };
    state.sim.olympiad.classed_queue.clear();
    state.sim.olympiad.non_classed_queue.clear();
    state.sim.olympiad.non_classed_matching_active = false;
    state.sim.olympiad.classed_matching_active.clear();
    let leftover_spectators: Vec<(i64, OlympiadSpectator)> = state
        .sim
        .olympiad
        .spectators
        .drain()
        .collect();
    if !leftover_spectators.is_empty() {
        let end_pkt = encode_ex_olympiad_match_end();
        let mode0_pkt = encode_ex_olympiad_mode(0);
        for (spec_cid, spec) in leftover_spectators {
            if let Some(&conn_id) = state.char_to_conn.get(&spec_cid) {
                queue_send(&mut state.sessions, conn_id, &end_pkt, outbound);
                if spec.observation_mode {
                    let ret_obs = encode_observation_return(
                        spec.return_pos.0,
                        spec.return_pos.1,
                        spec.return_pos.2,
                    );
                    queue_send(&mut state.sessions, conn_id, &ret_obs, outbound);
                }
                queue_send(&mut state.sessions, conn_id, &mode0_pkt, outbound);
                send_system_text(
                    state,
                    conn_id,
                    "Olympiad cycle ended. Returning from spectator mode.",
                    outbound,
                );
            }
            teleport_olympiad_actor(world_data, store, state, spec_cid, spec.return_pos, outbound);
        }
        refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    }
    for cid in &settlement.cleared_hero_ids {
        state.sim.olympiad.active_heroes.remove(cid);
    }
    let mut refresh_ids: HashSet<i64> = HashSet::new();
    refresh_ids.extend(settlement.cleared_hero_ids.iter().copied());
    refresh_ids.extend(settlement.impounded_weapon_chars.iter().copied());
    for cid in refresh_ids {
        if let Some(&conn_id) = state.char_to_conn.get(&cid) {
            if settlement.cleared_hero_ids.contains(&cid) {
                sync_player_skills_from_store(store, state, conn_id, cid, outbound);
            }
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
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.min_participants = 2;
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

        // Town viewers cleared immediately; stadium mutual visibility waits for both Appearing (0x30).
        assert!(!state.sessions[&1].known_actors.contains(&outsider), "a dropped town outsider");
        assert!(!state.sessions[&3].known_actors.contains(&a), "town outsider dropped a");
        assert!(!state.sessions[&3].known_actors.contains(&b), "town outsider dropped b");
        assert!(!state.sessions[&1].known_actors.contains(&b), "b hidden before Appearing (0x30)");
        runtime.on_appeared(&mut state, 1, &mut out);
        assert!(!state.sessions[&1].known_actors.contains(&b), "b still hidden before b sends 0x30");
        runtime.on_appeared(&mut state, 2, &mut out);
        assert!(state.sessions[&1].known_actors.contains(&b), "a sees b in stadium after both 0x30");
        assert!(state.sessions[&2].known_actors.contains(&a), "b sees a in stadium after both 0x30");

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
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0 + (l2_siege_core::olympiad::OLYMPIAD_PREP_SECONDS as u64) * 1000, aoi_r, show_lvl, &mut out);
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
        // Town viewer restored once each returned fighter sends Appearing (0x30).
        assert!(!state.sessions[&3].known_actors.contains(&a), "a hidden from town before 0x30");
        assert!(!state.sessions[&3].known_actors.contains(&b), "b hidden from town before 0x30");
        runtime.on_appeared(&mut state, 1, &mut out);
        runtime.on_appeared(&mut state, 2, &mut out);
        assert!(state.sessions[&3].known_actors.contains(&a), "outsider sees a again after return 0x30");
        assert!(state.sessions[&3].known_actors.contains(&b), "outsider sees b again after return 0x30");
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
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t1 + (l2_siege_core::olympiad::OLYMPIAD_PREP_SECONDS as u64) * 1000, aoi_r, show_lvl, &mut out);
        on_player_damage(&mut state, a as u32, b as u32, 100);
        on_player_damage(&mut state, b as u32, a as u32, 400);
        tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            t1 + ((l2_siege_core::olympiad::OLYMPIAD_PREP_SECONDS + l2_siege_core::olympiad::OLYMPIAD_MATCH_SECONDS) as u64) * 1000,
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
        tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t2 + (l2_siege_core::olympiad::OLYMPIAD_PREP_SECONDS as u64) * 1000, aoi_r, show_lvl, &mut out);
        tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            t2 + ((l2_siege_core::olympiad::OLYMPIAD_PREP_SECONDS + l2_siege_core::olympiad::OLYMPIAD_MATCH_SECONDS) as u64) * 1000,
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
            // ceil(min(20, 16) / 3) = 6 => A=14, B=22
            assert_eq!((na.olympiad_points, nb.olympiad_points), (14, 22));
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
            assert!(st.character_by_id(c1).unwrap().items.iter().all(|i| i.self_id != NOBLESSE_GATE_PASS_ITEM_ID));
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
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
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
        // Returned contestants acknowledge their return teleport with Appearing (0x30).
        runtime.on_appeared(&mut state, 1, &mut out);
        runtime.on_appeared(&mut state, 2, &mut out);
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
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.min_participants = 2;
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
        let (ax, ay, az, _, _, _, _, _, _) = OLYMPIAD_STADIUMS[0];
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
    fn r1_prenotice_spectator_guards_queue_flags_and_nc_overflow() {
        let (tmp, runtime, manager_obj, _mon_obj) = test_runtime("r1_hardening");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let aoi_r = runtime.opts.aoi_radius;
        let show_lvl = runtime.opts.show_monster_level;
        state.sim.olympiad.window_minute_override = Some(21 * 60);
        state.sim.config.olympiad.pre_notice_seconds = 30;
        state.sim.config.olympiad.prep_seconds = 50;
        state.sim.config.olympiad.match_seconds = 180;
        state.sim.config.olympiad.min_participants = 5;

        let mut cids = Vec::new();
        for idx in 1..=11_u64 {
            let acc = format!("headless_{idx}");
            let name = format!("HeadlessChar{idx}");
            runtime.store.lock().unwrap().ensure_account(&acc, "test").unwrap();
            let cid = seed_player(
                &runtime,
                &mut state,
                idx,
                &acc,
                &name,
                76,
                88,
                147_472.0,
                -55_232.0,
                -2_728.0,
            );
            let now = state.epoch_now_ms();
            runtime
                .store
                .lock()
                .unwrap()
                .grant_noblesse_atomic(
                    &state.sim.olympiad.noblesse_params,
                    cid,
                    88,
                    &name,
                    76,
                    true,
                    true,
                    &[],
                    now,
                )
                .unwrap();
            state.sim.olympiad.noblesse_chars.insert(cid);
            set_talk(
                &mut state,
                idx,
                manager_obj,
                GRAND_OLYMPIAD_MANAGER_NPC_ID,
                "Grand Olympiad Manager",
            );
            cids.push(cid);
        }

        // 1. PreNotice phase rejects concurrent re-registration AND spectate.
        let now_ms = state.wall_clock.now_ms();
        let epoch_now = state.epoch_now_ms();
        state.sim.olympiad.matches.push(OlympiadMatch {
            id: 900,
            cycle: 1,
            fight_type: "non_classed",
            stadium_idx: 0,
            char_a_id: cids[0],
            char_b_id: cids[1],
            return_a: (147_472, -55_232, -2_728, 0),
            return_b: (147_472, -55_232, -2_728, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: now_ms,
            started_epoch_ms: epoch_now,
            phase: OlympiadMatchPhase::PreNotice,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        });
        assert!(is_assigned_to_olympiad_match(&state, cids[0]));
        assert!(handle_register(&runtime.store, &mut state, cids[0], 76, 88, false).is_err());
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "spectate", "1"], &mut out);
        assert!(has_action_failed(&out), "PreNotice contestant must not enter spectate");
        assert!(!is_spectating(&state, cids[0]));

        // Positive control: unassigned noble CAN enter spectate.
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 3, &["olympiad", "spectate", "1"], &mut out);
        assert!(is_spectating(&state, cids[2]), "unassigned noble must enter spectate");
        assert!(handle_register(&runtime.store, &mut state, cids[2], 76, 88, false).is_err());
        assert_eq!(
            check_olympiad_interaction(&state, cids[2] as u32, cids[3] as u32),
            Some((false, true)),
            "spectator must retain full immunity"
        );
        out.clear();
        let escaped = super::super::teleport::teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            3,
            83_400,
            147_943,
            -3_404,
            0,
            false,
            aoi_r,
            show_lvl,
            &mut out,
        );
        assert!(!escaped, "teleport_to_with_deps must reject spectating player");
        assert!(is_spectating(&state, cids[2]));

        // Defensive check: begin_stadium_prep preserves saved spectator return coords if ever paired.
        let mut fake_m = OlympiadMatch {
            id: 901,
            cycle: 1,
            fight_type: "non_classed",
            stadium_idx: 1,
            char_a_id: cids[2],
            char_b_id: cids[3],
            return_a: (0, 0, 0, 0),
            return_b: (0, 0, 0, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: now_ms,
            started_epoch_ms: state.epoch_now_ms(),
            phase: OlympiadMatchPhase::PreNotice,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        };
        begin_stadium_prep(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            &mut fake_m,
            50,
            1_000,
            aoi_r,
            show_lvl,
            &mut out,
        );
        assert_eq!(
            (fake_m.return_a.0, fake_m.return_a.1, fake_m.return_a.2),
            (147_472, -55_232, -2_728),
            "begin_stadium_prep must recover original pre-spectate coords instead of stadium coords"
        );

        // 2. Spectator disconnect restores original pre-spectate coordinates in SQLite.
        state.sim.olympiad.matches.clear();
        teleport_olympiad_actor(&runtime.world_data, &runtime.store, &mut state, cids[2], (147_472, -55_232, -2_728, 0), &mut out);
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 3, &["olympiad", "spectate", "2"], &mut out);
        assert!(is_spectating(&state, cids[2]));
        super::super::session::despawn_session_actor(&mut state, &runtime.store, 3, &mut out);
        {
            let conn = rusqlite::Connection::open(tmp.path.join("world.sqlite")).unwrap();
            let (lx, ly, lz): (i32, i32, i32) = conn
                .query_row(
                    "SELECT locX, locY, locZ FROM characters WHERE id = ?1",
                    [cids[2]],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(
                (lx, ly, lz),
                (147_472, -55_232, -2_728),
                "spectator disconnect must persist original town coords, not stadium coords"
            );
        }
        assert!(!is_spectating(&state, cids[2]));

        // 3. Queue hysteresis flags clear on unregister, disconnect, and cycle rollover.
        state.sim.olympiad.matches.clear();
        teleport_olympiad_actor(&runtime.world_data, &runtime.store, &mut state, cids[3], (147_472, -55_232, -2_728, 0), &mut out);
        state.sim.olympiad.non_classed_queue = vec![cids[3], cids[4]];
        state.sim.olympiad.non_classed_matching_active = true;
        state.sim.olympiad.classed_queue = vec![(cids[3], 88), (cids[4], 88)];
        state.sim.olympiad.classed_matching_active.insert(88);
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 4, &["olympiad", "unregister"], &mut out);
        assert!(!state.sim.olympiad.non_classed_matching_active);
        assert!(!state.sim.olympiad.classed_matching_active.contains(&88));

        state.sim.olympiad.non_classed_queue = vec![cids[4], cids[5]];
        state.sim.olympiad.non_classed_matching_active = true;
        state.sim.olympiad.classed_queue = vec![(cids[4], 88), (cids[5], 88)];
        state.sim.olympiad.classed_matching_active.insert(88);
        on_session_removed(&mut state, 5);
        assert!(!state.sim.olympiad.non_classed_matching_active);
        assert!(!state.sim.olympiad.classed_matching_active.contains(&88));

        state.sim.olympiad.non_classed_matching_active = true;
        state.sim.olympiad.classed_matching_active.insert(88);
        settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            aoi_r,
            show_lvl,
            &mut out,
        )
        .unwrap();
        assert!(!state.sim.olympiad.non_classed_matching_active);
        assert!(state.sim.olympiad.classed_matching_active.is_empty());

        // 4. Non-classed arena overflow past cap 8 when classed queue has no ready pair,
        //    plus positive control that ready classed queue retains priority under cap 6.
        let seed_nc_cap = |st: &mut WorldState| {
            st.sim.olympiad.matches.clear();
            for sidx in 0..OLYMPIAD_NON_CLASSED_PRIORITY_CAP {
                st.sim.olympiad.matches.push(OlympiadMatch {
                    id: 1000 + sidx as u64,
                    cycle: 1,
                    fight_type: "non_classed",
                    stadium_idx: sidx,
                    char_a_id: 90_000 + (sidx as i64) * 2,
                    char_b_id: 90_001 + (sidx as i64) * 2,
                    return_a: (0, 0, 0, 0),
                    return_b: (0, 0, 0, 0),
                    damage_a: 0.0,
                    damage_b: 0.0,
                    started_at_ms: now_ms,
                    started_epoch_ms: epoch_now,
                    phase: OlympiadMatchPhase::Fighting,
                    defeated_char_id: None,
                    disconnected_char_id: None,
                    last_countdown_sec: None,
                    hud_dirty: false,
                    last_vitals_a: (0, 0, 0, 0),
                    last_vitals_b: (0, 0, 0, 0),
                });
            }
        };

        seed_nc_cap(&mut state);
        state.sim.olympiad.classed_queue = vec![
            (cids[3], 88),
            (cids[4], 88),
            (cids[5], 88),
            (cids[6], 88),
            (cids[7], 88),
        ];
        state.sim.olympiad.non_classed_queue = vec![cids[8], cids[9], cids[10]];
        state.sim.olympiad.classed_matching_active.clear();
        state.sim.olympiad.non_classed_matching_active = true;
        out.clear();
        tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            now_ms + 1_000,
            aoi_r,
            show_lvl,
            &mut out,
        );
        let c_after = state
            .sim
            .olympiad
            .matches
            .iter()
            .filter(|m| m.fight_type == "classed")
            .count();
        assert!(c_after >= 1, "ready classed queue must take priority over non-classed overflow");

        seed_nc_cap(&mut state);
        state.sim.olympiad.classed_queue.clear();
        state.sim.olympiad.classed_matching_active.clear();
        state.sim.olympiad.non_classed_queue = vec![cids[5], cids[6], cids[7], cids[8], cids[9]];
        state.sim.olympiad.non_classed_matching_active = false;
        out.clear();
        tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            now_ms + 2_000,
            aoi_r,
            show_lvl,
            &mut out,
        );
        let nc_after = state
            .sim
            .olympiad
            .matches
            .iter()
            .filter(|m| m.fight_type == "non_classed")
            .count();
        assert!(
            nc_after > OLYMPIAD_NON_CLASSED_PRIORITY_CAP,
            "non-classed must overflow past cap 8 when classed queue is empty (got {nc_after})"
        );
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
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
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
        let (ax, ay, az, bx, by, _, _, _, _) = OLYMPIAD_STADIUMS[0];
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
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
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
        runtime.on_appeared(&mut state, 1, &mut out);
        let (ax, ay, az, bx, by, _, _, _, _) = OLYMPIAD_STADIUMS[0];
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
        assert!(
            state.sessions[&1].teleport_pending_until_ms
                >= l2_sim_clock::SimClock::now_ms(&state.wall_clock) + 1
        );
        // Real C4 clients follow TeleportToLocation (0x28) with Appeared (0x30).
        runtime.on_appeared(&mut state, 1, &mut out);
        assert_eq!(state.sessions[&1].teleport_pending_until_ms, 0);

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
        let castle_door_oid = 500_001u32;
        state.sessions.get_mut(&1).unwrap().known_doors.insert(castle_door_oid);
        state.sessions.get_mut(&1).unwrap().known_ch_doors.insert(door_oid);
        let now_ms = l2_sim_clock::SimClock::now_ms(&state.wall_clock);
        let mut out = Vec::new();
        super::super::movement::sync_environmental_zones(
            &wd, &runtime.store, &mut state, 1, 147_472, -55_232, -2_728, now_ms, &mut out,
        );
        assert_eq!(state.sessions[&1].env_mother_tree, Some((1, 2.0, 1.0, 115)));
        state.sessions.get_mut(&1).unwrap().env_swamp_move_mul = 0.5;

        // Teleport into Olympiad stadium: drains CH/castle doors immediately, defers env sync until 0x30.
        out.clear();
        let (ax, ay, az, _, _, _, _, _, _) = OLYMPIAD_STADIUMS[0];
        teleport_olympiad_actor(&wd, &runtime.store, &mut state, a, (ax, ay, az, 0), &mut out);
        assert!(state.sessions[&1].known_doors.is_empty(), "known_doors must drain on Olympiad teleport");
        assert!(state.sessions[&1].known_ch_doors.is_empty(), "known_ch_doors must drain on Olympiad teleport");
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| b.len() >= 5 && b[0] == 0x12 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == castle_door_oid as i32))),
            "expected DeleteObject (0x12) for drained castle door"
        );
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| b.len() >= 5 && b[0] == 0x12 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32))),
            "expected DeleteObject (0x12) for drained CH door"
        );
        assert!(
            super::super::teleport::complete_pending_teleport(
                &wd, &runtime.store, &mut state, 1, runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut out,
            )
        );
        assert!(state.sessions[&1].env_mother_tree.is_none(), "env_mother_tree must clear entering stadium after 0x30");
        assert_eq!(state.sessions[&1].env_swamp_move_mul, 1.0, "env_swamp_move_mul must clear entering stadium after 0x30");

        // Return to Mother Tree town: re-syncs Mother Tree and emits SystemMessage 114 after 0x30.
        out.clear();
        teleport_olympiad_actor(&wd, &runtime.store, &mut state, a, (147_472, -55_232, -2_728, 0), &mut out);
        assert!(state.sessions[&1].env_mother_tree.is_none(), "Mother Tree must wait for 0x30");
        assert!(
            super::super::teleport::complete_pending_teleport(
                &wd, &runtime.store, &mut state, 1, runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut out,
            )
        );
        assert_eq!(state.sessions[&1].env_mother_tree, Some((1, 2.0, 1.0, 115)));
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| b.len() >= 5 && b[0] == 0x64 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 114))),
            "expected SystemMessage 114 on return to Mother Tree after 0x30"
        );
    }

    #[test]
    fn start_match_cleanses_all_cubics_including_save_on_exit() {
        let (_tmp, runtime, _mgr, _mon) = test_runtime("oly_cubics");
        let mut state = runtime.state.lock().unwrap();
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.min_participants = 2;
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

    #[test]
    fn mid_month_settlement_anchors_cycle_start_without_retroactive_bonus() {
        let (_tmp, runtime, _, _) = test_runtime("mid_month_settle");
        let mut state = runtime.state.lock().unwrap();
        // Pin clock to 2026-12-20T12:00:00Z so >= 14 days have elapsed in the month
        // regardless of the host date (positive control: unfixed month-start reset would grant >= +6 pts).
        let pinned_epoch_ms: i64 = 1797768000000;
        state.sim.epoch_origin_ms = pinned_epoch_ms.saturating_sub(state.wall_clock.now_ms() as i64);
        let settle_epoch_ms = state.epoch_now_ms();
        let (month_start_ms, _) = olympiad_month_bounds_utc(settle_epoch_ms);
        assert!(
            settle_epoch_ms - month_start_ms >= 14 * 86_400_000,
            "pinned date must be at least 2 weeks past month start"
        );
        let a = seed_player(
            &runtime, &mut state, 1, "headless_1", "HeadlessChar1", 76, 88, 147_472.0, -55_232.0, -2_728.0,
        );
        let mut out = Vec::new();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 75, true, &mut out).unwrap();
        let settlement = settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        )
        .unwrap();
        assert_eq!(settlement.completed_cycle, 1);
        assert_eq!(settlement.new_cycle, 2);
        // Re-hydrate from SQLite (simulating a restart right after settlement).
        state.sim.olympiad.caches_hydrated = false;
        let now_ms = state.wall_clock.now_ms();
        tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            now_ms,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        );
        assert!(
            state.sim.olympiad.cycle_start_ms.is_some_and(|s| s >= settle_epoch_ms),
            "persisted cycle_start_ms must anchor at or after settle_epoch_ms, got {:?} vs {settle_epoch_ms}",
            state.sim.olympiad.cycle_start_ms
        );
        let row = runtime.store.lock().unwrap().olympiad_noble(a).unwrap().unwrap();
        assert_eq!(row.olympiad_points, 0, "freshly reset season must not receive retroactive weekly +3 bonuses");
        assert_eq!(state.sim.olympiad.weekly_bonus_step, 0);
    }

    #[test]
    fn non_classed_win_awards_50_gate_passes_and_classed_or_draw_awards_zero() {
        let (_dir, runtime, _a_oid, _b_oid) = test_runtime("oly-nc-bonus");
        let mut state = runtime.state.lock().unwrap();
        {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_1", "pw").unwrap();
            st.ensure_account("headless_2", "pw").unwrap();
        }
        let a = seed_player(&runtime, &mut state, 1, "headless_1", "HeadlessChar1", 76, 88, 0.0, 0.0, 0.0);
        let b = seed_player(&runtime, &mut state, 2, "headless_2", "HeadlessChar2", 76, 88, 0.0, 0.0, 0.0);
        let mut out = Vec::new();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 75, true, &mut out).unwrap();
        grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 2, 75, true, &mut out).unwrap();
        let gate_passes = |cid: i64| -> i64 {
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == NOBLESSE_GATE_PASS_ITEM_ID)
                .map(|i| i.amount)
                .sum()
        };
        let make_match = |id: u64, fight_type: &'static str| OlympiadMatch {
            id,
            cycle: 1,
            fight_type,
            stadium_idx: 0,
            char_a_id: a,
            char_b_id: b,
            return_a: (0, 0, 0, 0),
            return_b: (0, 0, 0, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: 0,
            started_epoch_ms: 0,
            phase: OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        };
        // Non-classed win awards 50 Gate Passes atomically to winner only.
        settle_and_return_matches(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            vec![(make_match(1, "non_classed"), Some(a), "defeat")],
            OLYMPIAD_WIN_TRANSFER_DIVISOR,
            1000,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        );
        assert_eq!(gate_passes(a), 50);
        assert_eq!(gate_passes(b), 0);
        // Classed win and draw award 0 direct Gate Passes.
        settle_and_return_matches(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            vec![
                (make_match(2, "classed"), Some(b), "defeat"),
                (make_match(3, "non_classed"), None, "timeout"),
            ],
            OLYMPIAD_WIN_TRANSFER_DIVISOR,
            2000,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        );
        assert_eq!(gate_passes(a), 50);
        assert_eq!(gate_passes(b), 0);
        assert!(is_hero_circlet(6842));
        assert!(!is_hero_circlet(7694));
        // Hero circlet (6842) equip is strictly gated on active Hero status.
        {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                a,
                crate::persistence::AddItemSpec {
                    self_id: 6842,
                    name: "Wings of Destiny Circlet".into(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap();
        }
        let circlet_oid = i32::try_from(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(a)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 6842)
                .unwrap()
                .id,
        )
        .unwrap();
        runtime.on_use_item(&mut state, 1, circlet_oid, &mut out);
        assert!(
            !runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(a)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 6842)
                .unwrap()
                .equipped,
            "non-hero must not equip Wings of Destiny Circlet (6842)"
        );
        state.sim.olympiad.active_heroes.insert(a);
        runtime.on_use_item(&mut state, 1, circlet_oid, &mut out);
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(a)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 6842)
                .unwrap()
                .equipped,
            "active hero must be able to equip Wings of Destiny Circlet (6842)"
        );
    }

    #[test]
    fn hero_circlet_enforces_trade_drop_warehouse_sell_store_pet_enchant_and_allows_destroy() {
        let (_dir, runtime, _a_oid, _b_oid) = test_runtime("hero-circlet-guards");
        let mut state = runtime.state.lock().unwrap();
        {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_1", "pw").unwrap();
            st.ensure_account("headless_2", "pw").unwrap();
        }
        let a = seed_player(&runtime, &mut state, 1, "headless_1", "HeadlessChar1", 76, 88, 0.0, 0.0, 0.0);
        let b = seed_player(&runtime, &mut state, 2, "headless_2", "HeadlessChar2", 76, 88, 0.0, 0.0, 0.0);
        // Add 6842 (Wings of Destiny Circlet), positive-control Short Sword (1),
        // and Enchant Armor D scroll (956) to character a.
        let (circlet_oid, sword_oid, scroll_oid) = {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                a,
                crate::persistence::AddItemSpec {
                    self_id: 6842,
                    name: "Wings of Destiny Circlet".into(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap();
            st.add_item(
                a,
                crate::persistence::AddItemSpec {
                    self_id: 1,
                    name: "Short Sword".into(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap();
            st.add_item(
                a,
                crate::persistence::AddItemSpec {
                    self_id: 956,
                    name: "Scroll: Enchant Armor (D)".into(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                a,
                crate::persistence::AddItemSpec {
                    self_id: 57,
                    name: "Adena".into(),
                    amount: 1000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            let items = st.character_by_id(a).unwrap().items;
            (
                items.iter().find(|i| i.self_id == 6842).unwrap().id,
                items.iter().find(|i| i.self_id == 1).unwrap().id,
                items.iter().find(|i| i.self_id == 956).unwrap().id,
            )
        };
        let (circlet_rec, sword_rec, all_items) = {
            let st = runtime.store.lock().unwrap();
            let items = st.character_by_id(a).unwrap().items;
            let c = items.iter().find(|i| i.id == circlet_oid).unwrap().clone();
            let s = items.iter().find(|i| i.id == sword_oid).unwrap().clone();
            (c, s, items)
        };
        // Warehouse deposit & freight: 6842 denied, Short Sword allowed.
        assert!(!super::super::warehouse::can_deposit_item(&runtime.world_data, &circlet_rec));
        assert!(!super::super::warehouse::can_freight_item(&runtime.world_data, &circlet_rec));
        assert!(super::super::warehouse::can_deposit_item(&runtime.world_data, &sword_rec));
        assert!(super::super::warehouse::can_freight_item(&runtime.world_data, &sword_rec));
        // NPC sell: 6842 denied, Short Sword allowed.
        assert!(!super::super::shop::can_sell_item(&runtime.world_data, &circlet_rec));
        assert!(super::super::shop::can_sell_item(&runtime.world_data, &sword_rec));
        // Pet transfer: 6842 denied, Short Sword allowed.
        assert!(super::super::summon::is_pet_deposit_restricted(&runtime.world_data, 6842));
        assert!(!super::super::summon::is_pet_deposit_restricted(&runtime.world_data, 1));
        // Enchant: 6842 explicitly rejected by validate_enchant_plan.
        let enc_cfg = l2_items_core::enchant_rules::EnchantConfig::default();
        assert!(super::super::enchant::validate_enchant_plan(
            &runtime.world_data,
            &enc_cfg,
            &all_items,
            super::super::enchant::ActiveEnchantItem { item_id: scroll_oid, self_id: 956 },
            circlet_oid,
        )
        .is_none());
        let mut out = Vec::new();
        // P2P trade: 6842 rejected, Short Sword accepted.
        state.sessions.get_mut(&1).unwrap().active_trade = Some(super::super::trade::ActiveTrade {
            partner_char_id: b,
            items: Vec::new(),
            confirmed: false,
        });
        state.sessions.get_mut(&2).unwrap().active_trade = Some(super::super::trade::ActiveTrade {
            partner_char_id: a,
            items: Vec::new(),
            confirmed: false,
        });
        runtime.on_add_trade_item(&mut state, 1, 0, i32::try_from(circlet_oid).unwrap(), 1, &mut out);
        assert!(state.sessions.get(&1).unwrap().active_trade.as_ref().unwrap().items.is_empty());
        runtime.on_add_trade_item(&mut state, 1, 0, i32::try_from(sword_oid).unwrap(), 1, &mut out);
        assert_eq!(state.sessions.get(&1).unwrap().active_trade.as_ref().unwrap().items.len(), 1);
        state.sessions.get_mut(&1).unwrap().active_trade = None;
        state.sessions.get_mut(&2).unwrap().active_trade = None;
        // Private store sell list: 6842 rejected, Short Sword accepted.
        runtime.on_private_store_manage_sell(&mut state, 1, &mut out);
        runtime.on_private_store_list_sell(
            &mut state,
            1,
            Some((false, vec![i32::try_from(circlet_oid).unwrap(), 1, 100])),
            &mut out,
        );
        assert!(state
            .sessions
            .get(&1)
            .unwrap()
            .private_store
            .as_ref()
            .is_none_or(|st| st.items.is_empty()));
        runtime.on_private_store_list_sell(
            &mut state,
            1,
            Some((false, vec![i32::try_from(sword_oid).unwrap(), 1, 100])),
            &mut out,
        );
        assert_eq!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .private_store
                .as_ref()
                .map(|st| st.items.len()),
            Some(1)
        );
        runtime.on_private_store_quit_sell(&mut state, 1, &mut out);
        // Private store buy list: 6842 rejected, Short Sword accepted.
        runtime.on_private_store_manage_buy(&mut state, 1, &mut out);
        runtime.on_private_store_list_buy(&mut state, 1, Some(vec![6842, 0, 1, 100]), &mut out);
        assert!(state
            .sessions
            .get(&1)
            .unwrap()
            .private_store
            .as_ref()
            .is_none_or(|st| st.buy_items.is_empty()));
        runtime.on_private_store_list_buy(&mut state, 1, Some(vec![1, 0, 1, 100]), &mut out);
        assert_eq!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .private_store
                .as_ref()
                .map(|st| st.buy_items.len()),
            Some(1)
        );
        runtime.on_private_store_quit_buy(&mut state, 1, &mut out);
        // Ground drop: 6842 stays in inventory; Short Sword drops.
        runtime.on_drop_item(&mut state, 1, i32::try_from(circlet_oid).unwrap(), 1, 0, 0, 0, &mut out);
        assert!(runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(a)
            .unwrap()
            .items
            .iter()
            .any(|i| i.id == circlet_oid));
        runtime.on_drop_item(&mut state, 1, i32::try_from(sword_oid).unwrap(), 1, 0, 0, 0, &mut out);
        assert!(!runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(a)
            .unwrap()
            .items
            .iter()
            .any(|i| i.id == sword_oid));
        // Destroy (TrashItem 0x59): 6842 IS destroyable (destruct == 1).
        runtime.on_trash_item(&mut state, 1, i32::try_from(circlet_oid).unwrap(), 1, &mut out);
        assert!(
            !runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(a)
                .unwrap()
                .items
                .iter()
                .any(|i| i.id == circlet_oid),
            "Wings of Destiny Circlet (6842) must remain destroyable"
        );
    }

    #[test]
    fn monument_heroes_emits_ex_hero_list_with_clan_and_empty_control() {
        use l2_c4_protocol::PacketReader;

        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("hero_list_2c4b");
        let mut state = runtime.state.lock().unwrap();
        let (a, b) = {
            let mut st = runtime.store.lock().unwrap();
            let mk = |st: &mut WorldStore, acc: &str, name: &str| {
                st.ensure_account(acc, "pw").unwrap();
                st.create_character(crate::persistence::NewCharacterSpec {
                    username: acc.into(),
                    name: name.into(),
                    class_id: 88,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 78,
                    hp: 3000.0,
                    max_hp: 3000.0,
                    mp: 1000.0,
                    max_mp: 1000.0,
                    cp: 1000.0,
                    max_cp: 1000.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap()
            };
            let ca = mk(&mut st, "headless_hl1", "HeroAlpha");
            let cb = mk(&mut st, "headless_hl2", "HeroBeta");
            for (conn, ch) in [(1_u64, &ca), (2_u64, &cb)] {
                let mut sess = ConnSession::new([0; 8]);
                sess.phase = ConnPhase::InWorld;
                sess.actor = Some(
                    super::super::packets::build_user_info_and_view_with_stats(
                        ch,
                        &runtime.world_data,
                        0,
                        true,
                    )
                    .1,
                );
                state.sessions.insert(conn, sess);
                state.char_to_conn.insert(ch.id, conn);
                let _ = state.hot_world.upsert_entity(EntitySpec {
                    entity_id: ch.id as u32,
                    flags: FLAG_ALIVE | l2_hot_world_core::FLAG_REAL_PLAYER,
                    hp: 3000.0,
                    max_hp: 3000.0,
                    mp: 1000.0,
                    max_mp: 1000.0,
                    cp: 1000.0,
                    max_cp: 1000.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    move_speed: 120.0,
                    hp_regen: 1.0,
                    mp_regen: 1.0,
                    cp_regen: 1.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                });
            }
            (ca.id, cb.id)
        };
        let mon_tpl = Arc::clone(
            runtime
                .world_data
                .npc_templates
                .get(&MONUMENT_OF_HEROES_NPC_ID)
                .expect("monument template"),
        );
        let mon_obj = spawn_oly_npc(&mut state, mon_tpl, 0.0, 0.0, 0.0);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(super::super::npc_dialog::ActiveNpcTalk {
            self_id: MONUMENT_OF_HEROES_NPC_ID,
            object_id: mon_obj,
            name: "Monument of Heroes".into(),
            title: String::new(),
        });

        let extract_ex_23 = |cmds: &[OutboundCmd], cid: u64| -> Vec<Vec<u8>> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(id, f) if *id == cid => {
                        l2_c4_protocol::unframe_body(f).ok().filter(|b| {
                            b.len() >= 3 && b[0] == 0xfe && u16::from_le_bytes([b[1], b[2]]) == 0x0023
                        }).map(|b| b.to_vec())
                    }
                    _ => None,
                })
                .collect()
        };

        // Empty control: no heroes yet -> count == 0 and exact 8-byte checksum zero-padding.
        let assert_checksum_pad = |r: &mut PacketReader<'_>| {
            let off = r.offset();
            let aligned4 = (off + 3) & !3;
            let expected_total = aligned4 + 4 + ((aligned4 + 4) % 8);
            assert_eq!(expected_total % 8, 0);
            assert_eq!(off + r.remaining(), expected_total);
            let rem = r.remaining();
            assert!(r.read_b(rem).unwrap().iter().all(|&b| b == 0));
        };
        let mut out = Vec::new();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "heroes"], &mut out);
        let empty = extract_ex_23(&out, 1).into_iter().next().expect("empty 0xfe:0x23");
        let mut r = PacketReader::new(&empty);
        assert_eq!(r.read_h().unwrap(), 0x0023);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_checksum_pad(&mut r);

        // Positive control: win 5 real Olympiad matches, settle cycle -> ExHeroList carries clan & wins.
        {
            let mut st = runtime.store.lock().unwrap();
            let _c = st.create_clan("HeroClan", a).unwrap();
            let nb = NoblesseParams::default();
            let now = 1_700_000_000_000_i64;
            st.grant_noblesse_atomic(&nb, a, 88, "HeroAlpha", 78, true, true, &[], now).unwrap();
            st.grant_noblesse_atomic(&nb, b, 88, "HeroBeta", 78, true, true, &[], now).unwrap();
            for i in 0..5_i64 {
                st.settle_olympiad_match_atomic(1, "classed", a, b, Some(a), 5, now + i, now + i + 1)
                    .unwrap();
            }
            let _ = st
                .settle_olympiad_cycle_atomic(&OlympiadParams::default(), now + 1000)
                .unwrap();
        }
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "heroes"], &mut out);
        let pkt = extract_ex_23(&out, 1).into_iter().next().expect("populated 0xfe:0x23");
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.read_h().unwrap(), 0x0023);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_s().unwrap(), "HeroAlpha");
        assert_eq!(r.read_d().unwrap(), 88);
        assert_eq!(r.read_s().unwrap(), "HeroClan");
        let _crest = r.read_d().unwrap();
        assert_eq!(r.read_s().unwrap(), "");
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(pkt.len() % 8, 0);

        // Negative control: wrong NPC rejects without emitting 0xfe:0x23.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(super::super::npc_dialog::ActiveNpcTalk {
            self_id: GRAND_OLYMPIAD_MANAGER_NPC_ID,
            object_id: mon_obj,
            name: "Grand Olympiad Manager".into(),
            title: String::new(),
        });
        out.clear();
        handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "heroes"], &mut out);
        assert!(extract_ex_23(&out, 1).is_empty());
    }

    #[test]
    fn write_hero_words_and_match_list_respect_hero_gate() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("oly_wire_quick");
        let mut state = runtime.state.lock().unwrap();
        let a = super::super::clan::tests::spawn_clan_player(&runtime, &mut state, 1, "headless_ow1", "HeroWord", 78);

        // Non-hero gets ActionFailed (0x25).
        let mut out = Vec::new();
        runtime.on_ex_write_hero_words(&mut state, 1, "For glory!", &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if l2_c4_protocol::unframe_body(f).ok().and_then(|b| b.first().copied()) == Some(0x25))));
        assert!(runtime.store.lock().unwrap().list_heroes().unwrap().is_empty());

        // Active hero updates words (control chars stripped, capped at 128 chars), renders escaped HTML, and clears on empty.
        let (a_hero, b_hero) = {
            let mut st = runtime.store.lock().unwrap();
            let mk = |st: &mut WorldStore, acc: &str, name: &str| {
                st.ensure_account(acc, "pw").unwrap();
                st.create_character(crate::persistence::NewCharacterSpec {
                    username: acc.into(),
                    name: name.into(),
                    class_id: 88,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 78,
                    hp: 3000.0,
                    max_hp: 3000.0,
                    mp: 1000.0,
                    max_mp: 1000.0,
                    cp: 1000.0,
                    max_cp: 1000.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap()
            };
            let ca = mk(&mut st, "headless_owh1", "HeroWordA");
            let cb = mk(&mut st, "headless_owh2", "HeroWordB");
            let nb = NoblesseParams::default();
            let now = 1_700_000_000_000_i64;
            st.grant_noblesse_atomic(&nb, ca.id, 88, "HeroWordA", 78, true, true, &[], now).unwrap();
            st.grant_noblesse_atomic(&nb, cb.id, 88, "HeroWordB", 78, true, true, &[], now).unwrap();
            for i in 0..5_i64 {
                st.settle_olympiad_match_atomic(1, "classed", ca.id, cb.id, Some(ca.id), 5, now + i, now + i + 1)
                    .unwrap();
            }
            let _ = st.settle_olympiad_cycle_atomic(&OlympiadParams::default(), now + 1000).unwrap();
            (ca.id, cb.id)
        };
        let _ = b_hero;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().char_id = a_hero;
        state.sim.olympiad.active_heroes.insert(a_hero);
        out.clear();
        let over_cap = format!("<b>Hail\nGiran!</b>{}", "x".repeat(140));
        runtime.on_ex_write_hero_words(&mut state, 1, &over_cap, &mut out);
        let stored = runtime
            .store
            .lock()
            .unwrap()
            .hero_by_char(a_hero)
            .unwrap()
            .expect("hero row")
            .words;
        assert_eq!(stored.chars().count(), 128);
        assert!(!stored.contains('\n'));

        // Reset in-memory olympiad state to prove words persist in SQLite and render in Monument HTML.
        state.sim.olympiad = OlympiadState::default();
        let mon_html = render_monument_html(&runtime.store, &state, a_hero, None);
        assert!(mon_html.contains("&lt;b&gt;HailGiran!&lt;/b&gt;"), "monument HTML must escape persisted hero words: {mon_html}");

        // DB failure emits ActionFailed (0x25) and leaves persisted words untouched.
        state.sim.olympiad.active_heroes.insert(a_hero);
        runtime.store.lock().unwrap().conn_execute_for_test(
            "CREATE TRIGGER fail_hero_words_upd BEFORE UPDATE OF words ON heroes \
             BEGIN SELECT RAISE(ABORT, 'injected hero words failure'); END;",
        );
        out.clear();
        runtime.on_ex_write_hero_words(&mut state, 1, "Should fail", &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if l2_c4_protocol::unframe_body(f).ok().and_then(|b| b.first().copied()) == Some(0x25))));
        assert_eq!(runtime.store.lock().unwrap().hero_by_char(a_hero).unwrap().unwrap().words, stored);
        runtime.store.lock().unwrap().conn_execute_for_test("DROP TRIGGER fail_hero_words_upd;");

        // Whitespace-only clears persisted hero words and omits quote from Monument HTML.
        out.clear();
        runtime.on_ex_write_hero_words(&mut state, 1, "   \n  ", &mut out);
        assert_eq!(runtime.store.lock().unwrap().hero_by_char(a_hero).unwrap().unwrap().words, "");
        let cleared_html = render_monument_html(&runtime.store, &state, a_hero, None);
        assert!(!cleared_html.contains("&lt;b&gt;HailGiran!&lt;/b&gt;"));
        let _ = a;

        // ExOlympiadMatchList decodes 0x0f NpcHtmlMessage with seeded active match and omits observe bypass when away from NPC 8688.
        state.sim.olympiad.matches.push(OlympiadMatch {
            id: 7,
            cycle: 1,
            fight_type: "classed",
            stadium_idx: 0,
            char_a_id: a,
            char_b_id: a + 1,
            return_a: (0, 0, 0, 0),
            return_b: (0, 0, 0, 0),
            damage_a: 0.0,
            damage_b: 0.0,
            started_at_ms: 0,
            started_epoch_ms: 0,
            phase: OlympiadMatchPhase::Fighting,
            defeated_char_id: None,
            disconnected_char_id: None,
            last_countdown_sec: None,
            hud_dirty: false,
            last_vitals_a: (0, 0, 0, 0),
            last_vitals_b: (0, 0, 0, 0),
        });
        out.clear();
        runtime.on_ex_olympiad_match_list(&mut state, 1, &mut out);
        let html_pkt = out.iter().find_map(|c| match c {
            OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f).ok().filter(|b| b.first() == Some(&0x0f)).map(|b| b.to_vec()),
            _ => None,
        }).expect("0x0f NpcHtmlMessage");
        let mut r = l2_c4_protocol::PacketReader::new(&html_pkt);
        let _obj = r.read_d().unwrap();
        let html = r.read_s().unwrap();
        assert!(html.contains("Match #7 (classed, Stadium 1)"), "expected Match #7 in {html}");
        assert!(!html.contains("bypass -h olympiad observe 7"), "must not emit unreachable observe bypass away from NPC 8688: {html}");
        assert!(html.contains("Grand Olympiad Manager"), "must guide player to NPC 8688: {html}");
    }
}
