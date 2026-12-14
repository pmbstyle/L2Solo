//! Thin Node-API bindings for `l2-clan-core::contracts_config`
//! (`ClanSimulationConfig`, `ClanSimulationContracts`, `ClanMembershipPolicy`,
//! and `ClanActionScheduler`).

use std::collections::HashMap;

use l2_clan_core::contracts_config as core;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. ClanSimulationConfig
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsClanSimEnvBinding {
    pub key: String,
    pub env_key: String,
}

#[napi(object)]
pub struct JsClanSimOverrideEntry {
    pub key: String,
    pub is_null_or_empty: bool,
    pub bool_val: Option<bool>,
    pub num_val: Option<f64>,
    pub str_val: Option<String>,
}

#[napi(object)]
pub struct JsClanSimulationConfig {
    pub enabled: bool,
    pub founder_min_level: f64,
    pub founder_quorum: f64,
    pub max_bot_clans: f64,
    pub max_bot_member_share: f64,
    pub founder_top_share: f64,
    pub founder_min_party_history: f64,
    pub existing_clan_suitability_threshold: f64,
    pub level_one_adena_base: f64,
    pub level_two_adena_base: f64,
    pub adena_rate_exponent: f64,
    pub personal_adena_reserve_multiplier: f64,
    pub contribution_max_fraction: f64,
    pub warehouse_deposit_batch_size: f64,
    pub blood_mark_max_price: f64,
    pub blood_mark_item_id: f64,
    pub blood_mark_source_npc_id: f64,
    pub operation_min_members: f64,
    pub operation_max_members: f64,
    pub operation_max_target_level_gap: f64,
    pub catastrophic_failure_threshold: f64,
    pub llm_goal_management_enabled: bool,
    pub strategic_management_enabled: bool,
    pub strategy_min_hold_ms: f64,
    pub strategy_stall_ms: f64,
    pub strategy_retry_ms: f64,
    pub llm_title_management_enabled: bool,
    pub goal_review_ms: f64,
    pub equipment_review_ms: f64,
    pub equipment_party_stall_ms: f64,
    pub equipment_hard_stall_ms: f64,
    pub equipment_max_expected_kills: f64,
    pub resolve_interval_ms: f64,
    pub resolve_batch_size: f64,
    pub resolve_budget_ms: f64,
    pub action_player_budget_ms: f64,
    pub founder_resolve_budget_ms: f64,
    pub founder_player_budget_ms: f64,
    pub action_batch_size: f64,
    pub action_lease_ms: f64,
    pub action_retry_ms: f64,
}

#[napi]
pub fn clan_sim_config_env_bindings() -> Vec<JsClanSimEnvBinding> {
    core::ENV_BINDINGS
        .iter()
        .map(|&(key, env_key)| JsClanSimEnvBinding {
            key: key.to_string(),
            env_key: env_key.to_string(),
        })
        .collect()
}

fn decode_overrides(entries: Vec<JsClanSimOverrideEntry>) -> Vec<core::ConfigOverrideEntry> {
    entries
        .into_iter()
        .map(|e| core::ConfigOverrideEntry {
            key: e.key,
            is_null_or_empty: e.is_null_or_empty,
            bool_val: e.bool_val,
            num_val: e.num_val,
            str_val: e.str_val,
        })
        .collect()
}

#[napi]
pub fn clan_sim_config_resolve(
    option_entries: Vec<JsClanSimOverrideEntry>,
    env_entries: Vec<JsClanSimOverrideEntry>,
) -> JsClanSimulationConfig {
    let opts = decode_overrides(option_entries);
    let envs = decode_overrides(env_entries);
    let c = core::resolve_config(&opts, &envs);
    JsClanSimulationConfig {
        enabled: c.enabled,
        founder_min_level: c.founder_min_level,
        founder_quorum: c.founder_quorum,
        max_bot_clans: c.max_bot_clans,
        max_bot_member_share: c.max_bot_member_share,
        founder_top_share: c.founder_top_share,
        founder_min_party_history: c.founder_min_party_history,
        existing_clan_suitability_threshold: c.existing_clan_suitability_threshold,
        level_one_adena_base: c.level_one_adena_base,
        level_two_adena_base: c.level_two_adena_base,
        adena_rate_exponent: c.adena_rate_exponent,
        personal_adena_reserve_multiplier: c.personal_adena_reserve_multiplier,
        contribution_max_fraction: c.contribution_max_fraction,
        warehouse_deposit_batch_size: c.warehouse_deposit_batch_size,
        blood_mark_max_price: c.blood_mark_max_price,
        blood_mark_item_id: c.blood_mark_item_id,
        blood_mark_source_npc_id: c.blood_mark_source_npc_id,
        operation_min_members: c.operation_min_members,
        operation_max_members: c.operation_max_members,
        operation_max_target_level_gap: c.operation_max_target_level_gap,
        catastrophic_failure_threshold: c.catastrophic_failure_threshold,
        llm_goal_management_enabled: c.llm_goal_management_enabled,
        strategic_management_enabled: c.strategic_management_enabled,
        strategy_min_hold_ms: c.strategy_min_hold_ms,
        strategy_stall_ms: c.strategy_stall_ms,
        strategy_retry_ms: c.strategy_retry_ms,
        llm_title_management_enabled: c.llm_title_management_enabled,
        goal_review_ms: c.goal_review_ms,
        equipment_review_ms: c.equipment_review_ms,
        equipment_party_stall_ms: c.equipment_party_stall_ms,
        equipment_hard_stall_ms: c.equipment_hard_stall_ms,
        equipment_max_expected_kills: c.equipment_max_expected_kills,
        resolve_interval_ms: c.resolve_interval_ms,
        resolve_batch_size: c.resolve_batch_size,
        resolve_budget_ms: c.resolve_budget_ms,
        action_player_budget_ms: c.action_player_budget_ms,
        founder_resolve_budget_ms: c.founder_resolve_budget_ms,
        founder_player_budget_ms: c.founder_player_budget_ms,
        action_batch_size: c.action_batch_size,
        action_lease_ms: c.action_lease_ms,
        action_retry_ms: c.action_retry_ms,
    }
}

// ---------------------------------------------------------------------------
// 2. ClanSimulationContracts
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsClanReasonCodeEntry {
    pub key: String,
    pub value: String,
}

#[napi(object)]
pub struct JsClanContractsConstants {
    pub state_version: u32,
    pub automation_modes: Vec<String>,
    pub goal_statuses: Vec<String>,
    pub goal_types: Vec<String>,
    pub execution_plans: Vec<String>,
    pub reason_codes: Vec<JsClanReasonCodeEntry>,
}

#[napi]
pub fn clan_sim_contracts_constants() -> JsClanContractsConstants {
    JsClanContractsConstants {
        state_version: core::STATE_VERSION,
        automation_modes: core::AUTOMATION_MODES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        goal_statuses: core::GOAL_STATUSES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        goal_types: core::GOAL_TYPES.iter().map(|s| (*s).to_string()).collect(),
        execution_plans: core::EXECUTION_PLANS
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        reason_codes: core::REASON_CODES
            .iter()
            .map(|&(key, value)| JsClanReasonCodeEntry {
                key: key.to_string(),
                value: value.to_string(),
            })
            .collect(),
    }
}

#[napi]
pub fn clan_sim_contracts_is_reason_code(code: String) -> bool {
    core::is_reason_code(&code)
}

#[napi(object)]
pub struct JsContractPlanInput {
    pub kind: String,
    pub source_id: f64,
    pub beneficiary_id: f64,
    pub selected_at: f64,
}

#[napi(object)]
pub struct JsContractPlanOutput {
    pub kind: String,
    pub source_id: Option<f64>,
    pub beneficiary_id: Option<f64>,
    pub selected_at: Option<f64>,
}

#[napi(object)]
pub struct JsContractGoalInput {
    pub goal_type: String,
    pub required: f64,
    pub progress: f64,
    pub plan: Option<JsContractPlanInput>,
    pub assigned_member_ids: Vec<f64>,
    pub party_id: String,
    pub catastrophic_failures: f64,
    pub status: String,
    pub reason_codes: Vec<String>,
    pub created_at: f64,
    pub progress_at: f64,
    pub updated_at: f64,
}

#[napi(object)]
pub struct JsContractGoalOutput {
    pub goal_type: String,
    pub required: f64,
    pub progress: f64,
    pub plan: Option<JsContractPlanOutput>,
    pub assigned_member_ids: Vec<f64>,
    pub party_id: Option<String>,
    pub catastrophic_failures: f64,
    pub status: String,
    pub reason_codes: Vec<String>,
    pub created_at: f64,
    pub progress_at: f64,
    pub updated_at: f64,
}

#[napi(object)]
pub struct JsContractStateInput {
    pub mode: String,
    pub clan_id: f64,
    pub leader_id: f64,
    pub level: f64,
    pub member_ids: Vec<f64>,
    pub goal: Option<JsContractGoalInput>,
    pub contribution_ledger_version: f64,
    pub warehouse_revision: f64,
    pub updated_at: f64,
}

#[napi(object)]
pub struct JsContractStateOutput {
    pub version: u32,
    pub mode: String,
    pub clan_id: f64,
    pub leader_id: Option<f64>,
    pub level: f64,
    pub member_ids: Vec<f64>,
    pub goal: Option<JsContractGoalOutput>,
    pub contribution_ledger_version: f64,
    pub warehouse_revision: f64,
    pub updated_at: f64,
}

fn decode_goal_input(g: JsContractGoalInput) -> core::GoalInput {
    core::GoalInput {
        goal_type: g.goal_type,
        required: g.required,
        progress: g.progress,
        plan: g.plan.map(|p| core::PlanInput {
            kind: p.kind,
            source_id: p.source_id,
            beneficiary_id: p.beneficiary_id,
            selected_at: p.selected_at,
        }),
        assigned_member_ids: g.assigned_member_ids,
        party_id: g.party_id,
        catastrophic_failures: g.catastrophic_failures,
        status: g.status,
        reason_codes: g.reason_codes,
        created_at: g.created_at,
        progress_at: g.progress_at,
        updated_at: g.updated_at,
    }
}

fn encode_goal_output(g: core::NormalizedGoal) -> JsContractGoalOutput {
    JsContractGoalOutput {
        goal_type: g.goal_type,
        required: g.required,
        progress: g.progress,
        plan: g.plan.map(|p| JsContractPlanOutput {
            kind: p.kind,
            source_id: p.source_id,
            beneficiary_id: p.beneficiary_id,
            selected_at: p.selected_at,
        }),
        assigned_member_ids: g.assigned_member_ids,
        party_id: g.party_id,
        catastrophic_failures: g.catastrophic_failures,
        status: g.status,
        reason_codes: g.reason_codes,
        created_at: g.created_at,
        progress_at: g.progress_at,
        updated_at: g.updated_at,
    }
}

#[napi]
pub fn clan_sim_contracts_normalize_goal(
    goal: JsContractGoalInput,
    timestamp: f64,
) -> Option<JsContractGoalOutput> {
    let raw = decode_goal_input(goal);
    core::normalize_goal(Some(&raw), timestamp).map(encode_goal_output)
}

#[napi]
pub fn clan_sim_contracts_normalize_state(
    state: JsContractStateInput,
    timestamp: f64,
) -> Option<JsContractStateOutput> {
    let raw = core::StateInput {
        mode: state.mode,
        clan_id: state.clan_id,
        leader_id: state.leader_id,
        level: state.level,
        member_ids: state.member_ids,
        goal: state.goal.map(decode_goal_input),
        contribution_ledger_version: state.contribution_ledger_version,
        warehouse_revision: state.warehouse_revision,
        updated_at: state.updated_at,
    };
    core::normalize_state(&raw, timestamp).map(|s| JsContractStateOutput {
        version: s.version,
        mode: s.mode,
        clan_id: s.clan_id,
        leader_id: s.leader_id,
        level: s.level,
        member_ids: s.member_ids,
        goal: s.goal.map(encode_goal_output),
        contribution_ledger_version: s.contribution_ledger_version,
        warehouse_revision: s.warehouse_revision,
        updated_at: s.updated_at,
    })
}

// ---------------------------------------------------------------------------
// 3. ClanMembershipPolicy
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_membership_foreign_goal(plan_clan_id: f64, clan_id: f64) -> bool {
    core::foreign_goal(plan_clan_id, clan_id)
}

#[napi(object)]
pub struct JsReconcileStateInput {
    pub activity: String,
    pub current_clan_id: f64,
    pub target_clan_id: f64,
    pub plan_clan_id: f64,
    pub request_clan_id: f64,
    pub has_objective: bool,
    pub objective_clan_id: f64,
    pub travel_reason: String,
    pub has_craft_shop: bool,
    pub has_craft_station: bool,
}

#[napi(object)]
pub struct JsReconcileStateDecision {
    pub changed: bool,
    pub next_activity: Option<String>,
    pub clear_equipment_plan: bool,
    pub clear_craft_return: bool,
    pub clear_clan_material_demand: bool,
    pub clear_travel: bool,
    pub clear_party_request: bool,
    pub clear_clan_party_objective: bool,
}

#[napi]
pub fn clan_membership_reconcile_state(
    input: JsReconcileStateInput,
) -> JsReconcileStateDecision {
    let d = core::reconcile_state(&core::ReconcileStateInput {
        activity: input.activity,
        current_clan_id: input.current_clan_id,
        target_clan_id: input.target_clan_id,
        plan_clan_id: input.plan_clan_id,
        request_clan_id: input.request_clan_id,
        has_objective: input.has_objective,
        objective_clan_id: input.objective_clan_id,
        travel_reason: input.travel_reason,
        has_craft_shop: input.has_craft_shop,
        has_craft_station: input.has_craft_station,
    });
    JsReconcileStateDecision {
        changed: d.changed,
        next_activity: d.next_activity,
        clear_equipment_plan: d.clear_equipment_plan,
        clear_craft_return: d.clear_craft_return,
        clear_clan_material_demand: d.clear_clan_material_demand,
        clear_travel: d.clear_travel,
        clear_party_request: d.clear_party_request,
        clear_clan_party_objective: d.clear_clan_party_objective,
    }
}

#[napi(object)]
pub struct JsGoalKeyInput {
    pub goal_key: String,
    pub status: String,
}

#[napi]
pub fn clan_membership_active_goal_keys(goals: Vec<JsGoalKeyInput>) -> Vec<String> {
    let raw: Vec<core::GoalKeyInput> = goals
        .into_iter()
        .map(|g| core::GoalKeyInput {
            goal_key: g.goal_key,
            status: g.status,
        })
        .collect();
    core::active_goal_keys(&raw)
}

#[napi(object)]
pub struct JsRaidPartyKeyInput {
    pub status: String,
    pub source_kind: String,
    pub raid_boss: bool,
    pub raid_prep_status: String,
    pub raid_encounter_status: String,
    pub min_party_size: f64,
    pub member_count: u32,
    pub clan_goal_key: String,
}

#[napi]
pub fn clan_membership_active_raid_goal_keys(parties: Vec<JsRaidPartyKeyInput>) -> Vec<String> {
    let raw: Vec<core::RaidPartyKeyInput> = parties
        .into_iter()
        .map(|p| core::RaidPartyKeyInput {
            status: p.status,
            source_kind: p.source_kind,
            raid_boss: p.raid_boss,
            raid_prep_status: p.raid_prep_status,
            raid_encounter_status: p.raid_encounter_status,
            min_party_size: p.min_party_size,
            member_count: p.member_count,
            clan_goal_key: p.clan_goal_key,
        })
        .collect();
    core::active_raid_goal_keys(&raw)
}

#[napi(object)]
pub struct JsReconcileGoalsInput {
    pub activity: String,
    pub plan_goal_key: String,
    pub has_plan_clan_goal: bool,
    pub objective_goal_key: String,
    pub has_objective: bool,
    pub request_goal_key: String,
    pub has_request: bool,
    pub travel_reason: String,
    pub has_craft_shop: bool,
    pub has_craft_station: bool,
    pub has_party_id: bool,
}

#[napi(object)]
pub struct JsReconcileGoalsDecision {
    pub changed: bool,
    pub next_activity: Option<String>,
    pub clear_equipment_plan: bool,
    pub clear_craft_return: bool,
    pub clear_travel: bool,
    pub clear_clan_party_objective: bool,
    pub clear_party_request: bool,
    pub clear_clan_material_demand: bool,
}

#[napi]
pub fn clan_membership_reconcile_goals(
    input: JsReconcileGoalsInput,
    active_keys: Vec<String>,
) -> JsReconcileGoalsDecision {
    let d = core::reconcile_goals(
        &core::ReconcileGoalsInput {
            activity: input.activity,
            plan_goal_key: input.plan_goal_key,
            has_plan_clan_goal: input.has_plan_clan_goal,
            objective_goal_key: input.objective_goal_key,
            has_objective: input.has_objective,
            request_goal_key: input.request_goal_key,
            has_request: input.has_request,
            travel_reason: input.travel_reason,
            has_craft_shop: input.has_craft_shop,
            has_craft_station: input.has_craft_station,
            has_party_id: input.has_party_id,
        },
        &active_keys,
    );
    JsReconcileGoalsDecision {
        changed: d.changed,
        next_activity: d.next_activity,
        clear_equipment_plan: d.clear_equipment_plan,
        clear_craft_return: d.clear_craft_return,
        clear_travel: d.clear_travel,
        clear_clan_party_objective: d.clear_clan_party_objective,
        clear_party_request: d.clear_party_request,
        clear_clan_material_demand: d.clear_clan_material_demand,
    }
}

#[napi(object)]
pub struct JsPreserveInvalidationDecision {
    pub apply: bool,
    pub copy_keys: Vec<String>,
    pub clear_travel: bool,
    pub next_activity: Option<String>,
}

#[napi]
pub fn clan_membership_preserve_goal_invalidation(
    current_version: f64,
    state_version: f64,
    travel_reason: String,
    current_has_truthy_equipment_plan: bool,
) -> JsPreserveInvalidationDecision {
    let d = core::preserve_goal_invalidation(
        current_version,
        state_version,
        &travel_reason,
        current_has_truthy_equipment_plan,
    );
    JsPreserveInvalidationDecision {
        apply: d.apply,
        copy_keys: d.copy_keys,
        clear_travel: d.clear_travel,
        next_activity: d.next_activity,
    }
}

// ---------------------------------------------------------------------------
// 4. ClanActionScheduler
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_scheduler_key() -> String {
    core::SCHEDULER_KEY.to_string()
}

#[napi(object)]
pub struct JsSchedulerActionInput {
    pub id: f64,
    pub clan_id: f64,
    pub action_type: String,
    pub status: String,
    pub priority: f64,
    pub available_at: f64,
}

#[napi(object)]
pub struct JsSchedulerResumedEntry {
    pub action_type: String,
    pub resumed: bool,
}

#[napi(object)]
pub struct JsSchedulerClanOrderEntry {
    pub action_type: String,
    pub clan_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsSchedulerResumedClanEntry {
    pub action_type: String,
    pub clan_id: String,
    pub resumed: bool,
}

#[napi(object)]
pub struct JsSchedulerSavedInput {
    pub continuations: Vec<f64>,
    pub order: Vec<String>,
    pub resumed: Vec<JsSchedulerResumedEntry>,
    pub clan_orders: Vec<JsSchedulerClanOrderEntry>,
    pub has_resumed_clans: bool,
    pub resumed_clans: Vec<JsSchedulerResumedClanEntry>,
}

#[napi(object)]
pub struct JsSchedulerSnapshot {
    pub order: Vec<String>,
    pub resumed: HashMap<String, bool>,
    pub clan_orders: HashMap<String, Vec<f64>>,
    pub resumed_clans: HashMap<String, HashMap<String, bool>>,
}

#[napi(object)]
pub struct JsSchedulerState {
    pub order: Vec<String>,
    pub clan_orders: HashMap<String, Vec<f64>>,
    pub resumed_clans: HashMap<String, HashMap<String, bool>>,
    pub continuations: Vec<f64>,
    pub resumed: HashMap<String, bool>,
}

#[napi(object)]
pub struct JsSchedulerSelection {
    pub action_id: Option<f64>,
    pub before: Option<JsSchedulerSnapshot>,
    pub state: Option<JsSchedulerState>,
}

#[napi]
pub fn clan_scheduler_select(
    actions: Vec<JsSchedulerActionInput>,
    saved: JsSchedulerSavedInput,
    at: f64,
) -> JsSchedulerSelection {
    let raw_actions: Vec<core::SchedulerActionInput> = actions
        .into_iter()
        .map(|a| core::SchedulerActionInput {
            id: a.id,
            clan_id: a.clan_id,
            action_type: a.action_type,
            status: a.status,
            priority: a.priority,
            available_at: a.available_at,
        })
        .collect();
    let resumed: HashMap<String, bool> = saved
        .resumed
        .into_iter()
        .map(|r| (r.action_type, r.resumed))
        .collect();
    let clan_orders: HashMap<String, Vec<f64>> = saved
        .clan_orders
        .into_iter()
        .map(|c| (c.action_type, c.clan_ids))
        .collect();
    let mut resumed_clans: HashMap<String, HashMap<String, bool>> = HashMap::new();
    for rc in saved.resumed_clans {
        resumed_clans
            .entry(rc.action_type)
            .or_default()
            .insert(rc.clan_id, rc.resumed);
    }
    let raw_saved = core::SchedulerSavedInput {
        continuations: saved.continuations,
        order: saved.order,
        resumed,
        clan_orders,
        has_resumed_clans: saved.has_resumed_clans,
        resumed_clans,
    };
    let sel = core::scheduler_select(&raw_actions, &raw_saved, at);
    JsSchedulerSelection {
        action_id: sel.action_id,
        before: sel.before.map(|b| JsSchedulerSnapshot {
            order: b.order,
            resumed: b.resumed,
            clan_orders: b.clan_orders,
            resumed_clans: b.resumed_clans,
        }),
        state: sel.state.map(|s| JsSchedulerState {
            order: s.order,
            clan_orders: s.clan_orders,
            resumed_clans: s.resumed_clans,
            continuations: s.continuations,
            resumed: s.resumed,
        }),
    }
}

#[napi(object)]
pub struct JsSchedulerClaimReceipt {
    pub id: f64,
    pub attempt: f64,
    pub lease_until: f64,
}

#[napi]
pub fn clan_scheduler_record_claim(
    id: f64,
    attempt: f64,
    lease_until: f64,
) -> JsSchedulerClaimReceipt {
    JsSchedulerClaimReceipt {
        id,
        attempt,
        lease_until,
    }
}

#[napi]
pub fn clan_scheduler_refund_claim(
    receipt_id: f64,
    receipt_attempt: f64,
    receipt_lease_until: f64,
    action_id: f64,
    action_attempt: f64,
    action_lease_until: f64,
) -> bool {
    core::should_refund_claim(
        receipt_id,
        receipt_attempt,
        receipt_lease_until,
        action_id,
        action_attempt,
        action_lease_until,
    )
}

#[napi]
pub fn clan_scheduler_continue_action(continuations: Vec<f64>, action_id: f64) -> Vec<f64> {
    core::continue_action(&continuations, action_id)
}
