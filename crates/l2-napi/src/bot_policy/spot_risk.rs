//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_policy_core::spot_risk`.

use l2_bot_policy_core::spot_risk::{
    self, BackoffEntryIn, BackoffForStatesOut, ClockMarkIn, HolderState, HuntSampleIn, HuntStateIn,
    HuntingRecovery, RecordHuntOut, RecordRecoveryOut, RecordResolveOutcome, RecoveryForOut,
    RecoverySample, RecoveryState, ResolveSample, SpotMarkIn, SpotPressure, SpotRiskState,
    SpotRiskWindow, WithBackoffOut,
};
use napi_derive::napi;

#[napi(object)]
pub struct JsSpotMarkIn {
    pub raw_spot_id: Option<String>,
    pub reason: Option<String>,
}

#[napi(object)]
pub struct JsSpotMarkOut {
    pub spot_id: String,
    pub reason: String,
}

#[napi(object)]
pub struct JsWithSpotMarkOut {
    pub kept_indices: Vec<u32>,
    pub dropped: bool,
    pub appended: Option<JsSpotMarkOut>,
}

#[napi(object)]
pub struct JsClockMarkIn {
    pub is_truthy: Option<bool>,
    pub has_until: Option<bool>,
    pub has_until_step: Option<bool>,
    pub until: Option<f64>,
}

#[napi(object)]
pub struct JsMigratedMarkItem {
    pub orig_idx: u32,
    pub new_until_step: Option<f64>,
}

#[napi(object)]
pub struct JsMarksInStepsOut {
    pub changed: bool,
    pub items: Vec<JsMigratedMarkItem>,
}

#[napi(object)]
pub struct JsSpotRiskIn {
    pub spot_id: Option<String>,
    pub version: Option<f64>,
    pub entered_at: Option<f64>,
    pub entered_at_truthy: Option<bool>,
    pub deaths_at_entry: Option<f64>,
    pub fights_at_entry: Option<f64>,
    pub wins_at_entry: Option<f64>,
    pub window_fights: Option<f64>,
    pub window_wins: Option<f64>,
    pub window_deaths: Option<f64>,
    pub recovery_wins: Option<f64>,
    pub unrecovered_deaths: Option<f64>,
    pub failed_hunt_recovery_wins: Option<f64>,
    pub failed_hunts: Option<f64>,
    pub item_hunt: Option<bool>,
}

#[napi(object)]
pub struct JsPressureRiskIn {
    pub spot_id: Option<String>,
    pub version: Option<f64>,
    pub deaths_at_entry: Option<f64>,
    pub fights_at_entry: Option<f64>,
    pub window_fights: Option<f64>,
    pub window_wins: Option<f64>,
    pub window_deaths: Option<f64>,
    pub unrecovered_deaths: Option<f64>,
    pub failed_hunts: Option<f64>,
    pub item_hunt: Option<bool>,
}

#[napi(object)]
pub struct JsSpotRiskOut {
    pub version: f64,
    pub spot_id: Option<String>,
    pub entered_at: f64,
    pub deaths_at_entry: f64,
    pub fights_at_entry: f64,
    pub wins_at_entry: f64,
    pub window_fights: f64,
    pub window_wins: f64,
    pub window_deaths: f64,
    pub recovery_wins: f64,
    pub unrecovered_deaths: f64,
    pub failed_hunt_recovery_wins: f64,
    pub item_hunt: Option<bool>,
    pub failed_hunts: f64,
}

#[napi(object)]
pub struct JsResolveSampleIn {
    pub spot_id: Option<String>,
    pub timestamp: Option<f64>,
    pub total_deaths: Option<f64>,
    pub total_fights: Option<f64>,
    pub total_wins: Option<f64>,
    pub fights: Option<f64>,
    pub wins: Option<f64>,
    pub deaths: Option<f64>,
    pub failed_hunts: Option<f64>,
    pub failed_hunts_truthy: Option<bool>,
    pub item_hunt: Option<bool>,
}

#[napi(object)]
pub struct JsRecordResolveOut {
    pub frozen: bool,
    pub window: Option<JsSpotRiskOut>,
}

#[napi(object)]
pub struct JsSpotPressureOut {
    pub spot_id: Option<String>,
    pub deaths: f64,
    pub fights: f64,
    pub wins: Option<f64>,
    pub death_rate: f64,
    pub win_rate: Option<f64>,
    pub reason: Option<String>,
}

#[napi(object)]
pub struct JsSpotRiskStateIn {
    pub spot_id: Option<String>,
    pub stats_deaths: Option<f64>,
    pub stats_fights_resolved: Option<f64>,
    pub spot_risk: Option<JsPressureRiskIn>,
}

#[napi(object)]
pub struct JsFullRiskStateIn {
    pub spot_id: Option<String>,
    pub stats_deaths: Option<f64>,
    pub stats_fights_resolved: Option<f64>,
    pub spot_risk: Option<JsSpotRiskIn>,
}

#[napi(object)]
pub struct JsHuntingRecoveryOut {
    pub level_penalty: f64,
    pub clean_wins: f64,
    pub resume_exp: f64,
}

#[napi(object)]
pub struct JsRecoveryStateIn {
    pub in_party: Option<bool>,
    pub exp: Option<f64>,
    pub exp_before_death: Option<f64>,
    pub has_hunting_recovery: Option<bool>,
    pub existing_level_penalty: Option<f64>,
    pub existing_clean_wins: Option<f64>,
    pub existing_resume_exp: Option<f64>,
    pub risk_state: Option<JsSpotRiskStateIn>,
}

#[napi(object)]
pub struct JsRecoveryForOut {
    pub use_existing: bool,
    pub recovery: Option<JsHuntingRecoveryOut>,
}

#[napi(object)]
pub struct JsRecoverySampleIn {
    pub deaths_truthy: Option<bool>,
    pub wins: Option<f64>,
    pub exp: Option<f64>,
    pub exp_or_before_death: Option<f64>,
    pub pressure_truthy: Option<bool>,
}

#[napi(object)]
pub struct JsRecordRecoveryOut {
    pub mode: String,
    pub recovery: Option<JsHuntingRecoveryOut>,
}

#[napi(object)]
pub struct JsMinBackoffIn {
    pub spot_id: Option<String>,
    pub until_step: Option<f64>,
}

#[napi(object)]
pub struct JsBackoffEntryIn {
    pub spot_id: Option<String>,
    pub until_step: Option<f64>,
    pub started_at: Option<f64>,
    pub attempts: Option<f64>,
}

#[napi(object)]
pub struct JsActiveBackoffRef {
    pub orig_idx: u32,
    pub spot_id: String,
    pub until_step: f64,
}

#[napi(object)]
pub struct JsPressureHolderIn {
    pub risk_state: Option<JsSpotRiskStateIn>,
    pub step_count_raw: Option<f64>,
    pub backoffs: Option<Vec<JsMinBackoffIn>>,
}

#[napi(object)]
pub struct JsHolderStateIn {
    pub risk_state: Option<JsSpotRiskStateIn>,
    pub step_count_raw: Option<f64>,
    pub backoffs: Option<Vec<JsMinBackoffIn>>,
    pub spot_marks: Option<Vec<JsSpotMarkIn>>,
}

#[napi(object)]
pub struct JsBackoffForStatesOut {
    pub kind: String,
    pub state_idx: u32,
    pub entry_idx: u32,
    pub spot_id: Option<String>,
    pub until_step: Option<f64>,
    pub pressure: Option<JsSpotPressureOut>,
}

#[napi(object)]
pub struct JsBackoffOrderItem {
    pub is_new: bool,
    pub orig_idx: u32,
    pub spot_id: String,
    pub until_step: f64,
}

#[napi(object)]
pub struct JsWithBackoffOut {
    pub next_spot_id: String,
    pub next_reason: String,
    pub next_attempts: f64,
    pub next_started_at: f64,
    pub next_until_step: f64,
    pub ordered: Vec<JsBackoffOrderItem>,
}

#[napi(object)]
pub struct JsExclusionVersionOut {
    pub revision: String,
    pub until_step: f64,
}

#[napi(object)]
pub struct JsFullRecoveryStateIn {
    pub in_party: Option<bool>,
    pub exp: Option<f64>,
    pub exp_before_death: Option<f64>,
    pub has_hunting_recovery: Option<bool>,
    pub existing_level_penalty: Option<f64>,
    pub existing_clean_wins: Option<f64>,
    pub existing_resume_exp: Option<f64>,
    pub risk_state: Option<JsFullRiskStateIn>,
}

#[napi(object)]
pub struct JsHuntStateIn {
    pub recovery_state: Option<JsFullRecoveryStateIn>,
    pub step_count_raw: Option<f64>,
    pub backoffs: Option<Vec<JsBackoffEntryIn>>,
    pub stats_fights_won: Option<f64>,
}

#[napi(object)]
pub struct JsHuntSampleIn {
    pub spot_id: Option<String>,
    pub item_hunt: Option<bool>,
    pub timestamp: Option<f64>,
    pub fights: Option<f64>,
    pub wins: Option<f64>,
    pub deaths: Option<f64>,
    pub exp: Option<f64>,
    pub exp_before_death_or_state_exp: Option<f64>,
}

#[napi(object)]
pub struct JsRecordHuntOut {
    pub in_party: bool,
    pub spot_risk_frozen: bool,
    pub spot_risk: Option<JsSpotRiskOut>,
    pub new_backoff_pressure: Option<JsSpotPressureOut>,
    pub backoff_update: Option<JsWithBackoffOut>,
    pub recovery_mode: String,
    pub recovery: Option<JsHuntingRecoveryOut>,
}

fn map_spot_marks_in(marks: Vec<JsSpotMarkIn>) -> Vec<SpotMarkIn> {
    marks
        .into_iter()
        .map(|m| SpotMarkIn {
            raw_spot_id: m.raw_spot_id.unwrap_or_default(),
            reason: m.reason.unwrap_or_default(),
        })
        .collect()
}

fn map_spot_risk_in(risk: JsSpotRiskIn) -> SpotRiskWindow {
    SpotRiskWindow {
        spot_id: risk.spot_id,
        version: risk.version.unwrap_or(0.0),
        entered_at: risk.entered_at.unwrap_or(0.0),
        entered_at_truthy: risk.entered_at_truthy.unwrap_or(false),
        deaths_at_entry: risk.deaths_at_entry.unwrap_or(0.0),
        fights_at_entry: risk.fights_at_entry.unwrap_or(0.0),
        wins_at_entry: risk.wins_at_entry.unwrap_or(0.0),
        window_fights: risk.window_fights.unwrap_or(0.0),
        window_wins: risk.window_wins.unwrap_or(0.0),
        window_deaths: risk.window_deaths.unwrap_or(0.0),
        recovery_wins: risk.recovery_wins.unwrap_or(0.0),
        unrecovered_deaths: risk.unrecovered_deaths,
        failed_hunt_recovery_wins: risk.failed_hunt_recovery_wins.unwrap_or(0.0),
        failed_hunts: risk.failed_hunts.unwrap_or(0.0),
        item_hunt: risk.item_hunt.unwrap_or(false),
    }
}

fn map_pressure_risk_in(risk: JsPressureRiskIn) -> SpotRiskWindow {
    SpotRiskWindow {
        spot_id: risk.spot_id,
        version: risk.version.unwrap_or(0.0),
        entered_at: 0.0,
        entered_at_truthy: false,
        deaths_at_entry: risk.deaths_at_entry.unwrap_or(0.0),
        fights_at_entry: risk.fights_at_entry.unwrap_or(0.0),
        wins_at_entry: 0.0,
        window_fights: risk.window_fights.unwrap_or(0.0),
        window_wins: risk.window_wins.unwrap_or(0.0),
        window_deaths: risk.window_deaths.unwrap_or(0.0),
        recovery_wins: 0.0,
        unrecovered_deaths: risk.unrecovered_deaths,
        failed_hunt_recovery_wins: 0.0,
        failed_hunts: risk.failed_hunts.unwrap_or(0.0),
        item_hunt: risk.item_hunt.unwrap_or(false),
    }
}

fn map_spot_risk_out(w: SpotRiskWindow) -> JsSpotRiskOut {
    JsSpotRiskOut {
        version: w.version,
        spot_id: w.spot_id,
        entered_at: w.entered_at,
        deaths_at_entry: w.deaths_at_entry,
        fights_at_entry: w.fights_at_entry,
        wins_at_entry: w.wins_at_entry,
        window_fights: w.window_fights,
        window_wins: w.window_wins,
        window_deaths: w.window_deaths,
        recovery_wins: w.recovery_wins,
        unrecovered_deaths: w.unrecovered_deaths.unwrap_or(0.0),
        failed_hunt_recovery_wins: w.failed_hunt_recovery_wins,
        item_hunt: if w.item_hunt { Some(true) } else { None },
        failed_hunts: w.failed_hunts,
    }
}

fn map_pressure_out(p: SpotPressure) -> JsSpotPressureOut {
    JsSpotPressureOut {
        spot_id: p.spot_id,
        deaths: p.deaths,
        fights: p.fights,
        wins: p.wins,
        death_rate: p.death_rate,
        win_rate: p.win_rate,
        reason: p.reason,
    }
}

fn map_risk_state_in(state: Option<JsSpotRiskStateIn>) -> SpotRiskState {
    match state {
        None => SpotRiskState::default(),
        Some(s) => SpotRiskState {
            spot_id: s.spot_id,
            stats_deaths: s.stats_deaths.unwrap_or(0.0),
            stats_fights_resolved: s.stats_fights_resolved.unwrap_or(0.0),
            spot_risk: s.spot_risk.map(map_pressure_risk_in),
        },
    }
}

fn map_full_risk_state_in(state: Option<JsFullRiskStateIn>) -> SpotRiskState {
    match state {
        None => SpotRiskState::default(),
        Some(s) => SpotRiskState {
            spot_id: s.spot_id,
            stats_deaths: s.stats_deaths.unwrap_or(0.0),
            stats_fights_resolved: s.stats_fights_resolved.unwrap_or(0.0),
            spot_risk: s.spot_risk.map(map_spot_risk_in),
        },
    }
}

fn map_recovery_out(r: HuntingRecovery) -> JsHuntingRecoveryOut {
    JsHuntingRecoveryOut {
        level_penalty: r.level_penalty,
        clean_wins: r.clean_wins,
        resume_exp: r.resume_exp,
    }
}

fn map_recovery_state_in(state: Option<JsRecoveryStateIn>) -> RecoveryState {
    match state {
        None => RecoveryState {
            in_party: false,
            exp: 0.0,
            exp_before_death: 0.0,
            has_hunting_recovery: false,
            existing_level_penalty: 0.0,
            existing_clean_wins: 0.0,
            existing_resume_exp: 0.0,
            risk_state: SpotRiskState::default(),
        },
        Some(s) => RecoveryState {
            in_party: s.in_party.unwrap_or(false),
            exp: s.exp.unwrap_or(0.0),
            exp_before_death: s.exp_before_death.unwrap_or(0.0),
            has_hunting_recovery: s.has_hunting_recovery.unwrap_or(false),
            existing_level_penalty: s.existing_level_penalty.unwrap_or(0.0),
            existing_clean_wins: s.existing_clean_wins.unwrap_or(0.0),
            existing_resume_exp: s.existing_resume_exp.unwrap_or(0.0),
            risk_state: map_risk_state_in(s.risk_state),
        },
    }
}

fn map_full_recovery_state_in(state: Option<JsFullRecoveryStateIn>) -> RecoveryState {
    match state {
        None => RecoveryState {
            in_party: false,
            exp: 0.0,
            exp_before_death: 0.0,
            has_hunting_recovery: false,
            existing_level_penalty: 0.0,
            existing_clean_wins: 0.0,
            existing_resume_exp: 0.0,
            risk_state: SpotRiskState::default(),
        },
        Some(s) => RecoveryState {
            in_party: s.in_party.unwrap_or(false),
            exp: s.exp.unwrap_or(0.0),
            exp_before_death: s.exp_before_death.unwrap_or(0.0),
            has_hunting_recovery: s.has_hunting_recovery.unwrap_or(false),
            existing_level_penalty: s.existing_level_penalty.unwrap_or(0.0),
            existing_clean_wins: s.existing_clean_wins.unwrap_or(0.0),
            existing_resume_exp: s.existing_resume_exp.unwrap_or(0.0),
            risk_state: map_full_risk_state_in(s.risk_state),
        },
    }
}

fn map_min_backoffs_in(entries: Option<Vec<JsMinBackoffIn>>) -> Vec<BackoffEntryIn> {
    entries
        .unwrap_or_default()
        .into_iter()
        .map(|e| BackoffEntryIn {
            spot_id: e.spot_id,
            until_step: e.until_step.unwrap_or(f64::NAN),
            started_at: 0.0,
            attempts: 1.0,
        })
        .collect()
}

fn map_backoffs_in(entries: Option<Vec<JsBackoffEntryIn>>) -> Vec<BackoffEntryIn> {
    entries
        .unwrap_or_default()
        .into_iter()
        .map(|b| BackoffEntryIn {
            spot_id: b.spot_id,
            until_step: b.until_step.unwrap_or(f64::NAN),
            started_at: b.started_at.unwrap_or(0.0),
            attempts: b.attempts.unwrap_or(1.0),
        })
        .collect()
}

fn map_holder_state_in(state: JsHolderStateIn) -> HolderState {
    HolderState {
        risk_state: map_risk_state_in(state.risk_state),
        step_count_raw: state.step_count_raw.unwrap_or(0.0),
        backoffs: map_min_backoffs_in(state.backoffs),
        spot_marks: map_spot_marks_in(state.spot_marks.unwrap_or_default()),
    }
}

fn map_with_backoff_out(out: WithBackoffOut) -> JsWithBackoffOut {
    JsWithBackoffOut {
        next_spot_id: out.next_spot_id,
        next_reason: out.next_reason,
        next_attempts: out.next_attempts,
        next_started_at: out.next_started_at,
        next_until_step: out.next_until_step,
        ordered: out
            .ordered
            .into_iter()
            .map(|o| JsBackoffOrderItem {
                is_new: o.is_new,
                orig_idx: o.orig_idx,
                spot_id: o.spot_id,
                until_step: o.until_step,
            })
            .collect(),
    }
}

fn map_recovery_mode_and_val(out: RecordRecoveryOut) -> (String, Option<JsHuntingRecoveryOut>) {
    match out {
        RecordRecoveryOut::Null => ("null".to_string(), None),
        RecordRecoveryOut::Existing => ("existing".to_string(), None),
        RecordRecoveryOut::UpdateExisting(r) => {
            ("update_existing".to_string(), Some(map_recovery_out(r)))
        }
        RecordRecoveryOut::Replace(r) => ("replace".to_string(), Some(map_recovery_out(r))),
    }
}

#[napi]
pub fn bot_spot_risk_spot_marks(marks: Vec<JsSpotMarkIn>) -> Vec<u32> {
    let core = map_spot_marks_in(marks);
    spot_risk::spot_mark_indices(&core)
}

#[napi]
pub fn bot_spot_risk_with_spot_mark(
    marks: Vec<JsSpotMarkIn>,
    spot_id: Option<String>,
    reason: Option<String>,
) -> JsWithSpotMarkOut {
    let core = map_spot_marks_in(marks);
    let r = reason.unwrap_or_else(|| "excluded".to_string());
    let out = spot_risk::with_spot_mark(&core, spot_id.as_deref(), &r);
    JsWithSpotMarkOut {
        kept_indices: out.kept_indices,
        dropped: out.dropped,
        appended: out.appended.map(|a| JsSpotMarkOut {
            spot_id: a.spot_id,
            reason: a.reason,
        }),
    }
}

#[napi]
pub fn bot_spot_risk_is_marked(marks: Vec<JsSpotMarkIn>, raw_spot_id: String) -> bool {
    let core = map_spot_marks_in(marks);
    spot_risk::is_marked(&core, &raw_spot_id)
}

#[napi]
pub fn bot_spot_risk_forget(marks: Vec<JsSpotMarkIn>, name: String) -> Option<Vec<u32>> {
    let core = map_spot_marks_in(marks);
    spot_risk::forget_indices(&core, &name)
}

#[napi]
pub fn bot_spot_risk_marks_in_steps(
    entries: Vec<JsClockMarkIn>,
    now: f64,
    counter: f64,
) -> JsMarksInStepsOut {
    let core: Vec<ClockMarkIn> = entries
        .into_iter()
        .map(|e| ClockMarkIn {
            is_truthy: e.is_truthy.unwrap_or(false),
            has_until: e.has_until.unwrap_or(false),
            has_until_step: e.has_until_step.unwrap_or(false),
            until: e.until.unwrap_or(f64::NAN),
        })
        .collect();
    let out = spot_risk::marks_in_steps(&core, now, counter);
    JsMarksInStepsOut {
        changed: out.changed,
        items: out
            .items
            .into_iter()
            .map(|i| JsMigratedMarkItem {
                orig_idx: i.orig_idx,
                new_until_step: i.new_until_step,
            })
            .collect(),
    }
}

#[napi]
pub fn bot_spot_risk_record_resolve(
    previous: Option<JsSpotRiskIn>,
    sample: Option<JsResolveSampleIn>,
) -> JsRecordResolveOut {
    let prev = previous.map(map_spot_risk_in).unwrap_or_default();
    let s = sample.unwrap_or(JsResolveSampleIn {
        spot_id: None,
        timestamp: None,
        total_deaths: None,
        total_fights: None,
        total_wins: None,
        fights: None,
        wins: None,
        deaths: None,
        failed_hunts: None,
        failed_hunts_truthy: None,
        item_hunt: None,
    });
    let core_sample = ResolveSample {
        spot_id: s.spot_id,
        timestamp: s.timestamp.unwrap_or(0.0),
        total_deaths: s.total_deaths.unwrap_or(0.0),
        total_fights: s.total_fights.unwrap_or(0.0),
        total_wins: s.total_wins.unwrap_or(0.0),
        fights: s.fights.unwrap_or(0.0),
        wins: s.wins.unwrap_or(0.0),
        deaths: s.deaths.unwrap_or(0.0),
        failed_hunts: s.failed_hunts.unwrap_or(0.0),
        failed_hunts_truthy: s.failed_hunts_truthy.unwrap_or(false),
        item_hunt: s.item_hunt.unwrap_or(false),
    };
    match spot_risk::record_resolve(&prev, &core_sample) {
        RecordResolveOutcome::Frozen => JsRecordResolveOut {
            frozen: true,
            window: None,
        },
        RecordResolveOutcome::Updated(w) => JsRecordResolveOut {
            frozen: false,
            window: Some(map_spot_risk_out(w)),
        },
    }
}

#[napi]
pub fn bot_spot_risk_death_pressure(
    state: Option<JsSpotRiskStateIn>,
    spot_id: Option<String>,
) -> Option<JsSpotPressureOut> {
    let core_state = map_risk_state_in(state);
    spot_risk::death_pressure(&core_state, spot_id.as_deref()).map(map_pressure_out)
}

#[napi]
pub fn bot_spot_risk_recovery_for(state: Option<JsRecoveryStateIn>) -> JsRecoveryForOut {
    let core_state = map_recovery_state_in(state);
    match spot_risk::recovery_for(&core_state) {
        RecoveryForOut::Null => JsRecoveryForOut {
            use_existing: false,
            recovery: None,
        },
        RecoveryForOut::UseExisting => JsRecoveryForOut {
            use_existing: true,
            recovery: None,
        },
        RecoveryForOut::New(r) => JsRecoveryForOut {
            use_existing: false,
            recovery: Some(map_recovery_out(r)),
        },
    }
}

#[napi]
pub fn bot_spot_risk_record_recovery(
    state: Option<JsRecoveryStateIn>,
    sample: Option<JsRecoverySampleIn>,
) -> JsRecordRecoveryOut {
    let core_state = map_recovery_state_in(state);
    let s = sample.unwrap_or(JsRecoverySampleIn {
        deaths_truthy: None,
        wins: None,
        exp: None,
        exp_or_before_death: None,
        pressure_truthy: None,
    });
    let core_sample = RecoverySample {
        deaths_truthy: s.deaths_truthy.unwrap_or(false),
        wins: s.wins.unwrap_or(0.0),
        exp: s.exp.unwrap_or(f64::NAN),
        exp_or_before_death: s.exp_or_before_death.unwrap_or(0.0),
        pressure_truthy: s.pressure_truthy.unwrap_or(false),
    };
    let (mode, recovery) = map_recovery_mode_and_val(spot_risk::record_recovery(&core_state, &core_sample));
    JsRecordRecoveryOut { mode, recovery }
}

#[napi]
pub fn bot_spot_risk_record_hunt(
    state: Option<JsHuntStateIn>,
    sample: Option<JsHuntSampleIn>,
) -> JsRecordHuntOut {
    let st = state.unwrap_or(JsHuntStateIn {
        recovery_state: None,
        step_count_raw: None,
        backoffs: None,
        stats_fights_won: None,
    });
    let core_state = HuntStateIn {
        recovery_state: map_full_recovery_state_in(st.recovery_state),
        step_count_raw: st.step_count_raw.unwrap_or(0.0),
        backoffs: map_backoffs_in(st.backoffs),
        stats_fights_won: st.stats_fights_won.unwrap_or(0.0),
    };
    let sp = sample.unwrap_or(JsHuntSampleIn {
        spot_id: None,
        item_hunt: None,
        timestamp: None,
        fights: None,
        wins: None,
        deaths: None,
        exp: None,
        exp_before_death_or_state_exp: None,
    });
    let core_sample = HuntSampleIn {
        spot_id: sp.spot_id,
        item_hunt: sp.item_hunt.unwrap_or(false),
        timestamp: sp.timestamp.unwrap_or(0.0),
        fights: sp.fights.unwrap_or(0.0),
        wins: sp.wins.unwrap_or(0.0),
        deaths: sp.deaths.unwrap_or(0.0),
        exp: sp.exp.unwrap_or(f64::NAN),
        exp_before_death_or_state_exp: sp.exp_before_death_or_state_exp.unwrap_or(0.0),
    };
    let RecordHuntOut {
        in_party,
        spot_risk,
        new_backoff_pressure,
        backoff_update,
        recovery,
    } = spot_risk::record_hunt(&core_state, &core_sample);
    let (spot_risk_frozen, spot_risk_out) = match spot_risk {
        RecordResolveOutcome::Frozen => (true, None),
        RecordResolveOutcome::Updated(w) => (false, Some(map_spot_risk_out(w))),
    };
    let (recovery_mode, recovery_out) = map_recovery_mode_and_val(recovery);
    JsRecordHuntOut {
        in_party,
        spot_risk_frozen,
        spot_risk: spot_risk_out,
        new_backoff_pressure: new_backoff_pressure.map(map_pressure_out),
        backoff_update: backoff_update.map(map_with_backoff_out),
        recovery_mode,
        recovery: recovery_out,
    }
}

#[napi]
pub fn bot_spot_risk_active_backoffs(
    step_count_raw: f64,
    backoffs: Vec<JsMinBackoffIn>,
) -> Vec<JsActiveBackoffRef> {
    let core = map_min_backoffs_in(Some(backoffs));
    spot_risk::active_backoffs(step_count_raw, &core)
        .into_iter()
        .map(|r| JsActiveBackoffRef {
            orig_idx: r.orig_idx,
            spot_id: r.spot_id,
            until_step: r.until_step,
        })
        .collect()
}

#[napi]
pub fn bot_spot_risk_backoff_for_states(
    states: Vec<JsPressureHolderIn>,
    spot_id: Option<String>,
) -> JsBackoffForStatesOut {
    let core_states: Vec<HolderState> = states
        .into_iter()
        .map(|s| HolderState {
            risk_state: map_risk_state_in(s.risk_state),
            step_count_raw: s.step_count_raw.unwrap_or(0.0),
            backoffs: map_min_backoffs_in(s.backoffs),
            spot_marks: Vec::new(),
        })
        .collect();
    match spot_risk::backoff_for_states(&core_states, spot_id.as_deref()) {
        BackoffForStatesOut::None => JsBackoffForStatesOut {
            kind: "none".to_string(),
            state_idx: 0,
            entry_idx: 0,
            spot_id: None,
            until_step: None,
            pressure: None,
        },
        BackoffForStatesOut::Stored {
            state_idx,
            entry_idx,
            spot_id,
            until_step,
        } => JsBackoffForStatesOut {
            kind: "stored".to_string(),
            state_idx,
            entry_idx,
            spot_id: Some(spot_id),
            until_step: Some(until_step),
            pressure: None,
        },
        BackoffForStatesOut::Pressure(p) => JsBackoffForStatesOut {
            kind: "pressure".to_string(),
            state_idx: 0,
            entry_idx: 0,
            spot_id: None,
            until_step: None,
            pressure: Some(map_pressure_out(p)),
        },
    }
}

#[napi]
pub fn bot_spot_risk_excluded_spot_ids(states: Vec<JsHolderStateIn>) -> Vec<String> {
    let core_states: Vec<HolderState> = states.into_iter().map(map_holder_state_in).collect();
    spot_risk::excluded_spot_ids_for_states(&core_states)
}

#[napi]
pub fn bot_spot_risk_exclusion_version(state: Option<JsHolderStateIn>) -> JsExclusionVersionOut {
    let core_state = state.map(map_holder_state_in).unwrap_or(HolderState {
        risk_state: SpotRiskState::default(),
        step_count_raw: 0.0,
        backoffs: Vec::new(),
        spot_marks: Vec::new(),
    });
    let out = spot_risk::exclusion_version(&core_state);
    JsExclusionVersionOut {
        revision: out.revision,
        until_step: out.until_step,
    }
}

#[napi]
pub fn bot_spot_risk_with_backoff(
    step_count_raw: f64,
    backoffs: Vec<JsBackoffEntryIn>,
    backoff_spot_id: Option<String>,
    backoff_started_at: Option<f64>,
    backoff_reason: Option<String>,
    timestamp: f64,
) -> Option<JsWithBackoffOut> {
    let core_backoffs = map_backoffs_in(Some(backoffs));
    spot_risk::with_backoff(
        step_count_raw,
        &core_backoffs,
        backoff_spot_id.as_deref(),
        backoff_started_at,
        backoff_reason.as_deref(),
        timestamp,
    )
    .map(map_with_backoff_out)
}
