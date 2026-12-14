//! Thin `worker_threads`-safe Node-API bindings for `l2_population_state_core::clan_party_sim`.

use l2_population_state_core::clan_party_sim::{
    self, MemberInput, PartyStatusInput,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[napi(object)]
pub struct ClanSvcPsMemberInput {
    pub id: Option<f64>,
    pub role: Option<String>,
    pub level: Option<f64>,
    pub available: Option<bool>,
    pub phase: Option<String>,
    pub party_id: Option<String>,
    pub clan_id: Option<f64>,
}

#[napi(object)]
pub struct ClanSvcPsPartyStatusInput {
    pub party_id: String,
    pub active: bool,
    pub protected: bool,
}

#[napi(object)]
pub struct ClanSvcPsRosterInput {
    pub clan_members: Vec<ClanSvcPsMemberInput>,
    pub assigned_ids: Float64Array,
    pub guests: Vec<ClanSvcPsMemberInput>,
    pub player_controlled: bool,
    pub source_level: Option<f64>,
    pub max_target_level_gap: f64,
    pub max_members: f64,
    pub min_members: u32,
    pub allow_role_fallback: bool,
}

#[napi(object)]
pub struct ClanSvcPsRosterResult {
    pub selected: Vec<f64>,
    pub clan_member_ids: Vec<f64>,
    pub guest_member_ids: Vec<f64>,
    pub ready: bool,
}

#[napi(object)]
pub struct ClanSvcPsReclaimInput {
    pub player_controlled: bool,
    pub assigned_ids: Float64Array,
    pub members: Vec<ClanSvcPsMemberInput>,
    pub parties: Vec<ClanSvcPsPartyStatusInput>,
}

#[napi(object)]
pub struct ClanSvcPsRefreshInput {
    pub assigned_ids: Float64Array,
    pub player_controlled: bool,
    pub clan_members: Vec<ClanSvcPsMemberInput>,
    pub source_level: Option<f64>,
    pub max_target_level_gap: f64,
    pub max_members: f64,
}

#[napi(object)]
pub struct ClanSvcPsRefreshResult {
    pub changed: bool,
    pub projected: Vec<f64>,
}

#[napi(object)]
pub struct ClanSvcPsPrepareInput {
    pub clan_members: Vec<ClanSvcPsMemberInput>,
    pub assigned_ids: Float64Array,
    pub candidates: Vec<ClanSvcPsMemberInput>,
    pub player_controlled: bool,
    pub source_level: Option<f64>,
    pub max_target_level_gap: f64,
    pub max_members: f64,
    pub min_members: u32,
}

#[napi(object)]
pub struct ClanSvcPsGateInput {
    pub has_clan: bool,
    pub clan_id: Option<f64>,
    pub clan_level: Option<f64>,
    pub mode: Option<String>,
    pub has_goal: bool,
    pub goal_type: Option<String>,
    pub plan_kind: Option<String>,
    pub controlled_by: Option<String>,
    pub progress: Option<f64>,
    pub required: Option<f64>,
    pub party_id: Option<String>,
    pub updated_at: Option<f64>,
    pub catastrophic_failures: Option<f64>,
    pub plan_source_id: Option<f64>,
    pub blood_mark_source_npc_id: f64,
}

#[napi(object)]
pub struct ClanSvcPsGateResult {
    pub skip_reason: Option<String>,
    pub mode_player_controlled: bool,
    pub goal_player_controlled: bool,
    pub needs_roster_prep: bool,
    pub operation_key: String,
    pub target_npc_id: f64,
}

#[napi(object)]
pub struct ClanSvcPsFightParamsInput {
    pub operation_member_ids: Float64Array,
    pub hydrated_levels: Float64Array,
    pub clan_members: Vec<ClanSvcPsMemberInput>,
    pub operation_target_npc_id: Option<f64>,
    pub goal_player_controlled: bool,
    pub blood_mark_source_npc_id: f64,
    pub goal_source_level: Option<f64>,
}

#[napi(object)]
pub struct ClanSvcPsFightParamsResult {
    pub killer_level: f64,
    pub target_npc_id: f64,
    pub spot_avg_level: f64,
}

#[napi(object)]
pub struct ClanSvcPsCompletionInput {
    pub clan_id: Option<f64>,
    pub clan_level: Option<f64>,
    pub goal_player_controlled: bool,
    pub success: bool,
    pub blood_mark_item_id: f64,
    pub drop_self_ids: Float64Array,
    pub drop_amounts: Float64Array,
}

#[napi(object)]
pub struct ClanSvcPsCompletionResult {
    pub total_drops: f64,
    pub reward_amount: f64,
    pub should_advance_level_2: bool,
    pub demand_key: String,
    pub advanced: Option<bool>,
}

fn map_members(members: Vec<ClanSvcPsMemberInput>) -> Vec<MemberInput> {
    members
        .into_iter()
        .map(|m| {
            let phase = m.phase.unwrap_or_default();
            let party_id = m.party_id.unwrap_or_default();
            let available = m
                .available
                .unwrap_or_else(|| phase == "cold" && party_id.is_empty());
            MemberInput {
                id: m.id.unwrap_or(0.0),
                role: m.role.unwrap_or_default(),
                level: m.level.unwrap_or(0.0),
                available,
                phase,
                party_id,
                clan_id: m.clan_id.unwrap_or(0.0),
            }
        })
        .collect()
}

#[napi]
pub fn clan_svc_ps_operation_roster(input: ClanSvcPsRosterInput) -> ClanSvcPsRosterResult {
    let clan_members = map_members(input.clan_members);
    let guests = map_members(input.guests);
    let res = clan_party_sim::operation_roster(
        &clan_members,
        &input.assigned_ids,
        &guests,
        input.player_controlled,
        input.source_level.unwrap_or(1.0),
        input.max_target_level_gap,
        input.max_members,
        input.min_members as usize,
        input.allow_role_fallback,
    );
    ClanSvcPsRosterResult {
        selected: res.selected,
        clan_member_ids: res.clan_member_ids,
        guest_member_ids: res.guest_member_ids,
        ready: res.ready,
    }
}

#[napi]
pub fn clan_svc_ps_plan_reclaim_parties(input: ClanSvcPsReclaimInput) -> Vec<String> {
    let members = map_members(input.members);
    let parties: Vec<PartyStatusInput> = input
        .parties
        .into_iter()
        .map(|p| PartyStatusInput {
            party_id: p.party_id,
            active: p.active,
            protected: p.protected,
        })
        .collect();
    clan_party_sim::plan_reclaim_parties(
        input.player_controlled,
        &input.assigned_ids,
        &members,
        &parties,
    )
}

#[napi]
pub fn clan_svc_ps_plan_refresh_roster(input: ClanSvcPsRefreshInput) -> ClanSvcPsRefreshResult {
    let clan_members = map_members(input.clan_members);
    let res = clan_party_sim::plan_refresh_roster(
        &input.assigned_ids,
        input.player_controlled,
        &clan_members,
        input.source_level.unwrap_or(1.0),
        input.max_target_level_gap,
        input.max_members,
    );
    ClanSvcPsRefreshResult {
        changed: res.changed,
        projected: res.projected,
    }
}

#[napi]
pub fn clan_svc_ps_plan_support_joins(input: ClanSvcPsPrepareInput) -> Vec<f64> {
    let clan_members = map_members(input.clan_members);
    let candidates = map_members(input.candidates);
    clan_party_sim::plan_support_joins(
        &clan_members,
        &input.assigned_ids,
        &candidates,
        input.player_controlled,
        input.source_level.unwrap_or(1.0),
        input.max_target_level_gap,
        input.max_members,
        input.min_members as usize,
    )
}

#[napi]
pub fn clan_svc_ps_plan_guest_roster(input: ClanSvcPsPrepareInput) -> ClanSvcPsRosterResult {
    let clan_members = map_members(input.clan_members);
    let candidates = map_members(input.candidates);
    let res = clan_party_sim::plan_guest_roster(
        &clan_members,
        &input.assigned_ids,
        &candidates,
        input.player_controlled,
        input.source_level.unwrap_or(1.0),
        input.max_target_level_gap,
        input.max_members,
        input.min_members as usize,
    );
    ClanSvcPsRosterResult {
        selected: res.selected,
        clan_member_ids: res.clan_member_ids,
        guest_member_ids: res.guest_member_ids,
        ready: res.ready,
    }
}

#[napi]
pub fn clan_svc_ps_evaluate_clan_gate(input: ClanSvcPsGateInput) -> ClanSvcPsGateResult {
    let res = clan_party_sim::evaluate_clan_gate(
        input.has_clan,
        input.clan_id.unwrap_or(0.0),
        input.clan_level.unwrap_or(0.0),
        input.mode.as_deref().unwrap_or(""),
        input.has_goal,
        input.goal_type.as_deref().unwrap_or(""),
        input.plan_kind.as_deref().unwrap_or(""),
        input.controlled_by.as_deref().unwrap_or(""),
        input.progress.unwrap_or(0.0),
        input.required.unwrap_or(0.0),
        input.party_id.as_deref().unwrap_or(""),
        input.updated_at.unwrap_or(0.0),
        input.catastrophic_failures.unwrap_or(0.0),
        input.plan_source_id.unwrap_or(0.0),
        input.blood_mark_source_npc_id,
    );
    ClanSvcPsGateResult {
        skip_reason: res.skip_reason,
        mode_player_controlled: res.mode_player_controlled,
        goal_player_controlled: res.goal_player_controlled,
        needs_roster_prep: res.needs_roster_prep,
        operation_key: res.operation_key,
        target_npc_id: res.target_npc_id,
    }
}

#[napi]
pub fn clan_svc_ps_operation_fight_params(
    input: ClanSvcPsFightParamsInput,
) -> ClanSvcPsFightParamsResult {
    let clan_members = map_members(input.clan_members);
    let res = clan_party_sim::operation_fight_params(
        &input.operation_member_ids,
        &input.hydrated_levels,
        &clan_members,
        input.operation_target_npc_id.unwrap_or(0.0),
        input.goal_player_controlled,
        input.blood_mark_source_npc_id,
        input.goal_source_level.unwrap_or(60.0),
    );
    ClanSvcPsFightParamsResult {
        killer_level: res.killer_level,
        target_npc_id: res.target_npc_id,
        spot_avg_level: res.spot_avg_level,
    }
}

#[napi]
pub fn clan_svc_ps_operation_completion_outcome(
    input: ClanSvcPsCompletionInput,
) -> ClanSvcPsCompletionResult {
    let res = clan_party_sim::operation_completion_outcome(
        input.clan_id.unwrap_or(0.0),
        input.clan_level.unwrap_or(0.0),
        input.goal_player_controlled,
        input.success,
        input.blood_mark_item_id,
        &input.drop_self_ids,
        &input.drop_amounts,
    );
    ClanSvcPsCompletionResult {
        total_drops: res.total_drops,
        reward_amount: res.reward_amount,
        should_advance_level_2: res.should_advance_level_2,
        demand_key: res.demand_key,
        advanced: res.advanced,
    }
}
