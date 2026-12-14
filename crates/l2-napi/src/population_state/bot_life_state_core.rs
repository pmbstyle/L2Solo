//! Thin `worker_threads`-safe Node-API bindings for `l2_population_state_core::bot_life_state_core`.

use l2_population_state_core::bot_life_state_core::{
    self, CanonicalizeAreaInput, EquipmentAuditInstanceInput, EquipmentAuditItemInput,
    MarketPurchaseInput, MarketPurchaseInvItem, MaterializedItemQty, NpcLiqCandidate,
    NpcLiqInstance, NpcLiqInvItem, PrepareResolveInput, RawItemInput, ShotStockInput,
    SummonMatInput, TargetCombatEntry, TargetCombatInput, Vec3Loc,
};
use napi_derive::napi;

// ===========================================================================
// 1. Inventory Summary & Equipment Audit
// ===========================================================================

#[napi(object)]
pub struct PopStBlsRawItemInput {
    pub self_id: Option<f64>,
    pub amount: Option<f64>,
    pub stackable: Option<bool>,
    pub equipped: Option<bool>,
    pub slot: Option<f64>,
    pub enchant: Option<f64>,
    pub instance_id: Option<f64>,
    pub name: Option<String>,
    pub rank: Option<String>,
    pub kind: Option<String>,
}

#[napi(object)]
pub struct PopStBlsInventoryInstanceOutput {
    pub id: Option<f64>,
    pub amount: f64,
    pub enchant: f64,
    pub equipped: bool,
    pub slot: f64,
}

#[napi(object)]
pub struct PopStBlsInventoryItemOutput {
    pub self_id: f64,
    pub name: String,
    pub amount: f64,
    pub equipped: bool,
    pub equipped_count: u32,
    pub equipped_slots: Vec<f64>,
    pub stackable: bool,
    pub slot: f64,
    pub rank: String,
    pub kind: String,
    pub enchant: Option<f64>,
    pub instances: Option<Vec<PopStBlsInventoryInstanceOutput>>,
}

#[napi(object)]
pub struct PopStBlsInventorySummaryOutput {
    pub items: Vec<PopStBlsInventoryItemOutput>,
    pub adena: f64,
}

#[napi]
pub fn pop_st_bls_inventory_summary(items: Vec<PopStBlsRawItemInput>) -> PopStBlsInventorySummaryOutput {
    let raw: Vec<RawItemInput> = items
        .into_iter()
        .map(|i| RawItemInput {
            self_id: i.self_id.unwrap_or(0.0),
            amount: i.amount.unwrap_or(0.0),
            stackable: i.stackable.unwrap_or(false),
            equipped: i.equipped.unwrap_or(false),
            slot: i.slot.unwrap_or(0.0),
            enchant: i.enchant.unwrap_or(0.0),
            instance_id: i.instance_id,
            name: i.name.unwrap_or_default(),
            rank: i.rank.unwrap_or_else(|| "none".to_string()),
            kind: i.kind.unwrap_or_default(),
        })
        .collect();
    let res = bot_life_state_core::inventory_summary(&raw);
    PopStBlsInventorySummaryOutput {
        items: res
            .items
            .into_iter()
            .map(|e| PopStBlsInventoryItemOutput {
                self_id: e.self_id,
                name: e.name,
                amount: e.amount,
                equipped: e.equipped,
                equipped_count: e.equipped_count as u32,
                equipped_slots: e.equipped_slots,
                stackable: e.stackable,
                slot: e.slot,
                rank: e.rank,
                kind: e.kind,
                enchant: e.enchant,
                instances: e.instances.map(|insts| {
                    insts
                        .into_iter()
                        .map(|inst| PopStBlsInventoryInstanceOutput {
                            id: inst.id,
                            amount: inst.amount,
                            enchant: inst.enchant,
                            equipped: inst.equipped,
                            slot: inst.slot,
                        })
                        .collect()
                }),
            })
            .collect(),
        adena: res.adena,
    }
}

#[napi(object)]
pub struct PopStBlsEquipmentAuditInstanceInput {
    pub equipped: Option<bool>,
    pub slot: Option<f64>,
    pub enchant: Option<f64>,
}

#[napi(object)]
pub struct PopStBlsEquipmentAuditItemInput {
    pub self_id: Option<f64>,
    pub name: Option<String>,
    pub rank: Option<String>,
    pub kind: Option<String>,
    pub template_kind: Option<String>,
    pub template_slot: Option<f64>,
    pub item_slot: Option<f64>,
    pub enchant: Option<f64>,
    pub equipped_slots: Option<Vec<f64>>,
    pub weapon_equipped_slots: Option<Vec<f64>>,
    pub instances: Option<Vec<PopStBlsEquipmentAuditInstanceInput>>,
}

#[napi(object)]
pub struct PopStBlsEquipmentSlotEntry {
    pub self_id: f64,
    pub name: String,
    pub slot: f64,
    pub rank: String,
    pub kind: String,
    pub enchant: f64,
}

#[napi(object)]
pub struct PopStBlsEquipmentAuditOutput {
    pub equipment: Vec<PopStBlsEquipmentSlotEntry>,
    pub has_two_handed_weapon: bool,
    pub has_incompatible_shield: bool,
    pub has_conflicting_weapons: bool,
}

#[napi]
pub fn pop_st_bls_equipment_audit(
    items: Vec<PopStBlsEquipmentAuditItemInput>,
    uses_shield: Option<bool>,
    plan_target_slot: Option<f64>,
) -> PopStBlsEquipmentAuditOutput {
    let raw: Vec<EquipmentAuditItemInput> = items
        .into_iter()
        .map(|i| EquipmentAuditItemInput {
            self_id: i.self_id.unwrap_or(0.0),
            name: i.name.unwrap_or_default(),
            rank: i.rank.unwrap_or_else(|| "none".to_string()),
            kind: i.kind.unwrap_or_default(),
            template_kind: i.template_kind.unwrap_or_default(),
            template_slot: i.template_slot.unwrap_or(0.0),
            item_slot: i.item_slot.unwrap_or(0.0),
            enchant: i.enchant.unwrap_or(0.0),
            equipped_slots: i.equipped_slots.unwrap_or_default(),
            weapon_equipped_slots: i.weapon_equipped_slots.unwrap_or_default(),
            instances: i
                .instances
                .unwrap_or_default()
                .into_iter()
                .map(|inst| EquipmentAuditInstanceInput {
                    equipped: inst.equipped.unwrap_or(false),
                    slot: inst.slot.unwrap_or(0.0),
                    enchant: inst.enchant.unwrap_or(0.0),
                })
                .collect(),
        })
        .collect();
    let res = bot_life_state_core::equipment_audit(
        &raw,
        uses_shield.unwrap_or(true),
        plan_target_slot.unwrap_or(0.0),
    );
    PopStBlsEquipmentAuditOutput {
        equipment: res
            .equipment
            .into_iter()
            .map(|e| PopStBlsEquipmentSlotEntry {
                self_id: e.self_id,
                name: e.name,
                slot: e.slot,
                rank: e.rank,
                kind: e.kind,
                enchant: e.enchant,
            })
            .collect(),
        has_two_handed_weapon: res.has_two_handed_weapon,
        has_incompatible_shield: res.has_incompatible_shield,
        has_conflicting_weapons: res.has_conflicting_weapons,
    }
}

// ===========================================================================
// 2. Market Purchase & NPC Liquidation
// ===========================================================================

#[napi(object)]
pub struct PopStBlsMarketPurchaseInvItem {
    pub key: Option<String>,
    pub self_id: Option<f64>,
    pub equipped_slots: Option<Vec<f64>>,
}

#[napi(object)]
pub struct PopStBlsMarketPurchaseInput {
    pub plan_only: Option<bool>,
    pub commanded: Option<bool>,
    pub has_state: Option<bool>,
    pub state_adena: Option<f64>,
    pub self_id: Option<f64>,
    pub price: Option<f64>,
    pub qty: Option<f64>,
    pub template_exists: Option<bool>,
    pub slot: Option<f64>,
    pub wearable: Option<bool>,
    pub crystal_input: Option<f64>,
    pub crystal_worn: Option<f64>,
    pub arrow_admitted_ok: Option<bool>,
    pub combination_amount: Option<f64>,
    pub has_two_handed_on_loadout: Option<bool>,
    pub requested_equip_slot: Option<f64>,
    pub existing_amount: Option<f64>,
    pub existing_stackable: Option<bool>,
    pub existing_slots: Option<Vec<f64>>,
    pub inventory_items: Option<Vec<PopStBlsMarketPurchaseInvItem>>,
}

#[napi(object)]
pub struct PopStBlsMarketPurchaseClearedItem {
    pub key: String,
    pub remaining_slots: Vec<f64>,
}

#[napi(object)]
pub struct PopStBlsMarketPurchaseOutput {
    pub blocker: Option<String>,
    pub valid: bool,
    pub total_price: f64,
    pub new_adena: f64,
    pub new_amount: f64,
    pub stackable: bool,
    pub equipped: bool,
    pub equipped_count: u32,
    pub equipped_slots: Vec<f64>,
    pub cleared_items: Vec<PopStBlsMarketPurchaseClearedItem>,
}

#[napi]
pub fn pop_st_bls_plan_market_purchase(
    input: PopStBlsMarketPurchaseInput,
) -> PopStBlsMarketPurchaseOutput {
    let res = bot_life_state_core::plan_market_purchase(&MarketPurchaseInput {
        plan_only: input.plan_only.unwrap_or(false),
        commanded: input.commanded.unwrap_or(false),
        has_state: input.has_state.unwrap_or(false),
        state_adena: input.state_adena.unwrap_or(0.0),
        self_id: input.self_id.unwrap_or(0.0),
        price: input.price.unwrap_or(0.0),
        qty: input.qty.unwrap_or(0.0),
        template_exists: input.template_exists.unwrap_or(false),
        slot: input.slot.unwrap_or(0.0),
        wearable: input.wearable.unwrap_or(false),
        crystal_input: input.crystal_input.unwrap_or(0.0),
        crystal_worn: input.crystal_worn.unwrap_or(0.0),
        arrow_admitted_ok: input.arrow_admitted_ok.unwrap_or(true),
        combination_amount: input.combination_amount.unwrap_or(0.0),
        has_two_handed_on_loadout: input.has_two_handed_on_loadout.unwrap_or(false),
        requested_equip_slot: input.requested_equip_slot.unwrap_or(0.0),
        existing_amount: input.existing_amount.unwrap_or(0.0),
        existing_stackable: input.existing_stackable.unwrap_or(false),
        existing_slots: input.existing_slots.unwrap_or_default(),
        inventory_items: input
            .inventory_items
            .unwrap_or_default()
            .into_iter()
            .map(|i| MarketPurchaseInvItem {
                key: i.key.unwrap_or_default(),
                self_id: i.self_id.unwrap_or(0.0),
                equipped_slots: i.equipped_slots.unwrap_or_default(),
            })
            .collect(),
    });
    PopStBlsMarketPurchaseOutput {
        blocker: res.blocker,
        valid: res.valid,
        total_price: res.total_price,
        new_adena: res.new_adena,
        new_amount: res.new_amount,
        stackable: res.stackable,
        equipped: res.equipped,
        equipped_count: res.equipped_count as u32,
        equipped_slots: res.equipped_slots,
        cleared_items: res
            .cleared_items
            .into_iter()
            .map(|c| PopStBlsMarketPurchaseClearedItem {
                key: c.key,
                remaining_slots: c.remaining_slots,
            })
            .collect(),
    }
}

#[napi(object)]
pub struct PopStBlsNpcLiqInstance {
    pub id: Option<f64>,
    pub equipped: Option<bool>,
    pub enchant: Option<f64>,
}

#[napi(object)]
pub struct PopStBlsNpcLiqInvItem {
    pub self_id: Option<f64>,
    pub amount: Option<f64>,
    pub equipped_count: Option<f64>,
    pub sale_free_amount: Option<f64>,
    pub is_arrow: Option<bool>,
    pub arrow_sale_amount: Option<f64>,
    pub instances: Option<Vec<PopStBlsNpcLiqInstance>>,
}

#[napi(object)]
pub struct PopStBlsNpcLiqCandidate {
    pub self_id: Option<f64>,
    pub count: Option<f64>,
    pub npc_price: Option<f64>,
    pub enchant: Option<f64>,
    pub has_object_ids: Option<bool>,
    pub object_ids: Option<Vec<f64>>,
    pub blocked: Option<bool>,
}

#[napi(object)]
pub struct PopStBlsNpcLiqRemoval {
    pub self_id: f64,
    pub enchant: f64,
    pub count: f64,
    pub has_object_ids: bool,
    pub object_ids: Vec<f64>,
}

#[napi(object)]
pub struct PopStBlsNpcLiqSold {
    pub self_id: f64,
    pub amount: f64,
    pub price: f64,
}

#[napi(object)]
pub struct PopStBlsNpcLiquidationOutput {
    pub removals: Vec<PopStBlsNpcLiqRemoval>,
    pub sold: Vec<PopStBlsNpcLiqSold>,
    pub payout: f64,
    pub rounded_payout: f64,
    pub new_adena: f64,
}

#[napi]
pub fn pop_st_bls_plan_npc_liquidation(
    state_adena: Option<f64>,
    inventory_items: Vec<PopStBlsNpcLiqInvItem>,
    candidates: Vec<PopStBlsNpcLiqCandidate>,
) -> PopStBlsNpcLiquidationOutput {
    let inv: Vec<NpcLiqInvItem> = inventory_items
        .into_iter()
        .map(|i| NpcLiqInvItem {
            self_id: i.self_id.unwrap_or(0.0),
            amount: i.amount.unwrap_or(0.0),
            equipped_count: i.equipped_count.unwrap_or(0.0),
            sale_free_amount: i.sale_free_amount.unwrap_or(0.0),
            is_arrow: i.is_arrow.unwrap_or(false),
            arrow_sale_amount: i.arrow_sale_amount.unwrap_or(0.0),
            instances: i
                .instances
                .unwrap_or_default()
                .into_iter()
                .map(|inst| NpcLiqInstance {
                    id: inst.id.unwrap_or(0.0),
                    equipped: inst.equipped.unwrap_or(false),
                    enchant: inst.enchant.unwrap_or(0.0),
                })
                .collect(),
        })
        .collect();
    let cands: Vec<NpcLiqCandidate> = candidates
        .into_iter()
        .map(|c| NpcLiqCandidate {
            self_id: c.self_id.unwrap_or(0.0),
            count: c.count.unwrap_or(0.0),
            npc_price: c.npc_price.unwrap_or(0.0),
            enchant: c.enchant.unwrap_or(0.0),
            has_object_ids: c.has_object_ids.unwrap_or(false),
            object_ids: c.object_ids.unwrap_or_default(),
            blocked: c.blocked.unwrap_or(false),
        })
        .collect();
    let res = bot_life_state_core::plan_npc_liquidation(
        state_adena.unwrap_or(0.0),
        &inv,
        &cands,
    );
    PopStBlsNpcLiquidationOutput {
        removals: res
            .removals
            .into_iter()
            .map(|r| PopStBlsNpcLiqRemoval {
                self_id: r.self_id,
                enchant: r.enchant,
                count: r.count,
                has_object_ids: r.has_object_ids,
                object_ids: r.object_ids,
            })
            .collect(),
        sold: res
            .sold
            .into_iter()
            .map(|s| PopStBlsNpcLiqSold {
                self_id: s.self_id,
                amount: s.amount,
                price: s.price,
            })
            .collect(),
        payout: res.payout,
        rounded_payout: res.rounded_payout,
        new_adena: res.new_adena,
    }
}

// ===========================================================================
// 3. Target Combat Telemetry & Cold Resolve Plan
// ===========================================================================

#[napi(object)]
pub struct PopStBlsTargetCombatEntry {
    pub key: String,
    pub resolves: Option<f64>,
    pub defeated: Option<f64>,
    pub target_kills: Option<f64>,
    pub interruptions: Option<f64>,
    pub last_resolved_at: Option<f64>,
}

#[napi(object)]
pub struct PopStBlsTargetCombatInput {
    pub target_on_spot: Option<f64>,
    pub target_npc_id: Option<f64>,
    pub fought_npc_ids: Option<Vec<f64>>,
    pub aggregate: Option<bool>,
    pub population_telemetry_owner: Option<bool>,
    pub timestamp: Option<f64>,
    pub prev_target_npc_id: Option<f64>,
    pub prev_resolves: Option<f64>,
    pub prev_defeated: Option<f64>,
    pub prev_target_kills: Option<f64>,
    pub prev_interruptions: Option<f64>,
    pub prev_last_resolved_at: Option<f64>,
    pub population_targets: Option<Vec<PopStBlsTargetCombatEntry>>,
}

#[napi(object)]
pub struct PopStBlsTargetCombatEntryOutput {
    pub key: String,
    pub resolves: f64,
    pub defeated: f64,
    pub target_kills: f64,
    pub interruptions: f64,
    pub last_resolved_at: f64,
}

#[napi(object)]
pub struct PopStBlsTargetCombatOutput {
    pub target_npc_id: f64,
    pub resolves: f64,
    pub defeated: f64,
    pub target_kills: f64,
    pub interruptions: f64,
    pub last_resolved_at: f64,
    pub last_defeated_npc_ids: Vec<f64>,
    pub population_targets: Vec<PopStBlsTargetCombatEntryOutput>,
}

fn map_tc_input(input: PopStBlsTargetCombatInput) -> TargetCombatInput {
    TargetCombatInput {
        target_on_spot: input.target_on_spot.unwrap_or(0.0),
        target_npc_id: input.target_npc_id.unwrap_or(0.0),
        fought_npc_ids: input.fought_npc_ids.unwrap_or_default(),
        aggregate: input.aggregate.unwrap_or(false),
        population_telemetry_owner: input.population_telemetry_owner.unwrap_or(false),
        timestamp: input.timestamp.unwrap_or(0.0),
        prev_target_npc_id: input.prev_target_npc_id.unwrap_or(0.0),
        prev_resolves: input.prev_resolves.unwrap_or(0.0),
        prev_defeated: input.prev_defeated.unwrap_or(0.0),
        prev_target_kills: input.prev_target_kills.unwrap_or(0.0),
        prev_interruptions: input.prev_interruptions.unwrap_or(0.0),
        prev_last_resolved_at: input.prev_last_resolved_at.unwrap_or(0.0),
        population_targets: input
            .population_targets
            .unwrap_or_default()
            .into_iter()
            .map(|e| TargetCombatEntry {
                key: e.key,
                resolves: e.resolves.unwrap_or(0.0),
                defeated: e.defeated.unwrap_or(0.0),
                target_kills: e.target_kills.unwrap_or(0.0),
                interruptions: e.interruptions.unwrap_or(0.0),
                last_resolved_at: e.last_resolved_at.unwrap_or(0.0),
            })
            .collect(),
    }
}

fn map_tc_output(res: bot_life_state_core::TargetCombatOutput) -> PopStBlsTargetCombatOutput {
    PopStBlsTargetCombatOutput {
        target_npc_id: res.target_npc_id,
        resolves: res.resolves,
        defeated: res.defeated,
        target_kills: res.target_kills,
        interruptions: res.interruptions,
        last_resolved_at: res.last_resolved_at,
        last_defeated_npc_ids: res.last_defeated_npc_ids,
        population_targets: res
            .population_targets
            .into_iter()
            .map(|e| PopStBlsTargetCombatEntryOutput {
                key: e.key,
                resolves: e.resolves,
                defeated: e.defeated,
                target_kills: e.target_kills,
                interruptions: e.interruptions,
                last_resolved_at: e.last_resolved_at,
            })
            .collect(),
    }
}

#[napi]
pub fn pop_st_bls_target_combat_telemetry(
    input: PopStBlsTargetCombatInput,
) -> Option<PopStBlsTargetCombatOutput> {
    bot_life_state_core::target_combat_telemetry(&map_tc_input(input)).map(map_tc_output)
}

#[napi(object)]
pub struct PopStBlsMaterializedItemQty {
    pub self_id: Option<f64>,
    pub amount: Option<f64>,
}

#[napi(object)]
pub struct PopStBlsSummonMatInput {
    pub key: String,
    pub stock_amount: Option<f64>,
    pub patch_remaining: Option<f64>,
}

#[napi(object)]
pub struct PopStBlsShotStockInput {
    pub self_id: Option<f64>,
    pub state_amount: Option<f64>,
    pub patch_remaining: Option<f64>,
}

#[napi(object)]
pub struct PopStBlsPrepareResolveInput {
    pub now_ms: Option<f64>,
    pub opt_timestamp: Option<f64>,
    pub opt_written_at: Option<f64>,
    pub prev_level: Option<f64>,
    pub progression_level: Option<f64>,
    pub exp_accepted: Option<f64>,
    pub prev_sp: Option<f64>,
    pub mat_sp: Option<f64>,
    pub prev_adena: Option<f64>,
    pub mat_adena: Option<f64>,
    pub mat_items: Option<Vec<PopStBlsMaterializedItemQty>>,
    pub prev_deaths: Option<f64>,
    pub patch_death_count: Option<f64>,
    pub patch_activity: Option<String>,
    pub state_activity: Option<String>,
    pub debug_died: Option<bool>,
    pub has_restore_exp_percent: Option<bool>,
    pub has_clear_death_exp: Option<bool>,
    pub prev_fights_won: Option<f64>,
    pub debug_wins: Option<f64>,
    pub prev_fights_resolved: Option<f64>,
    pub debug_fights: Option<f64>,
    pub prev_exp_earned: Option<f64>,
    pub prev_sp_earned: Option<f64>,
    pub prev_adena_earned: Option<f64>,
    pub has_patched_travel: Option<bool>,
    pub target_combat: Option<PopStBlsTargetCombatInput>,
    pub summon_materials: Option<Vec<PopStBlsSummonMatInput>>,
    pub shot_actions: Option<f64>,
    pub shot_primary_id: Option<f64>,
    pub shot_per_action: Option<f64>,
    pub shot_stocks: Option<Vec<PopStBlsShotStockInput>>,
    pub prev_last_hot_at: Option<f64>,
    pub prev_activity_started_at: Option<f64>,
    pub done_at: Option<f64>,
    pub result_next_resolve_at: Option<f64>,
    pub known_profile_level: Option<f64>,
    pub known_profile_class_id: Option<f64>,
    pub current_class_id: Option<f64>,
    pub has_planted_tree: Option<bool>,
    pub events_len: Option<u32>,
}

#[napi(object)]
pub struct PopStBlsSummonMatUpdate {
    pub key: String,
    pub amount: f64,
}

#[napi(object)]
pub struct PopStBlsItemCountUpdate {
    pub self_id: f64,
    pub count: f64,
}

#[napi(object)]
pub struct PopStBlsPrepareResolveOutput {
    pub timestamp: f64,
    pub written_at: f64,
    pub new_death: bool,
    pub death_action: u32,
    pub death_delta: f64,
    pub next_deaths: f64,
    pub sp: f64,
    pub materialized_adena_items: f64,
    pub adena: f64,
    pub fights_won: f64,
    pub fights_resolved: f64,
    pub exp_earned: f64,
    pub sp_earned: f64,
    pub adena_earned: f64,
    pub clear_travel: bool,
    pub next_activity: String,
    pub needs_level_up_vitals: bool,
    pub clear_party_request: bool,
    pub last_hot_at: Option<f64>,
    pub activity_started_at: Option<f64>,
    pub last_resolved_at: f64,
    pub next_resolve_at: f64,
    pub target_combat: Option<PopStBlsTargetCombatOutput>,
    pub summon_material_updates: Vec<PopStBlsSummonMatUpdate>,
    pub shot_spent: Vec<PopStBlsItemCountUpdate>,
    pub base_needs_class_progression: bool,
    pub critical_base: bool,
}

#[napi]
pub fn pop_st_bls_prepare_resolve_plan(
    input: PopStBlsPrepareResolveInput,
) -> PopStBlsPrepareResolveOutput {
    let tc_in = map_tc_input(input.target_combat.unwrap_or(PopStBlsTargetCombatInput {
        target_on_spot: None,
        target_npc_id: None,
        fought_npc_ids: None,
        aggregate: None,
        population_telemetry_owner: None,
        timestamp: None,
        prev_target_npc_id: None,
        prev_resolves: None,
        prev_defeated: None,
        prev_target_kills: None,
        prev_interruptions: None,
        prev_last_resolved_at: None,
        population_targets: None,
    }));
    let res = bot_life_state_core::prepare_resolve_plan(&PrepareResolveInput {
        now_ms: input.now_ms.unwrap_or(0.0),
        opt_timestamp: input.opt_timestamp,
        opt_written_at: input.opt_written_at,
        prev_level: input.prev_level.unwrap_or(1.0),
        progression_level: input.progression_level.unwrap_or(1.0),
        exp_accepted: input.exp_accepted.unwrap_or(0.0),
        prev_sp: input.prev_sp.unwrap_or(0.0),
        mat_sp: input.mat_sp.unwrap_or(0.0),
        prev_adena: input.prev_adena.unwrap_or(0.0),
        mat_adena: input.mat_adena.unwrap_or(0.0),
        mat_items: input
            .mat_items
            .unwrap_or_default()
            .into_iter()
            .map(|i| MaterializedItemQty {
                self_id: i.self_id.unwrap_or(0.0),
                amount: i.amount.unwrap_or(0.0),
            })
            .collect(),
        prev_deaths: input.prev_deaths.unwrap_or(0.0),
        patch_death_count: input.patch_death_count,
        patch_activity: input.patch_activity,
        state_activity: input.state_activity.unwrap_or_else(|| "hunting".to_string()),
        debug_died: input.debug_died.unwrap_or(false),
        has_restore_exp_percent: input.has_restore_exp_percent.unwrap_or(false),
        has_clear_death_exp: input.has_clear_death_exp.unwrap_or(false),
        prev_fights_won: input.prev_fights_won.unwrap_or(0.0),
        debug_wins: input.debug_wins.unwrap_or(0.0),
        prev_fights_resolved: input.prev_fights_resolved.unwrap_or(0.0),
        debug_fights: input.debug_fights.unwrap_or(0.0),
        prev_exp_earned: input.prev_exp_earned.unwrap_or(0.0),
        prev_sp_earned: input.prev_sp_earned.unwrap_or(0.0),
        prev_adena_earned: input.prev_adena_earned.unwrap_or(0.0),
        has_patched_travel: input.has_patched_travel.unwrap_or(false),
        target_combat: tc_in,
        summon_materials: input
            .summon_materials
            .unwrap_or_default()
            .into_iter()
            .map(|m| SummonMatInput {
                key: m.key,
                stock_amount: m.stock_amount.unwrap_or(0.0),
                patch_remaining: m.patch_remaining,
            })
            .collect(),
        shot_actions: input.shot_actions.unwrap_or(0.0),
        shot_primary_id: input.shot_primary_id.unwrap_or(0.0),
        shot_per_action: input.shot_per_action.unwrap_or(0.0),
        shot_stocks: input
            .shot_stocks
            .unwrap_or_default()
            .into_iter()
            .map(|s| ShotStockInput {
                self_id: s.self_id.unwrap_or(0.0),
                state_amount: s.state_amount.unwrap_or(0.0),
                patch_remaining: s.patch_remaining,
            })
            .collect(),
        prev_last_hot_at: input.prev_last_hot_at,
        prev_activity_started_at: input.prev_activity_started_at,
        done_at: input.done_at,
        result_next_resolve_at: input.result_next_resolve_at,
        known_profile_level: input.known_profile_level.unwrap_or(0.0),
        known_profile_class_id: input.known_profile_class_id,
        current_class_id: input.current_class_id.unwrap_or(0.0),
        has_planted_tree: input.has_planted_tree.unwrap_or(false),
        events_len: input.events_len.unwrap_or(0) as usize,
    });
    PopStBlsPrepareResolveOutput {
        timestamp: res.timestamp,
        written_at: res.written_at,
        new_death: res.new_death,
        death_action: res.death_action as u32,
        death_delta: res.death_delta,
        next_deaths: res.next_deaths,
        sp: res.sp,
        materialized_adena_items: res.materialized_adena_items,
        adena: res.adena,
        fights_won: res.fights_won,
        fights_resolved: res.fights_resolved,
        exp_earned: res.exp_earned,
        sp_earned: res.sp_earned,
        adena_earned: res.adena_earned,
        clear_travel: res.clear_travel,
        next_activity: res.next_activity,
        needs_level_up_vitals: res.needs_level_up_vitals,
        clear_party_request: res.clear_party_request,
        last_hot_at: res.last_hot_at,
        activity_started_at: res.activity_started_at,
        last_resolved_at: res.last_resolved_at,
        next_resolve_at: res.next_resolve_at,
        target_combat: res.target_combat.map(map_tc_output),
        summon_material_updates: res
            .summon_material_updates
            .into_iter()
            .map(|u| PopStBlsSummonMatUpdate {
                key: u.key,
                amount: u.amount,
            })
            .collect(),
        shot_spent: res
            .shot_spent
            .into_iter()
            .map(|u| PopStBlsItemCountUpdate {
                self_id: u.self_id,
                count: u.count,
            })
            .collect(),
        base_needs_class_progression: res.base_needs_class_progression,
        critical_base: res.critical_base,
    }
}

// ===========================================================================
// 5. Area Canonicalization
// ===========================================================================

#[napi(object)]
pub struct PopStBlsVec3Loc {
    pub loc_x: Option<f64>,
    pub loc_y: Option<f64>,
    pub loc_z: Option<f64>,
}

fn map_vec3(v: Option<PopStBlsVec3Loc>) -> Option<Vec3Loc> {
    v.and_then(|loc| {
        Some(Vec3Loc {
            x: loc.loc_x?,
            y: loc.loc_y?,
            z: loc.loc_z?,
        })
    })
}

#[napi(object)]
pub struct PopStBlsCanonicalizeAreaInput {
    pub character_id: Option<f64>,
    pub activity: Option<String>,
    pub has_party: Option<bool>,
    pub current_region: Option<String>,
    pub canonical_area_id: Option<String>,
    pub loc: Option<PopStBlsVec3Loc>,
    pub current_spot_center: Option<PopStBlsVec3Loc>,
    pub area_id: Option<String>,
    pub area_name: Option<String>,
    pub has_market_return: Option<bool>,
    pub market_return_region: Option<String>,
    pub market_return_loc: Option<PopStBlsVec3Loc>,
    pub return_spot_center: Option<PopStBlsVec3Loc>,
    pub return_area_name: Option<String>,
    pub has_travel: Option<bool>,
    pub travel_region: Option<String>,
    pub travel_to: Option<PopStBlsVec3Loc>,
    pub travel_from: Option<PopStBlsVec3Loc>,
    pub travel_spot_center: Option<PopStBlsVec3Loc>,
    pub travel_area_name: Option<String>,
    pub prev_next_resolve_at: Option<f64>,
    pub timestamp: Option<f64>,
}

#[napi(object)]
pub struct PopStBlsCanonicalizeAreaOutput {
    pub changed: bool,
    pub set_canonical_area_id: Option<String>,
    pub next_current_region: Option<String>,
    pub update_current_loc: bool,
    pub update_travel_from: bool,
    pub update_market_return: bool,
    pub market_return_region: Option<String>,
    pub update_market_return_loc: bool,
    pub update_travel: bool,
    pub travel_region: Option<String>,
    pub update_travel_to_loc: bool,
    pub prompt_solo_replan: bool,
    pub next_resolve_at: Option<f64>,
}

#[napi]
pub fn pop_st_bls_canonicalize_area(
    input: PopStBlsCanonicalizeAreaInput,
) -> PopStBlsCanonicalizeAreaOutput {
    let res = bot_life_state_core::canonicalize_area(&CanonicalizeAreaInput {
        character_id: input.character_id.unwrap_or(0.0),
        activity: input.activity.unwrap_or_default(),
        has_party: input.has_party.unwrap_or(false),
        current_region: input.current_region.unwrap_or_default(),
        canonical_area_id: input.canonical_area_id.unwrap_or_default(),
        loc: map_vec3(input.loc),
        current_spot_center: map_vec3(input.current_spot_center),
        area_id: input.area_id,
        area_name: input.area_name,
        has_market_return: input.has_market_return.unwrap_or(false),
        market_return_region: input.market_return_region.unwrap_or_default(),
        market_return_loc: map_vec3(input.market_return_loc),
        return_spot_center: map_vec3(input.return_spot_center),
        return_area_name: input.return_area_name,
        has_travel: input.has_travel.unwrap_or(false),
        travel_region: input.travel_region.unwrap_or_default(),
        travel_to: map_vec3(input.travel_to),
        travel_from: map_vec3(input.travel_from),
        travel_spot_center: map_vec3(input.travel_spot_center),
        travel_area_name: input.travel_area_name,
        prev_next_resolve_at: input.prev_next_resolve_at.unwrap_or(0.0),
        timestamp: input.timestamp.unwrap_or(0.0),
    });
    PopStBlsCanonicalizeAreaOutput {
        changed: res.changed,
        set_canonical_area_id: res.set_canonical_area_id,
        next_current_region: res.next_current_region,
        update_current_loc: res.update_current_loc,
        update_travel_from: res.update_travel_from,
        update_market_return: res.update_market_return,
        market_return_region: res.market_return_region,
        update_market_return_loc: res.update_market_return_loc,
        update_travel: res.update_travel,
        travel_region: res.travel_region,
        update_travel_to_loc: res.update_travel_to_loc,
        prompt_solo_replan: res.prompt_solo_replan,
        next_resolve_at: res.next_resolve_at,
    }
}
