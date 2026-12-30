//! Lineage 2 Chronicle 4 Monster Derby Track runtime (Layer 1, 0 bots).
//!
//! Models the canonical 8-lane Monster Derby Track with its 24 runner templates,
//! deterministic 5-phase race cycle (`Betting -> Closed -> Running -> Finished -> Cooldown`),
//! and `MonRaceInfo (0xdd)` packet encoding.
//!
//! **Live today:** `tick_monrace` advances `state.sim.monrace` per world instance
//! (no global state or mutex) and broadcasts `MonRaceInfo (0xdd)` only to online
//! players within `3_500` units of `(12_661, 183_400)`, with zero heap allocations
//! when nobody is nearby. Race Manager (`7995`) dialogs and `_mrbu01` betting/payout
//! bypasses are wired with atomic Adena debit/credit and client inventory refresh.
//! Music (`S_Race`) and start sound (`ItemSound2.race_start`) packets are not emitted yet.

use std::collections::{BTreeMap, HashSet};

use l2_c4_protocol::s2c_world_responses::{encode_mon_race_info, MonRaceEntry};

use super::session::queue_send;
use super::{ConnPhase, OutboundCmd, WorldState, FLAG_ALIVE};

pub(super) const MONRACE_CENTER_X: i32 = 12_661;
pub(super) const MONRACE_CENTER_Y: i32 = 183_400;
pub(super) const MONRACE_BROADCAST_RADIUS: f64 = 3_500.0;

pub(super) const MONRACE_OBJECT_ID_BASE: i32 = 610_001;
pub(super) const MONRACE_NPC_WIRE_OFFSET: i32 = 1_000_000;
pub(super) const RACE_MANAGER_NPC_ID: u32 = 7995;
const MAX_BET_AMOUNT: u64 = 100_000_000;
const MAX_TICKETS_PER_PLAYER_PER_RACE: usize = 64;

pub(super) const RETURN_RATE_PCT: u64 = 70;
#[cfg(test)]
pub(super) const RESIDENCE_ID: i32 = 2;
pub(super) const LANE_COUNT: usize = 8;
pub(super) const RUNNER_COUNT: usize = 24;
pub(super) const SPEED_STEPS: usize = 20;

#[cfg(test)]
pub(super) const ITEM_TICKET_SINGLE: u32 = 4443;
#[cfg(test)]
pub(super) const ITEM_TICKET_DOUBLE: u32 = 4444;

const BETTING_DURATION_MS: u64 = 540_000;
const CLOSED_DURATION_MS: u64 = 60_000;
const RUNNING_DURATION_MS: u64 = 20_000;
const FINISHED_DURATION_MS: u64 = 60_000;
const COOLDOWN_DURATION_MS: u64 = 40_000;
const CYCLE_MS: u64 = BETTING_DURATION_MS
    + CLOSED_DURATION_MS
    + RUNNING_DURATION_MS
    + FINISHED_DURATION_MS
    + COOLDOWN_DURATION_MS;
const SEGMENT_DISTANCE: f64 = 100.0;
const DEFAULT_SEED: u64 = 0x5A3C_9E17_4B2D_81F5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrackLane {
    pub(super) lane_id: i32,
    pub(super) origin_x: i32,
    pub(super) origin_y: i32,
    pub(super) origin_z: i32,
    pub(super) end_x: i32,
    pub(super) end_y: i32,
    pub(super) end_z: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RunnerDef {
    pub(super) runner_id: u8,
    pub(super) npc_id: i32,
    pub(super) sys_string: i32,
    pub(super) min_speed: u8,
    pub(super) max_speed: u8,
    pub(super) guts: [u8; SPEED_STEPS],
    pub(super) initial_cond: u8,
    pub(super) initial_win: u8,
    pub(super) initial_run_count: u32,
    pub(super) initial_win_count: u32,
    pub(super) collision_radius: f64,
    pub(super) collision_height: f64,
}

pub(super) const TRACKS: [TrackLane; LANE_COUNT] = [
    TrackLane { lane_id: 0, origin_x: 14_107, origin_y: 182_287, origin_z: -3_586, end_x: 12_107, end_y: 182_287, end_z: -3_586 },
    TrackLane { lane_id: 1, origin_x: 14_107, origin_y: 182_229, origin_z: -3_586, end_x: 12_107, end_y: 182_229, end_z: -3_586 },
    TrackLane { lane_id: 2, origin_x: 14_107, origin_y: 182_171, origin_z: -3_586, end_x: 12_107, end_y: 182_171, end_z: -3_586 },
    TrackLane { lane_id: 3, origin_x: 14_107, origin_y: 182_113, origin_z: -3_586, end_x: 12_107, end_y: 182_113, end_z: -3_586 },
    TrackLane { lane_id: 4, origin_x: 14_107, origin_y: 182_055, origin_z: -3_586, end_x: 12_107, end_y: 182_055, end_z: -3_586 },
    TrackLane { lane_id: 5, origin_x: 14_107, origin_y: 181_997, origin_z: -3_586, end_x: 12_107, end_y: 181_997, end_z: -3_586 },
    TrackLane { lane_id: 6, origin_x: 14_107, origin_y: 181_939, origin_z: -3_586, end_x: 12_107, end_y: 181_939, end_z: -3_586 },
    TrackLane { lane_id: 7, origin_x: 14_107, origin_y: 181_881, origin_z: -3_586, end_x: 12_107, end_y: 181_881, end_z: -3_586 },
];

pub(super) const RUNNERS: [RunnerDef; RUNNER_COUNT] = [
    RunnerDef { runner_id: 1, npc_id: 8003, sys_string: 712, min_speed: 70, max_speed: 130, guts: [2, 3, 4, 5, 6, 7, 8, 9, 10, 9, 8, 30, 25, 20, 30, 15, 4, 3, 5, 4], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 9.0, collision_height: 16.0 },
    RunnerDef { runner_id: 2, npc_id: 8004, sys_string: 713, min_speed: 75, max_speed: 125, guts: [3, 5, 2, 8, 5, 6, 7, 5, 9, 7, 9, 25, 20, 25, 30, 30, 5, 3, 3, 2], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 8.0, collision_height: 15.0 },
    RunnerDef { runner_id: 3, npc_id: 8005, sys_string: 714, min_speed: 70, max_speed: 125, guts: [4, 5, 6, 9, 8, 8, 9, 7, 6, 5, 10, 30, 22, 20, 30, 25, 6, 7, 5, 4], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 5.0, collision_height: 19.0 },
    RunnerDef { runner_id: 4, npc_id: 8006, sys_string: 715, min_speed: 75, max_speed: 120, guts: [5, 6, 7, 10, 7, 9, 5, 8, 7, 6, 9, 25, 27, 30, 26, 30, 8, 8, 7, 6], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 8.0, collision_height: 23.0 },
    RunnerDef { runner_id: 5, npc_id: 8007, sys_string: 716, min_speed: 65, max_speed: 120, guts: [9, 8, 9, 10, 9, 10, 8, 7, 9, 10, 9, 30, 29, 27, 30, 28, 10, 9, 11, 8], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 11.0, collision_height: 18.0 },
    RunnerDef { runner_id: 6, npc_id: 8008, sys_string: 717, min_speed: 70, max_speed: 115, guts: [8, 9, 10, 9, 10, 11, 9, 7, 8, 11, 8, 28, 27, 30, 31, 28, 9, 7, 8, 7], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 13.0, collision_height: 17.0 },
    RunnerDef { runner_id: 7, npc_id: 8009, sys_string: 718, min_speed: 70, max_speed: 110, guts: [10, 9, 10, 10, 11, 9, 12, 8, 10, 9, 11, 29, 28, 30, 32, 31, 10, 9, 8, 11], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 7.0, collision_height: 13.0 },
    RunnerDef { runner_id: 8, npc_id: 8010, sys_string: 719, min_speed: 65, max_speed: 115, guts: [11, 12, 9, 11, 12, 13, 12, 10, 9, 11, 12, 31, 33, 32, 34, 31, 10, 11, 9, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 9.0, collision_height: 10.0 },
    RunnerDef { runner_id: 9, npc_id: 8011, sys_string: 720, min_speed: 60, max_speed: 120, guts: [12, 13, 12, 12, 14, 14, 13, 12, 14, 12, 13, 32, 33, 34, 35, 35, 11, 10, 9, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 13.0, collision_height: 11.5 },
    RunnerDef { runner_id: 10, npc_id: 8012, sys_string: 721, min_speed: 55, max_speed: 125, guts: [12, 14, 15, 16, 14, 13, 12, 15, 16, 14, 12, 32, 35, 34, 32, 31, 9, 10, 11, 9], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 7.0, collision_height: 15.0 },
    RunnerDef { runner_id: 11, npc_id: 8013, sys_string: 722, min_speed: 50, max_speed: 130, guts: [13, 14, 16, 16, 15, 16, 14, 16, 15, 16, 16, 34, 35, 34, 35, 36, 10, 9, 8, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 11.0, collision_height: 16.0 },
    RunnerDef { runner_id: 12, npc_id: 8014, sys_string: 723, min_speed: 45, max_speed: 135, guts: [14, 16, 15, 16, 15, 17, 15, 16, 15, 15, 14, 35, 34, 36, 37, 36, 10, 9, 11, 8], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 6.0, collision_height: 13.0 },
    RunnerDef { runner_id: 13, npc_id: 8015, sys_string: 724, min_speed: 65, max_speed: 105, guts: [17, 18, 19, 20, 19, 17, 18, 19, 20, 21, 19, 35, 36, 37, 36, 35, 10, 8, 11, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 9.5, collision_height: 10.0 },
    RunnerDef { runner_id: 14, npc_id: 8016, sys_string: 725, min_speed: 60, max_speed: 110, guts: [19, 19, 18, 21, 19, 18, 19, 21, 22, 18, 20, 37, 36, 37, 36, 37, 10, 8, 11, 9], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 5.0, collision_height: 4.5 },
    RunnerDef { runner_id: 15, npc_id: 8017, sys_string: 726, min_speed: 55, max_speed: 115, guts: [19, 18, 17, 21, 20, 19, 22, 23, 19, 18, 24, 37, 38, 39, 37, 36, 9, 11, 8, 11], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 12.0, collision_height: 8.0 },
    RunnerDef { runner_id: 16, npc_id: 8018, sys_string: 727, min_speed: 50, max_speed: 120, guts: [18, 19, 17, 22, 21, 19, 18, 23, 24, 25, 21, 38, 39, 37, 37, 38, 10, 8, 11, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 8.5, collision_height: 8.5 },
    RunnerDef { runner_id: 17, npc_id: 8019, sys_string: 728, min_speed: 45, max_speed: 125, guts: [19, 17, 18, 23, 24, 25, 22, 24, 21, 23, 24, 39, 38, 39, 37, 37, 9, 7, 11, 12], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 14.0, collision_height: 25.0 },
    RunnerDef { runner_id: 18, npc_id: 8020, sys_string: 729, min_speed: 40, max_speed: 130, guts: [18, 17, 19, 25, 27, 28, 24, 21, 25, 20, 24, 38, 37, 37, 36, 37, 9, 8, 12, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 9.0, collision_height: 20.0 },
    RunnerDef { runner_id: 19, npc_id: 8021, sys_string: 730, min_speed: 60, max_speed: 100, guts: [20, 19, 18, 25, 27, 29, 27, 26, 24, 23, 23, 40, 42, 41, 43, 44, 8, 9, 11, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 10.0, collision_height: 16.5 },
    RunnerDef { runner_id: 20, npc_id: 8022, sys_string: 731, min_speed: 65, max_speed: 95, guts: [20, 21, 18, 26, 28, 27, 24, 25, 24, 26, 21, 40, 43, 44, 41, 42, 9, 11, 8, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 8.0, collision_height: 24.5 },
    RunnerDef { runner_id: 21, npc_id: 8023, sys_string: 732, min_speed: 55, max_speed: 105, guts: [20, 19, 18, 25, 27, 29, 27, 26, 24, 23, 23, 45, 44, 46, 42, 44, 8, 9, 11, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 16.0, collision_height: 6.8 },
    RunnerDef { runner_id: 22, npc_id: 8024, sys_string: 733, min_speed: 50, max_speed: 110, guts: [20, 21, 18, 26, 28, 27, 24, 25, 24, 26, 21, 44, 46, 45, 44, 45, 9, 11, 8, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 14.0, collision_height: 14.5 },
    RunnerDef { runner_id: 23, npc_id: 8025, sys_string: 734, min_speed: 70, max_speed: 90, guts: [20, 19, 18, 25, 27, 29, 27, 26, 24, 23, 23, 46, 47, 49, 48, 50, 8, 9, 11, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 14.0, collision_height: 17.8 },
    RunnerDef { runner_id: 24, npc_id: 8026, sys_string: 735, min_speed: 60, max_speed: 100, guts: [20, 21, 18, 26, 28, 27, 24, 25, 24, 26, 21, 50, 49, 48, 50, 49, 9, 11, 8, 10], initial_cond: 0, initial_win: 30, initial_run_count: 100, initial_win_count: 30, collision_radius: 10.0, collision_height: 21.0 },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RacePhase {
    Betting,
    Closed,
    Running,
    Finished,
    Cooldown,
}

impl RacePhase {
    pub(super) const fn duration_ms(self) -> u64 {
        match self {
            Self::Betting => BETTING_DURATION_MS,
            Self::Closed => CLOSED_DURATION_MS,
            Self::Running => RUNNING_DURATION_MS,
            Self::Finished => FINISHED_DURATION_MS,
            Self::Cooldown => COOLDOWN_DURATION_MS,
        }
    }

    pub(super) const fn wire_codes(self) -> (i32, i32) {
        match self {
            Self::Betting => (0, 0),
            Self::Closed => (1, 0),
            Self::Running => (1, 1),
            Self::Finished => (2, 2),
            Self::Cooldown => (-1, -1),
        }
    }

    pub(super) const fn next(self) -> Self {
        match self {
            Self::Betting => Self::Closed,
            Self::Closed => Self::Running,
            Self::Running => Self::Finished,
            Self::Finished => Self::Cooldown,
            Self::Cooldown => Self::Betting,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TicketKind {
    Single { lane: u8 },
    #[cfg_attr(not(test), allow(dead_code))]
    Double { first: u8, second: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RaceError {
    BettingClosed,
    RaceNotFinished,
    WrongRace,
    InvalidLane,
    ZeroAmount,
    Overflow,
    BetExceedsPool,
    AlreadyClaimed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RaceTicket {
    pub(super) race_number: u64,
    pub(super) kind: TicketKind,
    pub(super) amount: u64,
    pub(super) claimed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ActiveLineupEntry {
    pub(super) lane_idx: usize,
    pub(super) runner_idx: usize,
    pub(super) object_id: i32,
    pub(super) speeds: [u8; SPEED_STEPS],
    pub(super) finish_time_sec: f64,
}

#[derive(Clone, Debug)]
pub(super) struct MonRaceManager {
    seed: u64,
    pub(super) race_number: u64,
    pub(super) phase: RacePhase,
    pub(super) phase_ends_ms: u64,
    pub(super) lineup: [ActiveLineupEntry; LANE_COUNT],
    pub(super) winner_lane: u8,
    pub(super) runner_up_lane: u8,
    single_lane_bets: [u64; LANE_COUNT],
    double_pair_bets: BTreeMap<(u8, u8), u64>,
    single_pool: u64,
    double_pool: u64,
    single_paid: u64,
    double_paid: u64,
    viewers: HashSet<u64>,
    last_broadcast_key: Option<(u64, RacePhase)>,
    player_tickets: BTreeMap<u64, (i64, RaceTicket)>,
    next_ticket_id: u64,
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn compute_finish_time_sec(speeds: &[u8; SPEED_STEPS]) -> f64 {
    speeds
        .iter()
        .map(|&raw_spd| SEGMENT_DISTANCE / f64::from(raw_spd.max(1)))
        .sum()
}

fn build_lineup(seed: u64, race_number: u64) -> ([ActiveLineupEntry; LANE_COUNT], u8, u8) {
    let mut rng = seed ^ race_number.wrapping_mul(0xD1B5_4A32_D192_ED03);
    let mut deck: [usize; RUNNER_COUNT] = std::array::from_fn(|i| i);
    for i in (1..RUNNER_COUNT).rev() {
        let j = usize::try_from(splitmix64(&mut rng) % ((i + 1) as u64)).unwrap_or(0);
        deck.swap(i, j);
    }

    let mut entries = std::array::from_fn(|lane_idx| {
        let runner_idx = deck[lane_idx];
        let runner = &RUNNERS[runner_idx];
        let mut min_spd = i32::from(runner.min_speed);
        let mut max_spd = i32::from(runner.max_speed);
        if runner.initial_cond == 1 {
            min_spd = min_spd.saturating_sub(10).max(1);
        } else if runner.initial_cond == 3 {
            max_spd = max_spd.saturating_add(10);
        }
        let (lo, hi) = if max_spd < min_spd {
            (max_spd, min_spd)
        } else {
            (min_spd, max_spd)
        };
        let span = u64::try_from(hi.saturating_sub(lo)).unwrap_or(0).saturating_add(1);
        let mut burst = [false; SPEED_STEPS];
        let speeds = std::array::from_fn(|step| {
            let guts_roll = (splitmix64(&mut rng) % 100) + 1;
            if guts_roll <= u64::from(runner.guts[step]) {
                burst[step] = true;
            }
            let in_burst = burst[step] || (step > 0 && burst[step - 1]);
            let raw_spd = if in_burst {
                max_spd.saturating_add(20)
            } else {
                let roll = i32::try_from(splitmix64(&mut rng) % span).unwrap_or(0);
                lo.saturating_add(roll)
            };
            u8::try_from(raw_spd.clamp(1, i32::from(u8::MAX))).unwrap_or(u8::MAX)
        });
        let finish_time_sec = compute_finish_time_sec(&speeds);
        ActiveLineupEntry {
            lane_idx,
            runner_idx,
            object_id: MONRACE_OBJECT_ID_BASE + i32::try_from(lane_idx).unwrap_or(0),
            speeds,
            finish_time_sec,
        }
    });

    // Ensure deterministic strict ranking (tie-break by lane index).
    let mut order: [usize; LANE_COUNT] = std::array::from_fn(|i| i);
    order.sort_by(|&a, &b| {
        entries[a]
            .finish_time_sec
            .total_cmp(&entries[b].finish_time_sec)
            .then_with(|| a.cmp(&b))
    });
    let winner_lane = u8::try_from(order[0] + 1).unwrap_or(1);
    let runner_up_lane = u8::try_from(order[1] + 1).unwrap_or(2);

    // Re-verify lane_idx matches array slot.
    for (idx, entry) in entries.iter_mut().enumerate() {
        entry.lane_idx = idx;
    }

    (entries, winner_lane, runner_up_lane)
}

/// Overflow-safe pari-mutuel payout in `i128`:
/// `floor(bet_amount * total_pool * return_rate_pct / (100 * winning_total))`.
///
/// The sum of floored payouts across all winning tickets never exceeds
/// `floor(total_pool * return_rate_pct / 100)`, preventing money creation.
pub(super) fn calculate_pari_mutuel_payout(
    bet_amount: u64,
    total_pool: u64,
    winning_total: u64,
    return_rate_pct: u64,
) -> Result<u64, RaceError> {
    if bet_amount == 0 {
        return Err(RaceError::ZeroAmount);
    }
    if winning_total == 0 {
        return Ok(0);
    }
    if bet_amount > winning_total || winning_total > total_pool {
        return Err(RaceError::BetExceedsPool);
    }
    let rate = return_rate_pct.min(100);
    let num = i128::from(bet_amount)
        .checked_mul(i128::from(total_pool))
        .and_then(|v| v.checked_mul(i128::from(rate)))
        .ok_or(RaceError::Overflow)?;
    let den = i128::from(winning_total)
        .checked_mul(100_i128)
        .ok_or(RaceError::Overflow)?;
    let payout = num / den;
    u64::try_from(payout).map_err(|_| RaceError::Overflow)
}

/// Returns display odds in hundredths (`250` = `2.50x`), floored at `100` (`1.00x`).
/// Falls back to the runner's historical win rate when its lane has no bets yet.
pub(super) fn calculate_odds_hundredths(
    total_pool: u64,
    lane_bet_total: u64,
    return_rate_pct: u64,
    runner_win_pct: u64,
) -> u64 {
    let rate = i128::from(return_rate_pct.min(100));
    if lane_bet_total > 0 && total_pool >= lane_bet_total {
        let num = i128::from(total_pool) * rate;
        let den = i128::from(lane_bet_total);
        return u64::try_from((num / den).max(100)).unwrap_or(u64::MAX);
    }
    let win_pct = i128::from(runner_win_pct.clamp(1, 100));
    let num = rate * 100_i128;
    u64::try_from((num / win_pct).max(100)).unwrap_or(u64::MAX)
}

pub(super) fn is_near_monrace_track(x: f64, y: f64) -> bool {
    let dx = x - f64::from(MONRACE_CENTER_X);
    let dy = y - f64::from(MONRACE_CENTER_Y);
    dx.hypot(dy) <= MONRACE_BROADCAST_RADIUS
}

impl Default for MonRaceManager {
    fn default() -> Self {
        Self::new(DEFAULT_SEED, 0)
    }
}

impl MonRaceManager {
    pub(super) fn new(seed: u64, start_ms: u64) -> Self {
        let race_number = 1;
        let (lineup, winner_lane, runner_up_lane) = build_lineup(seed, race_number);
        Self {
            seed,
            race_number,
            phase: RacePhase::Betting,
            phase_ends_ms: start_ms.saturating_add(RacePhase::Betting.duration_ms()),
            lineup,
            winner_lane,
            runner_up_lane,
            single_lane_bets: [0; LANE_COUNT],
            double_pair_bets: BTreeMap::new(),
            single_pool: 0,
            double_pool: 0,
            single_paid: 0,
            double_paid: 0,
            viewers: HashSet::new(),
            last_broadcast_key: None,
            player_tickets: BTreeMap::new(),
            next_ticket_id: 1,
        }
    }

    /// Advances the state machine to `now_ms` in `O(1)` time across arbitrary
    /// idle gaps, calling `build_lineup()` at most once even across years of
    /// skipped cycles. Returns `true` if at least one phase transition occurred.
    pub(super) fn advance_to(&mut self, now_ms: u64) -> bool {
        if now_ms < self.phase_ends_ms {
            return false;
        }
        let mut wrapped = false;
        // Finish the remaining phases of the current race (at most 5 steps, no lineup rebuild).
        for _ in 0..5 {
            if now_ms < self.phase_ends_ms {
                break;
            }
            let next_phase = self.phase.next();
            let boundary_ms = self.phase_ends_ms;
            self.phase = next_phase;
            self.phase_ends_ms = boundary_ms.saturating_add(next_phase.duration_ms());
            if next_phase == RacePhase::Betting {
                self.race_number = self.race_number.saturating_add(1);
                wrapped = true;
                // Jump over all remaining full 720s cycles in O(1).
                let full_cycles = now_ms.saturating_sub(boundary_ms) / CYCLE_MS;
                if full_cycles > 0 {
                    self.race_number = self.race_number.saturating_add(full_cycles);
                    let cycle_start = boundary_ms.saturating_add(full_cycles.saturating_mul(CYCLE_MS));
                    self.phase_ends_ms = cycle_start.saturating_add(RacePhase::Betting.duration_ms());
                }
                // Step remaining sub-cycle offset (at most 4 phases).
                for _ in 0..4 {
                    if now_ms < self.phase_ends_ms || self.phase_ends_ms == u64::MAX {
                        break;
                    }
                    let p = self.phase.next();
                    self.phase = p;
                    self.phase_ends_ms = self.phase_ends_ms.saturating_add(p.duration_ms());
                }
                break;
            }
            if self.phase_ends_ms == u64::MAX {
                break;
            }
        }
        if wrapped {
            let (lineup, winner_lane, runner_up_lane) = build_lineup(self.seed, self.race_number);
            self.lineup = lineup;
            self.winner_lane = winner_lane;
            self.runner_up_lane = runner_up_lane;
            self.single_lane_bets = [0; LANE_COUNT];
            self.double_pair_bets.clear();
            self.single_pool = 0;
            self.double_pool = 0;
            self.single_paid = 0;
            self.double_paid = 0;
            self.player_tickets.clear();
        }
        true
    }

    pub(super) fn build_mon_race_entries(&self) -> [MonRaceEntry; LANE_COUNT] {
        std::array::from_fn(|i| {
            let entry = &self.lineup[i];
            let track = &TRACKS[i];
            let runner = &RUNNERS[entry.runner_idx];
            MonRaceEntry {
                object_id: entry.object_id,
                npc_id: MONRACE_NPC_WIRE_OFFSET + runner.npc_id,
                origin_x: track.origin_x,
                origin_y: track.origin_y,
                origin_z: track.origin_z,
                end_x: track.end_x,
                end_y: track.end_y,
                end_z: track.end_z,
                collision_height: runner.collision_height,
                collision_radius: runner.collision_radius,
                lane_id: track.lane_id,
                speeds: entry.speeds,
                trailer: 0,
            }
        })
    }

    pub(super) fn encode_phase_packet(&self) -> Vec<u8> {
        let (u1, u2) = self.phase.wire_codes();
        let entries = self.build_mon_race_entries();
        encode_mon_race_info(u1, u2, &entries)
    }

    fn valid_lane(lane: u8) -> bool {
        (1..=LANE_COUNT).contains(&usize::from(lane))
    }

    pub(super) fn place_bet(&mut self, kind: TicketKind, amount: u64) -> Result<RaceTicket, RaceError> {
        if self.phase != RacePhase::Betting {
            return Err(RaceError::BettingClosed);
        }
        if amount == 0 {
            return Err(RaceError::ZeroAmount);
        }
        match kind {
            TicketKind::Single { lane } => {
                if !Self::valid_lane(lane) {
                    return Err(RaceError::InvalidLane);
                }
                let next_pool = self.single_pool.checked_add(amount).ok_or(RaceError::Overflow)?;
                let idx = usize::from(lane - 1);
                let next_lane = self.single_lane_bets[idx]
                    .checked_add(amount)
                    .ok_or(RaceError::Overflow)?;
                self.single_pool = next_pool;
                self.single_lane_bets[idx] = next_lane;
            }
            TicketKind::Double { first, second } => {
                if !Self::valid_lane(first) || !Self::valid_lane(second) || first == second {
                    return Err(RaceError::InvalidLane);
                }
                let next_pool = self.double_pool.checked_add(amount).ok_or(RaceError::Overflow)?;
                let prev = self.double_pair_bets.get(&(first, second)).copied().unwrap_or(0);
                let next_pair = prev.checked_add(amount).ok_or(RaceError::Overflow)?;
                self.double_pool = next_pool;
                self.double_pair_bets.insert((first, second), next_pair);
            }
        }
        Ok(RaceTicket {
            race_number: self.race_number,
            kind,
            amount,
            claimed: false,
        })
    }

    pub(super) fn settle_ticket(&mut self, ticket: &mut RaceTicket) -> Result<u64, RaceError> {
        if ticket.claimed {
            return Err(RaceError::AlreadyClaimed);
        }
        if ticket.race_number != self.race_number {
            return Err(RaceError::WrongRace);
        }
        if self.phase != RacePhase::Finished {
            return Err(RaceError::RaceNotFinished);
        }
        let payout = match ticket.kind {
            TicketKind::Single { lane } => {
                if lane != self.winner_lane {
                    0
                } else {
                    let win_total = self.single_lane_bets[(lane - 1) as usize];
                    let raw = calculate_pari_mutuel_payout(
                        ticket.amount,
                        self.single_pool,
                        win_total,
                        RETURN_RATE_PCT,
                    )?;
                    let max_net = (u128::from(self.single_pool) * u128::from(RETURN_RATE_PCT)) / 100;
                    let remaining = u64::try_from(max_net.saturating_sub(u128::from(self.single_paid))).unwrap_or(u64::MAX);
                    let capped = raw.min(remaining);
                    self.single_paid = self.single_paid.saturating_add(capped);
                    capped
                }
            }
            TicketKind::Double { first, second } => {
                if first != self.winner_lane || second != self.runner_up_lane {
                    0
                } else {
                    let win_total = self
                        .double_pair_bets
                        .get(&(first, second))
                        .copied()
                        .unwrap_or(0);
                    let raw = calculate_pari_mutuel_payout(
                        ticket.amount,
                        self.double_pool,
                        win_total,
                        RETURN_RATE_PCT,
                    )?;
                    let max_net = (u128::from(self.double_pool) * u128::from(RETURN_RATE_PCT)) / 100;
                    let remaining = u64::try_from(max_net.saturating_sub(u128::from(self.double_paid))).unwrap_or(u64::MAX);
                    let capped = raw.min(remaining);
                    self.double_paid = self.double_paid.saturating_add(capped);
                    capped
                }
            }
        };
        ticket.claimed = true;
        Ok(payout)
    }

    pub(super) fn lane_odds_hundredths(&self, lane: u8) -> Result<u64, RaceError> {
        if !Self::valid_lane(lane) {
            return Err(RaceError::InvalidLane);
        }
        let idx = (lane - 1) as usize;
        let runner = &RUNNERS[self.lineup[idx].runner_idx];
        let win_pct = if runner.initial_run_count > 0 {
            (u64::from(runner.initial_win_count) * 100) / u64::from(runner.initial_run_count)
        } else {
            u64::from(runner.initial_win)
        };
        Ok(calculate_odds_hundredths(
            self.single_pool,
            self.single_lane_bets[idx],
            RETURN_RATE_PCT,
            win_pct,
        ))
    }
}

/// Ticks the Monster Derby Track stored on `state.sim.monrace` and emits
/// `MonRaceInfo (0xdd)` only to players near `(12_661, 183_400)`. Returns
/// immediately with zero allocations when no online player is within range.
pub(super) fn tick_monrace(state: &mut WorldState, now_ms: u64, outbound: &mut Vec<OutboundCmd>) {
    let mut nearby: Vec<u64> = Vec::new();
    for (&conn_id, session) in &state.sessions {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        let Ok(entity_id) = u32::try_from(actor.char_id) else {
            continue;
        };
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            continue;
        };
        if is_near_monrace_track(f64::from(snap.x), f64::from(snap.y)) {
            nearby.push(conn_id);
        }
    }
    if nearby.is_empty() {
        state.sim.monrace.viewers.clear();
        return;
    }

    let (pkt, recipients): (Vec<u8>, Vec<u64>) = {
        let mgr = &mut state.sim.monrace;
        let _ = mgr.advance_to(now_ms);
        let cur_key = (mgr.race_number, mgr.phase);
        let phase_changed = mgr.last_broadcast_key != Some(cur_key);
        let mut next_viewers = HashSet::with_capacity(nearby.len());
        let mut targets = Vec::new();
        for conn_id in nearby {
            let is_new = !mgr.viewers.contains(&conn_id);
            next_viewers.insert(conn_id);
            if phase_changed || is_new {
                targets.push(conn_id);
            }
        }
        mgr.viewers = next_viewers;
        if targets.is_empty() {
            return;
        }
        mgr.last_broadcast_key = Some(cur_key);
        (mgr.encode_phase_packet(), targets)
    };

    for conn_id in recipients {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

fn nearby_race_manager(state: &WorldState, conn_id: u64) -> Option<(i64, u32)> {
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld {
        return None;
    }
    let actor = session.actor.as_ref()?;
    let talk = session.active_npc_talk.as_ref()?;
    if talk.self_id != RACE_MANAGER_NPC_ID {
        return None;
    }
    let npc = state.npc_world.npcs.get(&talk.object_id)?;
    if npc.dead || npc.template.self_id != RACE_MANAGER_NPC_ID {
        return None;
    }
    let psnap = state.hot_world.get_entity(actor.char_id as u32)?;
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let nsnap = state.hot_world.get_entity(talk.object_id)?;
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = (f64::from(psnap.z) - f64::from(nsnap.z)).abs();
    let max_r = super::npc_dialog::TALK_RANGE;
    (dx * dx + dy * dy <= max_r * max_r && dz <= max_r).then_some((actor.char_id, talk.object_id))
}

fn render_monrace_menu(mgr: &MonRaceManager, char_id: i64, notice: &str) -> String {
    let phase_label = match mgr.phase {
        RacePhase::Betting => "Betting Open",
        RacePhase::Closed => "Betting Closed",
        RacePhase::Running => "Race Running",
        RacePhase::Finished => "Finished (Claim Payouts)",
        RacePhase::Cooldown => "Preparing Next Race",
    };
    let mut html = format!(
        "<html><body>Race Manager:<br>Race #{} - <font color=\"LEVEL\">{phase_label}</font><br>",
        mgr.race_number
    );
    if !notice.is_empty() {
        html.push_str(&format!("<font color=\"LEVEL\">{}</font><br>", super::npc_dialog::html_esc(notice)));
    }
    html.push_str("<br>Single-Win Lanes (70% pari-mutuel pool):<br>");
    for lane in 1..=LANE_COUNT as u8 {
        let entry = &mgr.lineup[usize::from(lane - 1)];
        let runner = &RUNNERS[entry.runner_idx];
        let odds = mgr.lane_odds_hundredths(lane).unwrap_or(100);
        let pool_bet = mgr.single_lane_bets[usize::from(lane - 1)];
        html.push_str(&format!(
            "Lane {lane} (Runner #{}, NPC {}): {}.{:02}x [pool {}] ",
            runner.runner_id,
            runner.npc_id,
            odds / 100,
            odds % 100,
            pool_bet
        ));
        if mgr.phase == RacePhase::Betting {
            html.push_str(&format!(
                "<a action=\"bypass -h _mrbu01 bet {lane} 100\">100</a> | \
                 <a action=\"bypass -h _mrbu01 bet {lane} 1000\">1k</a> | \
                 <a action=\"bypass -h _mrbu01 bet {lane} 10000\">10k</a>"
            ));
        }
        html.push_str("<br>");
    }
    if mgr.phase == RacePhase::Finished {
        html.push_str(&format!(
            "<br>Winner: Lane {} | Runner-up: Lane {}<br>",
            mgr.winner_lane, mgr.runner_up_lane
        ));
    }
    let my_tickets: Vec<(u64, RaceTicket)> = mgr
        .player_tickets
        .iter()
        .filter(|(_, (owner, _))| *owner == char_id)
        .map(|(&tid, &(_, t))| (tid, t))
        .collect();
    if !my_tickets.is_empty() {
        html.push_str("<br>Your Tickets:<br>");
        for (tid, t) in my_tickets {
            let desc = match t.kind {
                TicketKind::Single { lane } => format!("Lane {lane}"),
                TicketKind::Double { first, second } => format!("{first}-{second}"),
            };
            let state_txt = if t.claimed {
                "Claimed".to_string()
            } else if mgr.phase == RacePhase::Finished && t.race_number == mgr.race_number {
                format!("<a action=\"bypass -h _mrbu01 claim {tid}\">Claim</a>")
            } else {
                "Active".to_string()
            };
            html.push_str(&format!(
                "#{tid} Race {} ({desc}, {} Adena): {state_txt}<br>",
                t.race_number, t.amount
            ));
        }
    }
    html.push_str("<br><a action=\"bypass -h _mrbu01 odds\">Refresh Odds</a></body></html>");
    html
}

/// Opens the Monster Derby Track Race Manager (`7995`) greeting dialog.
pub(super) fn on_npc_talk_monrace(
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if npc_self_id != RACE_MANAGER_NPC_ID {
        return false;
    }
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.char_id)
    else {
        return false;
    };
    let now_ms = state.now_ms();
    state.sim.monrace.advance_to(now_ms);
    let html = render_monrace_menu(&state.sim.monrace, char_id, "");
    super::npc_dialog::send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

/// Handles Monster Derby Track ticket purchase and payout bypass (`_mrbu01`).
pub(super) fn handle_bypass_monrace(
    runtime: &super::GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, npc_obj_id)) = nearby_race_manager(state, conn_id) else {
        let fail = l2_c4_protocol::game_responses::encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let now_ms = state.now_ms();
    state.sim.monrace.advance_to(now_ms);
    let sub = parts.get(1).copied().unwrap_or("list");
    match sub {
        "" | "list" | "odds" => {
            let html = render_monrace_menu(&state.sim.monrace, char_id, "");
            super::npc_dialog::send_npc_html(
                &mut state.sessions,
                conn_id,
                npc_obj_id,
                &html,
                outbound,
            );
        }
        "bet" => {
            let (Some(lane), Some(amount)) = (
                parts.get(2).and_then(|s| s.parse::<u8>().ok()),
                parts.get(3).and_then(|s| s.parse::<u64>().ok()),
            ) else {
                let fail = l2_c4_protocol::game_responses::encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if amount == 0
                || amount > MAX_BET_AMOUNT
                || state.sim.monrace.phase != RacePhase::Betting
                || !MonRaceManager::valid_lane(lane)
            {
                let html = render_monrace_menu(
                    &state.sim.monrace,
                    char_id,
                    "Bet rejected: betting must be open with a valid lane (1-8) and amount.",
                );
                super::npc_dialog::send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    npc_obj_id,
                    &html,
                    outbound,
                );
                return;
            }
            let cur_count = state
                .sim
                .monrace
                .player_tickets
                .values()
                .filter(|(owner, t)| *owner == char_id && t.race_number == state.sim.monrace.race_number)
                .count();
            if cur_count >= MAX_TICKETS_PER_PLAYER_PER_RACE {
                let html = render_monrace_menu(
                    &state.sim.monrace,
                    char_id,
                    "Ticket limit reached for this race.",
                );
                super::npc_dialog::send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    npc_obj_id,
                    &html,
                    outbound,
                );
                return;
            }
            let lane_idx = usize::from(lane - 1);
            if state.sim.monrace.single_pool.checked_add(amount).is_none()
                || state.sim.monrace.single_lane_bets[lane_idx]
                    .checked_add(amount)
                    .is_none()
            {
                let fail = l2_c4_protocol::game_responses::encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let amount_i64 = match i64::try_from(amount) {
                Ok(v) => v,
                Err(_) => {
                    let fail = l2_c4_protocol::game_responses::encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            };
            let Ok(mut st) = runtime.store.lock() else {
                let fail = l2_c4_protocol::game_responses::encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let debit_res = st.debit_character_adena_atomic(char_id, amount_i64);
            drop(st);
            if debit_res.is_err() {
                let html = render_monrace_menu(
                    &state.sim.monrace,
                    char_id,
                    "Not enough Adena to buy that ticket.",
                );
                super::npc_dialog::send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    npc_obj_id,
                    &html,
                    outbound,
                );
                return;
            }
            match state
                .sim
                .monrace
                .place_bet(TicketKind::Single { lane }, amount)
            {
                Ok(ticket) => {
                    let tid = state.sim.monrace.next_ticket_id;
                    state.sim.monrace.next_ticket_id = tid.saturating_add(1);
                    state.sim.monrace.player_tickets.insert(tid, (char_id, ticket));
                    if super::items::refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        true,
                        false,
                        true,
                        outbound,
                    )
                    .is_none()
                    {
                        eprintln!("[monrace] failed to refresh actor {char_id} after bet");
                    }
                    let html = render_monrace_menu(
                        &state.sim.monrace,
                        char_id,
                        &format!("Purchased ticket #{tid} on Lane {lane} for {amount} Adena."),
                    );
                    super::npc_dialog::send_npc_html(
                        &mut state.sessions,
                        conn_id,
                        npc_obj_id,
                        &html,
                        outbound,
                    );
                }
                Err(_) => {
                    match runtime.store.lock() {
                        Ok(mut st) => {
                            if let Err(err) = st.credit_character_adena_atomic(char_id, amount_i64) {
                                eprintln!(
                                    "[monrace] failed to refund {amount_i64} Adena to char {char_id}: {err}"
                                );
                            }
                        }
                        Err(_) => eprintln!(
                            "[monrace] store lock poisoned while refunding {amount_i64} Adena to char {char_id}"
                        ),
                    }
                    let fail = l2_c4_protocol::game_responses::encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                }
            }
        }
        "claim" => {
            let Some(ticket_id) = parts.get(2).and_then(|s| s.parse::<u64>().ok()) else {
                let fail = l2_c4_protocol::game_responses::encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let prev_single_paid = state.sim.monrace.single_paid;
            let prev_double_paid = state.sim.monrace.double_paid;
            let mut ticket_copy = match state.sim.monrace.player_tickets.get(&ticket_id) {
                Some(&(owner, t)) if owner == char_id => t,
                _ => {
                    let fail = l2_c4_protocol::game_responses::encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            };
            let Ok(payout) = state.sim.monrace.settle_ticket(&mut ticket_copy) else {
                let html = render_monrace_menu(
                    &state.sim.monrace,
                    char_id,
                    "Ticket cannot be claimed right now.",
                );
                super::npc_dialog::send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    npc_obj_id,
                    &html,
                    outbound,
                );
                return;
            };
            if payout > 0 {
                let Ok(payout_i64) = i64::try_from(payout) else {
                    state.sim.monrace.single_paid = prev_single_paid;
                    state.sim.monrace.double_paid = prev_double_paid;
                    let fail = l2_c4_protocol::game_responses::encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                let credited = runtime
                    .store
                    .lock()
                    .ok()
                    .is_some_and(|mut st| st.credit_character_adena_atomic(char_id, payout_i64).is_ok());
                if !credited {
                    state.sim.monrace.single_paid = prev_single_paid;
                    state.sim.monrace.double_paid = prev_double_paid;
                    let fail = l2_c4_protocol::game_responses::encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            }
            if let Some(slot) = state.sim.monrace.player_tickets.get_mut(&ticket_id) {
                slot.1 = ticket_copy;
            }
            if payout > 0
                && super::items::refresh_actor_equipment_and_stats(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    true,
                    false,
                    true,
                    outbound,
                )
                .is_none()
            {
                eprintln!("[monrace] failed to refresh actor {char_id} after claim");
            }
            let notice = if payout > 0 {
                format!("Claimed ticket #{ticket_id}: paid {payout} Adena.")
            } else {
                format!("Ticket #{ticket_id} did not win.")
            };
            let html = render_monrace_menu(&state.sim.monrace, char_id, &notice);
            super::npc_dialog::send_npc_html(
                &mut state.sessions,
                conn_id,
                npc_obj_id,
                &html,
                outbound,
            );
        }
        _ => {
            let fail = l2_c4_protocol::game_responses::encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::wire::PacketReader;

    #[test]
    fn canonical_tracks_and_runners_are_complete_and_unique() {
        assert_eq!(TRACKS.len(), 8);
        assert_eq!(RUNNERS.len(), 24);
        assert_eq!(RETURN_RATE_PCT, 70);
        assert_eq!(RESIDENCE_ID, 2);
        assert_eq!(ITEM_TICKET_SINGLE, 4443);
        assert_eq!(ITEM_TICKET_DOUBLE, 4444);

        let mut seen_runner_ids = HashSet::new();
        let mut seen_npc_ids = HashSet::new();
        for r in &RUNNERS {
            assert!(seen_runner_ids.insert(r.runner_id));
            assert!(seen_npc_ids.insert(r.npc_id));
            assert!(r.min_speed > 0 && r.max_speed >= r.min_speed);
            assert!(r.collision_radius > 0.0 && r.collision_height > 0.0);
        }
        for (i, t) in TRACKS.iter().enumerate() {
            assert_eq!(t.lane_id, i as i32);
            assert!(is_near_monrace_track(f64::from(t.origin_x), f64::from(t.origin_y)));
            assert!(is_near_monrace_track(f64::from(t.end_x), f64::from(t.end_y)));
            assert_eq!(t.origin_x - t.end_x, 2_000);
        }
        assert!(!is_near_monrace_track(0.0, 0.0));
        assert!(!is_near_monrace_track(-96_622.0, 261_660.0));
    }

    #[test]
    fn state_machine_cycles_all_five_phases_and_resets_deterministically() {
        let mut mgr = MonRaceManager::new(42, 1_000);
        assert_eq!(mgr.race_number, 1);
        assert_eq!(mgr.phase, RacePhase::Betting);
        assert_eq!(mgr.phase.wire_codes(), (0, 0));

        // 8 distinct runners selected from the 24 templates.
        let mut picked = HashSet::new();
        for e in &mgr.lineup {
            assert!(picked.insert(e.runner_idx));
            assert!(e.speeds.iter().all(|&s| s > 0));
        }
        assert_eq!(picked.len(), 8);
        assert!((1..=8).contains(&mgr.winner_lane));
        assert!((1..=8).contains(&mgr.runner_up_lane));
        assert_ne!(mgr.winner_lane, mgr.runner_up_lane);

        let mut t = 1_000u64;
        for expected in [
            RacePhase::Closed,
            RacePhase::Running,
            RacePhase::Finished,
            RacePhase::Cooldown,
            RacePhase::Betting,
        ] {
            t += mgr.phase.duration_ms();
            assert!(mgr.advance_to(t));
            assert_eq!(mgr.phase, expected);
        }
        assert_eq!(mgr.race_number, 2);

        // Same seed + race number yields identical lineup and finish order.
        let mut replay = MonRaceManager::new(42, 1_000);
        replay.advance_to(t);
        assert_eq!(mgr.lineup, replay.lineup);
        assert_eq!(mgr.winner_lane, replay.winner_lane);
        assert_eq!(mgr.runner_up_lane, replay.runner_up_lane);
    }

    #[test]
    fn mon_race_info_packet_round_trips_all_eight_lanes() {
        let mut mgr = MonRaceManager::new(99, 0);
        for (phase, exp_u1, exp_u2) in [
            (RacePhase::Betting, 0, 0),
            (RacePhase::Closed, 1, 0),
            (RacePhase::Running, 1, 1),
            (RacePhase::Finished, 2, 2),
            (RacePhase::Cooldown, -1, -1),
        ] {
            mgr.phase = phase;
            let pkt = mgr.encode_phase_packet();
            let mut r = PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(0xdd));
            assert_eq!(r.read_d().unwrap(), exp_u1);
            assert_eq!(r.read_d().unwrap(), exp_u2);
            assert_eq!(r.read_d().unwrap(), LANE_COUNT as i32);
            for i in 0..LANE_COUNT {
                let entry = &mgr.lineup[i];
                let runner = &RUNNERS[entry.runner_idx];
                let track = &TRACKS[i];
                assert_eq!(r.read_d().unwrap(), MONRACE_OBJECT_ID_BASE + i as i32);
                assert_eq!(r.read_d().unwrap(), MONRACE_NPC_WIRE_OFFSET + runner.npc_id);
                assert_eq!(r.read_d().unwrap(), track.origin_x);
                assert_eq!(r.read_d().unwrap(), track.origin_y);
                assert_eq!(r.read_d().unwrap(), track.origin_z);
                assert_eq!(r.read_d().unwrap(), track.end_x);
                assert_eq!(r.read_d().unwrap(), track.end_y);
                assert_eq!(r.read_d().unwrap(), track.end_z);
                assert_eq!(r.read_f().unwrap(), runner.collision_height);
                assert_eq!(r.read_f().unwrap(), runner.collision_radius);
                assert_eq!(r.read_d().unwrap(), track.lane_id);
                assert_eq!(r.read_b(SPEED_STEPS).unwrap(), &entry.speeds);
                assert_eq!(r.read_d().unwrap(), 0);
            }
            let tail_len = r.remaining();
            assert_eq!(pkt.len() % 8, 0, "MonRaceInfo must use finish(true) 8B checksum alignment");
            let expected_finish = ((r.offset() + 4) + 7) & !7;
            assert_eq!(pkt.len(), expected_finish);
            assert!(tail_len < 12, "unexpected trailing bytes: {tail_len}");
            assert!(r.read_b(tail_len).unwrap().iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn pari_mutuel_payout_is_overflow_safe_and_never_creates_money() {
        // Basic 70% return rate split across 3 equal winning tickets plus losing bets.
        let mut mgr = MonRaceManager::new(7, 0);
        let w = mgr.winner_lane;
        let loser = if w == 1 { 2 } else { 1 };
        let mut t1 = mgr.place_bet(TicketKind::Single { lane: w }, 100).unwrap();
        let mut t2 = mgr.place_bet(TicketKind::Single { lane: w }, 100).unwrap();
        let mut t3 = mgr.place_bet(TicketKind::Single { lane: w }, 100).unwrap();
        let mut t_lose = mgr.place_bet(TicketKind::Single { lane: loser }, 700).unwrap();

        // Wrong phase & invalid lane guards.
        assert_eq!(mgr.settle_ticket(&mut t1), Err(RaceError::RaceNotFinished));
        assert_eq!(mgr.place_bet(TicketKind::Single { lane: 0 }, 10), Err(RaceError::InvalidLane));
        assert_eq!(mgr.place_bet(TicketKind::Single { lane: 9 }, 10), Err(RaceError::InvalidLane));
        assert_eq!(mgr.place_bet(TicketKind::Double { first: 2, second: 2 }, 10), Err(RaceError::InvalidLane));
        assert_eq!(mgr.place_bet(TicketKind::Single { lane: w }, 0), Err(RaceError::ZeroAmount));

        // Display odds use pool when bet exists (1000 * 70 / 300 = 233 => 2.33x).
        assert_eq!(mgr.lane_odds_hundredths(w).unwrap(), 233);

        // Advance to Finished: betting closed, payouts strictly bounded by 700 Adena net pool.
        let t_closed = BETTING_DURATION_MS;
        mgr.advance_to(t_closed);
        assert_eq!(mgr.phase, RacePhase::Closed);
        assert_eq!(mgr.place_bet(TicketKind::Single { lane: w }, 10), Err(RaceError::BettingClosed));

        mgr.advance_to(t_closed + CLOSED_DURATION_MS + RUNNING_DURATION_MS);
        assert_eq!(mgr.phase, RacePhase::Finished);
        let p1 = mgr.settle_ticket(&mut t1).unwrap();
        let p2 = mgr.settle_ticket(&mut t2).unwrap();
        let p3 = mgr.settle_ticket(&mut t3).unwrap();
        let pl = mgr.settle_ticket(&mut t_lose).unwrap();
        assert_eq!(pl, 0);
        assert_eq!((p1, p2, p3), (233, 233, 233));
        assert!(p1 + p2 + p3 <= 700);
        assert_eq!(mgr.settle_ticket(&mut t1), Err(RaceError::AlreadyClaimed));

        // Large u64 values above i64::MAX stay exact in i128 without overflow;
        // astronomical values beyond i128::MAX return Err(Overflow) instead of panicking.
        let large_bet: u64 = 10_000_000_000_000_000; // 10^16 (> i32::MAX max Adena)
        let large_pool: u64 = 25_000_000_000_000_000;
        let large_payout = calculate_pari_mutuel_payout(large_bet, large_pool, large_bet, 70).unwrap();
        assert_eq!(large_payout, (u128::from(large_pool) * 70 / 100) as u64);
        assert_eq!(
            calculate_pari_mutuel_payout(u64::MAX / 2, u64::MAX, u64::MAX / 2, 70),
            Err(RaceError::Overflow)
        );
        assert_eq!(calculate_pari_mutuel_payout(10, 100, 0, 70), Ok(0));
        assert_eq!(
            calculate_pari_mutuel_payout(101, 200, 100, 70),
            Err(RaceError::BetExceedsPool)
        );
    }

    #[test]
    fn advance_to_skips_one_year_in_constant_time() {
        let start = 1_000u64;
        let one_year_ms = 31_536_000_000u64; // 43_800 exact 720s cycles
        assert_eq!(one_year_ms % CYCLE_MS, 0);
        let mut mgr = MonRaceManager::new(42, start);
        assert!(mgr.advance_to(start + one_year_ms));
        assert_eq!(mgr.race_number, 1 + one_year_ms / CYCLE_MS);
        assert_eq!(mgr.phase, RacePhase::Betting);
        assert_eq!(mgr.phase_ends_ms, start + one_year_ms + BETTING_DURATION_MS);

        // Jumping mid-cycle lands on the exact sub-phase.
        let mid_running = start + one_year_ms + CYCLE_MS + BETTING_DURATION_MS + CLOSED_DURATION_MS + 5_000;
        assert!(mgr.advance_to(mid_running));
        assert_eq!(mgr.race_number, 2 + one_year_ms / CYCLE_MS);
        assert_eq!(mgr.phase, RacePhase::Running);
        assert_eq!(
            mgr.phase_ends_ms,
            start + one_year_ms + CYCLE_MS + BETTING_DURATION_MS + CLOSED_DURATION_MS + RUNNING_DURATION_MS
        );
    }

    #[test]
    fn independent_managers_do_not_share_state() {
        let mut a = MonRaceManager::new(11, 0);
        let b = MonRaceManager::new(11, 0);
        let lane = a.winner_lane;
        let _ = a.place_bet(TicketKind::Single { lane }, 500).unwrap();
        assert_eq!(a.single_pool, 500);
        assert_eq!(b.single_pool, 0);
        a.advance_to(CYCLE_MS);
        assert_eq!(a.race_number, 2);
        assert_eq!(b.race_number, 1);
        assert_eq!(b.phase, RacePhase::Betting);
    }

    #[test]
    fn winning_racers_cross_finish_distance_within_running_phase() {
        let mut total_win_dist = 0u64;
        let trials = 200u64;
        for seed in 1..=trials {
            let mgr = MonRaceManager::new(seed, 0);
            let win_entry = &mgr.lineup[usize::from(mgr.winner_lane - 1)];
            let dist: u64 = win_entry.speeds.iter().map(|&s| u64::from(s)).sum();
            total_win_dist += dist;
        }
        let avg_win_dist = total_win_dist / trials;
        assert!(
            avg_win_dist >= 2_000,
            "expected average winning 20s distance >= 2000u, got {avg_win_dist}"
        );
    }
}
