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

use l2_cold_world_core::rng::{ColdRng, FastRng};
use l2_quest_core::third_profession::by_third_class;
use l2_siege_core::olympiad::{
    olympiad_queue_can_start, NOBLESSE_DEFAULT_MIN_LEVEL, OLYMPIAD_CLASSED_PRIORITY_CAP,
    OLYMPIAD_NON_CLASSED_PRIORITY_CAP,
};

use crate::data_loader::LoadedWorldData;
use crate::game_server::olympiad;
use crate::game_server::{OutboundCmd, WorldState};
use crate::persistence::{OlympiadNobleRow, WorldStore};

use super::living_world::{is_seated_bot, BotState};

/// Default interval between autonomous cold Olympiad review passes (ms).
pub(super) const COLD_OLYMPIAD_REVIEW_INTERVAL_MS: i64 = 30_000;
/// Maximum number of eligible bots granted Noblesse per review pass.
pub(super) const COLD_OLYMPIAD_MAX_NOBLESSE_PER_REVIEW: usize = 8;
/// Maximum number of concurrent unspectated cold bot-vs-bot matches.
pub(super) const COLD_OLYMPIAD_MAX_CONCURRENT_MATCHES: usize = 8;
/// Minimum cold match duration (ms) when `config.olympiad.match_seconds` allows it.
const COLD_MATCH_MIN_DURATION_MS: i64 = 30_000;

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

/// Persistent in-memory state owned by `LivingWorld` for cold Olympiad bots.
#[derive(Clone, Debug)]
pub(super) struct ColdOlympiadState {
    pub active_matches: Vec<ColdOlympiadMatch>,
    pub next_match_id: u64,
    pub next_review_ms: i64,
    pub noblesse_cursor: usize,
    pub non_classed_matching_active: bool,
    pub classed_matching_active: HashSet<i32>,
    pub rng_seq: u64,
}

impl Default for ColdOlympiadState {
    fn default() -> Self {
        Self {
            active_matches: Vec::new(),
            next_match_id: 1,
            next_review_ms: 0,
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
        && !bot.dead
        && bot.activity != "dead"
        && !is_seated_bot(bot)
        && !matches!(
            bot.activity.as_str(),
            "crafting" | "party_companion" | "siege" | "siege_defend" | "merchant"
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

    let busy_ids = active_match_participants(&state.sim.living.cold_olympiad.active_matches);
    let mut eligible_ids: Vec<i64> = Vec::new();
    let mut bot_class_by_id: HashMap<i64, i32> = HashMap::new();
    for bot in &state.sim.living.bots {
        if busy_ids.contains(&bot.id) || !is_cold_bot_olympiad_base_eligible(state, bot) {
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
            pvp: 0,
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
}
