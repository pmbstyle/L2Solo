//! Thin, `worker_threads`-safe Node-API adapter for `l2_population_state_core::clan_action_goal`.

use l2_population_state_core::clan_action_goal::{
    self, ActionDelayConfig, ActionFollowUpInput, ActionResultInput, BootstrapClanInput,
    BootstrapTitleClanInput, ClanLevelEntry, LeaseWaitEntry, OpenActionRow, ReviewEventInput,
    ScheduleNextInput, TitleReviewMemberInput,
};
use napi_derive::napi;

// ===========================================================================
// ClanActionService N-API Types & Bindings
// ===========================================================================

#[napi(object)]
pub struct ClanSvcAgActionResultInput {
    pub ok: Option<bool>,
    pub changed: Option<bool>,
    pub purchased: Option<bool>,
    pub started: Option<bool>,
    pub resolved: Option<bool>,
    pub succeeded: Option<bool>,
    pub pending: Option<bool>,
    pub retryable: Option<bool>,
    pub skipped: Option<bool>,
    pub warehouse_pending: Option<bool>,
    pub advanced_ok: Option<bool>,
    pub has_production: Option<bool>,
    pub deposited: Option<f64>,
    pub exchanged: Option<f64>,
    pub warehouse_deposited: Option<f64>,
    pub code: Option<String>,
    pub reason: Option<String>,
}

fn to_core_result(r: &Option<ClanSvcAgActionResultInput>) -> ActionResultInput {
    match r {
        None => ActionResultInput {
            ok: true,
            ..Default::default()
        },
        Some(v) => ActionResultInput {
            ok: v.ok.unwrap_or(true),
            changed: v.changed.unwrap_or(false),
            purchased: v.purchased.unwrap_or(false),
            started: v.started.unwrap_or(false),
            resolved: v.resolved.unwrap_or(false),
            succeeded: v.succeeded.unwrap_or(false),
            pending: v.pending.unwrap_or(false),
            retryable: v.retryable.unwrap_or(false),
            skipped: v.skipped.unwrap_or(false),
            warehouse_pending: v.warehouse_pending.unwrap_or(false),
            advanced_ok: v.advanced_ok.unwrap_or(false),
            has_production: v.has_production.unwrap_or(false),
            deposited: v.deposited.unwrap_or(f64::NAN),
            exchanged: v.exchanged.unwrap_or(f64::NAN),
            warehouse_deposited: v.warehouse_deposited.unwrap_or(f64::NAN),
            code: v.code.clone().unwrap_or_default(),
            reason: v.reason.clone().unwrap_or_default(),
        },
    }
}

#[napi(object)]
pub struct ClanSvcAgActionDelayConfig {
    pub action_retry_ms: f64,
    pub equipment_review_ms: f64,
    pub goal_review_ms: f64,
}

fn to_core_cfg(c: &ClanSvcAgActionDelayConfig) -> ActionDelayConfig {
    ActionDelayConfig {
        action_retry_ms: c.action_retry_ms,
        equipment_review_ms: c.equipment_review_ms,
        goal_review_ms: c.goal_review_ms,
    }
}

#[napi]
pub fn clan_svc_ag_review_delay_for(
    action_type: String,
    goal_type: Option<String>,
    result: Option<ClanSvcAgActionResultInput>,
    ok: bool,
    productive: Option<bool>,
    cfg: ClanSvcAgActionDelayConfig,
) -> f64 {
    clan_action_goal::review_delay_for(
        &action_type,
        goal_type.as_deref().unwrap_or(""),
        &to_core_result(&result),
        ok,
        productive,
        &to_core_cfg(&cfg),
    )
}

#[napi(object)]
pub struct ClanSvcAgLeaseWaitEntry {
    pub clan_id: f64,
    pub until: f64,
}

#[napi(object)]
pub struct ClanSvcAgReviewEventInput {
    pub clan_id: f64,
}

#[napi(object)]
pub struct ClanSvcAgOpenActionRow {
    pub clan_id: Option<f64>,
    pub action_type: Option<String>,
    pub status: Option<String>,
    pub lease_until: Option<f64>,
    pub available_at: Option<f64>,
}

#[napi(object)]
pub struct ClanSvcAgClanLevelEntry {
    pub clan_id: f64,
    pub level: Option<f64>,
}

#[napi(object)]
pub struct ClanSvcAgReviewEnqueuePlan {
    pub event_index: u32,
    pub clan_id: f64,
    pub action_type: String,
    pub priority: u32,
    pub coalesce_pending: bool,
}

#[napi(object)]
pub struct ClanSvcAgReviewScheduleOut {
    pub expired_lease_wait_clans: Vec<f64>,
    pub lease_wait_updates: Vec<ClanSvcAgLeaseWaitEntry>,
    pub requeue_pending_review_clans: Vec<f64>,
    pub enqueues: Vec<ClanSvcAgReviewEnqueuePlan>,
}

#[napi]
pub fn clan_svc_ag_plan_review_schedule(
    now: f64,
    lease_waits: Vec<ClanSvcAgLeaseWaitEntry>,
    events: Vec<ClanSvcAgReviewEventInput>,
    open_rows: Vec<ClanSvcAgOpenActionRow>,
    clan_levels: Vec<ClanSvcAgClanLevelEntry>,
) -> ClanSvcAgReviewScheduleOut {
    let core_waits: Vec<LeaseWaitEntry> = lease_waits
        .into_iter()
        .map(|w| LeaseWaitEntry {
            clan_id: w.clan_id,
            until: w.until,
        })
        .collect();
    let core_events: Vec<ReviewEventInput> = events
        .into_iter()
        .map(|e| ReviewEventInput { clan_id: e.clan_id })
        .collect();
    let core_rows: Vec<OpenActionRow> = open_rows
        .into_iter()
        .map(|r| OpenActionRow {
            clan_id: r.clan_id.unwrap_or(f64::NAN),
            action_type: r.action_type.unwrap_or_default(),
            status: r.status.unwrap_or_default(),
            lease_until: r.lease_until.unwrap_or(f64::NAN),
            available_at: r.available_at.unwrap_or(f64::NAN),
        })
        .collect();
    let core_levels: Vec<ClanLevelEntry> = clan_levels
        .into_iter()
        .map(|l| ClanLevelEntry {
            clan_id: l.clan_id,
            level: l.level,
        })
        .collect();
    let out = clan_action_goal::plan_review_schedule(
        now,
        &core_waits,
        &core_events,
        &core_rows,
        &core_levels,
    );
    ClanSvcAgReviewScheduleOut {
        expired_lease_wait_clans: out.expired_lease_wait_clans,
        lease_wait_updates: out
            .lease_wait_updates
            .into_iter()
            .map(|w| ClanSvcAgLeaseWaitEntry {
                clan_id: w.clan_id,
                until: w.until,
            })
            .collect(),
        requeue_pending_review_clans: out.requeue_pending_review_clans,
        enqueues: out
            .enqueues
            .into_iter()
            .map(|e| ClanSvcAgReviewEnqueuePlan {
                event_index: e.event_index,
                clan_id: e.clan_id,
                action_type: e.action_type,
                priority: e.priority,
                coalesce_pending: e.coalesce_pending,
            })
            .collect(),
    }
}

#[napi(object)]
pub struct ClanSvcAgBootstrapClanInput {
    pub clan_id: Option<f64>,
    pub updated_at: Option<f64>,
}

#[napi(object)]
pub struct ClanSvcAgBootstrapTitleClanInput {
    pub clan_id: Option<f64>,
    pub member_count: Option<f64>,
    pub member_id_sum: Option<f64>,
    pub max_member_id: Option<f64>,
}

#[napi(object)]
pub struct ClanSvcAgBootstrapPlanEntry {
    pub clan_id: f64,
    pub action_key: String,
    pub roster_key: String,
}

#[napi(object)]
pub struct ClanSvcAgBootstrapPlanOut {
    pub recovery_plans: Vec<ClanSvcAgBootstrapPlanEntry>,
    pub title_plans: Vec<ClanSvcAgBootstrapPlanEntry>,
}

#[napi]
pub fn clan_svc_ag_plan_bootstrap(
    clans: Vec<ClanSvcAgBootstrapClanInput>,
    title_clans: Vec<ClanSvcAgBootstrapTitleClanInput>,
    recovery_version: u32,
) -> ClanSvcAgBootstrapPlanOut {
    let core_clans: Vec<BootstrapClanInput> = clans
        .into_iter()
        .map(|c| BootstrapClanInput {
            clan_id: c.clan_id.unwrap_or(f64::NAN),
            updated_at: c.updated_at.unwrap_or(f64::NAN),
        })
        .collect();
    let core_titles: Vec<BootstrapTitleClanInput> = title_clans
        .into_iter()
        .map(|c| BootstrapTitleClanInput {
            clan_id: c.clan_id.unwrap_or(f64::NAN),
            member_count: c.member_count.unwrap_or(f64::NAN),
            member_id_sum: c.member_id_sum.unwrap_or(f64::NAN),
            max_member_id: c.max_member_id.unwrap_or(f64::NAN),
        })
        .collect();
    let out = clan_action_goal::plan_bootstrap_actions(&core_clans, &core_titles, recovery_version);
    ClanSvcAgBootstrapPlanOut {
        recovery_plans: out
            .recovery_plans
            .into_iter()
            .map(|p| ClanSvcAgBootstrapPlanEntry {
                clan_id: p.clan_id,
                action_key: p.action_key,
                roster_key: p.roster_key,
            })
            .collect(),
        title_plans: out
            .title_plans
            .into_iter()
            .map(|p| ClanSvcAgBootstrapPlanEntry {
                clan_id: p.clan_id,
                action_key: p.action_key,
                roster_key: p.roster_key,
            })
            .collect(),
    }
}

#[napi(object)]
pub struct ClanSvcAgTitleReviewMemberInput {
    pub character_id: Option<f64>,
    pub has_title: Option<bool>,
}

#[napi(object)]
pub struct ClanSvcAgTitleReviewPlanOut {
    pub should_schedule: bool,
    pub reason: String,
    pub action_key: String,
    pub roster_key: String,
    pub missing_ids: Vec<f64>,
}

#[napi]
pub fn clan_svc_ag_plan_title_review(
    has_clan: bool,
    clan_id: Option<f64>,
    clan_level: Option<f64>,
    clan_mode: Option<String>,
    titles_available: bool,
    members: Vec<ClanSvcAgTitleReviewMemberInput>,
) -> ClanSvcAgTitleReviewPlanOut {
    let core_members: Vec<TitleReviewMemberInput> = members
        .into_iter()
        .map(|m| TitleReviewMemberInput {
            character_id: m.character_id.unwrap_or(f64::NAN),
            has_title: m.has_title.unwrap_or(false),
        })
        .collect();
    let out = clan_action_goal::plan_title_review(
        has_clan,
        clan_id.unwrap_or(f64::NAN),
        clan_level.unwrap_or(f64::NAN),
        clan_mode.as_deref().unwrap_or(""),
        titles_available,
        &core_members,
    );
    ClanSvcAgTitleReviewPlanOut {
        should_schedule: out.should_schedule,
        reason: out.reason,
        action_key: out.action_key,
        roster_key: out.roster_key,
        missing_ids: out.missing_ids,
    }
}

#[napi(object)]
pub struct ClanSvcAgScheduleNextInput {
    pub has_clan: bool,
    pub clan_id: Option<f64>,
    pub clan_level_raw: Option<f64>,
    pub clan_mode: Option<String>,
    pub has_goal: bool,
    pub goal_type: Option<String>,
    pub goal_status: Option<String>,
    pub goal_controlled_by: Option<String>,
    pub goal_target_level_raw: Option<f64>,
    pub goal_plan_kind: Option<String>,
    pub goal_updated_at_raw: Option<f64>,
    pub player_action_type: Option<String>,
    pub parent_action_id_raw: Option<f64>,
    pub delay_ms_raw: Option<f64>,
    pub now: f64,
}

#[napi(object)]
pub struct ClanSvcAgScheduleNextOut {
    pub should_schedule: bool,
    pub action_type: String,
    pub action_key: String,
    pub priority: u32,
    pub available_at: f64,
    pub parent_action_id: f64,
    pub goal_updated_at: f64,
    pub goal_type: String,
    pub plan_kind: String,
}

#[napi]
pub fn clan_svc_ag_plan_schedule_next(
    input: ClanSvcAgScheduleNextInput,
) -> ClanSvcAgScheduleNextOut {
    let out = clan_action_goal::plan_schedule_next(&ScheduleNextInput {
        has_clan: input.has_clan,
        clan_id: input.clan_id.unwrap_or(f64::NAN),
        clan_level_raw: input.clan_level_raw.unwrap_or(f64::NAN),
        clan_mode: input.clan_mode.unwrap_or_default(),
        has_goal: input.has_goal,
        goal_type: input.goal_type.unwrap_or_default(),
        goal_status: input.goal_status.unwrap_or_default(),
        goal_controlled_by: input.goal_controlled_by.unwrap_or_default(),
        goal_target_level_raw: input.goal_target_level_raw.unwrap_or(f64::NAN),
        goal_plan_kind: input.goal_plan_kind.unwrap_or_default(),
        goal_updated_at_raw: input.goal_updated_at_raw.unwrap_or(f64::NAN),
        player_action_type: input.player_action_type,
        parent_action_id_raw: input.parent_action_id_raw.unwrap_or(f64::NAN),
        delay_ms_raw: input.delay_ms_raw.unwrap_or(f64::NAN),
        now: input.now,
    });
    ClanSvcAgScheduleNextOut {
        should_schedule: out.should_schedule,
        action_type: out.action_type,
        action_key: out.action_key,
        priority: out.priority,
        available_at: out.available_at,
        parent_action_id: out.parent_action_id,
        goal_updated_at: out.goal_updated_at,
        goal_type: out.goal_type,
        plan_kind: out.plan_kind,
    }
}

#[napi(object)]
pub struct ClanSvcAgBatchParamsOut {
    pub budget_ms: f64,
    pub safe_limit: f64,
}

#[napi]
pub fn clan_svc_ag_compute_batch_params(
    options_limit: Option<f64>,
    options_budget_ms: Option<f64>,
    config_action_batch_size: f64,
    config_resolve_budget_ms: f64,
) -> ClanSvcAgBatchParamsOut {
    let out = clan_action_goal::compute_batch_params(
        options_limit.unwrap_or(f64::NAN),
        options_budget_ms.unwrap_or(f64::NAN),
        config_action_batch_size,
        config_resolve_budget_ms,
    );
    ClanSvcAgBatchParamsOut {
        budget_ms: out.budget_ms,
        safe_limit: out.safe_limit,
    }
}

#[napi(object)]
pub struct ClanSvcAgExecutionWindowOut {
    pub effective_lease_ms: f64,
    pub deadline_at: f64,
}

#[napi]
pub fn clan_svc_ag_compute_execution_window(
    now: f64,
    requested_deadline: Option<f64>,
    is_accelerated: bool,
    raw_scale: f64,
    action_lease_ms: f64,
) -> ClanSvcAgExecutionWindowOut {
    let out = clan_action_goal::compute_execution_window(
        now,
        requested_deadline.unwrap_or(f64::NAN),
        is_accelerated,
        raw_scale,
        action_lease_ms,
    );
    ClanSvcAgExecutionWindowOut {
        effective_lease_ms: out.effective_lease_ms,
        deadline_at: out.deadline_at,
    }
}

#[napi(object)]
pub struct ClanSvcAgGoalExecutionPlanOut {
    pub mode: String,
    pub market_no_offer: bool,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_svc_ag_plan_goal_execution(
    clan_level_raw: Option<f64>,
    clan_mode: Option<String>,
    goal_controlled_by: Option<String>,
    goal_status: Option<String>,
    recruitment_owner_section: Option<String>,
    payload_reason: Option<String>,
    payload_reasons: Vec<String>,
    market_no_offer_code: String,
) -> ClanSvcAgGoalExecutionPlanOut {
    let out = clan_action_goal::plan_goal_execution(
        clan_level_raw.unwrap_or(f64::NAN),
        clan_mode.as_deref().unwrap_or(""),
        goal_controlled_by.as_deref().unwrap_or(""),
        goal_status.as_deref().unwrap_or(""),
        recruitment_owner_section.as_deref().unwrap_or(""),
        payload_reason.as_deref().unwrap_or(""),
        &payload_reasons,
        &market_no_offer_code,
    );
    ClanSvcAgGoalExecutionPlanOut {
        mode: out.mode,
        market_no_offer: out.market_no_offer,
    }
}

#[napi(object)]
pub struct ClanSvcAgActionOutcomeOut {
    pub event_wait: bool,
    pub ok: bool,
    pub reason_code: String,
    pub retry_delay: Option<f64>,
    pub defer_reason_code: Option<String>,
}

#[napi]
pub fn clan_svc_ag_evaluate_action_outcome(
    action_type: String,
    result: Option<ClanSvcAgActionResultInput>,
    is_autonomous_party_clan: bool,
    party_not_ready_code: String,
    cfg: ClanSvcAgActionDelayConfig,
) -> ClanSvcAgActionOutcomeOut {
    let out = clan_action_goal::evaluate_action_outcome(
        &action_type,
        &to_core_result(&result),
        is_autonomous_party_clan,
        &party_not_ready_code,
        &to_core_cfg(&cfg),
    );
    ClanSvcAgActionOutcomeOut {
        event_wait: out.event_wait,
        ok: out.ok,
        reason_code: out.reason_code,
        retry_delay: out.retry_delay,
        defer_reason_code: out.defer_reason_code,
    }
}

#[napi(object)]
pub struct ClanSvcAgActionFollowUpInput {
    pub action_type: String,
    pub ok: bool,
    pub has_clan: bool,
    pub clan_level_raw: Option<f64>,
    pub clan_mode: Option<String>,
    pub has_goal: bool,
    pub goal_type: Option<String>,
    pub goal_status: Option<String>,
    pub goal_controlled_by: Option<String>,
    pub goal_target_level_raw: Option<f64>,
    pub goal_plan_kind: Option<String>,
    pub goal_policy_strategy: Option<String>,
    pub strategy_active: bool,
    pub strategy_last_decision_at: Option<f64>,
    pub player_order_action_type: Option<String>,
    pub market_no_offer_code: String,
    pub result: Option<ClanSvcAgActionResultInput>,
    pub cfg: ClanSvcAgActionDelayConfig,
}

#[napi(object)]
pub struct ClanSvcAgActionFollowUpOut {
    pub schedule_title_review: bool,
    pub schedule_production: bool,
    pub follow_up_kind: String,
    pub follow_up_delay_ms: f64,
    pub strategy_review_updated_at: f64,
    pub strategy_also_schedule_goal: bool,
    pub retried: bool,
}

#[napi]
pub fn clan_svc_ag_plan_action_follow_up(
    input: ClanSvcAgActionFollowUpInput,
) -> ClanSvcAgActionFollowUpOut {
    let out = clan_action_goal::plan_action_follow_up(&ActionFollowUpInput {
        action_type: input.action_type,
        ok: input.ok,
        has_clan: input.has_clan,
        clan_level_raw: input.clan_level_raw.unwrap_or(f64::NAN),
        clan_mode: input.clan_mode.unwrap_or_default(),
        has_goal: input.has_goal,
        goal_type: input.goal_type.unwrap_or_default(),
        goal_status: input.goal_status.unwrap_or_default(),
        goal_controlled_by: input.goal_controlled_by.unwrap_or_default(),
        goal_target_level_raw: input.goal_target_level_raw.unwrap_or(f64::NAN),
        goal_plan_kind: input.goal_plan_kind.unwrap_or_default(),
        goal_policy_strategy: input.goal_policy_strategy.unwrap_or_default(),
        strategy_active: input.strategy_active,
        strategy_last_decision_at: input.strategy_last_decision_at.unwrap_or(0.0),
        player_order_action_type: input.player_order_action_type,
        market_no_offer_code: input.market_no_offer_code,
        result: to_core_result(&input.result),
        cfg: to_core_cfg(&input.cfg),
    });
    ClanSvcAgActionFollowUpOut {
        schedule_title_review: out.schedule_title_review,
        schedule_production: out.schedule_production,
        follow_up_kind: out.follow_up_kind,
        follow_up_delay_ms: out.follow_up_delay_ms,
        strategy_review_updated_at: out.strategy_review_updated_at,
        strategy_also_schedule_goal: out.strategy_also_schedule_goal,
        retried: out.retried,
    }
}
