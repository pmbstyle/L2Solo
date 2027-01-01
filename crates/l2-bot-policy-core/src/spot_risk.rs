#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernel for solo hunting spot risk, pressure windows,
//! step-counted death backoffs, outing spot marks, and leveling recovery.
//!
//! Parity-matched to the original `SpotRiskPolicy.js` semantics (including
//! `NaN` propagation, `Infinity` step horizons, and `MAX_SPOT_MARKS` /
//! `MAX_BACKOFFS` caps) with zero external dependencies and panic-free float
//! comparisons.

use std::collections::HashSet;

use crate::{f64_cmp_desc, js_max, js_min};

pub const MIN_DEATHS_AT_SPOT: u32 = 2;
pub const MIN_DEATH_RATE: f64 = 0.2;
pub const RISK_WINDOW_VERSION: u32 = 2;
pub const RISK_WINDOW_FIGHTS: u32 = 12;
pub const MAX_LOW_WIN_RATE: f64 = 0.25;
pub const BACKOFF_STEPS: f64 = 60.0;
pub const MAX_BACKOFF_STEPS: f64 = 360.0;
pub const MAX_BACKOFFS: usize = 8;
pub const MAX_FAILED_HUNTS: f64 = 3.0;
pub const FAILED_HUNT_RECOVERY_WINS: f64 = 3.0;
pub const MAX_SPOT_MARKS: usize = 8;
pub const MIGRATION_STEP_MS: f64 = 60000.0;

pub const OUTING: &[&str] = &[
    "arrived_town",
    "arrived_town:own",
    "died",
    "gear_changed",
    "grade_changed",
];

#[inline]
pub fn normalized_spot_id(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[inline]
pub fn step_count(raw_step: f64) -> f64 {
    let v = if raw_step.is_nan() { 0.0 } else { raw_step };
    js_max(0.0, v)
}

#[inline]
pub fn mark_active(until_step: f64, raw_step: f64) -> bool {
    until_step > step_count(raw_step)
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowInput {
    pub spot_id: Option<String>,
    pub fights: f64,
    pub wins: f64,
    pub deaths: f64,
    pub unrecovered_deaths: f64,
    pub failed_hunts: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotPressure {
    pub spot_id: Option<String>,
    pub deaths: f64,
    pub fights: f64,
    pub wins: Option<f64>,
    pub death_rate: f64,
    pub win_rate: Option<f64>,
    pub reason: Option<String>,
}

pub fn pressure_for_window(input: &WindowInput) -> Option<SpotPressure> {
    let resolved = js_max(0.0, input.fights);
    let won = js_max(0.0, js_min(resolved, input.wins));
    let dead = js_max(0.0, input.deaths);
    let denom = js_max(1.0, resolved);
    let death_rate = dead / denom;
    let win_rate = won / denom;
    if (dead >= MIN_DEATHS_AT_SPOT as f64 && death_rate >= MIN_DEATH_RATE)
        || input.unrecovered_deaths >= MIN_DEATHS_AT_SPOT as f64
    {
        return Some(SpotPressure {
            spot_id: input.spot_id.clone(),
            deaths: js_max(dead, input.unrecovered_deaths),
            fights: resolved,
            wins: Some(won),
            death_rate,
            win_rate: Some(win_rate),
            reason: Some("death_pressure".to_string()),
        });
    }
    if resolved >= RISK_WINDOW_FIGHTS as f64 && win_rate <= MAX_LOW_WIN_RATE {
        return Some(SpotPressure {
            spot_id: input.spot_id.clone(),
            deaths: dead,
            fights: resolved,
            wins: Some(won),
            death_rate,
            win_rate: Some(win_rate),
            reason: Some("low_win_rate".to_string()),
        });
    }
    if input.failed_hunts >= MAX_FAILED_HUNTS {
        return Some(SpotPressure {
            spot_id: input.spot_id.clone(),
            deaths: dead,
            fights: resolved,
            wins: Some(won),
            death_rate,
            win_rate: Some(win_rate),
            reason: Some("failed_hunts".to_string()),
        });
    }
    None
}

#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "camelCase"))]
pub struct SpotRiskWindow {
    pub spot_id: Option<String>,
    pub version: f64,
    pub entered_at: f64,
    // Derived from enteredAt by the loader, not a field in the JS packet.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub entered_at_truthy: bool,
    pub deaths_at_entry: f64,
    pub fights_at_entry: f64,
    pub wins_at_entry: f64,
    pub window_fights: f64,
    pub window_wins: f64,
    pub window_deaths: f64,
    pub recovery_wins: f64,
    pub unrecovered_deaths: Option<f64>,
    pub failed_hunt_recovery_wins: f64,
    pub failed_hunts: f64,
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "std::ops::Not::not"))]
    pub item_hunt: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolveSample {
    pub spot_id: Option<String>,
    pub timestamp: f64,
    pub total_deaths: f64,
    pub total_fights: f64,
    pub total_wins: f64,
    pub fights: f64,
    pub wins: f64,
    pub deaths: f64,
    pub failed_hunts: f64,
    pub failed_hunts_truthy: bool,
    pub item_hunt: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecordResolveOutcome {
    Frozen,
    Updated(SpotRiskWindow),
}

pub fn record_resolve(previous: &SpotRiskWindow, sample: &ResolveSample) -> RecordResolveOutcome {
    let spot_id = normalized_spot_id(sample.spot_id.as_deref());
    let prev_spot_id = normalized_spot_id(previous.spot_id.as_deref());
    let same_spot = spot_id.is_some() && prev_spot_id.as_deref() == spot_id.as_deref();
    let same_v2 = same_spot && previous.version == RISK_WINDOW_VERSION as f64;

    if same_v2
        && pressure_for_window(&WindowInput {
            spot_id: spot_id.clone(),
            fights: previous.window_fights,
            wins: previous.window_wins,
            deaths: previous.window_deaths,
            unrecovered_deaths: previous.unrecovered_deaths.unwrap_or(0.0),
            failed_hunts: previous.failed_hunts,
        })
        .is_some()
    {
        return RecordResolveOutcome::Frozen;
    }

    let continue_window = same_v2 && previous.window_fights < RISK_WINDOW_FIGHTS as f64;
    let deaths = js_max(0.0, sample.deaths);
    let has_deaths = deaths != 0.0 && !deaths.is_nan();
    let wins = js_max(0.0, sample.wins);
    let fights = js_max(0.0, sample.fights);

    let recovery_wins = if has_deaths {
        0.0
    } else {
        js_min(
            RISK_WINDOW_FIGHTS as f64,
            if same_spot { previous.recovery_wins } else { 0.0 } + wins,
        )
    };
    let unrecovered_deaths = if recovery_wins >= RISK_WINDOW_FIGHTS as f64 {
        0.0
    } else {
        js_min(
            MIN_DEATHS_AT_SPOT as f64,
            if same_spot {
                previous.unrecovered_deaths.unwrap_or(previous.window_deaths)
            } else {
                0.0
            } + deaths,
        )
    };
    let failed_hunt_recovery_wins = if has_deaths || sample.failed_hunts_truthy {
        0.0
    } else {
        js_min(
            FAILED_HUNT_RECOVERY_WINS,
            if same_spot {
                previous.failed_hunt_recovery_wins
            } else {
                0.0
            } + wins,
        )
    };

    let entered_at = if same_v2 {
        if previous.entered_at_truthy || (previous.entered_at != 0.0 && !previous.entered_at.is_nan()) {
            previous.entered_at
        } else {
            sample.timestamp
        }
    } else {
        sample.timestamp
    };

    let (deaths_at_entry, fights_at_entry, wins_at_entry) = if same_v2 {
        (
            previous.deaths_at_entry,
            previous.fights_at_entry,
            previous.wins_at_entry,
        )
    } else {
        (
            js_max(0.0, sample.total_deaths),
            js_max(0.0, sample.total_fights),
            js_max(0.0, sample.total_wins),
        )
    };

    let (base_fights, base_wins, base_deaths) = if continue_window {
        (
            js_max(0.0, previous.window_fights),
            js_max(0.0, previous.window_wins),
            js_max(0.0, previous.window_deaths),
        )
    } else {
        (0.0, 0.0, 0.0)
    };

    let base_failed_hunts =
        if same_spot && failed_hunt_recovery_wins < FAILED_HUNT_RECOVERY_WINS && !has_deaths {
            previous.failed_hunts
        } else {
            0.0
        };
    let failed_hunts = js_min(
        MAX_FAILED_HUNTS,
        base_failed_hunts + js_max(0.0, sample.failed_hunts),
    );

    RecordResolveOutcome::Updated(SpotRiskWindow {
        version: RISK_WINDOW_VERSION as f64,
        spot_id,
        entered_at,
        entered_at_truthy: entered_at != 0.0 && !entered_at.is_nan(),
        deaths_at_entry,
        fights_at_entry,
        wins_at_entry,
        window_fights: base_fights + fights,
        window_wins: base_wins + wins,
        window_deaths: base_deaths + deaths,
        recovery_wins,
        unrecovered_deaths: Some(unrecovered_deaths),
        failed_hunt_recovery_wins,
        item_hunt: sample.item_hunt,
        failed_hunts,
    })
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpotRiskState {
    pub spot_id: Option<String>,
    pub stats_deaths: f64,
    pub stats_fights_resolved: f64,
    pub spot_risk: Option<SpotRiskWindow>,
}

fn item_hunt_death(state: &SpotRiskState, risk: &SpotRiskWindow, spot_id: &str) -> Option<SpotPressure> {
    if !risk.item_hunt {
        return None;
    }
    let deaths = js_max(0.0, state.stats_deaths - risk.deaths_at_entry);
    let fights = js_max(0.0, state.stats_fights_resolved - risk.fights_at_entry);
    let death_rate = deaths / js_max(1.0, fights);
    if deaths >= 1.0 && death_rate >= MIN_DEATH_RATE {
        Some(SpotPressure {
            spot_id: Some(spot_id.to_string()),
            deaths,
            fights,
            wins: Some(js_max(0.0, fights - deaths)),
            death_rate,
            win_rate: None,
            reason: Some("death_pressure".to_string()),
        })
    } else {
        None
    }
}

pub fn death_pressure(state: &SpotRiskState, spot_id_arg: Option<&str>) -> Option<SpotPressure> {
    let expected_spot_id = normalized_spot_id(spot_id_arg)?;
    let risk = state.spot_risk.as_ref()?;
    if normalized_spot_id(risk.spot_id.as_deref()).as_deref() != Some(expected_spot_id.as_str()) {
        return None;
    }

    if risk.version == RISK_WINDOW_VERSION as f64 {
        return item_hunt_death(state, risk, &expected_spot_id).or_else(|| {
            pressure_for_window(&WindowInput {
                spot_id: Some(expected_spot_id),
                fights: risk.window_fights,
                wins: risk.window_wins,
                deaths: risk.window_deaths,
                unrecovered_deaths: risk.unrecovered_deaths.unwrap_or(0.0),
                failed_hunts: risk.failed_hunts,
            })
        });
    }

    let deaths = js_max(0.0, state.stats_deaths - risk.deaths_at_entry);
    let fights = js_max(0.0, state.stats_fights_resolved - risk.fights_at_entry);
    let death_rate = deaths / js_max(1.0, fights);
    if deaths < MIN_DEATHS_AT_SPOT as f64 || death_rate < MIN_DEATH_RATE {
        return None;
    }
    Some(SpotPressure {
        spot_id: Some(expected_spot_id),
        deaths,
        fights,
        wins: None,
        death_rate,
        win_rate: None,
        reason: None,
    })
}

#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "camelCase"))]
pub struct HuntingRecovery {
    pub level_penalty: f64,
    pub clean_wins: f64,
    pub resume_exp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryState {
    pub in_party: bool,
    pub exp: f64,
    pub exp_before_death: f64,
    pub has_hunting_recovery: bool,
    pub existing_level_penalty: f64,
    pub existing_clean_wins: f64,
    pub existing_resume_exp: f64,
    pub risk_state: SpotRiskState,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecoveryForOut {
    Null,
    UseExisting,
    New(HuntingRecovery),
}

pub fn recovery_for(state: &RecoveryState) -> RecoveryForOut {
    if state.in_party {
        return RecoveryForOut::Null;
    }
    if state.has_hunting_recovery {
        return RecoveryForOut::UseExisting;
    }
    let deaths = state
        .risk_state
        .spot_risk
        .as_ref()
        .map(|r| r.unrecovered_deaths.unwrap_or(r.window_deaths))
        .unwrap_or(0.0);
    let has_deaths = deaths != 0.0 && !deaths.is_nan();
    if !has_deaths
        && death_pressure(&state.risk_state, state.risk_state.spot_id.as_deref()).is_none()
    {
        return RecoveryForOut::Null;
    }
    RecoveryForOut::New(HuntingRecovery {
        level_penalty: js_min(6.0, js_max(2.0, deaths * 2.0)),
        clean_wins: 0.0,
        resume_exp: js_max(state.exp, state.exp_before_death),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecoverySample {
    pub deaths_truthy: bool,
    pub wins: f64,
    pub exp: f64,
    pub exp_or_before_death: f64,
    pub pressure_truthy: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecordRecoveryOut {
    Null,
    Existing,
    UpdateExisting(HuntingRecovery),
    Replace(HuntingRecovery),
}

pub fn record_recovery(state: &RecoveryState, sample: &RecoverySample) -> RecordRecoveryOut {
    let base = recovery_for(state);
    let (is_existing, cur) = match base {
        RecoveryForOut::Null => (false, None),
        RecoveryForOut::UseExisting => (
            true,
            Some(HuntingRecovery {
                level_penalty: state.existing_level_penalty,
                clean_wins: state.existing_clean_wins,
                resume_exp: state.existing_resume_exp,
            }),
        ),
        RecoveryForOut::New(r) => (false, Some(r)),
    };

    if sample.deaths_truthy || sample.pressure_truthy {
        let cur_penalty = cur.as_ref().map(|r| r.level_penalty).unwrap_or(0.0);
        let cur_resume = cur.as_ref().map(|r| r.resume_exp).unwrap_or(0.0);
        let level_penalty = js_min(
            6.0,
            js_max(
                2.0,
                cur_penalty + if sample.deaths_truthy { 2.0 } else { 0.0 },
            ),
        );
        let resume_exp = js_max(cur_resume, sample.exp_or_before_death);
        return RecordRecoveryOut::Replace(HuntingRecovery {
            level_penalty,
            clean_wins: 0.0,
            resume_exp,
        });
    }

    if let Some(c) = cur {
        if c.level_penalty > 0.0 {
            let mut clean_wins = js_min(RISK_WINDOW_FIGHTS as f64, c.clean_wins + sample.wins);
            let mut level_penalty = c.level_penalty;
            if clean_wins >= RISK_WINDOW_FIGHTS as f64 && sample.exp >= c.resume_exp {
                level_penalty = js_max(0.0, level_penalty - 2.0);
                clean_wins = 0.0;
            }
            let updated = HuntingRecovery {
                level_penalty,
                clean_wins,
                resume_exp: c.resume_exp,
            };
            return if is_existing {
                RecordRecoveryOut::UpdateExisting(updated)
            } else {
                RecordRecoveryOut::Replace(updated)
            };
        }
        return if is_existing {
            RecordRecoveryOut::Existing
        } else {
            RecordRecoveryOut::Replace(c)
        };
    }

    RecordRecoveryOut::Null
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClockMarkIn {
    pub is_truthy: bool,
    pub has_until: bool,
    pub has_until_step: bool,
    pub until: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MigratedMarkItem {
    pub orig_idx: u32,
    pub new_until_step: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarksInStepsOut {
    pub changed: bool,
    pub items: Vec<MigratedMarkItem>,
}

#[inline]
fn is_clock_mark(entry: &ClockMarkIn) -> bool {
    entry.is_truthy && entry.has_until && !entry.has_until_step
}

pub fn marks_in_steps(entries: &[ClockMarkIn], now: f64, counter: f64) -> MarksInStepsOut {
    if !entries.iter().any(is_clock_mark) {
        return MarksInStepsOut {
            changed: false,
            items: Vec::new(),
        };
    }
    let mut items = Vec::with_capacity(entries.len());
    for (idx, entry) in entries.iter().enumerate() {
        if !is_clock_mark(entry) {
            if entry.is_truthy {
                items.push(MigratedMarkItem {
                    orig_idx: idx as u32,
                    new_until_step: None,
                });
            }
            continue;
        }
        let left = (js_max(0.0, entry.until - now) / MIGRATION_STEP_MS).ceil();
        if left > 0.0 {
            items.push(MigratedMarkItem {
                orig_idx: idx as u32,
                new_until_step: Some(counter + left),
            });
        }
    }
    MarksInStepsOut {
        changed: true,
        items,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BackoffEntryIn {
    pub spot_id: Option<String>,
    pub until_step: f64,
    pub started_at: f64,
    pub attempts: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveBackoffRef {
    pub orig_idx: u32,
    pub spot_id: String,
    pub until_step: f64,
}

pub fn active_backoffs(raw_step: f64, entries: &[BackoffEntryIn]) -> Vec<ActiveBackoffRef> {
    let mut out = Vec::new();
    for (idx, entry) in entries.iter().enumerate() {
        if let Some(spot_id) = normalized_spot_id(entry.spot_id.as_deref()) {
            if mark_active(entry.until_step, raw_step) {
                out.push(ActiveBackoffRef {
                    orig_idx: idx as u32,
                    spot_id,
                    until_step: entry.until_step,
                });
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct HolderState {
    pub risk_state: SpotRiskState,
    pub step_count_raw: f64,
    pub backoffs: Vec<BackoffEntryIn>,
    pub spot_marks: Vec<SpotMarkIn>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BackoffForStatesOut {
    None,
    Stored {
        state_idx: u32,
        entry_idx: u32,
        spot_id: String,
        until_step: f64,
    },
    Pressure(SpotPressure),
}

pub fn backoff_for_states(states: &[HolderState], spot_id: Option<&str>) -> BackoffForStatesOut {
    let Some(expected) = normalized_spot_id(spot_id) else {
        return BackoffForStatesOut::None;
    };

    let mut stored: Vec<(u32, u32, String, f64)> = Vec::new();
    for (s_idx, state) in states.iter().enumerate() {
        for active in active_backoffs(state.step_count_raw, &state.backoffs) {
            if active.spot_id == expected {
                stored.push((s_idx as u32, active.orig_idx, active.spot_id, active.until_step));
            }
        }
    }
    if !stored.is_empty() {
        stored.sort_by(|a, b| f64_cmp_desc(a.3, b.3));
        let (state_idx, entry_idx, spot_id, until_step) = stored.swap_remove(0);
        return BackoffForStatesOut::Stored {
            state_idx,
            entry_idx,
            spot_id,
            until_step,
        };
    }

    let mut pressures: Vec<SpotPressure> = states
        .iter()
        .filter_map(|state| death_pressure(&state.risk_state, Some(&expected)))
        .collect();
    if pressures.is_empty() {
        return BackoffForStatesOut::None;
    }
    pressures.sort_by(|a, b| {
        f64_cmp_desc(a.death_rate, b.death_rate).then_with(|| f64_cmp_desc(a.deaths, b.deaths))
    });
    BackoffForStatesOut::Pressure(pressures.swap_remove(0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct BackoffOrderItem {
    pub is_new: bool,
    pub orig_idx: u32,
    pub spot_id: String,
    pub until_step: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WithBackoffOut {
    pub next_spot_id: String,
    pub next_reason: String,
    pub next_attempts: f64,
    pub next_started_at: f64,
    pub next_until_step: f64,
    pub ordered: Vec<BackoffOrderItem>,
}

pub fn with_backoff(
    raw_step: f64,
    entries: &[BackoffEntryIn],
    backoff_spot_id: Option<&str>,
    backoff_started_at: Option<f64>,
    backoff_reason: Option<&str>,
    timestamp: f64,
) -> Option<WithBackoffOut> {
    let spot_id = normalized_spot_id(backoff_spot_id)?;

    let mut matching: Vec<&BackoffEntryIn> = entries
        .iter()
        .filter(|e| normalized_spot_id(e.spot_id.as_deref()).as_deref() == Some(spot_id.as_str()))
        .collect();
    matching.sort_by(|a, b| f64_cmp_desc(a.started_at, b.started_at));
    let prior = matching.first().copied();

    let continuing = prior.is_some_and(|p| {
        mark_active(p.until_step, raw_step) && p.started_at == backoff_started_at.unwrap_or(0.0)
    });
    let prior_attempts = match prior {
        Some(p) => js_max(1.0, p.attempts),
        None => 0.0,
    };
    let attempts = if continuing {
        prior_attempts
    } else {
        js_max(1.0, prior_attempts + 1.0)
    };
    let escalation_steps = js_min(
        MAX_BACKOFF_STEPS,
        BACKOFF_STEPS * 2.0_f64.powf(js_min(3.0, attempts - 1.0)),
    );
    let next_until_step = step_count(raw_step) + escalation_steps;
    let next_started_at = backoff_started_at.unwrap_or(timestamp);
    let next_reason = match backoff_reason {
        Some(r) if !r.is_empty() => r.to_string(),
        _ => "death_pressure".to_string(),
    };

    let mut combined: Vec<BackoffOrderItem> = active_backoffs(raw_step, entries)
        .into_iter()
        .filter(|e| e.spot_id != spot_id)
        .map(|e| BackoffOrderItem {
            is_new: false,
            orig_idx: e.orig_idx,
            spot_id: e.spot_id,
            until_step: e.until_step,
        })
        .collect();
    combined.push(BackoffOrderItem {
        is_new: true,
        orig_idx: 0,
        spot_id: spot_id.clone(),
        until_step: next_until_step,
    });
    combined.sort_by(|a, b| f64_cmp_desc(a.until_step, b.until_step));
    combined.truncate(MAX_BACKOFFS);

    Some(WithBackoffOut {
        next_spot_id: spot_id,
        next_reason,
        next_attempts: attempts,
        next_started_at,
        next_until_step,
        ordered: combined,
    })
}

#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "camelCase"))]
pub struct SpotMarkIn {
    #[cfg_attr(feature = "serde", serde(rename = "spotId"))]
    pub raw_spot_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotMarkOut {
    pub spot_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WithSpotMarkOut {
    pub kept_indices: Vec<u32>,
    pub dropped: bool,
    pub appended: Option<SpotMarkOut>,
}

pub fn spot_mark_indices(marks: &[SpotMarkIn]) -> Vec<u32> {
    marks
        .iter()
        .enumerate()
        .filter_map(|(i, m)| normalized_spot_id(Some(&m.raw_spot_id)).map(|_| i as u32))
        .collect()
}

pub fn with_spot_mark(marks: &[SpotMarkIn], spot_id: Option<&str>, reason: &str) -> WithSpotMarkOut {
    let id = normalized_spot_id(spot_id);
    let valid = spot_mark_indices(marks);
    let Some(id_str) = id else {
        return WithSpotMarkOut {
            kept_indices: valid,
            dropped: false,
            appended: None,
        };
    };
    let mut kept: Vec<u32> = valid
        .into_iter()
        .filter(|&i| marks[i as usize].raw_spot_id != id_str)
        .collect();
    let dropped = kept.len() >= MAX_SPOT_MARKS;
    if kept.len() >= MAX_SPOT_MARKS {
        let drain_count = kept.len() - (MAX_SPOT_MARKS - 1);
        kept.drain(..drain_count);
    }
    let clean_reason = if reason.is_empty() {
        "excluded".to_string()
    } else {
        reason.to_string()
    };
    WithSpotMarkOut {
        kept_indices: kept,
        dropped,
        appended: Some(SpotMarkOut {
            spot_id: id_str,
            reason: clean_reason,
        }),
    }
}

pub fn is_marked(marks: &[SpotMarkIn], raw_spot_id: &str) -> bool {
    spot_mark_indices(marks)
        .into_iter()
        .any(|i| marks[i as usize].raw_spot_id == raw_spot_id)
}

#[inline]
fn lifetime_includes(reason: &str, name: &str) -> bool {
    if reason == "spot_dangerous" && name == "party_left" {
        return true;
    }
    OUTING.contains(&name)
}

pub fn forget_indices(marks: &[SpotMarkIn], name: &str) -> Option<Vec<u32>> {
    let valid = spot_mark_indices(marks);
    let kept: Vec<u32> = valid
        .iter()
        .copied()
        .filter(|&i| !lifetime_includes(&marks[i as usize].reason, name))
        .collect();
    if kept.len() == valid.len() {
        None
    } else {
        Some(kept)
    }
}

fn add_exclusions(state: &HolderState, excluded: &mut HashSet<String>) -> f64 {
    let mut until_step = f64::INFINITY;
    for entry in active_backoffs(state.step_count_raw, &state.backoffs) {
        excluded.insert(entry.spot_id);
        until_step = js_min(until_step, entry.until_step);
    }
    if let Some(pressure) = death_pressure(&state.risk_state, state.risk_state.spot_id.as_deref()) {
        if let Some(sid) = pressure.spot_id {
            excluded.insert(sid);
        }
    }
    for i in spot_mark_indices(&state.spot_marks) {
        excluded.insert(state.spot_marks[i as usize].raw_spot_id.clone());
    }
    until_step
}

pub fn excluded_spot_ids_for_states(states: &[HolderState]) -> Vec<String> {
    let mut excluded = HashSet::new();
    for state in states {
        add_exclusions(state, &mut excluded);
    }
    excluded.into_iter().collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExclusionVersionOut {
    pub revision: String,
    pub until_step: f64,
}

pub fn exclusion_version(state: &HolderState) -> ExclusionVersionOut {
    let mut excluded = HashSet::new();
    let until_step = add_exclusions(state, &mut excluded);
    let mut sorted: Vec<String> = excluded.into_iter().collect();
    sorted.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    ExclusionVersionOut {
        revision: sorted.join(","),
        until_step,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HuntStateIn {
    pub recovery_state: RecoveryState,
    pub step_count_raw: f64,
    pub backoffs: Vec<BackoffEntryIn>,
    pub stats_fights_won: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HuntSampleIn {
    pub spot_id: Option<String>,
    pub item_hunt: bool,
    pub timestamp: f64,
    pub fights: f64,
    pub wins: f64,
    pub deaths: f64,
    pub exp: f64,
    pub exp_before_death_or_state_exp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordHuntOut {
    pub in_party: bool,
    pub spot_risk: RecordResolveOutcome,
    pub new_backoff_pressure: Option<SpotPressure>,
    pub backoff_update: Option<WithBackoffOut>,
    pub recovery: RecordRecoveryOut,
}

pub fn record_hunt(state: &HuntStateIn, sample: &HuntSampleIn) -> RecordHuntOut {
    if state.recovery_state.in_party {
        return RecordHuntOut {
            in_party: true,
            spot_risk: RecordResolveOutcome::Frozen,
            new_backoff_pressure: None,
            backoff_update: None,
            recovery: RecordRecoveryOut::Null,
        };
    }

    let spot_id = normalized_spot_id(sample.spot_id.as_deref());
    let deaths = js_max(0.0, sample.deaths);
    let fights = js_max(0.0, sample.fights);
    let wins = js_max(0.0, sample.wins);
    let failed_hunts = js_max(0.0, fights - wins - deaths);

    let prev_risk = state
        .recovery_state
        .risk_state
        .spot_risk
        .clone()
        .unwrap_or_default();
    let spot_risk_outcome = record_resolve(
        &prev_risk,
        &ResolveSample {
            spot_id: spot_id.clone(),
            timestamp: sample.timestamp,
            total_deaths: state.recovery_state.risk_state.stats_deaths,
            total_fights: state.recovery_state.risk_state.stats_fights_resolved,
            total_wins: state.stats_fights_won,
            fights,
            wins,
            deaths,
            failed_hunts,
            failed_hunts_truthy: failed_hunts != 0.0 && !failed_hunts.is_nan(),
            item_hunt: sample.item_hunt,
        },
    );

    let after_spot_risk = match &spot_risk_outcome {
        RecordResolveOutcome::Frozen => prev_risk,
        RecordResolveOutcome::Updated(w) => w.clone(),
    };
    let after_risk_state = SpotRiskState {
        spot_id: spot_id.clone(),
        stats_deaths: state.recovery_state.risk_state.stats_deaths + deaths,
        stats_fights_resolved: state.recovery_state.risk_state.stats_fights_resolved + fights,
        spot_risk: Some(after_spot_risk),
    };
    let pressure = death_pressure(&after_risk_state, spot_id.as_deref());

    let already_backed_off = spot_id.as_deref().is_some_and(|sid| {
        active_backoffs(state.step_count_raw, &state.backoffs)
            .into_iter()
            .any(|b| b.spot_id == sid)
    });

    let (new_backoff_pressure, backoff_update) = if pressure.is_some() {
        if !already_backed_off {
            let after_holder = HolderState {
                risk_state: after_risk_state,
                step_count_raw: state.step_count_raw,
                backoffs: state.backoffs.clone(),
                spot_marks: Vec::new(),
            };
            match backoff_for_states(&[after_holder], spot_id.as_deref()) {
                BackoffForStatesOut::Pressure(bp) => {
                    let reason = bp.reason.as_deref();
                    let upd = with_backoff(
                        state.step_count_raw,
                        &state.backoffs,
                        bp.spot_id.as_deref(),
                        Some(sample.timestamp),
                        reason,
                        sample.timestamp,
                    );
                    (Some(bp), upd)
                }
                _ => (None, None),
            }
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let recovery = record_recovery(
        &state.recovery_state,
        &RecoverySample {
            deaths_truthy: deaths != 0.0 && !deaths.is_nan(),
            wins,
            exp: sample.exp,
            exp_or_before_death: sample.exp_before_death_or_state_exp,
            pressure_truthy: pressure.is_some(),
        },
    );

    RecordHuntOut {
        in_party: false,
        spot_risk: spot_risk_outcome,
        new_backoff_pressure,
        backoff_update,
        recovery,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_window() -> SpotRiskWindow {
        SpotRiskWindow::default()
    }

    #[test]
    fn normalized_spot_id_trims_and_rejects_empty() {
        assert_eq!(normalized_spot_id(None), None);
        assert_eq!(normalized_spot_id(Some("")), None);
        assert_eq!(normalized_spot_id(Some("   \t\n ")), None);
        assert_eq!(normalized_spot_id(Some("  spot_a  ")), Some("spot_a".into()));
    }

    #[test]
    fn step_count_and_mark_active_handle_nan_and_negatives() {
        assert_eq!(step_count(f64::NAN), 0.0);
        assert_eq!(step_count(-5.0), 0.0);
        assert_eq!(step_count(-0.0).to_bits(), 0.0_f64.to_bits());
        assert_eq!(step_count(7.0), 7.0);
        assert!(!mark_active(f64::NAN, 0.0));
        assert!(!mark_active(5.0, 5.0));
        assert!(mark_active(6.0, 5.0));
    }

    #[test]
    fn pressure_thresholds_match_c4_policy() {
        // 2 deaths in 10 fights = 0.2 -> death_pressure
        let p = pressure_for_window(&WindowInput {
            spot_id: Some("danger".into()),
            fights: 10.0,
            wins: 8.0,
            deaths: 2.0,
            unrecovered_deaths: 0.0,
            failed_hunts: 0.0,
        })
        .unwrap();
        assert_eq!(p.reason.as_deref(), Some("death_pressure"));

        // 2 deaths in 11 fights < 0.2 -> None
        assert!(pressure_for_window(&WindowInput {
            spot_id: Some("danger".into()),
            fights: 11.0,
            wins: 9.0,
            deaths: 2.0,
            unrecovered_deaths: 0.0,
            failed_hunts: 0.0,
        })
        .is_none());

        // Low win rate at 12 fights with 3 wins (0.25) -> low_win_rate
        let low = pressure_for_window(&WindowInput {
            spot_id: Some("danger".into()),
            fights: 12.0,
            wins: 3.0,
            deaths: 0.0,
            unrecovered_deaths: 0.0,
            failed_hunts: 0.0,
        })
        .unwrap();
        assert_eq!(low.reason.as_deref(), Some("low_win_rate"));

        // 3 failed hunts -> failed_hunts
        let failed = pressure_for_window(&WindowInput {
            spot_id: Some("danger".into()),
            fights: 3.0,
            wins: 0.0,
            deaths: 0.0,
            unrecovered_deaths: 0.0,
            failed_hunts: 3.0,
        })
        .unwrap();
        assert_eq!(failed.reason.as_deref(), Some("failed_hunts"));

        // NaN fights must not panic and propagates NaN cleanly
        assert!(pressure_for_window(&WindowInput {
            spot_id: Some("danger".into()),
            fights: f64::NAN,
            wins: 0.0,
            deaths: 2.0,
            unrecovered_deaths: 0.0,
            failed_hunts: 0.0,
        })
        .is_none());
    }

    #[test]
    fn record_resolve_freezes_pressured_window_and_rolls_healthy_window() {
        let first = match record_resolve(
            &empty_window(),
            &ResolveSample {
                spot_id: Some("s1".into()),
                timestamp: 1000.0,
                total_deaths: 4.0,
                total_fights: 20.0,
                total_wins: 10.0,
                fights: 12.0,
                wins: 2.0,
                deaths: 0.0,
                failed_hunts: 0.0,
                failed_hunts_truthy: false,
                item_hunt: false,
            },
        ) {
            RecordResolveOutcome::Updated(w) => w,
            RecordResolveOutcome::Frozen => panic!("expected updated"),
        };
        assert_eq!(first.window_fights, 12.0);
        assert_eq!(
            record_resolve(
                &first,
                &ResolveSample {
                    spot_id: Some("s1".into()),
                    timestamp: 2000.0,
                    total_deaths: 4.0,
                    total_fights: 32.0,
                    total_wins: 12.0,
                    fights: 4.0,
                    wins: 4.0,
                    deaths: 0.0,
                    failed_hunts: 0.0,
                    failed_hunts_truthy: false,
                    item_hunt: false,
                }
            ),
            RecordResolveOutcome::Frozen
        );

        let healthy = match record_resolve(
            &empty_window(),
            &ResolveSample {
                spot_id: Some("s2".into()),
                timestamp: 4000.0,
                total_deaths: 0.0,
                total_fights: 0.0,
                total_wins: 0.0,
                fights: 12.0,
                wins: 11.0,
                deaths: 0.0,
                failed_hunts: 0.0,
                failed_hunts_truthy: false,
                item_hunt: false,
            },
        ) {
            RecordResolveOutcome::Updated(w) => w,
            RecordResolveOutcome::Frozen => panic!("expected updated"),
        };
        let rolled = match record_resolve(
            &healthy,
            &ResolveSample {
                spot_id: Some("s2".into()),
                timestamp: 5000.0,
                total_deaths: 0.0,
                total_fights: 12.0,
                total_wins: 11.0,
                fights: 3.0,
                wins: 0.0,
                deaths: 0.0,
                failed_hunts: 0.0,
                failed_hunts_truthy: false,
                item_hunt: false,
            },
        ) {
            RecordResolveOutcome::Updated(w) => w,
            RecordResolveOutcome::Frozen => panic!("expected rolled"),
        };
        assert_eq!(rolled.window_fights, 3.0);
        assert_eq!(rolled.entered_at, 4000.0);
    }

    #[test]
    fn item_hunt_single_death_triggers_pressure_early() {
        let risk = match record_resolve(
            &empty_window(),
            &ResolveSample {
                spot_id: Some("item_spot".into()),
                timestamp: 100.0,
                total_deaths: 3.0,
                total_fights: 40.0,
                total_wins: 37.0,
                fights: 3.0,
                wins: 2.0,
                deaths: 1.0,
                failed_hunts: 0.0,
                failed_hunts_truthy: false,
                item_hunt: true,
            },
        ) {
            RecordResolveOutcome::Updated(w) => w,
            RecordResolveOutcome::Frozen => panic!("expected updated"),
        };
        let state = SpotRiskState {
            spot_id: Some("item_spot".into()),
            stats_deaths: 4.0,
            stats_fights_resolved: 43.0,
            spot_risk: Some(risk),
        };
        let p = death_pressure(&state, Some("item_spot")).unwrap();
        assert_eq!(p.deaths, 1.0);
        assert_eq!(p.fights, 3.0);
        assert_eq!(p.reason.as_deref(), Some("death_pressure"));
    }

    #[test]
    fn with_backoff_escalates_and_caps_at_max_backoffs_without_nan_sort_panic() {
        let mut entries = vec![BackoffEntryIn {
            spot_id: Some("nan_spot".into()),
            until_step: f64::NAN,
            started_at: f64::NAN,
            attempts: 1.0,
        }];
        for i in 0..10 {
            let sid = format!("spot_{i}");
            let out = with_backoff(10.0, &entries, Some(&sid), Some(1000.0 + i as f64), None, 1000.0).unwrap();
            assert_eq!(out.next_attempts, 1.0);
            assert_eq!(out.next_until_step, 70.0);
            entries.push(BackoffEntryIn {
                spot_id: Some(out.next_spot_id),
                until_step: out.next_until_step,
                started_at: out.next_started_at,
                attempts: out.next_attempts,
            });
            assert!(out.ordered.len() <= MAX_BACKOFFS);
        }
        // Escalation sequence: 60 -> 120 -> 240 -> 360 -> 360
        let mut prior = vec![];
        let mut step = 0.0;
        let mut steps = vec![];
        for attempt in 0..5 {
            let out = with_backoff(step, &prior, Some("danger"), Some(5000.0 + attempt as f64), None, 5000.0).unwrap();
            steps.push(out.next_until_step - step);
            step = out.next_until_step;
            prior = vec![BackoffEntryIn {
                spot_id: Some("danger".into()),
                until_step: out.next_until_step,
                started_at: out.next_started_at,
                attempts: out.next_attempts,
            }];
        }
        assert_eq!(steps, vec![60.0, 120.0, 240.0, 360.0, 360.0]);
    }

    #[test]
    fn marks_in_steps_and_spot_marks_and_exclusion_version() {
        let migrated = marks_in_steps(
            &[
                ClockMarkIn {
                    is_truthy: true,
                    has_until: true,
                    has_until_step: false,
                    until: 1_000_000.0 + 5.0 * 60000.0,
                },
                ClockMarkIn {
                    is_truthy: true,
                    has_until: true,
                    has_until_step: false,
                    until: 1_000_000.0 - 1.0,
                },
            ],
            1_000_000.0,
            3.0,
        );
        assert!(migrated.changed);
        assert_eq!(migrated.items.len(), 1);
        assert_eq!(migrated.items[0].orig_idx, 0);
        assert_eq!(migrated.items[0].new_until_step, Some(8.0));

        // Spot marks cap and forget lifetimes
        let mut marks: Vec<SpotMarkIn> = (0..8)
            .map(|i| SpotMarkIn {
                raw_spot_id: format!("m{i}"),
                reason: if i == 0 {
                    "spot_dangerous".into()
                } else {
                    "contest_lost".into()
                },
            })
            .collect();
        let added = with_spot_mark(&marks, Some("m8"), "contest_lost");
        assert!(added.dropped);
        assert_eq!(added.kept_indices, vec![1, 2, 3, 4, 5, 6, 7]);
        assert!(forget_indices(&marks, "unknown_situation").is_none());
        let after_party_left = forget_indices(&marks, "party_left").unwrap();
        assert_eq!(after_party_left, vec![1, 2, 3, 4, 5, 6, 7]);
        marks[0].reason = "custom_reason".into();
        let after_town = forget_indices(&marks, "arrived_town").unwrap();
        assert!(after_town.is_empty());

        let holder = HolderState {
            risk_state: SpotRiskState::default(),
            step_count_raw: 3.0,
            backoffs: vec![BackoffEntryIn {
                spot_id: Some("clock_spot".into()),
                until_step: 8.0,
                started_at: 1.0,
                attempts: 1.0,
            }],
            spot_marks: vec![],
        };
        let v = exclusion_version(&holder);
        assert_eq!(v.revision, "clock_spot");
        assert_eq!(v.until_step, 8.0);
        let expired = HolderState {
            step_count_raw: 8.0,
            ..holder
        };
        let v2 = exclusion_version(&expired);
        assert_eq!(v2.revision, "");
        assert_eq!(v2.until_step, f64::INFINITY);
    }

    #[test]
    fn record_recovery_and_record_hunt_parity() {
        let mut rstate = RecoveryState {
            in_party: false,
            exp: 1000.0,
            exp_before_death: 1000.0,
            has_hunting_recovery: false,
            existing_level_penalty: 0.0,
            existing_clean_wins: 0.0,
            existing_resume_exp: 0.0,
            risk_state: SpotRiskState::default(),
        };
        let mut penalties = vec![];
        for _ in 0..4 {
            match record_recovery(
                &rstate,
                &RecoverySample {
                    deaths_truthy: true,
                    wins: 0.0,
                    exp: 1000.0,
                    exp_or_before_death: 1000.0,
                    pressure_truthy: false,
                },
            ) {
                RecordRecoveryOut::Replace(r) => {
                    penalties.push(r.level_penalty);
                    rstate.has_hunting_recovery = true;
                    rstate.existing_level_penalty = r.level_penalty;
                    rstate.existing_clean_wins = r.clean_wins;
                    rstate.existing_resume_exp = r.resume_exp;
                }
                _ => panic!("expected replace"),
            }
        }
        assert_eq!(penalties, vec![2.0, 4.0, 6.0, 6.0]);

        let hunt = record_hunt(
            &HuntStateIn {
                recovery_state: RecoveryState {
                    in_party: false,
                    exp: 1000.0,
                    exp_before_death: 1000.0,
                    has_hunting_recovery: false,
                    existing_level_penalty: 0.0,
                    existing_clean_wins: 0.0,
                    existing_resume_exp: 0.0,
                    risk_state: SpotRiskState {
                        spot_id: Some("s1".into()),
                        stats_deaths: 1.0,
                        stats_fights_resolved: 2.0,
                        spot_risk: Some(SpotRiskWindow {
                            spot_id: Some("s1".into()),
                            version: 2.0,
                            entered_at: 100.0,
                            entered_at_truthy: true,
                            deaths_at_entry: 0.0,
                            fights_at_entry: 0.0,
                            wins_at_entry: 0.0,
                            window_fights: 2.0,
                            window_wins: 1.0,
                            window_deaths: 1.0,
                            recovery_wins: 0.0,
                            unrecovered_deaths: Some(1.0),
                            failed_hunt_recovery_wins: 0.0,
                            failed_hunts: 0.0,
                            item_hunt: false,
                        }),
                    },
                },
                step_count_raw: 5.0,
                backoffs: vec![],
                stats_fights_won: 1.0,
            },
            &HuntSampleIn {
                spot_id: Some("s1".into()),
                item_hunt: false,
                timestamp: 200.0,
                fights: 1.0,
                wins: 0.0,
                deaths: 1.0,
                exp: 900.0,
                exp_before_death_or_state_exp: 1000.0,
            },
        );
        assert!(!hunt.in_party);
        assert!(hunt.backoff_update.is_some());
        assert_eq!(hunt.backoff_update.unwrap().next_until_step, 65.0);
    }
}
