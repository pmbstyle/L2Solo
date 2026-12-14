//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_cold_resolver_core::hot_raid_lifecycle` (`OpportunisticRaidDirector` and
//! `HotPartyLifecycle`).

use l2_cold_resolver_core::hot_raid_lifecycle::{
    self, ArmFailureEntry, BossChoiceItem, MinionSnap, PartyMemberReadyIn, RaidDirectorState,
    RepairMemberIn, RepairRankItem, to_id_i64,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[napi(object)]
pub struct JsKeystones {
    pub tank: u32,
    pub healer: u32,
}

#[napi(object)]
pub struct JsArmFailureEntry {
    pub id: f64,
    pub level: f64,
    pub class_id: f64,
    pub role: String,
    pub ready: bool,
    pub has_cash: bool,
    pub gear_sig: String,
    pub cooldown_until: f64,
}

#[napi(object)]
pub struct JsPoolPubUnchangedOut {
    pub handled: bool,
    pub woke: bool,
}

#[napi(object)]
pub struct JsFinishSearchStepOut {
    pub record_counters: bool,
    pub trace_reason: String,
    pub needs_arm_failure: bool,
    pub pending_rosters: u32,
}

#[napi(object)]
pub struct JsCpuBudgetState {
    pub available_ms: f64,
    pub debt_ms: f64,
}

#[napi(object)]
pub struct JsPulseBudgetCheckOut {
    pub proceed: bool,
    pub load_deferral: bool,
    pub deferred_search: bool,
    pub available_ms: f64,
    pub debt_ms: f64,
    pub next_forecast_at: f64,
    pub reason: Option<String>,
}

#[napi(object)]
pub struct JsForecastBudgetConsumeOut {
    pub available_ms: f64,
    pub debt_ms: f64,
    pub next_forecast_at: f64,
    pub cpu_exhausted: bool,
}

#[napi(object)]
pub struct JsEndDrainOut {
    pub action: String,
    pub pending_rosters: u32,
}

#[napi(object)]
pub struct JsOrderedQueue {
    pub ids: Vec<f64>,
    pub priority: bool,
}

#[napi(object)]
pub struct JsMinionSnap {
    pub id: f64,
    pub hp: f64,
    pub max_hp: f64,
}

#[napi(object)]
pub struct JsProgressSummary {
    pub started_at: f64,
    pub progress_at: f64,
    pub hp: f64,
    pub prepared: bool,
}

#[napi(object)]
pub struct JsPlacementFailureOut {
    pub count: u32,
    pub unreachable: bool,
}

#[napi(object)]
pub struct JsBossChoiceItem {
    pub index: u32,
    pub template_id: f64,
    pub avg_level: f64,
    pub score: f64,
}

#[napi(object)]
pub struct JsBossChoicesOut {
    pub key: String,
    pub offset: u32,
    pub ordered_indices: Vec<u32>,
}

#[napi(object)]
pub struct JsRepairMemberIn {
    pub id: f64,
    pub level: f64,
    pub role: String,
    pub ready: bool,
    pub cooldown_active: bool,
    pub has_aggression: bool,
    pub hydrated: bool,
}

#[napi(object)]
pub struct JsRepairSurvivingOut {
    pub base_indices: Vec<u32>,
    pub min_level: f64,
    pub max_level: f64,
    pub empty: bool,
}

#[napi(object)]
pub struct JsRepairRankItem {
    pub index: u32,
    pub id: f64,
    pub hydrated: bool,
    pub in_other_queue_tank: bool,
    pub score: f64,
}

#[napi(object)]
pub struct JsForecastOutcomeOut {
    pub queue_cursor: u32,
    pub swap_index: Option<u32>,
}

#[napi(object)]
pub struct JsPartyMemberReadyIn {
    pub id: f64,
    pub phase: String,
    pub has_account: bool,
    pub activity: String,
    pub wait_combat: bool,
    pub wait_until: f64,
    pub travel: bool,
    pub supply_errand: bool,
    pub warehouse_workflow: bool,
    pub hp: f64,
}

#[napi]
pub struct ColdResHrRaidDirector {
    inner: RaidDirectorState,
}

impl Default for ColdResHrRaidDirector {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl ColdResHrRaidDirector {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: RaidDirectorState::new(),
        }
    }

    #[napi(getter)]
    pub fn due(&self) -> Option<String> {
        self.inner.due.clone()
    }

    #[napi(setter)]
    pub fn set_due(&mut self, val: Option<String>) {
        self.inner.due = val;
    }

    #[napi(getter)]
    pub fn pacing_at(&self) -> f64 {
        self.inner.pacing_at
    }

    #[napi(setter)]
    pub fn set_pacing_at(&mut self, val: f64) {
        self.inner.pacing_at = val;
    }

    #[napi(getter)]
    pub fn pool_at_failure(&self) -> Option<u32> {
        self.inner.pool_at_failure
    }

    #[napi(setter)]
    pub fn set_pool_at_failure(&mut self, val: Option<u32>) {
        self.inner.pool_at_failure = val;
    }

    #[napi(getter)]
    pub fn failure_status(&self) -> Option<String> {
        self.inner.failure_status.clone()
    }

    #[napi(setter)]
    pub fn set_failure_status(&mut self, val: Option<String>) {
        self.inner.failure_status = val;
    }

    #[napi(getter)]
    pub fn next_cooldown_wake_at(&self) -> f64 {
        self.inner.next_cooldown_wake_at
    }

    #[napi(setter)]
    pub fn set_next_cooldown_wake_at(&mut self, val: f64) {
        self.inner.next_cooldown_wake_at = val;
    }

    #[napi(getter)]
    pub fn draining(&self) -> bool {
        self.inner.draining
    }

    #[napi(setter)]
    pub fn set_draining(&mut self, val: bool) {
        self.inner.draining = val;
    }

    #[napi(getter)]
    pub fn last_formed_at(&self) -> f64 {
        self.inner.last_formed_at
    }

    #[napi(setter)]
    pub fn set_last_formed_at(&mut self, val: f64) {
        self.inner.last_formed_at = val;
    }

    #[napi(getter)]
    pub fn last_pulse_at(&self) -> f64 {
        self.inner.last_pulse_at
    }

    #[napi(setter)]
    pub fn set_last_pulse_at(&mut self, val: f64) {
        self.inner.last_pulse_at = val;
    }

    #[napi(getter)]
    pub fn next_forecast_at(&self) -> f64 {
        self.inner.next_forecast_at
    }

    #[napi(setter)]
    pub fn set_next_forecast_at(&mut self, val: f64) {
        self.inner.next_forecast_at = val;
    }

    #[napi(getter)]
    pub fn roster_cursor(&self) -> u32 {
        self.inner.roster_cursor as u32
    }

    #[napi(setter)]
    pub fn set_roster_cursor(&mut self, val: u32) {
        self.inner.roster_cursor = val as usize;
    }

    #[napi(getter)]
    pub fn roster_window_cursor(&self) -> u32 {
        self.inner.roster_window_cursor as u32
    }

    #[napi(setter)]
    pub fn set_roster_window_cursor(&mut self, val: u32) {
        self.inner.roster_window_cursor = val as usize;
    }

    #[napi(getter)]
    pub fn deferred_rosters(&self) -> Vec<Vec<f64>> {
        self.inner
            .deferred_rosters
            .iter()
            .map(|r| r.iter().map(|&id| id as f64).collect())
            .collect()
    }

    #[napi(setter)]
    pub fn set_deferred_rosters(&mut self, val: Vec<Vec<f64>>) {
        self.inner.deferred_rosters = val
            .into_iter()
            .map(|r| r.into_iter().map(to_id_i64).collect())
            .collect();
    }

    #[napi(getter)]
    pub fn keystones_at_failure(&self) -> Option<JsKeystones> {
        self.inner
            .keystones_at_failure
            .map(|(tank, healer)| JsKeystones { tank, healer })
    }

    #[napi]
    pub fn changed_since_failure_ids(&self) -> Vec<f64> {
        let mut ids: Vec<i64> = self.inner.changed_since_failure.iter().copied().collect();
        ids.sort_unstable();
        ids.into_iter().map(|id| id as f64).collect()
    }

    #[napi]
    pub fn unreachable_boss_ids(&self) -> Vec<f64> {
        let mut ids: Vec<i64> = self.inner.unreachable_bosses.iter().copied().collect();
        ids.sort_unstable();
        ids.into_iter().map(|id| id as f64).collect()
    }

    #[napi]
    pub fn wake(&mut self, reason: String, active: bool) {
        self.inner.wake(&reason, active);
    }

    #[napi]
    pub fn reset_world(&mut self, active: bool) {
        self.inner.reset_world(active);
    }

    #[napi]
    pub fn stop(&mut self) {
        self.inner.stop();
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn step_pool_publication_unchanged(
        &mut self,
        id: f64,
        pool_size: u32,
        level: f64,
        class_id: f64,
        has_cash: bool,
        gear_sig: String,
        cooldown_until: f64,
        clock: f64,
        active: bool,
    ) -> JsPoolPubUnchangedOut {
        let (handled, woke) = self.inner.step_pool_publication_unchanged(
            to_id_i64(id),
            pool_size,
            level,
            to_id_i64(class_id),
            has_cash,
            &gear_sig,
            cooldown_until,
            clock,
            active,
        );
        JsPoolPubUnchangedOut { handled, woke }
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn commit_pool_publication_meta(
        &mut self,
        id: f64,
        pool_size: u32,
        level: f64,
        class_id: f64,
        has_cash: bool,
        gear_sig: String,
        role: String,
        ready: bool,
        cooldown_until: f64,
        clock: f64,
        active: bool,
    ) -> bool {
        self.inner.commit_pool_publication_meta(
            to_id_i64(id),
            pool_size,
            level,
            to_id_i64(class_id),
            has_cash,
            &gear_sig,
            &role,
            ready,
            cooldown_until,
            clock,
            active,
        )
    }

    #[napi]
    pub fn on_pool_removal(&mut self, id: f64) {
        self.inner.on_pool_removal(to_id_i64(id));
    }

    #[napi]
    pub fn arm_failure_state(
        &mut self,
        status: String,
        timestamp: f64,
        entries: Vec<JsArmFailureEntry>,
    ) {
        let converted: Vec<ArmFailureEntry> = entries
            .into_iter()
            .map(|e| ArmFailureEntry {
                id: to_id_i64(e.id),
                level: e.level,
                class_id: to_id_i64(e.class_id),
                role: e.role,
                ready: e.ready,
                has_cash: e.has_cash,
                gear_sig: e.gear_sig,
                cooldown_until: e.cooldown_until,
            })
            .collect();
        self.inner.arm_failure_state(&status, timestamp, &converted);
    }

    #[napi]
    pub fn finish_search_step(
        &mut self,
        status: String,
        has_pending_search: bool,
    ) -> JsFinishSearchStepOut {
        let out = self.inner.finish_search_step(&status, has_pending_search);
        JsFinishSearchStepOut {
            record_counters: out.record_counters,
            trace_reason: out.trace_reason,
            needs_arm_failure: out.needs_arm_failure,
            pending_rosters: out.pending_rosters,
        }
    }

    #[napi]
    pub fn retire_roster(&mut self, ids: Float64Array) -> u32 {
        let raw: Vec<i64> = ids.iter().map(|&v| to_id_i64(v)).collect();
        self.inner.retire_roster(&raw)
    }

    #[napi]
    pub fn replace_deferred_roster(
        &mut self,
        old_ids: Float64Array,
        new_ids: Float64Array,
    ) -> u32 {
        let old_raw: Vec<i64> = old_ids.iter().map(|&v| to_id_i64(v)).collect();
        let new_raw: Vec<i64> = new_ids.iter().map(|&v| to_id_i64(v)).collect();
        self.inner.replace_deferred_roster(&old_raw, &new_raw)
    }

    #[napi]
    pub fn refill_forecast_budget(&mut self, timestamp: f64) -> JsCpuBudgetState {
        let out = self.inner.refill_forecast_budget(timestamp);
        JsCpuBudgetState {
            available_ms: out.available_ms,
            debt_ms: out.debt_ms,
        }
    }

    #[napi]
    pub fn consume_forecast_budget(
        &mut self,
        work_ms: f64,
        utilization: f64,
        lag_ms: f64,
        now_ts: f64,
    ) -> JsForecastBudgetConsumeOut {
        let out = self
            .inner
            .consume_forecast_budget(work_ms, utilization, lag_ms, now_ts);
        JsForecastBudgetConsumeOut {
            available_ms: out.available_ms,
            debt_ms: out.debt_ms,
            next_forecast_at: out.next_forecast_at,
            cpu_exhausted: out.cpu_exhausted,
        }
    }

    #[napi]
    pub fn pre_pulse_check(
        &mut self,
        timestamp: f64,
        active: bool,
        interval_ms: f64,
        admitted_objective_count: u32,
        max_parties: u32,
    ) -> bool {
        self.inner.pre_pulse_check(
            timestamp,
            active,
            interval_ms,
            admitted_objective_count,
            max_parties,
        )
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn pulse_admit_and_budget(
        &mut self,
        timestamp: f64,
        has_pending_search: bool,
        can_work: bool,
        pressure_ready: bool,
        lag_ms: f64,
        utilization: f64,
        no_pending_goals: bool,
    ) -> JsPulseBudgetCheckOut {
        let out = self.inner.pulse_admit_and_budget(
            timestamp,
            has_pending_search,
            can_work,
            pressure_ready,
            lag_ms,
            utilization,
            no_pending_goals,
        );
        JsPulseBudgetCheckOut {
            proceed: out.proceed,
            load_deferral: out.load_deferral,
            deferred_search: out.deferred_search,
            available_ms: out.available_ms,
            debt_ms: out.debt_ms,
            next_forecast_at: out.next_forecast_at,
            reason: out.reason,
        }
    }

    #[napi]
    pub fn on_boss_spawned(&mut self, id: f64, active: bool) {
        self.inner.unreachable_bosses.remove(&to_id_i64(id));
        self.inner.wake("boss_spawned", active);
    }

    #[napi]
    pub fn observe_discovery_shortlist(
        &mut self,
        drain_only: bool,
        has_proposals: bool,
        candidates_len: u32,
    ) -> JsEndDrainOut {
        let out = self
            .inner
            .observe_discovery_shortlist(drain_only, has_proposals, candidates_len);
        JsEndDrainOut {
            action: out.action,
            pending_rosters: out.pending_rosters,
        }
    }

    #[napi]
    pub fn order_discovery_queues(
        &mut self,
        proposals: Vec<Vec<f64>>,
        priority_ids: Option<Float64Array>,
    ) -> Vec<JsOrderedQueue> {
        let props: Vec<Vec<i64>> = proposals
            .into_iter()
            .map(|r| r.into_iter().map(to_id_i64).collect())
            .collect();
        let prio_vec: Option<Vec<i64>> =
            priority_ids.map(|arr| arr.iter().map(|&v| to_id_i64(v)).collect());
        self.inner
            .order_discovery_queues(props, prio_vec.as_deref())
            .into_iter()
            .map(|q| JsOrderedQueue {
                ids: q.ids.into_iter().map(|id| id as f64).collect(),
                priority: q.priority,
            })
            .collect()
    }

    #[napi]
    pub fn rank_and_rotate_boss_choices(
        &self,
        key: String,
        items: Vec<JsBossChoiceItem>,
    ) -> JsBossChoicesOut {
        let converted: Vec<BossChoiceItem> = items
            .into_iter()
            .map(|i| BossChoiceItem {
                index: i.index as usize,
                template_id: to_id_i64(i.template_id),
                avg_level: i.avg_level,
                score: i.score,
            })
            .collect();
        let out = self.inner.rank_and_rotate_boss_choices(&key, converted);
        JsBossChoicesOut {
            key: out.key,
            offset: out.offset as u32,
            ordered_indices: out.ordered_indices.into_iter().map(|i| i as u32).collect(),
        }
    }

    #[napi]
    pub fn update_boss_cursor(&mut self, key: String, offset: u32, cursor: u32, len: u32) {
        self.inner
            .update_boss_cursor(&key, offset as usize, cursor as usize, len as usize);
    }

    #[napi]
    pub fn clear_encounters(&mut self) {
        self.inner.encounters.clear();
    }

    #[napi]
    pub fn delete_encounter(&mut self, party_id: String) {
        self.inner.encounters.remove(&party_id);
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn observe_progress(
        &mut self,
        party_id: String,
        hot_started_at: f64,
        boss_hp: f64,
        minions: Vec<JsMinionSnap>,
        landed_support_ats: Float64Array,
        any_prepared: bool,
        timestamp: f64,
    ) -> JsProgressSummary {
        let m_snaps: Vec<MinionSnap> = minions
            .into_iter()
            .map(|m| MinionSnap {
                id: to_id_i64(m.id),
                hp: m.hp,
                max_hp: m.max_hp,
            })
            .collect();
        let out = self.inner.observe_progress(
            &party_id,
            hot_started_at,
            boss_hp,
            &m_snaps,
            &landed_support_ats,
            any_prepared,
            timestamp,
        );
        JsProgressSummary {
            started_at: out.started_at,
            progress_at: out.progress_at,
            hp: out.hp,
            prepared: out.prepared,
        }
    }

    #[napi]
    pub fn prune_party_tracking(&mut self, kept_ids: Vec<String>) {
        self.inner.prune_party_tracking(&kept_ids);
    }

    #[napi]
    pub fn record_placement_failure(
        &mut self,
        party_id: String,
        boss_template_id: f64,
    ) -> JsPlacementFailureOut {
        let (count, unreachable) = self
            .inner
            .record_placement_failure(&party_id, to_id_i64(boss_template_id));
        JsPlacementFailureOut { count, unreachable }
    }

    #[napi]
    pub fn clear_placement_failure(&mut self, party_id: String) {
        self.inner.clear_placement_failure(&party_id);
    }
}

#[napi]
pub fn cold_res_hr_room_available(
    spot_avg_level: f64,
    catalog_avg_levels: Float64Array,
    catalog_template_ids: Float64Array,
    alive_ids: Float64Array,
    claimed_ids: Float64Array,
    alive_fraction: f64,
) -> Result<bool> {
    if catalog_avg_levels.len() != catalog_template_ids.len() {
        return Err(Error::from_reason(
            "cold_res_hr_room_available catalog array length mismatch",
        ));
    }
    let tpl_ids: Vec<i64> = catalog_template_ids
        .iter()
        .map(|&v| to_id_i64(v))
        .collect();
    let alive: Vec<i64> = alive_ids.iter().map(|&v| to_id_i64(v)).collect();
    let claimed: Vec<i64> = claimed_ids.iter().map(|&v| to_id_i64(v)).collect();
    Ok(hot_raid_lifecycle::room_available(
        spot_avg_level,
        &catalog_avg_levels,
        &tpl_ids,
        &alive,
        &claimed,
        alive_fraction,
    ))
}

#[napi]
pub fn cold_res_hr_filter_repair_surviving_base(
    members: Vec<JsRepairMemberIn>,
    hydrate_budget: u32,
    hydrate_constrained: bool,
) -> JsRepairSurvivingOut {
    let converted: Vec<RepairMemberIn> = members
        .into_iter()
        .map(|m| RepairMemberIn {
            id: to_id_i64(m.id),
            level: m.level,
            role: m.role,
            ready: m.ready,
            cooldown_active: m.cooldown_active,
            has_aggression: m.has_aggression,
            hydrated: m.hydrated,
        })
        .collect();
    let out = hot_raid_lifecycle::filter_repair_surviving_base(
        &converted,
        hydrate_budget as usize,
        hydrate_constrained,
    );
    JsRepairSurvivingOut {
        base_indices: out.base_indices.into_iter().map(|i| i as u32).collect(),
        min_level: out.min_level,
        max_level: out.max_level,
        empty: out.empty,
    }
}

#[napi]
pub fn cold_res_hr_sort_repair_role_candidates(
    items: Vec<JsRepairRankItem>,
    is_tank: bool,
    prefer_hydrated: bool,
) -> Vec<u32> {
    let converted: Vec<RepairRankItem> = items
        .into_iter()
        .map(|i| RepairRankItem {
            index: i.index as usize,
            id: to_id_i64(i.id),
            hydrated: i.hydrated,
            in_other_queue_tank: i.in_other_queue_tank,
            score: i.score,
        })
        .collect();
    hot_raid_lifecycle::sort_repair_role_candidates(converted, is_tank, prefer_hydrated)
        .into_iter()
        .map(|i| i as u32)
        .collect()
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn cold_res_hr_classify_forecast_outcome(
    ready: bool,
    reason: String,
    reasons: Vec<String>,
    selected_full_forecast: Option<bool>,
    inspected: u32,
    choices_len: u32,
    start_cursor: u32,
    spot_index_in_choices: Option<u32>,
) -> JsForecastOutcomeOut {
    let (queue_cursor, swap_index) = hot_raid_lifecycle::classify_forecast_outcome(
        ready,
        &reason,
        &reasons,
        selected_full_forecast,
        inspected as usize,
        choices_len as usize,
        start_cursor as usize,
        spot_index_in_choices.map(|i| i as usize),
    );
    JsForecastOutcomeOut {
        queue_cursor: queue_cursor as u32,
        swap_index: swap_index.map(|i| i as u32),
    }
}

#[napi]
pub fn cold_res_hr_first_unready_party_member(
    members: Vec<JsPartyMemberReadyIn>,
    timestamp: f64,
    can_continue: bool,
) -> Option<String> {
    let converted: Vec<PartyMemberReadyIn> = members
        .into_iter()
        .map(|m| PartyMemberReadyIn {
            id: to_id_i64(m.id),
            phase: m.phase,
            has_account: m.has_account,
            activity: m.activity,
            wait_combat: m.wait_combat,
            wait_until: m.wait_until,
            travel: m.travel,
            supply_errand: m.supply_errand,
            warehouse_workflow: m.warehouse_workflow,
            hp: m.hp,
        })
        .collect();
    hot_raid_lifecycle::first_unready_party_member(&converted, timestamp, can_continue)
}
