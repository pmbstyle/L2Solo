//! Pure-safe Rust domain kernels for bot party support planning,
//! party revival policy, and solo self-healing.

use crate::tactics_utility::buff_normalize;
use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_min};
use std::cmp::Ordering;

#[inline]
fn js_num_or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn has_any_word(haystack: &str, words: &[&str]) -> bool {
    let bytes = haystack.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if is_word_byte(bytes[i]) {
            let start = i;
            i += 1;
            while i < len && is_word_byte(bytes[i]) {
                i += 1;
            }
            let token = &haystack[start..i];
            if words.contains(&token) {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// 1. SoloSelfHeal (`solo_self_heal_*`)
// ---------------------------------------------------------------------------

#[inline]
fn is_instant_heal_type(skill_type: Option<&str>) -> bool {
    matches!(
        skill_type,
        Some("heal" | "healPercent" | "healStatic" | "healHot")
    )
}

#[inline]
fn is_periodic_heal_type(skill_type: Option<&str>) -> bool {
    matches!(skill_type, Some("hot" | "healHot"))
}

pub fn solo_self_heal_is_self_heal(
    skill_type: Option<&str>,
    semantic_target: Option<&str>,
    target_kind: Option<&str>,
    periodic: bool,
) -> bool {
    let type_ok =
        is_instant_heal_type(skill_type) || (periodic && is_periodic_heal_type(skill_type));
    if !type_ok {
        return false;
    }
    let eff_target = match semantic_target {
        Some(s) if !s.is_empty() => s,
        _ => target_kind.unwrap_or(""),
    };
    matches!(eff_target, "self" | "friendly" | "party" | "ally")
}

pub fn solo_self_heal_amount(
    skill_type: Option<&str>,
    max_hp: f64,
    power: f64,
    received_multiplier: f64,
    periodic: bool,
    hot_heal: f64,
    hot_count: f64,
) -> f64 {
    let max_hp = js_num_or_zero(max_hp);
    let power_val = js_num_or_zero(power);
    let mut amount = 0.0;
    if skill_type == Some("healPercent") {
        amount = max_hp * power_val / 100.0;
    } else if is_instant_heal_type(skill_type) {
        let base = js_max(0.0, power_val);
        amount = if skill_type == Some("healStatic") {
            base
        } else {
            base * received_multiplier
        };
    }
    if periodic && is_periodic_heal_type(skill_type) {
        amount += js_num_or_zero(hot_heal) * js_num_or_zero(hot_count);
    }
    amount
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoloSelfHealPace {
    pub dealt_per_ms: f64,
    pub taken_per_ms: f64,
}

pub fn solo_self_heal_pace(
    start_at: f64,
    start_hp: f64,
    start_mob_hp: f64,
    start_healed: f64,
    at: f64,
    hp: f64,
    mob_hp: f64,
) -> SoloSelfHealPace {
    let ms = at - start_at;
    if !(ms > 0.0) {
        return SoloSelfHealPace {
            dealt_per_ms: 0.0,
            taken_per_ms: 0.0,
        };
    }
    SoloSelfHealPace {
        dealt_per_ms: js_max(0.0, start_mob_hp - mob_hp) / ms,
        taken_per_ms: js_max(0.0, start_hp + js_num_or_zero(start_healed) - hp) / ms,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoloSelfHealCandidate {
    pub limit: Option<f64>,
    pub amount: f64,
    pub mp: f64,
    pub cast_ms: f64,
    pub can_use: bool,
    pub ready_in_ms: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn solo_self_heal_pick_in_fight(
    hp: f64,
    max_hp: f64,
    mp: f64,
    mob_hp: f64,
    dealt_per_ms: f64,
    taken_per_ms: f64,
    cast_blocked: bool,
    candidates: &[SoloSelfHealCandidate],
) -> Option<usize> {
    solo_self_heal_pick_in_fight_from(
        hp,
        max_hp,
        mp,
        mob_hp,
        dealt_per_ms,
        taken_per_ms,
        cast_blocked,
        candidates.iter().copied().enumerate(),
    )
}

/// Stream learned restores with their original indices. Planning an action
/// does not require a new candidate allocation for every turn.
#[allow(clippy::too_many_arguments)]
pub fn solo_self_heal_pick_in_fight_from(
    hp: f64,
    max_hp: f64,
    mp: f64,
    mob_hp: f64,
    dealt_per_ms: f64,
    taken_per_ms: f64,
    cast_blocked: bool,
    candidates: impl IntoIterator<Item = (usize, SoloSelfHealCandidate)>,
) -> Option<usize> {
    let hp_val = js_num_or_zero(hp);
    if !(taken_per_ms > 0.0) || !(mob_hp > 0.0) {
        return None;
    }
    let until_dead_ms = if dealt_per_ms > 0.0 {
        mob_hp / dealt_per_ms
    } else {
        f64::INFINITY
    };
    if taken_per_ms * until_dead_ms < hp_val {
        return None;
    }
    if cast_blocked {
        return None;
    }
    let eff_max_hp = js_max(1.0, js_num_or_zero(max_hp));
    let missing = js_max(0.0, max_hp - hp_val);
    let mp_val = js_num_or_zero(mp);
    let mut best_idx: Option<usize> = None;
    let mut best_gain = 0.0_f64;

    for (i, heal) in candidates {
        if let Some(limit) = heal.limit {
            if !(hp_val / eff_max_hp * 100.0 <= limit) {
                continue;
            }
        }
        if !(heal.mp <= mp_val) || !heal.can_use {
            continue;
        }
        let gain = js_min(missing, heal.amount) - taken_per_ms * heal.cast_ms;
        if gain > best_gain {
            best_idx = Some(i);
            best_gain = gain;
        }
    }
    best_idx
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoloSelfHealBetweenPick {
    pub index: usize,
    pub wait_ms: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn solo_self_heal_pick_between_fights(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    sitting_hp_per_ms: f64,
    rest_ms_per_mp: f64,
    mp_line_ratio: f64,
    sits_for_mana: bool,
    wait: bool,
    cast_blocked: bool,
    candidates: &[SoloSelfHealCandidate],
) -> Option<SoloSelfHealBetweenPick> {
    solo_self_heal_pick_between_fights_from(
        hp,
        max_hp,
        mp,
        max_mp,
        sitting_hp_per_ms,
        rest_ms_per_mp,
        mp_line_ratio,
        sits_for_mana,
        wait,
        cast_blocked,
        candidates.iter().copied().enumerate(),
    )
}

/// Stream learned restores with their original indices. Planning an action
/// does not require a new candidate allocation for every turn.
#[allow(clippy::too_many_arguments)]
pub fn solo_self_heal_pick_between_fights_from(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    sitting_hp_per_ms: f64,
    rest_ms_per_mp: f64,
    mp_line_ratio: f64,
    sits_for_mana: bool,
    wait: bool,
    cast_blocked: bool,
    candidates: impl IntoIterator<Item = (usize, SoloSelfHealCandidate)>,
) -> Option<SoloSelfHealBetweenPick> {
    let hp_val = js_num_or_zero(hp);
    let missing = js_max(0.0, max_hp - hp_val);
    if !(missing > 0.0) || cast_blocked {
        return None;
    }
    let eff_max_hp = js_max(1.0, js_num_or_zero(max_hp));
    let mp_val = js_num_or_zero(mp);
    let mp_line = mp_line_ratio * js_num_or_zero(max_mp);
    let mut best_idx: Option<usize> = None;
    let mut best_rate = sitting_hp_per_ms;
    let mut best_wait_ms = 0.0_f64;

    for (i, heal) in candidates {
        if let Some(limit) = heal.limit {
            if !(hp_val / eff_max_hp * 100.0 <= limit) {
                continue;
            }
        }
        if !(heal.mp <= mp_val) || (!wait && !heal.can_use) {
            continue;
        }
        if heal.amount > missing || (mp_val - heal.mp < mp_line && sits_for_mana) {
            continue;
        }
        let wait_ms = if wait {
            js_max(0.0, js_num_or_zero(heal.ready_in_ms))
        } else {
            0.0
        };
        let rate = heal.amount / (wait_ms + heal.cast_ms + heal.mp * rest_ms_per_mp);
        if rate > best_rate {
            best_idx = Some(i);
            best_rate = rate;
            best_wait_ms = wait_ms;
        }
    }
    best_idx.map(|index| SoloSelfHealBetweenPick {
        index,
        wait_ms: best_wait_ms,
    })
}

// ---------------------------------------------------------------------------
// 2. PartyRevivalService (`party_revival_*`)
// ---------------------------------------------------------------------------

pub const PARTY_REVIVE_TIMEOUT_MS: f64 = 60_000.0;
pub const PARTY_REVIVE_APPROACH_DISTANCE: f64 = 1500.0;
pub const APPROACH_STALL_MS: f64 = 5000.0;
pub const APPROACH_RETRY_MS: f64 = 15_000.0;
pub const ATTEMPT_WAIT_GRACE_MS: f64 = 25_000.0;
pub const REVIVE_ANIMATION_MS: f64 = 3000.0;
pub const PARTY_DEATH_FRUSTRATION_WINDOW_MS: f64 = 10.0 * 60.0 * 1000.0;
pub const PARTY_DEATH_WARNING_COUNT: u32 = 2;
pub const RESURRECTION_SCROLL_SKILL_ID: i32 = 2014;
pub const PLAYER_RESURRECTION_SCROLLS: [i32; 3] = [737, 3936, 3959];

#[derive(Debug, Clone, PartialEq)]
pub struct PartyRevivalConstants {
    pub timeout_ms: f64,
    pub approach_distance: f64,
    pub approach_stall_ms: f64,
    pub approach_retry_ms: f64,
    pub attempt_wait_grace_ms: f64,
    pub revive_animation_ms: f64,
    pub death_frustration_window_ms: f64,
    pub death_warning_count: u32,
    pub scroll_skill_id: i32,
    pub player_scroll_ids: Vec<i32>,
}

pub fn party_revival_constants() -> PartyRevivalConstants {
    PartyRevivalConstants {
        timeout_ms: PARTY_REVIVE_TIMEOUT_MS,
        approach_distance: PARTY_REVIVE_APPROACH_DISTANCE,
        approach_stall_ms: APPROACH_STALL_MS,
        approach_retry_ms: APPROACH_RETRY_MS,
        attempt_wait_grace_ms: ATTEMPT_WAIT_GRACE_MS,
        revive_animation_ms: REVIVE_ANIMATION_MS,
        death_frustration_window_ms: PARTY_DEATH_FRUSTRATION_WINDOW_MS,
        death_warning_count: PARTY_DEATH_WARNING_COUNT,
        scroll_skill_id: RESURRECTION_SCROLL_SKILL_ID,
        player_scroll_ids: PLAYER_RESURRECTION_SCROLLS.to_vec(),
    }
}

#[inline]
pub fn party_revival_distance_3d(ax: f64, ay: f64, az: f64, bx: f64, by: f64, bz: f64) -> f64 {
    (ax - bx).hypot(ay - by).hypot(az - bz)
}

#[inline]
pub fn party_revival_within_approach(
    px: f64,
    py: f64,
    pz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
) -> bool {
    (px - tx).hypot(py - ty) <= PARTY_REVIVE_APPROACH_DISTANCE && (pz - tz).abs() <= 400.0
}

#[inline]
pub fn party_revival_in_cast_range(
    px: f64,
    py: f64,
    tx: f64,
    ty: f64,
    distance: f64,
) -> bool {
    (px - tx).hypot(py - ty) <= js_num_or_zero(distance)
}

#[allow(clippy::too_many_arguments)]
pub fn party_revival_failure_still_valid(
    now: f64,
    until: f64,
    same_actors: bool,
    same_death_started_at: bool,
    px: f64,
    py: f64,
    pz: f64,
    fx: f64,
    fy: f64,
    fz: f64,
    tx: f64,
    ty: f64,
    tz: f64,
    tox: f64,
    toy: f64,
    toz: f64,
) -> bool {
    if !(now < until) || !same_actors || !same_death_started_at {
        return false;
    }
    party_revival_distance_3d(px, py, pz, fx, fy, fz) < 64.0
        && party_revival_distance_3d(tx, ty, tz, tox, toy, toz) < 64.0
}

#[derive(Debug, Clone, PartialEq)]
pub struct NoteDeathResult {
    pub deaths: Vec<f64>,
    pub count: u32,
    pub warning: bool,
}

pub fn party_revival_note_companion_death(
    same_leader: bool,
    prev_deaths: &[f64],
    now: f64,
) -> NoteDeathResult {
    let mut deaths: Vec<f64> = if same_leader {
        prev_deaths
            .iter()
            .copied()
            .filter(|&at| now - at <= PARTY_DEATH_FRUSTRATION_WINDOW_MS)
            .collect()
    } else {
        Vec::new()
    };
    deaths.push(now);
    let count = deaths.len() as u32;
    NoteDeathResult {
        deaths,
        count,
        warning: count == PARTY_DEATH_WARNING_COUNT,
    }
}

#[inline]
pub fn party_revival_is_resurrection_skill(
    passive: bool,
    skill_type: Option<&str>,
    target_kind: Option<&str>,
) -> bool {
    !passive && skill_type == Some("resurrect") && target_kind == Some("corpse_player")
}

#[inline]
pub fn party_revival_is_scroll_item(item_id: i32, amount: f64) -> bool {
    PLAYER_RESURRECTION_SCROLLS.contains(&item_id) && amount > 0.0
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResurrectSkillCandidate {
    pub can_use: bool,
    pub consumed_mp: f64,
    pub power: f64,
}

pub fn party_revival_pick_resurrection_skill(
    actor_mp: f64,
    skills: &[ResurrectSkillCandidate],
) -> Option<usize> {
    let mp = js_num_or_zero(actor_mp);
    let mut eligible: Vec<(usize, f64)> = skills
        .iter()
        .enumerate()
        .filter(|(_, s)| s.can_use && mp >= js_num_or_zero(s.consumed_mp))
        .map(|(i, s)| (i, js_num_or_zero(s.power)))
        .collect();
    eligible.sort_by(|a, b| f64_cmp_desc(a.1, b.1));
    eligible.first().map(|&(i, _)| i)
}

#[allow(clippy::too_many_arguments)]
pub fn party_revival_combat_resurrection_allowed(
    clan_command_active: bool,
    has_hot_bg_party: bool,
    party_companion: bool,
    raid_phase: Option<&str>,
    tank_alive: bool,
    any_living_has_threats: bool,
    bg_party_hot: bool,
    bg_raid_failed: bool,
    bg_is_raid_objective: bool,
) -> bool {
    if clan_command_active {
        return raid_phase == Some("combat") && tank_alive && !any_living_has_threats;
    }
    if !has_hot_bg_party {
        return raid_phase == Some("combat") && tank_alive && !any_living_has_threats;
    }
    if party_companion {
        return false;
    }
    bg_party_hot && !bg_raid_failed && bg_is_raid_objective && !any_living_has_threats
}

#[allow(clippy::too_many_arguments)]
pub fn party_revival_safe_combat_provider(
    role: &str,
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    consumed_mp: f64,
    under_direct_npc_attack: bool,
    any_living_low_hp: bool,
) -> bool {
    if role == "tank" || !(hp / js_max(1.0, max_hp) >= 0.65) {
        return false;
    }
    if under_direct_npc_attack {
        return false;
    }
    let reserve = if role == "healer" { 0.35 } else { 0.10 };
    if !((mp - js_num_or_zero(consumed_mp)) / js_max(1.0, max_mp) >= reserve) {
        return false;
    }
    role != "healer" || !any_living_low_hp
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreserveCastResult {
    pub keep: bool,
    pub casting: bool,
    pub cast_finished_at: Option<f64>,
}

pub fn party_revival_eval_preserve_cast(
    casting_resurrection: bool,
    attempt_casting: bool,
    cast_finished_at: Option<f64>,
    now: f64,
) -> PreserveCastResult {
    if casting_resurrection {
        return PreserveCastResult {
            keep: true,
            casting: true,
            cast_finished_at: None,
        };
    }
    if !attempt_casting {
        return PreserveCastResult {
            keep: false,
            casting: false,
            cast_finished_at,
        };
    }
    let finished = cast_finished_at.unwrap_or(now);
    PreserveCastResult {
        keep: now - finished < REVIVE_ANIMATION_MS,
        casting: true,
        cast_finished_at: Some(finished),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttemptProgressResult {
    pub stalled: bool,
    pub last_progress_at: f64,
    pub pos_x: f64,
    pub pos_y: f64,
    pub pos_z: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn party_revival_eval_attempt_progress(
    started_at: f64,
    last_progress_at: Option<f64>,
    cur_x: f64,
    cur_y: f64,
    cur_z: f64,
    prev_x: Option<f64>,
    prev_y: Option<f64>,
    prev_z: Option<f64>,
    attempt_casting: bool,
    rejected_path: bool,
    now: f64,
) -> AttemptProgressResult {
    let mut progress_at = last_progress_at.unwrap_or(started_at);
    let (mut px, mut py, mut pz) = match (prev_x, prev_y, prev_z) {
        (Some(x), Some(y), Some(z)) => (x, y, z),
        _ => (cur_x, cur_y, cur_z),
    };
    if party_revival_distance_3d(cur_x, cur_y, cur_z, px, py, pz) >= 32.0 {
        progress_at = now;
        px = cur_x;
        py = cur_y;
        pz = cur_z;
    }
    let stalled = attempt_casting || rejected_path || (now - progress_at >= APPROACH_STALL_MS);
    AttemptProgressResult {
        stalled,
        last_progress_at: progress_at,
        pos_x: px,
        pos_y: py,
        pos_z: pz,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RevivalTargetCandidate {
    pub is_leader: bool,
    pub actor_id: f64,
}

pub fn party_revival_pick_target(candidates: &[RevivalTargetCandidate]) -> Option<usize> {
    if candidates.is_empty() {
        return None;
    }
    let mut indices: Vec<usize> = (0..candidates.len()).collect();
    indices.sort_by(|&ai, &bi| {
        let a = &candidates[ai];
        let b = &candidates[bi];
        b.is_leader
            .cmp(&a.is_leader)
            .then_with(|| f64_cmp_asc(a.actor_id, b.actor_id))
    });
    indices.first().copied()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RevivalProviderCandidate {
    pub has_skill: bool,
    pub ready_to_cast: bool,
    pub is_healer: bool,
    pub distance: f64,
    pub actor_id: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevivalProviderPick {
    pub index: usize,
    pub is_skill: bool,
}

pub fn party_revival_pick_provider(
    providers: &[RevivalProviderCandidate],
    allow_scroll_fallback: bool,
) -> Option<RevivalProviderPick> {
    let mut skilled: Vec<usize> = providers
        .iter()
        .enumerate()
        .filter(|(_, p)| p.has_skill)
        .map(|(i, _)| i)
        .collect();
    if !skilled.is_empty() {
        skilled.sort_by(|&ai, &bi| {
            let a = &providers[ai];
            let b = &providers[bi];
            b.ready_to_cast
                .cmp(&a.ready_to_cast)
                .then_with(|| a.is_healer.cmp(&b.is_healer))
                .then_with(|| f64_cmp_asc(a.distance, b.distance))
                .then_with(|| f64_cmp_asc(a.actor_id, b.actor_id))
        });
        return Some(RevivalProviderPick {
            index: skilled[0],
            is_skill: true,
        });
    }
    if !allow_scroll_fallback || providers.is_empty() {
        return None;
    }
    let mut fallback: Vec<usize> = (0..providers.len()).collect();
    fallback.sort_by(|&ai, &bi| f64_cmp_asc(providers[ai].actor_id, providers[bi].actor_id));
    Some(RevivalProviderPick {
        index: fallback[0],
        is_skill: false,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TownRespawnEval {
    pub respawn: bool,
    pub pause_started_at: Option<f64>,
    pub paused_ms: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn party_revival_eval_town_respawn(
    in_combat_hold: bool,
    combat_pause_started_at: Option<f64>,
    combat_paused_ms: f64,
    death_timer_start: Option<f64>,
    has_living: bool,
    single_living_cannot_resurrect: bool,
    attempt_grace_active: bool,
    now: f64,
) -> TownRespawnEval {
    let pause_active_val = match combat_pause_started_at {
        Some(v) if v != 0.0 && !v.is_nan() => Some(v),
        _ => None,
    };
    let mut paused_ms = js_num_or_zero(combat_paused_ms);

    if in_combat_hold {
        return TownRespawnEval {
            respawn: false,
            pause_started_at: Some(pause_active_val.unwrap_or(now)),
            paused_ms,
        };
    }

    if let Some(started) = pause_active_val {
        paused_ms += js_max(0.0, now - started);
    }

    if !has_living || single_living_cannot_resurrect {
        return TownRespawnEval {
            respawn: true,
            pause_started_at: None,
            paused_ms,
        };
    }

    if attempt_grace_active {
        return TownRespawnEval {
            respawn: false,
            pause_started_at: None,
            paused_ms,
        };
    }

    let death_start = match death_timer_start {
        Some(v) if v != 0.0 && !v.is_nan() => v,
        _ => now,
    };
    let waited_ms = now - death_start - paused_ms;
    TownRespawnEval {
        respawn: waited_ms >= PARTY_REVIVE_TIMEOUT_MS,
        pause_started_at: None,
        paused_ms,
    }
}

// ---------------------------------------------------------------------------
// 3. BotSupportPlanner (`support_plan_*`)
// ---------------------------------------------------------------------------

pub const REFRESH_THRESHOLD_MS: f64 = 2.0 * 60.0 * 1000.0;
pub const REFRESH_FRACTION: f64 = 0.25;
pub const CAST_RESERVATION_MS: f64 = 5000.0;
pub const PENDING_SUPPORT_CAST_TIMEOUT_MS: f64 = 30_000.0;
pub const MIN_SUPPORT_MP_RATIO: f64 = 0.35;
pub const ENCOUNTER_CONTEXT_CACHE_MS: f64 = 500.0;
pub const ENCOUNTER_CONTEXT_HOLD_MS: f64 = 60_000.0;
pub const PARTY_ACTION_CACHE_MS: f64 = 250.0;

pub const BUFF_LIMIT: i32 = 20;
pub const DEBUFF_RESERVED_SLOTS: i32 = 10;

const EXCLUDED_PARTY_BUFF_EFFECTS: [&str; 3] =
    ["kiss_of_eva", "dance_of_shadow", "touch_of_life"];

const PHYSICAL_ONLY_EFFECTS: [&str; 11] = [
    "power_of_paagrio",
    "might",
    "holy_weapon",
    "focus",
    "haste",
    "guidance",
    "death_whisper",
    "chant_of_fury",
    "chant_of_rage",
    "vampiric_rage",
    "eye_of_paagrio",
];

const DAMAGE_DEALER_ONLY_EFFECTS: [&str; 2] = ["berserker_spirit", "rage_of_paagrio"];

const CASTER_ONLY_EFFECTS: [&str; 7] = [
    "soul_of_paagrio",
    "wisdom_of_paagrio",
    "blessed_soul",
    "empower",
    "concentration",
    "acumen",
    "wild_magic",
];

const UNDEAD_WORDS: [&str; 12] = [
    "zombie", "skeleton", "ghoul", "ghost", "corpse", "bone", "undead", "doom", "shade",
    "specter", "spirit", "vampire",
];
const POISON_WORDS: [&str; 3] = ["poison", "venom", "toxin"];
const MENTAL_WORDS: [&str; 5] = ["fear", "sleep", "derangement", "mental", "madness"];
const BLEED_WORDS: [&str; 2] = ["bleed", "bleeding"];
const STUN_WORDS: [&str; 2] = ["stun", "shock"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportPlanConstants {
    pub refresh_threshold_ms: f64,
    pub cast_reservation_ms: f64,
    pub pending_support_cast_timeout_ms: f64,
    pub min_support_mp_ratio: f64,
    pub encounter_context_cache_ms: f64,
    pub encounter_context_hold_ms: f64,
    pub party_action_cache_ms: f64,
}

pub fn support_plan_constants() -> SupportPlanConstants {
    SupportPlanConstants {
        refresh_threshold_ms: REFRESH_THRESHOLD_MS,
        cast_reservation_ms: CAST_RESERVATION_MS,
        pending_support_cast_timeout_ms: PENDING_SUPPORT_CAST_TIMEOUT_MS,
        min_support_mp_ratio: MIN_SUPPORT_MP_RATIO,
        encounter_context_cache_ms: ENCOUNTER_CONTEXT_CACHE_MS,
        encounter_context_hold_ms: ENCOUNTER_CONTEXT_HOLD_MS,
        party_action_cache_ms: PARTY_ACTION_CACHE_MS,
    }
}

#[derive(Debug, Clone)]
pub struct SupportSkillFilterIn {
    pub passive: bool,
    pub skill_type: Option<String>,
    pub consumed_hp: f64,
    pub effect_type: Option<String>,
    pub effect: Option<String>,
    pub semantic_target: Option<String>,
}

pub fn support_plan_filter_skills(
    skills: &[SupportSkillFilterIn],
    excluded_effects: &[String],
) -> Vec<u32> {
    let excluded_norm: Vec<String> = excluded_effects
        .iter()
        .map(|s| buff_normalize(s))
        .collect();
    skills
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            support_plan_is_support_skill(
                s.passive,
                s.skill_type.as_deref(),
                s.consumed_hp,
                s.effect_type.as_deref(),
                s.effect.as_deref(),
                s.semantic_target.as_deref(),
                &excluded_norm,
            )
            .then_some(i as u32)
        })
        .collect()
}

pub fn support_plan_is_support_skill(
    passive: bool,
    skill_type: Option<&str>,
    consumed_hp: f64,
    effect_type: Option<&str>,
    effect: Option<&str>,
    semantic_target: Option<&str>,
    excluded_effects: &[String],
) -> bool {
    if passive {
        return false;
    }
    if matches!(skill_type, Some("hot" | "healHot" | "manaHot")) {
        return false;
    }
    if js_num_or_zero(consumed_hp) > 0.0 {
        return false;
    }
    if effect_type != Some("buff") {
        return false;
    }
    if !matches!(semantic_target, Some("friendly" | "ally" | "party")) {
        return false;
    }
    let norm = buff_normalize(effect.unwrap_or(""));
    if EXCLUDED_PARTY_BUFF_EFFECTS.contains(&norm.as_str()) {
        return false;
    }
    !excluded_effects.iter().any(|ex| ex == &norm)
}

#[inline]
pub fn support_plan_party_aura_radius(
    semantic_target: Option<&str>,
    target_kind: Option<&str>,
    radius: f64,
) -> Option<f64> {
    if semantic_target == Some("party") || target_kind == Some("party") {
        Some(js_max(0.0, js_num_or_zero(radius)))
    } else {
        None
    }
}

pub fn support_plan_party_aura_can_reach(
    semantic_target: Option<&str>,
    target_kind: Option<&str>,
    radius: f64,
    px: Option<f64>,
    py: Option<f64>,
    tx: Option<f64>,
    ty: Option<f64>,
) -> bool {
    let Some(r) = support_plan_party_aura_radius(semantic_target, target_kind, radius) else {
        return true;
    };
    if r <= 0.0 {
        return true;
    }
    match (px, py, tx, ty) {
        (Some(px), Some(py), Some(tx), Some(ty))
            if px.is_finite() && py.is_finite() && tx.is_finite() && ty.is_finite() =>
        {
            (px - tx).hypot(py - ty) <= r
        }
        _ => true,
    }
}

pub fn support_plan_in_caster_aura_range(
    radius: f64,
    px: Option<f64>,
    py: Option<f64>,
    tx: Option<f64>,
    ty: Option<f64>,
) -> bool {
    let r = js_max(0.0, js_num_or_zero(radius));
    if r <= 0.0 {
        return true;
    }
    match (px, py, tx, ty) {
        (Some(px), Some(py), Some(tx), Some(ty))
            if px.is_finite() && py.is_finite() && tx.is_finite() && ty.is_finite() =>
        {
            (px - tx).hypot(py - ty) <= r
        }
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncounterContextFlags {
    pub undead: bool,
    pub poison: bool,
    pub mental: bool,
    pub bleed: bool,
    pub stun: bool,
    pub fire: bool,
    pub water: bool,
    pub wind: bool,
    pub earth: bool,
    pub elemental: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EncounterContextSeenAt {
    pub undead: Option<f64>,
    pub poison: Option<f64>,
    pub mental: Option<f64>,
    pub bleed: Option<f64>,
    pub stun: Option<f64>,
    pub fire: Option<f64>,
    pub water: Option<f64>,
    pub wind: Option<f64>,
    pub earth: Option<f64>,
    pub elemental: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EncounterContextResult {
    pub context: EncounterContextFlags,
    pub seen_at: EncounterContextSeenAt,
}

#[inline]
fn apply_hold(cur: bool, prev: Option<f64>, now: f64) -> (bool, Option<f64>) {
    if cur {
        (true, Some(now))
    } else if let Some(t) = prev {
        if now - t < ENCOUNTER_CONTEXT_HOLD_MS {
            (true, Some(t))
        } else {
            (false, Some(t))
        }
    } else {
        (false, None)
    }
}

pub fn support_plan_eval_encounter_context(
    any_npc_undead: bool,
    any_member_pvp_defense: bool,
    npc_names_lower: &str,
    skill_tokens_lower: &str,
    prev_seen_at: Option<EncounterContextSeenAt>,
    now: f64,
) -> EncounterContextResult {
    let undead = any_npc_undead || has_any_word(npc_names_lower, &UNDEAD_WORDS);
    let poison = has_any_word(npc_names_lower, &POISON_WORDS)
        || has_any_word(skill_tokens_lower, &POISON_WORDS);
    let mental = any_member_pvp_defense
        || has_any_word(npc_names_lower, &MENTAL_WORDS)
        || has_any_word(skill_tokens_lower, &MENTAL_WORDS);
    let bleed = has_any_word(skill_tokens_lower, &BLEED_WORDS);
    let stun = has_any_word(skill_tokens_lower, &STUN_WORDS);
    let fire = has_any_word(skill_tokens_lower, &["fire"]);
    let water = has_any_word(skill_tokens_lower, &["water"]);
    let wind = has_any_word(skill_tokens_lower, &["wind"]);
    let earth = has_any_word(skill_tokens_lower, &["earth"]);
    let elemental = fire || water || wind || earth;

    let prev = prev_seen_at.unwrap_or_default();
    let (undead, s_undead) = apply_hold(undead, prev.undead, now);
    let (poison, s_poison) = apply_hold(poison, prev.poison, now);
    let (mental, s_mental) = apply_hold(mental, prev.mental, now);
    let (bleed, s_bleed) = apply_hold(bleed, prev.bleed, now);
    let (stun, s_stun) = apply_hold(stun, prev.stun, now);
    let (fire, s_fire) = apply_hold(fire, prev.fire, now);
    let (water, s_water) = apply_hold(water, prev.water, now);
    let (wind, s_wind) = apply_hold(wind, prev.wind, now);
    let (earth, s_earth) = apply_hold(earth, prev.earth, now);
    let (elemental, s_elemental) = apply_hold(elemental, prev.elemental, now);

    EncounterContextResult {
        context: EncounterContextFlags {
            undead,
            poison,
            mental,
            bleed,
            stun,
            fire,
            water,
            wind,
            earth,
            elemental,
        },
        seen_at: EncounterContextSeenAt {
            undead: s_undead,
            poison: s_poison,
            mental: s_mental,
            bleed: s_bleed,
            stun: s_stun,
            fire: s_fire,
            water: s_water,
            wind: s_wind,
            earth: s_earth,
            elemental: s_elemental,
        },
    }
}

pub fn support_plan_situational_useful(
    effect: Option<&str>,
    ctx: &EncounterContextFlags,
) -> bool {
    let key = buff_normalize(effect.unwrap_or(""));
    match key.as_str() {
        "holy_weapon" => ctx.undead,
        "resist_poison" => ctx.poison,
        "mental_shield" => ctx.mental,
        "decrease_weight" => false,
        _ => true,
    }
}

pub fn support_plan_needs_role_check(effect: Option<&str>) -> bool {
    let key = buff_normalize(effect.unwrap_or(""));
    let k = key.as_str();
    PHYSICAL_ONLY_EFFECTS.contains(&k)
        || DAMAGE_DEALER_ONLY_EFFECTS.contains(&k)
        || CASTER_ONLY_EFFECTS.contains(&k)
}

pub fn support_plan_individual_role_allowed(effect: Option<&str>, role: &str) -> bool {
    let key = buff_normalize(effect.unwrap_or(""));
    let k = key.as_str();
    if PHYSICAL_ONLY_EFFECTS.contains(&k) {
        matches!(role, "tank" | "dagger" | "archer" | "dps")
    } else if DAMAGE_DEALER_ONLY_EFFECTS.contains(&k) {
        matches!(role, "dagger" | "archer" | "dps")
    } else if CASTER_ONLY_EFFECTS.contains(&k) {
        matches!(role, "mage" | "healer" | "buffer")
    } else {
        true
    }
}

#[inline]
pub fn support_plan_is_party_music(is_dance: bool, effect: Option<&str>) -> bool {
    if is_dance {
        return true;
    }
    let norm = buff_normalize(effect.unwrap_or(""));
    norm.starts_with("song_") || norm.starts_with("dance_")
}

#[inline]
pub fn support_plan_refresh_threshold_ms(duration_ms: f64) -> f64 {
    if !duration_ms.is_finite() || duration_ms <= 0.0 {
        REFRESH_THRESHOLD_MS
    } else {
        REFRESH_THRESHOLD_MS.min((duration_ms * REFRESH_FRACTION).floor())
    }
}

#[derive(Debug, Clone)]
pub struct SupportEffectEntry {
    pub id: f64,
    pub key: String,
    pub category: Option<String>,
    pub effect_type: String,
    pub stack_family: Option<String>,
    pub stack_order: f64,
    pub level: f64,
    pub toggle: bool,
    pub expires_at: f64,
    pub stat_keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SupportBuffCapacity {
    pub allowed: i32,
    pub used: i32,
}

#[inline]
fn is_counted_buff(effect_type: &str, toggle: bool, stack_family: Option<&str>) -> bool {
    effect_type != "debuff"
        && effect_type != "item_passive"
        && !toggle
        && !matches!(stack_family, Some("hp_recover" | "life_force_orc"))
}

pub fn support_plan_buff_capacity(effects: &[SupportEffectEntry]) -> SupportBuffCapacity {
    let mut debuff_count = 0_i32;
    let mut used = 0_i32;
    for e in effects {
        if e.effect_type == "debuff" {
            debuff_count += 1;
        }
        if is_counted_buff(&e.effect_type, e.toggle, e.stack_family.as_deref()) {
            used += 1;
        }
    }
    let allowed = (BUFF_LIMIT - (debuff_count - DEBUFF_RESERVED_SLOTS).max(0)).max(0);
    SupportBuffCapacity { allowed, used }
}

fn has_buff_capacity_with_cap(
    skill_effect: Option<&str>,
    skill_effect_type: Option<&str>,
    skill_toggle: bool,
    skill_stack_family: Option<&str>,
    effects: &[SupportEffectEntry],
    cap: SupportBuffCapacity,
) -> bool {
    let eff_type = skill_effect_type.unwrap_or("buff");
    if !is_counted_buff(eff_type, skill_toggle, skill_stack_family) {
        return true;
    }
    let norm_skill = buff_normalize(skill_effect.unwrap_or(""));
    let sf = skill_stack_family.unwrap_or("");
    let reuses = effects.iter().any(|e| {
        buff_normalize(&e.key) == norm_skill
            || (!sf.is_empty() && e.stack_family.as_deref() == Some(sf))
    });
    if reuses {
        return true;
    }
    cap.used < cap.allowed
}

pub fn support_plan_has_buff_capacity(
    skill_effect: Option<&str>,
    skill_effect_type: Option<&str>,
    skill_toggle: bool,
    skill_stack_family: Option<&str>,
    effects: &[SupportEffectEntry],
) -> bool {
    has_buff_capacity_with_cap(
        skill_effect,
        skill_effect_type,
        skill_toggle,
        skill_stack_family,
        effects,
        support_plan_buff_capacity(effects),
    )
}

#[derive(Debug, Clone)]
pub struct SupportSkillBatchIn {
    pub meta: SupportSkillMeta,
    pub effect_type: Option<String>,
    pub toggle: bool,
}

pub fn support_plan_eval_batch(
    targets: &[Vec<SupportEffectEntry>],
    skills: &[SupportSkillBatchIn],
    now: f64,
) -> Vec<u32> {
    let mut out = Vec::with_capacity(targets.len() * skills.len());
    for effs in targets {
        let cap = support_plan_buff_capacity(effs);
        for sk in skills {
            let needs = support_plan_needs_skill(&sk.meta, effs, now);
            let has_cap = has_buff_capacity_with_cap(
                sk.meta.effect.as_deref(),
                sk.effect_type.as_deref(),
                sk.toggle,
                sk.meta.stack_family.as_deref(),
                effs,
                cap,
            );
            out.push((u32::from(needs)) | (u32::from(has_cap) << 1));
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct SupportSkillMeta {
    pub self_id: f64,
    pub level: f64,
    pub duration_ms: f64,
    pub effect: Option<String>,
    pub stack_family: Option<String>,
    pub stack_order: f64,
    pub is_dance: bool,
    pub stat_keys: Vec<String>,
}

fn build_skill_stat_keys(skill: &SupportSkillMeta) -> Vec<String> {
    let mut keys: Vec<String> = Vec::with_capacity(skill.stat_keys.len() + 1);
    for k in &skill.stat_keys {
        if !k.is_empty() && !keys.iter().any(|x| x == k) {
            keys.push(k.clone());
        }
    }
    if let Some(eff) = &skill.effect {
        if !eff.is_empty() && !keys.iter().any(|x| x == eff) {
            keys.push(eff.clone());
        }
    }
    keys
}

fn effect_overlaps_keys(effect: &SupportEffectEntry, keys: &[String]) -> bool {
    if !effect.stat_keys.is_empty() && keys.iter().any(|k| effect.stat_keys.iter().any(|ek| ek == k))
    {
        return true;
    }
    keys.iter().any(|k| k == &effect.key)
        || effect
            .category
            .as_deref()
            .is_some_and(|cat| keys.iter().any(|k| k == cat))
}

fn matches_skill_effect(
    effect: &SupportEffectEntry,
    skill: &SupportSkillMeta,
    skill_id: f64,
    skill_effect_norm: &str,
    skill_music: bool,
    keys: &[String],
) -> bool {
    let eff_key_norm = buff_normalize(&effect.key);
    let eff_cat_norm = buff_normalize(effect.category.as_deref().unwrap_or(""));
    let exact_identity =
        js_num_or_zero(effect.id) == skill_id || eff_key_norm == skill_effect_norm || eff_cat_norm == skill_effect_norm;
    if exact_identity {
        return true;
    }
    if let (Some(ssf), Some(esf)) = (skill.stack_family.as_deref(), effect.stack_family.as_deref()) {
        if !ssf.is_empty() && !esf.is_empty() {
            return ssf == esf;
        }
    }
    let eff_music = eff_key_norm.starts_with("song_") || eff_key_norm.starts_with("dance_");
    !skill_music
        && !eff_music
        && effect.effect_type != "item_passive"
        && effect_overlaps_keys(effect, keys)
}

#[inline]
fn effect_remaining_ms(expires_at: f64, now: f64) -> f64 {
    if expires_at.is_nan() || expires_at == 0.0 {
        0.0
    } else {
        js_max(0.0, expires_at - now)
    }
}

pub fn support_plan_needs_skill(
    skill: &SupportSkillMeta,
    effects: &[SupportEffectEntry],
    now: f64,
) -> bool {
    let keys = build_skill_stat_keys(skill);
    let level = if skill.level == 0.0 || skill.level.is_nan() {
        1.0
    } else {
        skill.level
    };
    let skill_id = js_num_or_zero(skill.self_id);
    let skill_effect_norm = buff_normalize(skill.effect.as_deref().unwrap_or(""));
    let skill_music = support_plan_is_party_music(skill.is_dance, skill.effect.as_deref());
    let threshold_ms = support_plan_refresh_threshold_ms(skill.duration_ms);
    let skill_sf = skill.stack_family.as_deref().unwrap_or("");
    let order = js_num_or_zero(skill.stack_order);

    let current: Vec<&SupportEffectEntry> = effects
        .iter()
        .filter(|e| e.effect_type != "debuff")
        .filter(|e| matches_skill_effect(e, skill, skill_id, &skill_effect_norm, skill_music, &keys))
        .collect();

    let is_same_stack = |e: &&SupportEffectEntry| -> bool {
        !skill_sf.is_empty() && e.stack_family.as_deref() == Some(skill_sf)
    };

    if current
        .iter()
        .any(|e| is_same_stack(e) && js_num_or_zero(e.stack_order) > order)
    {
        return false;
    }
    if current.iter().any(|e| {
        is_same_stack(e)
            && js_num_or_zero(e.stack_order) == order
            && effect_remaining_ms(e.expires_at, now) > threshold_ms
    }) {
        return false;
    }

    let legacy: Vec<&SupportEffectEntry> = current
        .into_iter()
        .filter(|e| !is_same_stack(e))
        .collect();
    if legacy.iter().any(|e| js_num_or_zero(e.level) > level) {
        return false;
    }
    if legacy.iter().any(|e| {
        js_num_or_zero(e.level) == level && effect_remaining_ms(e.expires_at, now) > threshold_ms
    }) {
        return false;
    }
    true
}

pub fn support_plan_support_key(stat_keys: &[String], effect: Option<&str>) -> String {
    let mut keys: Vec<String> = Vec::with_capacity(stat_keys.len() + 1);
    for k in stat_keys {
        if !k.is_empty() && !keys.iter().any(|x| x == k) {
            keys.push(k.clone());
        }
    }
    if let Some(eff) = effect {
        if !eff.is_empty() && !keys.iter().any(|x| x == eff) {
            keys.push(eff.to_string());
        }
    }
    keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    keys.join("|")
}

#[allow(clippy::too_many_arguments)]
pub fn support_plan_can_start_cast(
    can_cast: bool,
    can_use_skill: bool,
    mp: f64,
    max_mp: f64,
    silenced: bool,
    towards: bool,
    hits: bool,
    casts: bool,
    allow_attack_interrupt: bool,
) -> bool {
    let mp_val = js_num_or_zero(mp);
    let raw_max = js_num_or_zero(max_mp);
    let base_max = if raw_max == 0.0 {
        if mp_val == 0.0 {
            1.0
        } else {
            mp_val
        }
    } else {
        raw_max
    };
    let eff_max_mp = js_max(1.0, base_max);
    let busy = towards || hits || casts;
    can_cast
        && can_use_skill
        && (mp_val / eff_max_mp >= MIN_SUPPORT_MP_RATIO)
        && !silenced
        && (!busy || (allow_attack_interrupt && !casts && !towards))
}

#[inline]
pub fn support_plan_eval_reservation(hit_time: f64, now: f64) -> f64 {
    now + js_max(CAST_RESERVATION_MS, js_num_or_zero(hit_time) + 1000.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportActionKey {
    pub is_party_target: bool,
    pub is_party_music: bool,
    pub puller: bool,
    pub leader: bool,
    pub skill_level: f64,
    pub provider_is_healer: bool,
    pub provider_mp: f64,
    pub provider_order: f64,
}

fn compare_actions_ord(a: &SupportActionKey, b: &SupportActionKey, party_music_last: bool) -> Ordering {
    if party_music_last {
        let music = a.is_party_music.cmp(&b.is_party_music);
        if music != Ordering::Equal {
            return music;
        }
    }
    b.is_party_target
        .cmp(&a.is_party_target)
        .then_with(|| b.puller.cmp(&a.puller))
        .then_with(|| b.leader.cmp(&a.leader))
        .then_with(|| {
            let al = if a.skill_level == 0.0 || a.skill_level.is_nan() {
                1.0
            } else {
                a.skill_level
            };
            let bl = if b.skill_level == 0.0 || b.skill_level.is_nan() {
                1.0
            } else {
                b.skill_level
            };
            f64_cmp_desc(al, bl)
        })
        .then_with(|| a.provider_is_healer.cmp(&b.provider_is_healer))
        .then_with(|| f64_cmp_desc(js_num_or_zero(a.provider_mp), js_num_or_zero(b.provider_mp)))
        .then_with(|| f64_cmp_asc(a.provider_order, b.provider_order))
}

pub fn support_plan_action_compare(
    a: &SupportActionKey,
    b: &SupportActionKey,
    party_music_last: bool,
) -> i32 {
    match compare_actions_ord(a, b, party_music_last) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

pub fn support_plan_pick_best_action(
    actions: &[SupportActionKey],
    party_music_last: bool,
) -> Option<usize> {
    if actions.is_empty() {
        return None;
    }
    let mut best_idx = 0usize;
    for i in 1..actions.len() {
        if compare_actions_ord(&actions[i], &actions[best_idx], party_music_last) == Ordering::Less
        {
            best_idx = i;
        }
    }
    Some(best_idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_heal_cand(amount: f64, mp: f64, cast_ms: f64) -> SoloSelfHealCandidate {
        SoloSelfHealCandidate {
            limit: None,
            amount,
            mp,
            cast_ms,
            can_use: true,
            ready_in_ms: 0.0,
        }
    }

    #[test]
    fn solo_self_heal_rules_match_js_parity() {
        assert!(solo_self_heal_is_self_heal(
            Some("heal"),
            Some("friendly"),
            None,
            false
        ));
        assert!(!solo_self_heal_is_self_heal(
            Some("hot"),
            Some("self"),
            None,
            false
        ));
        assert!(solo_self_heal_is_self_heal(
            Some("hot"),
            None,
            Some("self"),
            true
        ));
        assert!(!solo_self_heal_is_self_heal(
            Some("heal"),
            Some("enemy"),
            Some("friendly"),
            false
        ));

        let amt = solo_self_heal_amount(Some("healPercent"), 1000.0, 25.0, 1.5, false, 0.0, 0.0);
        assert_eq!(amt, 250.0);
        let hot_amt = solo_self_heal_amount(Some("healHot"), 1000.0, 200.0, 1.2, true, 10.0, 5.0);
        assert!((hot_amt - 290.0).abs() < 1e-9);

        let p = solo_self_heal_pace(0.0, 500.0, 1000.0, 0.0, 1000.0, 400.0, 1000.0);
        assert!((p.dealt_per_ms - 0.0).abs() < 1e-9);
        assert!((p.taken_per_ms - 0.1).abs() < 1e-9);
        let bad_p = solo_self_heal_pace(1000.0, 500.0, 1000.0, 0.0, 1000.0, 400.0, 900.0);
        assert_eq!(bad_p.dealt_per_ms, 0.0);
        assert_eq!(bad_p.taken_per_ms, 0.0);

        let c = vec![mk_heal_cand(300.0, 30.0, 1000.0)];
        // Mob dies in 1000 ms, bot loses 500 < 600 hp -> no heal
        assert_eq!(
            solo_self_heal_pick_in_fight(600.0, 1000.0, 500.0, 1000.0, 1.0, 0.5, false, &c),
            None
        );
        // Bot loses 500 >= 400 hp, gain = 300 - 250 = 50 > 0 -> heal
        assert_eq!(
            solo_self_heal_pick_in_fight(400.0, 1000.0, 500.0, 1000.0, 0.5, 0.25, false, &c),
            Some(0)
        );
        // NaN guard
        assert_eq!(
            solo_self_heal_pick_in_fight(400.0, 1000.0, 500.0, f64::NAN, 0.5, 0.25, false, &c),
            None
        );

        // Between fights: missing 200 < 300 amount -> None
        assert_eq!(
            solo_self_heal_pick_between_fights(
                800.0, 1000.0, 500.0, 500.0, 0.01, 0.0, 0.3, true, false, false, &c
            ),
            None
        );
        // Between fights: missing 500, 300 in 1000ms > 0.01
        assert_eq!(
            solo_self_heal_pick_between_fights(
                500.0, 1000.0, 500.0, 500.0, 0.01, 0.0, 0.3, true, false, false, &c
            ),
            Some(SoloSelfHealBetweenPick {
                index: 0,
                wait_ms: 0.0
            })
        );
    }

    #[test]
    fn party_revival_rules_match_js_parity() {
        assert!(party_revival_within_approach(0.0, 0.0, 0.0, 1200.0, 900.0, 400.0));
        assert!(!party_revival_within_approach(0.0, 0.0, 0.0, 1200.0, 900.0, 401.0));
        assert!(!party_revival_within_approach(f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0));

        let d1 = party_revival_note_companion_death(false, &[100.0], 1_000_000.0);
        assert_eq!(d1.count, 1);
        assert!(!d1.warning);
        let d2 = party_revival_note_companion_death(true, &d1.deaths, 1_060_000.0);
        assert_eq!(d2.count, 2);
        assert!(d2.warning);
        let d3 = party_revival_note_companion_death(
            true,
            &d2.deaths,
            1_060_000.0 + PARTY_DEATH_FRUSTRATION_WINDOW_MS + 1.0,
        );
        assert_eq!(d3.count, 1);
        assert!(!d3.warning);

        // Provider priority: ready desc, non-healer asc, distance asc, actor_id asc
        let providers = vec![
            RevivalProviderCandidate {
                has_skill: true,
                ready_to_cast: true,
                is_healer: true,
                distance: 50.0,
                actor_id: 1.0,
            },
            RevivalProviderCandidate {
                has_skill: true,
                ready_to_cast: true,
                is_healer: false,
                distance: 200.0,
                actor_id: 2.0,
            },
        ];
        assert_eq!(
            party_revival_pick_provider(&providers, true),
            Some(RevivalProviderPick {
                index: 1,
                is_skill: true
            })
        );
        // NaN distance sorts last without panicking
        let nan_providers = vec![
            RevivalProviderCandidate {
                has_skill: true,
                ready_to_cast: true,
                is_healer: false,
                distance: f64::NAN,
                actor_id: 1.0,
            },
            RevivalProviderCandidate {
                has_skill: true,
                ready_to_cast: true,
                is_healer: false,
                distance: 100.0,
                actor_id: 2.0,
            },
        ];
        assert_eq!(
            party_revival_pick_provider(&nan_providers, false),
            Some(RevivalProviderPick {
                index: 1,
                is_skill: true
            })
        );

        let target = party_revival_pick_target(&[
            RevivalTargetCandidate {
                is_leader: false,
                actor_id: 10.0,
            },
            RevivalTargetCandidate {
                is_leader: true,
                actor_id: 50.0,
            },
        ]);
        assert_eq!(target, Some(1));

        // Combat pause tracking in shouldTownRespawn
        let r1 = party_revival_eval_town_respawn(
            true,
            None,
            0.0,
            Some(2_000_000.0),
            true,
            false,
            false,
            2_030_000.0,
        );
        assert!(!r1.respawn);
        assert_eq!(r1.pause_started_at, Some(2_030_000.0));
        let r2 = party_revival_eval_town_respawn(
            false,
            r1.pause_started_at,
            r1.paused_ms,
            Some(2_000_000.0),
            true,
            false,
            false,
            2_120_000.0,
        );
        assert!(!r2.respawn);
        assert_eq!(r2.pause_started_at, None);
        assert_eq!(r2.paused_ms, 90_000.0);
    }

    #[test]
    fn support_planner_rules_match_js_parity() {
        assert!(support_plan_is_support_skill(
            false,
            Some("effect"),
            0.0,
            Some("buff"),
            Some("shield"),
            Some("friendly"),
            &[]
        ));
        assert!(!support_plan_is_support_skill(
            false,
            Some("hot"),
            0.0,
            Some("buff"),
            Some("chant_of_life"),
            Some("friendly"),
            &[]
        ));
        assert!(!support_plan_is_support_skill(
            false,
            Some("effect"),
            10.0,
            Some("buff"),
            Some("might"),
            Some("friendly"),
            &[]
        ));
        assert!(!support_plan_is_support_skill(
            false,
            Some("effect"),
            0.0,
            Some("buff"),
            Some("kiss_of_eva"),
            Some("friendly"),
            &[]
        ));
        assert!(!support_plan_is_support_skill(
            false,
            Some("effect"),
            0.0,
            Some("buff"),
            Some("might"),
            Some("friendly"),
            &["might".to_string()]
        ));

        // Encounter context word boundaries + 60s hold
        let ec1 = support_plan_eval_encounter_context(
            false,
            false,
            "skeleton archer",
            "fireball",
            None,
            1000.0,
        );
        assert!(ec1.context.undead);
        assert!(!ec1.context.fire); // "fireball" does not match \bfire\b!
        let ec2 = support_plan_eval_encounter_context(
            false,
            false,
            "wolf",
            "fire bolt",
            Some(ec1.seen_at),
            30_000.0,
        );
        assert!(ec2.context.undead); // held for 60s
        assert!(ec2.context.fire);
        assert!(ec2.context.elemental);

        // Music overlap isolation + refresh threshold
        let song = SupportSkillMeta {
            self_id: 267.0,
            level: 1.0,
            duration_ms: 120_000.0,
            effect: Some("song_of_warding".to_string()),
            stack_family: None,
            stack_order: 0.0,
            is_dance: false,
            stat_keys: vec!["mDefMul".to_string()],
        };
        let unrelated_chant = SupportEffectEntry {
            id: 1006.0,
            key: "chant_of_fire".to_string(),
            category: None,
            effect_type: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            level: 1.0,
            toggle: false,
            expires_at: 2_000_000.0,
            stat_keys: vec!["mDefMul".to_string()],
        };
        assert!(support_plan_needs_skill(
            &song,
            std::slice::from_ref(&unrelated_chant),
            1000.0
        ));
        let matching_song = SupportEffectEntry {
            id: 267.0,
            key: "song_of_warding".to_string(),
            category: None,
            effect_type: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            level: 1.0,
            toggle: false,
            expires_at: 121_000.0,
            stat_keys: vec!["mDefMul".to_string()],
        };
        assert!(!support_plan_needs_skill(&song, std::slice::from_ref(&matching_song), 1000.0));

        // Action compare: music last + healer MP preservation
        let buffer = SupportActionKey {
            is_party_target: false,
            is_party_music: false,
            puller: false,
            leader: false,
            skill_level: 3.0,
            provider_is_healer: false,
            provider_mp: 60.0,
            provider_order: 2.0,
        };
        let healer = SupportActionKey {
            is_party_target: false,
            is_party_music: false,
            puller: false,
            leader: false,
            skill_level: 3.0,
            provider_is_healer: true,
            provider_mp: 100.0,
            provider_order: 1.0,
        };
        assert_eq!(support_plan_action_compare(&buffer, &healer, false), -1);
        assert_eq!(
            support_plan_pick_best_action(&[healer, buffer], false),
            Some(1)
        );

        // Batch skill filtering respects excluded normalized effects & periodic/hp exclusions
        let filtered = support_plan_filter_skills(
            &[
                SupportSkillFilterIn {
                    passive: false,
                    skill_type: Some("buff".to_string()),
                    consumed_hp: 0.0,
                    effect_type: Some("buff".to_string()),
                    effect: Some("might".to_string()),
                    semantic_target: Some("friendly".to_string()),
                },
                SupportSkillFilterIn {
                    passive: false,
                    skill_type: Some("hot".to_string()),
                    consumed_hp: 0.0,
                    effect_type: Some("buff".to_string()),
                    effect: Some("might".to_string()),
                    semantic_target: Some("friendly".to_string()),
                },
                SupportSkillFilterIn {
                    passive: false,
                    skill_type: Some("buff".to_string()),
                    consumed_hp: 0.0,
                    effect_type: Some("buff".to_string()),
                    effect: Some("wind_walk".to_string()),
                    semantic_target: Some("party".to_string()),
                },
            ],
            &["wind_walk".to_string()],
        );
        assert_eq!(filtered, vec![0]);

        // Batch eval returns bitmask (bit 0 = needs, bit 1 = has_capacity)
        let batch_flags = support_plan_eval_batch(
            &[vec![matching_song]],
            &[SupportSkillBatchIn {
                meta: song,
                effect_type: Some("buff".to_string()),
                toggle: false,
            }],
            1000.0,
        );
        assert_eq!(batch_flags, vec![2]);
    }
}
