//! Thin, worker-safe Node-API bindings for `l2_bot_ai_planning_core::travel_transit_competition`.

use l2_bot_ai_planning_core::travel_transit_competition::{
    self, AltNpcCandidate, ArcherThreatNpcIn, LootNpcIn, PartyCombatActionIn, PartyCombatEvalIn,
    RecoveryStateIn, TownServiceSpawn, TownSpawnPoint,
};
use napi_derive::napi;

// ===========================================================================
// 1. BotSpotTravel
// ===========================================================================

#[napi(object)]
pub struct JsSpotPoint {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi]
pub fn bot_ai_plan_travel_spot_parse_point(
    x: Option<f64>,
    y: Option<f64>,
    z: Option<f64>,
) -> Option<JsSpotPoint> {
    travel_transit_competition::parse_finite_point(x, y, z).map(|p| JsSpotPoint {
        loc_x: p.loc_x,
        loc_y: p.loc_y,
        loc_z: p.loc_z,
    })
}

#[napi(object)]
pub struct JsSpotCancelOut {
    pub ok: bool,
    pub clear_recovery: bool,
}

#[napi]
pub fn bot_ai_plan_travel_spot_cancel_eval(
    has_reloc: bool,
    arrival_pending: bool,
    reason: String,
) -> JsSpotCancelOut {
    let out = travel_transit_competition::spot_cancel_eval(has_reloc, arrival_pending, &reason);
    JsSpotCancelOut {
        ok: out.ok,
        clear_recovery: out.clear_recovery,
    }
}

#[napi]
pub fn bot_ai_plan_travel_spot_arrival_summary(
    method: String,
    bot_name: String,
    spot_name: String,
    gatekeeper_town: String,
    gatekeeper_name: String,
) -> String {
    travel_transit_competition::spot_arrival_summary(
        &method,
        &bot_name,
        &spot_name,
        &gatekeeper_town,
        &gatekeeper_name,
    )
}

#[napi(object)]
pub struct JsSpotScrollCompleteIn {
    pub dead: bool,
    pub casts: bool,
    pub combat_threat: bool,
    pub party_return_combat: bool,
    pub has_origin: bool,
    pub ox: f64,
    pub oy: f64,
    pub oz: f64,
    pub cx: f64,
    pub cy: f64,
    pub cz: f64,
    pub has_transit_town: bool,
}

#[napi(object)]
pub struct JsSpotScrollCompleteOut {
    pub action: String,
    pub reason: Option<String>,
}

#[napi]
pub fn bot_ai_plan_travel_spot_eval_scroll_complete(
    input: JsSpotScrollCompleteIn,
) -> JsSpotScrollCompleteOut {
    let out = travel_transit_competition::spot_eval_scroll_complete(
        input.dead,
        input.casts,
        input.combat_threat,
        input.party_return_combat,
        input.has_origin,
        input.ox,
        input.oy,
        input.oz,
        input.cx,
        input.cy,
        input.cz,
        input.has_transit_town,
    );
    JsSpotScrollCompleteOut {
        action: out.action,
        reason: out.reason,
    }
}

#[napi(object)]
pub struct JsSpotRecoveryEvalIn {
    pub reloc_active: bool,
    pub is_gatekeeper: bool,
    pub arrival_pending: bool,
    pub approach_ready: bool,
    pub safe: bool,
    pub pending_path_request: bool,
    pub diag_error: bool,
    pub diag_route_usable: bool,
    pub diag_at: f64,
    pub started_at: f64,
    pub reason: String,
    pub town: String,
    pub npc_self_id: String,
}

#[napi(object)]
pub struct JsSpotRecoveryEvalOut {
    pub mode: String,
    pub recovery_key: String,
    pub confirmed: bool,
    pub observe_suspended: bool,
}

#[napi]
pub fn bot_ai_plan_travel_spot_eval_recovery(
    input: JsSpotRecoveryEvalIn,
) -> JsSpotRecoveryEvalOut {
    let out = travel_transit_competition::spot_eval_recovery(
        input.reloc_active,
        input.is_gatekeeper,
        input.arrival_pending,
        input.approach_ready,
        input.safe,
        input.pending_path_request,
        input.diag_error,
        input.diag_route_usable,
        input.diag_at,
        input.started_at,
        &input.reason,
        &input.town,
        &input.npc_self_id,
    );
    JsSpotRecoveryEvalOut {
        mode: out.mode,
        recovery_key: out.recovery_key,
        confirmed: out.confirmed,
        observe_suspended: out.observe_suspended,
    }
}

#[napi(object)]
pub struct JsSpotTickIn {
    pub has_reloc: bool,
    pub is_gatekeeper: bool,
    pub arrival_pending: bool,
    pub dead: bool,
    pub combat_threat: bool,
    pub approach_ready: bool,
    pub interacted: bool,
    pub now: f64,
    pub last_command_at: f64,
}

#[napi]
pub fn bot_ai_plan_travel_spot_eval_tick(input: JsSpotTickIn) -> String {
    travel_transit_competition::spot_eval_tick(
        input.has_reloc,
        input.is_gatekeeper,
        input.arrival_pending,
        input.dead,
        input.combat_threat,
        input.approach_ready,
        input.interacted,
        input.now,
        input.last_command_at,
    )
    .to_string()
}

#[napi]
pub fn bot_ai_plan_travel_spot_start_precheck(
    has_reloc: bool,
    reloc_same_spot: bool,
    retry_at: f64,
    now: f64,
    dest_valid: bool,
    has_town: bool,
) -> String {
    travel_transit_competition::spot_start_precheck(
        has_reloc,
        reloc_same_spot,
        retry_at,
        now,
        dest_valid,
        has_town,
    )
    .to_string()
}

// ===========================================================================
// 2. TownTransitPolicy
// ===========================================================================

#[napi(object)]
pub struct JsTownSpawnPoint {
    pub name: String,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsTownServiceSpawn {
    pub town: String,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsTownAtIn {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub poly_name: Option<String>,
    pub poly_z: f64,
    pub respawns: Vec<JsTownSpawnPoint>,
    pub service_spawns: Vec<JsTownServiceSpawn>,
}

#[napi]
pub fn bot_ai_plan_travel_town_at(input: JsTownAtIn) -> Option<String> {
    let respawns: Vec<TownSpawnPoint> = input
        .respawns
        .into_iter()
        .map(|r| TownSpawnPoint {
            name: r.name,
            loc_x: r.loc_x,
            loc_y: r.loc_y,
            loc_z: r.loc_z,
        })
        .collect();
    let services: Vec<TownServiceSpawn> = input
        .service_spawns
        .into_iter()
        .map(|s| TownServiceSpawn {
            town: s.town,
            loc_x: s.loc_x,
            loc_y: s.loc_y,
            loc_z: s.loc_z,
        })
        .collect();
    travel_transit_competition::town_at(
        input.x,
        input.y,
        input.z,
        input.poly_name.as_deref(),
        input.poly_z,
        &respawns,
        &services,
    )
}

#[napi]
pub fn bot_ai_plan_travel_defer_retry_at(now: f64, bot_id: f64) -> f64 {
    travel_transit_competition::defer_retry_at(now, bot_id)
}

#[napi(object)]
pub struct JsRecoveryStateIn {
    pub has_state: bool,
    pub state_key: String,
    pub seen_at: f64,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub anchor_z: f64,
    pub stalled_at: f64,
    pub failures: u32,
}

impl From<JsRecoveryStateIn> for RecoveryStateIn {
    fn from(v: JsRecoveryStateIn) -> Self {
        Self {
            has_state: v.has_state,
            state_key: v.state_key,
            seen_at: v.seen_at,
            anchor_x: v.anchor_x,
            anchor_y: v.anchor_y,
            anchor_z: v.anchor_z,
            stalled_at: v.stalled_at,
            failures: v.failures,
        }
    }
}

#[napi(object)]
pub struct JsRecoveryStateOut {
    pub reset: bool,
    pub key: String,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub anchor_z: f64,
    pub stalled_at: f64,
    pub seen_at: f64,
    pub failures: u32,
    pub update_attempt: bool,
}

impl From<travel_transit_competition::RecoveryStateOut> for JsRecoveryStateOut {
    fn from(v: travel_transit_competition::RecoveryStateOut) -> Self {
        Self {
            reset: v.reset,
            key: v.key,
            anchor_x: v.anchor_x,
            anchor_y: v.anchor_y,
            anchor_z: v.anchor_z,
            stalled_at: v.stalled_at,
            seen_at: v.seen_at,
            failures: v.failures,
            update_attempt: v.update_attempt,
        }
    }
}

#[napi(object)]
pub struct JsObserveRecoveryIn {
    pub state: JsRecoveryStateIn,
    pub px: f64,
    pub py: f64,
    pub pz: f64,
    pub key: String,
    pub suspended: bool,
    pub now: f64,
}

#[napi]
pub fn bot_ai_plan_travel_observe_recovery(input: JsObserveRecoveryIn) -> JsRecoveryStateOut {
    let cur: RecoveryStateIn = input.state.into();
    travel_transit_competition::observe_recovery(
        &cur,
        input.px,
        input.py,
        input.pz,
        &input.key,
        input.suspended,
        input.now,
    )
    .into()
}

#[napi(object)]
pub struct JsEscapeEvalIn {
    pub state: JsRecoveryStateIn,
    pub px: f64,
    pub py: f64,
    pub pz: f64,
    pub key: String,
    pub attempt_matches: bool,
    pub now: f64,
    pub last_emergency_at: Option<f64>,
}

#[napi(object)]
pub struct JsEscapeEvalOut {
    pub state: JsRecoveryStateOut,
    pub escape: bool,
}

#[napi]
pub fn bot_ai_plan_travel_escape_after_failure(input: JsEscapeEvalIn) -> JsEscapeEvalOut {
    let cur: RecoveryStateIn = input.state.into();
    let out = travel_transit_competition::escape_after_failure(
        &cur,
        input.px,
        input.py,
        input.pz,
        &input.key,
        input.attempt_matches,
        input.now,
        input.last_emergency_at,
    );
    JsEscapeEvalOut {
        state: out.state.into(),
        escape: out.escape,
    }
}

#[napi]
pub fn bot_ai_plan_travel_route_town(
    origin_town: Option<String>,
    from_x: f64,
    from_y: f64,
    to_town: Option<String>,
    to_x: f64,
    to_y: f64,
    known_town_names: Vec<String>,
) -> Option<String> {
    travel_transit_competition::route_town(
        origin_town.as_deref(),
        from_x,
        from_y,
        to_town.as_deref(),
        to_x,
        to_y,
        &known_town_names,
    )
}

#[napi(object)]
pub struct JsInteractStepOut {
    pub clear: bool,
    pub set_ready_at: Option<f64>,
    pub result: bool,
}

#[napi]
pub fn bot_ai_plan_travel_interact_step(
    ready: bool,
    existing_ready_at: Option<f64>,
    bot_id: f64,
    now: f64,
) -> JsInteractStepOut {
    let out = travel_transit_competition::interact_step(ready, existing_ready_at, bot_id, now);
    JsInteractStepOut {
        clear: out.clear,
        set_ready_at: out.set_ready_at,
        result: out.result,
    }
}

// ===========================================================================
// 3. CompanionTownTransit
// ===========================================================================

#[napi(object)]
pub struct JsCompTransitTickIn {
    pub now: f64,
    pub has_transit: bool,
    pub transit_source: String,
    pub transit_target: String,
    pub transit_retry_at: f64,
    pub has_current: bool,
    pub cur_source: String,
    pub cur_target: String,
    pub approach_ready: bool,
    pub interacted: bool,
    pub nav_status: Option<String>,
}

#[napi(object)]
pub struct JsCompTransitTickOut {
    pub action: String,
    pub handled: bool,
    pub completed: bool,
    pub status: String,
    pub retry_at: Option<f64>,
}

#[napi]
pub fn bot_ai_plan_travel_comp_transit_eval_tick(
    input: JsCompTransitTickIn,
) -> JsCompTransitTickOut {
    let out = travel_transit_competition::comp_transit_eval_tick(
        input.now,
        input.has_transit,
        &input.transit_source,
        &input.transit_target,
        input.transit_retry_at,
        input.has_current,
        &input.cur_source,
        &input.cur_target,
        input.approach_ready,
        input.interacted,
        input.nav_status.as_deref(),
    );
    JsCompTransitTickOut {
        action: out.action,
        handled: out.handled,
        completed: out.completed,
        status: out.status,
        retry_at: out.retry_at,
    }
}

// ===========================================================================
// 4. HotTownRebuff
// ===========================================================================

#[napi(object)]
pub struct JsRebuffVisitIn {
    pub eligible: bool,
    pub bx: f64,
    pub by: f64,
    pub has_guide: bool,
    pub guide_id: f64,
    pub guide_name: String,
    pub guide_x: f64,
    pub guide_y: f64,
    pub guide_in_reach: bool,
    pub inside_poly: bool,
    pub has_town: bool,
    pub town_name: String,
    pub town_x: f64,
    pub town_y: f64,
}

#[napi(object)]
pub struct JsRebuffVisitOut {
    pub valid: bool,
    pub key: String,
    pub town: Option<String>,
}

#[napi]
pub fn bot_ai_plan_travel_rebuff_eval_visit(input: JsRebuffVisitIn) -> JsRebuffVisitOut {
    let out = travel_transit_competition::rebuff_eval_visit(
        input.eligible,
        input.bx,
        input.by,
        input.has_guide,
        input.guide_id,
        &input.guide_name,
        input.guide_x,
        input.guide_y,
        input.guide_in_reach,
        input.inside_poly,
        input.has_town,
        &input.town_name,
        input.town_x,
        input.town_y,
    );
    JsRebuffVisitOut {
        valid: out.valid,
        key: out.key,
        town: out.town,
    }
}

#[napi]
pub fn bot_ai_plan_travel_rebuff_can_raise_buff_ended(
    same_actor: bool,
    follow_player: bool,
    party_companion: bool,
    has_bg_party: bool,
    buffed: bool,
    in_bag: bool,
    raised: bool,
) -> bool {
    travel_transit_competition::rebuff_can_raise_buff_ended(
        same_actor,
        follow_player,
        party_companion,
        has_bg_party,
        buffed,
        in_bag,
        raised,
    )
}

// ===========================================================================
// 5. PartyCombatState
// ===========================================================================

#[napi(object)]
pub struct JsFightingCorpseIn {
    pub hostile_ok: bool,
    pub combats: bool,
    pub state_attack: bool,
    pub dest_id: f64,
    pub corpse_id: f64,
    pub nx: f64,
    pub ny: f64,
    pub cx: f64,
    pub cy: f64,
    pub height_ok: bool,
}

#[napi]
pub fn bot_ai_plan_travel_party_combat_fighting_corpse(input: JsFightingCorpseIn) -> bool {
    travel_transit_competition::party_combat_fighting_corpse(
        input.hostile_ok,
        input.combats,
        input.state_attack,
        input.dest_id,
        input.corpse_id,
        input.nx,
        input.ny,
        input.cx,
        input.cy,
        input.height_ok,
    )
}

#[napi(object)]
pub struct JsPartyCombatActionIn {
    pub member_idx: u32,
    pub member_actor_id: f64,
    pub target_id: f64,
}

#[napi(object)]
pub struct JsPartyCombatEvalIn {
    pub pull_active: bool,
    pub puller_id: f64,
    pub pull_target_id: f64,
    pub ignore_travelling_puller: bool,
    pub ignore_leader_selection: bool,
    pub separated: bool,
    pub ignore_target_ids: Vec<f64>,
    pub has_threat: bool,
    pub threat_actor_id: f64,
    pub threat_target_id: f64,
    pub leader_target_id: f64,
    pub living_actions: Vec<JsPartyCombatActionIn>,
    pub corpse_attacker_id: Option<f64>,
}

#[napi(object)]
pub struct JsPartyCombatEvalOut {
    pub active: bool,
    pub reason: Option<String>,
    pub source: String,
    pub member_idx: u32,
}

#[napi]
pub fn bot_ai_plan_travel_party_combat_eval(
    input: JsPartyCombatEvalIn,
) -> JsPartyCombatEvalOut {
    let eval_in = PartyCombatEvalIn {
        pull_active: input.pull_active,
        puller_id: input.puller_id,
        pull_target_id: input.pull_target_id,
        ignore_travelling_puller: input.ignore_travelling_puller,
        ignore_leader_selection: input.ignore_leader_selection,
        separated: input.separated,
        ignore_target_ids: input.ignore_target_ids,
        has_threat: input.has_threat,
        threat_actor_id: input.threat_actor_id,
        threat_target_id: input.threat_target_id,
        leader_target_id: input.leader_target_id,
        living_actions: input
            .living_actions
            .into_iter()
            .map(|a| PartyCombatActionIn {
                member_idx: a.member_idx,
                member_actor_id: a.member_actor_id,
                target_id: a.target_id,
            })
            .collect(),
        corpse_attacker_id: input.corpse_attacker_id,
    };
    let out = travel_transit_competition::party_combat_eval(&eval_in);
    JsPartyCombatEvalOut {
        active: out.active,
        reason: out.reason,
        source: out.source,
        member_idx: out.member_idx,
    }
}

// ===========================================================================
// 6. BotSupplyErrand
// ===========================================================================

#[napi]
pub fn bot_ai_plan_travel_supply_owns_companion(hidden: bool, phase: String) -> bool {
    travel_transit_competition::supply_owns_companion(hidden, &phase)
}

#[napi]
pub fn bot_ai_plan_travel_supply_is_board_source(source_type: String) -> bool {
    travel_transit_competition::supply_is_board_source(&source_type)
}

#[napi(object)]
pub struct JsSupplyReqValidationOut {
    pub ok: bool,
    pub reason: Option<String>,
    pub amount: i32,
}

#[napi]
pub fn bot_ai_plan_travel_supply_validate_req(
    has_bot: bool,
    has_player: bool,
    is_companion: bool,
    follow_matches: bool,
    has_template: bool,
    amount_raw: f64,
    has_active: bool,
) -> JsSupplyReqValidationOut {
    let out = travel_transit_competition::supply_validate_req(
        has_bot,
        has_player,
        is_companion,
        follow_matches,
        has_template,
        amount_raw,
        has_active,
    );
    JsSupplyReqValidationOut {
        ok: out.ok,
        reason: out.reason,
        amount: out.amount,
    }
}

#[napi(object)]
pub struct JsSupplyOfferValidationOut {
    pub ok: bool,
    pub reason: Option<String>,
    pub cost: f64,
}

#[napi]
pub fn bot_ai_plan_travel_supply_validate_offer(
    has_offer: bool,
    stackable: bool,
    amount: i32,
    unit_price: f64,
    money: f64,
) -> JsSupplyOfferValidationOut {
    let out = travel_transit_competition::supply_validate_offer(
        has_offer,
        stackable,
        amount,
        unit_price,
        money,
    );
    JsSupplyOfferValidationOut {
        ok: out.ok,
        reason: out.reason,
        cost: out.cost,
    }
}

#[napi]
pub fn bot_ai_plan_travel_supply_resolve_town(
    offer_town: String,
    offer_x: Option<f64>,
    offer_y: Option<f64>,
    offer_z: Option<f64>,
    pathfinder_towns: Vec<JsTownSpawnPoint>,
    respawn_towns: Vec<JsTownSpawnPoint>,
) -> Option<JsTownSpawnPoint> {
    let pf: Vec<TownSpawnPoint> = pathfinder_towns
        .into_iter()
        .map(|t| TownSpawnPoint {
            name: t.name,
            loc_x: t.loc_x,
            loc_y: t.loc_y,
            loc_z: t.loc_z,
        })
        .collect();
    let rs: Vec<TownSpawnPoint> = respawn_towns
        .into_iter()
        .map(|t| TownSpawnPoint {
            name: t.name,
            loc_x: t.loc_x,
            loc_y: t.loc_y,
            loc_z: t.loc_z,
        })
        .collect();
    travel_transit_competition::supply_resolve_town(
        &offer_town,
        offer_x,
        offer_y,
        offer_z,
        &pf,
        &rs,
    )
    .map(|t| JsTownSpawnPoint {
        name: t.name,
        loc_x: t.loc_x,
        loc_y: t.loc_y,
        loc_z: t.loc_z,
    })
}

#[napi(object)]
pub struct JsSupplyReceiptOut {
    pub ok: bool,
    pub pending: bool,
    pub reason: Option<String>,
}

#[napi]
pub fn bot_ai_plan_travel_supply_eval_receipt(
    has_receipt: bool,
    pending: bool,
    outcome: String,
    has_item: bool,
) -> JsSupplyReceiptOut {
    let out = travel_transit_competition::supply_eval_receipt(
        has_receipt,
        pending,
        &outcome,
        has_item,
    );
    JsSupplyReceiptOut {
        ok: out.ok,
        pending: out.pending,
        reason: out.reason,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_plan_travel_supply_match_board_offer(
    offer_rec: f64,
    offer_line: f64,
    offer_count: f64,
    offer_price: f64,
    err_rec: f64,
    err_line: f64,
    err_amount: f64,
    err_price: f64,
) -> bool {
    travel_transit_competition::supply_match_board_offer(
        offer_rec,
        offer_line,
        offer_count,
        offer_price,
        err_rec,
        err_line,
        err_amount,
        err_price,
    )
}

#[napi(object)]
pub struct JsSupplyStepOut {
    pub ok: bool,
    pub is_board: bool,
    pub reason: Option<String>,
    pub telemetry_status: String,
}

#[napi]
pub fn bot_ai_plan_travel_supply_eval_purchase_step(
    bot_can_buy: bool,
    source_type: String,
    board_offer_found: bool,
    fixed_line_found: bool,
    fixed_line_price: f64,
    unit_price: f64,
    authored_found: bool,
) -> JsSupplyStepOut {
    let out = travel_transit_competition::supply_eval_purchase_step(
        bot_can_buy,
        &source_type,
        board_offer_found,
        fixed_line_found,
        fixed_line_price,
        unit_price,
        authored_found,
    );
    JsSupplyStepOut {
        ok: out.ok,
        is_board: out.is_board,
        reason: out.reason,
        telemetry_status: out.telemetry_status,
    }
}

#[napi]
pub fn bot_ai_plan_travel_supply_eval_purchase_outcome(
    qty: f64,
    req_amount: f64,
    has_item: bool,
) -> JsSupplyStepOut {
    let out = travel_transit_competition::supply_eval_purchase_outcome(qty, req_amount, has_item);
    JsSupplyStepOut {
        ok: out.ok,
        is_board: out.is_board,
        reason: out.reason,
        telemetry_status: out.telemetry_status,
    }
}

#[napi]
pub fn bot_ai_plan_travel_supply_classify_error(message: String) -> String {
    travel_transit_competition::supply_classify_error(&message)
}

// ===========================================================================
// 7. CompanionEquipmentShopping
// ===========================================================================

#[napi(object)]
pub struct JsShopAutoLeafIn {
    pub decided: bool,
    pub activity: String,
    pub item_id: f64,
    pub leaf_town: Option<String>,
    pub town_name: String,
    pub slot: f64,
    pub excluded_slots: Vec<f64>,
    pub remaining: f64,
    pub ratio: f64,
    pub weapon_bridge: bool,
    pub has_weapon: bool,
    pub leaf_unit_price: f64,
    pub worth: Option<f64>,
    pub payable_money: f64,
}

#[napi(object)]
pub struct JsShopAutoLeafOut {
    pub mode: String,
    pub self_id: f64,
    pub amount: f64,
    pub bridge: bool,
    pub has_ratio: bool,
    pub budget: f64,
}

#[napi]
pub fn bot_ai_plan_travel_shop_eval_auto_leaf(input: JsShopAutoLeafIn) -> JsShopAutoLeafOut {
    let out = travel_transit_competition::shop_eval_auto_leaf(
        input.decided,
        &input.activity,
        input.item_id,
        input.leaf_town.as_deref(),
        &input.town_name,
        input.slot,
        &input.excluded_slots,
        input.remaining,
        input.ratio,
        input.weapon_bridge,
        input.has_weapon,
        input.leaf_unit_price,
        input.worth,
        input.payable_money,
    );
    JsShopAutoLeafOut {
        mode: out.mode,
        self_id: out.self_id,
        amount: out.amount,
        bridge: out.bridge,
        has_ratio: out.has_ratio,
        budget: out.budget,
    }
}

#[napi]
pub fn bot_ai_plan_travel_shop_accept_hot_offer(
    row_count: f64,
    amount: f64,
    row_source_type: String,
    is_live_player_store: bool,
    leaf_source_type: Option<String>,
) -> bool {
    travel_transit_competition::shop_accept_hot_offer(
        row_count,
        amount,
        &row_source_type,
        is_live_player_store,
        leaf_source_type.as_deref(),
    )
}

#[napi]
pub fn bot_ai_plan_travel_shop_can_reuse_prev(
    strategy: String,
    self_id: f64,
    slot: f64,
    excluded_slots: Vec<f64>,
    owned_amount: f64,
    pending_amount: f64,
    has_offers: bool,
) -> bool {
    travel_transit_competition::shop_can_reuse_prev(
        &strategy,
        self_id,
        slot,
        &excluded_slots,
        owned_amount,
        pending_amount,
        has_offers,
    )
}

#[napi(object)]
pub struct JsAltNpcCandidate {
    pub source_id: f64,
    pub available: bool,
    pub price: f64,
    pub loc_x: f64,
    pub loc_y: f64,
}

#[napi]
pub fn bot_ai_plan_travel_shop_pick_alt_npc(
    bot_x: f64,
    bot_y: f64,
    budget: f64,
    failed_ids: Vec<f64>,
    candidates: Vec<JsAltNpcCandidate>,
) -> Option<u32> {
    let list: Vec<AltNpcCandidate> = candidates
        .into_iter()
        .map(|c| AltNpcCandidate {
            source_id: c.source_id,
            available: c.available,
            price: c.price,
            loc_x: c.loc_x,
            loc_y: c.loc_y,
        })
        .collect();
    travel_transit_competition::shop_pick_alt_npc(bot_x, bot_y, budget, &failed_ids, &list)
}

// ===========================================================================
// 8. HotResourceCompetition
// ===========================================================================

#[napi(object)]
pub struct JsCompSideIn {
    pub autonomous: bool,
    pub has_bg_party_id: bool,
    pub party_id: Option<String>,
    pub party_status: String,
    pub party_member_count: u32,
    pub party_leader_id: f64,
    pub party_updated_at: f64,
    pub has_cold_party: bool,
    pub member_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsCompSideOut {
    pub valid: bool,
    pub owner_idx: u32,
    pub signature: String,
}

#[napi]
pub fn bot_ai_plan_travel_comp_validate_side(input: JsCompSideIn) -> JsCompSideOut {
    let out = travel_transit_competition::comp_validate_side(
        input.autonomous,
        input.has_bg_party_id,
        input.party_id.as_deref(),
        &input.party_status,
        input.party_member_count,
        input.party_leader_id,
        input.party_updated_at,
        input.has_cold_party,
        &input.member_ids,
    );
    JsCompSideOut {
        valid: out.valid,
        owner_idx: out.owner_idx,
        signature: out.signature,
    }
}

#[napi(object)]
pub struct JsCompAvailableIn {
    pub autonomous: bool,
    pub ai_active: bool,
    pub staging: bool,
    pub hunting: bool,
    pub alive: bool,
    pub hp_pos: bool,
    pub no_busy_flags: bool,
    pub no_threats: bool,
    pub not_arena: bool,
    pub can_basic: bool,
}

#[napi]
pub fn bot_ai_plan_travel_comp_eval_available(input: JsCompAvailableIn) -> bool {
    travel_transit_competition::comp_eval_available(
        input.autonomous,
        input.ai_active,
        input.staging,
        input.hunting,
        input.alive,
        input.hp_pos,
        input.no_busy_flags,
        input.no_threats,
        input.not_arena,
        input.can_basic,
    )
}

#[napi(object)]
pub struct JsCompTickIn {
    pub now: f64,
    pub has_cmd: bool,
    pub has_commit: bool,
    pub incoming_self: bool,
    pub cmd_until: f64,
    pub sig_matches: bool,
    pub incoming_unit: bool,
    pub all_available: bool,
    pub has_dest: bool,
    pub casts: bool,
    pub hits: bool,
    pub pending_path: bool,
    pub towards: bool,
    pub dist_to: f64,
    pub next_move_at: f64,
}

#[napi(object)]
pub struct JsCompTickOut {
    pub action: String,
    pub result: bool,
    pub next_move_at: f64,
}

#[napi]
pub fn bot_ai_plan_travel_comp_eval_tick(input: JsCompTickIn) -> JsCompTickOut {
    let out = travel_transit_competition::comp_eval_tick(
        input.now,
        input.has_cmd,
        input.has_commit,
        input.incoming_self,
        input.cmd_until,
        input.sig_matches,
        input.incoming_unit,
        input.all_available,
        input.has_dest,
        input.casts,
        input.hits,
        input.pending_path,
        input.towards,
        input.dist_to,
        input.next_move_at,
    );
    JsCompTickOut {
        action: out.action,
        result: out.result,
        next_move_at: out.next_move_at,
    }
}

#[napi(object)]
pub struct JsCompBlockedIn {
    pub autonomous: bool,
    pub decision_matches: bool,
    pub decision_action: String,
    pub decision_until: f64,
    pub claimant_matches: bool,
    pub has_avoid: bool,
    pub avoid_until: f64,
    pub mob_x: f64,
    pub mob_y: f64,
    pub mob_z: f64,
    pub avoid_x: f64,
    pub avoid_y: f64,
    pub avoid_z: f64,
    pub now: f64,
}

#[napi(object)]
pub struct JsCompBlockedOut {
    pub blocked: bool,
    pub clear_avoid: bool,
}

#[napi]
pub fn bot_ai_plan_travel_comp_blocked_target(input: JsCompBlockedIn) -> JsCompBlockedOut {
    let (blocked, clear_avoid) = travel_transit_competition::comp_blocked_target(
        input.autonomous,
        input.decision_matches,
        &input.decision_action,
        input.decision_until,
        input.claimant_matches,
        input.has_avoid,
        input.avoid_until,
        input.mob_x,
        input.mob_y,
        input.mob_z,
        input.avoid_x,
        input.avoid_y,
        input.avoid_z,
        input.now,
    );
    JsCompBlockedOut {
        blocked,
        clear_avoid,
    }
}

#[napi(object)]
pub struct JsCompOutcomeOut {
    pub executed: String,
    pub is_yield: bool,
    pub is_avoid: bool,
}

#[napi]
pub fn bot_ai_plan_travel_comp_resolve_action(
    outcome_action: String,
    avoid_plans_ok: bool,
) -> JsCompOutcomeOut {
    let (executed, is_yield, is_avoid) =
        travel_transit_competition::comp_resolve_action(&outcome_action, avoid_plans_ok);
    JsCompOutcomeOut {
        executed: executed.to_string(),
        is_yield,
        is_avoid,
    }
}

// ===========================================================================
// 9. PartyCombatLootPolicy
// ===========================================================================

#[napi(object)]
pub struct JsLootHazardIn {
    pub state_attack: bool,
    pub is_raid: bool,
    pub has_tank: bool,
    pub tank_alive: bool,
    pub tank_x: f64,
    pub tank_y: f64,
    pub npc_x: f64,
    pub npc_y: f64,
    pub tank_range: Option<f64>,
    pub attack_range: Option<f64>,
    pub skill_reaches: Vec<f64>,
    pub fallback: f64,
}

#[napi]
pub fn bot_ai_plan_travel_loot_hazard_clearance(input: JsLootHazardIn) -> f64 {
    travel_transit_competition::loot_hazard_clearance(
        input.state_attack,
        input.is_raid,
        input.has_tank,
        input.tank_alive,
        input.tank_x,
        input.tank_y,
        input.npc_x,
        input.npc_y,
        input.tank_range,
        input.attack_range,
        &input.skill_reaches,
        input.fallback,
    )
}

#[napi(object)]
pub struct JsLootNpcIn {
    pub x: f64,
    pub y: f64,
    pub clearance: f64,
}

#[napi(object)]
pub struct JsLootGeometryIn {
    pub from_x: f64,
    pub from_y: f64,
    pub from_z: f64,
    pub to_x: f64,
    pub to_y: f64,
    pub to_z: f64,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub bot_stay: bool,
    pub npcs: Vec<JsLootNpcIn>,
}

#[napi]
pub fn bot_ai_plan_travel_loot_check_geometry(input: JsLootGeometryIn) -> bool {
    let npcs: Vec<LootNpcIn> = input
        .npcs
        .into_iter()
        .map(|n| LootNpcIn {
            x: n.x,
            y: n.y,
            clearance: n.clearance,
        })
        .collect();
    travel_transit_competition::loot_check_geometry(
        input.from_x,
        input.from_y,
        input.from_z,
        input.to_x,
        input.to_y,
        input.to_z,
        input.anchor_x,
        input.anchor_y,
        input.bot_stay,
        &npcs,
    )
}

// ===========================================================================
// 10. BotMobCompetition
// ===========================================================================

#[napi(object)]
pub struct JsMobCompEvalIn {
    pub mob_valid: bool,
    pub attacker_valid: bool,
    pub has_claim: bool,
    pub claim_valid: bool,
    pub same_owner: bool,
    pub owner_bot_eligible: bool,
    pub memory_done: bool,
    pub considered: bool,
    pub revenge_eligible: bool,
    pub cooldown_ready: bool,
    pub assertiveness: f64,
    pub rival_name: String,
}

#[napi(object)]
pub struct JsMobCompEvalOut {
    pub status: String,
    pub need_memory_event: bool,
    pub consider_revenge: bool,
    pub assertive: bool,
    pub clean_name: String,
}

#[napi]
pub fn bot_ai_plan_travel_mob_comp_eval_step(input: JsMobCompEvalIn) -> JsMobCompEvalOut {
    let out = travel_transit_competition::mob_comp_eval_step(
        input.mob_valid,
        input.attacker_valid,
        input.has_claim,
        input.claim_valid,
        input.same_owner,
        input.owner_bot_eligible,
        input.memory_done,
        input.considered,
        input.revenge_eligible,
        input.cooldown_ready,
        input.assertiveness,
        &input.rival_name,
    );
    JsMobCompEvalOut {
        status: out.status,
        need_memory_event: out.need_memory_event,
        consider_revenge: out.consider_revenge,
        assertive: out.assertive,
        clean_name: out.clean_name,
    }
}

// ===========================================================================
// 11. PartyArcherCombatPolicy
// ===========================================================================

#[napi(object)]
pub struct JsArcherThreatNpcIn {
    pub npc_id: f64,
    pub victim_vulnerable: bool,
    pub dist_to_victim: f64,
}

#[napi]
pub fn bot_ai_plan_travel_archer_conserve_skills_eval(
    pvp: bool,
    role: String,
    has_leader: bool,
    any_member_low_hp: bool,
    threats: Vec<JsArcherThreatNpcIn>,
) -> bool {
    let list: Vec<ArcherThreatNpcIn> = threats
        .into_iter()
        .map(|t| ArcherThreatNpcIn {
            npc_id: t.npc_id,
            victim_vulnerable: t.victim_vulnerable,
            dist_to_victim: t.dist_to_victim,
        })
        .collect();
    travel_transit_competition::archer_conserve_skills_eval(
        pvp,
        &role,
        has_leader,
        any_member_low_hp,
        &list,
    )
}
