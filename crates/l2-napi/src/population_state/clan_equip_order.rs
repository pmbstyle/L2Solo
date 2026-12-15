//! Thin `worker_threads`-safe Node-API bindings for `l2-clan-services-core::clan_equip_order`.

use l2_population_state_core::clan_equip_order::{
    self, DeliveryCandidateInput, DeliveryContextInput, DeliveryEntryInput, EquipmentRosterInput,
    ExpectedPartyObjective, MarketMemberInput, OrderCreateInput, OrderEditInput, OrderPlanInput,
    OrderSettingsInput, OrderSourceInput, PartyConflictCandidate, PartyObjectiveInput,
    PlanningMemberInput, StateObjectiveCheck,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ===========================================================================
// ClanEquipmentService Bindings (`clan_svc_eq_*`)
// ===========================================================================

#[napi(object)]
pub struct ClanSvcEqPlanningMemberInput {
    pub index: u32,
    pub id: f64,
    pub is_cold: bool,
    pub has_party: bool,
}

#[napi]
pub fn clan_svc_eq_planning_member_order(
    members: Vec<ClanSvcEqPlanningMemberInput>,
    previous_member_id: f64,
    previous_fulfilled: bool,
) -> Vec<u32> {
    let items: Vec<PlanningMemberInput> = members
        .into_iter()
        .map(|m| PlanningMemberInput {
            index: m.index,
            id: m.id,
            is_cold: m.is_cold,
            has_party: m.has_party,
        })
        .collect();
    clan_equip_order::planning_member_order(&items, previous_member_id, previous_fulfilled)
}

#[napi(object)]
pub struct ClanSvcEqRosterInput {
    pub beneficiary_id: f64,
    pub previous_beneficiary_id: f64,
    pub min_members: u32,
    pub max_members: u32,
    pub requires_spoiler: bool,
    pub eligible_ids: Vec<f64>,
    pub spoiler_ids: Vec<f64>,
    pub retained_ids: Vec<f64>,
    pub operation_selected_ids: Vec<f64>,
    pub free_spoiler_id: f64,
}

#[napi]
pub fn clan_svc_eq_equipment_roster(input: ClanSvcEqRosterInput) -> Vec<f64> {
    clan_equip_order::equipment_roster(&EquipmentRosterInput {
        beneficiary_id: input.beneficiary_id,
        previous_beneficiary_id: input.previous_beneficiary_id,
        min_members: input.min_members as usize,
        max_members: input.max_members as usize,
        requires_spoiler: input.requires_spoiler,
        eligible_ids: input.eligible_ids,
        spoiler_ids: input.spoiler_ids,
        retained_ids: input.retained_ids,
        operation_selected_ids: input.operation_selected_ids,
        free_spoiler_id: input.free_spoiler_id,
    })
}

#[napi(object)]
pub struct ClanSvcEqPartyObjectiveInput {
    pub plan_status: String,
    pub goal_plan_kind: String,
    pub plan_strategy: String,
    pub next_spot_id: String,
    pub next_npc_id: f64,
    pub next_item_id: f64,
    pub next_kind: String,
    pub next_source_kind: String,
    pub next_raid_boss: bool,
    pub next_raid_boss_template_id: f64,
    pub target_self_id: f64,
    pub target_name: String,
    pub assigned_count: u32,
    pub full_roster_len: Option<u32>,
    pub raid_min_members: u32,
    pub config_min_members: u32,
    pub beneficiary_id: f64,
    pub clan_id: f64,
    pub goal_key: String,
    pub priority: String,
    pub now_ms: f64,
}

#[napi(object)]
pub struct ClanSvcEqPartyObjectiveOutput {
    pub status: String,
    pub priority: String,
    pub objective_key: String,
    pub reason: String,
    pub party_need_reason: String,
    pub strategy: String,
    pub source_kind: String,
    pub reward_kind: String,
    pub raid_boss: bool,
    pub shared_encounter: bool,
    pub raid_boss_template_id: Option<f64>,
    pub spot_id: String,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub target_id: Option<f64>,
    pub beneficiary_id: f64,
    pub target_name: Option<String>,
    pub clan_id: Option<f64>,
    pub clan_goal_key: Option<String>,
    pub party_preference: String,
    pub clan_operation: String,
    pub max_party_size: u32,
    pub min_party_size: u32,
    pub level_range: u32,
    pub requested_at: f64,
    pub review_at: f64,
    pub attempts: f64,
    pub last_matched_at: Option<f64>,
}

#[napi]
pub fn clan_svc_eq_party_objective(
    input: ClanSvcEqPartyObjectiveInput,
) -> Option<ClanSvcEqPartyObjectiveOutput> {
    clan_equip_order::clan_party_objective(&PartyObjectiveInput {
        plan_status: input.plan_status,
        goal_plan_kind: input.goal_plan_kind,
        plan_strategy: input.plan_strategy,
        next_spot_id: input.next_spot_id,
        next_npc_id: input.next_npc_id,
        next_item_id: input.next_item_id,
        next_kind: input.next_kind,
        next_source_kind: input.next_source_kind,
        next_raid_boss: input.next_raid_boss,
        next_raid_boss_template_id: input.next_raid_boss_template_id,
        target_self_id: input.target_self_id,
        target_name: input.target_name,
        assigned_count: input.assigned_count,
        full_roster_len: input.full_roster_len,
        raid_min_members: input.raid_min_members,
        config_min_members: input.config_min_members,
        beneficiary_id: input.beneficiary_id,
        clan_id: input.clan_id,
        goal_key: input.goal_key,
        priority: input.priority,
        now_ms: input.now_ms,
    })
    .map(|o| ClanSvcEqPartyObjectiveOutput {
        status: o.status,
        priority: o.priority,
        objective_key: o.objective_key,
        reason: o.reason,
        party_need_reason: o.party_need_reason,
        strategy: o.strategy,
        source_kind: o.source_kind,
        reward_kind: o.reward_kind,
        raid_boss: o.raid_boss,
        shared_encounter: o.shared_encounter,
        raid_boss_template_id: o.raid_boss_template_id,
        spot_id: o.spot_id,
        npc_id: o.npc_id,
        item_id: o.item_id,
        target_id: o.target_id,
        beneficiary_id: o.beneficiary_id,
        target_name: o.target_name,
        clan_id: o.clan_id,
        clan_goal_key: o.clan_goal_key,
        party_preference: o.party_preference,
        clan_operation: o.clan_operation,
        max_party_size: o.max_party_size,
        min_party_size: o.min_party_size,
        level_range: o.level_range,
        requested_at: o.requested_at,
        review_at: o.review_at,
        attempts: o.attempts,
        last_matched_at: o.last_matched_at,
    })
}

#[napi(object)]
pub struct ClanSvcEqStateObjectiveCheck {
    pub state_cpo_goal_key: String,
    pub state_cpo_obj_key: String,
    pub state_cpo_status: String,
    pub state_cpo_min_party_size: f64,
    pub state_cpo_max_party_size: f64,
    pub state_cpo_roster_identity_json: String,
    pub state_req_status: String,
    pub state_req_priority: String,
    pub state_req_min_party_size: f64,
    pub state_req_max_party_size: f64,
    pub state_req_roster_identity_json: String,
    pub obj_goal_key: String,
    pub obj_obj_key: String,
    pub obj_status: String,
    pub obj_priority: String,
    pub obj_min_party_size: f64,
    pub obj_max_party_size: f64,
    pub obj_roster_identity_json: String,
}

#[napi]
pub fn clan_svc_eq_state_has_objective(check: ClanSvcEqStateObjectiveCheck) -> bool {
    clan_equip_order::state_has_same_clan_objective(&StateObjectiveCheck {
        state_cpo_goal_key: check.state_cpo_goal_key,
        state_cpo_obj_key: check.state_cpo_obj_key,
        state_cpo_status: check.state_cpo_status,
        state_cpo_min_party_size: check.state_cpo_min_party_size,
        state_cpo_max_party_size: check.state_cpo_max_party_size,
        state_cpo_roster_identity_json: check.state_cpo_roster_identity_json,
        state_req_status: check.state_req_status,
        state_req_priority: check.state_req_priority,
        state_req_min_party_size: check.state_req_min_party_size,
        state_req_max_party_size: check.state_req_max_party_size,
        state_req_roster_identity_json: check.state_req_roster_identity_json,
        obj_goal_key: check.obj_goal_key,
        obj_obj_key: check.obj_obj_key,
        obj_status: check.obj_status,
        obj_priority: check.obj_priority,
        obj_min_party_size: check.obj_min_party_size,
        obj_max_party_size: check.obj_max_party_size,
        obj_roster_identity_json: check.obj_roster_identity_json,
    })
}

#[napi(object)]
pub struct ClanSvcEqExpectedPartyObjective {
    pub spot_id: String,
    pub objective_key: String,
    pub npc_id: f64,
    pub min_party_size: f64,
    pub max_party_size: f64,
    pub roster_identity_json: String,
}

#[napi(object)]
pub struct ClanSvcEqPartyCandidateInput {
    pub index: u32,
    pub started_raid: bool,
    pub member_ids: Vec<f64>,
    pub spot_id: String,
    pub objective_key: String,
    pub npc_id: f64,
    pub goal_key: String,
    pub min_party_size: f64,
    pub max_party_size: f64,
    pub roster_identity_json: String,
}

#[napi]
pub fn clan_svc_eq_conflicting_party_ids(
    roster_ids: Float64Array,
    goal_key: String,
    expected: Option<ClanSvcEqExpectedPartyObjective>,
    candidates: Vec<ClanSvcEqPartyCandidateInput>,
) -> Vec<u32> {
    let exp = expected.map(|e| ExpectedPartyObjective {
        spot_id: e.spot_id,
        objective_key: e.objective_key,
        npc_id: e.npc_id,
        min_party_size: e.min_party_size,
        max_party_size: e.max_party_size,
        roster_identity_json: e.roster_identity_json,
    });
    let cands: Vec<PartyConflictCandidate> = candidates
        .into_iter()
        .map(|p| PartyConflictCandidate {
            index: p.index,
            started_raid: p.started_raid,
            member_ids: p.member_ids,
            spot_id: p.spot_id,
            objective_key: p.objective_key,
            npc_id: p.npc_id,
            goal_key: p.goal_key,
            min_party_size: p.min_party_size,
            max_party_size: p.max_party_size,
            roster_identity_json: p.roster_identity_json,
        })
        .collect();
    clan_equip_order::conflicting_party_indices(&roster_ids, &goal_key, exp.as_ref(), &cands)
}

// ===========================================================================
// ClanOrderService Bindings (`clan_svc_eq_order_*`)
// ===========================================================================

#[napi]
pub fn clan_svc_eq_order_unique_ids(values: Float64Array) -> Vec<f64> {
    clan_equip_order::order_unique_ids(&values)
}

#[napi(object)]
pub struct ClanSvcEqMarketMemberInput {
    pub index: u32,
    pub character_id: f64,
    pub is_cold: bool,
    pub adena: f64,
}

#[napi]
pub fn clan_svc_eq_order_market_members(
    members: Vec<ClanSvcEqMarketMemberInput>,
    allowed_ids: Option<Float64Array>,
) -> Vec<u32> {
    let items: Vec<MarketMemberInput> = members
        .into_iter()
        .map(|m| MarketMemberInput {
            index: m.index,
            character_id: m.character_id,
            is_cold: m.is_cold,
            adena: m.adena,
        })
        .collect();
    clan_equip_order::order_market_member_indices(&items, allowed_ids.as_deref())
}

#[napi(object)]
pub struct ClanSvcEqOfferBudgetOutput {
    pub budget: f64,
    pub remaining_budget: f64,
}

#[napi]
pub fn clan_svc_eq_order_offer_budget(
    order_max_unit_price: f64,
    order_budget: f64,
    order_spent: f64,
) -> ClanSvcEqOfferBudgetOutput {
    let out = clan_equip_order::order_offer_budget(order_max_unit_price, order_budget, order_spent);
    ClanSvcEqOfferBudgetOutput {
        budget: out.budget,
        remaining_budget: out.remaining_budget,
    }
}

#[napi(object)]
pub struct ClanSvcEqOrderCreateInput {
    pub has_item: bool,
    pub item_id: f64,
    pub item_name: String,
    pub item_price: f64,
    pub amount_raw: f64,
    pub strategy: String,
    pub has_craft_recipe: bool,
    pub available_member_ids: Float64Array,
    pub payload_member_ids: Float64Array,
    pub max_unit_price_raw: f64,
    pub budget_raw: f64,
}

#[napi(object)]
pub struct ClanSvcEqOrderCreateResult {
    pub ok: bool,
    pub code: Option<String>,
    pub item_id: f64,
    pub item_name: String,
    pub amount: f64,
    pub strategy: String,
    pub max_unit_price: f64,
    pub budget: f64,
    pub member_ids: Vec<f64>,
}

#[napi]
pub fn clan_svc_eq_order_validate_create(
    input: ClanSvcEqOrderCreateInput,
) -> ClanSvcEqOrderCreateResult {
    let res = clan_equip_order::validate_order_create(&OrderCreateInput {
        has_item: input.has_item,
        item_id: input.item_id,
        item_name: input.item_name,
        item_price: input.item_price,
        amount_raw: input.amount_raw,
        strategy: input.strategy,
        has_craft_recipe: input.has_craft_recipe,
        available_member_ids: input.available_member_ids.to_vec(),
        payload_member_ids: input.payload_member_ids.to_vec(),
        max_unit_price_raw: input.max_unit_price_raw,
        budget_raw: input.budget_raw,
    });
    ClanSvcEqOrderCreateResult {
        ok: res.ok,
        code: res.code,
        item_id: res.item_id,
        item_name: res.item_name,
        amount: res.amount,
        strategy: res.strategy,
        max_unit_price: res.max_unit_price,
        budget: res.budget,
        member_ids: res.member_ids,
    }
}

#[napi(object)]
pub struct ClanSvcEqOrderSettingsInput {
    pub item_id: f64,
    pub amount: f64,
    pub strategy: String,
    pub max_unit_price: f64,
    pub budget: f64,
    pub member_ids: Vec<f64>,
    pub paused: bool,
}

#[napi(object)]
pub struct ClanSvcEqOrderEditInput {
    pub order_revision: f64,
    pub order_item_id: f64,
    pub order_amount: f64,
    pub order_strategy: String,
    pub order_max_unit_price: f64,
    pub order_budget: f64,
    pub order_spent: f64,
    pub order_member_ids: Vec<f64>,
    pub order_paused: bool,
    pub item_price: f64,
    pub payload_revision: f64,
    pub expected_settings: Option<ClanSvcEqOrderSettingsInput>,
    pub payload_item_id: Option<f64>,
    pub payload_amount: f64,
    pub payload_strategy: String,
    pub has_craft_recipe: bool,
    pub payload_max_unit_price_is_null: bool,
    pub payload_max_unit_price: f64,
    pub payload_budget: f64,
    pub has_payload_member_ids: bool,
    pub payload_member_ids_valid_array: bool,
    pub payload_member_ids: Vec<f64>,
    pub available_member_ids: Vec<f64>,
}

#[napi(object)]
pub struct ClanSvcEqOrderEditResult {
    pub ok: bool,
    pub code: Option<String>,
    pub amount: f64,
    pub strategy: String,
    pub max_unit_price: f64,
    pub budget: f64,
    pub member_ids: Vec<f64>,
}

#[napi]
pub fn clan_svc_eq_order_validate_edit(
    input: ClanSvcEqOrderEditInput,
) -> ClanSvcEqOrderEditResult {
    let res = clan_equip_order::validate_order_edit(&OrderEditInput {
        order_revision: input.order_revision,
        order_item_id: input.order_item_id,
        order_amount: input.order_amount,
        order_strategy: input.order_strategy,
        order_max_unit_price: input.order_max_unit_price,
        order_budget: input.order_budget,
        order_spent: input.order_spent,
        order_member_ids: input.order_member_ids,
        order_paused: input.order_paused,
        item_price: input.item_price,
        payload_revision: input.payload_revision,
        expected_settings: input.expected_settings.map(|s| OrderSettingsInput {
            item_id: s.item_id,
            amount: s.amount,
            strategy: s.strategy,
            max_unit_price: s.max_unit_price,
            budget: s.budget,
            member_ids: s.member_ids,
            paused: s.paused,
        }),
        payload_item_id: input.payload_item_id,
        payload_amount: input.payload_amount,
        payload_strategy: input.payload_strategy,
        has_craft_recipe: input.has_craft_recipe,
        payload_max_unit_price_is_null: input.payload_max_unit_price_is_null,
        payload_max_unit_price: input.payload_max_unit_price,
        payload_budget: input.payload_budget,
        has_payload_member_ids: input.has_payload_member_ids,
        payload_member_ids_valid_array: input.payload_member_ids_valid_array,
        payload_member_ids: input.payload_member_ids,
        available_member_ids: input.available_member_ids,
    });
    ClanSvcEqOrderEditResult {
        ok: res.ok,
        code: res.code,
        amount: res.amount,
        strategy: res.strategy,
        max_unit_price: res.max_unit_price,
        budget: res.budget,
        member_ids: res.member_ids,
    }
}

#[napi(object)]
pub struct ClanSvcEqDeliveryEntryInput {
    pub character_id: f64,
    pub character_name: String,
    pub amount: f64,
    pub created_at: f64,
}

#[napi(object)]
pub struct ClanSvcEqDeliveryCandidateInput {
    pub character_id: f64,
    pub name: String,
    pub role: String,
    pub level: f64,
    pub phase: String,
    pub party_id: String,
    pub score: f64,
}

#[napi(object)]
pub struct ClanSvcEqDeliveryInput {
    pub is_equipment: bool,
    pub order_amount: f64,
    pub warehouse_amount: f64,
    pub deliveries: Vec<ClanSvcEqDeliveryEntryInput>,
    pub candidates: Vec<ClanSvcEqDeliveryCandidateInput>,
}

#[napi(object)]
pub struct ClanSvcEqDeliveryRecipientOutput {
    pub member_id: Option<f64>,
    pub member_name: String,
    pub role: String,
    pub level: Option<f64>,
    pub amount: f64,
    pub delivered_at: Option<f64>,
}

#[napi(object)]
pub struct ClanSvcEqDeliveryNextRecipient {
    pub member_id: Option<f64>,
    pub member_name: String,
    pub role: String,
    pub level: f64,
}

#[napi(object)]
pub struct ClanSvcEqDeliverySummary {
    pub kind: String,
    pub status: String,
    pub warehouse_amount: f64,
    pub delivered_amount: f64,
    pub recipients: Vec<ClanSvcEqDeliveryRecipientOutput>,
    pub next_recipient: Option<ClanSvcEqDeliveryNextRecipient>,
}

#[napi]
pub fn clan_svc_eq_order_delivery_summary(
    input: ClanSvcEqDeliveryInput,
) -> ClanSvcEqDeliverySummary {
    let out = clan_equip_order::order_delivery_summary(&DeliveryContextInput {
        is_equipment: input.is_equipment,
        order_amount: input.order_amount,
        warehouse_amount: input.warehouse_amount,
        deliveries: input
            .deliveries
            .into_iter()
            .map(|d| DeliveryEntryInput {
                character_id: d.character_id,
                character_name: d.character_name,
                amount: d.amount,
                created_at: d.created_at,
            })
            .collect(),
        candidates: input
            .candidates
            .into_iter()
            .map(|c| DeliveryCandidateInput {
                character_id: c.character_id,
                name: c.name,
                role: c.role,
                level: c.level,
                phase: c.phase,
                party_id: c.party_id,
                score: c.score,
            })
            .collect(),
    });
    ClanSvcEqDeliverySummary {
        kind: out.kind,
        status: out.status,
        warehouse_amount: out.warehouse_amount,
        delivered_amount: out.delivered_amount,
        recipients: out
            .recipients
            .into_iter()
            .map(|r| ClanSvcEqDeliveryRecipientOutput {
                member_id: r.member_id,
                member_name: r.member_name,
                role: r.role,
                level: r.level,
                amount: r.amount,
                delivered_at: r.delivered_at,
            })
            .collect(),
        next_recipient: out.next_recipient.map(|n| ClanSvcEqDeliveryNextRecipient {
            member_id: n.member_id,
            member_name: n.member_name,
            role: n.role,
            level: n.level,
        }),
    }
}

#[napi(object)]
pub struct ClanSvcEqOrderSourceInput {
    pub npc_id: f64,
    pub npc_name: String,
    pub spot_id: Option<String>,
    pub npc_level: f64,
}

#[napi(object)]
pub struct ClanSvcEqOrderPlanInput {
    pub order_amount: f64,
    pub progress: f64,
    pub strategy: String,
    pub avoid_plan: String,
    pub order_max_unit_price: f64,
    pub order_budget: f64,
    pub order_spent: f64,
    pub offer_explicit_null: bool,
    pub offer_price: Option<f64>,
    pub source_explicit_null: bool,
    pub sources: Vec<ClanSvcEqOrderSourceInput>,
    pub selected_levels: Vec<f64>,
    pub fallback_level: f64,
    pub now_ms: f64,
}

#[napi(object)]
pub struct ClanSvcEqOrderPlanOutput {
    pub kind: String,
    pub reason_code: String,
    pub selected_at: f64,
    pub max_unit_price: Option<f64>,
    pub budget: Option<f64>,
    pub source_id: Option<f64>,
    pub source_name: Option<String>,
    pub source_spot_id: Option<String>,
    pub source_level: Option<f64>,
}

#[napi]
pub fn clan_svc_eq_order_plan_for(input: ClanSvcEqOrderPlanInput) -> ClanSvcEqOrderPlanOutput {
    let out = clan_equip_order::order_plan_for(&OrderPlanInput {
        order_amount: input.order_amount,
        progress: input.progress,
        strategy: input.strategy,
        avoid_plan: input.avoid_plan,
        order_max_unit_price: input.order_max_unit_price,
        order_budget: input.order_budget,
        order_spent: input.order_spent,
        offer_explicit_null: input.offer_explicit_null,
        offer_price: input.offer_price,
        source_explicit_null: input.source_explicit_null,
        sources: input
            .sources
            .into_iter()
            .map(|s| OrderSourceInput {
                npc_id: s.npc_id,
                npc_name: s.npc_name,
                spot_id: s.spot_id,
                npc_level: s.npc_level,
            })
            .collect(),
        selected_levels: input.selected_levels,
        fallback_level: input.fallback_level,
        now_ms: input.now_ms,
    });
    ClanSvcEqOrderPlanOutput {
        kind: out.kind,
        reason_code: out.reason_code,
        selected_at: out.selected_at,
        max_unit_price: out.max_unit_price,
        budget: out.budget,
        source_id: out.source_id,
        source_name: out.source_name,
        source_spot_id: out.source_spot_id,
        source_level: out.source_level,
    }
}
