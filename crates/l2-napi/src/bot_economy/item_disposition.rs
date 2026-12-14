//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_economy_core::item_disposition` (`NativeItemDisposition`, `botEcoDisp*`).
//! Zero global mutable state, zero `unsafe`, zero `.unwrap()` / `.expect()` / `panic!()`.

use l2_bot_economy_core::item_disposition::{
    cap_deferred_inputs, collected_equipment_inputs, equipment_input_plan,
    equipment_material_amounts, gnome_stock, grade_index, inventory_slot_count, kit_gear,
    npc_liquidation_candidates, open_sale_kinds, production_input_amounts,
    protected_starter_loot_amount, recipe_input_amounts, reserved_combination_amounts,
    reserved_craft_amounts, reserved_equipment_amounts, retained_equipment_amounts,
    sale_candidates, sale_free_amount, sale_reservations, sale_retry_holds, sale_seen,
    sale_summary, skill_book_sale_candidates, solo_sale_slot_limit, stored_equipment_amounts,
    unreserved_actor_item_indices, unused_arrow_candidates, warehouse_candidates,
    ActiveWarehousePlan, ActorItemInput, BoardBuyLine, CatalogItemTemplate, CraftDepositKind,
    CraftProviderInput, EquipmentPlanInput, EventStockConfig, GnomeStockRow, InventoryInstance,
    InventoryItemInput, ItemDispositionCatalog, PlanMaterialInput, ProductionStateInput,
    RecipeDispositionAction, RecipeEntry, RecipeMaterial, RecipeType, ReservedEquipmentInput,
    RetainedChainEntry, SaleCandidate, SaleOptions, SaleSeen, SaleStateInput, StoredWarehouseRow,
    TemplateOverride, UnsealInput, UpgradeCandidateEntry, WarehouseCandidatesInput,
};
use napi_derive::napi;
use std::collections::{HashMap, HashSet};

const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;

#[inline]
fn f64_to_i64_or_zero(v: f64) -> i64 {
    if v.is_finite() && v.fract() == 0.0 && v.abs() <= MAX_SAFE_INT_F64 {
        v as i64
    } else {
        0
    }
}

#[inline]
fn f64_to_u32_or_zero(v: f64) -> u32 {
    if v.is_finite() && v.fract() == 0.0 && v >= 0.0 && v <= f64::from(u32::MAX) {
        v as u32
    } else {
        0
    }
}

// ============================================================================
// Shared JS <-> Core Conversion Structs
// ============================================================================

#[napi(object)]
pub struct JsCatalogItemTemplate {
    pub self_id: u32,
    pub name: String,
    pub kind: String,
    pub class2: Option<i32>,
    pub price: f64,
    pub mass: f64,
    pub stackable: Option<bool>,
    pub rank: String,
    pub slot: u32,
    pub cristals: f64,
}

impl From<JsCatalogItemTemplate> for CatalogItemTemplate {
    fn from(v: JsCatalogItemTemplate) -> Self {
        Self {
            self_id: v.self_id,
            name: v.name,
            kind: v.kind,
            class2: v.class2,
            price: v.price,
            mass: v.mass,
            stackable: v.stackable,
            rank: v.rank,
            slot: v.slot,
            cristals: v.cristals,
        }
    }
}

#[napi(object)]
pub struct JsRecipeMaterial {
    pub self_id: u32,
    pub amount: f64,
}

#[napi(object)]
pub struct JsRecipeEntry {
    pub recipe_id: u32,
    pub recipe_item_id: u32,
    pub product_id: u32,
    pub product_count: f64,
    pub recipe_type: String,
    pub materials: Vec<JsRecipeMaterial>,
}

impl From<JsRecipeEntry> for RecipeEntry {
    fn from(v: JsRecipeEntry) -> Self {
        let recipe_type = match v.recipe_type.as_str() {
            "dwarven" => RecipeType::Dwarven,
            "common" => RecipeType::Common,
            "blacksmith_exchange" => RecipeType::BlacksmithExchange,
            _ => RecipeType::Other,
        };
        Self {
            recipe_id: v.recipe_id,
            recipe_item_id: v.recipe_item_id,
            product_id: v.product_id,
            product_count: v.product_count,
            recipe_type,
            materials: v
                .materials
                .into_iter()
                .map(|m| RecipeMaterial {
                    self_id: m.self_id,
                    amount: m.amount,
                })
                .collect(),
        }
    }
}

#[napi(object)]
pub struct JsNpcPriceRow {
    pub self_id: u32,
    pub price: f64,
}

#[napi(object)]
pub struct JsUnsealPair {
    pub source_id: u32,
    pub product_id: u32,
}

#[napi(object)]
pub struct JsIdAmount {
    pub self_id: u32,
    pub amount: f64,
}

fn pairs_to_map(pairs: Vec<JsIdAmount>) -> HashMap<u32, f64> {
    let mut map = HashMap::with_capacity(pairs.len());
    for pair in pairs {
        map.insert(pair.self_id, pair.amount);
    }
    map
}

fn map_to_pairs(map: HashMap<u32, f64>) -> Vec<JsIdAmount> {
    let mut out: Vec<JsIdAmount> = map
        .into_iter()
        .map(|(self_id, amount)| JsIdAmount { self_id, amount })
        .collect();
    out.sort_by_key(|p| p.self_id);
    out
}

#[napi(object)]
#[derive(Clone, Copy)]
pub struct JsEventStockConfig {
    pub is_bot_account: bool,
    pub christmas_event_enabled: bool,
    pub seven_signs_bot_participation: bool,
}

impl From<JsEventStockConfig> for EventStockConfig {
    fn from(v: JsEventStockConfig) -> Self {
        Self {
            is_bot_account: v.is_bot_account,
            christmas_event_enabled: v.christmas_event_enabled,
            seven_signs_bot_participation: v.seven_signs_bot_participation,
        }
    }
}

#[napi(object)]
#[derive(Clone, Copy)]
pub struct JsGnomeStockRow {
    pub cost: f64,
    pub ceiling: Option<f64>,
}

impl From<JsGnomeStockRow> for GnomeStockRow {
    fn from(v: JsGnomeStockRow) -> Self {
        Self {
            cost: v.cost,
            ceiling: v.ceiling,
        }
    }
}

impl From<GnomeStockRow> for JsGnomeStockRow {
    fn from(v: GnomeStockRow) -> Self {
        Self {
            cost: v.cost,
            ceiling: v.ceiling,
        }
    }
}

#[napi(object)]
pub struct JsGnomeStockEntry {
    pub self_id: u32,
    pub cost: f64,
    pub ceiling: Option<f64>,
}

#[napi(object)]
pub struct JsInventoryInstance {
    pub id: f64,
    pub enchant: f64,
    pub amount: f64,
    pub equipped: bool,
}

#[napi(object)]
pub struct JsTemplateOverride {
    pub kind: String,
    pub name: String,
    pub price: f64,
}

fn template_override_from(ovr: Option<&JsTemplateOverride>) -> Option<TemplateOverride<'_>> {
    ovr.map(|o| TemplateOverride {
        kind: &o.kind,
        name: &o.name,
        price: o.price,
    })
}

#[napi(object)]
pub struct JsInventoryItemInput {
    pub self_id: u32,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub template_kind: Option<String>,
    pub template_price: Option<f64>,
    pub rank: Option<String>,
    pub amount: f64,
    pub enchant: f64,
    pub stackable: Option<bool>,
    pub equipped: bool,
    pub equipped_count: Option<f64>,
    pub instances: Option<Vec<JsInventoryInstance>>,
    pub npc_comparable: Option<bool>,
    pub starter_mob_loot_amount: f64,
    pub protected: bool,
    pub accepted_customer: bool,
    pub assigned_clan: bool,
    pub available: Option<bool>,
    pub protected_amount: f64,
    pub reserved_amount: f64,
}

impl From<JsInventoryItemInput> for InventoryItemInput {
    fn from(v: JsInventoryItemInput) -> Self {
        Self {
            self_id: v.self_id,
            name: v.name,
            kind: v.kind,
            template_kind: v.template_kind,
            template_price: v.template_price,
            rank: v.rank,
            amount: v.amount,
            enchant: v.enchant,
            stackable: v.stackable,
            equipped: v.equipped,
            equipped_count: v.equipped_count,
            instances: v.instances.map(|list| {
                list.into_iter()
                    .map(|inst| InventoryInstance {
                        id: f64_to_i64_or_zero(inst.id),
                        enchant: inst.enchant,
                        amount: inst.amount,
                        equipped: inst.equipped,
                    })
                    .collect()
            }),
            npc_comparable: v.npc_comparable,
            starter_mob_loot_amount: v.starter_mob_loot_amount,
            protected: v.protected,
            accepted_customer: v.accepted_customer,
            assigned_clan: v.assigned_clan,
            available: v.available,
            protected_amount: v.protected_amount,
            reserved_amount: v.reserved_amount,
        }
    }
}

fn inv_vec_to_map(items: Vec<JsInventoryItemInput>) -> HashMap<u32, InventoryItemInput> {
    let mut map = HashMap::with_capacity(items.len());
    for item in items {
        let converted = InventoryItemInput::from(item);
        map.insert(converted.self_id, converted);
    }
    map
}

#[napi(object)]
pub struct JsRecipeDispositionAction {
    pub action: String,
    pub reason: String,
    pub recipe_id: Option<u32>,
}

#[napi(object)]
pub struct JsRecipeInfoMeta {
    pub recipe_id: u32,
    pub product_id: u32,
    pub product_rank: String,
}

#[napi(object)]
pub struct JsSaleSlotsResult {
    pub slots: f64,
    pub load: f64,
}

#[napi(object)]
pub struct JsClearingRow {
    pub self_id: u32,
    pub enchant: f64,
    pub count: f64,
    pub object_ids: Option<Vec<f64>>,
    pub slots: f64,
    pub value: f64,
}

#[napi(object)]
pub struct JsBoardBuyLine {
    pub self_id: u32,
    pub owner_id: f64,
    pub price: f64,
    pub count: f64,
}

fn board_lines_to_map(lines: Vec<JsBoardBuyLine>) -> HashMap<u32, Vec<BoardBuyLine>> {
    let mut map: HashMap<u32, Vec<BoardBuyLine>> = HashMap::new();
    for line in lines {
        map.entry(line.self_id).or_default().push(BoardBuyLine {
            owner_id: f64_to_i64_or_zero(line.owner_id),
            price: line.price,
            count: line.count,
        });
    }
    map
}

#[napi(object)]
pub struct JsSaleSeen {
    pub items: Vec<u32>,
    pub buyers: Option<Vec<Vec<f64>>>,
}

impl From<JsSaleSeen> for SaleSeen {
    fn from(v: JsSaleSeen) -> Self {
        Self {
            items: v.items,
            buyers: v.buyers.map(|rows| {
                rows.into_iter()
                    .map(|pair| {
                        [
                            pair.first().copied().unwrap_or(0.0),
                            pair.get(1).copied().unwrap_or(0.0),
                        ]
                    })
                    .collect()
            }),
        }
    }
}

impl From<SaleSeen> for JsSaleSeen {
    fn from(v: SaleSeen) -> Self {
        Self {
            items: v.items,
            buyers: v
                .buyers
                .map(|rows| rows.into_iter().map(|p| vec![p[0], p[1]]).collect()),
        }
    }
}

#[napi(object)]
pub struct JsInventoryCleanupNeed {
    pub reason: String,
    pub slots: f64,
    pub npc_only_slots: f64,
    pub surplus_gear_slots: Option<f64>,
    pub limit: f64,
}

#[napi(object)]
pub struct JsCraftProviderEntry {
    pub recipe_id: u32,
    pub public_station: bool,
    pub known: bool,
    pub workshop: bool,
}

#[napi(object)]
pub struct JsPlanMaterialInput {
    pub self_id: u32,
    pub amount: f64,
    pub owned: Option<f64>,
}

#[napi(object)]
pub struct JsUnsealInput {
    pub source_id: u32,
    pub product_id: u32,
}

#[napi(object)]
pub struct JsEquipmentPlanInput {
    pub status: String,
    pub reason: String,
    pub strategy: String,
    pub target_self_id: u32,
    pub recipe_id: u32,
    pub clan_goal_clan_id: u32,
    pub is_luxury_exchange: bool,
    pub has_combine: bool,
    pub combine_result_id: u32,
    pub combine_requirements: Vec<JsIdAmount>,
    pub materials: Vec<JsPlanMaterialInput>,
    pub crystal_preparation_materials: Vec<JsIdAmount>,
    pub craft_providers: Vec<JsCraftProviderEntry>,
    pub component_recipes: Vec<JsIdAmount>,
    pub held_inputs: Option<Vec<JsIdAmount>>,
    pub unseal: Option<JsUnsealInput>,
}

impl From<JsEquipmentPlanInput> for EquipmentPlanInput {
    fn from(v: JsEquipmentPlanInput) -> Self {
        Self {
            status: v.status,
            reason: v.reason,
            strategy: v.strategy,
            target_self_id: v.target_self_id,
            recipe_id: v.recipe_id,
            clan_goal_clan_id: v.clan_goal_clan_id,
            is_luxury_exchange: v.is_luxury_exchange,
            has_combine: v.has_combine,
            combine_result_id: v.combine_result_id,
            combine_requirements: v
                .combine_requirements
                .into_iter()
                .map(|r| (r.self_id, r.amount))
                .collect(),
            materials: v
                .materials
                .into_iter()
                .map(|m| PlanMaterialInput {
                    self_id: m.self_id,
                    amount: m.amount,
                    owned: m.owned,
                })
                .collect(),
            crystal_preparation_materials: v
                .crystal_preparation_materials
                .into_iter()
                .map(|r| (r.self_id, r.amount))
                .collect(),
            craft_providers: v
                .craft_providers
                .into_iter()
                .map(|p| {
                    (
                        p.recipe_id,
                        CraftProviderInput {
                            public_station: p.public_station,
                            known: p.known,
                            workshop: p.workshop,
                        },
                    )
                })
                .collect(),
            component_recipes: v
                .component_recipes
                .into_iter()
                .map(|r| (r.self_id, f64_to_u32_or_zero(r.amount)))
                .collect(),
            held_inputs: v.held_inputs.map(pairs_to_map),
            unseal: v.unseal.map(|u| UnsealInput {
                source_id: u.source_id,
                product_id: u.product_id,
            }),
        }
    }
}

#[napi(object)]
pub struct JsPlanActivation {
    pub status: String,
    pub strategy: String,
}

#[napi(object)]
pub struct JsProductionStateInput {
    pub shot_preparing_at: Option<f64>,
    pub shot_preparing_recipe_id: u32,
    pub shot_preparing_batches: f64,
    pub shot_preparing_crystal_gear: u32,
    pub wealth_craft_buying: bool,
    pub wealth_craft_at: Option<f64>,
    pub wealth_craft_recipe_id: u32,
    pub wealth_craft_batches: f64,
    pub series_recipe_id: u32,
    pub series_retained_batches: f64,
    pub shot_recipe_demand_recipe_id: Option<u32>,
    pub shot_recipe_demand_item_id: Option<u32>,
}

impl From<JsProductionStateInput> for ProductionStateInput {
    fn from(v: JsProductionStateInput) -> Self {
        let shot_recipe_demand = match (v.shot_recipe_demand_recipe_id, v.shot_recipe_demand_item_id)
        {
            (Some(rid), Some(iid)) if rid > 0 && iid > 0 => Some((rid, iid)),
            _ => None,
        };
        Self {
            shot_preparing_at: v.shot_preparing_at,
            shot_preparing_recipe_id: v.shot_preparing_recipe_id,
            shot_preparing_batches: f64_to_i64_or_zero(v.shot_preparing_batches),
            shot_preparing_crystal_gear: v.shot_preparing_crystal_gear,
            wealth_craft_buying: v.wealth_craft_buying,
            wealth_craft_at: v.wealth_craft_at,
            wealth_craft_recipe_id: v.wealth_craft_recipe_id,
            wealth_craft_batches: f64_to_i64_or_zero(v.wealth_craft_batches),
            series_recipe_id: v.series_recipe_id,
            series_retained_batches: f64_to_i64_or_zero(v.series_retained_batches),
            shot_recipe_demand,
        }
    }
}

#[napi(object)]
pub struct JsStoredWarehouseRow {
    pub self_id: u32,
    pub amount: f64,
    pub reserved_amount: f64,
}

fn stored_wh_to_map(rows: Vec<JsStoredWarehouseRow>) -> HashMap<u32, StoredWarehouseRow> {
    let mut map = HashMap::with_capacity(rows.len());
    for row in rows {
        map.insert(
            row.self_id,
            StoredWarehouseRow {
                amount: row.amount,
                reserved_amount: row.reserved_amount,
            },
        );
    }
    map
}

#[napi(object)]
pub struct JsStoredEquipmentAmounts {
    pub primary: Vec<JsIdAmount>,
    pub retained: Vec<JsIdAmount>,
}

#[napi(object)]
pub struct JsUpgradeCandidateEntry {
    pub self_id: u32,
    pub slot: u32,
    pub rank: u32,
    pub score: f64,
    pub equipped: bool,
    pub amount: f64,
    pub suitable: bool,
}

impl From<JsUpgradeCandidateEntry> for UpgradeCandidateEntry {
    fn from(v: JsUpgradeCandidateEntry) -> Self {
        Self {
            self_id: v.self_id,
            slot: v.slot,
            rank: v.rank.min(u8::MAX as u32) as u8,
            score: v.score,
            equipped: v.equipped,
            amount: v.amount,
            suitable: v.suitable,
        }
    }
}

#[napi(object)]
pub struct JsRetainedChainEntry {
    pub plan: JsEquipmentPlanInput,
    pub target_eligible: bool,
    pub clan_craft_override: Option<Vec<JsIdAmount>>,
}

fn retained_chain_to_core(entries: Vec<JsRetainedChainEntry>) -> Vec<RetainedChainEntry> {
    entries
        .into_iter()
        .map(|e| {
            (
                EquipmentPlanInput::from(e.plan),
                e.target_eligible,
                e.clan_craft_override.map(pairs_to_map),
            )
        })
        .collect()
}

#[napi(object)]
pub struct JsReservedEquipmentInput {
    pub inventory: Vec<JsInventoryItemInput>,
    pub primary_plan: Option<JsEquipmentPlanInput>,
    pub primary_target_eligible: bool,
    pub primary_clan_craft_override: Option<Vec<JsIdAmount>>,
    pub retained_chain: Vec<JsRetainedChainEntry>,
    pub stored_warehouse: Vec<JsStoredWarehouseRow>,
    pub stock_included: bool,
    pub upgrade_entries: Vec<JsUpgradeCandidateEntry>,
    pub henna_dye: Option<JsIdAmount>,
    pub prepared_amounts: Vec<JsIdAmount>,
    pub required_book_ids: Vec<u32>,
    pub clan_reserved: Vec<JsIdAmount>,
    pub include_craft: bool,
    pub include_clan: bool,
}

struct OwnedReservedEquipment {
    inventory: HashMap<u32, InventoryItemInput>,
    primary_plan: Option<EquipmentPlanInput>,
    primary_target_eligible: bool,
    primary_clan_craft_override: Option<HashMap<u32, f64>>,
    retained_chain: Vec<RetainedChainEntry>,
    stored_warehouse: HashMap<u32, StoredWarehouseRow>,
    stock_included: bool,
    upgrade_entries: Vec<UpgradeCandidateEntry>,
    henna_dye: Option<(u32, f64)>,
    prepared_amounts: HashMap<u32, f64>,
    required_book_ids: Vec<u32>,
    clan_reserved: HashMap<u32, f64>,
    include_craft: bool,
    include_clan: bool,
}

impl From<JsReservedEquipmentInput> for OwnedReservedEquipment {
    fn from(v: JsReservedEquipmentInput) -> Self {
        Self {
            inventory: inv_vec_to_map(v.inventory),
            primary_plan: v.primary_plan.map(EquipmentPlanInput::from),
            primary_target_eligible: v.primary_target_eligible,
            primary_clan_craft_override: v.primary_clan_craft_override.map(pairs_to_map),
            retained_chain: retained_chain_to_core(v.retained_chain),
            stored_warehouse: stored_wh_to_map(v.stored_warehouse),
            stock_included: v.stock_included,
            upgrade_entries: v
                .upgrade_entries
                .into_iter()
                .map(UpgradeCandidateEntry::from)
                .collect(),
            henna_dye: v.henna_dye.map(|d| (d.self_id, d.amount)),
            prepared_amounts: pairs_to_map(v.prepared_amounts),
            required_book_ids: v.required_book_ids,
            clan_reserved: pairs_to_map(v.clan_reserved),
            include_craft: v.include_craft,
            include_clan: v.include_clan,
        }
    }
}

impl OwnedReservedEquipment {
    fn as_input(&self) -> ReservedEquipmentInput<'_> {
        ReservedEquipmentInput {
            inventory: &self.inventory,
            primary_plan: self.primary_plan.as_ref(),
            primary_target_eligible: self.primary_target_eligible,
            primary_clan_craft_override: self.primary_clan_craft_override.as_ref(),
            retained_chain: &self.retained_chain,
            stored_warehouse: &self.stored_warehouse,
            stock_included: self.stock_included,
            upgrade_entries: &self.upgrade_entries,
            henna_dye: self.henna_dye,
            prepared_amounts: &self.prepared_amounts,
            required_book_ids: &self.required_book_ids,
            clan_reserved: &self.clan_reserved,
            include_craft: self.include_craft,
            include_clan: self.include_clan,
        }
    }
}

#[napi(object)]
pub struct JsSaleOptions {
    pub unlimited: bool,
    pub limit: Option<u32>,
    pub only_npc: bool,
    pub presence_only: bool,
    pub now_ms: f64,
    pub prepared_reservations: Option<Vec<JsIdAmount>>,
    pub production_kit: Option<Vec<JsIdAmount>>,
    pub extra_reserved: Option<Vec<JsIdAmount>>,
    pub kept_amounts: Option<Vec<JsIdAmount>>,
}

impl From<JsSaleOptions> for SaleOptions {
    fn from(v: JsSaleOptions) -> Self {
        Self {
            unlimited: v.unlimited,
            limit: v.limit.map(|n| n as usize),
            only_npc: v.only_npc,
            presence_only: v.presence_only,
            now_ms: v.now_ms,
            prepared_reservations: v.prepared_reservations.map(pairs_to_map),
            production_kit: v.production_kit.map(pairs_to_map),
            extra_reserved: v.extra_reserved.map(pairs_to_map),
            kept_amounts: v.kept_amounts.map(pairs_to_map),
        }
    }
}

#[napi(object)]
pub struct JsSaleStateInput {
    pub character_id: f64,
    pub in_siege: bool,
    pub level: u32,
    pub economy_rate: f64,
    pub blood_mark_max_price: f64,
    pub event_cfg: JsEventStockConfig,
    pub inventory: Vec<JsInventoryItemInput>,
    pub personal_shot_id: u32,
    pub shot_craft_product_id: Option<u32>,
    pub shot_craft_unit_price: f64,
    pub clan_market_demand_item_id: Option<u32>,
    pub clan_market_demand_max_price: Option<f64>,
    pub clan_material_demand: Vec<JsIdAmount>,
    pub clan_reserved: Vec<JsIdAmount>,
    pub henna_dye: Option<JsIdAmount>,
    pub craft_hold: Vec<Vec<JsIdAmount>>,
    pub arrow_sales: Vec<JsIdAmount>,
    pub potion_target: f64,
    pub shot_kept: Vec<JsIdAmount>,
    pub production: JsProductionStateInput,
    pub reserved_equipment_input: Option<JsReservedEquipmentInput>,
}

#[napi(object)]
pub struct JsSaleCandidate {
    pub self_id: u32,
    pub name: String,
    pub kind: String,
    pub rank: String,
    pub count: f64,
    pub enchant: f64,
    pub npc_comparable: bool,
    pub price: f64,
    pub base_price: f64,
    pub object_id: Option<f64>,
    pub object_ids: Option<Vec<f64>>,
}

impl From<SaleCandidate> for JsSaleCandidate {
    fn from(c: SaleCandidate) -> Self {
        Self {
            self_id: c.self_id,
            name: c.name,
            kind: c.kind,
            rank: c.rank,
            count: c.count,
            enchant: c.enchant,
            npc_comparable: c.npc_comparable,
            price: c.price,
            base_price: c.base_price,
            object_id: c.object_id.map(|id| id as f64),
            object_ids: c
                .object_ids
                .map(|ids| ids.into_iter().map(|id| id as f64).collect()),
        }
    }
}

impl From<JsSaleCandidate> for SaleCandidate {
    fn from(c: JsSaleCandidate) -> Self {
        Self {
            self_id: c.self_id,
            name: c.name,
            kind: c.kind,
            rank: c.rank,
            count: c.count,
            enchant: c.enchant,
            npc_comparable: c.npc_comparable,
            price: c.price,
            base_price: c.base_price,
            object_id: c.object_id.map(f64_to_i64_or_zero),
            object_ids: c
                .object_ids
                .map(|ids| ids.into_iter().map(f64_to_i64_or_zero).collect()),
        }
    }
}

#[napi(object)]
pub struct JsSaleCandidatesOutcome {
    pub candidates: Vec<JsSaleCandidate>,
    pub has_any: bool,
}

#[napi(object)]
pub struct JsLiquidationCandidate {
    pub candidate: JsSaleCandidate,
    pub npc_price: f64,
}

#[napi(object)]
pub struct JsSaleSummary {
    pub item_count: f64,
    pub market_value: f64,
}

#[napi(object)]
pub struct JsActiveWarehousePlan {
    pub target_self_id: u32,
    pub paused: bool,
    pub stage_ready: bool,
    pub key_input_ids: Vec<u32>,
    pub equipment_plan: JsEquipmentPlanInput,
    pub equipment_target_eligible: bool,
    pub clan_craft_override: Option<Vec<JsIdAmount>>,
}

impl From<JsActiveWarehousePlan> for ActiveWarehousePlan {
    fn from(v: JsActiveWarehousePlan) -> Self {
        Self {
            target_self_id: v.target_self_id,
            paused: v.paused,
            stage_ready: v.stage_ready,
            key_input_ids: v.key_input_ids.into_iter().collect(),
            equipment_plan: EquipmentPlanInput::from(v.equipment_plan),
            equipment_target_eligible: v.equipment_target_eligible,
            clan_craft_override: v.clan_craft_override.map(pairs_to_map),
        }
    }
}

#[napi(object)]
pub struct JsWarehouseCandidatesInput {
    pub adventurer: bool,
    pub warehouse_ready: bool,
    pub event_cfg: JsEventStockConfig,
    pub inventory: Vec<JsInventoryItemInput>,
    pub stored_warehouse: Vec<JsStoredWarehouseRow>,
    pub active_plan: Option<JsActiveWarehousePlan>,
    pub primary_plan: Option<JsEquipmentPlanInput>,
    pub primary_target_eligible: bool,
    pub primary_clan_craft_override: Option<Vec<JsIdAmount>>,
    pub retained_chain: Vec<JsRetainedChainEntry>,
    pub production: JsProductionStateInput,
    pub now_ms: f64,
    pub clan_reserved: Vec<JsIdAmount>,
    pub clan_material_demand: Vec<JsIdAmount>,
    pub gnome_stocks: Vec<JsGnomeStockEntry>,
    pub reserved_equipment_input: Option<JsReservedEquipmentInput>,
}

#[napi(object)]
pub struct JsWarehouseCandidate {
    pub self_id: u32,
    pub amount: f64,
    pub craft_deposit_target: Option<u32>,
    pub craft_deposit_kind: Option<String>,
}

#[napi(object)]
pub struct JsActorItemInput {
    pub self_id: u32,
    pub amount: f64,
    pub equipped: bool,
}

// ============================================================================
// Per-Isolate NativeItemDisposition Catalog
// ============================================================================

/// Per-isolate item disposition catalog synced lazily per static datapack revision.
#[napi]
pub struct NativeItemDisposition {
    catalog: ItemDispositionCatalog,
}

#[napi]
impl NativeItemDisposition {
    #[napi(constructor)]
    pub fn new(
        items: Vec<JsCatalogItemTemplate>,
        recipes: Vec<JsRecipeEntry>,
        starter_item_ids: Vec<u32>,
        skill_book_ids: Vec<u32>,
    ) -> Self {
        let catalog = ItemDispositionCatalog::new(
            items.into_iter().map(CatalogItemTemplate::from),
            recipes.into_iter().map(RecipeEntry::from),
            starter_item_ids,
            skill_book_ids,
        );
        Self { catalog }
    }

    #[napi]
    pub fn set_npc_prices(&mut self, rows: Vec<JsNpcPriceRow>) {
        self.catalog
            .set_npc_prices(rows.into_iter().map(|r| (r.self_id, r.price)));
    }

    #[napi]
    pub fn set_acquisition_sources(
        &mut self,
        admitted_item_ids: Vec<u32>,
        allowed_recipe_ids: Vec<u32>,
    ) {
        self.catalog
            .set_acquisition_sources(admitted_item_ids, allowed_recipe_ids);
    }

    #[napi]
    pub fn set_unseal_pairs(&mut self, pairs: Vec<JsUnsealPair>) {
        self.catalog
            .set_unseal_pairs(pairs.into_iter().map(|p| (p.source_id, p.product_id)));
    }

    #[napi]
    pub fn set_enchant_scroll_ids(&mut self, ids: Vec<u32>) {
        self.catalog.set_enchant_scroll_ids(ids);
    }

    #[napi]
    pub fn set_override_recipes(&mut self, recipes: Vec<JsRecipeEntry>) {
        self.catalog
            .set_override_recipes(recipes.into_iter().map(RecipeEntry::from).collect());
    }

    // ------------------------------------------------------------------------
    // Static Predicates & Catalog Queries
    // ------------------------------------------------------------------------

    #[napi]
    pub fn base_price(&self, self_id: u32) -> f64 {
        self.catalog.base_price(self_id)
    }

    #[napi]
    pub fn is_quest_item(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        item_template_kind: Option<String>,
        template_override: Option<JsTemplateOverride>,
    ) -> bool {
        self.catalog.is_quest_item_with(
            self_id,
            item_kind.as_deref(),
            item_template_kind.as_deref(),
            template_override_from(template_override.as_ref()),
        )
    }

    #[napi]
    pub fn is_clan_progression_item(&self, self_id: u32) -> bool {
        self.catalog.is_clan_progression_item(self_id)
    }

    #[napi]
    pub fn is_grade_crystal(&self, self_id: u32) -> bool {
        self.catalog.is_grade_crystal(self_id)
    }

    #[napi]
    pub fn is_recipe_item(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        item_name: Option<String>,
        template_override: Option<JsTemplateOverride>,
    ) -> bool {
        self.catalog.is_recipe_item_with(
            self_id,
            item_kind.as_deref(),
            item_name.as_deref(),
            template_override_from(template_override.as_ref()),
        )
    }

    #[napi]
    pub fn recipe_info_meta(&self, self_id: u32) -> Option<JsRecipeInfoMeta> {
        let info = self.catalog.recipe_info(self_id)?;
        Some(JsRecipeInfoMeta {
            recipe_id: info.recipe.recipe_id,
            product_id: info.recipe.product_id,
            product_rank: info.product_rank.to_string(),
        })
    }

    #[napi]
    pub fn recipe_product_rank(&self, self_id: u32) -> String {
        self.catalog.recipe_product_rank(self_id)
    }

    #[napi]
    pub fn is_equipment_item(&self, self_id: u32, item_kind: Option<String>) -> bool {
        self.catalog
            .is_equipment_item(self_id, item_kind.as_deref())
    }

    #[napi]
    pub fn is_starter_equipment(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        template_override: Option<JsTemplateOverride>,
    ) -> bool {
        self.catalog.is_starter_equipment_with(
            self_id,
            item_kind.as_deref(),
            template_override_from(template_override.as_ref()),
        )
    }

    #[napi]
    pub fn is_skill_book_item(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        item_name: Option<String>,
        item_template_kind: Option<String>,
        template_override: Option<JsTemplateOverride>,
    ) -> bool {
        self.catalog.is_skill_book_item_with(
            self_id,
            item_kind.as_deref(),
            item_name.as_deref(),
            item_template_kind.as_deref(),
            template_override_from(template_override.as_ref()),
        )
    }

    #[napi]
    pub fn is_below_c_grade(&self, self_id: u32) -> bool {
        self.catalog.is_below_c_grade(self_id)
    }

    #[napi]
    pub fn is_shot_recipe_item(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        item_name: Option<String>,
    ) -> bool {
        self.catalog
            .is_shot_recipe_item(self_id, item_kind.as_deref(), item_name.as_deref())
    }

    #[napi]
    pub fn is_market_recipe_item(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        item_name: Option<String>,
    ) -> bool {
        self.catalog
            .is_market_recipe_item(self_id, item_kind.as_deref(), item_name.as_deref())
    }

    #[napi]
    pub fn is_spare_consumable(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        template_override: Option<JsTemplateOverride>,
    ) -> bool {
        self.catalog.is_spare_consumable_with(
            self_id,
            item_kind.as_deref(),
            template_override_from(template_override.as_ref()),
        )
    }

    #[napi]
    pub fn is_npc_only_item(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        item_name: Option<String>,
        item_template_kind: Option<String>,
        template_override: Option<JsTemplateOverride>,
    ) -> bool {
        self.catalog.is_npc_only_item_with(
            self_id,
            item_kind.as_deref(),
            item_name.as_deref(),
            item_template_kind.as_deref(),
            template_override_from(template_override.as_ref()),
        )
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn is_warehouse_candidate(
        &self,
        self_id: u32,
        amount: f64,
        equipped: bool,
        item_kind: Option<String>,
        item_name: Option<String>,
        item_template_kind: Option<String>,
        template_override: Option<JsTemplateOverride>,
    ) -> bool {
        self.catalog.is_warehouse_candidate_with(
            self_id,
            amount,
            equipped,
            item_kind.as_deref(),
            item_name.as_deref(),
            item_template_kind.as_deref(),
            template_override_from(template_override.as_ref()),
        )
    }

    #[napi]
    pub fn can_learn_recipe_meta(&self, self_id: u32) -> bool {
        self.catalog.can_learn_recipe_meta(self_id)
    }

    #[napi]
    pub fn recipe_disposition(
        &self,
        self_id: u32,
        item_kind: Option<String>,
        item_name: Option<String>,
        can_craft: bool,
        known_recipe_ids: Vec<u32>,
    ) -> Option<JsRecipeDispositionAction> {
        let known: HashSet<u32> = known_recipe_ids.into_iter().collect();
        let out = self.catalog.recipe_disposition(
            self_id,
            item_kind.as_deref(),
            item_name.as_deref(),
            can_craft,
            &known,
        )?;
        Some(match out {
            RecipeDispositionAction::Keep { reason } => JsRecipeDispositionAction {
                action: "keep".to_string(),
                reason: reason.to_string(),
                recipe_id: None,
            },
            RecipeDispositionAction::Market { reason } => JsRecipeDispositionAction {
                action: "market".to_string(),
                reason: reason.to_string(),
                recipe_id: None,
            },
            RecipeDispositionAction::Npc { reason } => JsRecipeDispositionAction {
                action: "npc".to_string(),
                reason: reason.to_string(),
                recipe_id: None,
            },
            RecipeDispositionAction::Learn { reason, recipe_id } => JsRecipeDispositionAction {
                action: "learn".to_string(),
                reason: reason.to_string(),
                recipe_id: Some(recipe_id),
            },
        })
    }

    // ------------------------------------------------------------------------
    // Gnome Consignment & Pricing
    // ------------------------------------------------------------------------

    #[napi]
    pub fn gnome_ask(&self, row: Option<JsGnomeStockRow>, self_id: u32, price: f64) -> f64 {
        let core_row = row.map(GnomeStockRow::from);
        self.catalog.gnome_ask(core_row.as_ref(), self_id, price)
    }

    #[napi]
    pub fn gnome_floor(&self, row: Option<JsGnomeStockRow>, self_id: u32) -> f64 {
        let core_row = row.map(GnomeStockRow::from);
        self.catalog.gnome_floor(core_row.as_ref(), self_id)
    }

    #[napi]
    pub fn price_for(
        &self,
        character_id: f64,
        shot_craft_product_id: Option<u32>,
        shot_craft_unit_price: f64,
        item: JsInventoryItemInput,
        economy_rate: f64,
    ) -> f64 {
        let item_in = InventoryItemInput::from(item);
        self.catalog.price_for(
            f64_to_i64_or_zero(character_id),
            shot_craft_product_id,
            shot_craft_unit_price,
            &item_in,
            economy_rate,
        )
    }

    // ------------------------------------------------------------------------
    // Bag Slot Counts, Cleanup, Clearing & Board Retry
    // ------------------------------------------------------------------------

    #[napi]
    pub fn sale_slots(
        &self,
        inventory: Vec<JsInventoryItemInput>,
        tried_items: Vec<u32>,
        candidates: Vec<JsSaleCandidate>,
    ) -> JsSaleSlotsResult {
        let inv_map = inv_vec_to_map(inventory);
        let tried: HashSet<u32> = tried_items.into_iter().collect();
        let cands: Vec<SaleCandidate> = candidates.into_iter().map(SaleCandidate::from).collect();
        let res = self.catalog.sale_slots(&inv_map, &tried, &cands);
        JsSaleSlotsResult {
            slots: res.slots,
            load: res.load,
        }
    }

    #[napi]
    pub fn npc_only_slot_count(
        &self,
        inventory: Vec<JsInventoryItemInput>,
        candidates: Vec<JsSaleCandidate>,
    ) -> f64 {
        let inv_map = inv_vec_to_map(inventory);
        let cands: Vec<SaleCandidate> = candidates.into_iter().map(SaleCandidate::from).collect();
        self.catalog.npc_only_slot_count(&inv_map, &cands)
    }

    #[napi]
    pub fn clearing_rows(
        &self,
        inventory: Vec<JsInventoryItemInput>,
        unlimited_candidates: Vec<JsSaleCandidate>,
    ) -> Vec<JsClearingRow> {
        let inv_map = inv_vec_to_map(inventory);
        let cands: Vec<SaleCandidate> = unlimited_candidates
            .into_iter()
            .map(SaleCandidate::from)
            .collect();
        self.catalog
            .clearing_rows(&inv_map, &cands)
            .into_iter()
            .map(|r| JsClearingRow {
                self_id: r.self_id,
                enchant: r.enchant,
                count: r.count,
                object_ids: r
                    .object_ids
                    .map(|ids| ids.into_iter().map(|id| id as f64).collect()),
                slots: r.slots,
                value: r.value,
            })
            .collect()
    }

    #[napi]
    pub fn cleanup_counted(&self, inventory: Vec<JsInventoryItemInput>, in_party: bool) -> bool {
        let inv: Vec<InventoryItemInput> = inventory
            .into_iter()
            .map(InventoryItemInput::from)
            .collect();
        self.catalog.cleanup_counted(inv.iter(), in_party)
    }

    #[napi]
    pub fn inventory_cleanup_need(
        &self,
        inventory: Vec<JsInventoryItemInput>,
        unlimited_candidates: Vec<JsSaleCandidate>,
        limit: f64,
        in_party: bool,
        retry_holds: bool,
        seen_items: Option<Vec<u32>>,
    ) -> Option<JsInventoryCleanupNeed> {
        let inv_map = inv_vec_to_map(inventory);
        let cands: Vec<SaleCandidate> = unlimited_candidates
            .into_iter()
            .map(SaleCandidate::from)
            .collect();
        let seen_set: Option<HashSet<u32>> = seen_items.map(|s| s.into_iter().collect());
        let need = self.catalog.inventory_cleanup_need(
            &inv_map,
            &cands,
            limit,
            in_party,
            retry_holds,
            seen_set.as_ref(),
        )?;
        Some(JsInventoryCleanupNeed {
            reason: need.reason.as_str().to_string(),
            slots: need.slots,
            npc_only_slots: need.npc_only_slots,
            surplus_gear_slots: need.surplus_gear_slots,
            limit: need.limit,
        })
    }

    #[napi]
    pub fn sale_seen(
        &self,
        retry_kinds: Vec<u32>,
        board_buy_lines: Option<Vec<JsBoardBuyLine>>,
        character_id: f64,
    ) -> JsSaleSeen {
        let board_map = board_buy_lines.map(board_lines_to_map);
        JsSaleSeen::from(sale_seen(
            &self.catalog,
            retry_kinds,
            board_map.as_ref(),
            f64_to_i64_or_zero(character_id),
        ))
    }

    #[napi]
    pub fn open_sale_kinds(
        &self,
        seen: Option<JsSaleSeen>,
        ids: Vec<u32>,
        board_buy_lines: Option<Vec<JsBoardBuyLine>>,
        character_id: f64,
    ) -> Vec<u32> {
        let core_seen = seen.map(SaleSeen::from);
        let board_map = board_buy_lines.map(board_lines_to_map);
        let mut out: Vec<u32> = open_sale_kinds(
            &self.catalog,
            core_seen.as_ref(),
            &ids,
            board_map.as_ref(),
            f64_to_i64_or_zero(character_id),
        )
        .into_iter()
        .collect();
        out.sort_unstable();
        out
    }

    #[napi]
    pub fn sale_retry_holds(
        &self,
        seen: Option<JsSaleSeen>,
        retry_kinds: Vec<u32>,
        board_buy_lines: Option<Vec<JsBoardBuyLine>>,
        character_id: f64,
    ) -> bool {
        let core_seen = seen.map(SaleSeen::from);
        let board_map = board_buy_lines.map(board_lines_to_map);
        sale_retry_holds(
            &self.catalog,
            core_seen.as_ref(),
            &retry_kinds,
            board_map.as_ref(),
            f64_to_i64_or_zero(character_id),
        )
    }

    // ------------------------------------------------------------------------
    // Equipment Plans, Reservations & Production Kits
    // ------------------------------------------------------------------------

    #[napi]
    pub fn equipment_input_plan(
        &self,
        plan: JsEquipmentPlanInput,
        target_eligible: bool,
    ) -> JsPlanActivation {
        let core_plan = EquipmentPlanInput::from(plan);
        let activated = equipment_input_plan(&self.catalog, &core_plan, target_eligible);
        JsPlanActivation {
            status: activated.status,
            strategy: activated.strategy,
        }
    }

    #[napi]
    pub fn reserved_craft_amounts(
        &self,
        plan: JsEquipmentPlanInput,
        inventory: Vec<JsInventoryItemInput>,
        clan_craft_override: Option<Vec<JsIdAmount>>,
    ) -> Vec<JsIdAmount> {
        let core_plan = EquipmentPlanInput::from(plan);
        let inv_map = inv_vec_to_map(inventory);
        let override_map = clan_craft_override.map(pairs_to_map);
        map_to_pairs(reserved_craft_amounts(
            &self.catalog,
            &core_plan,
            &inv_map,
            override_map.as_ref(),
        ))
    }

    #[napi]
    pub fn equipment_material_amounts(
        &self,
        inventory: Vec<JsInventoryItemInput>,
        original: JsEquipmentPlanInput,
        target_eligible: bool,
        include_craft: bool,
        clan_craft_override: Option<Vec<JsIdAmount>>,
    ) -> Vec<JsIdAmount> {
        let inv_map = inv_vec_to_map(inventory);
        let core_plan = EquipmentPlanInput::from(original);
        let override_map = clan_craft_override.map(pairs_to_map);
        map_to_pairs(equipment_material_amounts(
            &self.catalog,
            &inv_map,
            &core_plan,
            target_eligible,
            include_craft,
            override_map.as_ref(),
        ))
    }

    #[napi]
    pub fn collected_equipment_inputs(
        &self,
        inventory: Vec<JsInventoryItemInput>,
        plan: JsEquipmentPlanInput,
        target_eligible: bool,
        clan_craft_override: Option<Vec<JsIdAmount>>,
    ) -> Vec<JsIdAmount> {
        let inv_map = inv_vec_to_map(inventory);
        let core_plan = EquipmentPlanInput::from(plan);
        let override_map = clan_craft_override.map(pairs_to_map);
        map_to_pairs(collected_equipment_inputs(
            &self.catalog,
            &inv_map,
            &core_plan,
            target_eligible,
            override_map.as_ref(),
        ))
    }

    #[napi]
    pub fn recipe_input_amounts(&self, recipe_id: u32, batches: f64) -> Vec<JsIdAmount> {
        map_to_pairs(recipe_input_amounts(
            &self.catalog,
            recipe_id,
            f64_to_i64_or_zero(batches),
        ))
    }

    #[napi]
    pub fn production_input_amounts(
        &self,
        prod: JsProductionStateInput,
        timestamp: f64,
    ) -> Vec<JsIdAmount> {
        let core_prod = ProductionStateInput::from(prod);
        map_to_pairs(production_input_amounts(
            &self.catalog,
            &core_prod,
            timestamp,
        ))
    }

    #[napi]
    pub fn retained_equipment_amounts(
        &self,
        owner_cancelled: bool,
        retained_chain: Vec<JsRetainedChainEntry>,
        inventory: Vec<JsInventoryItemInput>,
    ) -> Vec<JsIdAmount> {
        let chain = retained_chain_to_core(retained_chain);
        let inv_map = inv_vec_to_map(inventory);
        map_to_pairs(retained_equipment_amounts(
            &self.catalog,
            owner_cancelled,
            &chain,
            &inv_map,
        ))
    }

    #[napi]
    pub fn stored_equipment_amounts(
        &self,
        inventory: Vec<JsInventoryItemInput>,
        stored: Vec<JsStoredWarehouseRow>,
        primary_plan: Option<JsEquipmentPlanInput>,
        primary_target_eligible: bool,
        primary_clan_override: Option<Vec<JsIdAmount>>,
        retained_chain: Vec<JsRetainedChainEntry>,
    ) -> JsStoredEquipmentAmounts {
        let inv_map = inv_vec_to_map(inventory);
        let wh_map = stored_wh_to_map(stored);
        let plan = primary_plan.map(EquipmentPlanInput::from);
        let override_map = primary_clan_override.map(pairs_to_map);
        let chain = retained_chain_to_core(retained_chain);
        let res = stored_equipment_amounts(
            &self.catalog,
            &inv_map,
            &wh_map,
            plan.as_ref(),
            primary_target_eligible,
            override_map.as_ref(),
            &chain,
        );
        JsStoredEquipmentAmounts {
            primary: map_to_pairs(res.primary),
            retained: map_to_pairs(res.retained),
        }
    }

    #[napi]
    pub fn reserved_equipment_amounts(&self, input: JsReservedEquipmentInput) -> Vec<JsIdAmount> {
        let owned = OwnedReservedEquipment::from(input);
        map_to_pairs(reserved_equipment_amounts(&self.catalog, &owned.as_input()))
    }

    #[napi]
    pub fn sale_reservations(
        &self,
        reserved_equipment: Vec<JsIdAmount>,
        prod: JsProductionStateInput,
        timestamp: f64,
        planned_kit: Option<Vec<JsIdAmount>>,
    ) -> Vec<JsIdAmount> {
        let eq_map = pairs_to_map(reserved_equipment);
        let core_prod = ProductionStateInput::from(prod);
        let kit_map = planned_kit.map(pairs_to_map);
        map_to_pairs(sale_reservations(
            &self.catalog,
            &eq_map,
            &core_prod,
            timestamp,
            kit_map.as_ref(),
        ))
    }

    // ------------------------------------------------------------------------
    // Candidate Builders, Free Amounts & Actor Filtering
    // ------------------------------------------------------------------------

    #[napi]
    pub fn unreserved_actor_item_indices(
        &self,
        event_cfg: JsEventStockConfig,
        reserved: Vec<JsIdAmount>,
        items: Vec<JsActorItemInput>,
    ) -> Vec<u32> {
        let cfg = EventStockConfig::from(event_cfg);
        let res_map = pairs_to_map(reserved);
        let actor_items: Vec<ActorItemInput> = items
            .into_iter()
            .map(|i| ActorItemInput {
                self_id: i.self_id,
                amount: i.amount,
                equipped: i.equipped,
            })
            .collect();
        unreserved_actor_item_indices(&self.catalog, &cfg, &res_map, &actor_items)
            .into_iter()
            .map(|idx| idx as u32)
            .collect()
    }

    #[napi]
    pub fn protected_starter_loot_amount(
        &self,
        item: JsInventoryItemInput,
        kind: String,
    ) -> f64 {
        let inv_item = InventoryItemInput::from(item);
        protected_starter_loot_amount(&self.catalog, &inv_item, &kind)
    }

    #[napi]
    pub fn sale_free_amount(
        &self,
        event_cfg: JsEventStockConfig,
        item: JsInventoryItemInput,
        reserved: Vec<JsIdAmount>,
        clan_material_demand: Vec<JsIdAmount>,
    ) -> f64 {
        let cfg = EventStockConfig::from(event_cfg);
        let inv_item = InventoryItemInput::from(item);
        let res_map = pairs_to_map(reserved);
        let clan_map = pairs_to_map(clan_material_demand);
        sale_free_amount(&self.catalog, &cfg, &inv_item, &res_map, &clan_map)
    }

    #[napi]
    pub fn sale_candidates(
        &self,
        state: JsSaleStateInput,
        options: JsSaleOptions,
    ) -> JsSaleCandidatesOutcome {
        let inv_map = inv_vec_to_map(state.inventory);
        let clan_demand_map = pairs_to_map(state.clan_material_demand);
        let clan_res_map = pairs_to_map(state.clan_reserved);
        let arrow_map = pairs_to_map(state.arrow_sales);
        let shot_kept_map = pairs_to_map(state.shot_kept);
        let craft_hold: Vec<Vec<(u32, f64)>> = state
            .craft_hold
            .into_iter()
            .map(|row| row.into_iter().map(|r| (r.self_id, r.amount)).collect())
            .collect();
        let clan_market_demand = match (
            state.clan_market_demand_item_id,
            state.clan_market_demand_max_price,
        ) {
            (Some(id), Some(p)) if id > 0 => Some((id, p)),
            _ => None,
        };
        let owned_res = state
            .reserved_equipment_input
            .map(OwnedReservedEquipment::from);
        let core_state = SaleStateInput {
            character_id: f64_to_i64_or_zero(state.character_id),
            in_siege: state.in_siege,
            level: state.level,
            economy_rate: state.economy_rate,
            blood_mark_max_price: state.blood_mark_max_price,
            event_cfg: EventStockConfig::from(state.event_cfg),
            inventory: &inv_map,
            personal_shot_id: state.personal_shot_id,
            shot_craft_product_id: state.shot_craft_product_id,
            shot_craft_unit_price: state.shot_craft_unit_price,
            clan_market_demand,
            clan_material_demand: &clan_demand_map,
            clan_reserved: &clan_res_map,
            henna_dye: state.henna_dye.map(|d| (d.self_id, d.amount)),
            craft_hold: &craft_hold,
            arrow_sales: &arrow_map,
            potion_target: state.potion_target,
            shot_kept: &shot_kept_map,
            production: ProductionStateInput::from(state.production),
            reserved_equipment_input: owned_res.as_ref().map(OwnedReservedEquipment::as_input),
        };
        let core_opts = SaleOptions::from(options);
        let outcome = sale_candidates(&self.catalog, &core_state, &core_opts);
        JsSaleCandidatesOutcome {
            candidates: outcome
                .candidates
                .into_iter()
                .map(JsSaleCandidate::from)
                .collect(),
            has_any: outcome.has_any,
        }
    }

    #[napi]
    pub fn npc_liquidation_candidates(
        &self,
        unlimited_candidates: Vec<JsSaleCandidate>,
        max_unit_price: Option<f64>,
    ) -> Vec<JsLiquidationCandidate> {
        let cands: Vec<SaleCandidate> = unlimited_candidates
            .into_iter()
            .map(SaleCandidate::from)
            .collect();
        npc_liquidation_candidates(&self.catalog, &cands, max_unit_price)
            .into_iter()
            .map(|r| JsLiquidationCandidate {
                candidate: JsSaleCandidate::from(r.candidate),
                npc_price: r.npc_price,
            })
            .collect()
    }

    #[napi]
    pub fn unused_arrow_candidates(
        &self,
        unlimited_empty_kept_candidates: Vec<JsSaleCandidate>,
        has_unused_arrows: bool,
    ) -> Vec<JsLiquidationCandidate> {
        let cands: Vec<SaleCandidate> = unlimited_empty_kept_candidates
            .into_iter()
            .map(SaleCandidate::from)
            .collect();
        unused_arrow_candidates(&self.catalog, &cands, has_unused_arrows)
            .into_iter()
            .map(|r| JsLiquidationCandidate {
                candidate: JsSaleCandidate::from(r.candidate),
                npc_price: r.npc_price,
            })
            .collect()
    }

    #[napi]
    pub fn skill_book_sale_candidates(
        &self,
        inventory: Vec<JsInventoryItemInput>,
        unlimited_only_npc_candidates: Vec<JsSaleCandidate>,
    ) -> Vec<JsLiquidationCandidate> {
        let inv_map = inv_vec_to_map(inventory);
        let cands: Vec<SaleCandidate> = unlimited_only_npc_candidates
            .into_iter()
            .map(SaleCandidate::from)
            .collect();
        skill_book_sale_candidates(&self.catalog, &inv_map, &cands)
            .into_iter()
            .map(|r| JsLiquidationCandidate {
                candidate: JsSaleCandidate::from(r.candidate),
                npc_price: r.npc_price,
            })
            .collect()
    }

    #[napi]
    pub fn warehouse_candidates(
        &self,
        input: JsWarehouseCandidatesInput,
    ) -> Vec<JsWarehouseCandidate> {
        let inv_map = inv_vec_to_map(input.inventory);
        let stored_wh = stored_wh_to_map(input.stored_warehouse);
        let active_plan = input.active_plan.map(ActiveWarehousePlan::from);
        let primary_plan = input.primary_plan.map(EquipmentPlanInput::from);
        let primary_override = input.primary_clan_craft_override.map(pairs_to_map);
        let retained_chain = retained_chain_to_core(input.retained_chain);
        let clan_reserved = pairs_to_map(input.clan_reserved);
        let clan_material_demand = pairs_to_map(input.clan_material_demand);
        let mut gnome_stocks = HashMap::with_capacity(input.gnome_stocks.len());
        for g in input.gnome_stocks {
            gnome_stocks.insert(
                g.self_id,
                GnomeStockRow {
                    cost: g.cost,
                    ceiling: g.ceiling,
                },
            );
        }
        let owned_res = input
            .reserved_equipment_input
            .map(OwnedReservedEquipment::from);
        let core_in = WarehouseCandidatesInput {
            adventurer: input.adventurer,
            warehouse_ready: input.warehouse_ready,
            event_cfg: EventStockConfig::from(input.event_cfg),
            inventory: &inv_map,
            stored_warehouse: &stored_wh,
            active_plan: active_plan.as_ref(),
            primary_plan: primary_plan.as_ref(),
            primary_target_eligible: input.primary_target_eligible,
            primary_clan_craft_override: primary_override.as_ref(),
            retained_chain: &retained_chain,
            production: ProductionStateInput::from(input.production),
            now_ms: input.now_ms,
            clan_reserved: &clan_reserved,
            clan_material_demand: &clan_material_demand,
            gnome_stocks: &gnome_stocks,
            reserved_equipment_input: owned_res.as_ref().map(OwnedReservedEquipment::as_input),
        };
        warehouse_candidates(&self.catalog, &core_in)
            .into_iter()
            .map(|c| JsWarehouseCandidate {
                self_id: c.self_id,
                amount: c.amount,
                craft_deposit_target: c.craft_deposit_target,
                craft_deposit_kind: c.craft_deposit_kind.map(|k| match k {
                    CraftDepositKind::Active => "active".to_string(),
                    CraftDepositKind::Retained => "retained".to_string(),
                }),
            })
            .collect()
    }
}

// ============================================================================
// Stateless Helpers (`botEcoDisp*`)
// ============================================================================

#[napi]
pub fn bot_eco_disp_grade_index(rank: Option<String>) -> u32 {
    u32::from(grade_index(rank.as_deref()))
}

#[napi]
pub fn bot_eco_disp_gnome_stock(row: Option<JsGnomeStockRow>) -> Option<JsGnomeStockRow> {
    let core_row = row.map(GnomeStockRow::from);
    gnome_stock(core_row.as_ref()).map(JsGnomeStockRow::from)
}

#[napi]
pub fn bot_eco_disp_inventory_slot_count(
    inventory: Vec<JsInventoryItemInput>,
    skip: Option<Vec<u32>>,
) -> f64 {
    let inv: Vec<InventoryItemInput> = inventory
        .into_iter()
        .map(InventoryItemInput::from)
        .collect();
    let skip_set: Option<HashSet<u32>> = skip.map(|s| s.into_iter().collect());
    inventory_slot_count(inv.iter(), skip_set.as_ref())
}

#[napi]
pub fn bot_eco_disp_solo_sale_slot_limit(in_party: bool, retry_holds: bool) -> Option<f64> {
    solo_sale_slot_limit(in_party, retry_holds)
}

#[napi]
pub fn bot_eco_disp_reserved_combination_amounts(plan: JsEquipmentPlanInput) -> Vec<JsIdAmount> {
    let core_plan = EquipmentPlanInput::from(plan);
    map_to_pairs(reserved_combination_amounts(&core_plan))
}

#[napi]
pub fn bot_eco_disp_cap_deferred_inputs(
    original_status: String,
    original_reason: String,
    held_inputs: Option<Vec<JsIdAmount>>,
    amounts: Vec<JsIdAmount>,
) -> Vec<JsIdAmount> {
    let held_map = held_inputs.map(pairs_to_map);
    let amt_map = pairs_to_map(amounts);
    map_to_pairs(cap_deferred_inputs(
        &original_status,
        &original_reason,
        held_map.as_ref(),
        amt_map,
    ))
}

#[napi]
pub fn bot_eco_disp_kit_gear(prod: JsProductionStateInput, timestamp: f64) -> u32 {
    let core_prod = ProductionStateInput::from(prod);
    kit_gear(&core_prod, timestamp)
}

#[napi]
pub fn bot_eco_disp_kept_stock(
    inventory: Vec<JsInventoryItemInput>,
    level: u32,
    potion_target: f64,
    shot_kept: Vec<JsIdAmount>,
) -> Vec<JsIdAmount> {
    let inv_map = inv_vec_to_map(inventory);
    let shot_map = pairs_to_map(shot_kept);
    map_to_pairs(l2_bot_economy_core::item_disposition::kept_stock(
        &inv_map,
        level,
        potion_target,
        &shot_map,
    ))
}

#[napi]
pub fn bot_eco_disp_sale_summary(items: Vec<JsSaleCandidate>) -> JsSaleSummary {
    let cands: Vec<SaleCandidate> = items.into_iter().map(SaleCandidate::from).collect();
    let summary = sale_summary(cands);
    JsSaleSummary {
        item_count: summary.item_count,
        market_value: summary.market_value,
    }
}
