//! Layer 2 autonomous cold-bot Grand Olympiad lifecycle: Noblesse grants for
//! eligible Lv75+ 3rd-class bots, unspectated cold bot-vs-bot matches persisted
//! through the real C4 settlement transaction, and standby Hero activation at
//! the Monument of Heroes.
//!
//! All eligibility, window, queue-threshold, point-transfer, Gate Pass reward,
//! and Hero lifecycle rules delegate directly to `l2_siege_core::olympiad` and
//! `crate::game_server::olympiad`. Live human sessions in `char_to_conn`, hot
//! bots, and bots in human parties are strictly excluded so live human
//! Olympiad play is never disrupted.
//!
//! Tracked in TON14/L2Solo#289.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{
    encode_attack, encode_magic_skill_launched, encode_move_to_location, encode_skill_started,
    encode_stop_move,
};
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_cold_world_core::rng::{ColdRng, FastRng};
use l2_hot_combat_core::{
    attack_times, calc_skill_hit_time, calc_skill_reuse_ms, distance_2d, is_facing,
    is_within_range, magic_critical_rate, position_context, resolve_magic_skill_hit,
    resolve_melee_hit, DamageTrait, MagicSkillAttacker, MagicSkillDefender, MeleeAttacker,
    MeleeDefender, PvpDamageKind,
};
use l2_hot_world_core::FLAG_ALIVE;
use l2_quest_core::third_profession::by_third_class;
use l2_siege_core::olympiad::{
    olympiad_queue_can_start, NOBLESSE_DEFAULT_MIN_LEVEL, OLYMPIAD_CLASSED_PRIORITY_CAP,
    OLYMPIAD_NON_CLASSED_PRIORITY_CAP,
};
use l2_sim_clock::SimClock;

use crate::data_loader::LoadedWorldData;
use crate::game_server::combat::{apply_damage_with_stats_flags, reflect_dam_for_entity};
use crate::game_server::damage_modifiers::{combined_damage_modifier, target_hit_terms};
use crate::game_server::olympiad::{self, OlympiadMatchPhase};
use crate::game_server::stat_sources::is_game_night_now;
use crate::game_server::{compute_l2_heading, f64_to_i32, ConnPhase, OutboundCmd, WorldState};
use crate::persistence::{OlympiadNobleRow, WorldStore};

use super::bot_visibility::{broadcast_bot_packet_in_state, sync_visible_bots};
use super::living_world::{is_seated_bot, BotState};

/// Default interval between autonomous cold Olympiad review passes (ms).
pub(super) const COLD_OLYMPIAD_REVIEW_INTERVAL_MS: i64 = 30_000;
/// Maximum number of eligible bots granted Noblesse per review pass.
pub(super) const COLD_OLYMPIAD_MAX_NOBLESSE_PER_REVIEW: usize = 8;
/// Maximum number of concurrent unspectated cold bot-vs-bot matches.
pub(super) const COLD_OLYMPIAD_MAX_CONCURRENT_MATCHES: usize = 8;
/// Minimum cold match duration (ms) when `config.olympiad.match_seconds` allows it.
const COLD_MATCH_MIN_DURATION_MS: i64 = 30_000;
/// Minimum interval (ms) between failed solo H-vs-B `olympiad_nobles` pairing scans.
pub(super) const HVB_PAIR_RETRY_INTERVAL_MS: u64 = 1_000;

/// Active unspectated cold bot-vs-bot Olympiad match.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ColdOlympiadMatch {
    pub id: u64,
    pub cycle: i64,
    pub fight_type: &'static str,
    pub char_a_id: i64,
    pub char_b_id: i64,
    pub started_epoch_ms: i64,
    pub finish_at_ms: i64,
    pub damage_a: f64,
    pub damage_b: f64,
}

/// In-flight offensive magic cast owned by a bot fighting a human in Olympiad.
#[derive(Clone, Debug)]
pub(super) struct BotOlympiadPendingSkill {
    pub target_id: u32,
    pub target_char_id: i64,
    pub target_level: i32,
    pub target_m_def: f64,
    pub land_at_ms: u64,
    pub skill_id: u32,
    pub level: i32,
    pub trait_kind: DamageTrait,
    pub power: f64,
    pub magic_level: f64,
    pub level_depend: f64,
    pub rolls_magic: bool,
}

/// Runtime state and pre-match snapshot for a bot paired against a lone human
/// in a real Olympiad stadium match (`OlympiadMatch::id` -> state).
#[derive(Clone, Debug)]
pub(super) struct HumanVsBotMatchState {
    pub human_char_id: i64,
    pub bot_char_id: i64,
    pub stadium_idx: usize,
    pub saved_phase: String,
    pub saved_activity: String,
    pub saved_loc: (i32, i32, i32),
    pub saved_target: (i32, i32, i32),
    pub saved_move_from: (i32, i32, i32),
    pub saved_route: Vec<(i32, i32, i32)>,
    pub saved_deaths: u64,
    pub last_bot_hp: f64,
    pub last_bot_cp: f64,
    pub max_cp: f64,
    pub next_action_ms: u64,
    pub last_move_step_ms: u64,
    pub skill_ready_at_ms: u64,
    pub pending_skill: Option<BotOlympiadPendingSkill>,
}

/// Persistent in-memory state owned by `LivingWorld` for cold Olympiad bots.
#[derive(Clone, Debug)]
pub(super) struct ColdOlympiadState {
    pub active_matches: Vec<ColdOlympiadMatch>,
    pub hvb_matches: HashMap<u64, HumanVsBotMatchState>,
    pub next_match_id: u64,
    pub next_review_ms: i64,
    pub next_hvb_pair_check_ms: u64,
    pub noblesse_cursor: usize,
    pub non_classed_matching_active: bool,
    pub classed_matching_active: HashSet<i32>,
    pub rng_seq: u64,
}

impl Default for ColdOlympiadState {
    fn default() -> Self {
        Self {
            active_matches: Vec::new(),
            hvb_matches: HashMap::new(),
            next_match_id: 1,
            next_review_ms: 0,
            next_hvb_pair_check_ms: 0,
            noblesse_cursor: 0,
            non_classed_matching_active: false,
            classed_matching_active: HashSet::new(),
            rng_seq: 0,
        }
    }
}

/// Per-tick telemetry returned by [`tick_cold_olympiad`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ColdOlympiadSummary {
    pub noblesse_granted: usize,
    pub heroes_activated: usize,
    pub matches_started: usize,
    pub matches_settled: usize,
    pub matches_aborted: usize,
    pub gate_passes_awarded: i64,
}

fn is_bot_in_human_party(state: &WorldState, bot: &BotState) -> bool {
    if bot.activity == "party_companion" {
        return true;
    }
    if state.sim.parties.group_for_char(bot.id).is_some() {
        return true;
    }
    if let Some(pid) = bot.party_id.as_deref() {
        if let Some(party) = state.sim.living.parties.iter().find(|p| p.id == pid) {
            if party
                .members
                .iter()
                .any(|mid| state.char_to_conn.contains_key(mid))
            {
                return true;
            }
        }
    }
    false
}

fn is_cold_bot_olympiad_base_eligible(state: &WorldState, bot: &BotState) -> bool {
    bot.phase == "cold"
        && bot.available_for_endgame()
        && !bot.dead
        && bot.activity != "dead"
        && !is_seated_bot(bot)
        && !matches!(
            bot.activity.as_str(),
            "crafting" | "party_companion" | "siege" | "siege_defend" | "merchant" | "olympiad"
        )
        && bot.observing_raid.is_none()
        && !state.char_to_conn.contains_key(&bot.id)
        && !is_bot_in_human_party(state, bot)
        && !olympiad::is_queued(state, bot.id)
        && !olympiad::is_assigned_to_olympiad_match(state, bot.id)
        && !olympiad::is_spectating(state, bot.id)
}

fn is_cold_bot_noblesse_eligible(state: &WorldState, bot: &BotState) -> bool {
    if !is_cold_bot_olympiad_base_eligible(state, bot) {
        return false;
    }
    let min_level = state
        .sim
        .olympiad
        .noblesse_params
        .min_level
        .max(NOBLESSE_DEFAULT_MIN_LEVEL);
    if i64::from(bot.level) < min_level {
        return false;
    }
    let Ok(class_id) = i32::try_from(bot.class_id) else {
        return false;
    };
    by_third_class(class_id).is_some()
}

fn estimated_olympiad_power(bot: &BotState) -> f64 {
    let lv = f64::from(bot.level.max(1));
    let role_mult = match bot.role.as_str() {
        "mage" | "dagger" | "archer" => 1.08,
        "buffer" | "healer" => 0.92,
        _ => 1.0,
    };
    (lv * 25.0 + bot.max_hp.max(0.0) / 8.0 + bot.max_mp.max(0.0) / 14.0) * role_mult
}

fn simulate_match_damage_and_duration(
    bot_a: &BotState,
    bot_b: &BotState,
    max_match_seconds: i64,
    rng: &mut impl ColdRng,
) -> (f64, f64, i64) {
    let max_ms = max_match_seconds.max(1).saturating_mul(1_000);
    let min_ms = max_ms.min(COLD_MATCH_MIN_DURATION_MS);
    let span_ms = max_ms.saturating_sub(min_ms);
    let duration_ms = if span_ms == 0 {
        min_ms
    } else {
        min_ms.saturating_add((rng.next_f64() * (span_ms as f64 + 1.0)).floor() as i64)
            .min(max_ms)
    };
    let mult_a = 0.65 + rng.next_f64() * 0.70;
    let mult_b = 0.65 + rng.next_f64() * 0.70;
    let dmg_a = (estimated_olympiad_power(bot_a) * mult_a).round().max(1.0);
    let dmg_b = (estimated_olympiad_power(bot_b) * mult_b).round().max(1.0);
    (dmg_a, dmg_b, duration_ms)
}

fn mix_seed(a: u64, b: u64, c: u64, d: u64) -> u64 {
    let mut z = a
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(b.rotate_left(17))
        ^ c.rotate_left(31)
        ^ d.rotate_left(47);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn winner_from_damage(m: &ColdOlympiadMatch) -> Option<i64> {
    if m.damage_a > m.damage_b {
        Some(m.char_a_id)
    } else if m.damage_b > m.damage_a {
        Some(m.char_b_id)
    } else {
        None
    }
}

fn load_current_cycle(store: &Arc<Mutex<WorldStore>>) -> Option<i64> {
    store
        .lock()
        .ok()
        .and_then(|st| st.olympiad_current_cycle().ok())
}

fn load_nobles_map(store: &Arc<Mutex<WorldStore>>) -> Option<HashMap<i64, OlympiadNobleRow>> {
    store
        .lock()
        .ok()
        .and_then(|st| st.list_olympiad_nobles().ok())
        .map(|rows| rows.into_iter().map(|r| (r.char_id, r)).collect())
}

pub(super) fn active_match_participants(matches: &[ColdOlympiadMatch]) -> HashSet<i64> {
    let mut set = HashSet::with_capacity(matches.len() * 2);
    for m in matches {
        set.insert(m.char_a_id);
        set.insert(m.char_b_id);
    }
    set
}

pub(super) fn active_and_hvb_match_participants(cold: &ColdOlympiadState) -> HashSet<i64> {
    let mut set = active_match_participants(&cold.active_matches);
    set.extend(cold.hvb_matches.values().map(|m| m.bot_char_id));
    set
}

fn active_hvb_bot_ids(state: &WorldState) -> HashSet<i64> {
    state
        .sim
        .living
        .cold_olympiad
        .hvb_matches
        .values()
        .map(|m| m.bot_char_id)
        .collect()
}

fn is_hvb_bot_base_eligible(
    state: &WorldState,
    bot: &BotState,
    busy_cold: &HashSet<i64>,
    busy_hvb: &HashSet<i64>,
) -> bool {
    !bot.dead
        && bot.activity != "dead"
        && !is_seated_bot(bot)
        && !matches!(
            bot.activity.as_str(),
            "crafting" | "party_companion" | "siege" | "siege_defend" | "merchant" | "olympiad"
        )
        && bot.afk_shop.is_none()
        && bot.merchant_title.is_none()
        && bot.observing_raid.is_none()
        && !l2_world_data::restart::closes_towns(bot.karma)
        && !state.char_to_conn.contains_key(&bot.id)
        && !is_bot_in_human_party(state, bot)
        && !busy_cold.contains(&bot.id)
        && !busy_hvb.contains(&bot.id)
        && !olympiad::is_queued(state, bot.id)
        && !olympiad::is_assigned_to_olympiad_match(state, bot.id)
        && !olympiad::is_spectating(state, bot.id)
}

pub(in crate::game_server) fn is_hvb_bot_in_match(
    state: &WorldState,
    match_id: u64,
    char_id: i64,
) -> bool {
    state
        .sim
        .living
        .cold_olympiad
        .hvb_matches
        .get(&match_id)
        .is_some_and(|h| h.bot_char_id == char_id)
}

pub(in crate::game_server) fn is_hvb_bot_active(state: &WorldState, char_id: i64) -> bool {
    state
        .sim
        .living
        .cold_olympiad
        .hvb_matches
        .values()
        .any(|h| h.bot_char_id == char_id)
}

/// Returns `true` when `bot_id` is currently inside an Olympiad stadium
/// (`Prep` or `Fighting`) under an active H-vs-B match so `bot_visibility`
/// retaliation yields exclusive combat control to `tick_human_vs_bot_matches`.
pub(super) fn is_hvb_bot_in_stadium(state: &WorldState, bot_id: i64) -> bool {
    state
        .sim
        .living
        .cold_olympiad
        .hvb_matches
        .iter()
        .any(|(&match_id, hvb)| {
            hvb.bot_char_id == bot_id
                && state.sim.olympiad.matches.iter().any(|m| {
                    m.id == match_id
                        && matches!(
                            m.phase,
                            OlympiadMatchPhase::Prep | OlympiadMatchPhase::Fighting
                        )
                })
        })
}

/// Clears the solo H-vs-B pairing retry cooldown so newly registered humans
/// or freed bots/stadiums attempt pairing immediately on the next tick.
pub(in crate::game_server) fn reset_hvb_pair_throttle(state: &mut WorldState) {
    state.sim.living.cold_olympiad.next_hvb_pair_check_ms = 0;
}

/// Returns `(name, class_id, cur_hp, max_hp, cur_cp, max_cp)` for an active
/// Olympiad bot opponent so the human client receives `ExOlympiadUserInfo`.
pub(in crate::game_server) fn bot_hud_snapshot(
    state: &WorldState,
    bot_id: i64,
) -> Option<(String, i32, i32, i32, i32, i32)> {
    if !is_hvb_bot_active(state, bot_id) {
        return None;
    }
    let &idx = state.sim.living.by_id.get(&bot_id)?;
    let bot = state.sim.living.bots.get(idx)?;
    let class_id = i32::try_from(bot.class_id).ok()?;
    let entity = u32::try_from(bot_id).ok()?;
    let (cur_hp, max_hp, cur_cp, max_cp) = if let Some(snap) = state.hot_world.get_entity(entity) {
        (
            f64::from(snap.hp).max(0.0).round() as i32,
            f64::from(snap.max_hp).max(1.0).round() as i32,
            f64::from(snap.cp).max(0.0).round() as i32,
            f64::from(snap.max_cp).max(0.0).round() as i32,
        )
    } else if let Some(hvb) = state
        .sim
        .living
        .cold_olympiad
        .hvb_matches
        .values()
        .find(|h| h.bot_char_id == bot_id)
    {
        (
            bot.hp.max(0.0).round() as i32,
            bot.max_hp.max(1.0).round() as i32,
            hvb.last_bot_cp.max(0.0).round() as i32,
            hvb.max_cp.max(0.0).round() as i32,
        )
    } else {
        (
            bot.hp.max(0.0).round() as i32,
            bot.max_hp.max(1.0).round() as i32,
            0,
            0,
        )
    };
    Some((bot.name.clone(), class_id, cur_hp, max_hp, cur_cp, max_cp))
}

fn snapshot_bot_for_hvb(
    bot: &BotState,
    human_char_id: i64,
    stadium_idx: usize,
    now_ms: u64,
) -> HumanVsBotMatchState {
    HumanVsBotMatchState {
        human_char_id,
        bot_char_id: bot.id,
        stadium_idx,
        saved_phase: bot.phase.clone(),
        saved_activity: bot.activity.clone(),
        saved_loc: (bot.loc_x, bot.loc_y, bot.loc_z),
        saved_target: (bot.target_x, bot.target_y, bot.target_z),
        saved_move_from: bot.move_from,
        saved_route: bot.route.clone(),
        saved_deaths: bot.deaths,
        last_bot_hp: bot.hp,
        last_bot_cp: 0.0,
        max_cp: 0.0,
        next_action_ms: now_ms,
        last_move_step_ms: now_ms,
        skill_ready_at_ms: now_ms,
        pending_skill: None,
    }
}

/// Captures pre-match bot state right before `olympiad::begin_stadium_prep`.
pub(in crate::game_server) fn record_hvb_match_before_prep(
    state: &mut WorldState,
    match_id: u64,
    human_char_id: i64,
    bot_char_id: i64,
    stadium_idx: usize,
    now_ms: u64,
) -> bool {
    let Some(&idx) = state.sim.living.by_id.get(&bot_char_id) else {
        return false;
    };
    let Some(bot) = state.sim.living.bots.get(idx) else {
        return false;
    };
    let snap = snapshot_bot_for_hvb(bot, human_char_id, stadium_idx, now_ms);
    state
        .sim
        .living
        .cold_olympiad
        .hvb_matches
        .insert(match_id, snap);
    true
}

/// Runs a same-tick `sync_visible_bots` cycle with `bot_id` temporarily outside
/// every player's AoI when `bot_visibility` holds a live retaliation entry, so
/// stale open-world or Olympiad retaliation is dropped cleanly without leaving
/// dangling combat targets after exit.
fn clear_bot_retaliation_via_sync(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    bot_id: i64,
    epoch_now_u64: u64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.sim.living.bot_visibility.is_retaliating(bot_id)
        || state.char_to_conn.contains_key(&bot_id)
    {
        return;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return;
    };
    let (saved_x, saved_y, saved_z, saved_activity) = {
        let bot = &mut state.sim.living.bots[idx];
        let prev = (bot.loc_x, bot.loc_y, bot.loc_z, bot.activity.clone());
        bot.loc_x = -1_000_000_000;
        bot.loc_y = -1_000_000_000;
        bot.activity = "olympiad".to_string();
        prev
    };
    let _ = sync_visible_bots(world_data, store, state, epoch_now_u64, aoi_radius, outbound);
    if let Some(&idx2) = state.sim.living.by_id.get(&bot_id) {
        let bot = &mut state.sim.living.bots[idx2];
        bot.loc_x = saved_x;
        bot.loc_y = saved_y;
        bot.loc_z = saved_z;
        bot.activity = saved_activity;
    }
}

/// Moves an H-vs-B bot into the assigned Olympiad stadium with full HP/MP/CP,
/// cleared buffs/Hero weapons/retaliation, and a fresh real-gear view.
#[allow(clippy::too_many_arguments)]
pub(in crate::game_server) fn prepare_hvb_bot_for_stadium(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    match_id: u64,
    bot_id: i64,
    dest: (i32, i32, i32),
    now_ms: u64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.char_to_conn.contains_key(&bot_id) {
        return;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return;
    };
    let epoch_now = state.epoch_now_ms();
    let epoch_now_u64 = epoch_now.max(0) as u64;
    // Re-capture current position/activity right before stadium entry so a bot
    // that moved during PreNotice returns to its actual pre-match spot.
    let (human_id, stadium_idx) = match state.sim.living.cold_olympiad.hvb_matches.get(&match_id) {
        Some(h) if h.bot_char_id == bot_id => (h.human_char_id, h.stadium_idx),
        _ => return,
    };
    let refreshed_snap = snapshot_bot_for_hvb(
        &state.sim.living.bots[idx],
        human_id,
        stadium_idx,
        now_ms,
    );
    clear_bot_retaliation_via_sync(
        world_data,
        store,
        state,
        bot_id,
        epoch_now_u64,
        aoi_radius,
        outbound,
    );
    if let Some((gid, _)) = state.sim.parties.group_for_char(bot_id) {
        crate::game_server::party::remove_member_from_party(
            state,
            gid,
            bot_id,
            crate::game_server::party::PartyRemovalReason::Left,
            outbound,
        );
    }
    if let Some(&cur_idx) = state.sim.living.by_id.get(&bot_id) {
        state.sim.living.detach_bot_from_party(cur_idx);
    }
    let unequipped_hero = match store.lock() {
        Ok(mut st) => match st.unequip_hero_weapons_atomic(bot_id) {
            Ok(unequipped) => unequipped,
            Err(err) => {
                eprintln!(
                    "[cold-olympiad] failed to unequip hero weapons for bot char_id={bot_id}: {err}"
                );
                false
            }
        },
        Err(_) => {
            eprintln!(
                "[cold-olympiad] store lock poisoned while unequipping hero weapons for bot char_id={bot_id}"
            );
            false
        }
    };
    if unequipped_hero {
        state.sim.living.bot_visibility.invalidate_view(bot_id);
    }
    state.sim.living.bot_visibility.pve.remove(&bot_id);
    let (max_hp, max_mp, max_cp) = {
        let Some(&cur_idx) = state.sim.living.by_id.get(&bot_id) else {
            return;
        };
        let bot = &mut state.sim.living.bots[cur_idx];
        let (_, _, max_cp) = world_data.vitals_for(bot.class_id, bot.level.max(1) as u32);
        let cooldown = std::mem::take(&mut bot.buffs.cooldown);
        bot.buffs = Default::default();
        bot.buffs.cooldown = cooldown;
        super::buffs::recompute(bot, world_data);
        state.sim.living.bot_visibility.invalidate_stats(bot_id);
        bot.phase = "hot".to_string();
        bot.activity = "olympiad".to_string();
        bot.loc_x = dest.0;
        bot.loc_y = dest.1;
        bot.loc_z = dest.2;
        bot.target_x = dest.0;
        bot.target_y = dest.1;
        bot.target_z = dest.2;
        bot.move_from = dest;
        bot.move_started_ms = epoch_now;
        bot.move_ends_ms = epoch_now;
        bot.route.clear();
        bot.dead = false;
        bot.respawn_at_ms = 0;
        bot.hp = bot.max_hp;
        bot.mp = bot.max_mp;
        bot.needs_geo_snap = false;
        (bot.max_hp, bot.max_mp, max_cp)
    };
    let _ = sync_visible_bots(world_data, store, state, epoch_now_u64, aoi_radius, outbound);
    // Do not upsert hot_world/aoi_grid while the sole viewer is still waiting on
    // Appearing (0x30); otherwise a pre-0x30 abort leaks an orphan stadium entry.
    if state.sim.living.bot_visibility.is_tracked(bot_id) {
        if let Ok(entity) = u32::try_from(bot_id) {
            let _ = state.hot_world.set_flags(
                entity,
                FLAG_ALIVE | l2_hot_world_core::FLAG_BOT,
            );
            let _ = state.hot_world.set_position(
                entity,
                dest.0 as f32,
                dest.1 as f32,
                dest.2 as f32,
            );
            let _ = state.hot_world.set_vitals(
                entity,
                max_hp as f32,
                max_hp as f32,
                max_mp as f32,
                max_mp as f32,
                max_cp as f32,
                max_cp as f32,
            );
            state
                .aoi_grid
                .upsert(entity, f64::from(dest.0), f64::from(dest.1));
        }
        state
            .sim
            .living
            .bot_visibility
            .set_tracked_cp(bot_id, max_cp, max_cp);
        state.sim.living.bot_visibility.set_tracked_head(bot_id, 32768);
    }
    let mut entry = refreshed_snap;
    entry.last_bot_hp = max_hp;
    entry.last_bot_cp = max_cp;
    entry.max_cp = max_cp;
    state
        .sim
        .living
        .cold_olympiad
        .hvb_matches
        .insert(match_id, entry);
}

/// Restores a bot after an H-vs-B Olympiad match finishes (win, loss, draw,
/// human disconnect, bot takeover, or cycle end). Returns `(is_hvb_match, bot_teleported)`
/// so callers skip live-player return/restore for `char_b_id` on H-vs-B matches
/// (including when the bot's account logged in as a real player mid-match).
#[allow(clippy::too_many_arguments)]
pub(in crate::game_server) fn restore_hvb_bot_after_match(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    match_id: u64,
    bot_id: i64,
    entered_stadium: bool,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> (bool, bool) {
    let Some(hvb) = state.sim.living.cold_olympiad.hvb_matches.remove(&match_id) else {
        return (false, false);
    };
    state.sim.living.cold_olympiad.next_hvb_pair_check_ms = 0;
    if hvb.bot_char_id != bot_id || !entered_stadium {
        return (true, false);
    }
    // Never overwrite a real human session if the bot's account logged in mid-match.
    if state.char_to_conn.contains_key(&bot_id) {
        return (true, false);
    }
    let epoch_now = state.epoch_now_ms();
    let epoch_now_u64 = epoch_now.max(0) as u64;
    clear_bot_retaliation_via_sync(
        world_data,
        store,
        state,
        bot_id,
        epoch_now_u64,
        aoi_radius,
        outbound,
    );
    state.sim.living.bot_visibility.pve.remove(&bot_id);
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return (true, false);
    };
    let max_cp = {
        let bot = &mut state.sim.living.bots[idx];
        let (_, _, max_cp) = world_data.vitals_for(bot.class_id, bot.level.max(1) as u32);
        bot.phase = hvb.saved_phase;
        bot.activity = hvb.saved_activity;
        bot.loc_x = hvb.saved_loc.0;
        bot.loc_y = hvb.saved_loc.1;
        bot.loc_z = hvb.saved_loc.2;
        bot.target_x = hvb.saved_target.0;
        bot.target_y = hvb.saved_target.1;
        bot.target_z = hvb.saved_target.2;
        bot.move_from = hvb.saved_move_from;
        bot.move_started_ms = epoch_now;
        bot.move_ends_ms = epoch_now;
        bot.route = hvb.saved_route;
        bot.dead = false;
        bot.respawn_at_ms = 0;
        bot.deaths = hvb.saved_deaths;
        // Restore full vitals on clean Olympiad exit (matching C4 EscapeOlympiad).
        bot.hp = bot.max_hp;
        bot.mp = bot.max_mp;
        bot.needs_geo_snap = false;
        super::living_world::reset_bot_resolve_window(bot, epoch_now);
        max_cp
    };
    if state.sim.living.bot_visibility.is_tracked(bot_id) {
        state
            .sim
            .living
            .bot_visibility
            .set_tracked_cp(bot_id, max_cp, max_cp);
    }
    let _ = sync_visible_bots(world_data, store, state, epoch_now_u64, aoi_radius, outbound);
    (true, true)
}

/// Pairs a lone queued human against an eligible Noblesse bot when
/// `bot_population.enabled` is true and no multi-human pool exists.
///
/// Strictly preserves H-vs-H priority: never touches `non_classed_queue` when
/// `>= 2` humans are queued, and never touches any `classed_queue` class ID
/// with `>= 2` queued humans. Also respects `config.olympiad.min_participants`
/// by checking `olympiad_queue_can_start(1 + pool_eligible_count, false, min_p)`.
pub(in crate::game_server) fn try_pair_solo_humans_with_bots(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.sim.config.bot_population.enabled || !olympiad::is_window_open(state) {
        return;
    }
    // Check if any pool actually has a lone waiting human before locking SQLite.
    let lone_nc = (state.sim.olympiad.non_classed_queue.len() == 1)
        .then(|| state.sim.olympiad.non_classed_queue[0]);
    let mut class_counts: BTreeMap<i32, Vec<i64>> = BTreeMap::new();
    for &(cid, class_id) in &state.sim.olympiad.classed_queue {
        class_counts.entry(class_id).or_default().push(cid);
    }
    let lone_classed: Vec<(i64, i32)> = class_counts
        .into_iter()
        .filter_map(|(class_id, ids)| (ids.len() == 1).then_some((ids[0], class_id)))
        .collect();
    if lone_nc.is_none() && lone_classed.is_empty() {
        return;
    }
    if now_ms < state.sim.living.cold_olympiad.next_hvb_pair_check_ms {
        return;
    }
    state.sim.living.cold_olympiad.next_hvb_pair_check_ms =
        now_ms.saturating_add(HVB_PAIR_RETRY_INTERVAL_MS);
    let Some(nobles_map) = load_nobles_map(store) else {
        return;
    };
    let min_p = state.sim.config.olympiad.min_participants.max(2);

    // Non-classed solo human fallback.
    if let Some(human_id) = lone_nc {
        let active_nc = state
            .sim
            .olympiad
            .matches
            .iter()
            .filter(|m| m.fight_type == "non_classed")
            .count();
        if active_nc < OLYMPIAD_NON_CLASSED_PRIORITY_CAP
            && state.char_to_conn.contains_key(&human_id)
            && !olympiad::is_assigned_to_olympiad_match(state, human_id)
            && !olympiad::is_spectating(state, human_id)
        {
            if let Some(stadium_idx) = olympiad::first_free_stadium(&state.sim.olympiad.matches) {
                let human_pts = nobles_map.get(&human_id).map_or(0, |r| r.olympiad_points);
                let busy_cold =
                    active_match_participants(&state.sim.living.cold_olympiad.active_matches);
                let busy_hvb = active_hvb_bot_ids(state);
                let mut candidates: Vec<(i64, i64, i64, (i32, i32, i32, i32))> = state
                    .sim
                    .living
                    .bots
                    .iter()
                    .filter_map(|bot| {
                        if !is_hvb_bot_base_eligible(state, bot, &busy_cold, &busy_hvb) {
                            return None;
                        }
                        let row = nobles_map.get(&bot.id)?;
                        let class_id = i32::try_from(bot.class_id).ok()?;
                        if !olympiad::is_entry_row_eligible(state, bot.id, bot.level, class_id, row)
                        {
                            return None;
                        }
                        Some((
                            row.competitions_done,
                            (row.olympiad_points - human_pts).abs(),
                            bot.id,
                            (bot.loc_x, bot.loc_y, bot.loc_z, 0),
                        ))
                    })
                    .collect();
                if olympiad_queue_can_start(1 + candidates.len(), false, min_p) {
                    candidates.sort_by_key(|c| (c.0, c.1, c.2));
                    if let Some(&(_, _, bot_id, bot_ret)) = candidates.first() {
                        state
                            .sim
                            .olympiad
                            .non_classed_queue
                            .retain(|&id| id != human_id);
                        olympiad::reconcile_queue_flags(&mut state.sim.olympiad);
                        if olympiad::start_hvb_match(
                            world_data,
                            store,
                            state,
                            "non_classed",
                            human_id,
                            bot_id,
                            bot_ret,
                            stadium_idx,
                            now_ms,
                            aoi_radius,
                            show_monster_level,
                            outbound,
                        )
                        .is_none()
                        {
                            state.sim.olympiad.non_classed_queue.push(human_id);
                        }
                    }
                }
            }
        }
    }

    // Classed solo human fallback (strictly matching class ID).
    for (human_id, human_class_id) in lone_classed {
        let active_c = state
            .sim
            .olympiad
            .matches
            .iter()
            .filter(|m| m.fight_type == "classed")
            .count();
        if active_c >= OLYMPIAD_CLASSED_PRIORITY_CAP {
            break;
        }
        if !state.char_to_conn.contains_key(&human_id)
            || olympiad::is_assigned_to_olympiad_match(state, human_id)
            || olympiad::is_spectating(state, human_id)
        {
            continue;
        }
        let Some(stadium_idx) = olympiad::first_free_stadium(&state.sim.olympiad.matches) else {
            break;
        };
        let human_pts = nobles_map.get(&human_id).map_or(0, |r| r.olympiad_points);
        let busy_cold = active_match_participants(&state.sim.living.cold_olympiad.active_matches);
        let busy_hvb = active_hvb_bot_ids(state);
        let mut candidates: Vec<(i64, i64, i64, (i32, i32, i32, i32))> = state
            .sim
            .living
            .bots
            .iter()
            .filter_map(|bot| {
                if !is_hvb_bot_base_eligible(state, bot, &busy_cold, &busy_hvb) {
                    return None;
                }
                let class_id = i32::try_from(bot.class_id).ok()?;
                if class_id != human_class_id {
                    return None;
                }
                let row = nobles_map.get(&bot.id)?;
                if !olympiad::is_entry_row_eligible(state, bot.id, bot.level, class_id, row) {
                    return None;
                }
                Some((
                    row.competitions_done,
                    (row.olympiad_points - human_pts).abs(),
                    bot.id,
                    (bot.loc_x, bot.loc_y, bot.loc_z, 0),
                ))
            })
            .collect();
        if !olympiad_queue_can_start(1 + candidates.len(), false, min_p) {
            continue;
        }
        candidates.sort_by_key(|c| (c.0, c.1, c.2));
        if let Some(&(_, _, bot_id, bot_ret)) = candidates.first() {
            state
                .sim
                .olympiad
                .classed_queue
                .retain(|&(id, _)| id != human_id);
            olympiad::reconcile_queue_flags(&mut state.sim.olympiad);
            if olympiad::start_hvb_match(
                world_data,
                store,
                state,
                "classed",
                human_id,
                bot_id,
                bot_ret,
                stadium_idx,
                now_ms,
                aoi_radius,
                show_monster_level,
                outbound,
            )
            .is_none()
            {
                state
                    .sim
                    .olympiad
                    .classed_queue
                    .push((human_id, human_class_id));
            }
        }
    }
}

/// Drives active human-vs-bot Olympiad matches: tracks real bot HP/CP damage
/// attribution, handles bot takeover / disappear / death forfeits, moves the
/// bot honestly using its real `run_speed`, and executes real melee/magic PvP
/// combat via `l2-hot-combat-core` formulas (yielding swings to
/// `bot_visibility` retaliation whenever active to avoid double-attacks).
#[allow(clippy::too_many_arguments)]
pub(in crate::game_server) fn tick_human_vs_bot_matches(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.sim.living.cold_olympiad.hvb_matches.is_empty() {
        return;
    }
    let mut match_ids: Vec<u64> = state
        .sim
        .living
        .cold_olympiad
        .hvb_matches
        .keys()
        .copied()
        .collect();
    match_ids.sort_unstable();
    let wall_now = state.wall_clock.now_ms();

    for match_id in match_ids {
        let Some(m_idx) = state
            .sim
            .olympiad
            .matches
            .iter()
            .position(|m| m.id == match_id)
        else {
            state.sim.living.cold_olympiad.hvb_matches.remove(&match_id);
            continue;
        };
        let (human_id, bot_id, phase) = {
            let m = &state.sim.olympiad.matches[m_idx];
            (m.char_a_id, m.char_b_id, m.phase)
        };
        // Safety forfeit if the bot account logged in as a human or vanished.
        let bot_exists = state.sim.living.by_id.contains_key(&bot_id);
        let bot_logged_in = state.char_to_conn.contains_key(&bot_id);
        if !bot_exists || bot_logged_in {
            if let Some(m) = state
                .sim
                .olympiad
                .matches
                .iter_mut()
                .find(|m| m.id == match_id)
            {
                if m.disconnected_char_id.is_none() {
                    m.disconnected_char_id = Some(bot_id);
                }
            }
            continue;
        }
        // Human disconnect forfeits cleanly to the bot.
        let human_conn = match state.char_to_conn.get(&human_id).copied() {
            Some(c) => c,
            None => {
                if let Some(m) = state
                    .sim
                    .olympiad
                    .matches
                    .iter_mut()
                    .find(|m| m.id == match_id)
                {
                    if m.disconnected_char_id.is_none() {
                        m.disconnected_char_id = Some(human_id);
                    }
                }
                continue;
            }
        };
        // If the bot died, opened a shop/seat, turned PK, or joined a human
        // party during PreNotice before entering the stadium, forfeit cleanly.
        if phase == OlympiadMatchPhase::PreNotice {
            let bot_unavailable = state
                .sim
                .living
                .by_id
                .get(&bot_id)
                .and_then(|&i| state.sim.living.bots.get(i))
                .is_none_or(|b| {
                    b.dead
                        || b.activity == "dead"
                        || is_seated_bot(b)
                        || b.afk_shop.is_some()
                        || b.merchant_title.is_some()
                        || matches!(
                            b.activity.as_str(),
                            "crafting" | "party_companion" | "siege" | "siege_defend" | "merchant"
                        )
                        || b.observing_raid.is_some()
                        || l2_world_data::restart::closes_towns(b.karma)
                        || is_bot_in_human_party(state, b)
                });
            if bot_unavailable {
                if let Some(m) = state
                    .sim
                    .olympiad
                    .matches
                    .iter_mut()
                    .find(|m| m.id == match_id)
                {
                    if m.disconnected_char_id.is_none() {
                        m.disconnected_char_id = Some(bot_id);
                    }
                }
            }
            continue;
        }
        // Keep the bot pinned to Olympiad activity so living-world rallies or
        // Floran karma trips never pull it away from the stadium.
        let epoch_now = state.epoch_now_ms();
        if let Some(&b_idx) = state.sim.living.by_id.get(&bot_id) {
            let bot = &mut state.sim.living.bots[b_idx];
            let rallied = bot.activity != "olympiad";
            if rallied {
                bot.activity = "olympiad".to_string();
                bot.route.clear();
                bot.target_x = bot.loc_x;
                bot.target_y = bot.loc_y;
                bot.target_z = bot.loc_z;
                bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                bot.move_started_ms = epoch_now;
                bot.move_ends_ms = epoch_now;
            }
            if bot.phase != "hot" {
                bot.phase = "hot".to_string();
            }
        }
        if phase == OlympiadMatchPhase::Prep {
            if let Some(hvb) = state.sim.living.cold_olympiad.hvb_matches.get_mut(&match_id) {
                hvb.last_move_step_ms = now_ms;
                hvb.next_action_ms = now_ms;
                hvb.pending_skill = None;
            }
            continue;
        }

        // Fighting phase: resolve real HP/CP loss attribution and death checks.
        let (Ok(bot_u32), Ok(human_u32)) = (u32::try_from(bot_id), u32::try_from(human_id)) else {
            continue;
        };
        if !state.sim.living.bot_visibility.is_tracked(bot_id) {
            let epoch_now_u64 = state.epoch_now_ms().max(0) as u64;
            let _ = sync_visible_bots(world_data, store, state, epoch_now_u64, aoi_radius, outbound);
        }
        let Some(bot_snap) = state.hot_world.get_entity(bot_u32) else {
            continue;
        };
        let Some(human_snap) = state.hot_world.get_entity(human_u32) else {
            continue;
        };
        let cur_bot_hp = f64::from(bot_snap.hp).max(0.0);
        let cur_bot_cp = f64::from(bot_snap.cp).max(0.0);
        let (lost_dmg, prev_move_ms, next_action_ms, skill_ready_at_ms, pending_skill) = {
            let Some(hvb) = state.sim.living.cold_olympiad.hvb_matches.get_mut(&match_id) else {
                continue;
            };
            let lost = (hvb.last_bot_hp - cur_bot_hp).max(0.0)
                + (hvb.last_bot_cp - cur_bot_cp).max(0.0);
            hvb.last_bot_hp = cur_bot_hp;
            hvb.last_bot_cp = cur_bot_cp;
            let prev_move = hvb.last_move_step_ms;
            hvb.last_move_step_ms = now_ms;
            (
                lost,
                prev_move,
                hvb.next_action_ms,
                hvb.skill_ready_at_ms,
                hvb.pending_skill.clone(),
            )
        };
        if lost_dmg >= 0.5 {
            if let Some(m) = state
                .sim
                .olympiad
                .matches
                .iter_mut()
                .find(|m| m.id == match_id)
            {
                m.damage_a += lost_dmg;
                m.hud_dirty = true;
            }
        }
        let bot_dead = state
            .sim
            .living
            .by_id
            .get(&bot_id)
            .and_then(|&i| state.sim.living.bots.get(i))
            .is_some_and(|b| b.dead)
            || (bot_snap.flags & FLAG_ALIVE) == 0
            || cur_bot_hp <= 0.0;
        if bot_dead {
            if let Some(m) = state
                .sim
                .olympiad
                .matches
                .iter_mut()
                .find(|m| m.id == match_id)
            {
                if m.defeated_char_id.is_none() {
                    m.defeated_char_id = Some(bot_id);
                }
            }
            continue;
        }
        let human_dead = (human_snap.flags & FLAG_ALIVE) == 0 || human_snap.hp <= 0.0;
        if human_dead {
            if let Some(m) = state
                .sim
                .olympiad
                .matches
                .iter_mut()
                .find(|m| m.id == match_id)
            {
                if m.defeated_char_id.is_none() {
                    m.defeated_char_id = Some(human_id);
                }
            }
            continue;
        }

        let Some(cached) = state.sim.living.bot_visibility.view_pve_snapshot(bot_id) else {
            continue;
        };
        // Stadium actors can be active without a background hunt profile.
        // Use the same live equipment and buffs as the visible combatant.
        let Some(combat) = state.sim.living.bot_visibility.view_combat(bot_id) else {
            continue;
        };
        let dmg_mods = combat.damage_modifiers;
        let cast_spd = combat.cast_spd;
        let magic_crit = (combat.m_crit_rate_mul, combat.m_crit_rate_add, combat.wit);
        let Some(human_info) = state.sessions.get(&human_conn).and_then(|s| {
            if s.phase != ConnPhase::InWorld || s.pending_appear.is_some() {
                return None;
            }
            let a = s.actor.as_ref()?;
            Some((
                a.head,
                a.radius,
                a.level,
                a.combat.p_def,
                a.combat.evasion,
                a.combat.shield_p_def,
                a.combat.shield_rate,
                a.combat.shield_def_angle,
                a.combat.dex,
                a.combat.m_def,
                f64::from(human_snap.max_hp),
            ))
        }) else {
            continue;
        };
        let (
            human_head,
            human_radius,
            human_level,
            human_p_def,
            human_evasion,
            human_shield_p_def,
            human_shield_rate,
            human_shield_def_angle,
            human_dex,
            human_m_def,
            human_max_hp,
        ) = human_info;

        let bx = f64::from(bot_snap.x);
        let by = f64::from(bot_snap.y);
        let bz = f64::from(bot_snap.z);
        let hx = f64::from(human_snap.x);
        let hy = f64::from(human_snap.y);
        let hz = f64::from(human_snap.z);
        let dist = distance_2d(bx, by, hx, hy);
        let head = compute_l2_heading(hx - bx, hy - by, 0);
        state.sim.living.bot_visibility.set_tracked_head(bot_id, head);

        let usable_magic = cached.skill.filter(|s| {
            s.magic && f64::from(bot_snap.mp) >= s.mp_cost && now_ms >= skill_ready_at_ms
        });
        let engage_range = if let Some(skill) = usable_magic {
            skill.range.max(0.0).min(900.0)
        } else {
            // Use the exact reach tested at swing time, including unarmed attacks.
            l2_hot_combat_core::effective_range(cached.radius, human_radius, cached.attack_range)
        };
        let in_engage_range = if usable_magic.is_some() || cached.weapon_kind.is_bow() {
            dist <= engage_range + 1.0
        } else {
            is_within_range(
                bx,
                by,
                cached.radius,
                hx,
                hy,
                human_radius,
                cached.attack_range,
            )
        };

        // Resolve any already-in-flight magic spell cast BEFORE moving or
        // yielding new swings/casts to `bot_visibility` retaliation so a hit
        // taken mid-cast never strands the cast animation or wastes MP.
        if let Some(pending) = pending_skill {
            if now_ms < pending.land_at_ms {
                continue;
            }
            if let Some(hvb) = state.sim.living.cold_olympiad.hvb_matches.get_mut(&match_id) {
                hvb.pending_skill = None;
            }
            if pending.target_char_id != human_id {
                continue;
            }
            let Some(target_terms) = target_hit_terms(state, pending.target_id, wall_now) else {
                continue;
            };
            let modifier = combined_damage_modifier(
                true,
                true,
                pending.trait_kind,
                cached.weapon_kind,
                true,
                PvpDamageKind::Magic,
                &dmg_mods,
                &target_terms,
            );
            let outcome = resolve_magic_skill_hit(
                &MagicSkillAttacker {
                    level: cached.level,
                    m_atk: cached.m_atk,
                    m_crit_rate: magic_critical_rate(
                        magic_crit.0,
                        magic_crit.1,
                        magic_crit.2,
                        cached.weapon_kind.is_armed(),
                    ),
                    spiritshot: false,
                    blessed_spiritshot: false,
                },
                &MagicSkillDefender {
                    level: pending.target_level,
                    m_def: pending.target_m_def,
                },
                pending.power,
                pending.magic_level,
                pending.level_depend,
                pending.rolls_magic,
                modifier,
                &mut state.npc_world.rng,
            );
            let launched_pkt = encode_magic_skill_launched(
                bot_id as i32,
                pending.skill_id as i32,
                pending.level,
                &[pending.target_id as i32],
            );
            broadcast_bot_packet_in_state(state, bot_id, &launched_pkt, outbound);
            if outcome.damage > 0 {
                apply_damage_with_stats_flags(
                    world_data,
                    store,
                    state,
                    bot_u32,
                    pending.target_id,
                    outcome.damage,
                    wall_now,
                    outcome.critical,
                    true,
                    outbound,
                );
            }
            continue;
        }

        // Approach honestly at the bot's real run speed whenever out of range.
        if !in_engage_range && dist > 1.0 {
            let dt_sec = (now_ms.saturating_sub(prev_move_ms) as f64 / 1000.0).clamp(0.0, 1.0);
            let max_step = f64::from(cached.run_speed.max(80)) * dt_sec;
            let stop_dist = (engage_range * 0.90).max(24.0).min(engage_range);
            let need = (dist - stop_dist).max(0.0);
            let step = max_step.min(need);
            if step > 0.5 {
                let nx = bx + (hx - bx) * (step / dist);
                let ny = by + (hy - by) * (step / dist);
                let nz = bz + (hz - bz) * (step / dist);
                let (nxi, nyi, nzi) = (f64_to_i32(nx), f64_to_i32(ny), f64_to_i32(nz));
                let epoch_now = state.epoch_now_ms();
                if let Some(&b_idx) = state.sim.living.by_id.get(&bot_id) {
                    let bot = &mut state.sim.living.bots[b_idx];
                    bot.loc_x = nxi;
                    bot.loc_y = nyi;
                    bot.loc_z = nzi;
                    bot.target_x = nxi;
                    bot.target_y = nyi;
                    bot.target_z = nzi;
                    bot.move_from = (nxi, nyi, nzi);
                    bot.move_started_ms = epoch_now;
                    bot.move_ends_ms = epoch_now;
                }
                let _ = state
                    .hot_world
                    .set_position(bot_u32, nx as f32, ny as f32, nz as f32);
                state.aoi_grid.upsert(bot_u32, nx, ny);
                state.sim.living.bot_visibility.set_tracked_pos_and_target(
                    bot_id,
                    (nxi, nyi, nzi),
                    Some((nxi, nyi, nzi)),
                    head,
                );
                let move_pkt = encode_move_to_location(
                    bot_id as i32,
                    nxi,
                    nyi,
                    nzi,
                    f64_to_i32(bx),
                    f64_to_i32(by),
                    f64_to_i32(bz),
                );
                broadcast_bot_packet_in_state(state, bot_id, &move_pkt, outbound);
            }
            if step >= need && need > 0.0 {
                let stop_pkt = encode_stop_move(
                    bot_id as i32,
                    f64_to_i32(bx + (hx - bx) * (step / dist)),
                    f64_to_i32(by + (hy - by) * (step / dist)),
                    f64_to_i32(bz + (hz - bz) * (step / dist)),
                    head,
                );
                broadcast_bot_packet_in_state(state, bot_id, &stop_pkt, outbound);
            }
        }

        // Yield new attacks/casts when `bot_visibility` retaliation is already
        // driving this bot against the human so the bot never double-swings.
        if state.sim.living.bot_visibility.is_retaliating(bot_id) {
            continue;
        }

        if now_ms < next_action_ms || !in_engage_range {
            continue;
        }

        // Start a real magic cast when the bot has an offensive spell ready and enough MP.
        if let Some(skill) = usable_magic.filter(|s| dist <= s.range.max(0.0) + 1.0) {
            let speed = f64::from(cast_spd);
            let hit_time = calc_skill_hit_time(
                skill.base_hit_time,
                speed,
                true,
                false,
                skill.static_hit_time,
            );
            let reuse_ms =
                calc_skill_reuse_ms(skill.base_reuse, speed, skill.static_reuse, 1.0, 1.0);
            let started_pkt = encode_skill_started(
                bot_id as i32,
                human_id as i32,
                skill.skill_id as i32,
                skill.level,
                js_num_to_wire_i32(hit_time),
                reuse_ms.min(i32::MAX as u64) as i32,
                f64_to_i32(bx),
                f64_to_i32(by),
                f64_to_i32(bz),
            );
            broadcast_bot_packet_in_state(state, bot_id, &started_pkt, outbound);
            let new_mp = (f64::from(bot_snap.mp) - skill.mp_cost).max(0.0);
            if let Some(&b_idx) = state.sim.living.by_id.get(&bot_id) {
                let bot = &mut state.sim.living.bots[b_idx];
                bot.mp = new_mp.min(bot.max_mp);
            }
            let _ = state.hot_world.set_vitals(
                bot_u32,
                bot_snap.hp,
                bot_snap.max_hp,
                new_mp as f32,
                bot_snap.max_mp,
                bot_snap.cp,
                bot_snap.max_cp,
            );
            let land_at_ms = now_ms.saturating_add(hit_time.round().max(0.0) as u64);
            let ready_at_ms = now_ms.saturating_add(reuse_ms);
            if let Some(hvb) = state.sim.living.cold_olympiad.hvb_matches.get_mut(&match_id) {
                hvb.pending_skill = Some(BotOlympiadPendingSkill {
                    target_id: human_u32,
                    target_char_id: human_id,
                    target_level: human_level,
                    target_m_def: human_m_def,
                    land_at_ms,
                    skill_id: skill.skill_id,
                    level: skill.level,
                    trait_kind: skill.trait_kind,
                    power: skill.power,
                    magic_level: skill.magic_level,
                    level_depend: skill.level_depend,
                    rolls_magic: skill.rolls_magic,
                });
                hvb.skill_ready_at_ms = ready_at_ms;
                hvb.next_action_ms = land_at_ms.max(ready_at_ms);
            }
            continue;
        }

        // Real melee/bow swing using the bot's actual cached stats and weapon.
        if !is_within_range(
            bx,
            by,
            cached.radius,
            hx,
            hy,
            human_radius,
            cached.attack_range,
        ) {
            continue;
        }
        let Some(target_terms) = target_hit_terms(state, human_u32, wall_now) else {
            continue;
        };
        let timing = attack_times(
            f64::from(cached.atk_spd),
            cached.weapon_kind.is_bow(),
            cached.reuse_delay,
            1.0,
        );
        let pos_ctx = position_context(bx, by, hx, hy, human_head, is_game_night_now());
        let facing = is_facing(hx, hy, human_head, bx, by, human_shield_def_angle);
        let modifier = combined_damage_modifier(
            false,
            false,
            DamageTrait::None,
            cached.weapon_kind,
            true,
            PvpDamageKind::Melee,
            &dmg_mods,
            &target_terms,
        );
        let outcome = resolve_melee_hit(
            &MeleeAttacker {
                p_atk: cached.p_atk,
                p_atk_rnd: cached.p_atk_rnd,
                accur: cached.accur,
                crit_rate: cached.crit_rate,
                crit_damage_mul: cached.crit_damage_mul,
                crit_damage_add: cached.crit_damage_add,
                critical_anger: 0.0,
                bow: cached.weapon_kind.is_bow(),
                soulshot: false,
                soulshot_grade_flag: 0,
            },
            &MeleeDefender {
                p_def: human_p_def,
                evasion: human_evasion,
                shield_p_def: human_shield_p_def,
                shield_rate: human_shield_rate,
                dex: human_dex,
                max_hp: human_max_hp,
                reflect_pct: reflect_dam_for_entity(state, human_u32, wall_now),
            },
            pos_ctx,
            bz - hz,
            facing,
            modifier,
            &mut state.npc_world.rng,
        );
        let atk_pkt = encode_attack(
            bot_id as i32,
            human_id as i32,
            outcome.damage,
            outcome.flags,
            f64_to_i32(bx),
            f64_to_i32(by),
            f64_to_i32(bz),
            &[],
        );
        broadcast_bot_packet_in_state(state, bot_id, &atk_pkt, outbound);
        if outcome.landed {
            if outcome.damage > 0 {
                apply_damage_with_stats_flags(
                    world_data,
                    store,
                    state,
                    bot_u32,
                    human_u32,
                    outcome.damage,
                    wall_now,
                    outcome.critical,
                    false,
                    outbound,
                );
            }
            if outcome.reflected > 0
                && state
                    .hot_world
                    .get_entity(bot_u32)
                    .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
            {
                apply_damage_with_stats_flags(
                    world_data,
                    store,
                    state,
                    human_u32,
                    bot_u32,
                    outcome.reflected,
                    wall_now,
                    false,
                    false,
                    outbound,
                );
            }
        }
        let cycle_ms = timing.cycle_ms.round().max(1.0) as u64;
        if let Some(hvb) = state.sim.living.cold_olympiad.hvb_matches.get_mut(&match_id) {
            hvb.next_action_ms = now_ms.saturating_add(cycle_ms);
        }
    }
}

fn reconcile_cold_queue_flags(
    cold: &mut ColdOlympiadState,
    by_class: &BTreeMap<i32, Vec<i64>>,
    total_eligible: usize,
) {
    if total_eligible < 2 {
        cold.non_classed_matching_active = false;
    }
    cold.classed_matching_active
        .retain(|cid| by_class.get(cid).is_some_and(|v| v.len() >= 2));
}

fn shuffle_ids(ids: &mut [i64], rng: &mut impl ColdRng) {
    for i in (1..ids.len()).rev() {
        let j = ((rng.next_f64() * (i + 1) as f64).floor() as usize).min(i);
        ids.swap(i, j);
    }
}

fn pop_classed_cold_pair(
    by_class: &mut BTreeMap<i32, Vec<i64>>,
    active_classes: &mut HashSet<i32>,
    min_participants: usize,
    nobles_map: &HashMap<i64, OlympiadNobleRow>,
    rng: &mut impl ColdRng,
) -> Option<(i64, i64, i32)> {
    // Prefer ready classes whose least-played bot has the fewest completed matches,
    // breaking ties randomly so higher class IDs never starve behind lower ones.
    let mut best_done = i64::MAX;
    let mut best_classes: Vec<i32> = Vec::new();
    for (&cid, ids) in by_class.iter() {
        let is_active = active_classes.contains(&cid);
        if !olympiad_queue_can_start(ids.len(), is_active, min_participants) {
            continue;
        }
        let min_done = ids
            .first()
            .and_then(|id| nobles_map.get(id))
            .map_or(0, |r| r.competitions_done);
        if min_done < best_done {
            best_done = min_done;
            best_classes.clear();
            best_classes.push(cid);
        } else if min_done == best_done {
            best_classes.push(cid);
        }
    }
    if best_classes.is_empty() {
        return None;
    }
    let pick_idx = ((rng.next_f64() * best_classes.len() as f64).floor() as usize)
        .min(best_classes.len() - 1);
    let picked_class = best_classes[pick_idx];
    let ids = by_class.get_mut(&picked_class)?;
    let a = ids.remove(0);
    let b = ids.remove(0);
    active_classes.insert(picked_class);
    if ids.len() < 2 {
        active_classes.remove(&picked_class);
    }
    Some((a, b, picked_class))
}

fn pop_non_classed_cold_pair(
    non_classed: &mut Vec<i64>,
    by_class: &mut BTreeMap<i32, Vec<i64>>,
    bot_class_by_id: &HashMap<i64, i32>,
    active_flag: &mut bool,
    min_participants: usize,
) -> Option<(i64, i64)> {
    if !olympiad_queue_can_start(non_classed.len(), *active_flag, min_participants) {
        return None;
    }
    *active_flag = true;
    let a = non_classed.remove(0);
    let b = non_classed.remove(0);
    for id in [a, b] {
        if let Some(&cid) = bot_class_by_id.get(&id) {
            if let Some(vec) = by_class.get_mut(&cid) {
                vec.retain(|&v| v != id);
            }
        }
    }
    if non_classed.len() < 2 {
        *active_flag = false;
    }
    Some((a, b))
}

fn remove_from_non_classed(non_classed: &mut Vec<i64>, a: i64, b: i64) {
    non_classed.retain(|&v| v != a && v != b);
}

/// Drains and settles all in-flight cold bot-vs-bot matches as draws (`winner_id = None`)
/// right before `olympiad::settle_olympiad_cycle` resets the season, matching live
/// match cycle-boundary behavior and preventing stale-cycle writes after reset.
pub(super) fn drain_cold_matches_for_cycle_rollover(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    epoch_now_ms: i64,
) -> usize {
    let active = std::mem::take(&mut state.sim.living.cold_olympiad.active_matches);
    state.sim.living.cold_olympiad.non_classed_matching_active = false;
    state.sim.living.cold_olympiad.classed_matching_active.clear();
    if active.is_empty() {
        return 0;
    }
    let Some(current_cycle) = load_current_cycle(store) else {
        eprintln!(
            "[cold-olympiad] unable to read current cycle while draining {} match(es)",
            active.len()
        );
        return 0;
    };
    let divisor = state.sim.olympiad.divisor;
    let mut settled = 0usize;
    for m in active {
        if m.cycle != current_cycle {
            continue;
        }
        let (_, res) = olympiad::settle_match_record_atomic(
            store,
            m.cycle,
            m.fight_type,
            m.char_a_id,
            m.char_b_id,
            None,
            divisor,
            m.started_epoch_ms,
            epoch_now_ms,
        );
        match res {
            Ok(_) => settled = settled.saturating_add(1),
            Err(err) => eprintln!(
                "[cold-olympiad] cycle drain settlement failed (match_id={}, a={}, b={}): {err}",
                m.id, m.char_a_id, m.char_b_id
            ),
        }
    }
    settled
}

/// Advances autonomous cold-bot Noblesse grants, standby Hero activation at the
/// Monument of Heroes, and unspectated cold bot-vs-bot Olympiad matches.
///
/// The caller should invoke `living.flush_persist_barrier()` before entering this
/// function when `bot_population.enabled` or active cold matches exist to drain
/// already-enqueued async batches (dirty in-memory level/class changes between
/// periodic 15s persist ticks are synced explicitly before cycle rollover in
/// `bots::drain_cold_olympiad_before_cycle_settlement`).
pub(super) fn tick_cold_olympiad(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    epoch_now_ms: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> ColdOlympiadSummary {
    let mut summary = ColdOlympiadSummary::default();

    if !state.sim.config.bot_population.enabled {
        let aborted = std::mem::take(&mut state.sim.living.cold_olympiad.active_matches);
        state.sim.living.cold_olympiad.non_classed_matching_active = false;
        state.sim.living.cold_olympiad.classed_matching_active.clear();
        summary.matches_aborted = aborted.len();
        return summary;
    }

    // Step 1: validate active cold matches, abort any whose bot became hot, online,
    // dead, joined a human party, entered live Olympiad, or crossed a cycle change,
    // and settle elapsed matches through the real atomic transaction.
    let Some(current_cycle) = load_current_cycle(store) else {
        eprintln!("[cold-olympiad] failed to query current Olympiad cycle");
        return summary;
    };
    let divisor = state.sim.olympiad.divisor;
    let active_in = std::mem::take(&mut state.sim.living.cold_olympiad.active_matches);
    let mut remaining = Vec::with_capacity(active_in.len());
    let mut finished = Vec::new();
    for m in active_in {
        if m.cycle != current_cycle || m.char_a_id == m.char_b_id {
            summary.matches_aborted = summary.matches_aborted.saturating_add(1);
            continue;
        }
        let a_ok = state
            .sim
            .living
            .by_id
            .get(&m.char_a_id)
            .and_then(|&i| state.sim.living.bots.get(i))
            .is_some_and(|b| is_cold_bot_olympiad_base_eligible(state, b));
        let b_ok = state
            .sim
            .living
            .by_id
            .get(&m.char_b_id)
            .and_then(|&i| state.sim.living.bots.get(i))
            .is_some_and(|b| is_cold_bot_olympiad_base_eligible(state, b));
        if !a_ok || !b_ok {
            summary.matches_aborted = summary.matches_aborted.saturating_add(1);
            continue;
        }
        if epoch_now_ms >= m.finish_at_ms {
            finished.push(m);
        } else {
            remaining.push(m);
        }
    }
    state.sim.living.cold_olympiad.active_matches = remaining;

    for m in finished {
        let winner = winner_from_damage(&m);
        let (passes, res) = olympiad::settle_match_record_atomic(
            store,
            m.cycle,
            m.fight_type,
            m.char_a_id,
            m.char_b_id,
            winner,
            divisor,
            m.started_epoch_ms,
            epoch_now_ms,
        );
        match res {
            Ok(_) => {
                summary.matches_settled = summary.matches_settled.saturating_add(1);
                if passes > 0 {
                    summary.gate_passes_awarded = summary.gate_passes_awarded.saturating_add(passes);
                }
            }
            Err(err) => {
                eprintln!(
                    "[cold-olympiad] failed to settle cold match (id={}, a={}, b={}, winner={winner:?}): {err}",
                    m.id, m.char_a_id, m.char_b_id
                );
                summary.matches_aborted = summary.matches_aborted.saturating_add(1);
            }
        }
    }

    // Step 2: grant Noblesse to a bounded batch of eligible Lv75+ 3rd-class cold bots
    // via `olympiad::grant_noblesse_for_char_if_eligible` (never bypassing
    // `WorldStore::grant_noblesse_atomic`, skills, or Tiara persistence).
    let bot_count = state.sim.living.bots.len();
    if bot_count > 0 {
        let Some(nobles_snapshot) = load_nobles_map(store) else {
            eprintln!("[cold-olympiad] failed to list olympiad_nobles for Noblesse grants");
            return summary;
        };
        let start = state.sim.living.cold_olympiad.noblesse_cursor % bot_count;
        let mut scanned = 0usize;
        let mut to_grant: Vec<(i64, i32, String, i64)> = Vec::new();
        while scanned < bot_count && to_grant.len() < COLD_OLYMPIAD_MAX_NOBLESSE_PER_REVIEW {
            let idx = (start + scanned) % bot_count;
            scanned += 1;
            let bot = &state.sim.living.bots[idx];
            if nobles_snapshot.get(&bot.id).is_some_and(|r| r.is_noblesse) {
                continue;
            }
            if !is_cold_bot_noblesse_eligible(state, bot) {
                continue;
            }
            let Ok(class_id) = i32::try_from(bot.class_id) else {
                continue;
            };
            // Autonomous cold progression satisfies the Noblesse path gate once
            // Lv75+ and 3rd-class are verified above; real persistence rules still
            // execute inside `grant_noblesse_for_char_if_eligible`.
            to_grant.push((bot.id, class_id, bot.name.clone(), i64::from(bot.level)));
        }
        state.sim.living.cold_olympiad.noblesse_cursor = (start + scanned) % bot_count;

        for (char_id, class_id, char_name, level) in to_grant {
            match olympiad::grant_noblesse_for_char_if_eligible(
                world_data,
                store,
                state,
                char_id,
                class_id,
                &char_name,
                level,
                true,
                outbound,
            ) {
                Ok((true, true)) => {
                    summary.noblesse_granted = summary.noblesse_granted.saturating_add(1);
                }
                Ok(_) => {}
                Err(err) => {
                    eprintln!(
                        "[cold-olympiad] Noblesse grant failed for bot char_id={char_id}: {err}"
                    );
                }
            }
        }
    }

    // Step 3: activate standby bot Heroes at the Monument of Heroes via the real
    // `olympiad::activate_hero_for_char` path (never touching human Heroes).
    let standby_bot_heroes: Vec<i64> = match store.lock() {
        Ok(st) => match st.list_heroes() {
            Ok(heroes) => heroes
                .into_iter()
                .filter(|h| h.stand_by && !h.abilities_active)
                .filter(|h| {
                    state
                        .sim
                        .living
                        .by_id
                        .get(&h.char_id)
                        .and_then(|&i| state.sim.living.bots.get(i))
                        .is_some_and(|b| is_cold_bot_olympiad_base_eligible(state, b))
                })
                .map(|h| h.char_id)
                .collect(),
            Err(err) => {
                eprintln!("[cold-olympiad] failed to list heroes for standby activation: {err}");
                Vec::new()
            }
        },
        Err(_) => {
            eprintln!("[cold-olympiad] store lock poisoned while listing standby heroes");
            Vec::new()
        }
    };
    for bot_hero_id in standby_bot_heroes {
        match olympiad::activate_hero_for_char(store, state, bot_hero_id, epoch_now_ms) {
            Ok(row) if row.abilities_active => {
                summary.heroes_activated = summary.heroes_activated.saturating_add(1);
            }
            Ok(_) => {}
            Err(err) => {
                eprintln!(
                    "[cold-olympiad] standby Hero activation failed for bot char_id={bot_hero_id}: {err}"
                );
            }
        }
    }

    // Step 4: start new unspectated cold bot-vs-bot matches while the canonical
    // Olympiad competition window is open.
    if !olympiad::is_window_open(state) {
        state.sim.living.cold_olympiad.non_classed_matching_active = false;
        state.sim.living.cold_olympiad.classed_matching_active.clear();
        return summary;
    }
    if state.sim.living.cold_olympiad.active_matches.len() >= COLD_OLYMPIAD_MAX_CONCURRENT_MATCHES {
        return summary;
    }
    let Some(nobles_map) = load_nobles_map(store) else {
        eprintln!("[cold-olympiad] failed to list olympiad_nobles for cold matchmaking");
        return summary;
    };

    let busy_cold = active_match_participants(&state.sim.living.cold_olympiad.active_matches);
    let busy_hvb = active_hvb_bot_ids(state);
    let mut eligible_ids: Vec<i64> = Vec::new();
    let mut bot_class_by_id: HashMap<i64, i32> = HashMap::new();
    for bot in &state.sim.living.bots {
        if busy_cold.contains(&bot.id)
            || busy_hvb.contains(&bot.id)
            || !is_cold_bot_olympiad_base_eligible(state, bot)
        {
            continue;
        }
        let Some(row) = nobles_map.get(&bot.id) else {
            continue;
        };
        let Ok(class_id) = i32::try_from(bot.class_id) else {
            continue;
        };
        if !olympiad::is_entry_row_eligible(state, bot.id, bot.level, class_id, row) {
            continue;
        }
        eligible_ids.push(bot.id);
        bot_class_by_id.insert(bot.id, class_id);
    }
    eligible_ids.sort_unstable();
    let pair_seq = state.sim.living.cold_olympiad.rng_seq;
    if eligible_ids.len() >= 2 {
        state.sim.living.cold_olympiad.rng_seq = pair_seq.wrapping_add(1);
    }
    let mut pair_rng = FastRng::from_seed(mix_seed(
        current_cycle as u64,
        pair_seq,
        epoch_now_ms as u64,
        eligible_ids.len() as u64,
    ));
    shuffle_ids(&mut eligible_ids, &mut pair_rng);
    // Stable sort keeps the shuffled tiebreak order among bots with equal match
    // counts while prioritizing least-played bots so tail IDs never starve.
    eligible_ids.sort_by_key(|id| nobles_map.get(id).map_or(0, |r| r.competitions_done));

    let mut by_class: BTreeMap<i32, Vec<i64>> = BTreeMap::new();
    for &id in &eligible_ids {
        by_class.entry(bot_class_by_id[&id]).or_default().push(id);
    }
    let mut non_classed = eligible_ids;
    reconcile_cold_queue_flags(
        &mut state.sim.living.cold_olympiad,
        &by_class,
        non_classed.len(),
    );

    let min_p = state.sim.config.olympiad.min_participants.max(2);
    let match_seconds = state.sim.config.olympiad.match_seconds;
    let mut active_nc = state
        .sim
        .living
        .cold_olympiad
        .active_matches
        .iter()
        .filter(|m| m.fight_type == "non_classed")
        .count();
    let mut active_c = state
        .sim
        .living
        .cold_olympiad
        .active_matches
        .iter()
        .filter(|m| m.fight_type == "classed")
        .count();

    while state.sim.living.cold_olympiad.active_matches.len()
        < COLD_OLYMPIAD_MAX_CONCURRENT_MATCHES
    {
        let picked: Option<(&'static str, i64, i64)> = if active_c <= active_nc
            && active_c < OLYMPIAD_CLASSED_PRIORITY_CAP
        {
            if let Some((a, b, _)) = pop_classed_cold_pair(
                &mut by_class,
                &mut state.sim.living.cold_olympiad.classed_matching_active,
                min_p,
                &nobles_map,
                &mut pair_rng,
            ) {
                remove_from_non_classed(&mut non_classed, a, b);
                Some(("classed", a, b))
            } else if active_nc < OLYMPIAD_NON_CLASSED_PRIORITY_CAP {
                pop_non_classed_cold_pair(
                    &mut non_classed,
                    &mut by_class,
                    &bot_class_by_id,
                    &mut state.sim.living.cold_olympiad.non_classed_matching_active,
                    min_p,
                )
                .map(|(a, b)| ("non_classed", a, b))
            } else {
                None
            }
        } else if active_nc < OLYMPIAD_NON_CLASSED_PRIORITY_CAP {
            if let Some((a, b)) = pop_non_classed_cold_pair(
                &mut non_classed,
                &mut by_class,
                &bot_class_by_id,
                &mut state.sim.living.cold_olympiad.non_classed_matching_active,
                min_p,
            ) {
                Some(("non_classed", a, b))
            } else if active_c < OLYMPIAD_CLASSED_PRIORITY_CAP {
                pop_classed_cold_pair(
                    &mut by_class,
                    &mut state.sim.living.cold_olympiad.classed_matching_active,
                    min_p,
                    &nobles_map,
                    &mut pair_rng,
                )
                .map(|(a, b, _)| {
                    remove_from_non_classed(&mut non_classed, a, b);
                    ("classed", a, b)
                })
            } else {
                None
            }
        } else if let Some((a, b, _)) = pop_classed_cold_pair(
            &mut by_class,
            &mut state.sim.living.cold_olympiad.classed_matching_active,
            min_p,
            &nobles_map,
            &mut pair_rng,
        ) {
            remove_from_non_classed(&mut non_classed, a, b);
            Some(("classed", a, b))
        } else {
            pop_non_classed_cold_pair(
                &mut non_classed,
                &mut by_class,
                &bot_class_by_id,
                &mut state.sim.living.cold_olympiad.non_classed_matching_active,
                min_p,
            )
            .map(|(a, b)| ("non_classed", a, b))
        };

        let Some((fight_type, char_a_id, char_b_id)) = picked else {
            break;
        };
        if char_a_id == char_b_id {
            continue;
        }
        let (Some(&idx_a), Some(&idx_b)) = (
            state.sim.living.by_id.get(&char_a_id),
            state.sim.living.by_id.get(&char_b_id),
        ) else {
            continue;
        };
        let match_id = state.sim.living.cold_olympiad.next_match_id;
        state.sim.living.cold_olympiad.next_match_id = match_id.saturating_add(1);
        let seq = state.sim.living.cold_olympiad.rng_seq;
        state.sim.living.cold_olympiad.rng_seq = seq.wrapping_add(1);
        let seed = mix_seed(
            current_cycle as u64,
            match_id,
            (char_a_id as u64) ^ (char_b_id as u64).rotate_left(19),
            (epoch_now_ms as u64) ^ seq,
        );
        let mut rng = FastRng::from_seed(seed);
        let (damage_a, damage_b, duration_ms) = simulate_match_damage_and_duration(
            &state.sim.living.bots[idx_a],
            &state.sim.living.bots[idx_b],
            match_seconds,
            &mut rng,
        );
        state
            .sim
            .living
            .cold_olympiad
            .active_matches
            .push(ColdOlympiadMatch {
                id: match_id,
                cycle: current_cycle,
                fight_type,
                char_a_id,
                char_b_id,
                started_epoch_ms: epoch_now_ms,
                finish_at_ms: epoch_now_ms.saturating_add(duration_ms),
                damage_a,
                damage_b,
            });
        if fight_type == "classed" {
            active_c = active_c.saturating_add(1);
        } else {
            active_nc = active_nc.saturating_add(1);
        }
        summary.matches_started = summary.matches_started.saturating_add(1);
    }
    reconcile_cold_queue_flags(
        &mut state.sim.living.cold_olympiad,
        &by_class,
        non_classed.len(),
    );

    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Condvar;

    use l2_c4_protocol::PacketReader;
    use l2_hot_world_core::{EntitySpec, HotWorldEngine, MultiRateClock, FLAG_ALIVE};
    use l2_siege_core::olympiad::{
        olympiad_point_transfer, GRAND_OLYMPIAD_MANAGER_NPC_ID, MONUMENT_OF_HEROES_NPC_ID,
        NOBLESSE_GATE_PASS_ITEM_ID, NOBLESSE_SKILL_IDS, NOBLESSE_TIARA_ITEM_ID,
        OLYMPIAD_INITIAL_POINTS, OLYMPIAD_NON_CLASSED_WIN_GATE_PASSES,
    };
    use l2_sim_clock::{SimClock, WallClock};
    use l2_spatial_core::SpatialGrid2D;

    use crate::game_server::bots::bot_visibility::{bot_char_info_packet, sync_visible_bots};
    use crate::game_server::npc_world::{NpcInstance, NpcWorld};
    use crate::game_server::packets::{build_user_info_and_view_with_context, PlayerStatContext};
    use crate::game_server::{
        ActiveNpcTalk, ConnPhase, ConnSession, GameRuntime, GameServerOptions, GroundItemWorld,
        SessionAdmissionBook, WorldSim, DEFAULT_SPATIAL_CELL_SIZE,
    };
    use crate::persistence::{BotLifeRow, NewCharacterSpec};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    struct LocalTempDir {
        path: std::path::PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2solo_cold_olympiad_{tag}_{}_{seq}",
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

    fn setup_runtime(tag: &str) -> (LocalTempDir, GameRuntime, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new(tag);
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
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
            geodata: crate::game_server::geodata::NativeGeodata::new(std::path::PathBuf::new()),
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
        world.sim.config.bot_population.enabled = true;
        world.sim.olympiad.window_minute_override = Some(20 * 60); // 20:00 (open)

        let mon_tpl = Arc::clone(
            world_data
                .npc_templates
                .get(&MONUMENT_OF_HEROES_NPC_ID)
                .expect("Monument of Heroes 8690"),
        );
        let mon_obj = world.npc_world.allocate_id();
        let _ = world.hot_world.upsert_entity(EntitySpec {
            entity_id: mon_obj,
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
            x: 147_408.0,
            y: -55_232.0,
            z: -2_728.0,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        world.aoi_grid.upsert(mon_obj, 147_408.0, -55_232.0);
        world.npc_world.npcs.insert(
            mon_obj,
            NpcInstance {
                id: mon_obj,
                template: mon_tpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 147_408,
                home_y: -55_232,
                home_z: -2_728,
            },
        );
        // Ensure Grand Olympiad Manager exists in template data.
        assert!(world_data
            .npc_templates
            .contains_key(&GRAND_OLYMPIAD_MANAGER_NPC_ID));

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
        (temp, runtime, mon_obj)
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_bot(
        runtime: &GameRuntime,
        state: &mut WorldState,
        account: &str,
        name: &str,
        level: i32,
        class_id: u32,
        role: &str,
        phase: &str,
        loc: (i32, i32, i32),
    ) -> i64 {
        let ch = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account(account, "test").unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: account.to_string(),
                    name: name.to_string(),
                    class_id: class_id as i32,
                    race: 0,
                    sex: 0,
                    hair: 0,
                    hair_color: 0,
                    face: 0,
                    level,
                    hp: 3000.0,
                    max_hp: 3000.0,
                    mp: 1200.0,
                    max_mp: 1200.0,
                    cp: 1200.0,
                    max_cp: 1200.0,
                    loc_x: loc.0,
                    loc_y: loc.1,
                    loc_z: loc.2,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .expect("create bot char");
            st.upsert_bot_life_states(&[BotLifeRow {
                character_id: ch.id,
                account_name: account.to_string(),
                character_name: name.to_string(),
                class_id: class_id as i32,
                level,
                exp: 0,
                sp: 0,
                adena: 0,
                pvp: 0,
                home_region: Some("Giran".to_string()),
                current_region: Some("Giran".to_string()),
                spot_id: None,
                activity: "hunting".to_string(),
                phase: phase.to_string(),
                loc_x: loc.0,
                loc_y: loc.1,
                loc_z: loc.2,
                hp: 3000.0,
                max_hp: 3000.0,
                mp: 1200.0,
                max_mp: 1200.0,
                party_id: None,
                activity_started_at: Some(1),
                next_resolve_at: Some(1),
                last_resolved_at: Some(1),
                stats_json: "{}".to_string(),
                updated_at: 1,
            }])
            .unwrap();
            ch
        };
        let bot = BotState {
            id: ch.id,
            account: account.to_string(),
            name: name.to_string(),
            class_id,
            race: 0,
            sex: 0,
            level,
            exp: 0,
            sp: 0,
            adena: 0,
            hp: 3000.0,
            max_hp: 3000.0,
            mp: 1200.0,
            max_mp: 1200.0,
            home_region: "Giran".to_string(),
            current_region: "Giran".to_string(),
            spot_id: String::new(),
            spot_x: loc.0,
            spot_y: loc.1,
            spot_z: loc.2,
            mob_id: 0,
            mob_name: String::new(),
            mob_level: 76.0,
            mob_exp: 0.0,
            mob_sp: 0.0,
            mob_max_hp: 1.0,
            activity: "hunting".to_string(),
            phase: phase.to_string(),
            role: role.to_string(),
            loc_x: loc.0,
            loc_y: loc.1,
            loc_z: loc.2,
            target_x: loc.0,
            target_y: loc.1,
            target_z: loc.2,
            kill_progress: 0.0,
            next_resolve_ms: 0,
            last_resolved_ms: 0,
            activity_started_ms: 0,
            clan_id: 0,
            karma: 0,
            party_id: None,
            dead: false,
            respawn_at_ms: 0,
            kills: 0,
            deaths: 0,
            town: "Giran".to_string(),
            merchant_title: None,
            market_stock: None,
            market_revision: 1,
            move_started_ms: 0,
            move_ends_ms: 0,
            move_from: loc,
            move_progress_sample_ms: 0,
            move_progress_loc: loc,
            move_stalled_samples: 0,
            observing_raid: None,
            route: Vec::new(),
            next_ambient_move_ms: 0,
            needs_geo_snap: false,
            geo_snap_epoch: 0,
            extra_stats: serde_json::Map::new(),
            afk_shop: None,
            afk_shop_backoff_until_ms: 0,
            ..super::super::living_world::tests::cold_progress_bot(1, 1., 1., 1.)
        };
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(ch.id, idx);
        state.sim.living.bots.push(bot);
        ch.id
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_human(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        account: &str,
        name: &str,
        level: i32,
        class_id: i32,
        loc: (i32, i32, i32),
    ) -> i64 {
        let ch = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account(account, "test").unwrap();
            st.create_character(NewCharacterSpec {
                username: account.to_string(),
                name: name.to_string(),
                class_id,
                race: 0,
                sex: 0,
                hair: 0,
                hair_color: 0,
                face: 0,
                level,
                hp: 3000.0,
                max_hp: 3000.0,
                mp: 1200.0,
                max_mp: 1200.0,
                cp: 1200.0,
                max_cp: 1200.0,
                loc_x: loc.0,
                loc_y: loc.1,
                loc_z: loc.2,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .expect("create human char")
        };
        let entity_id = ch.id as u32;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id,
            flags: FLAG_ALIVE,
            hp: 3000.0,
            max_hp: 3000.0,
            mp: 1200.0,
            max_mp: 1200.0,
            cp: 1200.0,
            max_cp: 1200.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: loc.0 as f32,
            y: loc.1 as f32,
            z: loc.2 as f32,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state
            .aoi_grid
            .upsert(entity_id, f64::from(loc.0), f64::from(loc.1));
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
            now_ms: l2_sim_clock::SimClock::now_ms(&state.wall_clock),
            pvp_flag: 0,
            siege_relation: 0,
            is_noble: olympiad::is_noblesse(state, ch.id),
            is_hero: olympiad::is_active_hero(state, ch.id),
            is_night: state.npc_world.last_is_night,
            mount_npc_id: 0,
            cubics: &[],
        };
        let (_, view, _, _, _) =
            build_user_info_and_view_with_context(&ch, &runtime.world_data, &ctx);
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some(account.to_string());
        session.actor = Some(view);
        state.sessions.insert(conn_id, session);
        state.char_to_conn.insert(ch.id, conn_id);
        ch.id
    }

    fn decode_char_info_noble_hero(body: &[u8]) -> (u8, u8) {
        assert_eq!(body[0], 0x03, "expected CharInfo (0x03)");
        let mut r = PacketReader::new(body);
        for _ in 0..5 {
            let _ = r.read_d().unwrap(); // x, y, z, boat_id, actor_id
        }
        let _name = r.read_s().unwrap();
        for _ in 0..28 {
            let _ = r.read_d().unwrap(); // race..walk
        }
        for _ in 0..4 {
            let _ = r.read_f().unwrap(); // move_mult, atk_spd_mult, radius, size
        }
        for _ in 0..3 {
            let _ = r.read_d().unwrap(); // hair, hair_color, face
        }
        let _title = r.read_s().unwrap();
        for _ in 0..5 {
            let _ = r.read_d().unwrap(); // clan, crest, ally, ally_crest, 0
        }
        for _ in 0..7 {
            let _ = r.read_c().unwrap(); // standing..private_store_type
        }
        let cubic_count = r.read_h().unwrap().max(0) as usize;
        for _ in 0..cubic_count {
            let _ = r.read_h().unwrap();
        }
        let _party_match = r.read_c().unwrap();
        let _abnormal = r.read_d().unwrap();
        let _swim = r.read_c().unwrap();
        let _eval = r.read_h().unwrap();
        let _mount = r.read_d().unwrap();
        let _class = r.read_d().unwrap();
        let _zero = r.read_d().unwrap();
        let _enchant = r.read_c().unwrap();
        let _team = r.read_c().unwrap();
        let _large_crest = r.read_d().unwrap();
        let noble = r.read_c().unwrap();
        let hero = r.read_c().unwrap();
        assert_eq!(r.read_c().unwrap(), 0, "fishing byte");
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 0x00ff_ffff, "CharInfo name_color sentinel");
        (noble, hero)
    }

    fn extract_ex_hero_list_names(outbound: &[OutboundCmd], conn_id: u64) -> Vec<(String, i32, i32)> {
        let body = outbound
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(cid, f) if *cid == conn_id => l2_c4_protocol::unframe_body(f)
                    .ok()
                    .filter(|b| {
                        b.len() >= 3 && b[0] == 0xfe && u16::from_le_bytes([b[1], b[2]]) == 0x0023
                    })
                    .map(|b| b.to_vec()),
                _ => None,
            })
            .expect("ExHeroList (0xfe:0x0023)");
        let mut r = PacketReader::new(&body);
        assert_eq!(r.read_h().unwrap(), 0x0023);
        let count = r.read_d().unwrap();
        let mut out = Vec::new();
        for _ in 0..count {
            let name = r.read_s().unwrap();
            let class_id = r.read_d().unwrap();
            let _clan = r.read_s().unwrap();
            let _crest = r.read_d().unwrap();
            let _ally = r.read_s().unwrap();
            let _ally_crest = r.read_d().unwrap();
            let wins = r.read_d().unwrap();
            out.push((name, class_id, wins));
        }
        out
    }

    #[test]
    fn noblesse_gating_rejects_underlevel_non_third_hot_human_party_and_persists_eligible_bot() {
        let (_tmp, runtime, _) = setup_runtime("noblesse_gate");
        let mut state = runtime.state.lock().unwrap();
        let loc = (147_408, -55_232, -2_728);
        let b_lv74 = seed_bot(&runtime, &mut state, "b1", "BotLv74", 74, 88, "fighter", "cold", loc);
        let b_2nd = seed_bot(&runtime, &mut state, "b2", "Bot2nd", 75, 2, "fighter", "cold", loc);
        let b_hot = seed_bot(&runtime, &mut state, "b3", "BotHot", 75, 88, "fighter", "hot", loc);
        let b_hparty =
            seed_bot(&runtime, &mut state, "b4", "BotHParty", 75, 88, "fighter", "cold", loc);
        let b_ok = seed_bot(&runtime, &mut state, "b5", "BotOk", 75, 88, "fighter", "cold", loc);
        let b_no_quest =
            seed_bot(&runtime, &mut state, "b6", "BotNoQ", 75, 88, "fighter", "cold", loc);
        let human = seed_human(&runtime, &mut state, 1, "h1", "HumanOne", 75, 88, loc);
        state
            .sim
            .parties
            .insert_test_party(human, 0, &[(human, "HumanOne"), (b_hparty, "BotHParty")]);

        // Direct path_quest_done = false check on grant_noblesse_for_char_if_eligible.
        let mut out = Vec::new();
        let (elig, granted) = olympiad::grant_noblesse_for_char_if_eligible(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            b_no_quest,
            88,
            "BotNoQ",
            75,
            false,
            &mut out,
        )
        .unwrap();
        assert_eq!((elig, granted), (false, false));
        assert!(out.is_empty());

        // Remove b_no_quest from cold eligibility for the review pass so we isolate b_ok.
        if let Some(&idx) = state.sim.living.by_id.get(&b_no_quest) {
            state.sim.living.bots[idx].dead = true;
        }

        let summary = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, 1_000, &mut out);
        assert_eq!(summary.noblesse_granted, 1);
        assert!(out.is_empty(), "cold Noblesse grant must emit zero TCP packets");

        let st = runtime.store.lock().unwrap();
        assert!(st.olympiad_noble(b_lv74).unwrap().is_none(), "Lv74 3rd-class must be rejected");
        assert!(st.olympiad_noble(b_2nd).unwrap().is_none(), "Lv75 2nd-class must be rejected");
        assert!(st.olympiad_noble(b_hot).unwrap().is_none(), "hot bot must be skipped");
        assert!(st.olympiad_noble(b_hparty).unwrap().is_none(), "bot in human party must be skipped");
        assert!(st.olympiad_noble(b_no_quest).unwrap().is_none(), "dead/no-quest bot must be skipped");
        assert!(st.olympiad_noble(human).unwrap().is_none(), "human must never be touched by cold_olympiad");

        let ok_row = st.olympiad_noble(b_ok).unwrap().expect("eligible bot noble row");
        assert!(ok_row.is_noblesse);
        assert_eq!(ok_row.olympiad_points, OLYMPIAD_INITIAL_POINTS);
        assert_eq!(st.skills_for_character(b_ok).len(), NOBLESSE_SKILL_IDS.len());
        assert!(st
            .character_by_id(b_ok)
            .unwrap()
            .items
            .iter()
            .any(|i| i.self_id == NOBLESSE_TIARA_ITEM_ID as u32));
        assert!(olympiad::is_noblesse(&state, b_ok));
        assert!(!olympiad::is_noblesse(&state, b_lv74));
        assert!(!olympiad::is_noblesse(&state, b_2nd));
        assert!(!olympiad::is_noblesse(&state, b_hot));
        assert!(!olympiad::is_noblesse(&state, b_hparty));
        assert!(!olympiad::is_noblesse(&state, human));
        drop(st);

        // Idempotence on second pass.
        let summary2 = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, 2_000, &mut out);
        assert_eq!(summary2.noblesse_granted, 0);
        assert_eq!(
            runtime.store.lock().unwrap().skills_for_character(b_ok).len(),
            NOBLESSE_SKILL_IDS.len()
        );
    }

    #[test]
    fn cold_matches_conserve_points_persist_fights_and_award_non_classed_gate_passes() {
        let (_tmp, runtime, _) = setup_runtime("match_conservation");
        let mut state = runtime.state.lock().unwrap();
        let loc = (83_400, 147_943, -3_404);
        let mut out = Vec::new();
        // 5 distinct 3rd-class cold Lv76 bots -> forces non_classed matches (no class has >= 5).
        let nc_bots = [
            seed_bot(&runtime, &mut state, "nc1", "BotNC1", 76, 88, "fighter", "cold", loc),
            seed_bot(&runtime, &mut state, "nc2", "BotNC2", 76, 89, "fighter", "cold", loc),
            seed_bot(&runtime, &mut state, "nc3", "BotNC3", 76, 90, "tank", "cold", loc),
            seed_bot(&runtime, &mut state, "nc4", "BotNC4", 76, 91, "dagger", "cold", loc),
            seed_bot(&runtime, &mut state, "nc5", "BotNC5", 76, 92, "archer", "cold", loc),
        ];
        // Excluded bots: Lv75 noble, 0-point noble, hot bot, human-party bot, online human.
        let b_lv75 = seed_bot(&runtime, &mut state, "ex1", "BotLv75", 75, 88, "fighter", "cold", loc);
        let b_zero = seed_bot(&runtime, &mut state, "ex2", "BotZero", 76, 94, "mage", "cold", loc);
        let b_hot = seed_bot(&runtime, &mut state, "ex3", "BotHot", 76, 88, "fighter", "hot", loc);
        let b_hp = seed_bot(&runtime, &mut state, "ex4", "BotHP", 76, 88, "fighter", "cold", loc);
        let human = seed_human(&runtime, &mut state, 1, "h1", "HumanStay", 76, 88, loc);
        state
            .sim
            .parties
            .insert_test_party(human, 0, &[(human, "HumanStay"), (b_hp, "BotHP")]);
        // Pre-grant 0-point noble by legitimately losing? Easier: seed noble via real grant,
        // then test closed window first.
        olympiad::grant_noblesse_for_char_if_eligible(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            b_zero,
            94,
            "BotZero",
            76,
            true,
            &mut out,
        )
        .unwrap();
        // Settle real cycle boundary right away? Wait — that resets points to 0 for everyone!
        olympiad::settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        )
        .unwrap();
        assert_eq!(
            runtime.store.lock().unwrap().olympiad_noble(b_zero).unwrap().unwrap().olympiad_points,
            0
        );
        // Online human gets Noblesse via real player helper; must never be pulled into cold matches.
        olympiad::grant_noblesse_if_eligible(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            76,
            true,
            &mut out,
        )
        .unwrap();
        out.clear();

        // Closed window (19:59): Noblesse grants still happen, 0 matches start!
        state.sim.olympiad.window_minute_override = Some(19 * 60 + 59);
        let s_closed = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, &mut out);
        assert_eq!(s_closed.noblesse_granted, 6, "5 Lv76 + 1 Lv75 cold bots become Noblesse");
        assert_eq!(s_closed.matches_started, 0, "closed window must start 0 matches");
        assert!(out.is_empty());

        let pts_before: HashMap<i64, i64> = runtime
            .store
            .lock()
            .unwrap()
            .list_olympiad_nobles()
            .unwrap()
            .into_iter()
            .map(|r| (r.char_id, r.olympiad_points))
            .collect();
        let total_before: i64 = nc_bots.iter().map(|id| pts_before[id]).sum();

        // Open window (20:00): matches start strictly among the 5 eligible Lv76 >0-pt bots.
        state.sim.olympiad.window_minute_override = Some(20 * 60);
        let s_open = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, 20_000, &mut out);
        assert_eq!(s_open.matches_started, 2, "5-bot non-classed pool drains to 2 matches");
        assert!(out.is_empty(), "cold matches must emit zero TCP packets");
        for m in &state.sim.living.cold_olympiad.active_matches {
            assert_eq!(m.fight_type, "non_classed");
            assert_ne!(m.char_a_id, m.char_b_id);
            for pid in [m.char_a_id, m.char_b_id] {
                assert!(nc_bots.contains(&pid), "unexpected participant {pid}");
                assert!(!matches!(pid, x if x == b_lv75 || x == b_zero || x == b_hot || x == b_hp || x == human));
            }
        }
        let max_finish = state
            .sim
            .living
            .cold_olympiad
            .active_matches
            .iter()
            .map(|m| m.finish_at_ms)
            .max()
            .unwrap();
        let planned: Vec<ColdOlympiadMatch> = state.sim.living.cold_olympiad.active_matches.clone();
        let divisor = state.sim.olympiad.divisor;

        // Close window before settling to verify in-flight matches finish cleanly
        // past window close and no fresh round starts or duplicate-settles.
        state.sim.olympiad.window_minute_override = Some(0);
        let s_settle = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, max_finish, &mut out);
        assert_eq!(s_settle.matches_settled, 2);
        assert_eq!(s_settle.matches_started, 0);
        assert!(state.sim.living.cold_olympiad.active_matches.is_empty());
        let s_dup = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, max_finish + 1_000, &mut out);
        assert_eq!(s_dup.matches_settled, 0);
        assert_eq!(s_dup.matches_started, 0);

        let st = runtime.store.lock().unwrap();
        let fights = st.list_olympiad_fights(None).unwrap();
        assert_eq!(fights.len(), 2);
        let mut expected_wins_passes = 0i64;
        for (fight, orig) in fights.iter().zip(planned.iter()) {
            let expected_winner = winner_from_damage(orig);
            assert_eq!(fight.winner_id, expected_winner);
            assert_eq!(fight.fight_type, "non_classed");
            if let Some(wid) = expected_winner {
                let lid = if wid == orig.char_a_id { orig.char_b_id } else { orig.char_a_id };
                let (exp_delta, _, _) = olympiad_point_transfer(pts_before[&wid], pts_before[&lid], divisor);
                assert_eq!(fight.point_delta, exp_delta);
                let passes: i64 = st
                    .character_by_id(wid)
                    .unwrap()
                    .items
                    .iter()
                    .filter(|i| i.self_id == NOBLESSE_GATE_PASS_ITEM_ID)
                    .map(|i| i.amount)
                    .sum();
                assert_eq!(passes, OLYMPIAD_NON_CLASSED_WIN_GATE_PASSES);
                expected_wins_passes += OLYMPIAD_NON_CLASSED_WIN_GATE_PASSES;
            } else {
                assert_eq!(fight.point_delta, 0);
            }
        }
        assert_eq!(s_settle.gate_passes_awarded, expected_wins_passes);
        let total_after: i64 = nc_bots
            .iter()
            .map(|id| st.olympiad_noble(*id).unwrap().unwrap().olympiad_points)
            .sum();
        assert_eq!(total_after, total_before, "total Olympiad points must be conserved");
        // Human and excluded bots stayed untouched.
        assert_eq!(st.olympiad_noble(human).unwrap().unwrap().competitions_done, 0);
        assert_eq!(st.olympiad_noble(b_lv75).unwrap().unwrap().competitions_done, 0);
        assert_eq!(st.olympiad_noble(b_zero).unwrap().unwrap().competitions_done, 0);
        assert!(st.olympiad_noble(b_hot).unwrap().is_none());
        assert!(st.olympiad_noble(b_hp).unwrap().is_none());
    }

    #[test]
    fn cold_match_aborts_if_bot_goes_hot_online_or_joins_human_party() {
        let (_tmp, runtime, _) = setup_runtime("match_abort");
        let mut state = runtime.state.lock().unwrap();
        let loc = (83_400, 147_943, -3_404);
        let mut bots = Vec::new();
        for i in 0..6 {
            bots.push(seed_bot(
                &runtime,
                &mut state,
                &format!("ab{i}"),
                &format!("BotAb{i}"),
                76,
                88,
                "fighter",
                "cold",
                loc,
            ));
        }
        let human = seed_human(&runtime, &mut state, 99, "h_ab", "HumanAb", 76, 88, loc);
        state.sim.config.olympiad.min_participants = 2;
        let mut out = Vec::new();
        let s1 = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, 1_000, &mut out);
        assert_eq!(s1.matches_started, 3);
        let m0_a = state.sim.living.cold_olympiad.active_matches[0].char_a_id;
        let m1_a = state.sim.living.cold_olympiad.active_matches[1].char_a_id;
        let m2_a = state.sim.living.cold_olympiad.active_matches[2].char_a_id;
        let max_finish = state
            .sim
            .living
            .cold_olympiad
            .active_matches
            .iter()
            .map(|m| m.finish_at_ms)
            .max()
            .unwrap();

        // Disrupt all 3 matches: promoted hot, logged in (`char_to_conn`), joined human party.
        let idx0 = state.sim.living.by_id[&m0_a];
        state.sim.living.bots[idx0].phase = "hot".to_string();
        state.char_to_conn.insert(m1_a, 101);
        state
            .sim
            .parties
            .insert_test_party(human, 0, &[(human, "HumanAb"), (m2_a, "BotParty")]);

        let s2 = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, max_finish + 1, &mut out);
        assert_eq!(s2.matches_aborted, 3);
        assert_eq!(s2.matches_settled, 0);
        for m in &state.sim.living.cold_olympiad.active_matches {
            for disrupted in [m0_a, m1_a, m2_a] {
                assert!(
                    m.char_a_id != disrupted && m.char_b_id != disrupted,
                    "disrupted bot {disrupted} must never re-enter a cold match"
                );
            }
        }
        let st = runtime.store.lock().unwrap();
        assert!(st.list_olympiad_fights(None).unwrap().is_empty());
        for id in bots {
            assert_eq!(
                st.olympiad_noble(id).unwrap().unwrap().olympiad_points,
                OLYMPIAD_INITIAL_POINTS
            );
        }
    }

    #[test]
    fn cold_hero_rollover_activates_on_monument_ex_hero_list_and_bot_char_info() {
        let (_tmp, runtime, mon_obj) = setup_runtime("hero_rollover");
        let mut state = runtime.state.lock().unwrap();
        let loc = (147_408, -55_232, -2_728);
        let mut out = Vec::new();
        // 5 Duelists (class 88) for cold classed matches.
        let duelist_bots: Vec<i64> = (0..5)
            .map(|i| {
                seed_bot(
                    &runtime,
                    &mut state,
                    &format!("cb{i}"),
                    &format!("ColdDuel{i}"),
                    76,
                    88,
                    "fighter",
                    "cold",
                    loc,
                )
            })
            .collect();
        // Two live humans (class 89) to crown a human Hero independently.
        let human_w = seed_human(&runtime, &mut state, 1, "hw", "HumanHero", 76, 89, loc);
        let human_l = seed_human(&runtime, &mut state, 2, "hl", "HumanOpp", 76, 89, loc);
        olympiad::grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 1, 76, true, &mut out).unwrap();
        olympiad::grant_noblesse_if_eligible(&runtime.world_data, &runtime.store, &mut state, 2, 76, true, &mut out).unwrap();
        for i in 0..5_i64 {
            let (_, res) = olympiad::settle_match_record_atomic(
                &runtime.store,
                1,
                "classed",
                human_w,
                human_l,
                Some(human_w),
                3,
                100 + i,
                101 + i,
            );
            res.unwrap();
        }

        // Run real cold classed matches until a Duelist bot strictly leads class 88
        // with >= 5 matches and >= 1 win (no exact tie on points + match_count).
        state.sim.config.olympiad.match_seconds = 30;
        let mut t = 1_000_i64;
        for _ in 0..40 {
            let _ = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, t, &mut out);
            let mut elig: Vec<(i64, i64)> = runtime
                .store
                .lock()
                .unwrap()
                .list_olympiad_nobles()
                .unwrap()
                .into_iter()
                .filter(|r| {
                    duelist_bots.contains(&r.char_id)
                        && r.olympiad_points > 0
                        && r.competitions_done >= 5
                        && r.competitions_won >= 1
                })
                .map(|r| (r.olympiad_points, r.competitions_done))
                .collect();
            elig.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
            let clear_leader = match elig.as_slice() {
                [_] => true,
                [first, second, ..] => first.0 > second.0,
                [] => false,
            };
            if clear_leader {
                break;
            }
            t += 35_000;
        }
        // Start one extra in-flight cold match (with window open) so cycle rollover
        // drains it as a draw; match_count tiebreak stays deterministic after drain.
        state.sim.config.olympiad.min_participants = 2;
        if state.sim.living.cold_olympiad.active_matches.is_empty() {
            let _ = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, t, &mut out);
        }
        let had_in_flight = !state.sim.living.cold_olympiad.active_matches.is_empty();
        assert!(had_in_flight, "expected an in-flight cold match before cycle rollover");
        let fights_before_rollover = runtime.store.lock().unwrap().list_olympiad_fights(Some(1)).unwrap().len();

        let settlement = olympiad::settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        )
        .unwrap();
        assert!(state.sim.living.cold_olympiad.active_matches.is_empty());
        assert!(
            runtime.store.lock().unwrap().list_olympiad_fights(Some(1)).unwrap().len()
                > fights_before_rollover,
            "in-flight cold match must drain into completed cycle 1 as a draw"
        );
        assert!(settlement.new_hero_ids.contains(&human_w), "human hero must still be crowned");
        let bot_hero_id = *settlement
            .new_hero_ids
            .iter()
            .find(|id| duelist_bots.contains(id))
            .expect("expected a crowned Duelist bot Hero");

        // Verify Monument HTML and ExHeroList wire packet both show the bot Hero AND human Hero.
        let bot_hero_name = state.sim.living.bots[state.sim.living.by_id[&bot_hero_id]].name.clone();
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: MONUMENT_OF_HEROES_NPC_ID,
            object_id: mon_obj,
            name: "Monument of Heroes".to_string(),
            title: String::new(),
        });
        out.clear();
        assert!(olympiad::on_npc_talk_olympiad(&runtime.store, &mut state, 1, mon_obj, MONUMENT_OF_HEROES_NPC_ID, &mut out));
        let mon_html = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f)
                    .ok()
                    .filter(|b| b.first() == Some(&0x0f))
                    .and_then(|b| {
                        let mut r = PacketReader::new(b);
                        let _ = r.read_d().ok()?;
                        r.read_s().ok()
                    }),
                _ => None,
            })
            .expect("Monument HTML packet");
        assert!(mon_html.contains(&bot_hero_name), "Monument HTML missing bot hero: {mon_html}");
        assert!(mon_html.contains("HumanHero"), "Monument HTML missing human hero: {mon_html}");

        out.clear();
        olympiad::handle_bypass_olympiad(&runtime, &mut state, 1, &["olympiad", "heroes"], &mut out);
        let hero_entries = extract_ex_hero_list_names(&out, 1);
        assert!(hero_entries.iter().any(|(n, c, _)| n == &bot_hero_name && *c == 88));
        assert!(hero_entries.iter().any(|(n, c, _)| n == "HumanHero" && *c == 89));

        // Promote bot near human so bot_visibility tracks it; standby Hero has noble=1, hero=0!
        let bidx = state.sim.living.by_id[&bot_hero_id];
        state.sim.living.bots[bidx].phase = "hot".to_string();
        out.clear();
        let _ = sync_visible_bots(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1_000,
            runtime.opts.aoi_radius,
            &mut out,
        );
        let standby_ci = bot_char_info_packet(&state, bot_hero_id).expect("bot CharInfo standby");
        assert_eq!(decode_char_info_noble_hero(&standby_ci), (1, 0), "standby bot Hero must show noble=1, hero=0");

        // Demote back to cold so autonomous Monument activation fires; human Hero remains standby!
        state.sim.living.bots[bidx].phase = "cold".to_string();
        let s_act = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, t + 50_000, &mut out);
        assert_eq!(s_act.heroes_activated, 1);
        {
            let st = runtime.store.lock().unwrap();
            let bh = st.hero_by_char(bot_hero_id).unwrap().unwrap();
            assert!(!bh.stand_by && bh.abilities_active);
            let hh = st.hero_by_char(human_w).unwrap().unwrap();
            assert!(hh.stand_by && !hh.abilities_active, "human Hero must never be auto-activated");
        }
        assert!(olympiad::is_active_hero(&state, bot_hero_id));
        assert!(!olympiad::is_active_hero(&state, human_w));

        // Verify bot_char_info_packet now emits noble=1, hero=1 AND sync_visible_bots pushes refreshed CharInfo!
        state.sim.living.bots[bidx].phase = "hot".to_string();
        state.sessions.get_mut(&1).unwrap().known_bots.insert(bot_hero_id);
        out.clear();
        let changed = sync_visible_bots(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            2_000,
            runtime.opts.aoi_radius,
            &mut out,
        );
        assert!(changed, "hero flag flip must trigger CharInfo refresh");
        let pushed_ci = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f)
                    .ok()
                    .filter(|b| b.first() == Some(&0x03))
                    .map(|b| b.to_vec()),
                _ => None,
            })
            .expect("refreshed CharInfo (0x03) broadcast");
        assert_eq!(decode_char_info_noble_hero(&pushed_ci), (1, 1));
        assert_eq!(
            decode_char_info_noble_hero(&bot_char_info_packet(&state, bot_hero_id).unwrap()),
            (1, 1)
        );

        // Next cycle rollover with 0 qualifying matches revokes hero status -> noble=1, hero=0!
        olympiad::settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        )
        .unwrap();
        assert!(!olympiad::is_active_hero(&state, bot_hero_id));
        assert_eq!(
            decode_char_info_noble_hero(&bot_char_info_packet(&state, bot_hero_id).unwrap()),
            (1, 0)
        );
    }

    #[test]
    fn cold_matchmaking_rotates_opponents_and_avoids_tail_and_class_starvation() {
        let (_tmp, runtime, _) = setup_runtime("fair_matchmaking");
        let mut state = runtime.state.lock().unwrap();
        let loc = (83_400, 147_943, -3_404);
        let classes = [88u32, 89, 90, 91];
        let mut all_bots = Vec::new();
        let mut class_of: HashMap<i64, u32> = HashMap::new();
        // 20 bots across 4 classes (5 each): exceeds 2 * COLD_OLYMPIAD_MAX_CONCURRENT_MATCHES (16)
        // and exercises classed priority rotation across low & high class IDs.
        for &cid in &classes {
            for k in 0..5 {
                let id = seed_bot(
                    &runtime,
                    &mut state,
                    &format!("fm_{cid}_{k}"),
                    &format!("Fair{cid}x{k}"),
                    76,
                    cid,
                    "fighter",
                    "cold",
                    loc,
                );
                all_bots.push(id);
                class_of.insert(id, cid);
            }
        }
        state.sim.config.olympiad.match_seconds = 30;
        let mut out = Vec::new();
        let mut t = 1_000_i64;
        // Grant Noblesse in bounded batches of 8 (20 bots -> 3 review ticks).
        for _ in 0..3 {
            let _ = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, t, &mut out);
            t += 35_000;
        }
        for _ in 0..12 {
            let _ = tick_cold_olympiad(&runtime.world_data, &runtime.store, &mut state, t, &mut out);
            t += 35_000;
        }

        let st = runtime.store.lock().unwrap();
        let nobles = st.list_olympiad_nobles().unwrap();
        assert_eq!(nobles.len(), 20);
        for &id in &all_bots {
            let row = nobles
                .iter()
                .find(|r| r.char_id == id)
                .expect("noble row for bot");
            assert!(
                row.competitions_done >= 1,
                "bot {id} (class {}) was starved with 0 matches",
                class_of[&id]
            );
        }

        let fights = st.list_olympiad_fights(None).unwrap();
        let mut classed_seen: HashSet<u32> = HashSet::new();
        let mut opponents_of: HashMap<i64, HashSet<i64>> = HashMap::new();
        for f in &fights {
            if f.fight_type == "classed" {
                classed_seen.insert(class_of[&f.char_a_id]);
            }
            opponents_of.entry(f.char_a_id).or_default().insert(f.char_b_id);
            opponents_of.entry(f.char_b_id).or_default().insert(f.char_a_id);
        }
        for &cid in &classes {
            assert!(
                classed_seen.contains(&cid),
                "class {cid} was starved from classed matches (seen={classed_seen:?})"
            );
        }
        let max_distinct_opponents = opponents_of.values().map(HashSet::len).max().unwrap_or(0);
        assert!(
            max_distinct_opponents >= 2,
            "expected opponent rotation across rounds, got max_distinct_opponents={max_distinct_opponents}"
        );
    }

    #[test]
    fn cycle_rollover_syncs_in_memory_levelup_before_hero_selection() {
        let (_tmp, runtime, _) = setup_runtime("sync_levelup_rollover");
        let mut state = runtime.state.lock().unwrap();
        let loc = (147_408, -55_232, -2_728);
        let mut out = Vec::new();
        // Create 2 Duelist (88) cold bots persisted at Lv 75 in SQLite.
        let b1 = seed_bot(&runtime, &mut state, "lv1", "LevelUpA", 75, 88, "fighter", "cold", loc);
        let b2 = seed_bot(&runtime, &mut state, "lv2", "LevelUpB", 75, 88, "fighter", "cold", loc);
        for (id, name) in [(b1, "LevelUpA"), (b2, "LevelUpB")] {
            olympiad::grant_noblesse_for_char_if_eligible(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                id,
                88,
                name,
                75,
                true,
                &mut out,
            )
            .unwrap();
        }
        // Level both bots 75 -> 76 ONLY in memory (no async/periodic persist tick yet).
        for id in [b1, b2] {
            let idx = state.sim.living.by_id[&id];
            state.sim.living.bots[idx].level = 76;
        }
        assert_eq!(runtime.store.lock().unwrap().character_by_id(b1).unwrap().level, 75);
        assert_eq!(runtime.store.lock().unwrap().character_by_id(b2).unwrap().level, 75);

        // Settle 5 real matches via settle_match_record_atomic so b1 strictly leads class 88.
        for i in 0..5_i64 {
            let (_, res) = olympiad::settle_match_record_atomic(
                &runtime.store,
                1,
                "classed",
                b1,
                b2,
                Some(b1),
                3,
                100 + i,
                101 + i,
            );
            res.unwrap();
        }
        // Confirm SQLite characters.level is STILL stale (75) right before rollover.
        assert_eq!(runtime.store.lock().unwrap().character_by_id(b1).unwrap().level, 75);

        let settlement = olympiad::settle_olympiad_cycle(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        )
        .unwrap();
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(b1).unwrap().level,
            76,
            "cycle rollover must sync in-memory bot level to SQLite characters before hero selection"
        );
        assert!(
            settlement.new_hero_ids.contains(&b1),
            "bot leveled 75 -> 76 in memory must not be disqualified at rollover"
        );
    }

    fn grant_test_noble(
        runtime: &GameRuntime,
        state: &mut WorldState,
        char_id: i64,
        class_id: i32,
        name: &str,
        level: i64,
        out: &mut Vec<OutboundCmd>,
    ) {
        let (elig, granted) = olympiad::grant_noblesse_for_char_if_eligible(
            &runtime.world_data,
            &runtime.store,
            state,
            char_id,
            class_id,
            name,
            level,
            true,
            out,
        )
        .expect("grant noblesse");
        assert!(elig && granted, "expected noblesse grant for {name}");
    }

    fn has_ex_opcode(outbound: &[OutboundCmd], conn_id: u64, ex_sub: u16) -> bool {
        outbound.iter().any(|cmd| match cmd {
            OutboundCmd::Send(cid, frame) if *cid == conn_id && frame.len() >= 5 => {
                frame[2] == 0xfe && u16::from_le_bytes([frame[3], frame[4]]) == ex_sub
            }
            _ => false,
        })
    }

    fn ex_olympiad_user_info_oids(outbound: &[OutboundCmd], conn_id: u64) -> Vec<i32> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, frame) if *cid == conn_id && frame.len() >= 10 => {
                    if frame[2] == 0xfe && u16::from_le_bytes([frame[3], frame[4]]) == 0x0029 {
                        // frame[5] = side (u8), frame[6..10] = object_id (i32 LE)
                        Some(i32::from_le_bytes([frame[6], frame[7], frame[8], frame[9]]))
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .collect()
    }

    fn seed_test_buff(state: &mut WorldState, conn_id: u64, skill_id: u32, now_ms: u64) {
        let eff = crate::game_server::effects::ActiveEffect {
            key: format!("skill:{skill_id}"),
            id: skill_id,
            level: 1,
            name: "Might".to_string(),
            kind: l2_hot_combat_core::EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: Some("pa_up".to_string()),
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: vec![("pAtkMul".to_string(), 1.08)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now_ms.saturating_add(1_200_000)),
            sequence: 1,
        };
        state
            .sessions
            .get_mut(&conn_id)
            .expect("session")
            .effects
            .push(eff);
    }

    #[test]
    fn hvb_prioritizes_hvh_when_two_humans_queue_in_same_pool() {
        let (_tmp, runtime, _) = setup_runtime("hvb_priority");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);

        // Seed 5 eligible Noblesse bots (class 88).
        let mut bots = Vec::new();
        for i in 0..5 {
            let b = seed_bot(
                &runtime,
                &mut state,
                &format!("bot_prio_{i}"),
                &format!("PrioBot{i}"),
                76,
                88,
                "fighter",
                "cold",
                (83_400 + i * 20, 148_600, -3_400),
            );
            grant_test_noble(&runtime, &mut state, b, 88, &format!("PrioBot{i}"), 76, &mut out);
            bots.push(b);
        }

        // Seed 2 humans (class 88).
        let h1 = seed_human(&runtime, &mut state, 1, "hum_p1", "HumP1", 76, 88, g);
        let h2 = seed_human(&runtime, &mut state, 2, "hum_p2", "HumP2", 76, 88, g);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumP1", 76, &mut out);
        grant_test_noble(&runtime, &mut state, h2, 88, "HumP2", 76, &mut out);

        // Under default min_participants=5, 2 queued humans MUST wait for H-vs-H
        // and MUST NOT be stolen by H-vs-B fallback despite 5 eligible bots existing.
        assert_eq!(
            state.sim.config.olympiad.min_participants,
            l2_siege_core::olympiad::OLYMPIAD_MIN_PARTICIPANTS
        );
        state.sim.olympiad.non_classed_queue = vec![h1, h2];
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 1_000, 3200.0, true, &mut out);
        assert!(
            state.sim.olympiad.matches.is_empty(),
            "2 humans under default min_participants=5 must not be paired against bots"
        );
        assert!(state.sim.living.cold_olympiad.hvb_matches.is_empty());
        assert_eq!(state.sim.olympiad.non_classed_queue.len(), 2);

        // With min_participants=2, H-vs-H wins in non-classed pool (no bot pulled).
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 2_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert_eq!(state.sim.olympiad.matches[0].char_a_id, h1);
        assert_eq!(state.sim.olympiad.matches[0].char_b_id, h2);
        assert!(state.sim.living.cold_olympiad.hvb_matches.is_empty());
        assert!(bots.iter().all(|&b| !olympiad::is_assigned_to_olympiad_match(&state, b)));

        // Reset matches and verify H-vs-H priority in classed pool (same class 88).
        state.sim.olympiad.matches.clear();
        state.sim.olympiad.classed_queue = vec![(h1, 88), (h2, 88)];
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 3_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert_eq!(state.sim.olympiad.matches[0].fight_type, "classed");
        assert_eq!(state.sim.olympiad.matches[0].char_a_id, h1);
        assert_eq!(state.sim.olympiad.matches[0].char_b_id, h2);
        assert!(state.sim.living.cold_olympiad.hvb_matches.is_empty());
    }

    #[test]
    fn hvb_pairs_lone_human_skips_ineligible_preserves_c4_cooldowns_and_fights_honestly() {
        let (_tmp, runtime, _) = setup_runtime("hvb_full");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        let t0 = 100_000u64;

        // Keep default C4 min_participants=5 and [20:00, 24:00) window.
        assert_eq!(state.sim.config.olympiad.min_participants, 5);
        assert_eq!(state.sim.config.olympiad.window_start_hour, 20);
        assert_eq!(state.sim.config.olympiad.window_end_hour, 24);
        state.sim.config.olympiad.pre_notice_seconds = 5;
        state.sim.config.olympiad.prep_seconds = 10;
        state.sim.config.olympiad.match_seconds = 180;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_solo", "HumSolo", 76, 88, g);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumSolo", 76, &mut out);
        let h_pts_before = runtime.store.lock().unwrap().olympiad_noble(h1).unwrap().unwrap().olympiad_points;

        // Seed an active buff (must be cleansed) AND both short (<15 min) and long (>15 min)
        // skill cooldowns (NEITHER may be reset on entry per C4 protocol 656).
        let now_wall = state.wall_clock.now_ms();
        seed_test_buff(&mut state, 1, 1068, now_wall);
        {
            let sess = state.sessions.get_mut(&1).unwrap();
            sess.skill_reuse_until.insert(1177, t0 + 300_000); // 5 min (<15 min)
            sess.skill_reuse_duration_ms.insert(1177, 300_000);
            sess.skill_reuse_level.insert(1177, 1);
            sess.skill_reuse_until.insert(1308, t0 + 1_200_000); // 20 min (>15 min)
            sess.skill_reuse_duration_ms.insert(1308, 1_200_000);
            sess.skill_reuse_level.insert(1308, 1);
        }

        // Ineligible bots — ALL must be skipped!
        let b_online = seed_bot(&runtime, &mut state, "bot_on", "OnlineBot", 76, 88, "fighter", "cold", (83_000, 148_000, -3_400));
        grant_test_noble(&runtime, &mut state, b_online, 88, "OnlineBot", 76, &mut out);
        state.char_to_conn.insert(b_online, 999);

        let b_raid = seed_bot(&runtime, &mut state, "bot_raid", "RaidBot", 76, 88, "fighter", "cold", (83_000, 148_000, -3_400));
        grant_test_noble(&runtime, &mut state, b_raid, 88, "RaidBot", 76, &mut out);
        let raid_idx = *state.sim.living.by_id.get(&b_raid).unwrap();
        state.sim.living.bots[raid_idx].observing_raid = Some(29001);

        let b_matched = seed_bot(&runtime, &mut state, "bot_mat", "MatchBot", 76, 88, "fighter", "cold", (83_000, 148_000, -3_400));
        grant_test_noble(&runtime, &mut state, b_matched, 88, "MatchBot", 76, &mut out);
        state.sim.living.cold_olympiad.active_matches.push(ColdOlympiadMatch {
            id: 77,
            cycle: 1,
            fight_type: "non_classed",
            char_a_id: b_matched,
            char_b_id: b_matched + 9999,
            started_epoch_ms: 1,
            finish_at_ms: i64::MAX,
            damage_a: 0.0,
            damage_b: 0.0,
        });

        let b_non_noble = seed_bot(&runtime, &mut state, "bot_nn", "NoNoble", 76, 88, "fighter", "cold", (83_000, 148_000, -3_400));

        let b_lv75 = seed_bot(&runtime, &mut state, "bot_75", "Lv75Bot", 75, 88, "fighter", "cold", (83_000, 148_000, -3_400));
        grant_test_noble(&runtime, &mut state, b_lv75, 88, "Lv75Bot", 75, &mut out);

        // With 0 eligible bots, lone human stays queued.
        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0, 3200.0, true, &mut out);
        assert!(state.sim.olympiad.matches.is_empty(), "ineligible bots must never be paired");

        // Seed 4 eligible Noblesse Lv76+ bots (1 human + 4 eligible bots = 5 = default min_participants!).
        let mut eligible = Vec::new();
        for i in 0..4 {
            let loc = (83_400 + i * 25, 148_600, -3_400);
            let b = seed_bot(&runtime, &mut state, &format!("bot_el_{i}"), &format!("EligBot{i}"), 76, 88, "fighter", "cold", loc);
            grant_test_noble(&runtime, &mut state, b, 88, &format!("EligBot{i}"), 76, &mut out);
            eligible.push((b, loc));
        }
        // Make sure human starts at full vitals and reset the retry throttle
        // after the earlier failed probe so t0 + 100 pairs immediately.
        let _ = state.hot_world.set_vitals(h1 as u32, 3000.0, 3000.0, 1200.0, 1200.0, 1200.0, 1200.0);
        reset_hvb_pair_throttle(&mut state);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0 + 100, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        let paired_bot = state.sim.olympiad.matches[0].char_b_id;
        assert!(
            eligible.iter().any(|&(id, _)| id == paired_bot),
            "must pair with an eligible bot, got {paired_bot}"
        );
        assert!(!matches!(paired_bot, x if x == b_online || x == b_raid || x == b_matched || x == b_non_noble || x == b_lv75));
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::PreNotice);
        let saved_bot_loc = eligible.iter().find(|&&(id, _)| id == paired_bot).unwrap().1;
        let b_pts_before = runtime.store.lock().unwrap().olympiad_noble(paired_bot).unwrap().unwrap().olympiad_points;

        // Advance past PreNotice (5s) -> enters Prep.
        out.clear();
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0 + 5_200, 3200.0, true, &mut out);
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::Prep);
        assert!(state.sessions.get(&1).unwrap().effects.is_empty(), "buffs must be cleansed on entry");
        // Verify C4 protocol 656 rule: NEITHER <15m NOR >15m skill cooldown resets on entry.
        assert_eq!(state.sessions.get(&1).unwrap().skill_reuse_until.get(&1177), Some(&(t0 + 300_000)));
        assert_eq!(state.sessions.get(&1).unwrap().skill_reuse_until.get(&1308), Some(&(t0 + 1_200_000)));
        // Human receives ExOlympiadUserInfo (0xfe:0x29) and ExOlympiadSpelledInfo (0xfe:0x2a) for bot opponent.
        assert!(ex_olympiad_user_info_oids(&out, 1).contains(&(paired_bot as i32)));
        assert!(has_ex_opcode(&out, 1, 0x002a));
        assert!(has_ex_opcode(&out, 1, 0x002b));

        // Capture initial stadium distance during Prep; bot must not move or damage during Prep.
        let h_pos_prep = state.hot_world.get_entity(h1 as u32).unwrap();
        let b_pos_prep = state.hot_world.get_entity(paired_bot as u32).unwrap();
        let initial_dist = distance_2d(f64::from(b_pos_prep.x), f64::from(b_pos_prep.y), f64::from(h_pos_prep.x), f64::from(h_pos_prep.y));
        assert!(initial_dist > 500.0, "expected separated stadium spawns, got {initial_dist}");
        let h_total_prep = f64::from(h_pos_prep.hp) + f64::from(h_pos_prep.cp);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0 + 8_000, 3200.0, true, &mut out);
        let b_still = state.hot_world.get_entity(paired_bot as u32).unwrap();
        assert_eq!((b_still.x as i32, b_still.y as i32), (b_pos_prep.x as i32, b_pos_prep.y as i32));
        let h_still = state.hot_world.get_entity(h1 as u32).unwrap();
        assert_eq!(f64::from(h_still.hp) + f64::from(h_still.cp), h_total_prep);

        // Advance past Prep (5s + 10s = 15s) -> enters Fighting.
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, t0 + 15_200, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::Fighting);

        // Step Fighting ticks: bot must move steadily closer (real run speed, no teleport)
        // and then deal real HP/CP damage to the human over real swings.
        let mut saw_closer_intermediate = false;
        let mut bot_dealt_dmg = false;
        let mut tick_ms = t0 + 15_200;
        for _ in 0..25 {
            tick_ms += 1_000;
            olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, tick_ms, 3200.0, true, &mut out);
            let hs = state.hot_world.get_entity(h1 as u32).unwrap();
            let bs = state.hot_world.get_entity(paired_bot as u32).unwrap();
            let d = distance_2d(f64::from(bs.x), f64::from(bs.y), f64::from(hs.x), f64::from(hs.y));
            if d < initial_dist - 20.0 && d > 100.0 {
                saw_closer_intermediate = true;
            }
            if state.sim.olympiad.matches.first().is_some_and(|m| m.damage_b > 0.0) {
                bot_dealt_dmg = true;
                assert!(f64::from(hs.hp) + f64::from(hs.cp) < h_total_prep);
                break;
            }
        }
        assert!(saw_closer_intermediate, "bot must walk across stadium progressively, not teleport");
        assert!(bot_dealt_dmg, "bot must deal real HP/CP damage during Fighting phase: {:?} vs {:?}",
            state.hot_world.get_entity(paired_bot as u32), state.hot_world.get_entity(h1 as u32));

        // Human deals real partial damage to bot through combat::apply_damage_with_stats.
        let b_hp_before = f64::from(state.hot_world.get_entity(paired_bot as u32).unwrap().hp);
        let b_cp_before = f64::from(state.hot_world.get_entity(paired_bot as u32).unwrap().cp);
        crate::game_server::combat::apply_damage_with_stats(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            h1 as u32,
            paired_bot as u32,
            200,
            now_wall,
            &mut out,
        );
        tick_ms += 500;
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, tick_ms, 3200.0, true, &mut out);
        assert!(
            state.sim.olympiad.matches[0].damage_a >= 199.0,
            "human damage onto bot must be attributed to damage_a (got {})",
            state.sim.olympiad.matches[0].damage_a
        );
        let b_hp_after = f64::from(state.hot_world.get_entity(paired_bot as u32).unwrap().hp);
        let b_cp_after = f64::from(state.hot_world.get_entity(paired_bot as u32).unwrap().cp);
        assert!(b_hp_after + b_cp_after < b_hp_before + b_cp_before);

        // Deal lethal hit to bot through real combat path; verify atomic settlement & restore.
        let remaining_ehp = (b_hp_after + b_cp_after).ceil() as i32 + 50;
        crate::game_server::combat::apply_damage_with_stats(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            h1 as u32,
            paired_bot as u32,
            remaining_ehp,
            now_wall,
            &mut out,
        );
        out.clear();
        tick_ms += 100;
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, tick_ms, 3200.0, true, &mut out);

        assert!(state.sim.olympiad.matches.is_empty());
        assert!(state.sim.living.cold_olympiad.hvb_matches.is_empty());
        assert!(has_ex_opcode(&out, 1, 0x002c), "expected ExOlympiadMatchEnd");
        assert!(has_ex_opcode(&out, 1, 0x002b), "expected ExOlympiadMode(0)");
        let (delta, exp_w, exp_l) = olympiad_point_transfer(h_pts_before, b_pts_before, state.sim.olympiad.divisor);
        assert!(delta > 0);
        let st = runtime.store.lock().unwrap();
        let h_row = st.olympiad_noble(h1).unwrap().unwrap();
        let b_row = st.olympiad_noble(paired_bot).unwrap().unwrap();
        assert_eq!(h_row.olympiad_points, exp_w);
        assert_eq!(b_row.olympiad_points, exp_l);
        assert_eq!(h_row.olympiad_points + b_row.olympiad_points, h_pts_before + b_pts_before);
        let passes: i64 = st
            .character_by_id(h1)
            .unwrap()
            .items
            .into_iter()
            .filter(|i| i.self_id == NOBLESSE_GATE_PASS_ITEM_ID)
            .map(|i| i.amount)
            .sum();
        assert_eq!(passes, OLYMPIAD_NON_CLASSED_WIN_GATE_PASSES);
        drop(st);

        // Verify both participants restored cleanly.
        let h_final = state.hot_world.get_entity(h1 as u32).unwrap();
        assert_eq!((h_final.x.round() as i32, h_final.y.round() as i32, h_final.z.round() as i32), g);
        assert_eq!(h_final.hp, h_final.max_hp);
        assert_eq!(h_final.cp, h_final.max_cp);
        let b_final = &state.sim.living.bots[*state.sim.living.by_id.get(&paired_bot).unwrap()];
        assert_eq!((b_final.loc_x, b_final.loc_y, b_final.loc_z), saved_bot_loc);
        assert_eq!(b_final.activity, "hunting");
        assert_eq!(b_final.phase, "cold");
        assert!(!b_final.dead);
        assert_eq!(b_final.deaths, 0);
        assert_eq!(b_final.hp, b_final.max_hp);
        assert!(!state.sim.living.bot_visibility.is_retaliating(paired_bot));
    }

    #[test]
    fn hvb_classed_pool_skips_wrong_class_and_matches_same_class() {
        let (_tmp, runtime, _) = setup_runtime("hvb_classed");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 0;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_cls", "HumCls", 76, 88, g);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumCls", 76, &mut out);
        let wrong_cls = seed_bot(&runtime, &mut state, "bot_wc", "WrongCls", 76, 90, "fighter", "cold", (83_000, 148_000, -3_400));
        grant_test_noble(&runtime, &mut state, wrong_cls, 90, "WrongCls", 76, &mut out);

        state.sim.olympiad.classed_queue.push((h1, 88));
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert!(state.sim.olympiad.matches.is_empty(), "classed pool must reject wrong-class bot");

        let right_cls = seed_bot(&runtime, &mut state, "bot_rc", "RightCls", 76, 88, "fighter", "cold", (83_000, 148_000, -3_400));
        grant_test_noble(&runtime, &mut state, right_cls, 88, "RightCls", 76, &mut out);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 11_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert_eq!(state.sim.olympiad.matches[0].fight_type, "classed");
        assert_eq!(state.sim.olympiad.matches[0].char_b_id, right_cls);

        // Human defeats bot; verify classed win awards 0 Gate Passes.
        state.sim.olympiad.matches[0].defeated_char_id = Some(right_cls);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 12_000, 3200.0, true, &mut out);
        let st = runtime.store.lock().unwrap();
        let passes: i64 = st
            .character_by_id(h1)
            .unwrap()
            .items
            .into_iter()
            .filter(|i| i.self_id == NOBLESSE_GATE_PASS_ITEM_ID)
            .map(|i| i.amount)
            .sum();
        assert_eq!(passes, 0, "classed match win must award 0 Gate Passes");
    }

    #[test]
    fn hvb_human_disconnect_awards_bot_victory_and_clears_retaliation() {
        let (_tmp, runtime, _) = setup_runtime("hvb_dc");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        // Place bot right next to human in Giran so post-match cleanup must clear
        // retaliation even while both actors remain inside the same AoI radius.
        let g = (147_472, -55_232, -2_728);
        let bot_home = (147_520, -55_232, -2_728);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 0;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_dc", "HumDc", 76, 88, g);
        let b1 = seed_bot(&runtime, &mut state, "bot_dc", "BotDc", 76, 88, "fighter", "hot", bot_home);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumDc", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 88, "BotDc", 76, &mut out);
        let h_pts_before = runtime.store.lock().unwrap().olympiad_noble(h1).unwrap().unwrap().olympiad_points;
        let b_pts_before = runtime.store.lock().unwrap().olympiad_noble(b1).unwrap().unwrap().olympiad_points;

        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 20_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        // Step once into Fighting.
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 20_100, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::Fighting);

        // Non-lethal human hit activates bot_visibility retaliation map.
        let now_wall = state.wall_clock.now_ms();
        crate::game_server::combat::apply_damage_with_stats(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            h1 as u32,
            b1 as u32,
            50,
            now_wall,
            &mut out,
        );
        assert!(state.sim.living.bot_visibility.is_retaliating(b1));

        // Disconnect human and settle.
        olympiad::on_session_removed(&mut state, 1);
        state.char_to_conn.remove(&h1);
        state.sessions.remove(&1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 20_500, 3200.0, true, &mut out);

        assert!(state.sim.olympiad.matches.is_empty());
        assert!(state.sim.living.cold_olympiad.hvb_matches.is_empty());
        assert!(!state.sim.living.bot_visibility.is_retaliating(b1), "retaliation must be cleared after exit even inside AoI");
        let (delta, exp_w, exp_l) = olympiad_point_transfer(b_pts_before, h_pts_before, state.sim.olympiad.divisor);
        assert!(delta > 0);
        let st = runtime.store.lock().unwrap();
        let b_row = st.olympiad_noble(b1).unwrap().unwrap();
        let h_row = st.olympiad_noble(h1).unwrap().unwrap();
        assert_eq!(b_row.olympiad_points, exp_w);
        assert_eq!(h_row.olympiad_points, exp_l);
        assert_eq!(b_row.competitions_won, 1);
        assert_eq!(h_row.competitions_lost, 1);
        let b_passes: i64 = st
            .character_by_id(b1)
            .unwrap()
            .items
            .into_iter()
            .filter(|i| i.self_id == NOBLESSE_GATE_PASS_ITEM_ID)
            .map(|i| i.amount)
            .sum();
        assert_eq!(b_passes, OLYMPIAD_NON_CLASSED_WIN_GATE_PASSES);
        drop(st);

        let b_final = &state.sim.living.bots[*state.sim.living.by_id.get(&b1).unwrap()];
        assert_eq!((b_final.loc_x, b_final.loc_y, b_final.loc_z), bot_home);
        assert_eq!(b_final.activity, "hunting");
        assert!(!b_final.dead);
    }

    #[test]
    fn hvb_timeout_draw_and_bot_relogin_forfeit_clean_up() {
        let (_tmp, runtime, _) = setup_runtime("hvb_draw_takeover");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        let b_home = (83_400, 148_600, -3_400);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 10;
        state.sim.config.olympiad.match_seconds = 10;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_dt", "HumDt", 76, 88, g);
        let b1 = seed_bot(&runtime, &mut state, "bot_dt", "BotDt", 76, 88, "fighter", "cold", b_home);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumDt", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 88, "BotDt", 76, &mut out);
        let h_pts_0 = runtime.store.lock().unwrap().olympiad_noble(h1).unwrap().unwrap().olympiad_points;
        let b_pts_0 = runtime.store.lock().unwrap().olympiad_noble(b1).unwrap().unwrap().olympiad_points;

        // (a) Equal damage (0 vs 0) timeout -> draw with 0 point transfer & 0 Gate Passes.
        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 50_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 70_000, 3200.0, true, &mut out);
        assert!(state.sim.olympiad.matches.is_empty());
        assert!(state.sim.living.cold_olympiad.hvb_matches.is_empty());
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.olympiad_noble(h1).unwrap().unwrap().olympiad_points, h_pts_0);
            assert_eq!(st.olympiad_noble(b1).unwrap().unwrap().olympiad_points, b_pts_0);
            let passes: i64 = st
                .character_by_id(h1)
                .unwrap()
                .items
                .into_iter()
                .filter(|i| i.self_id == NOBLESSE_GATE_PASS_ITEM_ID)
                .map(|i| i.amount)
                .sum();
            assert_eq!(passes, 0);
        }
        let b_after_draw = &state.sim.living.bots[*state.sim.living.by_id.get(&b1).unwrap()];
        assert_eq!((b_after_draw.loc_x, b_after_draw.loc_y, b_after_draw.loc_z), b_home);
        assert_eq!(b_after_draw.activity, "hunting");

        // (b) Bot account logs into char_to_conn mid-match -> forfeit to human without
        // overwriting the newly logged-in player's hot_world position.
        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 80_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        let takeover_pos = (100_000.0f32, 100_000.0f32, -3_000.0f32);
        let _ = state.hot_world.set_position(b1 as u32, takeover_pos.0, takeover_pos.1, takeover_pos.2);
        state.char_to_conn.insert(b1, 2);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 81_000, 3200.0, true, &mut out);
        assert!(state.sim.olympiad.matches.is_empty());
        assert!(state.sim.living.cold_olympiad.hvb_matches.is_empty());
        let after_pos = state.hot_world.get_entity(b1 as u32).unwrap();
        assert_eq!(
            (after_pos.x, after_pos.y, after_pos.z),
            takeover_pos,
            "restore_hvb_bot_after_match must never overwrite a live player session position"
        );
        let st = runtime.store.lock().unwrap();
        assert!(st.olympiad_noble(h1).unwrap().unwrap().olympiad_points > h_pts_0);
        assert!(st.olympiad_noble(b1).unwrap().unwrap().olympiad_points < b_pts_0);
    }

    #[test]
    fn hvb_unequips_hero_weapon_and_invalidates_cached_view() {
        let (_tmp, runtime, _) = setup_runtime("hvb_hero_weapon");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 10;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_hw", "HumHw", 76, 88, g);
        let b1 = seed_bot(&runtime, &mut state, "bot_hw", "BotHw", 76, 88, "fighter", "hot", (147_520, -55_232, -2_728));
        grant_test_noble(&runtime, &mut state, h1, 88, "HumHw", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 88, "BotHw", 76, &mut out);

        // Give bot an equipped C4 Hero weapon (6611 Infinity Blade) and warm the cached view.
        {
            let mut st = runtime.store.lock().unwrap();
            let items = st
                .add_item(
                    b1,
                    crate::persistence::AddItemSpec {
                        self_id: 6611,
                        name: "Infinity Blade".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .expect("add Infinity Blade");
            let blade_id = items.iter().find(|i| i.self_id == 6611).expect("blade row").id;
            st.apply_equip_changes(
                b1,
                &[crate::persistence::EquipStateChange {
                    item_id: blade_id,
                    equipped: true,
                    slot: 7,
                }],
            )
            .expect("equip Infinity Blade");
        }
        let _ = sync_visible_bots(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1_000,
            3200.0,
            &mut out,
        );
        // Populate H.known_bots before pairing so same-region entry must drain
        // known_bots, emit DeleteObject, and deliver a fresh stripped CharInfo.
        crate::game_server::aoi::refresh_all_aoi(&mut state, 3200.0, true, &mut out);
        assert!(
            state.sessions[&1].known_bots.contains(&b1),
            "human must already know bot before stadium entry"
        );
        let before_ci = bot_char_info_packet(&state, b1).expect("cached CharInfo before");
        assert!(
            before_ci.windows(4).any(|w| w == 6611u32.to_le_bytes()),
            "cached CharInfo must display equipped Infinity Blade 6611 before entry"
        );
        let patk_with_hero = state
            .sim
            .living
            .bot_visibility
            .view_pve_snapshot(b1)
            .expect("cached bot view")
            .p_atk;

        // Pair lone human with the Hero bot; stadium prep must unequip 6611 once,
        // drain H.known_bots, and emit a fresh stadium-coord CharInfo without 6611.
        out.clear();
        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert_eq!(state.sim.olympiad.matches[0].char_b_id, b1);
        let stadium_idx = state.sim.olympiad.matches[0].stadium_idx;
        let (_, _, _, bx, by, bz, _, _, _) = olympiad::OLYMPIAD_STADIUMS[stadium_idx];

        let equipped_after = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(b1)
            .unwrap()
            .items
            .into_iter()
            .any(|i| i.self_id == 6611 && i.equipped);
        assert!(!equipped_after, "Infinity Blade must be unequipped on stadium entry");
        let saw_delete = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame).ok().is_some_and(|body| {
                body.len() >= 5
                    && body[0] == 0x12
                    && i32::from_le_bytes([body[1], body[2], body[3], body[4]]) == b1 as i32
            }),
            _ => false,
        });
        assert!(saw_delete, "teleport_olympiad_actor must emit DeleteObject (0x12) for known bot");
        let saw_ci_before_appear = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame)
                .ok()
                .is_some_and(|body| body.first() == Some(&0x03)),
            _ => false,
        });
        assert!(!saw_ci_before_appear, "stadium CharInfo (0x03) must wait for Appearing (0x30)");
        assert!(!state.sessions[&1].known_bots.contains(&b1));
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        let stadium_ci = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(1, frame) => {
                    let body = l2_c4_protocol::unframe_body(frame).ok()?;
                    if body.first() != Some(&0x03) {
                        return None;
                    }
                    let mut r = PacketReader::new(body);
                    let x = r.read_d().ok()?;
                    let y = r.read_d().ok()?;
                    let z = r.read_d().ok()?;
                    let _boat = r.read_d().ok()?;
                    let oid = r.read_d().ok()?;
                    (oid == b1 as i32).then_some((x, y, z, body.to_vec()))
                }
                _ => None,
            })
            .last()
            .expect("human must receive a fresh outbound CharInfo (0x03) for bot at stadium");
        assert_eq!((stadium_ci.0, stadium_ci.1, stadium_ci.2), (bx, by, bz));
        assert!(
            !stadium_ci.3.windows(4).any(|w| w == 6611u32.to_le_bytes()),
            "outbound stadium CharInfo must no longer display Infinity Blade 6611"
        );
        assert!(state.sessions[&1].known_bots.contains(&b1));
        let after_ci = bot_char_info_packet(&state, b1).expect("rebuilt CharInfo after");
        assert!(
            !after_ci.windows(4).any(|w| w == 6611u32.to_le_bytes()),
            "rebuilt CharInfo must no longer display Infinity Blade 6611 after entry"
        );
        let patk_without_hero = state
            .sim
            .living
            .bot_visibility
            .view_pve_snapshot(b1)
            .expect("rebuilt bot view")
            .p_atk;
        assert!(
            (patk_without_hero - patk_with_hero).abs() > f64::EPSILON,
            "cached bot view must be invalidated and rebuilt without Hero weapon (before={patk_with_hero}, after={patk_without_hero})"
        );
    }

    #[test]
    fn hvb_resolves_inflight_magic_cast_even_if_hit_mid_cast() {
        let (_tmp, runtime, _) = setup_runtime("hvb_midcast");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 0;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_mc", "HumMc", 76, 88, g);
        let b1 = seed_bot(&runtime, &mut state, "bot_mc", "BotMc", 76, 94, "mage", "hot", (147_520, -55_232, -2_728));
        grant_test_noble(&runtime, &mut state, h1, 88, "HumMc", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 94, "BotMc", 76, &mut out);

        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_100, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::Fighting);
        let match_id = state.sim.olympiad.matches[0].id;

        // Place an in-flight magic cast onto the human.
        if let Some(hvb) = state.sim.living.cold_olympiad.hvb_matches.get_mut(&match_id) {
            hvb.pending_skill = Some(BotOlympiadPendingSkill {
                target_id: h1 as u32,
                target_char_id: h1,
                target_level: 76,
                target_m_def: 300.0,
                land_at_ms: 11_000,
                skill_id: 1230,
                level: 15,
                trait_kind: DamageTrait::None,
                power: 108.0,
                magic_level: 74.0,
                level_depend: 0.0,
                rolls_magic: true,
            });
        }

        // Human hits bot mid-cast, activating bot_visibility retaliation.
        let now_wall = state.wall_clock.now_ms();
        crate::game_server::combat::apply_damage_with_stats(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            h1 as u32,
            b1 as u32,
            50,
            now_wall,
            &mut out,
        );
        assert!(state.sim.living.bot_visibility.is_retaliating(b1));

        // Before land_at_ms: pending cast stays intact (not dropped by retaliation).
        out.clear();
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_500, 3200.0, true, &mut out);
        assert!(
            state.sim.living.cold_olympiad.hvb_matches[&match_id].pending_skill.is_some(),
            "mid-cast hit must not drop an in-flight magic cast"
        );

        // At land_at_ms: spell launches and deals real magic damage onto the human.
        let hs_before = state.hot_world.get_entity(h1 as u32).unwrap();
        let total_before = f64::from(hs_before.hp) + f64::from(hs_before.cp);
        out.clear();
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 11_000, 3200.0, true, &mut out);
        assert!(state.sim.living.cold_olympiad.hvb_matches[&match_id].pending_skill.is_none());
        let launched = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, frame) if frame.len() >= 3 => frame[2] == 0x76,
            _ => false,
        });
        assert!(launched, "in-flight cast must emit MagicSkillLaunched (0x76)");
        let hs_after = state.hot_world.get_entity(h1 as u32).unwrap();
        assert!(f64::from(hs_after.hp) + f64::from(hs_after.cp) < total_before);
    }

    #[test]
    fn hvb_karma_excluded_prenotice_forfeit_and_rallied_pin_reset() {
        let (_tmp, runtime, _) = setup_runtime("hvb_guards");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        let b_home = (83_400, 148_600, -3_400);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 10;
        state.sim.config.olympiad.prep_seconds = 10;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_gd", "HumGd", 76, 88, g);
        let b_pk = seed_bot(&runtime, &mut state, "bot_pk", "BotPk", 76, 88, "fighter", "cold", b_home);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumGd", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b_pk, 88, "BotPk", 76, &mut out);
        let pk_idx = *state.sim.living.by_id.get(&b_pk).unwrap();
        state.sim.living.bots[pk_idx].karma = 500;

        // PK/karma bot must be skipped.
        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 1_000, 3200.0, true, &mut out);
        assert!(state.sim.olympiad.matches.is_empty(), "karma bot must not be paired");

        // Add eligible bot; enters PreNotice, then opens merchant shop -> clean forfeit.
        let b_ok = seed_bot(&runtime, &mut state, "bot_ok", "BotOk", 76, 88, "fighter", "cold", b_home);
        grant_test_noble(&runtime, &mut state, b_ok, 88, "BotOk", 76, &mut out);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 2_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::PreNotice);
        let ok_idx = *state.sim.living.by_id.get(&b_ok).unwrap();
        state.sim.living.bots[ok_idx].merchant_title = Some("Selling".to_string());
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 3_000, 3200.0, true, &mut out);
        assert!(state.sim.olympiad.matches.is_empty(), "shop opened in PreNotice must forfeit cleanly");
        assert!(state.sim.living.cold_olympiad.hvb_matches.is_empty());

        // Clear shop, re-pair, enter Prep, simulate external siege rally -> pin resets target & move timers.
        state.sim.living.bots[ok_idx].merchant_title = None;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 5_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        let (sx, sy, sz) = {
            let b = &mut state.sim.living.bots[ok_idx];
            b.activity = "siege_defend".to_string();
            b.target_x = b.loc_x + 5_000;
            b.target_y = b.loc_y + 5_000;
            b.move_started_ms = 1;
            b.move_ends_ms = 999_999_999;
            b.route.push((b.loc_x + 1_000, b.loc_y, b.loc_z));
            (b.loc_x, b.loc_y, b.loc_z)
        };
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 5_100, 3200.0, true, &mut out);
        let b = &state.sim.living.bots[ok_idx];
        assert_eq!(b.activity, "olympiad");
        assert_eq!((b.target_x, b.target_y, b.target_z), (sx, sy, sz));
        assert_eq!(b.move_from, (sx, sy, sz));
        assert_eq!(b.move_started_ms, b.move_ends_ms);
        assert!(b.route.is_empty());
    }

    #[test]
    fn hvb_mid_cast_retaliation_does_not_double_cast_or_double_spend_mp() {
        let (_tmp, runtime, _) = setup_runtime("hvb_retal_race");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 0;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_rr", "HumRr", 76, 88, g);
        let b1 = seed_bot(&runtime, &mut state, "bot_rr", "BotRr", 76, 94, "mage", "hot", (147_520, -55_232, -2_728));
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_skills(
                b1,
                &[crate::persistence::NewSkillSpec {
                    self_id: 1230,
                    name: "Prominence".to_string(),
                    passive: false,
                    level: 15,
                }],
            )
            .expect("grant Prominence");
        grant_test_noble(&runtime, &mut state, h1, 88, "HumRr", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 94, "BotRr", 76, &mut out);

        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_100, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::Fighting);
        let match_id = state.sim.olympiad.matches[0].id;
        let skill = state
            .sim
            .living
            .bot_visibility
            .view_pve_snapshot(b1)
            .and_then(|v| v.skill)
            .expect("mage bot view must expose Prominence");
        assert!(skill.magic && skill.mp_cost > 0.0);

        // Move mage within spell range and let H-vs-B start a real cast.
        let hs = state.hot_world.get_entity(h1 as u32).unwrap();
        let bx = hs.x + 120.0;
        let _ = state.hot_world.set_position(b1 as u32, bx, hs.y, hs.z);
        state.aoi_grid.upsert(b1 as u32, f64::from(bx), f64::from(hs.y));
        let mp_before = f64::from(state.hot_world.get_entity(b1 as u32).unwrap().mp);
        out.clear();
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_200, 3200.0, true, &mut out);
        let pending = state.sim.living.cold_olympiad.hvb_matches[&match_id]
            .pending_skill
            .clone()
            .expect("mage bot must start pending magic cast");
        let mp_after_start = f64::from(state.hot_world.get_entity(b1 as u32).unwrap().mp);
        assert!(
            (mp_before - mp_after_start - skill.mp_cost).abs() < 0.5,
            "cast start must deduct MP once (before={mp_before}, after={mp_after_start}, cost={})",
            skill.mp_cost
        );

        // Human hits mage bot mid-cast and retaliation becomes immediately ready.
        let now_wall = state.wall_clock.now_ms();
        crate::game_server::combat::apply_damage_with_stats(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            h1 as u32,
            b1 as u32,
            40,
            now_wall,
            &mut out,
        );
        assert!(state.sim.living.bot_visibility.is_retaliating(b1));
        state
            .sim
            .living
            .bot_visibility
            .set_retaliation_next_action_for_test(b1, 0);

        // Running bot retaliation while in stadium must yield & drop retaliation
        // with zero duplicate SkillStarted (0x48), Attack (0x05), or MP deduction.
        out.clear();
        crate::game_server::bots::tick_bot_combat_with_stats(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            &mut out,
        );
        assert!(!state.sim.living.bot_visibility.is_retaliating(b1));
        let saw_dup_cast_or_swing = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame)
                .ok()
                .is_some_and(|b| matches!(b.first(), Some(0x48 | 0x05))),
            _ => false,
        });
        assert!(!saw_dup_cast_or_swing, "retaliation must not emit duplicate cast/swing packets");
        assert!(
            (f64::from(state.hot_world.get_entity(b1 as u32).unwrap().mp) - mp_after_start).abs()
                < 0.01,
            "retaliation must not deduct MP a second time"
        );
        assert!(state.sim.living.cold_olympiad.hvb_matches[&match_id].pending_skill.is_some());

        // Original pending cast finishes cleanly at land_at_ms with one 0x76 packet.
        let total_before = f64::from(state.hot_world.get_entity(h1 as u32).unwrap().hp)
            + f64::from(state.hot_world.get_entity(h1 as u32).unwrap().cp);
        out.clear();
        olympiad::tick_olympiad(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            pending.land_at_ms,
            3200.0,
            true,
            &mut out,
        );
        assert!(state.sim.living.cold_olympiad.hvb_matches[&match_id].pending_skill.is_none());
        let launched = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame)
                .ok()
                .is_some_and(|b| b.first() == Some(&0x76)),
            _ => false,
        });
        assert!(launched, "pending cast must emit MagicSkillLaunched (0x76)");
        assert!(
            (f64::from(state.hot_world.get_entity(b1 as u32).unwrap().mp) - mp_after_start).abs()
                < 0.01
        );
        let total_after = f64::from(state.hot_world.get_entity(h1 as u32).unwrap().hp)
            + f64::from(state.hot_world.get_entity(h1 as u32).unwrap().cp);
        assert!(total_after < total_before);
    }

    #[test]
    fn hvb_pair_check_throttled_and_resets_on_register() {
        let (_tmp, runtime, _) = setup_runtime("hvb_pair_throttle");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        let b_home = (83_400, 148_600, -3_400);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 10;
        state.sim.config.olympiad.prep_seconds = 10;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_pt", "HumPt", 76, 88, g);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumPt", 76, &mut out);
        state.sim.olympiad.non_classed_queue.push(h1);

        // First failed attempt scans once and arms the 1,000 ms retry cooldown.
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 1_000, 3200.0, true, &mut out);
        assert!(state.sim.olympiad.matches.is_empty());
        assert_eq!(state.sim.living.cold_olympiad.next_hvb_pair_check_ms, 2_000);

        // Even after an eligible bot appears, a tick within < 1,000 ms must skip re-querying.
        let b1 = seed_bot(&runtime, &mut state, "bot_pt", "BotPt", 76, 88, "fighter", "cold", b_home);
        grant_test_noble(&runtime, &mut state, b1, 88, "BotPt", 76, &mut out);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 1_500, 3200.0, true, &mut out);
        assert!(
            state.sim.olympiad.matches.is_empty(),
            "solo pairing must remain throttled within HVB_PAIR_RETRY_INTERVAL_MS"
        );

        // Once 1,000 ms elapses, the next tick scans and pairs immediately.
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 2_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);

        // Resetting the throttle (triggered on registration / match end) allows immediate retry.
        state.sim.olympiad.matches.clear();
        state.sim.living.cold_olympiad.hvb_matches.clear();
        let h2 = seed_human(&runtime, &mut state, 2, "hum_pt2", "HumPt2", 76, 88, g);
        grant_test_noble(&runtime, &mut state, h2, 88, "HumPt2", 76, &mut out);
        state.sim.olympiad.non_classed_queue.push(h2);
        state.sim.living.cold_olympiad.next_hvb_pair_check_ms = 20_000;
        reset_hvb_pair_throttle(&mut state);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_100, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
    }

    #[test]
    fn hvb_short_range_magic_waits_until_within_skill_range() {
        let (_tmp, runtime, _) = setup_runtime("hvb_short_magic");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let g = (147_472, -55_232, -2_728);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 0;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_sm", "HumSm", 76, 88, g);
        let b1 = seed_bot(&runtime, &mut state, "bot_sm", "BotSm", 76, 94, "mage", "hot", (147_520, -55_232, -2_728));
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_skills(
                b1,
                &[crate::persistence::NewSkillSpec {
                    self_id: 1230,
                    name: "Prominence".to_string(),
                    passive: false,
                    level: 15,
                }],
            )
            .expect("grant Prominence");
        grant_test_noble(&runtime, &mut state, h1, 88, "HumSm", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 94, "BotSm", 76, &mut out);

        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_100, 3200.0, true, &mut out);
        let match_id = state.sim.olympiad.matches[0].id;
        state.sim.living.bot_visibility.set_view_skill_range_for_test(b1, 80.0);

        // At distance 120 (> 80 skill range, < 150 old floor), bot must NOT cast yet.
        let hs = state.hot_world.get_entity(h1 as u32).unwrap();
        let _ = state.hot_world.set_position(b1 as u32, hs.x + 120.0, hs.y, hs.z);
        state.aoi_grid.upsert(b1 as u32, f64::from(hs.x + 120.0), f64::from(hs.y));
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_200, 3200.0, true, &mut out);
        assert!(
            state.sim.living.cold_olympiad.hvb_matches[&match_id].pending_skill.is_none(),
            "short-range (<150) magic skill must not cast while dist > skill.range"
        );

        // Once moved inside skill range (dist = 60 <= 80), bot casts cleanly.
        let _ = state.hot_world.set_position(b1 as u32, hs.x + 60.0, hs.y, hs.z);
        state.aoi_grid.upsert(b1 as u32, f64::from(hs.x + 60.0), f64::from(hs.y));
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_300, 3200.0, true, &mut out);
        assert!(
            state.sim.living.cold_olympiad.hvb_matches[&match_id].pending_skill.is_some(),
            "short-range magic skill must cast once dist <= skill.range"
        );
    }

    #[test]
    fn restore_hvb_bot_after_match_restores_tracked_cp_before_sync() {
        let (_tmp, runtime, _) = setup_runtime("hvb_restore_cp");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let town = (83_400, 148_600, -3_400);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 10;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_cp", "HumCp", 76, 88, town);
        let b1 = seed_bot(&runtime, &mut state, "bot_cp", "BotCp", 76, 88, "fighter", "cold", town);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumCp", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 88, "BotCp", 76, &mut out);

        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        let match_id = state.sim.olympiad.matches[0].id;
        // Move the human viewer to the bot's saved home town so `sync_visible_bots`
        // keeps `b1` tracked on match exit instead of dropping it out of AoI.
        let _ = state.hot_world.set_position(h1 as u32, town.0 as f32, town.1 as f32, town.2 as f32);
        state.aoi_grid.upsert(h1 as u32, f64::from(town.0), f64::from(town.1));
        let (_, _, max_cp) = runtime.world_data.vitals_for(88, 76);
        assert!(max_cp > 10.0, "expected positive C4 max_cp for Duelist Lv 76");
        assert!(state.sim.living.bot_visibility.is_tracked(b1));
        state.sim.living.bot_visibility.set_tracked_cp(b1, 1.0, max_cp);
        let _ = state.hot_world.set_vitals(b1 as u32, 100.0, 1000.0, 100.0, 1000.0, 1.0, max_cp as f32);

        let (is_hvb, teleported) = restore_hvb_bot_after_match(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            match_id,
            b1,
            true,
            3200.0,
            &mut out,
        );
        assert!(is_hvb && teleported);
        assert_eq!(state.sim.living.bot_visibility.tracked_cp(b1), Some((max_cp, max_cp)));
        let snap = state.hot_world.get_entity(b1 as u32).expect("tracked bot entity");
        assert!(
            (f64::from(snap.cp) - max_cp).abs() < 1.0,
            "hot_world CP must be synced to full max_cp immediately on restore (got {}, want {})",
            snap.cp,
            max_cp
        );
    }

    fn ex_olympiad_user_info_cp(
        outbound: &[OutboundCmd],
        conn_id: u64,
        want_oid: i32,
    ) -> Option<(i32, i32)> {
        for cmd in outbound {
            let OutboundCmd::Send(cid, frame) = cmd else {
                continue;
            };
            if *cid != conn_id || frame.len() < 12 {
                continue;
            }
            if frame[2] != 0xfe || u16::from_le_bytes([frame[3], frame[4]]) != 0x0029 {
                continue;
            }
            let oid = i32::from_le_bytes([frame[6], frame[7], frame[8], frame[9]]);
            if oid != want_oid {
                continue;
            }
            let mut pos = 10usize;
            while pos + 1 < frame.len() {
                let ch = u16::from_le_bytes([frame[pos], frame[pos + 1]]);
                pos += 2;
                if ch == 0 {
                    break;
                }
            }
            // class_id (4) + cur_hp (4) + max_hp (4) + cur_cp (4) + max_cp (4)
            if pos + 20 > frame.len() {
                continue;
            }
            let cur_cp = i32::from_le_bytes(frame[pos + 12..pos + 16].try_into().unwrap());
            let max_cp = i32::from_le_bytes(frame[pos + 16..pos + 20].try_into().unwrap());
            return Some((cur_cp, max_cp));
        }
        None
    }

    #[test]
    fn hvb_prep_before_appear_preserves_hud_cp_avoids_aoi_leak_and_detaches_bot_party() {
        let (_tmp, runtime, _) = setup_runtime("hvb_prep_pending_appear");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let town = (83_400, 148_600, -3_400);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 10;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_pa", "HumPa", 76, 88, town);
        let b1 = seed_bot(&runtime, &mut state, "bot_pa", "BotPa", 76, 88, "fighter", "cold", town);
        let b2 = seed_bot(&runtime, &mut state, "bot_mate", "BotMate", 76, 88, "fighter", "cold", town);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumPa", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 88, "BotPa", 76, &mut out);

        // Verify base cold eligibility excludes "olympiad" (positive control: "hunting").
        let b2_idx = *state.sim.living.by_id.get(&b2).unwrap();
        assert!(is_cold_bot_olympiad_base_eligible(&state, &state.sim.living.bots[b2_idx]));
        state.sim.living.bots[b2_idx].activity = "olympiad".to_string();
        assert!(!is_cold_bot_olympiad_base_eligible(&state, &state.sim.living.bots[b2_idx]));
        state.sim.living.bots[b2_idx].activity = "hunting".to_string();

        // Put b1 into a 2-bot LivingWorld party before pairing.
        let b1_idx = *state.sim.living.by_id.get(&b1).unwrap();
        state.sim.living.bots[b1_idx].party_id = Some("p_hvb".to_string());
        state.sim.living.bots[b2_idx].party_id = Some("p_hvb".to_string());
        state
            .sim
            .living
            .parties
            .push(crate::game_server::bots::living_world::SimParty {
                id: "p_hvb".to_string(),
                members: vec![b1, b2],
            });
        state.sim.living.index_parties();

        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert!(
            state.sessions.get(&1).unwrap().pending_appear.is_some(),
            "human must still be awaiting Appearing (0x30)"
        );
        let match_id = state.sim.olympiad.matches[0].id;
        let (sx, sy) = (
            state.sim.living.bots[b1_idx].loc_x,
            state.sim.living.bots[b1_idx].loc_y,
        );
        assert_ne!((sx, sy), (town.0, town.1), "bot must have moved to stadium coordinates");

        // 1. active_and_hvb_match_participants includes both cold and H-vs-B bots.
        state.sim.living.cold_olympiad.active_matches.push(ColdOlympiadMatch {
            id: 99,
            cycle: 1,
            fight_type: "non_classed",
            char_a_id: 901,
            char_b_id: 902,
            started_epoch_ms: 0,
            finish_at_ms: 60_000,
            damage_a: 0.0,
            damage_b: 0.0,
        });
        let busy = active_and_hvb_match_participants(&state.sim.living.cold_olympiad);
        assert!(busy.contains(&b1) && busy.contains(&901) && busy.contains(&902));
        state.sim.living.cold_olympiad.active_matches.clear();

        // 2. Bot-only LivingWorld party must be detached immediately at stadium prep.
        assert!(state.sim.living.bots[b1_idx].party_id.is_none());
        assert!(state.sim.living.parties.is_empty());

        // 3. Before 0x30, bot is untracked and must NOT leak into aoi_grid at stadium coords.
        assert!(!state.sim.living.bot_visibility.is_tracked(b1));
        assert!(
            !state
                .aoi_grid
                .query_radius(f64::from(sx), f64::from(sy), 2_000.0)
                .contains(&(b1 as u32)),
            "untracked H-vs-B bot must not be upserted into aoi_grid while pending_appear is set"
        );

        // 4. Initial ExOlympiadUserInfo emitted while pending_appear is set carries full max_cp.
        let (_, _, want_max_cp) = runtime.world_data.vitals_for(88, 76);
        let want_max_cp_i32 = want_max_cp.round() as i32;
        assert!(want_max_cp_i32 > 0);
        let hud_cp = ex_olympiad_user_info_cp(&out, 1, b1 as i32)
            .expect("ExOlympiadUserInfo for bot opponent during Prep");
        assert_eq!(hud_cp, (want_max_cp_i32, want_max_cp_i32));

        // 5. Pre-0x30 abort/restore leaves no orphan stadium entry in aoi_grid.
        let (is_hvb, teleported) = restore_hvb_bot_after_match(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            match_id,
            b1,
            true,
            3200.0,
            &mut out,
        );
        assert!(is_hvb && teleported);
        assert!(
            !state
                .aoi_grid
                .query_radius(f64::from(sx), f64::from(sy), 2_000.0)
                .contains(&(b1 as u32)),
            "pre-0x30 abort must not leak orphan bot entity in stadium aoi_grid"
        );
    }

    fn has_join_party_decline(outbound: &[OutboundCmd], conn_id: u64) -> bool {
        outbound.iter().any(|cmd| match cmd {
            OutboundCmd::Send(cid, frame) if *cid == conn_id => l2_c4_protocol::unframe_body(frame)
                .ok()
                .is_some_and(|b| b.len() >= 5 && b[0] == 0x3a && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 0),
            _ => false,
        })
    }

    #[test]
    fn check_bot_party_eligible_rejects_olympiad_and_allows_hunting() {
        let (_tmp, runtime, _) = setup_runtime("hvb_party_eligible");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let town = (83_400, 148_600, -3_400);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 5;
        state.sim.config.olympiad.prep_seconds = 5;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_pe", "HumPe", 76, 88, town);
        let _inviter = seed_human(&runtime, &mut state, 2, "hum_inv", "HumInv", 76, 88, town);
        let b_oly = seed_bot(&runtime, &mut state, "bot_oly", "BotOly", 76, 88, "fighter", "hot", town);
        let b_ok = seed_bot(&runtime, &mut state, "bot_ok", "BotOk", 76, 88, "fighter", "hot", town);
        let b_oly_idx = *state.sim.living.by_id.get(&b_oly).unwrap();
        let b_ok_idx = *state.sim.living.by_id.get(&b_ok).unwrap();
        state.sim.living.bots[b_oly_idx].activity = "hunting".to_string();
        state.sim.living.bots[b_ok_idx].activity = "hunting".to_string();
        grant_test_noble(&runtime, &mut state, h1, 88, "HumPe", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b_oly, 88, "BotOly", 76, &mut out);

        // Start H-vs-B match in PreNotice while b_oly is still "hunting" in town.
        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches.len(), 1);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::PreNotice);
        assert_eq!(state.sim.living.bots[b_oly_idx].activity, "hunting");

        let _ = sync_visible_bots(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, &mut out);
        crate::game_server::aoi::refresh_all_aoi(&mut state, 3200.0, true, &mut out);
        assert!(state.sessions[&2].known_bots.contains(&b_oly));
        assert!(state.sessions[&2].known_bots.contains(&b_ok));

        // Positive control: normal hunting bot outside Olympiad is accepted.
        assert_eq!(
            crate::game_server::bots::check_bot_party_eligible(&state, &runtime.store, 2, b_ok),
            Ok(("BotOk".to_string(), 76, 88))
        );

        // Negative control (PreNotice): rejected by check_bot_party_eligible and on_ask_for_team_up.
        assert_eq!(
            crate::game_server::bots::check_bot_party_eligible(&state, &runtime.store, 2, b_oly),
            Err("I can't join a party right now.")
        );
        out.clear();
        runtime.on_ask_for_team_up(&mut state, 2, "BotOly", 0, &mut out);
        let inv_id = state.sessions[&2].actor.as_ref().unwrap().char_id;
        assert!(has_join_party_decline(&out, 2));
        assert!(state.sessions[&2].party_id.is_none());
        assert!(state.sim.parties.group_for_char(inv_id).is_none());
        assert!(state.sim.parties.group_for_char(b_oly).is_none());
        assert_eq!(state.sim.living.bots[b_oly_idx].activity, "hunting");

        // Advance PreNotice -> Prep and move inviter into stadium so b_oly stays known.
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 15_100, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::Prep);
        let (sx, sy, sz) = (
            state.sim.living.bots[b_oly_idx].loc_x,
            state.sim.living.bots[b_oly_idx].loc_y,
            state.sim.living.bots[b_oly_idx].loc_z,
        );
        let _ = state.hot_world.set_position(inv_id as u32, sx as f32, sy as f32, sz as f32);
        state.aoi_grid.upsert(inv_id as u32, f64::from(sx), f64::from(sy));
        let _ = sync_visible_bots(&runtime.world_data, &runtime.store, &mut state, 15_100, 3200.0, &mut out);
        crate::game_server::aoi::refresh_all_aoi(&mut state, 3200.0, true, &mut out);
        assert!(state.sessions[&2].known_bots.contains(&b_oly));
        assert_eq!(state.sim.living.bots[b_oly_idx].activity, "olympiad");

        // Negative control (Prep): rejected without creating PartyGroup or changing activity.
        assert_eq!(
            crate::game_server::bots::check_bot_party_eligible(&state, &runtime.store, 2, b_oly),
            Err("I can't join a party right now.")
        );
        out.clear();
        runtime.on_ask_for_team_up(&mut state, 2, "BotOly", 0, &mut out);
        assert!(has_join_party_decline(&out, 2));
        assert!(state.sessions[&2].party_id.is_none());
        assert!(state.sim.parties.group_for_char(inv_id).is_none());
        assert!(state.sim.parties.group_for_char(b_oly).is_none());
        assert_eq!(state.sim.living.bots[b_oly_idx].activity, "olympiad");

        // Complete human teleport and advance Prep -> Fighting.
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 20_200, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::Fighting);

        // Negative control (Fighting): rejected without creating PartyGroup or changing activity.
        assert_eq!(
            crate::game_server::bots::check_bot_party_eligible(&state, &runtime.store, 2, b_oly),
            Err("I can't join a party right now.")
        );
        out.clear();
        runtime.on_ask_for_team_up(&mut state, 2, "BotOly", 0, &mut out);
        assert!(has_join_party_decline(&out, 2));
        assert!(state.sessions[&2].party_id.is_none());
        assert!(state.sim.parties.group_for_char(inv_id).is_none());
        assert!(state.sim.parties.group_for_char(b_oly).is_none());
        assert_eq!(state.sim.living.bots[b_oly_idx].activity, "olympiad");
    }

    #[test]
    fn hvb_fighting_skips_bot_action_while_human_pending_appear_with_spectator() {
        let (_tmp, runtime, _) = setup_runtime("hvb_pending_appear_spectator");
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();
        let town = (83_400, 148_600, -3_400);
        state.sim.config.olympiad.min_participants = 2;
        state.sim.config.olympiad.pre_notice_seconds = 0;
        state.sim.config.olympiad.prep_seconds = 0;

        let h1 = seed_human(&runtime, &mut state, 1, "hum_ps", "HumPs", 76, 88, town);
        let spec = seed_human(&runtime, &mut state, 2, "hum_sp", "HumSp", 76, 88, town);
        let b1 = seed_bot(&runtime, &mut state, "bot_ps", "BotPs", 76, 88, "fighter", "hot", town);
        grant_test_noble(&runtime, &mut state, h1, 88, "HumPs", 76, &mut out);
        grant_test_noble(&runtime, &mut state, b1, 88, "BotPs", 76, &mut out);

        state.sim.olympiad.non_classed_queue.push(h1);
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_000, 3200.0, true, &mut out);
        assert!(crate::game_server::teleport::complete_pending_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            3200.0,
            true,
            &mut out,
        ));
        olympiad::tick_olympiad(&runtime.world_data, &runtime.store, &mut state, 10_100, 3200.0, true, &mut out);
        assert_eq!(state.sim.olympiad.matches[0].phase, olympiad::OlympiadMatchPhase::Fighting);

        // Place spectator in the stadium and position bot 200u from the human.
        let hs = state.hot_world.get_entity(h1 as u32).unwrap();
        let _ = state.hot_world.set_position(spec as u32, hs.x, hs.y, hs.z);
        state.aoi_grid.upsert(spec as u32, f64::from(hs.x), f64::from(hs.y));
        let bx = hs.x + 200.0;
        let _ = state.hot_world.set_position(b1 as u32, bx, hs.y, hs.z);
        state.aoi_grid.upsert(b1 as u32, f64::from(bx), f64::from(hs.y));
        let _ = sync_visible_bots(&runtime.world_data, &runtime.store, &mut state, 10_100, 3200.0, &mut out);
        crate::game_server::aoi::refresh_all_aoi(&mut state, 3200.0, true, &mut out);
        assert!(state.sim.living.bot_visibility.is_tracked(b1));
        assert!(state.sessions[&2].known_bots.contains(&b1));
        state.sim.living.bot_visibility.set_tracked_head(b1, 1_234);

        // Simulate human still awaiting Appearing (0x30) while spectator views the stadium.
        state.sessions.get_mut(&1).unwrap().pending_appear =
            Some(crate::game_server::teleport::PendingTeleportArrival {
                loc_x: hs.x as i32,
                loc_y: hs.y as i32,
                loc_z: hs.z as i32,
                head: 0,
                fallback_deadline_ms: 20_000,
                moved_summon: None,
                needs_skills_list: false,
                needs_shortcut_refresh: false,
                needs_ex_storage_max_count: false,
                needs_status_update: None,
                needs_abnormal_status_update: false,
                needs_short_buff_status_update: false,
                needs_summon_effect_refresh: false,
            });
        let hp_before = hs.hp;
        let cp_before = hs.cp;
        out.clear();
        tick_human_vs_bot_matches(&runtime.world_data, &runtime.store, &mut state, 10_200, 3200.0, &mut out);
        let saw_action = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(cid, frame) if *cid == 1 || *cid == 2 => l2_c4_protocol::unframe_body(frame)
                .ok()
                .is_some_and(|b| matches!(b.first(), Some(0x01 | 0x05 | 0x48))),
            _ => false,
        });
        assert!(!saw_action, "bot must not move, cast, or attack while paired human is pending_appear");
        assert_eq!(state.sim.living.bot_visibility.tracked_head(b1), 1_234);
        let bs_after = state.hot_world.get_entity(b1 as u32).unwrap();
        assert!((bs_after.x - bx).abs() < 0.01 && (bs_after.y - hs.y).abs() < 0.01);
        let hs_after = state.hot_world.get_entity(h1 as u32).unwrap();
        assert_eq!((hs_after.hp, hs_after.cp), (hp_before, cp_before));

        // Positive control: once Appearing (0x30) clears pending_appear, bot engages.
        state.sessions.get_mut(&1).unwrap().pending_appear = None;
        out.clear();
        tick_human_vs_bot_matches(&runtime.world_data, &runtime.store, &mut state, 10_300, 3200.0, &mut out);
        let saw_engage = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(2, frame) => l2_c4_protocol::unframe_body(frame)
                .ok()
                .is_some_and(|b| matches!(b.first(), Some(0x01 | 0x05 | 0x48))),
            _ => false,
        });
        assert!(saw_engage, "bot must engage once human pending_appear clears");
        assert_ne!(state.sim.living.bot_visibility.tracked_head(b1), 1_234);
    }
}
