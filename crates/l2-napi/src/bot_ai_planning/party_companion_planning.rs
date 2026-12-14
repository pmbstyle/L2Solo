//! Worker-safe Node-API bindings for
//! `l2_bot_ai_planning_core::party_companion_planning`.

use l2_bot_ai_planning_core::party_companion_planning::{
    self, AvailableLootItemInput, CanAttachRosterInput, EvalPickupStepInput, ExistingGroupInput,
    HoldCandidate, LootMemberInput, LootPickerCandidate, MemberSpecialOpInput, NormalizedPreset,
    PartySettings, PartySettingsPatch, PickupAttentionInput, PresetAdditionalGroup, PresetMember,
    RawPresetAdditionalGroup, RawPresetInput, RawPresetMember, RegroupCandidate, ResolveLootInput,
    RestorationGroupInput, RosterMemberCheck, TakeoverPrecheckInput, TakeoverRecordInput,
    UnavailablePresetMember,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. PartyCompanionService N-API bindings
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPartySettings {
    pub distribution: f64,
    pub movement_mode: String,
    pub combat_mode: String,
    pub pull_mode: String,
    pub puller_id: Option<f64>,
    pub loot_pickup_enabled: bool,
    pub item_last_loot_index: f64,
}

#[napi(object)]
pub struct JsPartySettingsPatch {
    pub distribution: Option<f64>,
    pub movement_mode: Option<String>,
    pub combat_mode: Option<String>,
    pub pull_mode: Option<String>,
    pub has_puller_id: bool,
    pub puller_id: Option<f64>,
    pub loot_pickup_enabled: Option<bool>,
    pub item_last_loot_index: Option<f64>,
}

#[napi(object)]
pub struct JsPartyConstants {
    pub default_party_distribution: f64,
    pub party_loot_radius: f64,
    pub party_ground_loot_leash_radius: f64,
    pub ground_loot_scan_interval_ms: f64,
    pub max_party_members: u32,
    pub max_companions: u32,
    pub party_position_update_distance: f64,
    pub party_member_update_interval_ms: f64,
    pub default_regroup_radius: i32,
    pub min_regroup_radius: i32,
    pub max_regroup_radius: i32,
    pub regroup_ttl_ms: f64,
    pub default_settings: JsPartySettings,
}

fn to_js_settings(s: PartySettings) -> JsPartySettings {
    JsPartySettings {
        distribution: s.distribution,
        movement_mode: s.movement_mode,
        combat_mode: s.combat_mode,
        pull_mode: s.pull_mode,
        puller_id: s.puller_id,
        loot_pickup_enabled: s.loot_pickup_enabled,
        item_last_loot_index: s.item_last_loot_index,
    }
}

fn from_js_settings(s: JsPartySettings) -> PartySettings {
    PartySettings {
        distribution: s.distribution,
        movement_mode: s.movement_mode,
        combat_mode: s.combat_mode,
        pull_mode: s.pull_mode,
        puller_id: s.puller_id,
        loot_pickup_enabled: s.loot_pickup_enabled,
        item_last_loot_index: s.item_last_loot_index,
    }
}

#[napi]
pub fn bot_ai_plan_party_constants() -> JsPartyConstants {
    JsPartyConstants {
        default_party_distribution: party_companion_planning::DEFAULT_PARTY_DISTRIBUTION,
        party_loot_radius: party_companion_planning::PARTY_LOOT_RADIUS,
        party_ground_loot_leash_radius: party_companion_planning::PARTY_GROUND_LOOT_LEASH_RADIUS,
        ground_loot_scan_interval_ms: party_companion_planning::GROUND_LOOT_SCAN_INTERVAL_MS,
        max_party_members: party_companion_planning::MAX_PARTY_MEMBERS as u32,
        max_companions: party_companion_planning::MAX_COMPANIONS as u32,
        party_position_update_distance: party_companion_planning::PARTY_POSITION_UPDATE_DISTANCE,
        party_member_update_interval_ms: party_companion_planning::PARTY_MEMBER_UPDATE_INTERVAL_MS,
        default_regroup_radius: party_companion_planning::DEFAULT_REGROUP_RADIUS,
        min_regroup_radius: party_companion_planning::MIN_REGROUP_RADIUS,
        max_regroup_radius: party_companion_planning::MAX_REGROUP_RADIUS,
        regroup_ttl_ms: party_companion_planning::REGROUP_TTL_MS,
        default_settings: to_js_settings(PartySettings::default()),
    }
}

#[napi]
pub fn bot_ai_plan_party_normalize_distribution(distribution: Option<f64>) -> f64 {
    party_companion_planning::normalize_distribution(distribution)
}

#[napi]
pub fn bot_ai_plan_party_apply_settings_patch(
    current: JsPartySettings,
    patch: JsPartySettingsPatch,
) -> JsPartySettings {
    let next = party_companion_planning::apply_settings_patch(
        &from_js_settings(current),
        &PartySettingsPatch {
            distribution: patch.distribution,
            movement_mode: patch.movement_mode,
            combat_mode: patch.combat_mode,
            pull_mode: patch.pull_mode,
            has_puller_id: patch.has_puller_id,
            puller_id: patch.puller_id,
            loot_pickup_enabled: patch.loot_pickup_enabled,
            item_last_loot_index: patch.item_last_loot_index,
        },
    );
    to_js_settings(next)
}

#[napi]
pub fn bot_ai_plan_party_should_clear_puller(
    pull_mode: String,
    puller_id: Option<f64>,
    companion_id: Option<f64>,
) -> bool {
    party_companion_planning::should_clear_puller_on_detach(&pull_mode, puller_id, companion_id)
}

#[napi]
pub fn bot_ai_plan_party_has_capacity(
    is_active_companion: bool,
    has_reservation: bool,
    is_command_party: bool,
    existing_count: u32,
    reservation_count: u32,
) -> bool {
    party_companion_planning::has_capacity(
        is_active_companion,
        has_reservation,
        is_command_party,
        existing_count,
        reservation_count,
    )
}

#[napi(object)]
pub struct JsRosterMemberCheck {
    pub has_actor: bool,
    pub online: bool,
    pub dead: bool,
    pub can_join_trade: bool,
    pub already_attached: bool,
    pub hot_competition_commit: bool,
    pub hot_background_party_id: Option<String>,
}

#[napi(object)]
pub struct JsCanAttachRosterInput {
    pub leader_has_actor: bool,
    pub leader_online: bool,
    pub leader_dead: bool,
    pub existing_member_count: u32,
    pub reservation_count: u32,
    pub has_duplicate_member: bool,
    pub expected_background_party_id: Option<String>,
    pub members: Vec<JsRosterMemberCheck>,
}

#[napi(object)]
pub struct JsValidationOutcome {
    pub ok: bool,
    pub reason: String,
}

#[napi]
pub fn bot_ai_plan_party_can_attach_roster(
    input: JsCanAttachRosterInput,
) -> JsValidationOutcome {
    let out = party_companion_planning::can_attach_roster(&CanAttachRosterInput {
        leader_has_actor: input.leader_has_actor,
        leader_online: input.leader_online,
        leader_dead: input.leader_dead,
        existing_member_count: input.existing_member_count,
        reservation_count: input.reservation_count,
        has_duplicate_member: input.has_duplicate_member,
        expected_background_party_id: input.expected_background_party_id,
        members: input
            .members
            .into_iter()
            .map(|m| RosterMemberCheck {
                has_actor: m.has_actor,
                online: m.online,
                dead: m.dead,
                can_join_trade: m.can_join_trade,
                already_attached: m.already_attached,
                hot_competition_commit: m.hot_competition_commit,
                hot_background_party_id: m.hot_background_party_id,
            })
            .collect(),
    });
    JsValidationOutcome {
        ok: out.ok,
        reason: out.reason,
    }
}

#[napi(object)]
pub struct JsMemberUpdateDecision {
    pub should_send: bool,
    pub next_last_update_at: Option<f64>,
    pub next_last_dead: Option<bool>,
}

#[napi]
pub fn bot_ai_plan_party_should_update_member(
    force: bool,
    last_dead: Option<bool>,
    dead: bool,
    last_update_at: Option<f64>,
    now: f64,
) -> JsMemberUpdateDecision {
    let d = party_companion_planning::should_update_member(
        force,
        last_dead,
        dead,
        last_update_at,
        now,
    );
    JsMemberUpdateDecision {
        should_send: d.should_send,
        next_last_update_at: d.next_last_update_at,
        next_last_dead: d.next_last_dead,
    }
}

#[napi]
pub fn bot_ai_plan_party_position_changed(
    prev_x: Option<f64>,
    prev_y: Option<f64>,
    prev_z: Option<f64>,
    next_x: f64,
    next_y: f64,
    next_z: f64,
) -> bool {
    party_companion_planning::position_changed(prev_x, prev_y, prev_z, next_x, next_y, next_z)
}

#[napi(object)]
pub struct JsFormationSlotResult {
    pub index: u32,
    pub role: String,
    pub loc_x: f64,
    pub loc_y: f64,
}

#[napi]
pub fn bot_ai_plan_party_role_formation_slot(
    member_actor_ids: Vec<f64>,
    member_roles: Vec<String>,
    target_idx: Option<u32>,
    distinct: bool,
) -> JsFormationSlotResult {
    let res = party_companion_planning::role_formation_slot(
        &member_actor_ids,
        &member_roles,
        target_idx.map(|i| i as usize),
        distinct,
    );
    JsFormationSlotResult {
        index: res.index,
        role: res.role,
        loc_x: res.loc_x,
        loc_y: res.loc_y,
    }
}

#[napi(object)]
pub struct JsPoint3d {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi]
pub fn bot_ai_plan_party_formation_position(
    center_x: f64,
    center_y: f64,
    center_z: f64,
    offset_x: f64,
    offset_y: f64,
    head: f64,
    scale: f64,
) -> JsPoint3d {
    let p = party_companion_planning::formation_position(
        center_x, center_y, center_z, offset_x, offset_y, head, scale,
    );
    JsPoint3d {
        loc_x: p.loc_x,
        loc_y: p.loc_y,
        loc_z: p.loc_z,
    }
}

#[napi(object)]
pub struct JsFormationTargetResult {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub slot: u32,
    pub regroup: bool,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_plan_party_formation_target(
    leader_x: f64,
    leader_y: f64,
    leader_z: f64,
    leader_head: f64,
    member_actor_ids: Vec<f64>,
    member_roles: Vec<String>,
    target_idx: Option<u32>,
    regroup_active: bool,
    regroup_radius: f64,
    regroup_member_count: u32,
) -> JsFormationTargetResult {
    let res = party_companion_planning::formation_target(
        leader_x,
        leader_y,
        leader_z,
        leader_head,
        &member_actor_ids,
        &member_roles,
        target_idx.map(|i| i as usize),
        regroup_active,
        regroup_radius,
        regroup_member_count,
    );
    JsFormationTargetResult {
        loc_x: res.loc_x,
        loc_y: res.loc_y,
        loc_z: res.loc_z,
        slot: res.slot,
        regroup: res.regroup,
    }
}

#[napi(object)]
pub struct JsRegroupEvalResult {
    pub active: bool,
    pub expired: bool,
    pub completed: bool,
}

#[napi]
pub fn bot_ai_plan_party_eval_regroup(
    has_directive: bool,
    directive_active: bool,
    expires_at: f64,
    now: f64,
    member_distances: Vec<Option<f64>>,
) -> JsRegroupEvalResult {
    let res = party_companion_planning::eval_regroup(
        has_directive,
        directive_active,
        expires_at,
        now,
        &member_distances,
    );
    JsRegroupEvalResult {
        active: res.active,
        expired: res.expired,
        completed: res.completed,
    }
}

#[napi(object)]
pub struct JsRegroupCandidate {
    pub actor_id: f64,
    pub owns_supply_errand: bool,
    pub is_merchant: bool,
    pub returns_by_itself: bool,
}

#[napi(object)]
pub struct JsRegroupPlanResult {
    pub ok: bool,
    pub reason: Option<String>,
    pub radius: i32,
    pub member_ids: Vec<f64>,
    pub affected_indices: Vec<u32>,
    pub deferred: u32,
    pub started_at: f64,
    pub expires_at: f64,
    pub requested_by: Option<f64>,
}

#[napi]
pub fn bot_ai_plan_party_plan_regroup(
    has_leader: bool,
    leader_id: Option<f64>,
    now: f64,
    requested_radius: Option<f64>,
    requested_by: Option<f64>,
    candidates: Vec<JsRegroupCandidate>,
) -> JsRegroupPlanResult {
    let core_cands: Vec<RegroupCandidate> = candidates
        .into_iter()
        .map(|c| RegroupCandidate {
            actor_id: c.actor_id,
            owns_supply_errand: c.owns_supply_errand,
            is_merchant: c.is_merchant,
            returns_by_itself: c.returns_by_itself,
        })
        .collect();
    let res = party_companion_planning::plan_regroup(
        has_leader,
        leader_id,
        now,
        requested_radius,
        requested_by,
        &core_cands,
    );
    JsRegroupPlanResult {
        ok: res.ok,
        reason: res.reason,
        radius: res.radius,
        member_ids: res.member_ids,
        affected_indices: res.affected_indices,
        deferred: res.deferred,
        started_at: res.started_at,
        expires_at: res.expires_at,
        requested_by: res.requested_by,
    }
}

#[napi(object)]
pub struct JsHoldCandidate {
    pub plan: String,
    pub owns_supply_errand: bool,
}

#[napi(object)]
pub struct JsHoldPlanResult {
    pub ok: bool,
    pub reason: Option<String>,
    pub affected_indices: Vec<u32>,
}

#[napi]
pub fn bot_ai_plan_party_plan_hold(
    has_leader: bool,
    candidates: Vec<JsHoldCandidate>,
) -> JsHoldPlanResult {
    let core_cands: Vec<HoldCandidate> = candidates
        .into_iter()
        .map(|c| HoldCandidate {
            plan: c.plan,
            owns_supply_errand: c.owns_supply_errand,
        })
        .collect();
    let res = party_companion_planning::plan_hold(has_leader, &core_cands);
    JsHoldPlanResult {
        ok: res.ok,
        reason: res.reason,
        affected_indices: res.affected_indices,
    }
}

#[napi]
pub fn bot_ai_plan_party_next_turn_index(
    last_index: f64,
    can_receive: Vec<bool>,
) -> Option<u32> {
    party_companion_planning::next_turn_index(last_index, &can_receive).map(|i| i as u32)
}

#[napi]
pub fn bot_ai_plan_party_adena_allocations(total_amount: f64, member_count: u32) -> Vec<f64> {
    party_companion_planning::adena_allocations(total_amount, member_count as usize)
}

#[napi(object)]
pub struct JsLootMemberInput {
    pub actor_id: f64,
    pub can_receive: bool,
    pub usefulness: f64,
}

#[napi(object)]
pub struct JsResolveLootInput {
    pub self_id: f64,
    pub spoil: bool,
    pub looter_in_members: bool,
    pub distribution: f64,
    pub item_last_loot_index: f64,
    pub rand_unit: f64,
    pub has_agreement: bool,
    pub agreement_mode: Option<String>,
    pub agreement_spoil: Option<String>,
    pub help_funded: bool,
    pub help_item_id: Option<f64>,
    pub help_payer_id: Option<f64>,
    pub members: Vec<JsLootMemberInput>,
}

#[napi(object)]
pub struct JsResolveLootResult {
    pub target: String,
    pub member_index: Option<u32>,
    pub next_last_loot_index: Option<i32>,
}

#[napi]
pub fn bot_ai_plan_party_resolve_loot(input: JsResolveLootInput) -> JsResolveLootResult {
    let res = party_companion_planning::resolve_loot(&ResolveLootInput {
        self_id: input.self_id,
        spoil: input.spoil,
        looter_in_members: input.looter_in_members,
        distribution: input.distribution,
        item_last_loot_index: input.item_last_loot_index,
        rand_unit: input.rand_unit,
        has_agreement: input.has_agreement,
        agreement_mode: input.agreement_mode,
        agreement_spoil: input.agreement_spoil,
        help_funded: input.help_funded,
        help_item_id: input.help_item_id,
        help_payer_id: input.help_payer_id,
        members: input
            .members
            .into_iter()
            .map(|m| LootMemberInput {
                actor_id: m.actor_id,
                can_receive: m.can_receive,
                usefulness: m.usefulness,
            })
            .collect(),
    });
    JsResolveLootResult {
        target: res.target,
        member_index: res.member_index,
        next_last_loot_index: res.next_last_loot_index,
    }
}

#[napi(object)]
pub struct JsAvailableLootItemInput {
    pub id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub queued: bool,
    pub refused_for_current_bags: bool,
}

#[napi(object)]
pub struct JsPoint2d {
    pub loc_x: f64,
    pub loc_y: f64,
}

#[napi]
pub fn bot_ai_plan_party_select_available_loot(
    leader_x: f64,
    leader_y: f64,
    members_xy: Vec<JsPoint2d>,
    items: Vec<JsAvailableLootItemInput>,
) -> Vec<u32> {
    let mxy: Vec<(f64, f64)> = members_xy.into_iter().map(|p| (p.loc_x, p.loc_y)).collect();
    let core_items: Vec<AvailableLootItemInput> = items
        .into_iter()
        .map(|it| AvailableLootItemInput {
            id: it.id,
            loc_x: it.loc_x,
            loc_y: it.loc_y,
            queued: it.queued,
            refused_for_current_bags: it.refused_for_current_bags,
        })
        .collect();
    party_companion_planning::select_available_loot(leader_x, leader_y, &mxy, &core_items)
}

#[napi(object)]
pub struct JsLootPickerCandidate {
    pub actor_id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub eligible: bool,
    pub combat_allowed: bool,
}

#[napi(object)]
pub struct JsRankedLootPickers {
    pub combat_indices: Vec<u32>,
    pub all_indices: Vec<u32>,
}

#[napi]
pub fn bot_ai_plan_party_rank_ground_loot_pickers(
    item_x: f64,
    item_y: f64,
    in_combat: bool,
    candidates: Vec<JsLootPickerCandidate>,
) -> JsRankedLootPickers {
    let core_cands: Vec<LootPickerCandidate> = candidates
        .into_iter()
        .map(|c| LootPickerCandidate {
            actor_id: c.actor_id,
            loc_x: c.loc_x,
            loc_y: c.loc_y,
            eligible: c.eligible,
            combat_allowed: c.combat_allowed,
        })
        .collect();
    let res =
        party_companion_planning::rank_ground_loot_pickers(item_x, item_y, in_combat, &core_cands);
    JsRankedLootPickers {
        combat_indices: res.combat_indices,
        all_indices: res.all_indices,
    }
}

#[napi(object)]
pub struct JsPickupAttentionInput {
    pub pvp_defense: bool,
    pub actor_dead: bool,
    pub actor_casts: bool,
    pub pending_support_approach: bool,
    pub pending_support_cast_expires_at: f64,
    pub now: f64,
    pub any_member_dead: bool,
    pub plan: String,
    pub actor_id: f64,
    pub pull_phase: String,
    pub puller_id: f64,
    pub party_combat_active: bool,
    pub camp_threat: bool,
    pub can_loot_during_combat: bool,
}

#[napi]
pub fn bot_ai_plan_party_pickup_needs_attention(input: JsPickupAttentionInput) -> bool {
    party_companion_planning::pickup_needs_attention(&PickupAttentionInput {
        pvp_defense: input.pvp_defense,
        actor_dead: input.actor_dead,
        actor_casts: input.actor_casts,
        pending_support_approach: input.pending_support_approach,
        pending_support_cast_expires_at: input.pending_support_cast_expires_at,
        now: input.now,
        any_member_dead: input.any_member_dead,
        plan: input.plan,
        actor_id: input.actor_id,
        pull_phase: input.pull_phase,
        puller_id: input.puller_id,
        party_combat_active: input.party_combat_active,
        camp_threat: input.camp_threat,
        can_loot_during_combat: input.can_loot_during_combat,
    })
}

#[napi(object)]
pub struct JsEvalPickupStepInput {
    pub can_pickup_loot: bool,
    pub has_active_cleanup_state: bool,
    pub has_picker: bool,
    pub queue_len: u32,
    pub in_progress: bool,
    pub running: bool,
    pub actor_hits: bool,
    pub actor_casts: bool,
    pub actor_pickin_up: bool,
    pub actor_seated: bool,
    pub pending_support_cast_expires_at: f64,
    pub now: f64,
    pub party_needs_attention: bool,
    pub invalid_pickup: bool,
    pub any_member_dead: bool,
    pub plan: String,
    pub actor_id: f64,
    pub pull_phase: String,
    pub puller_id: f64,
    pub item_valid_and_reachable: bool,
    pub in_combat: bool,
}

#[napi(object)]
pub struct JsEvalPickupStepResult {
    pub action: String,
    pub release_in_progress: bool,
    pub abort_automation: bool,
    pub drop_head: bool,
    pub set_combat_role: bool,
    pub stand_up: bool,
}

#[napi]
pub fn bot_ai_plan_party_eval_pickup_step(
    input: JsEvalPickupStepInput,
) -> JsEvalPickupStepResult {
    let res = party_companion_planning::eval_pickup_step(&EvalPickupStepInput {
        can_pickup_loot: input.can_pickup_loot,
        has_active_cleanup_state: input.has_active_cleanup_state,
        has_picker: input.has_picker,
        queue_len: input.queue_len,
        in_progress: input.in_progress,
        running: input.running,
        actor_hits: input.actor_hits,
        actor_casts: input.actor_casts,
        actor_pickin_up: input.actor_pickin_up,
        actor_seated: input.actor_seated,
        pending_support_cast_expires_at: input.pending_support_cast_expires_at,
        now: input.now,
        party_needs_attention: input.party_needs_attention,
        invalid_pickup: input.invalid_pickup,
        any_member_dead: input.any_member_dead,
        plan: input.plan,
        actor_id: input.actor_id,
        pull_phase: input.pull_phase,
        puller_id: input.puller_id,
        item_valid_and_reachable: input.item_valid_and_reachable,
        in_combat: input.in_combat,
    });
    JsEvalPickupStepResult {
        action: res.action,
        release_in_progress: res.release_in_progress,
        abort_automation: res.abort_automation,
        drop_head: res.drop_head,
        set_combat_role: res.set_combat_role,
        stand_up: res.stand_up,
    }
}

// ---------------------------------------------------------------------------
// 2. PlayerPartyTakeover N-API bindings
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_ai_plan_party_takeover_is_join_request(text: String) -> bool {
    party_companion_planning::is_join_request(&text)
}

#[napi]
pub fn bot_ai_plan_party_takeover_rejection_reply(reason: String) -> String {
    party_companion_planning::takeover_rejection_reply(&reason).to_string()
}

#[napi]
pub fn bot_ai_plan_party_takeover_active_competition(
    has_wait: bool,
    wait_until: Option<f64>,
    now: f64,
) -> bool {
    party_companion_planning::is_active_competition(has_wait, wait_until, now)
}

#[napi(object)]
pub struct JsTakeoverMemberState {
    pub valid: bool,
    pub character_id: f64,
    pub party_id: Option<String>,
    pub hp: f64,
    pub travel: bool,
    pub pvp_encounter: bool,
    pub has_competition_wait: bool,
    pub competition_wait_until: Option<f64>,
    pub supply_errand: bool,
    pub warehouse_workflow: bool,
    pub craft_shop: bool,
    pub activity: Option<String>,
}

#[napi(object)]
pub struct JsTakeoverPrecheckInput {
    pub now: f64,
    pub player_has_actor: bool,
    pub player_online: bool,
    pub player_dead: bool,
    pub player_existing_companions: u32,
    pub party_id: Option<String>,
    pub party_status: Option<String>,
    pub party_member_ids: Vec<f64>,
    pub party_travel: bool,
    pub party_pvp_encounter: bool,
    pub party_has_competition_wait: bool,
    pub party_competition_wait_until: Option<f64>,
    pub party_raid_encounter: bool,
    pub party_clan_operation: bool,
    pub objective_source_kind: Option<String>,
    pub objective_has_raid_boss: bool,
    pub objective_kind: Option<String>,
    pub states: Vec<JsTakeoverMemberState>,
}

fn to_core_takeover_input(input: JsTakeoverPrecheckInput) -> TakeoverPrecheckInput {
    TakeoverPrecheckInput {
        now: input.now,
        player_has_actor: input.player_has_actor,
        player_online: input.player_online,
        player_dead: input.player_dead,
        player_existing_companions: input.player_existing_companions,
        party_id: input.party_id,
        party_status: input.party_status,
        party_member_ids: input.party_member_ids,
        party_travel: input.party_travel,
        party_pvp_encounter: input.party_pvp_encounter,
        party_has_competition_wait: input.party_has_competition_wait,
        party_competition_wait_until: input.party_competition_wait_until,
        party_raid_encounter: input.party_raid_encounter,
        party_clan_operation: input.party_clan_operation,
        objective_source_kind: input.objective_source_kind,
        objective_has_raid_boss: input.objective_has_raid_boss,
        objective_kind: input.objective_kind,
        states: input
            .states
            .into_iter()
            .map(|s| MemberSpecialOpInput {
                valid: s.valid,
                character_id: s.character_id,
                party_id: s.party_id,
                hp: s.hp,
                travel: s.travel,
                pvp_encounter: s.pvp_encounter,
                has_competition_wait: s.has_competition_wait,
                competition_wait_until: s.competition_wait_until,
                supply_errand: s.supply_errand,
                warehouse_workflow: s.warehouse_workflow,
                craft_shop: s.craft_shop,
                activity: s.activity,
            })
            .collect(),
    }
}

#[napi]
pub fn bot_ai_plan_party_takeover_special_operation(input: JsTakeoverPrecheckInput) -> bool {
    party_companion_planning::is_special_operation(&to_core_takeover_input(input))
}

#[napi]
pub fn bot_ai_plan_party_takeover_eval_prechecks(
    input: JsTakeoverPrecheckInput,
) -> Option<String> {
    party_companion_planning::evaluate_takeover_prechecks(&to_core_takeover_input(input))
}

#[napi(object)]
pub struct JsTakeoverRecordInput {
    pub party_id: Option<String>,
    pub player_id: Option<f64>,
}

#[napi]
pub fn bot_ai_plan_party_takeover_restoration_target(
    player_id: f64,
    records: Vec<JsTakeoverRecordInput>,
) -> Option<String> {
    let core_records: Vec<TakeoverRecordInput> = records
        .into_iter()
        .map(|r| TakeoverRecordInput {
            party_id: r.party_id,
            player_id: r.player_id,
        })
        .collect();
    party_companion_planning::validate_restoration_target(player_id, &core_records)
}

// ---------------------------------------------------------------------------
// 3. PlayerPartyPreset N-API bindings
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPresetMember {
    pub id: f64,
    pub name: String,
}

#[napi(object)]
pub struct JsPresetAdditionalGroup {
    pub leader_id: f64,
    pub members: Vec<JsPresetMember>,
}

#[napi(object)]
pub struct JsNormalizedPreset {
    pub version: u32,
    pub main: Vec<JsPresetMember>,
    pub additional: Vec<JsPresetAdditionalGroup>,
}

#[napi(object)]
pub struct JsRawPresetMember {
    pub id: Option<f64>,
    pub name: Option<String>,
}

#[napi(object)]
pub struct JsRawPresetAdditionalGroup {
    pub leader_id: Option<f64>,
    pub members: Option<Vec<JsRawPresetMember>>,
}

#[napi(object)]
pub struct JsRawPresetInput {
    pub valid_root: bool,
    pub version: Option<f64>,
    pub main: Option<Vec<JsRawPresetMember>>,
    pub additional: Option<Vec<JsRawPresetAdditionalGroup>>,
}

fn to_js_preset(p: NormalizedPreset) -> JsNormalizedPreset {
    JsNormalizedPreset {
        version: p.version,
        main: p
            .main
            .into_iter()
            .map(|m| JsPresetMember {
                id: m.id,
                name: m.name,
            })
            .collect(),
        additional: p
            .additional
            .into_iter()
            .map(|g| JsPresetAdditionalGroup {
                leader_id: g.leader_id,
                members: g
                    .members
                    .into_iter()
                    .map(|m| JsPresetMember {
                        id: m.id,
                        name: m.name,
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn from_js_preset(p: JsNormalizedPreset) -> NormalizedPreset {
    NormalizedPreset {
        version: p.version,
        main: p
            .main
            .into_iter()
            .map(|m| PresetMember {
                id: m.id,
                name: m.name,
            })
            .collect(),
        additional: p
            .additional
            .into_iter()
            .map(|g| PresetAdditionalGroup {
                leader_id: g.leader_id,
                members: g
                    .members
                    .into_iter()
                    .map(|m| PresetMember {
                        id: m.id,
                        name: m.name,
                    })
                    .collect(),
            })
            .collect(),
    }
}

#[napi]
pub fn bot_ai_plan_party_normalize_preset(
    input: JsRawPresetInput,
    owner_id: f64,
) -> Result<JsNormalizedPreset> {
    let core_in = RawPresetInput {
        valid_root: input.valid_root,
        version: input.version,
        main: input.main.map(|rows| {
            rows.into_iter()
                .map(|r| RawPresetMember {
                    id: r.id,
                    name: r.name,
                })
                .collect()
        }),
        additional: input.additional.map(|groups| {
            groups
                .into_iter()
                .map(|g| RawPresetAdditionalGroup {
                    leader_id: g.leader_id,
                    members: g.members.map(|rows| {
                        rows.into_iter()
                            .map(|r| RawPresetMember {
                                id: r.id,
                                name: r.name,
                            })
                            .collect()
                    }),
                })
                .collect()
        }),
    };
    party_companion_planning::normalize_preset(&core_in, owner_id)
        .map(to_js_preset)
        .map_err(Error::from_reason)
}

#[napi(object)]
pub struct JsMatchGroupResult {
    pub group_index: Option<u32>,
    pub conflict: bool,
}

#[napi]
pub fn bot_ai_plan_party_match_additional_group(
    groups: Vec<Vec<f64>>,
    wanted_ids: Vec<f64>,
) -> JsMatchGroupResult {
    let res = party_companion_planning::match_additional_group(&groups, &wanted_ids);
    JsMatchGroupResult {
        group_index: res.group_index,
        conflict: res.conflict,
    }
}

#[napi(object)]
pub struct JsPresetPartyDescription {
    pub name: String,
    pub leader_name: String,
    pub expected: u32,
    pub missing: Vec<JsPresetMember>,
}

#[napi]
pub fn bot_ai_plan_party_describe_preset(
    leader_name: String,
    roster: JsNormalizedPreset,
    main_present_ids: Vec<f64>,
    groups: Vec<Vec<f64>>,
) -> Vec<JsPresetPartyDescription> {
    party_companion_planning::describe_preset(
        &leader_name,
        &from_js_preset(roster),
        &main_present_ids,
        &groups,
    )
    .into_iter()
    .map(|d| JsPresetPartyDescription {
        name: d.name,
        leader_name: d.leader_name,
        expected: d.expected,
        missing: d
            .missing
            .into_iter()
            .map(|m| JsPresetMember {
                id: m.id,
                name: m.name,
            })
            .collect(),
    })
    .collect()
}

#[napi(object)]
pub struct JsExistingGroupInput {
    pub current_and_assigned: bool,
    pub member_ids: Vec<f64>,
}

#[napi]
pub fn bot_ai_plan_party_validate_existing_groups(
    main_present_ids: Vec<f64>,
    groups: Vec<JsExistingGroupInput>,
    roster: JsNormalizedPreset,
) -> Result<Vec<Option<u32>>> {
    let core_groups: Vec<ExistingGroupInput> = groups
        .into_iter()
        .map(|g| ExistingGroupInput {
            current_and_assigned: g.current_and_assigned,
            member_ids: g.member_ids,
        })
        .collect();
    party_companion_planning::validate_existing_groups(
        &main_present_ids,
        &core_groups,
        &from_js_preset(roster),
    )
    .map_err(Error::from_reason)
}

#[napi(object)]
pub struct JsUnavailablePresetMember {
    pub id: f64,
    pub name: String,
    pub reason: String,
}

#[napi(object)]
pub struct JsRestorationGroupInput {
    pub present: bool,
    pub number: u32,
    pub owner_id: f64,
    pub member_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsRestoredGroupSummary {
    pub number: u32,
    pub leader_id: f64,
    pub count: u32,
    pub expected: u32,
    pub complete: bool,
}

#[napi(object)]
pub struct JsResolvedNameEntry {
    pub id: f64,
    pub name: String,
}

#[napi(object)]
pub struct JsRestorationAuditResult {
    pub complete: bool,
    pub main_count: u32,
    pub additional: Vec<JsRestoredGroupSummary>,
    pub unavailable: Vec<JsUnavailablePresetMember>,
    pub messages: Vec<String>,
}

#[napi]
pub fn bot_ai_plan_party_audit_restoration(
    roster: JsNormalizedPreset,
    main_present_ids: Vec<f64>,
    groups: Vec<JsRestorationGroupInput>,
    pre_unavailable: Vec<JsUnavailablePresetMember>,
    resolved_names: Vec<JsResolvedNameEntry>,
) -> JsRestorationAuditResult {
    let core_groups: Vec<RestorationGroupInput> = groups
        .into_iter()
        .map(|g| RestorationGroupInput {
            present: g.present,
            number: g.number,
            owner_id: g.owner_id,
            member_ids: g.member_ids,
        })
        .collect();
    let core_unavail: Vec<UnavailablePresetMember> = pre_unavailable
        .into_iter()
        .map(|u| UnavailablePresetMember {
            id: u.id,
            name: u.name,
            reason: u.reason,
        })
        .collect();
    let core_names: Vec<(f64, String)> = resolved_names
        .into_iter()
        .map(|e| (e.id, e.name))
        .collect();
    let res = party_companion_planning::audit_restoration(
        &from_js_preset(roster),
        &main_present_ids,
        &core_groups,
        &core_unavail,
        &core_names,
    );
    JsRestorationAuditResult {
        complete: res.complete,
        main_count: res.main_count,
        additional: res
            .additional
            .into_iter()
            .map(|g| JsRestoredGroupSummary {
                number: g.number,
                leader_id: g.leader_id,
                count: g.count,
                expected: g.expected,
                complete: g.complete,
            })
            .collect(),
        unavailable: res
            .unavailable
            .into_iter()
            .map(|u| JsUnavailablePresetMember {
                id: u.id,
                name: u.name,
                reason: u.reason,
            })
            .collect(),
        messages: res.messages,
    }
}
