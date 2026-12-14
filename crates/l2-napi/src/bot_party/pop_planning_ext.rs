//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_party_core::pop_planning_ext`.

use l2_bot_party_core::pop_planning_ext::{
    self, AskGoalKeyPart, BagChangeInput, CampRow, CompareParamsInput, CompleteInstanceInput,
    CompleteInstancesInput, CraftEvalMaterialInput, CraftRemainingInput, CraftReviewKeyInput,
    FinalizeRequestInput, GeoLoc, ItemHoursInput, LimitsInput, PartyCycleInput, PlanObjectiveInput,
    ProgressAskKeyInput, ProgressEvalInput, ProgressEvalRoute, ReqTraceCommitInput,
    ResolvePlanInput, SelectCoreCandidate, SupplyPauseCheckInput,
};
use napi_derive::napi;

// ===========================================================================
// 1. PartyProgressComparison (`bot_party_progress_*`)
// ===========================================================================

#[napi(object)]
pub struct JsProgressEvalRoute {
    pub exp: f64,
    pub income: f64,
    pub risk_hours: f64,
    pub travel_hours: f64,
    pub spot_id: Option<String>,
    pub buff_price: f64,
}

#[napi(object)]
pub struct JsProgressEvalInput {
    pub solo: Option<JsProgressEvalRoute>,
    pub party: Option<JsProgressEvalRoute>,
    pub remaining: f64,
    pub cash: Option<f64>,
    pub spendable: f64,
    pub fee: f64,
    pub reward_fee: f64,
    pub solo_item_hours: Option<f64>,
    pub party_item_hours: Option<f64>,
    pub delivery_hours: Option<f64>,
    pub assembly_hours: f64,
    pub lean: f64,
}

#[napi(object)]
pub struct JsProgressEvalOutput {
    pub accept: bool,
    pub reason: String,
    pub solo_income: Option<f64>,
    pub party_income: Option<f64>,
    pub solo_hours: Option<f64>,
    pub party_hours: Option<f64>,
    pub fee: f64,
    pub solo_spot_id: Option<String>,
    pub solo_buff_price: f64,
}

#[napi(object)]
pub struct JsPartyCycleInput {
    pub fight: f64,
    pub rest: f64,
    pub walk: f64,
    pub cap: f64,
}

#[napi(object)]
pub struct JsItemHoursInput {
    pub kills: f64,
    pub expected_yield: f64,
    pub source_count: f64,
    pub total_count: f64,
    pub spoil: bool,
    pub is_spoiler: bool,
    pub allow_material_spoil: bool,
    pub own_need_amount: f64,
    pub total_need_amount: f64,
    pub reserved: bool,
    pub member_count: f64,
    pub amount: f64,
}

#[napi(object)]
pub struct JsCompareParamsInput {
    pub adena: f64,
    pub refill_reserve: f64,
    pub has_material_goal: bool,
    pub material_cash: Option<f64>,
    pub afford_kind: Option<String>,
    pub afford_at: f64,
    pub help_status: Option<String>,
    pub help_payer_id: f64,
    pub state_id: f64,
    pub help_fee: f64,
    pub help_remaining: Option<f64>,
    pub has_helpers: bool,
    pub helpers_count: f64,
    pub state_is_helper: bool,
    pub peers_len: f64,
    pub has_party: bool,
    pub party_travel_hours: f64,
    pub first_step_hours: f64,
}

#[napi(object)]
pub struct JsCompareParamsOutput {
    pub spendable: f64,
    pub cash: Option<f64>,
    pub payer: bool,
    pub fee: f64,
    pub reward_fee: f64,
    pub assembly_hours: f64,
}

fn to_core_eval_route(r: JsProgressEvalRoute) -> ProgressEvalRoute {
    ProgressEvalRoute {
        exp: r.exp,
        income: r.income,
        risk_hours: r.risk_hours,
        travel_hours: r.travel_hours,
        spot_id: r.spot_id,
        buff_price: r.buff_price,
    }
}

#[napi]
pub fn bot_party_progress_lean(sociability: f64) -> f64 {
    pop_planning_ext::progress_lean(sociability)
}

#[napi]
pub fn bot_party_progress_level_hours(
    has_route: bool,
    exp: f64,
    risk_hours: f64,
    remaining: f64,
) -> Option<f64> {
    pop_planning_ext::progress_level_hours(has_route, exp, risk_hours, remaining)
}

#[napi]
pub fn bot_party_progress_evaluate(input: JsProgressEvalInput) -> JsProgressEvalOutput {
    let res = pop_planning_ext::progress_evaluate(&ProgressEvalInput {
        solo: input.solo.map(to_core_eval_route),
        party: input.party.map(to_core_eval_route),
        remaining: input.remaining,
        cash: input.cash,
        spendable: input.spendable,
        fee: input.fee,
        reward_fee: input.reward_fee,
        solo_item_hours: input.solo_item_hours,
        party_item_hours: input.party_item_hours,
        delivery_hours: input.delivery_hours,
        assembly_hours: input.assembly_hours,
        lean: input.lean,
    });
    JsProgressEvalOutput {
        accept: res.accept,
        reason: res.reason,
        solo_income: res.solo_income,
        party_income: res.party_income,
        solo_hours: res.solo_hours,
        party_hours: res.party_hours,
        fee: res.fee,
        solo_spot_id: res.solo_spot_id,
        solo_buff_price: res.solo_buff_price,
    }
}

#[napi]
pub fn bot_party_progress_party_kills(cycles: Vec<JsPartyCycleInput>) -> f64 {
    let core: Vec<PartyCycleInput> = cycles
        .into_iter()
        .map(|c| PartyCycleInput {
            fight: c.fight,
            rest: c.rest,
            walk: c.walk,
            cap: c.cap,
        })
        .collect();
    pop_planning_ext::progress_party_kills(&core)
}

#[napi]
pub fn bot_party_progress_roster_key(ids: Vec<f64>) -> String {
    pop_planning_ext::progress_roster_key(&ids)
}

#[napi]
pub fn bot_party_progress_remaining_exp(
    level: f64,
    effective_cap: f64,
    table_exp_at_level: Option<f64>,
    current_exp: f64,
) -> f64 {
    pop_planning_ext::progress_remaining_exp(level, effective_cap, table_exp_at_level, current_exp)
}

#[napi]
pub fn bot_party_progress_item_hours(input: JsItemHoursInput) -> Option<f64> {
    pop_planning_ext::progress_item_hours(&ItemHoursInput {
        kills: input.kills,
        expected_yield: input.expected_yield,
        source_count: input.source_count,
        total_count: input.total_count,
        spoil: input.spoil,
        is_spoiler: input.is_spoiler,
        allow_material_spoil: input.allow_material_spoil,
        own_need_amount: input.own_need_amount,
        total_need_amount: input.total_need_amount,
        reserved: input.reserved,
        member_count: input.member_count,
        amount: input.amount,
    })
}

#[napi]
pub fn bot_party_progress_compare_params(input: JsCompareParamsInput) -> JsCompareParamsOutput {
    let res = pop_planning_ext::progress_compare_params(&CompareParamsInput {
        adena: input.adena,
        refill_reserve: input.refill_reserve,
        has_material_goal: input.has_material_goal,
        material_cash: input.material_cash,
        afford_kind: input.afford_kind,
        afford_at: input.afford_at,
        help_status: input.help_status,
        help_payer_id: input.help_payer_id,
        state_id: input.state_id,
        help_fee: input.help_fee,
        help_remaining: input.help_remaining,
        has_helpers: input.has_helpers,
        helpers_count: input.helpers_count,
        state_is_helper: input.state_is_helper,
        peers_len: input.peers_len,
        has_party: input.has_party,
        party_travel_hours: input.party_travel_hours,
        first_step_hours: input.first_step_hours,
    });
    JsCompareParamsOutput {
        spendable: res.spendable,
        cash: res.cash,
        payer: res.payer,
        fee: res.fee,
        reward_fee: res.reward_fee,
        assembly_hours: res.assembly_hours,
    }
}

// ===========================================================================
// 2. PartyRequestPlanner (`bot_party_req_*`)
// ===========================================================================

#[napi(object)]
pub struct JsReqLimitsInput {
    pub opportunistic_raid: bool,
    pub full_roster_capacity: Option<f64>,
    pub clan_operation: Option<String>,
    pub clan_id: f64,
    pub obj_max_party_size: f64,
    pub obj_min_party_size: f64,
    pub obj_level_range: f64,
    pub default_max_size: Option<f64>,
    pub default_min_size: Option<f64>,
    pub default_level_range: Option<f64>,
    pub config_max_size: f64,
    pub config_min_size: f64,
}

#[napi(object)]
pub struct JsReqLimitsOutput {
    pub max_size: f64,
    pub min_size: f64,
    pub level_range: Option<f64>,
}

#[napi(object)]
pub struct JsPlanObjectiveInput {
    pub status: Option<String>,
    pub next_spot_id: Option<String>,
    pub clan_party_need: Option<String>,
    pub plan_party_need: Option<String>,
    pub requires_party: bool,
    pub strategy: Option<String>,
    pub next_item_id: f64,
    pub target_self_id: f64,
    pub next_npc_id: f64,
    pub party_need_reason: Option<String>,
    pub clan_id: f64,
    pub clan_goal_key: Option<String>,
    pub party_preference: Option<String>,
}

#[napi(object)]
pub struct JsPlanObjectiveOutput {
    pub status: String,
    pub priority: String,
    pub objective_key: String,
    pub reason: String,
    pub party_need_reason: Option<String>,
    pub strategy: String,
    pub spot_id: String,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub target_id: Option<f64>,
    pub clan_id: Option<f64>,
    pub clan_goal_key: Option<String>,
    pub party_preference: Option<String>,
}

#[napi(object)]
pub struct JsAskGoalKeyPart {
    pub spot_id: Option<String>,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub strat_or_kind: Option<String>,
    pub amount: Option<f64>,
}

#[napi(object)]
pub struct JsProgressAskKeyInput {
    pub class_id: Option<f64>,
    pub level: f64,
    pub earning_at: Option<f64>,
    pub earning_spot_id: Option<String>,
    pub sociability: Option<f64>,
    pub caution: Option<f64>,
    pub resilience: Option<f64>,
    pub understanding: Option<f64>,
    pub afford_at: Option<f64>,
    pub afford_kind: Option<String>,
    pub wish_focus: Option<String>,
    pub plan_next: Option<JsAskGoalKeyPart>,
    pub req_goal: Option<JsAskGoalKeyPart>,
}

#[napi(object)]
pub struct JsFinalizeRequestInput {
    pub obj_priority: Option<String>,
    pub obj_item_id: f64,
    pub has_clan_goal_key: bool,
    pub has_help_deal: bool,
    pub raw_amount: f64,
    pub spendable: f64,
    pub item_worth: f64,
    pub obj_objective_key: String,
    pub obj_target_id: f64,
    pub obj_reason: Option<String>,
    pub obj_is_material: bool,
    pub prev_status: Option<String>,
    pub prev_objective_key: Option<String>,
    pub prev_item_id: f64,
    pub prev_target_id: f64,
    pub prev_is_material: bool,
    pub prev_attempts: f64,
    pub prev_requested_at: f64,
    pub prev_last_matched_at: Option<f64>,
    pub timestamp: f64,
}

#[napi(object)]
pub struct JsFinalizeRequestOutput {
    pub add_help_deal: bool,
    pub help_count: f64,
    pub help_fee: f64,
    pub requested_at: f64,
    pub attempts: f64,
    pub last_matched_at: Option<f64>,
    pub count_seek_metric: bool,
}

#[napi(object)]
pub struct JsReqTraceCommitInput {
    pub prev_status: Option<String>,
    pub prev_objective_key: Option<String>,
    pub prev_requested_at: f64,
    pub now_status: Option<String>,
    pub now_objective_key: Option<String>,
    pub now_requested_at: f64,
    pub now_suspended_for: Option<String>,
    pub now_last_reason: Option<String>,
    pub now_reason: Option<String>,
    pub has_party_id: bool,
    pub has_bg_party_id: bool,
    pub next_activity: Option<String>,
}

#[napi(object)]
pub struct JsReqTraceCommitOutput {
    pub changed: bool,
    pub close_reason: Option<String>,
    pub open_reason: Option<String>,
}

fn to_core_goal_part(g: JsAskGoalKeyPart) -> AskGoalKeyPart {
    AskGoalKeyPart {
        spot_id: g.spot_id,
        npc_id: g.npc_id,
        item_id: g.item_id,
        strat_or_kind: g.strat_or_kind,
        amount: g.amount,
    }
}

#[napi]
pub fn bot_party_req_seeks_party(status: Option<String>, reason: Option<String>) -> bool {
    pop_planning_ext::req_seeks_party(status.as_deref(), reason.as_deref())
}

#[napi]
pub fn bot_party_req_seeks_progress(
    status: Option<String>,
    reason: Option<String>,
    dungeon_leveling: String,
) -> bool {
    pop_planning_ext::req_seeks_progress(status.as_deref(), reason.as_deref(), &dungeon_leveling)
}

#[napi]
pub fn bot_party_req_meets_at_spot(
    reason: Option<String>,
    kind: Option<String>,
    dungeon_leveling: String,
) -> bool {
    pop_planning_ext::req_meets_at_spot(reason.as_deref(), kind.as_deref(), &dungeon_leveling)
}

#[napi]
pub fn bot_party_req_meeting_key(
    status: Option<String>,
    reason: Option<String>,
    region: Option<String>,
    level: f64,
    range: f64,
) -> Option<String> {
    pop_planning_ext::req_meeting_key(
        status.as_deref(),
        reason.as_deref(),
        region.as_deref(),
        level,
        range,
    )
}

#[napi]
pub fn bot_party_req_is_closed(status: Option<String>) -> bool {
    pop_planning_ext::req_is_closed(status.as_deref())
}

#[napi]
pub fn bot_party_req_forming_skips(strategy: Option<String>, is_static_service: bool) -> bool {
    pop_planning_ext::req_forming_skips(strategy.as_deref(), is_static_service)
}

#[napi]
pub fn bot_party_req_limits_for_objective(input: JsReqLimitsInput) -> JsReqLimitsOutput {
    let res = pop_planning_ext::req_limits_for_objective(&LimitsInput {
        opportunistic_raid: input.opportunistic_raid,
        full_roster_capacity: input.full_roster_capacity,
        clan_operation: input.clan_operation,
        clan_id: input.clan_id,
        obj_max_party_size: input.obj_max_party_size,
        obj_min_party_size: input.obj_min_party_size,
        obj_level_range: input.obj_level_range,
        default_max_size: input.default_max_size,
        default_min_size: input.default_min_size,
        default_level_range: input.default_level_range,
        config_max_size: input.config_max_size,
        config_min_size: input.config_min_size,
    });
    JsReqLimitsOutput {
        max_size: res.max_size,
        min_size: res.min_size,
        level_range: res.level_range,
    }
}

#[napi]
pub fn bot_party_req_objective_spot(
    obj_spot_id: Option<String>,
    plan_status: Option<String>,
    plan_next_spot_id: Option<String>,
    state_spot_id: Option<String>,
) -> Option<String> {
    pop_planning_ext::req_objective_spot(
        obj_spot_id.as_deref(),
        plan_status.as_deref(),
        plan_next_spot_id.as_deref(),
        state_spot_id.as_deref(),
    )
}

#[napi]
pub fn bot_party_req_objective_for_plan(
    input: JsPlanObjectiveInput,
) -> Option<JsPlanObjectiveOutput> {
    pop_planning_ext::req_objective_for_plan(&PlanObjectiveInput {
        status: input.status,
        next_spot_id: input.next_spot_id,
        clan_party_need: input.clan_party_need,
        plan_party_need: input.plan_party_need,
        requires_party: input.requires_party,
        strategy: input.strategy,
        next_item_id: input.next_item_id,
        target_self_id: input.target_self_id,
        next_npc_id: input.next_npc_id,
        party_need_reason: input.party_need_reason,
        clan_id: input.clan_id,
        clan_goal_key: input.clan_goal_key,
        party_preference: input.party_preference,
    })
    .map(|o| JsPlanObjectiveOutput {
        status: o.status,
        priority: o.priority,
        objective_key: o.objective_key,
        reason: o.reason,
        party_need_reason: o.party_need_reason,
        strategy: o.strategy,
        spot_id: o.spot_id,
        npc_id: o.npc_id,
        item_id: o.item_id,
        target_id: o.target_id,
        clan_id: o.clan_id,
        clan_goal_key: o.clan_goal_key,
        party_preference: o.party_preference,
    })
}

#[napi]
pub fn bot_party_req_progress_ask_key(input: JsProgressAskKeyInput) -> String {
    pop_planning_ext::req_progress_ask_key(&ProgressAskKeyInput {
        class_id: input.class_id,
        level: input.level,
        earning_at: input.earning_at,
        earning_spot_id: input.earning_spot_id,
        sociability: input.sociability,
        caution: input.caution,
        resilience: input.resilience,
        understanding: input.understanding,
        afford_at: input.afford_at,
        afford_kind: input.afford_kind,
        wish_focus: input.wish_focus,
        plan_next: input.plan_next.map(to_core_goal_part),
        req_goal: input.req_goal.map(to_core_goal_part),
    })
}

#[napi]
pub fn bot_party_req_eligible(
    raid_held: bool,
    has_party_id: bool,
    activity: Option<String>,
) -> bool {
    pop_planning_ext::req_eligible(raid_held, has_party_id, activity.as_deref())
}

#[napi]
pub fn bot_party_req_finalize_request(input: JsFinalizeRequestInput) -> JsFinalizeRequestOutput {
    let res = pop_planning_ext::req_finalize_request(&FinalizeRequestInput {
        obj_priority: input.obj_priority,
        obj_item_id: input.obj_item_id,
        has_clan_goal_key: input.has_clan_goal_key,
        has_help_deal: input.has_help_deal,
        raw_amount: input.raw_amount,
        spendable: input.spendable,
        item_worth: input.item_worth,
        obj_objective_key: input.obj_objective_key,
        obj_target_id: input.obj_target_id,
        obj_reason: input.obj_reason,
        obj_is_material: input.obj_is_material,
        prev_status: input.prev_status,
        prev_objective_key: input.prev_objective_key,
        prev_item_id: input.prev_item_id,
        prev_target_id: input.prev_target_id,
        prev_is_material: input.prev_is_material,
        prev_attempts: input.prev_attempts,
        prev_requested_at: input.prev_requested_at,
        prev_last_matched_at: input.prev_last_matched_at,
        timestamp: input.timestamp,
    });
    JsFinalizeRequestOutput {
        add_help_deal: res.add_help_deal,
        help_count: res.help_count,
        help_fee: res.help_fee,
        requested_at: res.requested_at,
        attempts: res.attempts,
        last_matched_at: res.last_matched_at,
        count_seek_metric: res.count_seek_metric,
    }
}

#[napi]
pub fn bot_party_req_select_state_objective(
    is_closed: bool,
    leveling_recovery: bool,
    clan_status: Option<String>,
    clan_goal_key: Option<String>,
    req_status: Option<String>,
    req_clan_goal_key: Option<String>,
) -> String {
    pop_planning_ext::req_select_state_objective(
        is_closed,
        leveling_recovery,
        clan_status.as_deref(),
        clan_goal_key.as_deref(),
        req_status.as_deref(),
        req_clan_goal_key.as_deref(),
    )
    .to_string()
}

#[napi]
pub fn bot_party_req_trace_commit(input: JsReqTraceCommitInput) -> JsReqTraceCommitOutput {
    let res = pop_planning_ext::req_trace_commit(&ReqTraceCommitInput {
        prev_status: input.prev_status,
        prev_objective_key: input.prev_objective_key,
        prev_requested_at: input.prev_requested_at,
        now_status: input.now_status,
        now_objective_key: input.now_objective_key,
        now_requested_at: input.now_requested_at,
        now_suspended_for: input.now_suspended_for,
        now_last_reason: input.now_last_reason,
        now_reason: input.now_reason,
        has_party_id: input.has_party_id,
        has_bg_party_id: input.has_bg_party_id,
        next_activity: input.next_activity,
    });
    JsReqTraceCommitOutput {
        changed: res.changed,
        close_reason: res.close_reason,
        open_reason: res.open_reason,
    }
}

// ===========================================================================
// 3. ActivationPlacement (`bot_activation_place_*`)
// ===========================================================================

#[napi(object)]
pub struct JsGeoLoc {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsActivationConstants {
    pub road_radius: f64,
    pub road_steps: u32,
    pub mob_near: f64,
    pub mob_far: f64,
    pub body_gap: f64,
    pub mob_scan: f64,
    pub mob_floor: f64,
    pub mob_anchors: u32,
    pub hunter_radius: f64,
    pub lead_radius: f64,
    pub group_radius: f64,
    pub group_floor: f64,
    pub floor_below: f64,
    pub place_above: f64,
    pub road_above: f64,
    pub cell_step: f64,
    pub spot_rallies: u32,
}

#[napi(object)]
pub struct JsFloorStepDecision {
    pub loc_x: f64,
    pub loc_y: f64,
    pub needs_under: bool,
    pub under_z: f64,
    pub fallback_z: f64,
}

#[napi(object)]
pub struct JsResolvePlanInput {
    pub fixed: bool,
    pub summoned: bool,
    pub has_road_from: bool,
    pub road_from_landing: bool,
    pub in_start_town: bool,
    pub road_dist_from_start: f64,
    pub raid: bool,
    pub on_held_spot: bool,
    pub group: bool,
    pub around_lead: bool,
    pub finite_source: bool,
    pub finite_road_from: bool,
    pub has_placement_radius_opt: bool,
    pub placement_radius_opt: f64,
    pub min_player_distance: f64,
    pub config_placement_radius: f64,
}

#[napi(object)]
pub struct JsResolvePlanOutput {
    pub hunter: bool,
    pub landing: bool,
    pub nearest: f64,
    pub placement_radius: f64,
    pub anchor_above: f64,
    pub recovery_kind: Option<String>,
}

fn to_core_loc(l: JsGeoLoc) -> GeoLoc {
    GeoLoc {
        loc_x: l.loc_x,
        loc_y: l.loc_y,
        loc_z: l.loc_z,
    }
}

fn from_core_loc(l: GeoLoc) -> JsGeoLoc {
    JsGeoLoc {
        loc_x: l.loc_x,
        loc_y: l.loc_y,
        loc_z: l.loc_z,
    }
}

#[napi]
pub fn bot_activation_place_constants() -> JsActivationConstants {
    JsActivationConstants {
        road_radius: pop_planning_ext::ROAD_RADIUS,
        road_steps: pop_planning_ext::ROAD_STEPS,
        mob_near: pop_planning_ext::MOB_NEAR,
        mob_far: pop_planning_ext::MOB_FAR,
        body_gap: pop_planning_ext::BODY_GAP,
        mob_scan: pop_planning_ext::MOB_SCAN,
        mob_floor: pop_planning_ext::MOB_FLOOR,
        mob_anchors: pop_planning_ext::MOB_ANCHORS as u32,
        hunter_radius: pop_planning_ext::HUNTER_RADIUS,
        lead_radius: pop_planning_ext::LEAD_RADIUS,
        group_radius: pop_planning_ext::GROUP_RADIUS,
        group_floor: pop_planning_ext::GROUP_FLOOR,
        floor_below: pop_planning_ext::FLOOR_BELOW,
        place_above: pop_planning_ext::PLACE_ABOVE,
        road_above: pop_planning_ext::ROAD_ABOVE,
        cell_step: pop_planning_ext::CELL_STEP,
        spot_rallies: pop_planning_ext::SPOT_RALLIES as u32,
    }
}

#[napi]
pub fn bot_activation_place_floor_step(
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
    above: f64,
    below: f64,
    cell_z: f64,
) -> JsFloorStepDecision {
    let d = pop_planning_ext::activation_place_floor_step(loc_x, loc_y, loc_z, above, below, cell_z);
    JsFloorStepDecision {
        loc_x: d.loc_x,
        loc_y: d.loc_y,
        needs_under: d.needs_under,
        under_z: d.under_z,
        fallback_z: d.fallback_z,
    }
}

#[napi]
pub fn bot_activation_place_floor_accept(
    loc_z: f64,
    above: f64,
    below: f64,
    cell_z: f64,
    cell_nswe: f64,
) -> bool {
    pop_planning_ext::activation_place_floor_accept(loc_z, above, below, cell_z, cell_nswe)
}

#[napi]
pub fn bot_activation_place_road_steps(loc: JsGeoLoc, from: JsGeoLoc) -> Vec<JsGeoLoc> {
    pop_planning_ext::activation_place_road_steps(to_core_loc(loc), to_core_loc(from))
        .into_iter()
        .map(from_core_loc)
        .collect()
}

#[napi]
pub fn bot_activation_place_rally_indices(points: Vec<JsGeoLoc>, loc: JsGeoLoc) -> Vec<u32> {
    let core: Vec<GeoLoc> = points.into_iter().map(to_core_loc).collect();
    pop_planning_ext::activation_place_rally_indices(&core, to_core_loc(loc))
}

#[napi]
pub fn bot_activation_place_mob_anchors(mobs: Vec<JsGeoLoc>, from: JsGeoLoc) -> Vec<JsGeoLoc> {
    let core: Vec<GeoLoc> = mobs.into_iter().map(to_core_loc).collect();
    pop_planning_ext::activation_place_mob_anchors(&core, to_core_loc(from))
        .into_iter()
        .map(from_core_loc)
        .collect()
}

#[napi]
pub fn bot_activation_place_ring_candidates(
    center: JsGeoLoc,
    radii: Vec<f64>,
    directions: u32,
    round_xy: bool,
) -> Vec<JsGeoLoc> {
    pop_planning_ext::activation_place_ring_candidates(
        to_core_loc(center),
        &radii,
        directions,
        round_xy,
    )
    .into_iter()
    .map(from_core_loc)
    .collect()
}

#[napi]
pub fn bot_activation_place_sample_point(
    anchor: JsGeoLoc,
    r_angle: f64,
    r_radius: f64,
    min_radius: f64,
    max_radius: f64,
) -> JsGeoLoc {
    from_core_loc(pop_planning_ext::activation_place_sample_point(
        to_core_loc(anchor),
        r_angle,
        r_radius,
        min_radius,
        max_radius,
    ))
}

#[napi]
pub fn bot_activation_place_player_in_range(
    point: JsGeoLoc,
    player: JsGeoLoc,
    nearest: f64,
    max_radius: f64,
) -> bool {
    pop_planning_ext::activation_place_player_in_range(
        to_core_loc(point),
        to_core_loc(player),
        nearest,
        max_radius,
    )
}

#[napi]
pub fn bot_activation_place_resolve_plan(input: JsResolvePlanInput) -> JsResolvePlanOutput {
    let res = pop_planning_ext::activation_place_resolve_plan(&ResolvePlanInput {
        fixed: input.fixed,
        summoned: input.summoned,
        has_road_from: input.has_road_from,
        road_from_landing: input.road_from_landing,
        in_start_town: input.in_start_town,
        road_dist_from_start: input.road_dist_from_start,
        raid: input.raid,
        on_held_spot: input.on_held_spot,
        group: input.group,
        around_lead: input.around_lead,
        finite_source: input.finite_source,
        finite_road_from: input.finite_road_from,
        has_placement_radius_opt: input.has_placement_radius_opt,
        placement_radius_opt: input.placement_radius_opt,
        min_player_distance: input.min_player_distance,
        config_placement_radius: input.config_placement_radius,
    });
    JsResolvePlanOutput {
        hunter: res.hunter,
        landing: res.landing,
        nearest: res.nearest,
        placement_radius: res.placement_radius,
        anchor_above: res.anchor_above,
        recovery_kind: res.recovery_kind,
    }
}

#[napi]
pub fn bot_activation_place_group_valid(
    lead: JsGeoLoc,
    members: Vec<Option<JsGeoLoc>>,
    spread: f64,
) -> bool {
    let core: Vec<Option<GeoLoc>> = members.into_iter().map(|m| m.map(to_core_loc)).collect();
    pop_planning_ext::activation_place_group_valid(to_core_loc(lead), &core, spread)
}

// ===========================================================================
// 4. CraftMaterialParty (`bot_craft_party_*`)
// ===========================================================================

#[napi(object)]
pub struct JsCraftPartyConstants {
    pub max_source_checks: u32,
    pub max_camps: u32,
    pub max_core: u32,
    pub max_members: u32,
}

#[napi(object)]
pub struct JsCampRow {
    pub spot_id: String,
    pub npc_id: f64,
    pub item_id: f64,
    pub source_kind: String,
    pub rate: f64,
    pub npc_level: f64,
    pub forecast_known: bool,
}

#[napi(object)]
pub struct JsCraftReviewKeyInput {
    pub level: f64,
    pub class_id: Option<f64>,
    pub spoil_skill_level: f64,
    pub build_fact: Option<f64>,
    pub excluded_spot_ids: Vec<String>,
    pub economic_hunt: bool,
    pub max_target_level: Option<f64>,
    pub is_party_ground: bool,
    pub spots_len: u32,
    pub attempts: f64,
}

#[napi(object)]
pub struct JsCraftEvalMaterialInput {
    pub material_amount: f64,
    pub output_amount: f64,
    pub owned: f64,
    pub incoming: f64,
    pub has_activity: bool,
    pub activity_funding: bool,
    pub activity_root_key: Option<String>,
    pub focus: String,
    pub activity_kind: Option<String>,
    pub activity_item_id: f64,
    pub material_id: f64,
    pub quote_kind: Option<String>,
    pub quote_quoted: bool,
    pub quote_available_units: f64,
    pub quote_base_price: f64,
    pub quote_trip_fees: f64,
    pub quote_executable: bool,
    pub quote_ready_hours: f64,
    pub quote_trip_hours: f64,
}

#[napi(object)]
pub struct JsCraftEvalMaterialOutput {
    pub eligible: bool,
    pub required_total: f64,
    pub amount: f64,
    pub material_cash: Option<f64>,
    pub material_solo_hours: Option<f64>,
}

#[napi(object)]
pub struct JsCraftRemainingInput {
    pub has_goal: bool,
    pub plan_target_id: f64,
    pub goal_target_id: f64,
    pub plan_status: Option<String>,
    pub goal_target_owned: f64,
    pub unseal_source_owned: f64,
    pub required_total: f64,
    pub item_owned: f64,
    pub stored: f64,
    pub has_quota: bool,
    pub quota: f64,
    pub collected: f64,
}

#[napi(object)]
pub struct JsSupplyPauseCheckInput {
    pub held_status: Option<String>,
    pub step_root_key: Option<String>,
    pub has_party: bool,
    pub activity: Option<String>,
    pub has_recipe: bool,
    pub has_clan_goal: bool,
    pub leveling_recovery: bool,
    pub plan_status: Option<String>,
    pub remaining: f64,
    pub incoming: f64,
    pub required_total: f64,
    pub owned: f64,
}

#[napi(object)]
pub struct JsSelectCoreCandidate {
    pub character_id: f64,
    pub eligible: bool,
    pub is_open_material: bool,
    pub spot_id: Option<String>,
    pub level: f64,
}

fn to_core_camp(c: JsCampRow) -> CampRow {
    CampRow {
        spot_id: c.spot_id,
        npc_id: c.npc_id,
        item_id: c.item_id,
        source_kind: c.source_kind,
        rate: c.rate,
        npc_level: c.npc_level,
        forecast_known: c.forecast_known,
    }
}

fn from_core_camp(c: CampRow) -> JsCampRow {
    JsCampRow {
        spot_id: c.spot_id,
        npc_id: c.npc_id,
        item_id: c.item_id,
        source_kind: c.source_kind,
        rate: c.rate,
        npc_level: c.npc_level,
        forecast_known: c.forecast_known,
    }
}

#[napi]
pub fn bot_craft_party_constants() -> JsCraftPartyConstants {
    JsCraftPartyConstants {
        max_source_checks: pop_planning_ext::MAX_SOURCE_CHECKS,
        max_camps: pop_planning_ext::MAX_CAMPS,
        max_core: pop_planning_ext::MAX_CORE,
        max_members: pop_planning_ext::MAX_MEMBERS,
    }
}

#[napi]
pub fn bot_craft_party_is_objective(material_party: bool, has_clan_goal_key: bool) -> bool {
    pop_planning_ext::craft_party_is_objective(material_party, has_clan_goal_key)
}

#[napi]
pub fn bot_craft_party_merge_sort_camps(
    existing: Vec<JsCampRow>,
    incoming: Vec<JsCampRow>,
    max_camps: u32,
) -> Vec<JsCampRow> {
    let e: Vec<CampRow> = existing.into_iter().map(to_core_camp).collect();
    let inc: Vec<CampRow> = incoming.into_iter().map(to_core_camp).collect();
    pop_planning_ext::craft_party_merge_sort_camps(&e, &inc, max_camps)
        .into_iter()
        .map(from_core_camp)
        .collect()
}

#[napi]
pub fn bot_craft_party_review_key(input: JsCraftReviewKeyInput) -> u32 {
    pop_planning_ext::craft_party_review_key(&CraftReviewKeyInput {
        level: input.level,
        class_id: input.class_id,
        spoil_skill_level: input.spoil_skill_level,
        build_fact: input.build_fact,
        excluded_spot_ids: input.excluded_spot_ids,
        economic_hunt: input.economic_hunt,
        max_target_level: input.max_target_level,
        is_party_ground: input.is_party_ground,
        spots_len: input.spots_len,
        attempts: input.attempts,
    })
}

#[napi]
pub fn bot_craft_party_eval_material(
    input: JsCraftEvalMaterialInput,
) -> JsCraftEvalMaterialOutput {
    let res = pop_planning_ext::craft_party_eval_material(&CraftEvalMaterialInput {
        material_amount: input.material_amount,
        output_amount: input.output_amount,
        owned: input.owned,
        incoming: input.incoming,
        has_activity: input.has_activity,
        activity_funding: input.activity_funding,
        activity_root_key: input.activity_root_key,
        focus: input.focus,
        activity_kind: input.activity_kind,
        activity_item_id: input.activity_item_id,
        material_id: input.material_id,
        quote_kind: input.quote_kind,
        quote_quoted: input.quote_quoted,
        quote_available_units: input.quote_available_units,
        quote_base_price: input.quote_base_price,
        quote_trip_fees: input.quote_trip_fees,
        quote_executable: input.quote_executable,
        quote_ready_hours: input.quote_ready_hours,
        quote_trip_hours: input.quote_trip_hours,
    });
    JsCraftEvalMaterialOutput {
        eligible: res.eligible,
        required_total: res.required_total,
        amount: res.amount,
        material_cash: res.material_cash,
        material_solo_hours: res.material_solo_hours,
    }
}

#[napi]
pub fn bot_craft_party_remaining(input: JsCraftRemainingInput) -> f64 {
    pop_planning_ext::craft_party_remaining(&CraftRemainingInput {
        has_goal: input.has_goal,
        plan_target_id: input.plan_target_id,
        goal_target_id: input.goal_target_id,
        plan_status: input.plan_status,
        goal_target_owned: input.goal_target_owned,
        unseal_source_owned: input.unseal_source_owned,
        required_total: input.required_total,
        item_owned: input.item_owned,
        stored: input.stored,
        has_quota: input.has_quota,
        quota: input.quota,
        collected: input.collected,
    })
}

#[napi]
pub fn bot_craft_party_supply_pause_eligible(input: JsSupplyPauseCheckInput) -> bool {
    pop_planning_ext::craft_party_supply_pause_eligible(&SupplyPauseCheckInput {
        held_status: input.held_status,
        step_root_key: input.step_root_key,
        has_party: input.has_party,
        activity: input.activity,
        has_recipe: input.has_recipe,
        has_clan_goal: input.has_clan_goal,
        leveling_recovery: input.leveling_recovery,
        plan_status: input.plan_status,
        remaining: input.remaining,
        incoming: input.incoming,
        required_total: input.required_total,
        owned: input.owned,
    })
}

#[napi]
pub fn bot_craft_party_target_npc(
    pve_encounter: bool,
    material_target_npc_id: f64,
    objective_npc_id: f64,
    row_npc_ids: Vec<f64>,
    fights_won: f64,
) -> f64 {
    pop_planning_ext::craft_party_target_npc(
        pve_encounter,
        material_target_npc_id,
        objective_npc_id,
        &row_npc_ids,
        fights_won,
    )
}

#[napi]
pub fn bot_craft_party_departure_attempts(attempts: f64) -> f64 {
    pop_planning_ext::craft_party_departure_attempts(attempts)
}

#[napi]
pub fn bot_craft_party_joint_status(needs_count: u32) -> String {
    pop_planning_ext::craft_party_joint_status(needs_count).to_string()
}

#[napi]
pub fn bot_craft_party_select_core_indices(
    candidates: Vec<JsSelectCoreCandidate>,
    level_range: f64,
    max_size: f64,
) -> Vec<u32> {
    let core: Vec<SelectCoreCandidate> = candidates
        .into_iter()
        .map(|c| SelectCoreCandidate {
            character_id: c.character_id,
            eligible: c.eligible,
            is_open_material: c.is_open_material,
            spot_id: c.spot_id,
            level: c.level,
        })
        .collect();
    pop_planning_ext::craft_party_select_core_indices(&core, level_range, max_size)
}

// ===========================================================================
// 5. InventorySummary (`bot_inv_summary_*`)
// ===========================================================================

#[napi(object)]
pub struct JsCompleteInstanceInput {
    pub equipped: bool,
    pub slot: f64,
    pub enchant: f64,
}

#[napi(object)]
pub struct JsCompleteInstancesInput {
    pub amount: f64,
    pub has_equipped_slots: bool,
    pub equipped_slots: Vec<f64>,
    pub instances: Vec<JsCompleteInstanceInput>,
}

#[napi(object)]
pub struct JsCompleteInstanceRow {
    pub source_index: i32,
    pub enchant: f64,
    pub equipped: bool,
    pub slot: f64,
}

#[napi(object)]
pub struct JsCompleteInstancesOutput {
    pub enchant: Option<f64>,
    pub rows: Vec<JsCompleteInstanceRow>,
}

#[napi(object)]
pub struct JsBagChangeInput {
    pub bag_changed: bool,
    pub has_changed_ids: bool,
    pub changed_item_ids: Vec<f64>,
    pub removed_item_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsBagChangeOutput {
    pub bag_changed: bool,
    pub include_changed: bool,
    pub changed_item_ids: Vec<f64>,
    pub removed_item_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsUnpackedItemMeta {
    pub name: String,
    pub kind: String,
    pub rank: String,
}

#[napi]
pub fn bot_inv_summary_complete_plan(
    input: JsCompleteInstancesInput,
) -> JsCompleteInstancesOutput {
    let res = pop_planning_ext::inv_summary_complete_plan(&CompleteInstancesInput {
        amount: input.amount,
        has_equipped_slots: input.has_equipped_slots,
        equipped_slots: input.equipped_slots,
        instances: input
            .instances
            .into_iter()
            .map(|i| CompleteInstanceInput {
                equipped: i.equipped,
                slot: i.slot,
                enchant: i.enchant,
            })
            .collect(),
    });
    JsCompleteInstancesOutput {
        enchant: res.enchant,
        rows: res
            .rows
            .into_iter()
            .map(|r| JsCompleteInstanceRow {
                source_index: r.source_index,
                enchant: r.enchant,
                equipped: r.equipped,
                slot: r.slot,
            })
            .collect(),
    }
}

#[napi]
pub fn bot_inv_summary_merge_bag_change(
    first: JsBagChangeInput,
    second: JsBagChangeInput,
) -> JsBagChangeOutput {
    let res = pop_planning_ext::inv_summary_merge_bag_change(
        &BagChangeInput {
            bag_changed: first.bag_changed,
            has_changed_ids: first.has_changed_ids,
            changed_item_ids: first.changed_item_ids,
            removed_item_ids: first.removed_item_ids,
        },
        &BagChangeInput {
            bag_changed: second.bag_changed,
            has_changed_ids: second.has_changed_ids,
            changed_item_ids: second.changed_item_ids,
            removed_item_ids: second.removed_item_ids,
        },
    );
    JsBagChangeOutput {
        bag_changed: res.bag_changed,
        include_changed: res.include_changed,
        changed_item_ids: res.changed_item_ids,
        removed_item_ids: res.removed_item_ids,
    }
}

#[napi]
pub fn bot_inv_summary_can_pack(
    has_t: bool,
    item_name: Option<String>,
    item_kind: Option<String>,
    item_rank: Option<String>,
    tpl_name: Option<String>,
    tpl_kind: Option<String>,
    tpl_rank: Option<String>,
) -> bool {
    pop_planning_ext::inv_summary_can_pack(
        has_t,
        item_name.as_deref(),
        item_kind.as_deref(),
        item_rank.as_deref(),
        tpl_name.as_deref(),
        tpl_kind.as_deref(),
        tpl_rank.as_deref(),
    )
}

#[napi]
pub fn bot_inv_summary_unpack_meta(
    self_id: f64,
    tpl_name: Option<String>,
    tpl_kind: Option<String>,
    tpl_rank: Option<String>,
) -> JsUnpackedItemMeta {
    let res = pop_planning_ext::inv_summary_unpack_meta(
        self_id,
        tpl_name.as_deref(),
        tpl_kind.as_deref(),
        tpl_rank.as_deref(),
    );
    JsUnpackedItemMeta {
        name: res.name,
        kind: res.kind,
        rank: res.rank,
    }
}
