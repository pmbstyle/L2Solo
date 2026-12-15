//! Thin `worker_threads`-safe Node-API bindings for `l2_population_state_core::population_service_core`.

use l2_population_state_core::population_service_core::{
    self, ActivationCandidateInput, CheckpointPressureInput, ColdApplyGatesInput,
    ColdResolvePlanInput, CooldownSessionInput, CraftOutcomeInput, FormationBudgetGateInput,
    FormationGroupInput, FormationMemberInput, MarketBreakResumeInput, MarketListingIntentInput,
    MarketStepPlanInput, ObjectiveCandidateInput, OrdinaryPartyReleaseGateInput, OverdueLogInput,
    PlayerLocInput, RecruitCandidateInput, RecruitPartyInput, SpotCandidateInput, SpotCountEntry,
    VerdictMemberInput, WalResetEvalInput,
};
use napi_derive::napi;

#[napi(object)]
pub struct PopStPsSpotCandidateInput {
    pub index: u32,
    pub spot_id: Option<String>,
    pub level: Option<f64>,
    pub is_planned: Option<bool>,
    pub is_party_waiter: Option<bool>,
    pub wait_requested_at: Option<f64>,
}

#[napi(object)]
pub struct PopStPsSpotCountEntry {
    pub spot_id: String,
    pub count: Option<f64>,
}

#[napi]
pub fn pop_st_ps_group_by_spot(
    candidates: Vec<PopStPsSpotCandidateInput>,
    prioritize_party_wait: bool,
    active_parties_by_spot: Vec<PopStPsSpotCountEntry>,
) -> Vec<Vec<u32>> {
    let core_cands: Vec<SpotCandidateInput> = candidates
        .into_iter()
        .map(|c| SpotCandidateInput {
            index: c.index,
            spot_id: c.spot_id.unwrap_or_default(),
            level: c.level.unwrap_or(1.0),
            is_planned: c.is_planned.unwrap_or(false),
            is_party_waiter: c.is_party_waiter.unwrap_or(false),
            wait_requested_at: c.wait_requested_at.unwrap_or(0.0),
        })
        .collect();
    let core_counts: Vec<SpotCountEntry> = active_parties_by_spot
        .into_iter()
        .map(|e| SpotCountEntry {
            spot_id: e.spot_id,
            count: e.count.unwrap_or(0.0),
        })
        .collect();
    population_service_core::group_by_spot(&core_cands, prioritize_party_wait, &core_counts)
}

#[napi(object)]
pub struct PopStPsObjectiveCandidateInput {
    pub index: u32,
    pub key: String,
    pub spot_id: Option<String>,
    pub level: Option<f64>,
    pub raw_level: Option<f64>,
    pub is_support: Option<bool>,
    pub meeting_key: Option<String>,
    pub is_craft_material: Option<bool>,
    pub is_party_waiter: Option<bool>,
    pub objective_open: Option<bool>,
    pub objective_required: Option<bool>,
    pub objective_requested_at: Option<f64>,
}

#[napi]
pub fn pop_st_ps_group_by_objective(
    candidates: Vec<PopStPsObjectiveCandidateInput>,
    default_level_range: i32,
    prioritize_party_wait: bool,
    timestamp: f64,
    active_parties_by_spot: Vec<PopStPsSpotCountEntry>,
) -> Vec<Vec<u32>> {
    let core_cands: Vec<ObjectiveCandidateInput> = candidates
        .into_iter()
        .map(|c| ObjectiveCandidateInput {
            index: c.index,
            key: c.key,
            spot_id: c.spot_id.unwrap_or_default(),
            level: c.level.unwrap_or(1.0),
            raw_level: c.raw_level.unwrap_or(f64::NAN),
            is_support: c.is_support.unwrap_or(false),
            meeting_key: c.meeting_key,
            is_craft_material: c.is_craft_material.unwrap_or(false),
            is_party_waiter: c.is_party_waiter.unwrap_or(false),
            objective_open: c.objective_open.unwrap_or(false),
            objective_required: c.objective_required.unwrap_or(false),
            objective_requested_at: c.objective_requested_at.unwrap_or(0.0),
        })
        .collect();
    let core_counts: Vec<SpotCountEntry> = active_parties_by_spot
        .into_iter()
        .map(|e| SpotCountEntry {
            spot_id: e.spot_id,
            count: e.count.unwrap_or(0.0),
        })
        .collect();
    population_service_core::group_by_objective(
        &core_cands,
        default_level_range,
        prioritize_party_wait,
        timestamp,
        &core_counts,
    )
}

#[napi(object)]
pub struct PopStPsRecruitCandidateInput {
    pub index: u32,
    pub level: Option<f64>,
    pub spot_id: Option<String>,
    pub key: String,
    pub seeking: Option<bool>,
    pub request_priority: Option<String>,
    pub is_craft_material_request: Option<bool>,
    pub obj_spot_id: Option<String>,
    pub obj_npc_id: Option<f64>,
    pub obj_clan_goal_key: Option<String>,
}

#[napi(object)]
pub struct PopStPsRecruitPartyInput {
    pub index: u32,
    pub leader_level: Option<f64>,
    pub leader_is_cold: Option<bool>,
    pub spot_id: Option<String>,
    pub member_count: u32,
    pub max_size: u32,
    pub has_travel: Option<bool>,
    pub has_pve_encounter: Option<bool>,
    pub has_pending_market_break: Option<bool>,
    pub has_pending_recruits: Option<bool>,
    pub has_objective: Option<bool>,
    pub obj_grouping_key: Option<String>,
    pub obj_spot_id: Option<String>,
    pub obj_npc_id: Option<f64>,
    pub obj_clan_goal_key: Option<String>,
    pub obj_is_open_roster: Option<bool>,
    pub obj_is_craft_material: Option<bool>,
}

#[napi(object)]
pub struct PopStPsRecruitPartyMatch {
    pub party_index: u32,
    pub candidate_indices: Vec<u32>,
}

#[napi(object)]
pub struct PopStPsRecruitPlanResult {
    pub matched_parties: Vec<PopStPsRecruitPartyMatch>,
    pub skipped_count: u32,
}

#[napi]
pub fn pop_st_ps_plan_party_recruitment(
    candidates: Vec<PopStPsRecruitCandidateInput>,
    parties: Vec<PopStPsRecruitPartyInput>,
    default_level_range: f64,
) -> PopStPsRecruitPlanResult {
    let core_cands: Vec<RecruitCandidateInput> = candidates
        .into_iter()
        .map(|c| RecruitCandidateInput {
            index: c.index,
            level: c.level.unwrap_or(0.0),
            spot_id: c.spot_id.unwrap_or_default(),
            key: c.key,
            seeking: c.seeking.unwrap_or(false),
            request_priority: c.request_priority.unwrap_or_default(),
            is_craft_material_request: c.is_craft_material_request.unwrap_or(false),
            obj_spot_id: c.obj_spot_id.unwrap_or_default(),
            obj_npc_id: c.obj_npc_id.unwrap_or(0.0),
            obj_clan_goal_key: c.obj_clan_goal_key.unwrap_or_default(),
        })
        .collect();
    let core_parties: Vec<RecruitPartyInput> = parties
        .into_iter()
        .map(|p| RecruitPartyInput {
            index: p.index,
            leader_level: p.leader_level.unwrap_or(0.0),
            leader_is_cold: p.leader_is_cold.unwrap_or(false),
            spot_id: p.spot_id.unwrap_or_default(),
            member_count: p.member_count,
            max_size: p.max_size,
            has_travel: p.has_travel.unwrap_or(false),
            has_pve_encounter: p.has_pve_encounter.unwrap_or(false),
            has_pending_market_break: p.has_pending_market_break.unwrap_or(false),
            has_pending_recruits: p.has_pending_recruits.unwrap_or(false),
            has_objective: p.has_objective.unwrap_or(false),
            obj_grouping_key: p.obj_grouping_key.unwrap_or_default(),
            obj_spot_id: p.obj_spot_id.unwrap_or_default(),
            obj_npc_id: p.obj_npc_id.unwrap_or(0.0),
            obj_clan_goal_key: p.obj_clan_goal_key.unwrap_or_default(),
            obj_is_open_roster: p.obj_is_open_roster.unwrap_or(false),
            obj_is_craft_material: p.obj_is_craft_material.unwrap_or(false),
        })
        .collect();
    let res = population_service_core::plan_party_recruitment(
        &core_cands,
        &core_parties,
        default_level_range,
    );
    PopStPsRecruitPlanResult {
        matched_parties: res
            .matched_parties
            .into_iter()
            .map(|m| PopStPsRecruitPartyMatch {
                party_index: m.party_index,
                candidate_indices: m.candidate_indices,
            })
            .collect(),
        skipped_count: res.skipped_count,
    }
}

#[napi]
pub fn pop_st_ps_party_formation_budget_ms(
    activity_protected: bool,
    player_budget_ms: f64,
    idle_budget_ms: f64,
    lag_ms: f64,
    lag_throttle_ms: f64,
    lag_abort_ms: f64,
) -> f64 {
    population_service_core::party_formation_budget_ms(
        activity_protected,
        player_budget_ms,
        idle_budget_ms,
        lag_ms,
        lag_throttle_ms,
        lag_abort_ms,
    )
}

#[napi(object)]
pub struct PopStPsFormationBudgetGateInput {
    pub enabled: bool,
    pub background_party_enabled: bool,
    pub party_formation_running: bool,
    pub resolving: bool,
    pub activity_protected: bool,
    pub membership_writes_wait: bool,
    pub player_budget_ms: f64,
    pub idle_budget_ms: f64,
    pub lag_ms: f64,
    pub lag_throttle_ms: f64,
    pub lag_abort_ms: f64,
}

#[napi(object)]
pub struct PopStPsFormationBudgetGateResult {
    pub proceed: bool,
    pub budget_ms: f64,
    pub set_pending: bool,
    pub record_deferral: bool,
}

#[napi]
pub fn pop_st_ps_party_formation_budget_gate(
    input: PopStPsFormationBudgetGateInput,
) -> PopStPsFormationBudgetGateResult {
    let res = population_service_core::party_formation_budget_gate(&FormationBudgetGateInput {
        enabled: input.enabled,
        background_party_enabled: input.background_party_enabled,
        party_formation_running: input.party_formation_running,
        resolving: input.resolving,
        activity_protected: input.activity_protected,
        membership_writes_wait: input.membership_writes_wait,
        player_budget_ms: input.player_budget_ms,
        idle_budget_ms: input.idle_budget_ms,
        lag_ms: input.lag_ms,
        lag_throttle_ms: input.lag_throttle_ms,
        lag_abort_ms: input.lag_abort_ms,
    });
    PopStPsFormationBudgetGateResult {
        proceed: res.proceed,
        budget_ms: res.budget_ms,
        set_pending: res.set_pending,
        record_deferral: res.record_deferral,
    }
}

#[napi(object)]
pub struct PopStPsFormationMemberInput {
    pub index: u32,
    pub character_id: f64,
    pub objective_open: Option<bool>,
    pub objective_required: Option<bool>,
    pub is_clan_required: Option<bool>,
    pub is_training: Option<bool>,
    pub is_craft_material: Option<bool>,
    pub min_size: u32,
    pub max_size: u32,
    pub level_range: Option<f64>,
    pub moved: Option<bool>,
}

#[napi(object)]
pub struct PopStPsFormationGroupInput {
    pub group_index: u32,
    pub members: Vec<PopStPsFormationMemberInput>,
}

#[napi(object)]
pub struct PopStPsFormationGroupPlan {
    pub group_index: u32,
    pub action: String,
    pub unformable_reason: Option<String>,
    pub is_craft_material: bool,
    pub min_size: u32,
    pub max_size: u32,
    pub level_range: Option<f64>,
    pub prefer_damage: bool,
    pub try_asked_first: bool,
    pub asked_member_indices: Vec<u32>,
    pub group_member_indices: Vec<u32>,
    pub anchor_ids: Vec<f64>,
    pub objective_member_index: u32,
}

#[napi(object)]
pub struct PopStPsFormationGroupsPlanResult {
    pub should_wait_slot: bool,
    pub max_new_parties: u32,
    pub plans: Vec<PopStPsFormationGroupPlan>,
}

#[napi]
pub fn pop_st_ps_plan_formation_groups(
    groups: Vec<PopStPsFormationGroupInput>,
    capacity_limit: u32,
    active_parties: u32,
    batch_size: u32,
    activity_protected: bool,
    has_moved_set: bool,
    moved_ids: Vec<f64>,
) -> PopStPsFormationGroupsPlanResult {
    let core_groups: Vec<FormationGroupInput> = groups
        .into_iter()
        .map(|g| FormationGroupInput {
            group_index: g.group_index,
            members: g
                .members
                .into_iter()
                .map(|m| FormationMemberInput {
                    index: m.index,
                    character_id: m.character_id,
                    objective_open: m.objective_open.unwrap_or(false),
                    objective_required: m.objective_required.unwrap_or(false),
                    is_clan_required: m.is_clan_required.unwrap_or(false),
                    is_training: m.is_training.unwrap_or(false),
                    is_craft_material: m.is_craft_material.unwrap_or(false),
                    min_size: m.min_size,
                    max_size: m.max_size,
                    level_range: m.level_range,
                    moved: m.moved.unwrap_or(false),
                })
                .collect(),
        })
        .collect();
    let res = population_service_core::plan_formation_groups(
        &core_groups,
        capacity_limit,
        active_parties,
        batch_size,
        activity_protected,
        has_moved_set,
        &moved_ids,
    );
    PopStPsFormationGroupsPlanResult {
        should_wait_slot: res.should_wait_slot,
        max_new_parties: res.max_new_parties,
        plans: res
            .plans
            .into_iter()
            .map(|p| PopStPsFormationGroupPlan {
                group_index: p.group_index,
                action: p.action,
                unformable_reason: p.unformable_reason,
                is_craft_material: p.is_craft_material,
                min_size: p.min_size,
                max_size: p.max_size,
                level_range: p.level_range,
                prefer_damage: p.prefer_damage,
                try_asked_first: p.try_asked_first,
                asked_member_indices: p.asked_member_indices,
                group_member_indices: p.group_member_indices,
                anchor_ids: p.anchor_ids,
                objective_member_index: p.objective_member_index,
            })
            .collect(),
    }
}

#[napi(object)]
pub struct PopStPsActivationCandidateInput {
    pub index: u32,
    pub activity: Option<String>,
    pub is_busy: Option<bool>,
    pub party_id: Option<String>,
    pub party_active: Option<bool>,
    pub has_craft_shop: Option<bool>,
}

#[napi]
pub fn pop_st_ps_order_activation_candidates(
    candidates: Vec<PopStPsActivationCandidateInput>,
) -> Vec<u32> {
    let core: Vec<ActivationCandidateInput> = candidates
        .into_iter()
        .map(|c| ActivationCandidateInput {
            index: c.index,
            activity: c.activity.unwrap_or_default(),
            is_busy: c.is_busy.unwrap_or(false),
            party_id: c.party_id.unwrap_or_default(),
            party_active: c.party_active.unwrap_or(false),
            has_craft_shop: c.has_craft_shop.unwrap_or(false),
        })
        .collect();
    population_service_core::order_activation_candidates(&core)
}

#[napi(object)]
pub struct PopStPsPlayerLocInput {
    pub loc_x: Option<f64>,
    pub loc_y: Option<f64>,
}

#[napi(object)]
pub struct PopStPsCooldownSessionInput {
    pub index: u32,
    pub loc_x: Option<f64>,
    pub loc_y: Option<f64>,
    pub hot_party_id: Option<String>,
    pub party_keep_hot: Option<bool>,
    pub party_raid_failure_ready: Option<bool>,
    pub population_hot_at: Option<f64>,
    pub pvp_encounter: Option<bool>,
}

#[napi(object)]
pub struct PopStPsCooldownSelection {
    pub index: u32,
    pub reason: String,
    pub ignore_visibility: bool,
}

#[napi]
pub fn pop_st_ps_select_cooldown_candidates(
    sessions: Vec<PopStPsCooldownSessionInput>,
    players: Vec<PopStPsPlayerLocInput>,
    now: f64,
    cooldown_radius: f64,
    cooldown_grace_ms: f64,
    cooldown_batch_size: f64,
) -> Vec<PopStPsCooldownSelection> {
    let core_sessions: Vec<CooldownSessionInput> = sessions
        .into_iter()
        .map(|s| CooldownSessionInput {
            index: s.index,
            loc_x: s.loc_x.unwrap_or(0.0),
            loc_y: s.loc_y.unwrap_or(0.0),
            hot_party_id: s.hot_party_id.unwrap_or_default(),
            party_keep_hot: s.party_keep_hot.unwrap_or(false),
            party_raid_failure_ready: s.party_raid_failure_ready.unwrap_or(false),
            population_hot_at: s.population_hot_at.unwrap_or(0.0),
            pvp_encounter: s.pvp_encounter.unwrap_or(false),
        })
        .collect();
    let core_players: Vec<PlayerLocInput> = players
        .into_iter()
        .map(|p| PlayerLocInput {
            loc_x: p.loc_x.unwrap_or(0.0),
            loc_y: p.loc_y.unwrap_or(0.0),
        })
        .collect();
    population_service_core::select_cooldown_candidates(
        &core_sessions,
        &core_players,
        now,
        cooldown_radius,
        cooldown_grace_ms,
        cooldown_batch_size,
    )
    .into_iter()
    .map(|r| PopStPsCooldownSelection {
        index: r.index,
        reason: r.reason,
        ignore_visibility: r.ignore_visibility,
    })
    .collect()
}

#[napi(object)]
pub struct PopStPsCheckpointPressureInput {
    pub last_after_bytes: Option<f64>,
    pub last_before_bytes: Option<f64>,
    pub last_generation_bytes: Option<f64>,
    pub last_reset_at: Option<f64>,
    pub reset_wal_bytes: Option<f64>,
    pub reset_growth_bytes: Option<f64>,
}

#[napi(object)]
pub struct PopStPsCheckpointPressureResult {
    pub wal_bytes: f64,
    pub generation_bytes: f64,
    pub growth_bytes: f64,
    pub reset_growth_bytes: f64,
    pub reset_due: bool,
}

fn to_core_pressure(i: &PopStPsCheckpointPressureInput) -> CheckpointPressureInput {
    CheckpointPressureInput {
        last_after_bytes: i.last_after_bytes.unwrap_or(0.0),
        last_before_bytes: i.last_before_bytes.unwrap_or(0.0),
        last_generation_bytes: i.last_generation_bytes.unwrap_or(0.0),
        last_reset_at: i.last_reset_at.unwrap_or(0.0),
        reset_wal_bytes: i.reset_wal_bytes.unwrap_or(0.0),
        reset_growth_bytes: i.reset_growth_bytes.unwrap_or(0.0),
    }
}

#[napi]
pub fn pop_st_ps_checkpoint_pressure(
    input: PopStPsCheckpointPressureInput,
) -> PopStPsCheckpointPressureResult {
    let r = population_service_core::checkpoint_pressure(&to_core_pressure(&input));
    PopStPsCheckpointPressureResult {
        wal_bytes: r.wal_bytes,
        generation_bytes: r.generation_bytes,
        growth_bytes: r.growth_bytes,
        reset_growth_bytes: r.reset_growth_bytes,
        reset_due: r.reset_due,
    }
}

#[napi(object)]
pub struct PopStPsWalResetEvalInput {
    pub timestamp: f64,
    pub wal_reset_running: bool,
    pub next_wal_reset_at: Option<f64>,
    pub wal_reset_estimate_retry_at: Option<f64>,
    pub wal_truncate_estimate_ms: Option<f64>,
    pub checkpoint_in_flight: Option<bool>,
    pub last_ok: Option<bool>,
    pub last_mode: Option<String>,
    pub last_busy: Option<f64>,
    pub last_log_frames: Option<f64>,
    pub last_checkpointed_frames: Option<f64>,
    pub pressure: PopStPsCheckpointPressureInput,
    pub busy_timeout_cfg_ms: Option<f64>,
    pub retry_cfg_ms: Option<f64>,
    pub cooldown_cfg_ms: Option<f64>,
    pub activity_protected: bool,
    pub governor_budget_ms: f64,
}

#[napi(object)]
pub struct PopStPsWalResetEvalResult {
    pub proceed: bool,
    pub refuse_reason: Option<String>,
    pub next_estimate_retry_at: f64,
    pub forced: bool,
    pub busy_timeout_ms: f64,
    pub estimate_ms: f64,
    pub budget_ms: f64,
    pub ran_as: Option<String>,
    pub retry_ms: f64,
    pub cooldown_ms: f64,
    pub wal_bytes: f64,
}

#[napi]
pub fn pop_st_ps_evaluate_wal_reset(
    input: PopStPsWalResetEvalInput,
) -> PopStPsWalResetEvalResult {
    let res = population_service_core::evaluate_wal_reset(&WalResetEvalInput {
        timestamp: input.timestamp,
        wal_reset_running: input.wal_reset_running,
        next_wal_reset_at: input.next_wal_reset_at.unwrap_or(0.0),
        wal_reset_estimate_retry_at: input.wal_reset_estimate_retry_at.unwrap_or(0.0),
        wal_truncate_estimate_ms: input.wal_truncate_estimate_ms.unwrap_or(0.0),
        checkpoint_in_flight: input.checkpoint_in_flight.unwrap_or(false),
        last_ok: input.last_ok.unwrap_or(false),
        last_mode: input.last_mode.unwrap_or_default(),
        last_busy: input.last_busy.unwrap_or(0.0),
        last_log_frames: input.last_log_frames.unwrap_or(0.0),
        last_checkpointed_frames: input.last_checkpointed_frames.unwrap_or(0.0),
        pressure: to_core_pressure(&input.pressure),
        busy_timeout_cfg_ms: input.busy_timeout_cfg_ms.unwrap_or(50.0),
        retry_cfg_ms: input.retry_cfg_ms.unwrap_or(5000.0),
        cooldown_cfg_ms: input.cooldown_cfg_ms.unwrap_or(60_000.0),
        activity_protected: input.activity_protected,
        governor_budget_ms: input.governor_budget_ms,
    });
    PopStPsWalResetEvalResult {
        proceed: res.proceed,
        refuse_reason: res.refuse_reason,
        next_estimate_retry_at: res.next_estimate_retry_at,
        forced: res.forced,
        busy_timeout_ms: res.busy_timeout_ms,
        estimate_ms: res.estimate_ms,
        budget_ms: res.budget_ms,
        ran_as: res.ran_as,
        retry_ms: res.retry_ms,
        cooldown_ms: res.cooldown_ms,
        wal_bytes: res.wal_bytes,
    }
}

#[napi(object)]
pub struct PopStPsStateRetentionGateResult {
    pub proceed: bool,
    pub check_wal_pressure: bool,
    pub requested_budget_ms: f64,
    pub max_lag_ms: f64,
}

#[napi]
pub fn pop_st_ps_evaluate_state_retention_gate(
    state_retention_enabled: bool,
    population_enabled: bool,
    state_retention_running: bool,
    timestamp: f64,
    next_state_retention_at: f64,
    budget_cfg_ms: f64,
    lag_throttle_cfg_ms: f64,
) -> PopStPsStateRetentionGateResult {
    let r = population_service_core::evaluate_state_retention_gate(
        state_retention_enabled,
        population_enabled,
        state_retention_running,
        timestamp,
        next_state_retention_at,
        budget_cfg_ms,
        lag_throttle_cfg_ms,
    );
    PopStPsStateRetentionGateResult {
        proceed: r.proceed,
        check_wal_pressure: r.check_wal_pressure,
        requested_budget_ms: r.requested_budget_ms,
        max_lag_ms: r.max_lag_ms,
    }
}

#[napi(object)]
pub struct PopStPsClanJobStepPlan {
    pub requested_budget_ms: f64,
    pub minimum_budget_ms: f64,
    pub normal_interval_ms: f64,
    pub continuation_interval_ms: f64,
}

#[napi]
pub fn pop_st_ps_plan_clan_job_step(
    is_founder: bool,
    activity_protected: bool,
    idle_budget_cfg: f64,
    player_budget_cfg: f64,
    resolve_interval_cfg: f64,
    bg_tick_cfg: f64,
    bg_window_cfg: f64,
) -> PopStPsClanJobStepPlan {
    let r = population_service_core::plan_clan_job_step(
        is_founder,
        activity_protected,
        idle_budget_cfg,
        player_budget_cfg,
        resolve_interval_cfg,
        bg_tick_cfg,
        bg_window_cfg,
    );
    PopStPsClanJobStepPlan {
        requested_budget_ms: r.requested_budget_ms,
        minimum_budget_ms: r.minimum_budget_ms,
        normal_interval_ms: r.normal_interval_ms,
        continuation_interval_ms: r.continuation_interval_ms,
    }
}

#[napi(object)]
pub struct PopStPsCraftOutcomeInput {
    pub character_name: Option<String>,
    pub craft_reason: Option<String>,
    pub craft_activity: Option<String>,
    pub batch_count: Option<f64>,
    pub product_name: Option<String>,
    pub station_id: Option<String>,
    pub supplemented_parts: Vec<String>,
}

#[napi(object)]
pub struct PopStPsCraftOutcomePlan {
    pub completed: bool,
    pub upsert_reason: String,
    pub should_recover_hunting: bool,
    pub should_raise_reject: bool,
    pub reject_reason: String,
    pub check_warehouse_deposit: bool,
    pub event_type: String,
    pub event_weight: u32,
    pub event_summary: String,
    pub supply_summary: String,
}

#[napi]
pub fn pop_st_ps_plan_cold_craft_outcome(
    input: PopStPsCraftOutcomeInput,
) -> PopStPsCraftOutcomePlan {
    let r = population_service_core::plan_cold_craft_outcome(&CraftOutcomeInput {
        character_name: input.character_name.unwrap_or_default(),
        craft_reason: input.craft_reason.unwrap_or_default(),
        craft_activity: input.craft_activity.unwrap_or_default(),
        batch_count: input.batch_count.unwrap_or(1.0),
        product_name: input.product_name.unwrap_or_default(),
        station_id: input.station_id.unwrap_or_default(),
        supplemented_parts: input.supplemented_parts,
    });
    PopStPsCraftOutcomePlan {
        completed: r.completed,
        upsert_reason: r.upsert_reason,
        should_recover_hunting: r.should_recover_hunting,
        should_raise_reject: r.should_raise_reject,
        reject_reason: r.reject_reason,
        check_warehouse_deposit: r.check_warehouse_deposit,
        event_type: r.event_type,
        event_weight: r.event_weight,
        event_summary: r.event_summary,
        supply_summary: r.supply_summary,
    }
}

#[napi(object)]
pub struct PopStPsMarketListingIntentInput {
    pub phase: Option<String>,
    pub activity: Option<String>,
    pub in_town: bool,
    pub current_region: Option<String>,
    pub town_visit_reason: Option<String>,
    pub town_visit_completed: bool,
    pub town_visit_town: Option<String>,
    pub has_forced_market_cleanup: bool,
    pub bag_floor_unload_reason: Option<String>,
    pub has_unused_arrows: bool,
    pub economy_activity: Option<String>,
    pub goal_type: Option<String>,
}

#[napi(object)]
pub struct PopStPsMarketListingIntentPlan {
    pub should_open: bool,
    pub sale_visit: bool,
    pub cleanup_source: String,
    pub cleanup_reason: String,
    pub clear_forced_cleanup: bool,
}

#[napi]
pub fn pop_st_ps_plan_market_listing_intent(
    input: PopStPsMarketListingIntentInput,
) -> PopStPsMarketListingIntentPlan {
    let r = population_service_core::plan_market_listing_intent(&MarketListingIntentInput {
        phase: input.phase.unwrap_or_default(),
        activity: input.activity.unwrap_or_default(),
        in_town: input.in_town,
        current_region: input.current_region.unwrap_or_default(),
        town_visit_reason: input.town_visit_reason.unwrap_or_default(),
        town_visit_completed: input.town_visit_completed,
        town_visit_town: input.town_visit_town.unwrap_or_default(),
        has_forced_market_cleanup: input.has_forced_market_cleanup,
        bag_floor_unload_reason: input.bag_floor_unload_reason,
        has_unused_arrows: input.has_unused_arrows,
        economy_activity: input.economy_activity.unwrap_or_default(),
        goal_type: input.goal_type.unwrap_or_default(),
    });
    PopStPsMarketListingIntentPlan {
        should_open: r.should_open,
        sale_visit: r.sale_visit,
        cleanup_source: r.cleanup_source,
        cleanup_reason: r.cleanup_reason,
        clear_forced_cleanup: r.clear_forced_cleanup,
    }
}

#[napi(object)]
pub struct PopStPsColdResolvePlanInput {
    pub activity: Option<String>,
    pub has_precomputed_result: bool,
    pub has_cleanup_goal: bool,
    pub rest_until: Option<f64>,
    pub has_mammon_return: bool,
    pub build_taken: bool,
    pub has_worker_plan: bool,
    pub has_acquisition_plan: bool,
    pub acquisition_target_self_id: Option<f64>,
    pub worker_target_self_id: Option<f64>,
    pub has_worker_party_request: bool,
    pub has_replan_failure: bool,
}

#[napi(object)]
pub struct PopStPsColdResolvePlanResult {
    pub cleanup_after_fight: bool,
    pub check_cleanup_travel: bool,
    pub use_transition: bool,
    pub service_branch: String,
    pub use_worker_plan: bool,
    pub increment_plan_deferred: bool,
    pub party_request_source: String,
    pub emit_fallback_event: bool,
}

#[napi]
pub fn pop_st_ps_plan_cold_resolve_step(
    input: PopStPsColdResolvePlanInput,
) -> PopStPsColdResolvePlanResult {
    let r = population_service_core::plan_cold_resolve_step(&ColdResolvePlanInput {
        activity: input.activity.unwrap_or_default(),
        has_precomputed_result: input.has_precomputed_result,
        has_cleanup_goal: input.has_cleanup_goal,
        rest_until: input.rest_until.unwrap_or(0.0),
        has_mammon_return: input.has_mammon_return,
        build_taken: input.build_taken,
        has_worker_plan: input.has_worker_plan,
        has_acquisition_plan: input.has_acquisition_plan,
        acquisition_target_self_id: input.acquisition_target_self_id.unwrap_or(0.0),
        worker_target_self_id: input.worker_target_self_id.unwrap_or(0.0),
        has_worker_party_request: input.has_worker_party_request,
        has_replan_failure: input.has_replan_failure,
    });
    PopStPsColdResolvePlanResult {
        cleanup_after_fight: r.cleanup_after_fight,
        check_cleanup_travel: r.check_cleanup_travel,
        use_transition: r.use_transition,
        service_branch: r.service_branch,
        use_worker_plan: r.use_worker_plan,
        increment_plan_deferred: r.increment_plan_deferred,
        party_request_source: r.party_request_source,
        emit_fallback_event: r.emit_fallback_event,
    }
}

#[napi(object)]
pub struct PopStPsOverdueLogInput {
    pub name: Option<String>,
    pub character_id: Option<f64>,
    pub activity: Option<String>,
    pub oldest_age_ms: Option<f64>,
    pub last_resolved_at: Option<f64>,
    pub now: f64,
    pub reason: Option<String>,
    pub carried_flags: Vec<String>,
    pub due_total: Option<f64>,
}

#[napi]
pub fn pop_st_ps_format_overdue_log(input: PopStPsOverdueLogInput) -> String {
    population_service_core::format_overdue_log(&OverdueLogInput {
        name: input.name.unwrap_or_default(),
        character_id: input.character_id.unwrap_or(0.0),
        activity: input.activity.unwrap_or_default(),
        oldest_age_ms: input.oldest_age_ms.unwrap_or(0.0),
        last_resolved_at: input.last_resolved_at.unwrap_or(0.0),
        now: input.now,
        reason: input.reason.unwrap_or_default(),
        carried_flags: input.carried_flags,
        due_total: input.due_total.unwrap_or(0.0),
    })
}

#[napi(object)]
pub struct PopStPsOrdinaryPartyReleaseGateInput {
    pub phase_is_cold: bool,
    pub hot_party_pending: bool,
    pub party_active: bool,
    pub has_clan_goal_or_op: bool,
    pub has_war_or_takeover: bool,
    pub is_raid_or_full_roster: bool,
    pub has_pvp_encounter: bool,
    pub reason: Option<String>,
    pub has_pve_encounter: bool,
    pub has_cold_competition_wait: bool,
    pub has_pending_market_break: bool,
}

#[napi]
pub fn pop_st_ps_allow_ordinary_party_release(
    input: PopStPsOrdinaryPartyReleaseGateInput,
) -> bool {
    population_service_core::allow_ordinary_party_release(&OrdinaryPartyReleaseGateInput {
        phase_is_cold: input.phase_is_cold,
        hot_party_pending: input.hot_party_pending,
        party_active: input.party_active,
        has_clan_goal_or_op: input.has_clan_goal_or_op,
        has_war_or_takeover: input.has_war_or_takeover,
        is_raid_or_full_roster: input.is_raid_or_full_roster,
        has_pvp_encounter: input.has_pvp_encounter,
        reason: input.reason.unwrap_or_default(),
        has_pve_encounter: input.has_pve_encounter,
        has_cold_competition_wait: input.has_cold_competition_wait,
        has_pending_market_break: input.has_pending_market_break,
    })
}

#[napi(object)]
pub struct PopStPsMarketStepPlanInput {
    pub purchased: bool,
    pub improved: bool,
    pub is_traveling: bool,
    pub activity: Option<String>,
    pub crystals_ready: bool,
    pub exchange_key: Option<String>,
    pub last_exchange_key: Option<String>,
    pub before_crystal_at: Option<f64>,
    pub after_crystal_at: Option<f64>,
    pub trip_edge: bool,
    pub bag_unload: bool,
    pub state_unload: bool,
}

#[napi(object)]
pub struct PopStPsMarketStepPlanResult {
    pub post_purchase_action: String,
    pub exchange_action: String,
    pub wake_visit: bool,
    pub begin_market_travel: bool,
}

#[napi]
pub fn pop_st_ps_plan_market_step_outcome(
    input: PopStPsMarketStepPlanInput,
) -> PopStPsMarketStepPlanResult {
    let r = population_service_core::plan_market_step_outcome(&MarketStepPlanInput {
        purchased: input.purchased,
        improved: input.improved,
        is_traveling: input.is_traveling,
        activity: input.activity.unwrap_or_default(),
        crystals_ready: input.crystals_ready,
        exchange_key: input.exchange_key.unwrap_or_default(),
        last_exchange_key: input.last_exchange_key.unwrap_or_default(),
        before_crystal_at: input.before_crystal_at.unwrap_or(0.0),
        after_crystal_at: input.after_crystal_at.unwrap_or(0.0),
        trip_edge: input.trip_edge,
        bag_unload: input.bag_unload,
        state_unload: input.state_unload,
    });
    PopStPsMarketStepPlanResult {
        post_purchase_action: r.post_purchase_action,
        exchange_action: r.exchange_action,
        wake_visit: r.wake_visit,
        begin_market_travel: r.begin_market_travel,
    }
}

#[napi(object)]
pub struct PopStPsMarketBreakResumeInput {
    pub cleanup_reason: Option<String>,
    pub party_status: Option<String>,
    pub same_objective: bool,
    pub party_member_count: u32,
    pub party_max_size: u32,
    pub timestamp: f64,
    pub party_next_resolve_at: Option<f64>,
}

#[napi(object)]
pub struct PopStPsMarketBreakResumePlan {
    pub is_warehouse: bool,
    pub is_meeting: bool,
    pub preserve_personal_objective: bool,
    pub action: String,
    pub next_resolve_at: f64,
    pub upsert_reason: String,
}

#[napi]
pub fn pop_st_ps_plan_market_break_resume(
    input: PopStPsMarketBreakResumeInput,
) -> PopStPsMarketBreakResumePlan {
    let r = population_service_core::plan_market_break_resume(&MarketBreakResumeInput {
        cleanup_reason: input.cleanup_reason.unwrap_or_default(),
        party_status: input.party_status.unwrap_or_default(),
        same_objective: input.same_objective,
        party_member_count: input.party_member_count,
        party_max_size: input.party_max_size,
        timestamp: input.timestamp,
        party_next_resolve_at: input.party_next_resolve_at.unwrap_or(0.0),
    });
    PopStPsMarketBreakResumePlan {
        is_warehouse: r.is_warehouse,
        is_meeting: r.is_meeting,
        preserve_personal_objective: r.preserve_personal_objective,
        action: r.action,
        next_resolve_at: r.next_resolve_at,
        upsert_reason: r.upsert_reason,
    }
}

#[napi(object)]
pub struct PopStPsColdApplyGatesInput {
    pub updated_activity: Option<String>,
    pub is_occupation: bool,
    pub has_economy_plan: bool,
    pub corrected_bids: bool,
    pub visit_sells: bool,
    pub has_forced_cleanup: bool,
    pub in_town: bool,
    pub released_aborted: bool,
    pub has_warehouse_plan: bool,
    pub is_adventurer: bool,
    pub state_activity: Option<String>,
    pub can_resume_market_sale: bool,
    pub cleanup_after_fight: bool,
}

#[napi(object)]
pub struct PopStPsColdApplyGatesResult {
    pub execute_economy_plan: bool,
    pub deposit_warehouse: bool,
    pub transition_handoff: String,
}

#[napi]
pub fn pop_st_ps_plan_cold_apply_gates(
    input: PopStPsColdApplyGatesInput,
) -> PopStPsColdApplyGatesResult {
    let r = population_service_core::plan_cold_apply_gates(&ColdApplyGatesInput {
        updated_activity: input.updated_activity.unwrap_or_default(),
        is_occupation: input.is_occupation,
        has_economy_plan: input.has_economy_plan,
        corrected_bids: input.corrected_bids,
        visit_sells: input.visit_sells,
        has_forced_cleanup: input.has_forced_cleanup,
        in_town: input.in_town,
        released_aborted: input.released_aborted,
        has_warehouse_plan: input.has_warehouse_plan,
        is_adventurer: input.is_adventurer,
        state_activity: input.state_activity.unwrap_or_default(),
        can_resume_market_sale: input.can_resume_market_sale,
        cleanup_after_fight: input.cleanup_after_fight,
    });
    PopStPsColdApplyGatesResult {
        execute_economy_plan: r.execute_economy_plan,
        deposit_warehouse: r.deposit_warehouse,
        transition_handoff: r.transition_handoff,
    }
}

#[napi(object)]
pub struct PopStPsVerdictMemberInput {
    pub index: u32,
    pub character_id: f64,
    pub obj_spot_id: Option<String>,
    pub obj_reason: Option<String>,
    pub obj_priority: Option<String>,
}

#[napi(object)]
pub struct PopStPsBackgroundPartyVerdictPlan {
    pub forming_party_id: String,
    pub ground_member_index: Option<u32>,
    pub training: bool,
    pub meeting: bool,
}

#[napi]
pub fn pop_st_ps_plan_background_party_verdict(
    members: Vec<PopStPsVerdictMemberInput>,
    has_requested: bool,
) -> PopStPsBackgroundPartyVerdictPlan {
    let core: Vec<VerdictMemberInput> = members
        .into_iter()
        .map(|m| VerdictMemberInput {
            index: m.index,
            character_id: m.character_id,
            obj_spot_id: m.obj_spot_id.unwrap_or_default(),
            obj_reason: m.obj_reason.unwrap_or_default(),
            obj_priority: m.obj_priority.unwrap_or_default(),
        })
        .collect();
    let r = population_service_core::plan_background_party_verdict(&core, has_requested);
    PopStPsBackgroundPartyVerdictPlan {
        forming_party_id: r.forming_party_id,
        ground_member_index: r.ground_member_index,
        training: r.training,
        meeting: r.meeting,
    }
}
