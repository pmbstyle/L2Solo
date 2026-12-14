//! Thin Node-API adapters for `l2_bot_party_core::gear_potions`.

use l2_bot_ops_core::bot_roles::{
    self, ArmorViewRow, StopgapWeaponRow,
};
use l2_bot_party_core::gear_potions::{
    self, ArmorCandidate, CanApplyInput, DeferredWishInput, EquipContext, EquipItem, EquipPolicy,
    PlanKeyInput, PlanNodeMeta, ResumeStoredStageInput, RetainedPrepInput, SelectEvalPhaseInput,
    StopgapCandidate,
};
use l2_bot_policy_core::equip_compat;
use napi_derive::napi;

struct NativeEquipPolicy;

impl EquipPolicy for NativeEquipPolicy {
    fn armor_style_for(&self, role: &str, class_id: Option<i64>) -> &'static str {
        equip_compat::armor_style_for(role, class_id.map(|c| c as f64))
    }

    fn allows_two_handed_weapon(&self, kind: &str, role: &str, class_id: Option<i64>) -> bool {
        equip_compat::allows_two_handed_weapon(Some(kind), role, class_id.map(|c| c as f64))
    }

    fn uses_shield(&self, role: &str, class_id: Option<i64>) -> bool {
        equip_compat::uses_shield(role, class_id.map(|c| c as f64))
    }

    fn is_weapon_slot(&self, slot: i32) -> bool {
        equip_compat::is_weapon_slot(slot as f64)
    }

    fn equipment_slot_key(&self, slot: i32) -> String {
        equip_compat::equipment_slot_key(slot as f64)
    }

    fn equipment_replacement_conflict(&self, slot: i32, worn_slot: i32) -> bool {
        equip_compat::equipment_replacement_conflict(slot as f64, worn_slot as f64)
    }

    fn is_suitable_weapon(
        &self,
        kind: &str,
        name: &str,
        p_atk: f64,
        m_atk: f64,
        role: &str,
        class_id: Option<i64>,
    ) -> bool {
        bot_roles::is_suitable_weapon(kind, name, p_atk, m_atk, role, class_id)
    }

    fn score_weapon(&self, p_atk: f64, m_atk: f64, role: &str, class_id: Option<i64>) -> f64 {
        bot_roles::score_weapon(p_atk, m_atk, role, class_id)
    }

    fn stopgap_weapon_index(
        &self,
        candidates: &[StopgapCandidate],
        role: &str,
        class_id: Option<i64>,
    ) -> Option<usize> {
        let rows: Vec<StopgapWeaponRow> = candidates
            .iter()
            .map(|c| StopgapWeaponRow {
                kind: c.kind.clone(),
                p_atk: c.p_atk,
                m_atk: c.m_atk,
                price: c.price,
                id: c.id,
            })
            .collect();
        bot_roles::stopgap_weapon_index(&rows, role, class_id)
    }

    fn has_complete_armor_set(&self, item_self_ids: &[f64]) -> bool {
        !bot_roles::complete_set_indices(item_self_ids).is_empty()
    }

    fn score_armor(&self, items: &[ArmorCandidate], role: &str, class_id: Option<i64>) -> f64 {
        let rows: Vec<ArmorViewRow> = items
            .iter()
            .map(|i| ArmorViewRow {
                id: i.id,
                slot: i.slot,
                p_def: i.p_def,
                mp: i.mp,
                price: i.price,
            })
            .collect();
        bot_roles::score_armor(&rows, role, class_id)
    }

    fn optimize_armor(
        &self,
        baseline: &[ArmorCandidate],
        available: &[ArmorCandidate],
        role: &str,
        class_id: Option<i64>,
    ) -> Vec<(bool, usize)> {
        let base_rows: Vec<ArmorViewRow> = baseline
            .iter()
            .map(|i| ArmorViewRow {
                id: i.id,
                slot: i.slot,
                p_def: i.p_def,
                mp: i.mp,
                price: i.price,
            })
            .collect();
        let avail_rows: Vec<ArmorViewRow> = available
            .iter()
            .map(|i| ArmorViewRow {
                id: i.id,
                slot: i.slot,
                p_def: i.p_def,
                mp: i.mp,
                price: i.price,
            })
            .collect();
        bot_roles::optimize_armor(&base_rows, &avail_rows, role, class_id, f64::INFINITY)
            .into_iter()
            .map(|p| (p.from_available, p.index))
            .collect()
    }
}

#[inline]
fn to_opt_i64(v: Option<f64>) -> Option<i64> {
    let raw = v?;
    if !raw.is_finite() || raw < 0.0 || raw.fract() != 0.0 || raw > (i64::MAX as f64) {
        return None;
    }
    Some(raw as i64)
}

// ===========================================================================
// Part 1: BotEquipmentUpgrade (`bot_equip_upgrade_*`)
// ===========================================================================

#[napi(object)]
pub struct JsCanApplyInput {
    pub has_session: bool,
    pub player_autopilot: bool,
    pub can_change_equipment: bool,
    pub character_leaving: bool,
    pub force: bool,
    pub constructor_name: Option<String>,
    pub account_id: Option<String>,
    pub has_backpack: bool,
    pub is_dead: bool,
    pub has_hits: bool,
    pub has_casts: bool,
    pub last_check_at: Option<f64>,
    pub now_ms: f64,
}

#[napi(object)]
pub struct JsEquipItemInput {
    pub id: f64,
    pub self_id: f64,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub rank: Option<String>,
    pub slot: i32,
    pub p_atk: Option<f64>,
    pub m_atk: Option<f64>,
    pub p_def: Option<f64>,
    pub m_def: Option<f64>,
    pub bonus_mp: Option<f64>,
    pub price: Option<f64>,
    pub wearable: bool,
    pub equipped: bool,
    pub is_weapon: bool,
    pub is_armor: bool,
    pub reserved_exchange: Option<bool>,
}

impl JsEquipItemInput {
    fn into_core(self) -> EquipItem {
        EquipItem {
            id: self.id,
            self_id: self.self_id,
            name: self.name.unwrap_or_default(),
            kind: self.kind.unwrap_or_default(),
            rank: self.rank.unwrap_or_else(|| "none".to_string()),
            slot: self.slot,
            p_atk: self.p_atk.unwrap_or(0.0),
            m_atk: self.m_atk.unwrap_or(0.0),
            p_def: self.p_def.unwrap_or(0.0),
            m_def: self.m_def.unwrap_or(0.0),
            bonus_mp: self.bonus_mp.unwrap_or(0.0),
            price: self.price,
            wearable: self.wearable,
            equipped: self.equipped,
            is_weapon: self.is_weapon,
            is_armor: self.is_armor,
            reserved_exchange: self.reserved_exchange.unwrap_or(false),
        }
    }
}

#[napi(object)]
pub struct JsPaperdollSlot {
    pub slot: i32,
    pub index: u32,
}

#[napi(object)]
pub struct JsEquipContextInput {
    pub role: Option<String>,
    pub class_id: Option<f64>,
    pub armor_class_id: Option<f64>,
    pub level: f64,
    pub has_backpack: bool,
    pub items: Vec<JsEquipItemInput>,
    pub equipped_weapon: Option<u32>,
    pub paperdoll_slots: Option<Vec<JsPaperdollSlot>>,
    pub extra_items: Option<Vec<JsEquipItemInput>>,
}

impl JsEquipContextInput {
    fn into_core(self) -> EquipContext {
        EquipContext {
            role: self.role.unwrap_or_default(),
            class_id: to_opt_i64(self.class_id),
            armor_class_id: to_opt_i64(self.armor_class_id),
            level: self.level,
            has_backpack: self.has_backpack,
            items: self.items.into_iter().map(JsEquipItemInput::into_core).collect(),
            equipped_weapon: self.equipped_weapon.map(|i| i as usize),
            paperdoll_slots: self
                .paperdoll_slots
                .unwrap_or_default()
                .into_iter()
                .map(|p| (p.slot, p.index as usize))
                .collect(),
            extra_items: self
                .extra_items
                .unwrap_or_default()
                .into_iter()
                .map(JsEquipItemInput::into_core)
                .collect(),
        }
    }
}

#[napi(object)]
pub struct JsUpgradePick {
    pub index: u32,
    pub slot: i32,
    pub score: f64,
    pub stopgap: bool,
}

#[napi(object)]
pub struct JsSafeLoadoutEntry {
    pub item_id: f64,
    pub self_id: f64,
    pub name: String,
    pub slot: i32,
    pub score: f64,
    pub rank: String,
    pub kind: String,
}

#[napi(object)]
pub struct JsSafeCandidateResult {
    pub index: Option<u32>,
    pub slot: Option<i32>,
    pub score: Option<f64>,
    pub reason: Option<String>,
}

#[napi]
pub fn bot_equip_upgrade_can_apply_now(input: JsCanApplyInput) -> bool {
    gear_potions::can_apply_now(&CanApplyInput {
        has_session: input.has_session,
        player_autopilot: input.player_autopilot,
        can_change_equipment: input.can_change_equipment,
        character_leaving: input.character_leaving,
        force: input.force,
        constructor_name: input.constructor_name.unwrap_or_default(),
        account_id: input.account_id.unwrap_or_default(),
        has_backpack: input.has_backpack,
        is_dead: input.is_dead,
        has_hits: input.has_hits,
        has_casts: input.has_casts,
        last_check_at: input.last_check_at.unwrap_or(0.0),
        now_ms: input.now_ms,
    })
}

#[napi]
pub fn bot_equip_upgrade_score_item(
    role: Option<String>,
    class_id: Option<f64>,
    item: JsEquipItemInput,
) -> f64 {
    let core_item = item.into_core();
    gear_potions::score_item(
        &NativeEquipPolicy,
        role.as_deref().unwrap_or(""),
        to_opt_i64(class_id),
        &core_item,
    )
}

#[napi]
pub fn bot_equip_upgrade_find_best(ctx: JsEquipContextInput) -> Vec<JsUpgradePick> {
    let core = ctx.into_core();
    gear_potions::find_best_upgrades(&NativeEquipPolicy, &core)
        .into_iter()
        .map(|u| JsUpgradePick {
            index: u.index as u32,
            slot: u.slot,
            score: u.score,
            stopgap: u.stopgap,
        })
        .collect()
}

#[napi]
pub fn bot_equip_upgrade_list_safe_loadouts(
    ctx: JsEquipContextInput,
) -> Vec<JsSafeLoadoutEntry> {
    let core = ctx.into_core();
    gear_potions::list_safe_loadouts(&NativeEquipPolicy, &core)
        .into_iter()
        .map(|e| JsSafeLoadoutEntry {
            item_id: e.item_id,
            self_id: e.self_id,
            name: e.name,
            slot: e.slot,
            score: e.score,
            rank: e.rank,
            kind: e.kind,
        })
        .collect()
}

#[napi]
pub fn bot_equip_upgrade_safe_candidate(
    ctx: JsEquipContextInput,
    item_id: f64,
) -> JsSafeCandidateResult {
    let core = ctx.into_core();
    let res = gear_potions::safe_candidate(&NativeEquipPolicy, &core, item_id);
    JsSafeCandidateResult {
        index: res.index.map(|i| i as u32),
        slot: res.slot,
        score: res.score,
        reason: res.reason.map(str::to_string),
    }
}

// ===========================================================================
// Part 2: GearPlanSelection (`bot_gear_select_*`)
// ===========================================================================

#[napi(object)]
pub struct JsHeldInputEntry {
    pub key: String,
    pub amount: f64,
}

#[napi(object)]
pub struct JsPlanNodeMeta {
    pub self_id: f64,
    pub slot: f64,
    pub has_recipe_id: bool,
    pub exchange_kind: Option<String>,
    pub has_combine: bool,
    pub strategy: Option<String>,
    pub status: Option<String>,
    pub reason: Option<String>,
    pub held_inputs: Option<Vec<JsHeldInputEntry>>,
}

#[napi(object)]
pub struct JsUniqueKeptNode {
    pub orig_index: u32,
    pub merged_held: Option<Vec<JsHeldInputEntry>>,
}

#[napi(object)]
pub struct JsUniqueCraftResult {
    pub changed: bool,
    pub kept: Vec<JsUniqueKeptNode>,
}

#[napi(object)]
pub struct JsNodeTarget {
    pub self_id: f64,
    pub slot: f64,
}

#[napi(object)]
pub struct JsResumeStoredStageInput {
    pub has_network: bool,
    pub activity_is_null: bool,
    pub has_activity: bool,
    pub root_key_starts_with_stock: bool,
    pub activity_weapon_bridge: bool,
    pub has_focus_key: bool,
    pub focus_target: f64,
    pub usable_self_id: f64,
    pub focus_slot: f64,
    pub usable_slot: f64,
    pub has_focus_wish: bool,
    pub focus_wish_funded: bool,
    pub focus_cost: f64,
    pub awaiting_incoming: bool,
    pub executable: bool,
    pub stage_kind: Option<String>,
}

#[napi(object)]
pub struct JsDeferredWishInput {
    pub prev_status: Option<String>,
    pub prev_reason: Option<String>,
    pub has_held_inputs: bool,
    pub has_state: bool,
    pub has_clan_goal_id: bool,
    pub plan_target_self_id: f64,
    pub plan_target_truthy: bool,
    pub preparing_gear_target: f64,
    pub has_preparing_gear_inputs: bool,
    pub preparing_at: f64,
    pub timestamp: f64,
    pub has_recipe_id: bool,
    pub exchange_kind: Option<String>,
    pub has_combine: bool,
    pub prev_has_recovery_targets: bool,
    pub replan_has_recovery_targets: bool,
    pub prev_has_leveling_recovery: bool,
    pub replan_has_leveling_recovery: bool,
}

#[napi(object)]
pub struct JsDeferredWishDecision {
    pub has_production_inputs: bool,
    pub should_refresh_held: bool,
    pub should_pool_warehouse: bool,
    pub keep_recovery_targets: bool,
    pub delete_leveling_recovery: bool,
}

#[napi(object)]
pub struct JsRetainedPrepInput {
    pub has_next: bool,
    pub next_status: Option<String>,
    pub next_has_input_preparation: bool,
    pub prev_self_id: f64,
    pub prev_slot: f64,
    pub next_self_id: f64,
    pub next_slot: f64,
    pub retained_has_input_project: bool,
    pub retained_is_clan_owned: bool,
    pub retained_self_id: f64,
    pub retained_slot: f64,
    pub retained_target_truthy: bool,
    pub retained_reason: Option<String>,
    pub prev_reason: Option<String>,
    pub retained_fulfilled: bool,
    pub retained_strategy: Option<String>,
    pub retained_status: Option<String>,
}

#[napi(object)]
pub struct JsMaterialRow {
    pub self_id: String,
    pub req_amount: f64,
    pub inv_amount: f64,
}

#[napi(object)]
pub struct JsPlanKeyInput {
    pub level: Option<String>,
    pub class_id: Option<String>,
    pub bag_rows: Vec<String>,
    pub materials: Vec<JsMaterialRow>,
    pub wish_target_id: Option<String>,
    pub chosen_funded: Option<String>,
    pub activity_key: Option<String>,
    pub prev_status: Option<String>,
    pub prev_failures: Option<String>,
    pub prev_target_self_id: Option<String>,
    pub party_request_status: Option<String>,
    pub clan_order_revision: Option<String>,
    pub replan_context_json: String,
}

#[napi(object)]
pub struct JsPlanKeyOutput {
    pub key: String,
    pub plan_key: u32,
}

#[napi(object)]
pub struct JsSelectEvalPhaseInput {
    pub has_weapon_bridge: bool,
    pub clan_goal_locked: bool,
    pub has_finished_offer: bool,
    pub has_availability_source: bool,
    pub avail_spot_id: Option<String>,
    pub prev_next_spot_id: Option<String>,
    pub avail_npc_id: f64,
    pub prev_next_npc_id: f64,
    pub prev_status: Option<String>,
    pub prev_strategy: Option<String>,
    pub has_party: bool,
    pub prev_has_next: bool,
    pub route_current: bool,
    pub has_failure: bool,
    pub party_request_status: Option<String>,
    pub party_request_plan_key: f64,
    pub plan_key: u32,
}

#[napi(object)]
pub struct JsSelectEvalPhaseOutput {
    pub availability_route_changed: bool,
    pub availability_mode: String,
    pub reusable_base: bool,
    pub need_market_check_for_reusable: bool,
}

#[napi(object)]
pub struct JsFinalizeRouteDecision {
    pub can_finalize_locked_route: bool,
    pub allow_clan_goal_replan: bool,
    pub preserve_previous_plan: bool,
}

#[napi]
pub fn bot_gear_select_has_input_project(
    has_recipe_id: bool,
    exchange_kind: Option<String>,
    has_combine: bool,
) -> bool {
    gear_potions::has_input_project(has_recipe_id, exchange_kind.as_deref(), has_combine)
}

#[napi]
pub fn bot_gear_select_same_target(
    a_self_id: f64,
    a_slot: f64,
    b_self_id: f64,
    b_slot: f64,
) -> bool {
    gear_potions::same_target(a_self_id, a_slot, b_self_id, b_slot)
}

#[napi]
pub fn bot_gear_select_unique_craft_projects(
    nodes: Vec<JsPlanNodeMeta>,
    had_cycle: bool,
) -> JsUniqueCraftResult {
    let core_nodes: Vec<PlanNodeMeta> = nodes
        .into_iter()
        .map(|n| PlanNodeMeta {
            self_id: n.self_id,
            slot: n.slot,
            has_recipe_id: n.has_recipe_id,
            exchange_kind: n.exchange_kind,
            has_combine: n.has_combine,
            strategy: n.strategy.unwrap_or_default(),
            status: n.status.unwrap_or_default(),
            reason: n.reason.unwrap_or_default(),
            held_inputs: n
                .held_inputs
                .map(|entries| entries.into_iter().map(|e| (e.key, e.amount)).collect()),
        })
        .collect();
    let res = gear_potions::unique_craft_projects(&core_nodes, had_cycle);
    JsUniqueCraftResult {
        changed: res.changed,
        kept: res
            .kept
            .into_iter()
            .map(|k| JsUniqueKeptNode {
                orig_index: k.orig_index as u32,
                merged_held: k.merged_held.map(|entries| {
                    entries
                        .into_iter()
                        .map(|(key, amount)| JsHeldInputEntry { key, amount })
                        .collect()
                }),
            })
            .collect(),
    }
}

#[napi]
pub fn bot_gear_select_without_retained_target(
    nodes: Vec<JsNodeTarget>,
    target_self_id: f64,
    target_slot: f64,
) -> Vec<u32> {
    let pairs: Vec<(f64, f64)> = nodes.into_iter().map(|n| (n.self_id, n.slot)).collect();
    gear_potions::without_retained_target(&pairs, target_self_id, target_slot)
        .into_iter()
        .map(|i| i as u32)
        .collect()
}

#[napi]
pub fn bot_gear_select_should_resume_stored_stage(input: JsResumeStoredStageInput) -> bool {
    gear_potions::should_resume_stored_stage(&ResumeStoredStageInput {
        has_network: input.has_network,
        activity_is_null: input.activity_is_null,
        has_activity: input.has_activity,
        root_key_starts_with_stock: input.root_key_starts_with_stock,
        activity_weapon_bridge: input.activity_weapon_bridge,
        has_focus_key: input.has_focus_key,
        focus_target: input.focus_target,
        usable_self_id: input.usable_self_id,
        focus_slot: input.focus_slot,
        usable_slot: input.usable_slot,
        has_focus_wish: input.has_focus_wish,
        focus_wish_funded: input.focus_wish_funded,
        focus_cost: input.focus_cost,
        awaiting_incoming: input.awaiting_incoming,
        executable: input.executable,
        stage_kind: input.stage_kind,
    })
}

#[napi]
pub fn bot_gear_select_deferred_wish_decision(
    input: JsDeferredWishInput,
) -> JsDeferredWishDecision {
    let out = gear_potions::deferred_wish_decision(&DeferredWishInput {
        prev_status: input.prev_status.unwrap_or_default(),
        prev_reason: input.prev_reason.unwrap_or_default(),
        has_held_inputs: input.has_held_inputs,
        has_state: input.has_state,
        has_clan_goal_id: input.has_clan_goal_id,
        plan_target_self_id: input.plan_target_self_id,
        plan_target_truthy: input.plan_target_truthy,
        preparing_gear_target: input.preparing_gear_target,
        has_preparing_gear_inputs: input.has_preparing_gear_inputs,
        preparing_at: input.preparing_at,
        timestamp: input.timestamp,
        has_recipe_id: input.has_recipe_id,
        exchange_kind: input.exchange_kind,
        has_combine: input.has_combine,
        prev_has_recovery_targets: input.prev_has_recovery_targets,
        replan_has_recovery_targets: input.replan_has_recovery_targets,
        prev_has_leveling_recovery: input.prev_has_leveling_recovery,
        replan_has_leveling_recovery: input.replan_has_leveling_recovery,
    });
    JsDeferredWishDecision {
        has_production_inputs: out.has_production_inputs,
        should_refresh_held: out.should_refresh_held,
        should_pool_warehouse: out.should_pool_warehouse,
        keep_recovery_targets: out.keep_recovery_targets,
        delete_leveling_recovery: out.delete_leveling_recovery,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_gear_select_bridge_prep_eligible(
    next_weapon_bridge: bool,
    next_status: Option<String>,
    retained_has_target_id: bool,
    retained_reason: Option<String>,
    prev_reason: Option<String>,
    retained_is_clan_owned: bool,
    target_rank: Option<String>,
    bridge_rank: Option<String>,
) -> bool {
    gear_potions::bridge_prep_eligible(
        next_weapon_bridge,
        next_status.as_deref().unwrap_or(""),
        retained_has_target_id,
        retained_reason.as_deref().unwrap_or(""),
        prev_reason.as_deref().unwrap_or(""),
        retained_is_clan_owned,
        target_rank.as_deref().unwrap_or(""),
        bridge_rank.as_deref().unwrap_or(""),
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_gear_select_market_prep_eligible(
    next_strategy: Option<String>,
    next_status: Option<String>,
    retained_has_input_project: bool,
    retained_reason: Option<String>,
    prev_reason: Option<String>,
    retained_is_clan_owned: bool,
    retained_self_id: f64,
    retained_slot: f64,
    next_self_id: f64,
    next_slot: f64,
) -> bool {
    gear_potions::market_prep_eligible(
        next_strategy.as_deref().unwrap_or(""),
        next_status.as_deref().unwrap_or(""),
        retained_has_input_project,
        retained_reason.as_deref().unwrap_or(""),
        prev_reason.as_deref().unwrap_or(""),
        retained_is_clan_owned,
        retained_self_id,
        retained_slot,
        next_self_id,
        next_slot,
    )
}

#[napi]
pub fn bot_gear_select_retained_prep_mode(input: JsRetainedPrepInput) -> String {
    gear_potions::retained_prep_mode(&RetainedPrepInput {
        has_next: input.has_next,
        next_status: input.next_status.unwrap_or_default(),
        next_has_input_preparation: input.next_has_input_preparation,
        prev_self_id: input.prev_self_id,
        prev_slot: input.prev_slot,
        next_self_id: input.next_self_id,
        next_slot: input.next_slot,
        retained_has_input_project: input.retained_has_input_project,
        retained_is_clan_owned: input.retained_is_clan_owned,
        retained_self_id: input.retained_self_id,
        retained_slot: input.retained_slot,
        retained_target_truthy: input.retained_target_truthy,
        retained_reason: input.retained_reason.unwrap_or_default(),
        prev_reason: input.prev_reason.unwrap_or_default(),
        retained_fulfilled: input.retained_fulfilled,
        retained_strategy: input.retained_strategy.unwrap_or_default(),
        retained_status: input.retained_status.unwrap_or_default(),
    })
    .to_string()
}

#[napi]
pub fn bot_gear_select_plan_key(input: JsPlanKeyInput) -> JsPlanKeyOutput {
    let out = gear_potions::compute_plan_key(PlanKeyInput {
        level: input.level.unwrap_or_default(),
        class_id: input.class_id.unwrap_or_default(),
        mut_bag_rows: input.bag_rows,
        materials: input
            .materials
            .into_iter()
            .map(|m| (m.self_id, m.req_amount, m.inv_amount))
            .collect(),
        wish_target_id: input.wish_target_id.unwrap_or_default(),
        chosen_funded: input.chosen_funded.unwrap_or_default(),
        activity_key: input.activity_key.unwrap_or_default(),
        prev_status: input.prev_status.unwrap_or_default(),
        prev_failures: input.prev_failures.unwrap_or_default(),
        prev_target_self_id: input.prev_target_self_id.unwrap_or_default(),
        party_request_status: input.party_request_status.unwrap_or_default(),
        clan_order_revision: input.clan_order_revision.unwrap_or_default(),
        replan_context_json: input.replan_context_json,
    });
    JsPlanKeyOutput {
        key: out.key,
        plan_key: out.plan_key,
    }
}

#[napi]
pub fn bot_gear_select_eval_phase(input: JsSelectEvalPhaseInput) -> JsSelectEvalPhaseOutput {
    let out = gear_potions::select_eval_phase(&SelectEvalPhaseInput {
        has_weapon_bridge: input.has_weapon_bridge,
        clan_goal_locked: input.clan_goal_locked,
        has_finished_offer: input.has_finished_offer,
        has_availability_source: input.has_availability_source,
        avail_spot_id: input.avail_spot_id.unwrap_or_default(),
        prev_next_spot_id: input.prev_next_spot_id.unwrap_or_default(),
        avail_npc_id: input.avail_npc_id,
        prev_next_npc_id: input.prev_next_npc_id,
        prev_status: input.prev_status.unwrap_or_default(),
        prev_strategy: input.prev_strategy.unwrap_or_default(),
        has_party: input.has_party,
        prev_has_next: input.prev_has_next,
        route_current: input.route_current,
        has_failure: input.has_failure,
        party_request_status: input.party_request_status.unwrap_or_default(),
        party_request_plan_key: input.party_request_plan_key,
        plan_key: input.plan_key,
    });
    JsSelectEvalPhaseOutput {
        availability_route_changed: out.availability_route_changed,
        availability_mode: out.availability_mode.to_string(),
        reusable_base: out.reusable_base,
        need_market_check_for_reusable: out.need_market_check_for_reusable,
    }
}

#[napi]
pub fn bot_gear_select_finalize_route_decision(
    has_weapon_bridge: bool,
    clan_goal_locked: bool,
    availability_route_changed: bool,
    reusable_party_request: bool,
) -> JsFinalizeRouteDecision {
    let out = gear_potions::finalize_route_decision(
        has_weapon_bridge,
        clan_goal_locked,
        availability_route_changed,
        reusable_party_request,
    );
    JsFinalizeRouteDecision {
        can_finalize_locked_route: out.can_finalize_locked_route,
        allow_clan_goal_replan: out.allow_clan_goal_replan,
        preserve_previous_plan: out.preserve_previous_plan,
    }
}

// ===========================================================================
// Part 3: HealingPotionStock (`bot_healing_potion_*`)
// ===========================================================================

#[napi(object)]
pub struct JsPotionSpec {
    pub self_id: i32,
    pub name: String,
    pub heal: f64,
    pub hot: bool,
    pub effect: Option<String>,
}

#[napi(object)]
pub struct JsPotionConstants {
    pub potions: Vec<JsPotionSpec>,
    pub desired_hp_ratio: f64,
    pub melee_use_hp_ratio: f64,
    pub ranged_use_hp_ratio: f64,
    pub quick_use_hp_ratio: f64,
    pub hot_ticks: u32,
    pub hot_tick_ms: f64,
    pub hot_ms: f64,
}

#[napi(object)]
pub struct JsPotionAmount {
    pub self_id: i32,
    pub amount: f64,
}

#[napi(object)]
pub struct JsNpcOfferInput {
    pub available: bool,
    pub price: f64,
}

#[napi(object)]
pub struct JsRestockPlanOut {
    pub target_amount: f64,
    pub current_amount: f64,
    pub stock_amount: f64,
    pub amount: f64,
    pub unit_price: f64,
    pub cost: f64,
    pub adena: f64,
    pub reserve: f64,
    pub needed: bool,
    pub affordable: bool,
}

#[napi(object)]
pub struct JsColdHotTick {
    pub heal: f64,
    pub remaining: u32,
    pub interval_ms: f64,
    pub next_at: f64,
}

#[napi(object)]
pub struct JsColdEffectOut {
    pub immediate_heal: f64,
    pub hot: Option<JsColdHotTick>,
}

#[napi]
pub fn bot_healing_potion_constants() -> JsPotionConstants {
    JsPotionConstants {
        potions: gear_potions::POTIONS
            .iter()
            .map(|p| JsPotionSpec {
                self_id: p.self_id,
                name: p.name.to_string(),
                heal: p.heal,
                hot: p.hot,
                effect: p.effect.map(str::to_string),
            })
            .collect(),
        desired_hp_ratio: gear_potions::DESIRED_HP_RATIO,
        melee_use_hp_ratio: gear_potions::MELEE_USE_HP_RATIO,
        ranged_use_hp_ratio: gear_potions::RANGED_USE_HP_RATIO,
        quick_use_hp_ratio: gear_potions::QUICK_USE_HP_RATIO,
        hot_ticks: gear_potions::HOT_TICKS,
        hot_tick_ms: gear_potions::HOT_TICK_MS,
        hot_ms: gear_potions::HOT_MS,
    }
}

#[napi]
pub fn bot_healing_potion_use_threshold(role: Option<String>, should_rest_for_mana: bool) -> f64 {
    gear_potions::use_threshold(role.as_deref().unwrap_or(""), should_rest_for_mana)
}

#[napi]
pub fn bot_healing_potion_purchase_id(level: f64) -> i32 {
    gear_potions::purchase_potion_self_id(level)
}

#[napi]
pub fn bot_healing_potion_kept_amounts(
    purchase_self_id: i32,
    target_amount: f64,
    held_by_potion: Vec<f64>,
    include_emergency: bool,
) -> Vec<JsPotionAmount> {
    let mut held = [0.0_f64; 5];
    for (i, val) in held_by_potion.into_iter().take(5).enumerate() {
        held[i] = val;
    }
    gear_potions::kept_amounts(purchase_self_id, target_amount, held, include_emergency)
        .into_iter()
        .map(|(self_id, amount)| JsPotionAmount { self_id, amount })
        .collect()
}

#[napi]
pub fn bot_healing_potion_local_npc_price(offers: Vec<JsNpcOfferInput>) -> f64 {
    let pairs: Vec<(bool, f64)> = offers.into_iter().map(|o| (o.available, o.price)).collect();
    gear_potions::local_npc_cheapest_price(&pairs)
}

#[napi]
pub fn bot_healing_potion_restock_plan(
    target_amount: f64,
    current_amount: f64,
    stock_amount: f64,
    adena: f64,
    unit_price: f64,
    reserve: f64,
    allowance: f64,
) -> JsRestockPlanOut {
    let out = gear_potions::compute_restock_plan(
        target_amount,
        current_amount,
        stock_amount,
        adena,
        unit_price,
        reserve,
        allowance,
    );
    JsRestockPlanOut {
        target_amount: out.target_amount,
        current_amount: out.current_amount,
        stock_amount: out.stock_amount,
        amount: out.amount,
        unit_price: out.unit_price,
        cost: out.cost,
        adena: out.adena,
        reserve: out.reserve,
        needed: out.needed,
        affordable: out.affordable,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_healing_potion_select_potion(
    held_by_potion: Vec<f64>,
    hp: f64,
    max_hp: f64,
    role: Option<String>,
    should_rest_for_mana: bool,
    danger_moment: bool,
    pvp: bool,
    active_hot: bool,
) -> Option<u32> {
    let mut held = [0.0_f64; 5];
    for (i, val) in held_by_potion.into_iter().take(5).enumerate() {
        held[i] = val;
    }
    gear_potions::select_potion_index(
        held,
        hp,
        max_hp,
        role.as_deref().unwrap_or(""),
        should_rest_for_mana,
        danger_moment,
        pvp,
        active_hot,
    )
    .map(|i| i as u32)
}

#[napi]
pub fn bot_healing_potion_cold_effect_for(
    potion_idx: u32,
    used_at: f64,
) -> Option<JsColdEffectOut> {
    gear_potions::cold_effect_for(potion_idx as usize, used_at).map(|out| JsColdEffectOut {
        immediate_heal: out.immediate_heal,
        hot: out.hot.map(|h| JsColdHotTick {
            heal: h.heal,
            remaining: h.remaining,
            interval_ms: h.interval_ms,
            next_at: h.next_at,
        }),
    })
}
