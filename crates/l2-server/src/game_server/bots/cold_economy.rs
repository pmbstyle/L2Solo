//! Layer 2 autonomous cold-bot crafting, Luxury Shop, dual-sword forging, and
//! NPC-shop gear progression.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex};

use l2_bot_economy_core::craft_shop_enchant::{
    category_of_kind, grade_for_level, EnchantGrade, ItemCategory,
};
use l2_bot_economy_core::merchant_stock::is_graded_shot;
use l2_c4_rules_core::is_magic_weapon;
use l2_cold_world_core::rates::{
    reward_group_roll, roll_drop_amount, roll_spoil_group, select_drop_item, RateProfile,
};
use l2_cold_world_core::rng::ColdRng;
use l2_items_core::dual_swords::STATIONS as DUAL_SWORD_STATIONS;
use l2_items_core::multisell::{
    fetch_for_npc, MultiSellEntry, ALEXANDRIA_NPC_ID, CRYSTAL_C_ID, CRYSTAL_D_ID,
    GALLADUCCI_NPC_ID,
};
use l2_items_core::npc_shop_buy_lists::{
    fetch_for_npc as fetch_npc_shop_for_npc, npc_ids as npc_shop_ids,
};
use l2_items_core::paperdoll::{
    is_pet_gear, plan_equip_with_last_slot, EquippedSlotItem, SLOT_ALLDRESS, SLOT_EAR_L,
    SLOT_EAR_R, SLOT_FINGER_L, SLOT_FINGER_R,
};
use l2_items_core::store_craft::{strip_recipe_scroll_material, DWARF_RACE};
use l2_wish_core::admit::{admit_gear, AdmitCandidate, AdmitParams, ArenaDescriptor};
use l2_wish_core::{PathKind, TripRow, WishPath, WishReq, MAX_NODES};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::game_server::kill_rewards::dropped_item_meta;
use crate::game_server::olympiad::{
    is_hero_circlet, is_hero_weapon_unenchantable, is_noblesse_tiara,
};
use crate::persistence::{
    AddItemSpec, ColdEconomyBotSnapshot, ColdLootBatchReport, EquipStateChange, ItemRecord,
    WorldStore,
};
use crate::warehouse_limits::inventory_capacity;

use super::bot_visibility::bot_grade_gear_specs;
use super::living_world::{class_lineage, is_seated_bot, BotState};

/// Canonical C4 Dualsword Craft Stamp item id.
pub const DUAL_CRAFT_STAMP_ID: u32 = 5126;
/// Default cadence between cold-bot gear economy review passes (ms).
pub const COLD_ECONOMY_REVIEW_INTERVAL_MS: i64 = 180_000;
/// Default maximum number of cold bots scanned per review pass.
pub const COLD_ECONOMY_MAX_PER_REVIEW: usize = 24;
/// Default maximum number of bots flushed per cold-hunting loot batch.
pub const COLD_LOOT_MAX_BOTS_PER_FLUSH: usize = 24;
/// Hard cap on item stacks emitted per cold-hunting loot batch flush.
pub const COLD_LOOT_MAX_SPECS_PER_FLUSH: usize = 96;
/// Hard cap on kills rolled per bot per cold-resolve window (bounds CPU on large dt).
pub const COLD_LOOT_MAX_KILLS_PER_RESOLVE: u64 = 200;

/// Epic raid-boss jewels excluded from autonomous cold-bot acquisition.
const EPIC_BOSS_JEWEL_IDS: &[u32] = &[6656, 6657, 6658, 6659, 6660, 6661, 6662];
/// All C4 crystal item ids (D/C/B/A/S); never purchased from fake NPC prices or granted freely.
const CRYSTAL_IDS: &[u32] = &[1458, 1459, 1460, 1461, 1462];
/// Dwarven base class id (`class_lineage` root for Artisans/Scavengers/etc.).
const DWARF_BASE_CLASS_ID: u32 = 53;
/// Dwarven Scavenger lineage root (`54` Scavenger -> `55` Bounty Hunter -> `117` Fortune Seeker).
const SCAVENGER_CLASS_ID: u32 = 54;
/// Mystic base class ids used as fallback when a bot has no weapon equipped.
const MYSTIC_BASE_CLASS_IDS: &[u32] = &[10, 25, 38, 49];
/// Default `admit_gear` caps matching bounded single-bot review passes.
const DEFAULT_GEAR_ROOTS_LIMIT: usize = 4;
const DEFAULT_GEAR_ROUNDS_LIMIT: usize = 4;
/// Bound on candidates submitted to `admit_gear` per bot (well below `MAX_ARENA_CANDIDATES`).
const MAX_ADMIT_CANDIDATES_PER_BOT: usize = 32;
/// Minimum stat score improvement required for a same-grade upgrade.
const MIN_SAME_GRADE_STAT_GAIN: f64 = 0.5;
/// Maximum non-stackable rows accepted from one cold-hunting flush (matches store limit).
const MAX_NON_STACKABLE_COLD_DROP: u64 = 148;
/// Cap on intermediate material crafts per cold-economy review pass.
const MAX_MATERIAL_CRAFTS_PER_REVIEW: usize = 8;
/// Cap on batch count for a single refined-material craft execution.
const MAX_MATERIAL_CRAFT_BATCH: i64 = 200;
/// Cap on recursion depth when resolving refined-material recipe DAGs.
const MAX_MATERIAL_DAG_DEPTH: usize = 4;

/// Intentional cold-simulation policy flags honoring Layer 2 design rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColdEconomyPolicy {
    /// Cold dwarves take graded soulshots/spiritshots on credit instead of crafting them.
    pub cold_dwarf_shots_on_credit: bool,
    /// Bots do not require C-grade crystals (`1459`) in the Luxury Shop (`7097`/`7098`).
    pub waive_luxury_c_crystals: bool,
    /// Bots do not require Dualsword Craft Stamps (`5126`) for crafting / dual-sword exchanges.
    pub waive_dual_craft_stamp: bool,
    /// Allow Luxury Shop D-grade crystal shortfalls to be paid in Adena using the
    /// loaded `Crystal: D-Grade (1458)` template price (consuming held D crystals first).
    /// Does not waive C-grade crystals when `waive_luxury_c_crystals` is `false`.
    pub luxury_d_crystal_adena_fallback: bool,
    /// Require 100% success-rate craft recipes during autonomous cold ticks unless disabled.
    pub deterministic_recipes_only: bool,
}

impl Default for ColdEconomyPolicy {
    fn default() -> Self {
        Self {
            cold_dwarf_shots_on_credit: true,
            waive_luxury_c_crystals: true,
            waive_dual_craft_stamp: true,
            luxury_d_crystal_adena_fallback: true,
            deterministic_recipes_only: true,
        }
    }
}

/// Real acquisition channel executed for a bot gear progression step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AcquisitionChannel {
    NpcShop,
    LuxuryShop,
    Craft,
    DualSwordCraft,
}

impl AcquisitionChannel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NpcShop => "npc_shop",
            Self::LuxuryShop => "luxury_shop",
            Self::Craft => "craft",
            Self::DualSwordCraft => "dual_sword_craft",
        }
    }
}

/// Static equipment metadata resolved from `LoadedWorldData`.
#[derive(Clone, Debug)]
struct GearItemDef {
    self_id: u32,
    name: String,
    kind: String,
    category: ItemCategory,
    grade: EnchantGrade,
    slot: u32,
    is_magic_weapon: bool,
    stat_score: f64,
}

/// Real NPC-shop gear offer built from `l2_items_core::npc_shop_buy_lists`.
#[derive(Clone, Debug)]
struct NpcShopGearDef {
    item: GearItemDef,
    price: i64,
}

/// Real Luxury Shop (`7097`/`7098`) offer built from `l2_items_core::multisell`.
#[derive(Clone, Debug)]
struct LuxuryGearDef {
    item: GearItemDef,
    list_id: u32,
    required: Vec<(u32, i64)>,
}

/// Real crafting recipe offer built from `LoadedWorldData::recipes_by_id`.
#[derive(Clone, Debug)]
struct CraftGearDef {
    item: GearItemDef,
    recipe_id: u32,
    materials: Vec<(u32, i64)>,
    success_rate: i32,
    /// Dropped/spoiled gear-specific key part (excludes crystals, Adena, NPC shop
    /// materials, and refined material recipe outputs).
    key_material_id: Option<u32>,
}

/// Real deterministic intermediate material recipe loaded from `LoadedWorldData::recipes_by_id`.
#[derive(Clone, Debug)]
struct MaterialCraftDef {
    product_id: u32,
    product_name: String,
    product_count: i64,
    recipe_id: u32,
    materials: Vec<(u32, i64)>,
}

/// Real dual-sword blacksmith offer built from `l2_items_core::multisell`.
#[derive(Clone, Debug)]
struct DualSwordGearDef {
    item: GearItemDef,
    required: Vec<(u32, i64)>,
}

/// Reusable cold-economy catalog derived strictly from loaded C4 world tables.
#[derive(Clone, Debug, Default)]
pub struct ColdGearCatalog {
    npc_shop: Vec<NpcShopGearDef>,
    luxury_shop: Vec<LuxuryGearDef>,
    craft_recipes: Vec<CraftGearDef>,
    material_recipes: Vec<MaterialCraftDef>,
    material_recipes_by_product: HashMap<u32, Vec<usize>>,
    npc_material_prices: HashMap<u32, i64>,
    dual_swords: Vec<DualSwordGearDef>,
    shot_recipe_count: usize,
    crystal_d_price: Option<i64>,
}

impl ColdGearCatalog {
    /// Builds a cold-economy catalog from loaded C4 items, recipes, NPC buy lists,
    /// Luxury Shop multisells (`7097`/`7098`), and Pushkin dual-sword combinations.
    pub fn build(world: &LoadedWorldData) -> Self {
        // Iterate every NPC shop buy list without pre-deduping by self_id so
        // multi-price gear keeps the conservative highest listed price across shops.
        let mut npc_shop_by_id: HashMap<u32, NpcShopGearDef> = HashMap::new();
        let mut non_gear_npc_ids: HashSet<u32> = HashSet::new();
        for npc_id in npc_shop_ids() {
            for entry in fetch_npc_shop_for_npc(npc_id) {
                let Ok(self_id) = u32::try_from(entry.self_id) else {
                    continue;
                };
                if non_gear_npc_ids.contains(&self_id) {
                    continue;
                }
                let raw_price = entry
                    .base_price
                    .filter(|p| p.is_finite() && *p >= 1.0)
                    .or_else(|| {
                        world
                            .static_world
                            .get_item(self_id)
                            .map(|t| t.price)
                            .filter(|p| p.is_finite() && *p >= 1.0)
                    });
                let Some(price) = raw_price.and_then(round_positive_price) else {
                    continue;
                };
                if let Some(existing) = npc_shop_by_id.get_mut(&self_id) {
                    existing.price = existing.price.max(price);
                    continue;
                }
                let Some(item) = resolve_gear_item_def(world, self_id) else {
                    non_gear_npc_ids.insert(self_id);
                    continue;
                };
                npc_shop_by_id.insert(self_id, NpcShopGearDef { item, price });
            }
        }
        let mut npc_shop: Vec<NpcShopGearDef> = npc_shop_by_id.into_values().collect();
        npc_shop.sort_by_key(|d| d.item.self_id);

        let mut luxury_shop = Vec::new();
        for list_id in [GALLADUCCI_NPC_ID, ALEXANDRIA_NPC_ID] {
            for entry in fetch_for_npc(list_id) {
                if let Some(def) = multisell_to_luxury_def(world, list_id, &entry) {
                    luxury_shop.push(def);
                }
            }
        }
        luxury_shop.sort_by_key(|d| (d.list_id, d.item.self_id));

        let mut craft_recipes = Vec::new();
        let mut shot_recipe_count = 0usize;
        for recipe in world.recipes_by_id.values() {
            if u32::try_from(recipe.product_id).is_ok_and(is_graded_shot) {
                shot_recipe_count += 1;
                continue;
            }
            if recipe.product_count != 1 {
                continue;
            }
            let (Ok(product_id), Ok(recipe_id), Ok(recipe_item_id)) = (
                u32::try_from(recipe.product_id),
                u32::try_from(recipe.recipe_id),
                u32::try_from(recipe.recipe_item_id),
            ) else {
                continue;
            };
            let Some(item) = resolve_gear_item_def(world, product_id) else {
                continue;
            };
            let raw_mats: Vec<(u32, i64)> = recipe
                .materials
                .iter()
                .filter_map(|m| {
                    let sid = u32::try_from(m.self_id).ok()?;
                    let amt = i64::from(m.amount);
                    (amt > 0).then_some((sid, amt))
                })
                .collect();
            let stripped = strip_recipe_scroll_material(recipe_item_id, &raw_mats);
            if stripped.is_empty() {
                continue;
            }
            craft_recipes.push(CraftGearDef {
                item,
                recipe_id,
                materials: stripped,
                success_rate: recipe.success_rate.clamp(0, 100),
                key_material_id: None,
            });
        }
        craft_recipes.sort_by_key(|d| (d.item.self_id, d.recipe_id));

        // Collect deterministic non-shot refined-material recipes reachable from gear
        // recipe dependencies so bots refine raw hunting drops into Steel/Cokes/Molds/etc.
        let mut needed_mats: HashSet<u32> = HashSet::new();
        for gear in &craft_recipes {
            for &(mat_id, _) in &gear.materials {
                if mat_id != ADENA_ITEM_ID && !CRYSTAL_IDS.contains(&mat_id) {
                    needed_mats.insert(mat_id);
                }
            }
        }
        let mut raw_mat_recipes: Vec<MaterialCraftDef> = Vec::new();
        for recipe in world.recipes_by_id.values() {
            if recipe.success_rate != 100 || recipe.product_count <= 0 {
                continue;
            }
            let (Ok(product_id), Ok(recipe_id), Ok(recipe_item_id)) = (
                u32::try_from(recipe.product_id),
                u32::try_from(recipe.recipe_id),
                u32::try_from(recipe.recipe_item_id),
            ) else {
                continue;
            };
            if product_id == 0
                || product_id == ADENA_ITEM_ID
                || CRYSTAL_IDS.contains(&product_id)
                || is_graded_shot(product_id)
                || resolve_gear_item_def(world, product_id).is_some()
            {
                continue;
            }
            let raw_mats: Vec<(u32, i64)> = recipe
                .materials
                .iter()
                .filter_map(|m| {
                    let sid = u32::try_from(m.self_id).ok()?;
                    let amt = i64::from(m.amount);
                    (amt > 0).then_some((sid, amt))
                })
                .collect();
            let stripped = strip_recipe_scroll_material(recipe_item_id, &raw_mats);
            if stripped.is_empty()
                || stripped.iter().any(|&(sid, _)| {
                    sid == product_id || sid == ADENA_ITEM_ID || CRYSTAL_IDS.contains(&sid)
                })
            {
                continue;
            }
            let (product_name, stackable, _) = dropped_item_meta(world, product_id);
            if !stackable {
                continue;
            }
            raw_mat_recipes.push(MaterialCraftDef {
                product_id,
                product_name,
                product_count: i64::from(recipe.product_count),
                recipe_id,
                materials: stripped,
            });
        }
        raw_mat_recipes.sort_by_key(|d| (d.product_id, d.recipe_id));
        let mut included_mat_ids: HashSet<u32> = HashSet::new();
        for _ in 0..MAX_MATERIAL_DAG_DEPTH {
            let mut added = false;
            for def in &raw_mat_recipes {
                if needed_mats.contains(&def.product_id) && included_mat_ids.insert(def.product_id) {
                    for &(mat_id, _) in &def.materials {
                        if mat_id != ADENA_ITEM_ID
                            && !CRYSTAL_IDS.contains(&mat_id)
                            && needed_mats.insert(mat_id)
                        {
                            added = true;
                        }
                    }
                }
            }
            if !added {
                break;
            }
        }
        let mut material_recipes = Vec::new();
        let mut material_recipes_by_product: HashMap<u32, Vec<usize>> = HashMap::new();
        for def in raw_mat_recipes {
            if !included_mat_ids.contains(&def.product_id) {
                continue;
            }
            let idx = material_recipes.len();
            material_recipes_by_product
                .entry(def.product_id)
                .or_default()
                .push(idx);
            material_recipes.push(def);
        }

        // Load real NPC-shop prices for craft materials (e.g., Gemstones D/C/B),
        // iterating every NPC shop buy list without pre-deduping by self_id so we
        // keep the conservative highest listed price and explicitly exclude Crystals.
        let mut npc_material_prices: HashMap<u32, i64> = HashMap::new();
        for npc_id in npc_shop_ids() {
            for entry in fetch_npc_shop_for_npc(npc_id) {
                let Ok(self_id) = u32::try_from(entry.self_id) else {
                    continue;
                };
                if self_id == ADENA_ITEM_ID
                    || CRYSTAL_IDS.contains(&self_id)
                    || !needed_mats.contains(&self_id)
                    || resolve_gear_item_def(world, self_id).is_some()
                {
                    continue;
                }
                let (_, stackable, _) = dropped_item_meta(world, self_id);
                if !stackable {
                    continue;
                }
                let raw_price = entry
                    .base_price
                    .filter(|p| p.is_finite() && *p >= 1.0)
                    .or_else(|| {
                        world
                            .static_world
                            .get_item(self_id)
                            .map(|t| t.price)
                            .filter(|p| p.is_finite() && *p >= 1.0)
                    });
                let Some(price) = raw_price.and_then(round_positive_price) else {
                    continue;
                };
                npc_material_prices
                    .entry(self_id)
                    .and_modify(|cur| *cur = (*cur).max(price))
                    .or_insert(price);
            }
        }

        for gear in &mut craft_recipes {
            gear.key_material_id = gear
                .materials
                .iter()
                .map(|&(mat_id, _)| mat_id)
                .find(|mat_id| {
                    *mat_id != ADENA_ITEM_ID
                        && !CRYSTAL_IDS.contains(mat_id)
                        && !npc_material_prices.contains_key(mat_id)
                        && !material_recipes_by_product.contains_key(mat_id)
                });
        }

        let mut dual_swords = Vec::new();
        let mut seen_dual = HashSet::new();
        for station in DUAL_SWORD_STATIONS {
            for entry in fetch_for_npc(station.npc_id as u32) {
                if entry.result.amount != 1 || !seen_dual.insert(entry.result.self_id) {
                    continue;
                }
                let Some(item) = resolve_gear_item_def(world, entry.result.self_id) else {
                    continue;
                };
                let Some(required) = aggregate_positive_requirements(&entry.required) else {
                    continue;
                };
                if required.is_empty() {
                    continue;
                }
                dual_swords.push(DualSwordGearDef { item, required });
            }
        }
        dual_swords.sort_by_key(|d| d.item.self_id);

        let crystal_d_price = world
            .static_world
            .get_item(CRYSTAL_D_ID)
            .map(|t| t.price)
            .filter(|p| p.is_finite() && *p >= 1.0)
            .and_then(round_positive_price);

        Self {
            npc_shop,
            luxury_shop,
            craft_recipes,
            material_recipes,
            material_recipes_by_product,
            npc_material_prices,
            dual_swords,
            shot_recipe_count,
            crystal_d_price,
        }
    }

    pub fn npc_shop_len(&self) -> usize {
        self.npc_shop.len()
    }

    pub fn luxury_shop_len(&self) -> usize {
        self.luxury_shop.len()
    }

    pub fn craft_recipes_len(&self) -> usize {
        self.craft_recipes.len()
    }

    #[cfg(test)]
    pub fn material_recipes_len(&self) -> usize {
        self.material_recipes.len()
    }

    #[cfg(test)]
    pub fn npc_material_prices_len(&self) -> usize {
        self.npc_material_prices.len()
    }

    pub fn dual_swords_len(&self) -> usize {
        self.dual_swords.len()
    }

    pub fn shot_recipe_count(&self) -> usize {
        self.shot_recipe_count
    }

    pub fn crystal_d_price(&self) -> Option<i64> {
        self.crystal_d_price
    }
}

/// Structured record emitted strictly for a real executed gear transition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColdGearTransition {
    pub character_id: i64,
    pub bot_name: String,
    pub channel: AcquisitionChannel,
    pub item_self_id: u32,
    pub item_name: String,
    pub previous_item_self_id: Option<u32>,
    pub slot: i32,
    pub equipped: bool,
    pub target_grade: EnchantGrade,
    pub adena_spent: i64,
    pub materials_consumed: Vec<(u32, i64)>,
    pub post_adena: i64,
    pub recipe_or_list_id: Option<u32>,
    pub wish_evaluations: u32,
    pub wish_rounds: u32,
}

/// Outcome of executing one planned cold-bot economy action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColdGearExecution {
    Upgraded(ColdGearTransition),
    CraftFailed {
        character_id: i64,
        bot_name: String,
        item_self_id: u32,
        recipe_or_list_id: Option<u32>,
        materials_consumed: Vec<(u32, i64)>,
        adena_spent: i64,
        post_adena: i64,
    },
}

/// Summary returned by [`tick_cold_gear_economy`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColdEconomyTickSummary {
    pub scanned: usize,
    pub eligible: usize,
    pub admitted_attempts: usize,
    pub transitions: Vec<ColdGearTransition>,
    pub gear_crafts: usize,
    pub dual_sword_crafts: usize,
    pub material_crafts: usize,
    pub failed_crafts: usize,
    pub skipped_dwarf_shot_recipes: usize,
    pub rejected_insufficient_funds: usize,
    pub rejected_insufficient_materials: usize,
    pub rejected_capacity: usize,
    pub rejected_ineligible: usize,
    pub snapshot_bots_loaded: usize,
    pub read_queries: usize,
    pub next_cursor: usize,
}

/// Aggregated pending cold-hunting kill record queued per bot before bulk drop/spoil persistence.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingColdKills {
    pub bot_id: i64,
    pub mob_id: u32,
    pub mob_level: f64,
    pub kills: u64,
    pub now_ms: i64,
}

/// Planned deterministic intermediate material refinement (e.g., Stem -> Braided Hemp -> Steel Mold).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedMaterialCraft {
    pub character_id: i64,
    pub recipe_id: u32,
    pub product_id: u32,
    pub product_name: String,
    pub product_amount: i64,
    pub materials_to_consume: Vec<(u32, i64)>,
}

/// Concrete, pre-validated cold-bot acquisition plan admitted by `l2_wish_core::admit::admit_gear`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedColdGearAction {
    pub character_id: i64,
    pub channel: AcquisitionChannel,
    pub item_self_id: u32,
    pub item_name: String,
    pub slot: u32,
    pub target_grade: EnchantGrade,
    pub previous_item_self_id: Option<u32>,
    pub adena_cost: i64,
    pub materials_to_consume: Vec<(u32, i64)>,
    pub refill_reserve: i64,
    pub recipe_or_list_id: Option<u32>,
    pub success_rate: i32,
    pub roll_pct: i32,
    pub equip_on_success: bool,
    pub wish_evaluations: u32,
    pub wish_rounds: u32,
}

/// Reason why [`plan_bot_cold_gear`] emitted no action for a bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanSkipReason {
    IneligibleBot,
    LevelTooLow,
    NoUpgradeCandidates,
    InsufficientMaterials,
    InsufficientFunds,
    InsufficientCapacity,
    NotAdmitted,
}

/// Result of [`plan_bot_cold_gear`].
#[derive(Clone, Debug, PartialEq)]
pub enum PlanResult {
    Planned(PlannedColdGearAction),
    Skipped {
        reason: PlanSkipReason,
        skipped_dwarf_shot_recipes: usize,
    },
}

/// Grade-tiered personal Adena reserve preserved across autonomous purchases/crafts.
pub fn personal_refill_reserve(grade: EnchantGrade) -> i64 {
    match grade {
        EnchantGrade::None => 1_000,
        EnchantGrade::D => 10_000,
        EnchantGrade::C => 50_000,
        EnchantGrade::B | EnchantGrade::A | EnchantGrade::S => 200_000,
    }
}

/// Returns `true` when the bot belongs to the Dwarf lineage (`race == 4` or class lineage `53`).
pub fn is_dwarf_bot(class_id: u32, race: i32) -> bool {
    race == DWARF_RACE || class_lineage(class_id).contains(&DWARF_BASE_CLASS_ID)
}

/// Returns `true` when the bot belongs to the C4 spoiler lineage
/// (`54` Scavenger -> `55` Bounty Hunter -> `117` Fortune Seeker).
pub fn is_spoiler_bot(class_id: u32) -> bool {
    class_lineage(class_id).contains(&SCAVENGER_CLASS_ID)
}

struct ColdSplitMix64(u64);

impl ColdSplitMix64 {
    fn from_seed(seed: u64) -> Self {
        Self(seed)
    }
}

impl ColdRng for ColdSplitMix64 {
    fn next_f64(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

/// Records cold-hunting kills for bounded bulk drop/spoil resolution.
/// Bounded to one entry per bot id and capped at [`COLD_LOOT_MAX_KILLS_PER_RESOLVE`].
pub fn record_pending_cold_kills(
    pending: &mut HashMap<i64, PendingColdKills>,
    bot: &BotState,
    kills: u64,
    now_ms: i64,
) {
    if kills == 0
        || bot.mob_id == 0
        || !bot.mob_level.is_finite()
        || bot.mob_level <= 0.0
        || !bot.mob_exp.is_finite()
        || bot.mob_exp <= 0.0
        || !is_bot_cold_economy_eligible(bot)
    {
        return;
    }
    match pending.get_mut(&bot.id) {
        Some(entry) if entry.mob_id == bot.mob_id => {
            entry.kills = entry
                .kills
                .saturating_add(kills)
                .min(COLD_LOOT_MAX_KILLS_PER_RESOLVE);
            entry.mob_level = bot.mob_level;
            entry.now_ms = now_ms;
        }
        _ => {
            pending.insert(
                bot.id,
                PendingColdKills {
                    bot_id: bot.id,
                    mob_id: bot.mob_id,
                    mob_level: bot.mob_level,
                    kills: kills.min(COLD_LOOT_MAX_KILLS_PER_RESOLVE),
                    now_ms,
                },
            );
        }
    }
}

/// Rolls canonical C4 non-Adena drops (and spoils strictly for Scavenger /
/// Bounty Hunter / Fortune Seeker bots) from `world.static_world.get_reward(mob_id)`,
/// applying real Deep Blue level-gap penalties and `rates`.
pub fn roll_cold_hunting_loot(
    world: &LoadedWorldData,
    bot: &BotState,
    mob_id: u32,
    mob_level: f64,
    kills: u64,
    rates: &RateProfile,
    now_ms: i64,
) -> Vec<AddItemSpec> {
    if kills == 0
        || mob_id == 0
        || !mob_level.is_finite()
        || mob_level <= 0.0
        || !is_bot_cold_economy_eligible(bot)
    {
        return Vec::new();
    }
    let Some(record) = world.static_world.get_reward(mob_id) else {
        return Vec::new();
    };
    let killer_level = f64::from(bot.level.max(1));
    let can_spoil = is_spoiler_bot(bot.class_id);
    let capped_kills = kills.min(COLD_LOOT_MAX_KILLS_PER_RESOLVE);
    let mut totals: BTreeMap<u32, u64> = BTreeMap::new();

    for kill_idx in 0..capped_kills {
        let seed = (bot.id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(mob_id)).rotate_left(19)
            ^ (now_ms as u64).rotate_left(7)
            ^ kill_idx.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mut rng = ColdSplitMix64::from_seed(seed);

        for group in &record.rewards {
            if group.epic || group.has_adena {
                continue;
            }
            let roll = reward_group_roll(group, false, mob_level, killer_level, rates, &mut rng);
            if !roll.hit {
                continue;
            }
            let Some(index) = select_drop_item(group, roll.item_rate, &mut rng) else {
                continue;
            };
            let Some(item) = group.items.get(index) else {
                continue;
            };
            if item.item_id == 0 || item.item_id == ADENA_ITEM_ID {
                continue;
            }
            let amount = roll_drop_amount(group, item, roll.item_rate, &mut rng);
            if amount > 0 {
                let entry = totals.entry(item.item_id).or_insert(0);
                *entry = entry.saturating_add(amount);
            }
        }

        if can_spoil {
            for group in &record.spoils {
                if group.epic || group.has_adena {
                    continue;
                }
                let mut pairs: Vec<(usize, u64)> = Vec::new();
                roll_spoil_group(group, mob_level, killer_level, rates, &mut rng, &mut pairs);
                for (index, amount) in pairs {
                    if amount == 0 {
                        continue;
                    }
                    let Some(item) = group.items.get(index) else {
                        continue;
                    };
                    if item.item_id == 0 || item.item_id == ADENA_ITEM_ID {
                        continue;
                    }
                    let entry = totals.entry(item.item_id).or_insert(0);
                    *entry = entry.saturating_add(amount);
                }
            }
        }
    }

    let mut specs = Vec::with_capacity(totals.len());
    for (item_id, raw_amount) in totals {
        let (name, stackable, _) = dropped_item_meta(world, item_id);
        let cap = if stackable {
            i64::from(i32::MAX) as u64
        } else {
            MAX_NON_STACKABLE_COLD_DROP
        };
        let amount = raw_amount.min(cap) as i64;
        if amount <= 0 {
            continue;
        }
        specs.push(AddItemSpec {
            self_id: item_id,
            name,
            amount,
            enchant: 0,
            slot: 0,
            stackable,
        });
    }
    specs
}

/// Flushes a bounded round-robin slice of pending cold-hunting kills into SQLite
/// using a single `grant_cold_loot_batch_atomic` `IMMEDIATE` transaction (`2` bulk
/// read queries regardless of bot count).
#[allow(clippy::too_many_arguments)]
pub fn flush_cold_hunting_loot(
    world: &LoadedWorldData,
    pending: &mut HashMap<i64, PendingColdKills>,
    bots: &[BotState],
    by_id: &HashMap<i64, usize>,
    unavailable_ids: &HashSet<i64>,
    rates: &RateProfile,
    store: &Arc<Mutex<WorldStore>>,
    cursor: &mut usize,
    max_bots: usize,
) -> ColdLootBatchReport {
    let mut report = ColdLootBatchReport::default();
    if pending.is_empty() || max_bots == 0 {
        return report;
    }
    let mut bot_ids: Vec<i64> = pending.keys().copied().collect();
    bot_ids.sort_unstable();
    let n = bot_ids.len();
    let start = *cursor % n;
    let mut grants: Vec<(i64, Vec<AddItemSpec>)> = Vec::new();
    let mut drained_ids: Vec<i64> = Vec::new();
    let mut deferred_bot_id: Option<i64> = None;
    let mut total_specs = 0usize;
    let mut scanned = 0usize;

    while scanned < n && grants.len() < max_bots && total_specs < COLD_LOOT_MAX_SPECS_PER_FLUSH {
        let bot_id = bot_ids[(start + scanned) % n];
        let Some(rec) = pending.get(&bot_id).cloned() else {
            scanned += 1;
            continue;
        };
        if unavailable_ids.contains(&bot_id) {
            drained_ids.push(bot_id);
            report.skipped_ineligible += 1;
            scanned += 1;
            continue;
        }
        let Some(&idx) = by_id.get(&bot_id) else {
            drained_ids.push(bot_id);
            report.skipped_ineligible += 1;
            scanned += 1;
            continue;
        };
        let bot = &bots[idx];
        if !is_bot_cold_economy_eligible(bot) {
            drained_ids.push(bot_id);
            report.skipped_ineligible += 1;
            scanned += 1;
            continue;
        }
        let specs = roll_cold_hunting_loot(
            world,
            bot,
            rec.mob_id,
            rec.mob_level,
            rec.kills,
            rates,
            rec.now_ms,
        );
        if !specs.is_empty() {
            let room = COLD_LOOT_MAX_SPECS_PER_FLUSH.saturating_sub(total_specs);
            if specs.len() > room && !grants.is_empty() {
                // Defer this bot intact so higher item ids are never silently truncated.
                deferred_bot_id = Some(bot_id);
                break;
            }
            // If a single bot alone exceeds the flush cap (grants is empty), flush its
            // rolled stacks intact to avoid both silent loss and infinite re-rolling.
            total_specs += specs.len();
            grants.push((bot_id, specs));
        }
        drained_ids.push(bot_id);
        scanned += 1;
    }

    let next_bot_id =
        deferred_bot_id.or_else(|| (scanned < n).then(|| bot_ids[(start + scanned) % n]));
    let granted_ids: HashSet<i64> = grants.iter().map(|(cid, _)| *cid).collect();
    let mut committed = false;
    let out = if grants.is_empty() {
        committed = true;
        report
    } else if let Ok(mut st) = store.lock() {
        match st.grant_cold_loot_batch_atomic(&grants) {
            Ok(mut batch_report) => {
                committed = true;
                batch_report.skipped_ineligible += report.skipped_ineligible;
                batch_report
            }
            Err(err) => {
                eprintln!("[cold-economy] grant_cold_loot_batch_atomic failed: {err}");
                report
            }
        }
    } else {
        report
    };

    for bot_id in &drained_ids {
        if committed || !granted_ids.contains(bot_id) {
            pending.remove(bot_id);
        }
    }
    *cursor = match next_bot_id {
        _ if pending.is_empty() => 0,
        Some(next_id) => bot_ids
            .iter()
            .filter(|id| pending.contains_key(id))
            .position(|&id| id == next_id)
            .unwrap_or(0),
        None => 0,
    };
    out
}

/// Returns `true` when cold-sim rules exempt a Dwarf bot from crafting a graded shot recipe.
pub fn is_exempt_cold_dwarf_shot_recipe(
    class_id: u32,
    race: i32,
    product_id: i32,
    policy: ColdEconomyPolicy,
) -> bool {
    policy.cold_dwarf_shots_on_credit
        && is_dwarf_bot(class_id, race)
        && u32::try_from(product_id).is_ok_and(is_graded_shot)
}

/// Applies intentional cold-sim requirement exemptions and aggregates duplicate item ids
/// using checked arithmetic. Rejects negative quantities and `i64` overflow with `None`.
pub fn effective_exchange_requirements(
    channel: AcquisitionChannel,
    raw: &[(u32, i64)],
    policy: ColdEconomyPolicy,
) -> Option<Vec<(u32, i64)>> {
    let mut totals: BTreeMap<u32, i64> = BTreeMap::new();
    for &(self_id, amount) in raw {
        if amount < 0 {
            return None;
        }
        if amount == 0 {
            continue;
        }
        if channel == AcquisitionChannel::LuxuryShop
            && policy.waive_luxury_c_crystals
            && self_id == CRYSTAL_C_ID
        {
            continue;
        }
        if matches!(
            channel,
            AcquisitionChannel::Craft | AcquisitionChannel::DualSwordCraft
        ) && policy.waive_dual_craft_stamp
            && self_id == DUAL_CRAFT_STAMP_ID
        {
            continue;
        }
        let entry = totals.entry(self_id).or_insert(0);
        *entry = entry.checked_add(amount)?;
    }
    Some(totals.into_iter().collect())
}

#[inline]
pub(super) fn is_bot_cold_economy_eligible(bot: &BotState) -> bool {
    bot.phase != "hot"
        && !bot.dead
        && !is_seated_bot(bot)
        && bot.activity != "party_companion"
        && bot.activity != "olympiad"
        && bot.activity != "siege"
        && bot.activity != "siege_defend"
        && bot.observing_raid.is_none()
}

fn round_positive_price(value: f64) -> Option<i64> {
    if !value.is_finite() || value < 1.0 {
        return None;
    }
    let rounded = value.round();
    if !rounded.is_finite() || rounded < 1.0 || rounded > i32::MAX as f64 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(rounded as i64)
}

fn aggregate_positive_requirements(
    entries: &[l2_items_core::multisell::MultiSellItem],
) -> Option<Vec<(u32, i64)>> {
    let mut totals: BTreeMap<u32, i64> = BTreeMap::new();
    for entry in entries {
        if entry.amount < 0 {
            return None;
        }
        if entry.amount == 0 {
            continue;
        }
        let slot = totals.entry(entry.self_id).or_insert(0);
        *slot = slot.checked_add(entry.amount)?;
    }
    Some(totals.into_iter().collect())
}

fn multisell_to_luxury_def(
    world: &LoadedWorldData,
    list_id: u32,
    entry: &MultiSellEntry,
) -> Option<LuxuryGearDef> {
    if entry.result.amount != 1 {
        return None;
    }
    let item = resolve_gear_item_def(world, entry.result.self_id)?;
    let required = aggregate_positive_requirements(&entry.required)?;
    if required.is_empty() {
        return None;
    }
    Some(LuxuryGearDef {
        item,
        list_id,
        required,
    })
}

fn resolve_gear_item_def(world: &LoadedWorldData, self_id: u32) -> Option<GearItemDef> {
    if self_id == 0
        || EPIC_BOSS_JEWEL_IDS.contains(&self_id)
        || is_pet_gear(self_id)
        || is_hero_weapon_unenchantable(self_id)
        || is_hero_circlet(self_id)
        || is_noblesse_tiara(self_id)
    {
        return None;
    }
    let wire = world.item_wire.get(&self_id)?;
    // Exclude SLOT_ALLDRESS (Formal Wear) from upgrade candidates and combat baselines;
    // compute_equip_changes keeps equipped SLOT_ALLDRESS visible for conflict unequipping.
    if wire.stackable || wire.slot == 0 || wire.slot == SLOT_ALLDRESS as u32 {
        return None;
    }
    let meta = world.static_world.get_item_meta(self_id)?;
    if matches!(
        meta.kind.as_str(),
        "Armor.Pet" | "Weapon.Pet" | "Weapon.FishingRod"
    ) {
        return None;
    }
    let tmpl = world.static_world.get_item(self_id)?;
    let category = category_of_kind(&meta.kind)?;
    let grade = EnchantGrade::from_rank_str(&meta.rank);
    let magic = category == ItemCategory::Weapon
        && is_magic_weapon(
            self_id,
            crate::game_server::packets::rules_weapon_kind_id(&meta.kind),
            tmpl.p_atk,
            tmpl.m_atk,
        );
    let stat_score = match category {
        ItemCategory::Weapon => {
            if magic {
                tmpl.m_atk.max(0.0)
            } else {
                tmpl.p_atk.max(0.0)
            }
        }
        ItemCategory::Armor => tmpl.p_def.max(0.0),
        ItemCategory::Accessory => tmpl.m_def.max(0.0),
    };
    Some(GearItemDef {
        self_id,
        name: wire.name.clone(),
        kind: meta.kind.clone(),
        category,
        grade,
        slot: wire.slot,
        is_magic_weapon: magic,
        stat_score,
    })
}

#[derive(Clone, Debug)]
struct EquippedSlotBaseline {
    item_self_id: Option<u32>,
    grade: EnchantGrade,
    stat_score: f64,
}

#[derive(Clone, Debug)]
struct ClassGearPrefs {
    is_mage: bool,
    weapon_kinds: HashSet<String>,
    body_armor_kinds: HashSet<String>,
}

fn class_gear_prefs(world: &LoadedWorldData, bot: &BotState, items: &[ItemRecord]) -> ClassGearPrefs {
    let mut is_mage = false;
    let mut weapon_kinds = HashSet::new();
    let mut body_armor_kinds = HashSet::new();
    for spec in bot_grade_gear_specs(world, bot.class_id, bot.level) {
        if let Some(def) = resolve_gear_item_def(world, spec.self_id) {
            match def.category {
                ItemCategory::Weapon => {
                    is_mage |= def.is_magic_weapon;
                    weapon_kinds.insert(def.kind);
                }
                ItemCategory::Armor if matches!(def.slot, 10 | 11 | 15) => {
                    body_armor_kinds.insert(def.kind);
                }
                _ => {}
            }
        }
    }
    for it in items.iter().filter(|i| i.equipped && i.amount == 1) {
        if let Some(def) = resolve_gear_item_def(world, it.self_id) {
            match def.category {
                ItemCategory::Weapon => {
                    is_mage = def.is_magic_weapon;
                    weapon_kinds.insert(def.kind);
                }
                ItemCategory::Armor if matches!(def.slot, 10 | 11 | 15) => {
                    body_armor_kinds.insert(def.kind);
                }
                _ => {}
            }
        }
    }
    if weapon_kinds.is_empty() {
        is_mage = class_lineage(bot.class_id)
            .iter()
            .any(|cid| MYSTIC_BASE_CLASS_IDS.contains(cid));
    }
    if !is_mage && weapon_kinds.contains("Weapon.Sword") {
        weapon_kinds.insert("Weapon.Dual".to_string());
    }
    ClassGearPrefs {
        is_mage,
        weapon_kinds,
        body_armor_kinds,
    }
}

fn item_compatible_with_prefs(item: &GearItemDef, prefs: &ClassGearPrefs) -> bool {
    match item.category {
        ItemCategory::Weapon => {
            if item.is_magic_weapon != prefs.is_mage {
                return false;
            }
            prefs.weapon_kinds.is_empty() || prefs.weapon_kinds.contains(&item.kind)
        }
        ItemCategory::Armor if matches!(item.slot, 10 | 11 | 15) => {
            prefs.body_armor_kinds.is_empty() || prefs.body_armor_kinds.contains(&item.kind)
        }
        ItemCategory::Armor | ItemCategory::Accessory => true,
    }
}

fn equipped_items_with_defs(world: &LoadedWorldData, items: &[ItemRecord]) -> Vec<(ItemRecord, GearItemDef)> {
    items
        .iter()
        .filter(|it| it.equipped && it.amount == 1)
        .filter_map(|it| {
            let def = resolve_gear_item_def(world, it.self_id)?;
            Some((it.clone(), def))
        })
        .collect()
}

fn has_two_handed_weapon_equipped(equipped: &[(ItemRecord, GearItemDef)]) -> bool {
    equipped
        .iter()
        .any(|(_, def)| def.category == ItemCategory::Weapon && def.slot == 14)
}

fn slot_family_id(slot: u32) -> i32 {
    match slot {
        7 | 14 => -1,
        10 | 11 | 15 => -2,
        other => i32::try_from(other).unwrap_or(0),
    }
}

fn baseline_for_slot(
    equipped: &[(ItemRecord, GearItemDef)],
    candidate_slot: u32,
) -> EquippedSlotBaseline {
    match candidate_slot {
        7 | 14 => equipped
            .iter()
            .find(|(_, d)| d.category == ItemCategory::Weapon && matches!(d.slot, 7 | 14))
            .map(|(_, d)| EquippedSlotBaseline {
                item_self_id: Some(d.self_id),
                grade: d.grade,
                stat_score: d.stat_score,
            })
            .unwrap_or(EquippedSlotBaseline {
                item_self_id: None,
                grade: EnchantGrade::None,
                stat_score: 0.0,
            }),
        15 => {
            if let Some((_, full)) = equipped.iter().find(|(_, d)| d.slot == 15) {
                return EquippedSlotBaseline {
                    item_self_id: Some(full.self_id),
                    grade: full.grade,
                    stat_score: full.stat_score,
                };
            }
            let chest = equipped.iter().find(|(_, d)| d.slot == 10).map(|(_, d)| d);
            let legs = equipped.iter().find(|(_, d)| d.slot == 11).map(|(_, d)| d);
            match (chest, legs) {
                (None, None) => EquippedSlotBaseline {
                    item_self_id: None,
                    grade: EnchantGrade::None,
                    stat_score: 0.0,
                },
                (Some(c), None) => EquippedSlotBaseline {
                    item_self_id: Some(c.self_id),
                    grade: c.grade,
                    stat_score: c.stat_score,
                },
                (None, Some(l)) => EquippedSlotBaseline {
                    item_self_id: Some(l.self_id),
                    grade: l.grade,
                    stat_score: l.stat_score,
                },
                (Some(c), Some(l)) => EquippedSlotBaseline {
                    item_self_id: Some(c.self_id),
                    grade: c.grade.max(l.grade),
                    stat_score: c.stat_score + l.stat_score,
                },
            }
        }
        10 | 11 => {
            if let Some((_, same)) = equipped.iter().find(|(_, d)| d.slot == candidate_slot) {
                return EquippedSlotBaseline {
                    item_self_id: Some(same.self_id),
                    grade: same.grade,
                    stat_score: same.stat_score,
                };
            }
            if let Some((_, full)) = equipped.iter().find(|(_, d)| d.slot == 15) {
                // Only replace a full-body piece with a chest/legs piece of strictly higher grade.
                return EquippedSlotBaseline {
                    item_self_id: Some(full.self_id),
                    grade: full.grade,
                    stat_score: f64::INFINITY,
                };
            }
            EquippedSlotBaseline {
                item_self_id: None,
                grade: EnchantGrade::None,
                stat_score: 0.0,
            }
        }
        1 | 4 => {
            let mut matching: Vec<&GearItemDef> = equipped
                .iter()
                .filter(|(_, d)| d.slot == candidate_slot)
                .map(|(_, d)| d)
                .collect();
            if matching.len() < 2 {
                return EquippedSlotBaseline {
                    item_self_id: None,
                    grade: EnchantGrade::None,
                    stat_score: 0.0,
                };
            }
            matching.sort_by(|a, b| {
                a.grade
                    .cmp(&b.grade)
                    .then_with(|| a.stat_score.total_cmp(&b.stat_score))
                    .then_with(|| a.self_id.cmp(&b.self_id))
            });
            let weakest = matching[0];
            EquippedSlotBaseline {
                item_self_id: Some(weakest.self_id),
                grade: weakest.grade,
                stat_score: weakest.stat_score,
            }
        }
        other => equipped
            .iter()
            .find(|(_, d)| d.slot == other)
            .map(|(_, d)| EquippedSlotBaseline {
                item_self_id: Some(d.self_id),
                grade: d.grade,
                stat_score: d.stat_score,
            })
            .unwrap_or(EquippedSlotBaseline {
                item_self_id: None,
                grade: EnchantGrade::None,
                stat_score: 0.0,
            }),
    }
}

fn is_strict_upgrade(
    item: &GearItemDef,
    max_grade: EnchantGrade,
    baseline: &EquippedSlotBaseline,
    owned_ids: &HashSet<u32>,
) -> bool {
    if item.grade == EnchantGrade::None || item.grade > max_grade {
        return false;
    }
    if owned_ids.contains(&item.self_id) {
        return false;
    }
    if item.grade > baseline.grade {
        return true;
    }
    if item.grade < baseline.grade {
        return false;
    }
    if baseline.item_self_id == Some(item.self_id) {
        return false;
    }
    item.stat_score > baseline.stat_score + MIN_SAME_GRADE_STAT_GAIN
}

/// Sums unequipped, unenchanted (`enchant == 0`), non-pet inventory stacks per `self_id`
/// using checked arithmetic. SQLite `tx_debit_by_self_id_filtered` additionally
/// enforces `petData IS NULL` and `enchant = 0` atomically for cold gear swaps.
fn unequipped_item_totals_excluding(
    items: &[ItemRecord],
    pet_item_ids: &HashSet<i64>,
) -> Option<HashMap<u32, i64>> {
    let mut totals: HashMap<u32, i64> = HashMap::new();
    for it in items {
        if it.equipped || it.enchant != 0 || it.amount <= 0 || pet_item_ids.contains(&it.id) {
            continue;
        }
        let slot = totals.entry(it.self_id).or_insert(0);
        *slot = slot.checked_add(it.amount)?;
    }
    Some(totals)
}

#[cfg(test)]
fn unequipped_item_totals(items: &[ItemRecord]) -> Option<HashMap<u32, i64>> {
    unequipped_item_totals_excluding(items, &HashSet::new())
}

fn item_unit_mass(world: &LoadedWorldData, self_id: u32) -> f64 {
    world
        .item_wire
        .get(&self_id)
        .map(|w| w.mass)
        .or_else(|| world.static_world.get_item(self_id).map(|t| t.mass))
        .filter(|m| m.is_finite() && *m >= 0.0)
        .unwrap_or(0.0)
}

fn has_inventory_headroom(
    world: &LoadedWorldData,
    items: &[ItemRecord],
    pet_item_ids: &HashSet<i64>,
    race: i32,
    class_id: i32,
    expand_inventory_level: i32,
    consumed: &[(u32, i64)],
    produced: &[(u32, i64, bool)],
) -> bool {
    let capacity = inventory_capacity(race, expand_inventory_level);
    let max_load = world.max_load_for(class_id.max(0) as u32);
    if !max_load.is_finite() || max_load <= 0.0 {
        return false;
    }

    let mut used_slots = 0usize;
    let mut current_weight = 0.0f64;
    let mut unench_stackable_totals: HashMap<u32, i64> = HashMap::new();
    let mut unench_non_stack_rows: HashMap<u32, usize> = HashMap::new();
    for it in items {
        if it.amount <= 0 {
            continue;
        }
        used_slots = used_slots.saturating_add(1);
        let w = item_unit_mass(world, it.self_id) * (it.amount as f64);
        if w.is_finite() && w > 0.0 {
            current_weight += w;
        }
        if !it.equipped && it.enchant == 0 && !pet_item_ids.contains(&it.id) {
            let (_, stackable, _) = dropped_item_meta(world, it.self_id);
            if stackable {
                let entry = unench_stackable_totals.entry(it.self_id).or_insert(0);
                *entry = entry.saturating_add(it.amount);
            } else {
                let entry = unench_non_stack_rows.entry(it.self_id).or_insert(0);
                *entry = entry.saturating_add(1);
            }
        }
    }

    let mut freed_slots = 0usize;
    let mut freed_weight = 0.0f64;
    for &(sid, amt) in consumed {
        if amt <= 0 {
            continue;
        }
        let w = item_unit_mass(world, sid) * (amt as f64);
        if w.is_finite() && w > 0.0 {
            freed_weight += w;
        }
        if let Some(&held_amt) = unench_stackable_totals.get(&sid) {
            if held_amt <= amt {
                freed_slots = freed_slots.saturating_add(1);
            }
        } else if let Some(&row_cnt) = unench_non_stack_rows.get(&sid) {
            freed_slots = freed_slots.saturating_add(row_cnt.min(amt as usize));
        }
    }

    let mut added_slots = 0usize;
    let mut added_weight = 0.0f64;
    for &(sid, amt, stackable) in produced {
        if amt <= 0 {
            continue;
        }
        let w = item_unit_mass(world, sid) * (amt as f64);
        if !w.is_finite() {
            return false;
        }
        added_weight += w;
        if stackable {
            if !unench_stackable_totals.contains_key(&sid) {
                added_slots = added_slots.saturating_add(1);
            }
        } else {
            added_slots = added_slots.saturating_add(amt as usize);
        }
    }

    let next_slots = used_slots.saturating_sub(freed_slots).saturating_add(added_slots);
    if next_slots > capacity {
        return false;
    }
    let next_weight = (current_weight - freed_weight).max(0.0) + added_weight;
    next_weight.is_finite() && (added_weight <= freed_weight || next_weight <= max_load)
}

#[derive(Clone, Debug)]
struct ResolvedCandidateCost {
    adena_cost: i64,
    materials_to_consume: Vec<(u32, i64)>,
    missing_materials: bool,
    /// Optional `(self_id, held_amount)` entries tracked inside the `admit_gear` arena.
    arena_materials: Vec<(u32, i64, i64)>, // (self_id, required, buy_unit_price_or_0)
}

fn resolve_candidate_cost(
    channel: AcquisitionChannel,
    raw_required: &[(u32, i64)],
    npc_price: Option<i64>,
    held: &HashMap<u32, i64>,
    catalog: &ColdGearCatalog,
    policy: ColdEconomyPolicy,
) -> Option<ResolvedCandidateCost> {
    if channel == AcquisitionChannel::NpcShop {
        let price = npc_price?;
        if price <= 0 {
            return None;
        }
        return Some(ResolvedCandidateCost {
            adena_cost: price,
            materials_to_consume: Vec::new(),
            missing_materials: false,
            arena_materials: Vec::new(),
        });
    }

    let effective = effective_exchange_requirements(channel, raw_required, policy)?;
    let mut adena_cost = 0i64;
    let mut materials_to_consume = Vec::new();
    let mut arena_materials = Vec::new();
    let mut missing_materials = false;

    for (self_id, req_amt) in effective {
        if req_amt <= 0 {
            continue;
        }
        if self_id == ADENA_ITEM_ID {
            adena_cost = adena_cost.checked_add(req_amt)?;
            continue;
        }
        let avail = held.get(&self_id).copied().unwrap_or(0).max(0);
        if avail >= req_amt {
            materials_to_consume.push((self_id, req_amt));
            arena_materials.push((self_id, req_amt, 0));
        } else if channel == AcquisitionChannel::LuxuryShop
            && self_id == CRYSTAL_D_ID
            && policy.luxury_d_crystal_adena_fallback
        {
            let unit_price = catalog.crystal_d_price?;
            let shortfall = req_amt.checked_sub(avail)?;
            let buy_cost = shortfall.checked_mul(unit_price)?;
            adena_cost = adena_cost.checked_add(buy_cost)?;
            if avail > 0 {
                materials_to_consume.push((self_id, avail));
            }
            arena_materials.push((self_id, req_amt, unit_price));
        } else if channel == AcquisitionChannel::Craft && !CRYSTAL_IDS.contains(&self_id) {
            if let Some(&unit_price) = catalog.npc_material_prices.get(&self_id) {
                let shortfall = req_amt.checked_sub(avail)?;
                let buy_cost = shortfall.checked_mul(unit_price)?;
                adena_cost = adena_cost.checked_add(buy_cost)?;
                if avail > 0 {
                    materials_to_consume.push((self_id, avail));
                }
                arena_materials.push((self_id, req_amt, unit_price));
            } else {
                missing_materials = true;
                arena_materials.push((self_id, req_amt, 0));
            }
        } else {
            missing_materials = true;
            arena_materials.push((self_id, req_amt, 0));
        }
    }

    Some(ResolvedCandidateCost {
        adena_cost,
        materials_to_consume,
        missing_materials,
        arena_materials,
    })
}

#[derive(Clone, Debug)]
struct CandidateEval {
    channel: AcquisitionChannel,
    item: GearItemDef,
    previous_item_self_id: Option<u32>,
    recipe_or_list_id: Option<u32>,
    success_rate: i32,
    cost: ResolvedCandidateCost,
    value_hours: f64,
}

fn candidate_value_hours(item: &GearItemDef, baseline: &EquippedSlotBaseline) -> f64 {
    let grade_jump = (item.grade as i32 - baseline.grade as i32).max(0) as f64;
    let base_stat = if baseline.stat_score.is_finite() {
        baseline.stat_score
    } else {
        0.0
    };
    let stat_gain = (item.stat_score - base_stat).max(0.0);
    let slot_weight = match item.category {
        ItemCategory::Weapon => 3.0,
        ItemCategory::Armor if matches!(item.slot, 10 | 11 | 15) => 2.0,
        ItemCategory::Armor => 1.2,
        ItemCategory::Accessory => 1.0,
    };
    (grade_jump * 100.0 + stat_gain) * slot_weight
}

/// Pure, deterministic planning pass over real loaded catalogs for a single cold bot.
fn resolve_or_insert_mat_desc(
    mat_desc_map: &mut HashMap<(u32, i64), usize>,
    descs: &mut Vec<ArenaDescriptor>,
    arena_paths: &mut Vec<WishPath>,
    mat_id: u32,
    owned_amt: i64,
    buy_unit_price: i64,
) -> usize {
    // Key by (mat_id, buy_unit_price) so stocked-only entries (buy_unit_price == 0)
    // and Luxury Shop D-crystal Adena-fallback entries (buy_unit_price > 0) never
    // contaminate one another inside the shared admit_gear arena.
    if let Some(&existing) = mat_desc_map.get(&(mat_id, buy_unit_price)) {
        return existing;
    }
    let p_start = arena_paths.len();
    let mut p_len = 0usize;
    if buy_unit_price > 0 {
        // Owned stock is already allocated via cand_stock_owned + allocate_item_stock.
        // Pushing wish_owned_path alongside wish_buy_path lets uncapped Owned (price 0.0,
        // executable=false) outrank Buy inside solve_alloc_rec.
        arena_paths.push(wish_buy_path(buy_unit_price as f64));
        p_len += 1;
    } else if owned_amt > 0 {
        arena_paths.push(wish_owned_path(owned_amt as f64));
        p_len += 1;
    }
    let d_idx = descs.len();
    descs.push(ArenaDescriptor {
        is_item: true,
        invalid: p_len == 0,
        path_start: p_start,
        path_len: p_len,
        // Keep exit_or_price = 0.0 under hour_adena = 0.0 (adena_to_hours = INFINITY)
        // so owned stock consumed by allocate_item_stock does not turn effort into INFINITY.
        exit_or_price: 0.0,
    });
    mat_desc_map.insert((mat_id, buy_unit_price), d_idx);
    d_idx
}

/// Calls `l2_wish_core::admit::admit_gear` directly over real candidate/material descriptors
/// and enforces strict immediate `wallet - refill_reserve` gating.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn plan_bot_cold_gear(
    world: &LoadedWorldData,
    catalog: &ColdGearCatalog,
    bot: &BotState,
    items: &[ItemRecord],
    extra_reserve: i64,
    policy: ColdEconomyPolicy,
    roll_pct: i32,
) -> PlanResult {
    plan_bot_cold_gear_excluding(
        world,
        catalog,
        bot,
        items,
        &HashSet::new(),
        None,
        extra_reserve,
        policy,
        roll_pct,
    )
}

#[allow(clippy::too_many_arguments)]
fn plan_bot_cold_gear_excluding(
    world: &LoadedWorldData,
    catalog: &ColdGearCatalog,
    bot: &BotState,
    items: &[ItemRecord],
    pet_item_ids: &HashSet<i64>,
    capacity_meta: Option<(i32, i32, i32)>,
    extra_reserve: i64,
    policy: ColdEconomyPolicy,
    roll_pct: i32,
) -> PlanResult {
    if !is_bot_cold_economy_eligible(bot) {
        return PlanResult::Skipped {
            reason: PlanSkipReason::IneligibleBot,
            skipped_dwarf_shot_recipes: 0,
        };
    }
    let max_grade = grade_for_level(f64::from(bot.level));
    if max_grade == EnchantGrade::None {
        return PlanResult::Skipped {
            reason: PlanSkipReason::LevelTooLow,
            skipped_dwarf_shot_recipes: 0,
        };
    }
    let skipped_dwarf_shot_recipes = if policy.cold_dwarf_shots_on_credit && is_dwarf_bot(bot.class_id, bot.race) {
        catalog.shot_recipe_count
    } else {
        0
    };

    let Some(held) = unequipped_item_totals_excluding(items, pet_item_ids) else {
        return PlanResult::Skipped {
            reason: PlanSkipReason::InsufficientMaterials,
            skipped_dwarf_shot_recipes,
        };
    };
    let owned_ids: HashSet<u32> = items.iter().filter(|i| i.amount > 0).map(|i| i.self_id).collect();
    let equipped = equipped_items_with_defs(world, items);
    let two_handed = has_two_handed_weapon_equipped(&equipped);
    let prefs = class_gear_prefs(world, bot, items);
    let refill_reserve = personal_refill_reserve(max_grade).max(extra_reserve.max(0));
    let spendable = bot.adena.saturating_sub(refill_reserve);

    let mut saw_missing_materials = false;
    let mut saw_insufficient_funds = false;
    let mut saw_insufficient_capacity = false;
    let mut pool: Vec<CandidateEval> = Vec::new();

    let mut consider = |channel: AcquisitionChannel,
                        item: &GearItemDef,
                        recipe_or_list_id: Option<u32>,
                        success_rate: i32,
                        raw_req: &[(u32, i64)],
                        npc_price: Option<i64>| {
        if item.slot == 8 && two_handed {
            return;
        }
        if !item_compatible_with_prefs(item, &prefs) {
            return;
        }
        let baseline = baseline_for_slot(&equipped, item.slot);
        if !is_strict_upgrade(item, max_grade, &baseline, &owned_ids) {
            return;
        }
        let Some(cost) = resolve_candidate_cost(channel, raw_req, npc_price, &held, catalog, policy)
        else {
            return;
        };
        if cost.missing_materials {
            saw_missing_materials = true;
            return;
        }
        if cost.adena_cost > spendable {
            saw_insufficient_funds = true;
            return;
        }
        if let Some((race, class_id, expand_lv)) = capacity_meta {
            if !has_inventory_headroom(
                world,
                items,
                pet_item_ids,
                race,
                class_id,
                expand_lv,
                &cost.materials_to_consume,
                &[(item.self_id, 1, false)],
            ) {
                saw_insufficient_capacity = true;
                return;
            }
        }
        let value_hours = candidate_value_hours(item, &baseline);
        pool.push(CandidateEval {
            channel,
            item: item.clone(),
            previous_item_self_id: baseline.item_self_id,
            recipe_or_list_id,
            success_rate,
            cost,
            value_hours,
        });
    };

    for offer in &catalog.npc_shop {
        consider(
            AcquisitionChannel::NpcShop,
            &offer.item,
            None,
            100,
            &[],
            Some(offer.price),
        );
    }
    for offer in &catalog.luxury_shop {
        consider(
            AcquisitionChannel::LuxuryShop,
            &offer.item,
            Some(offer.list_id),
            100,
            &offer.required,
            None,
        );
    }
    for offer in &catalog.craft_recipes {
        if policy.deterministic_recipes_only && offer.success_rate < 100 {
            continue;
        }
        consider(
            AcquisitionChannel::Craft,
            &offer.item,
            Some(offer.recipe_id),
            offer.success_rate,
            &offer.materials,
            None,
        );
    }
    for offer in &catalog.dual_swords {
        consider(
            AcquisitionChannel::DualSwordCraft,
            &offer.item,
            None,
            100,
            &offer.required,
            None,
        );
    }

    if pool.is_empty() {
        let reason = if saw_insufficient_capacity {
            PlanSkipReason::InsufficientCapacity
        } else if saw_insufficient_funds {
            PlanSkipReason::InsufficientFunds
        } else if saw_missing_materials {
            PlanSkipReason::InsufficientMaterials
        } else {
            PlanSkipReason::NoUpgradeCandidates
        };
        return PlanResult::Skipped {
            reason,
            skipped_dwarf_shot_recipes,
        };
    }

    // Keep the strongest candidate per `(slot_family, channel)` so `admit_gear` compares
    // real Shop vs Luxury vs Craft vs DualSword options within `MAX_ARENA_CANDIDATES`.
    pool.sort_by(|a, b| {
        b.item
            .grade
            .cmp(&a.item.grade)
            .then_with(|| b.value_hours.total_cmp(&a.value_hours))
            .then_with(|| a.cost.adena_cost.cmp(&b.cost.adena_cost))
            .then_with(|| a.item.self_id.cmp(&b.item.self_id))
    });
    let mut kept: Vec<CandidateEval> = Vec::new();
    let mut seen_bucket: HashSet<(i32, AcquisitionChannel)> = HashSet::new();
    for cand in pool {
        let key = (slot_family_id(cand.item.slot), cand.channel);
        if seen_bucket.insert(key) {
            kept.push(cand);
            if kept.len() >= MAX_ADMIT_CANDIDATES_PER_BOT {
                break;
            }
        }
    }

    // Submit the bounded real candidate arena to `l2_wish_core::admit::admit_gear`.
    let has_luxury = kept.iter().any(|c| c.channel == AcquisitionChannel::LuxuryShop);
    let mut descs: Vec<ArenaDescriptor> = Vec::new();
    let mut arena_paths: Vec<WishPath> = Vec::new();
    let mut arena_reqs: Vec<WishReq> = Vec::new();
    let mut cands: Vec<AdmitCandidate> = Vec::new();
    let mut cand_keys: Vec<i32> = Vec::new();
    let mut cand_stock_idx: Vec<i32> = Vec::new();
    let mut cand_stock_owned: Vec<u64> = Vec::new();
    let mut cand_stock_incoming: Vec<u64> = Vec::new();
    let mut mat_desc_map: HashMap<(u32, i64), usize> = HashMap::new();

    for (ci, cand) in kept.iter().enumerate() {
        let mut local_keys: Vec<i32> = Vec::new();
        let stock_start = cand_stock_idx.len();
        let mut stock_len = 0usize;
        let req_start = arena_reqs.len();

        if cand.channel == AcquisitionChannel::NpcShop {
            let p_start = arena_paths.len();
            arena_paths.push(wish_buy_path(cand.cost.adena_cost as f64));
            let target_desc = descs.len();
            descs.push(ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: p_start,
                path_len: 1,
                exit_or_price: cand.cost.adena_cost as f64,
            });
            local_keys.push(target_desc as i32);
            cand_keys.extend_from_slice(&local_keys);
            cands.push(make_admit_candidate(
                slot_family_id(cand.item.slot),
                target_desc,
                cand_keys.len() - local_keys.len(),
                local_keys.len(),
                stock_start,
                0,
                ci as u32,
                cand.cost.adena_cost as f64,
                cand.value_hours,
                cand.item.grade as i32 as f64,
            ));
            continue;
        }

        // Material-backed path (`LuxuryShop`, `Craft`, or `DualSwordCraft`).
        let mut mat_count = 0usize;
        let mut overflow_nodes = false;
        for &(mat_id, req_amt, buy_unit_price) in &cand.cost.arena_materials {
            let owned_amt = held.get(&mat_id).copied().unwrap_or(0).max(0);
            let mat_desc = resolve_or_insert_mat_desc(
                &mut mat_desc_map,
                &mut descs,
                &mut arena_paths,
                mat_id,
                owned_amt,
                buy_unit_price,
            );
            if local_keys.len() + 2 >= MAX_NODES {
                overflow_nodes = true;
                break;
            }
            if !local_keys.contains(&(mat_desc as i32)) {
                local_keys.push(mat_desc as i32);
                cand_stock_idx.push(mat_desc as i32);
                cand_stock_owned.push(owned_amt as u64);
                cand_stock_incoming.push(0);
                stock_len += 1;
            }
            arena_reqs.push(WishReq {
                child_node: mat_desc,
                amount: req_amt as f64,
                once: false,
                free_units: f64::INFINITY,
                orig_index: mat_count as u32,
            });
            mat_count += 1;
        }
        if overflow_nodes {
            arena_reqs.truncate(req_start);
            cand_stock_idx.truncate(stock_start);
            cand_stock_owned.truncate(stock_start);
            cand_stock_incoming.truncate(stock_start);
            continue;
        }
        let p_start = arena_paths.len();
        let success_prob = (f64::from(cand.success_rate.clamp(0, 100)) / 100.0).max(0.01);
        arena_paths.push(wish_craft_path(req_start, mat_count, success_prob));
        let target_desc = descs.len();
        descs.push(ArenaDescriptor {
            is_item: true,
            invalid: false,
            path_start: p_start,
            path_len: 1,
            exit_or_price: cand.cost.adena_cost as f64,
        });
        local_keys.push(target_desc as i32);
        cand_stock_idx.push(target_desc as i32);
        cand_stock_owned.push(0);
        cand_stock_incoming.push(0);
        stock_len += 1;
        let keys_start = cand_keys.len();
        cand_keys.extend_from_slice(&local_keys);
        cands.push(make_admit_candidate(
            slot_family_id(cand.item.slot),
            target_desc,
            keys_start,
            local_keys.len(),
            stock_start,
            stock_len,
            ci as u32,
            cand.cost.adena_cost as f64,
            cand.value_hours,
            cand.item.grade as i32 as f64,
        ));
    }

    if cands.is_empty() {
        return PlanResult::Skipped {
            reason: PlanSkipReason::NoUpgradeCandidates,
            skipped_dwarf_shot_recipes,
        };
    }

    let path_trip_rows = vec![TripRow { fees: 0.0, hours: 0.0 }; arena_paths.len()];
    // Pass `hour_adena = 0.0` so `admit_gear` strictly admits only immediately affordable upgrades.
    let outcome = match admit_gear(
        &descs,
        &arena_paths,
        &arena_reqs,
        &path_trip_rows,
        0,
        &cands,
        &cand_keys,
        &cand_stock_idx,
        &cand_stock_owned,
        &cand_stock_incoming,
        AdmitParams {
            hour_adena: 0.0,
            wallet: bot.adena.max(0) as f64,
            refill_reserve: refill_reserve.max(0) as f64,
            has_stock_for: true,
            luxury: has_luxury,
            gear_roots_limit: DEFAULT_GEAR_ROOTS_LIMIT,
            gear_rounds_limit: DEFAULT_GEAR_ROUNDS_LIMIT,
            max_nodes: MAX_NODES,
        },
    ) {
        Ok(out) => out,
        Err(_) => {
            return PlanResult::Skipped {
                reason: PlanSkipReason::NotAdmitted,
                skipped_dwarf_shot_recipes,
            };
        }
    };

    let Some(winner) = outcome
        .admitted
        .iter()
        .filter(|w| w.supported && w.resolved)
        .find_map(|w| {
            let idx = w.cand_idx as usize;
            let cand_meta = cands.get(idx)?;
            let eval = kept.get(cand_meta.key_lex_rank as usize)?;
            if eval.cost.adena_cost > spendable {
                return None;
            }
            if eval.success_rate == 100
                && (!w.price.is_finite() || (w.price - eval.cost.adena_cost as f64).abs() > 1e-3)
            {
                return None;
            }
            Some((eval, w))
        })
    else {
        return PlanResult::Skipped {
            reason: PlanSkipReason::NotAdmitted,
            skipped_dwarf_shot_recipes,
        };
    };

    let (chosen, witness) = winner;
    PlanResult::Planned(PlannedColdGearAction {
        character_id: bot.id,
        channel: chosen.channel,
        item_self_id: chosen.item.self_id,
        item_name: chosen.item.name.clone(),
        slot: chosen.item.slot,
        target_grade: chosen.item.grade,
        previous_item_self_id: chosen.previous_item_self_id,
        adena_cost: chosen.cost.adena_cost,
        materials_to_consume: chosen.cost.materials_to_consume.clone(),
        refill_reserve,
        recipe_or_list_id: chosen.recipe_or_list_id,
        success_rate: chosen.success_rate,
        roll_pct: roll_pct.clamp(0, 99),
        equip_on_success: true,
        wish_evaluations: outcome.evaluations.max(witness.evaluations),
        wish_rounds: outcome.rounds.max(1),
    })
}

fn find_craftable_sub_material(
    catalog: &ColdGearCatalog,
    held: &HashMap<u32, i64>,
    product_id: u32,
    needed_total: i64,
    depth: usize,
    visited: &mut HashSet<u32>,
) -> Option<(usize, i64)> {
    if depth >= MAX_MATERIAL_DAG_DEPTH || !visited.insert(product_id) {
        return None;
    }
    let result = (|| {
        let cur_held = held.get(&product_id).copied().unwrap_or(0).max(0);
        let shortfall = needed_total.saturating_sub(cur_held);
        if shortfall <= 0 {
            return None;
        }
        let indices = catalog.material_recipes_by_product.get(&product_id)?;
        for &idx in indices {
            let def = &catalog.material_recipes[idx];
            if def.product_count <= 0 {
                continue;
            }
            let batches = ((shortfall - 1) / def.product_count)
                .checked_add(1)?
                .clamp(1, MAX_MATERIAL_CRAFT_BATCH);
            let mut missing_subs: Vec<(u32, i64)> = Vec::new();
            let mut all_ready = true;
            for &(mat_id, per_batch) in &def.materials {
                let req = per_batch.checked_mul(batches)?;
                let avail = held.get(&mat_id).copied().unwrap_or(0).max(0);
                if avail < req {
                    all_ready = false;
                    if catalog.material_recipes_by_product.contains_key(&mat_id) {
                        missing_subs.push((mat_id, req));
                    }
                }
            }
            if all_ready {
                return Some((idx, batches));
            }
            for (sub_id, sub_need) in missing_subs {
                if let Some(sub) =
                    find_craftable_sub_material(catalog, held, sub_id, sub_need, depth + 1, visited)
                {
                    return Some(sub);
                }
            }
        }
        None
    })();
    visited.remove(&product_id);
    result
}

/// Plans at most one deterministic intermediate material craft strictly needed
/// for a compatible gear recipe whose real dropped/spoiled key part the bot already owns.
pub fn plan_bot_material_craft(
    world: &LoadedWorldData,
    catalog: &ColdGearCatalog,
    bot: &BotState,
    items: &[ItemRecord],
    pet_item_ids: &HashSet<i64>,
    policy: ColdEconomyPolicy,
) -> Option<PlannedMaterialCraft> {
    if !is_bot_cold_economy_eligible(bot) {
        return None;
    }
    let max_grade = grade_for_level(f64::from(bot.level));
    if max_grade == EnchantGrade::None {
        return None;
    }
    let held = unequipped_item_totals_excluding(items, pet_item_ids)?;
    let owned_ids: HashSet<u32> = items.iter().filter(|i| i.amount > 0).map(|i| i.self_id).collect();
    let equipped = equipped_items_with_defs(world, items);
    let two_handed = has_two_handed_weapon_equipped(&equipped);
    let prefs = class_gear_prefs(world, bot, items);

    for offer in &catalog.craft_recipes {
        if policy.deterministic_recipes_only && offer.success_rate < 100 {
            continue;
        }
        // Skip gear recipes blocked on missing crystals (never bought/fabricated in cold sim).
        if offer.materials.iter().any(|&(sid, req)| {
            CRYSTAL_IDS.contains(&sid) && held.get(&sid).copied().unwrap_or(0) < req
        }) {
            continue;
        }
        if offer.item.slot == 8 && two_handed {
            continue;
        }
        if !item_compatible_with_prefs(&offer.item, &prefs) {
            continue;
        }
        let baseline = baseline_for_slot(&equipped, offer.item.slot);
        if !is_strict_upgrade(&offer.item, max_grade, &baseline, &owned_ids) {
            continue;
        }
        let Some(key_id) = offer.key_material_id else {
            continue;
        };
        let key_req = offer
            .materials
            .iter()
            .find(|&&(sid, _)| sid == key_id)
            .map(|&(_, amt)| amt)
            .unwrap_or(1);
        if held.get(&key_id).copied().unwrap_or(0) < key_req {
            continue;
        }
        let mut visited = HashSet::new();
        for &(mat_id, req_amt) in &offer.materials {
            if !catalog.material_recipes_by_product.contains_key(&mat_id) {
                continue;
            }
            if held.get(&mat_id).copied().unwrap_or(0) >= req_amt {
                continue;
            }
            if let Some((rec_idx, batches)) = find_craftable_sub_material(
                catalog,
                &held,
                mat_id,
                req_amt,
                0,
                &mut visited,
            ) {
                let def = &catalog.material_recipes[rec_idx];
                let product_amount = def.product_count.checked_mul(batches)?;
                let mut materials_to_consume = Vec::with_capacity(def.materials.len());
                for &(in_id, per_batch) in &def.materials {
                    let take = per_batch.checked_mul(batches)?;
                    materials_to_consume.push((in_id, take));
                }
                return Some(PlannedMaterialCraft {
                    character_id: bot.id,
                    recipe_id: def.recipe_id,
                    product_id: def.product_id,
                    product_name: def.product_name.clone(),
                    product_amount,
                    materials_to_consume,
                });
            }
        }
    }
    None
}

fn wish_buy_path(unit_price: f64) -> WishPath {
    WishPath {
        kind: PathKind::Buy,
        available: true,
        raw_available: true,
        executable: true,
        supported: true,
        quoted: true,
        repeatable: true,
        // Keep has_valuation = false so eval_alloc_path scales unit_price * units_f
        // instead of overwriting multi-unit shortfall cost with single-unit val_price.
        has_valuation: false,
        val_price: 0.0,
        val_effort: 0.0,
        val_hours: 0.0,
        unit_price,
        unit_hours: 0.01,
        stockless_unit_effort: unit_price.max(1.0) / 1000.0,
        alloc_unit_effort: unit_price.max(1.0) / 1000.0,
        product_count: 1.0,
        per_command: 1,
        available_units: f64::INFINITY,
        batch_limit: f64::INFINITY,
        acquisition_order: 0.0,
        success_probability: 1.0,
        trip_index: -1,
        stockless_req_start: 0,
        stockless_req_len: 0,
        alloc_req_start: 0,
        alloc_req_len: 0,
        orig_path_index: 0,
    }
}

fn wish_owned_path(available_units: f64) -> WishPath {
    WishPath {
        kind: PathKind::Owned,
        available: true,
        raw_available: true,
        executable: true,
        supported: true,
        quoted: true,
        repeatable: false,
        has_valuation: true,
        val_price: 0.0,
        val_effort: 0.0,
        val_hours: 0.0,
        unit_price: 0.0,
        unit_hours: 0.0,
        stockless_unit_effort: 0.0,
        alloc_unit_effort: 0.0,
        product_count: 1.0,
        per_command: 1,
        available_units,
        batch_limit: available_units,
        acquisition_order: 0.0,
        success_probability: 1.0,
        trip_index: -1,
        stockless_req_start: 0,
        stockless_req_len: 0,
        alloc_req_start: 0,
        alloc_req_len: 0,
        orig_path_index: 0,
    }
}

fn wish_craft_path(req_start: usize, req_len: usize, success_probability: f64) -> WishPath {
    WishPath {
        kind: PathKind::Craft,
        available: true,
        raw_available: true,
        executable: true,
        supported: true,
        quoted: true,
        repeatable: true,
        has_valuation: false,
        val_price: 0.0,
        val_effort: 0.0,
        val_hours: 0.0,
        unit_price: 0.0,
        unit_hours: 0.01,
        stockless_unit_effort: 0.01,
        alloc_unit_effort: 0.01,
        product_count: 1.0,
        per_command: 1,
        available_units: f64::INFINITY,
        batch_limit: f64::INFINITY,
        acquisition_order: 0.0,
        success_probability,
        trip_index: -1,
        stockless_req_start: req_start,
        stockless_req_len: req_len,
        alloc_req_start: req_start,
        alloc_req_len: req_len,
        orig_path_index: 0,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_admit_candidate(
    family_id: i32,
    target_desc_idx: usize,
    keys_start: usize,
    keys_len: usize,
    stock_start: usize,
    stock_len: usize,
    rank: u32,
    node_price: f64,
    value_hours: f64,
    progression_priority: f64,
) -> AdmitCandidate {
    AdmitCandidate {
        family_id,
        target_desc_idx,
        keys_start,
        keys_len,
        key_lex_rank: rank,
        key_locale_rank: rank,
        first_weapon_grade: false,
        is_completion_key: false,
        invalid_node: false,
        has_node_price: true,
        has_null_horizon: false,
        stock_start,
        stock_len,
        node_price,
        value_hours,
        progression_priority,
        benefit_per_hour: 0.0,
        not_before_hours: 0.0,
        horizon_hours: 100.0,
        reserved: 0.0,
    }
}

/// Computes atomic unequip+equip changes for placing `new_item_id` into `new_slot`,
/// reusing `l2_items_core::paperdoll::plan_equip_with_last_slot` so paired accessories
/// assign left slots (`SLOT_EAR_L = 2`, `SLOT_FINGER_L = 5`) cleanly instead of writing
/// duplicate slot `1`/`4` rows into SQLite `items`.
pub fn compute_equip_changes(
    world: &LoadedWorldData,
    existing_items: &[ItemRecord],
    new_item_id: i64,
    new_slot: u32,
) -> Vec<EquipStateChange> {
    let equipped = equipped_items_with_defs(world, existing_items);
    let mut equipped_slots: Vec<EquippedSlotItem> = equipped
        .iter()
        .map(|(it, d)| {
            let slot = if it.slot > 0 {
                it.slot
            } else {
                i32::try_from(d.slot).unwrap_or(0)
            };
            EquippedSlotItem {
                item_id: it.id,
                self_id: it.self_id,
                slot,
                is_wearable: true,
            }
        })
        .collect();
    // Append equipped SLOT_ALLDRESS after the 1:1 `equipped` mapping so select_paired's
    // zip stays aligned while plan_equip_with_last_slot unequips it on slots 6..=15.
    for it in existing_items.iter().filter(|it| it.equipped && it.amount == 1) {
        let slot = if it.slot > 0 {
            it.slot
        } else {
            world
                .item_wire
                .get(&it.self_id)
                .map_or(0, |w| i32::try_from(w.slot).unwrap_or(0))
        };
        if slot == SLOT_ALLDRESS && !equipped_slots.iter().any(|s| s.item_id == it.id) {
            equipped_slots.push(EquippedSlotItem {
                item_id: it.id,
                self_id: it.self_id,
                slot,
                is_wearable: true,
            });
        }
    }

    let canonical_slot = i32::try_from(new_slot).unwrap_or(0);
    // When both paired accessory slots are occupied, target the weakest item's actual slot
    // so plan_equip_with_last_slot displaces the weakest ring/earring deterministically.
    let select_paired = |slot_a: i32, slot_b: i32| -> (i32, Option<i32>) {
        let mut same: Vec<(&(ItemRecord, GearItemDef), i32)> = equipped
            .iter()
            .zip(equipped_slots.iter())
            .filter(|(_, s)| s.slot == slot_a || s.slot == slot_b)
            .map(|(pair, s)| (pair, s.slot))
            .collect();
        if same.len() >= 2 {
            same.sort_by(|a, b| {
                a.0 .1
                    .grade
                    .cmp(&b.0 .1.grade)
                    .then_with(|| a.0 .1.stat_score.total_cmp(&b.0 .1.stat_score))
                    .then_with(|| a.0 .0.id.cmp(&b.0 .0.id))
            });
            let weakest_slot = same[0].1;
            let keep_slot = if weakest_slot == slot_a { slot_b } else { slot_a };
            (weakest_slot, Some(keep_slot))
        } else {
            (canonical_slot, None)
        }
    };
    let (requested_slot, last_paired_slot) = match canonical_slot {
        SLOT_EAR_R | SLOT_EAR_L => select_paired(SLOT_EAR_R, SLOT_EAR_L),
        SLOT_FINGER_R | SLOT_FINGER_L => select_paired(SLOT_FINGER_R, SLOT_FINGER_L),
        other => (other, None),
    };

    let Some(plan) = plan_equip_with_last_slot(
        &equipped_slots,
        new_item_id,
        requested_slot,
        last_paired_slot,
    ) else {
        return Vec::new();
    };

    let mut changes: Vec<EquipStateChange> = plan
        .unequip_ids
        .into_iter()
        .map(|item_id| EquipStateChange {
            item_id,
            equipped: false,
            slot: 0,
        })
        .collect();
    changes.push(EquipStateChange {
        item_id: new_item_id,
        equipped: true,
        slot: plan.target_slot,
    });
    changes
}

/// Atomically executes one planned cold-bot gear acquisition against `WorldStore`.
///
/// Conservation protocol:
/// 1. Validates bot eligibility, checked cost vs `wallet - refill_reserve`, non-duplication,
///    and full material availability before any mutation.
/// 2. Reconciles any stray unequipped `items(57)` into `bot_life_state.adena` (when
///    `adena_cost > 0`), then calls `transfer_bot_adena_to_items_atomic` (which also
///    verifies DB `phase != "hot"` and no active `afk_trade_shops` row even when `adena_cost == 0`).
/// 3. Consumes staged Adena + all non-exempt materials and grants the product (only when
///    `roll_pct < success_rate`) inside a single `exchange_items_unenchanted_debits` `IMMEDIATE` transaction.
/// 4. On any `exchange_items_unenchanted_debits` error, immediately reconciles staged `items(57)` straight back
///    to `bot_life_state.adena` and resyncs `bot.adena` so zero Adena or items leak.
/// 5. Equips the new item and unequips displaced slot items atomically via `apply_equip_changes`.
#[cfg(test)]
pub fn execute_bot_cold_gear_atomic(
    world: &LoadedWorldData,
    store: &mut WorldStore,
    bot: &mut BotState,
    plan: &PlannedColdGearAction,
    now_ms: i64,
) -> io::Result<Option<ColdGearExecution>> {
    let (snaps, _) = store.load_cold_economy_snapshots(&[bot.id])?;
    let Some(snap) = snaps.get(&bot.id) else {
        return Ok(None);
    };
    execute_bot_cold_gear_with_snapshot(world, store, bot, snap, plan, now_ms)
}

fn execute_bot_cold_gear_with_snapshot(
    world: &LoadedWorldData,
    store: &mut WorldStore,
    bot: &mut BotState,
    snap: &ColdEconomyBotSnapshot,
    plan: &PlannedColdGearAction,
    now_ms: i64,
) -> io::Result<Option<ColdGearExecution>> {
    if !is_bot_cold_economy_eligible(bot)
        || bot.id != plan.character_id
        || !snap.has_life_row
        || snap.db_phase_hot
        || snap.has_active_shop
    {
        return Ok(None);
    }
    if plan.adena_cost < 0 || plan.refill_reserve < 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cold economy cost and reserve must be non-negative",
        ));
    }
    if !(0..100).contains(&plan.roll_pct) || !(0..=100).contains(&plan.success_rate) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cold economy craft roll or rate out of range",
        ));
    }
    let Some(min_wallet) = plan.adena_cost.checked_add(plan.refill_reserve) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cold economy cost + reserve overflow",
        ));
    };
    if bot.adena < min_wallet {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient bot adena above refill reserve",
        ));
    }
    if plan.adena_cost == 0 && plan.materials_to_consume.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cold economy action must consume adena or materials",
        ));
    }
    if snap
        .items
        .iter()
        .any(|it| it.self_id == plan.item_self_id && it.amount > 0)
    {
        return Ok(None);
    }
    let Some(held) = unequipped_item_totals_excluding(&snap.items, &snap.pet_item_ids) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bot inventory quantity overflow",
        ));
    };
    let mut agg_mats: BTreeMap<u32, i64> = BTreeMap::new();
    for &(mat_id, mat_amt) in &plan.materials_to_consume {
        if mat_id == ADENA_ITEM_ID || mat_amt <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid material entry in cold economy plan",
            ));
        }
        let slot = agg_mats.entry(mat_id).or_insert(0);
        *slot = slot
            .checked_add(mat_amt)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "material sum overflow"))?;
    }
    for (&mat_id, &req_amt) in &agg_mats {
        if held.get(&mat_id).copied().unwrap_or(0) < req_amt {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insufficient bot craft/exchange material",
            ));
        }
    }
    let materials_preview: Vec<(u32, i64)> = agg_mats.iter().map(|(&k, &v)| (k, v)).collect();
    if !has_inventory_headroom(
        world,
        &snap.items,
        &snap.pet_item_ids,
        snap.race,
        snap.class_id,
        snap.expand_inventory_level,
        &materials_preview,
        &[(plan.item_self_id, 1, false)],
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient bot inventory capacity or weight",
        ));
    }

    if plan.adena_cost > 0 {
        if let Some((_new_db_adena, drained)) =
            store.reconcile_bot_items_adena_to_life_atomic(bot.id, now_ms)?
        {
            if drained > 0 {
                // Preserve unsaved in-memory bot.adena earnings across the periodic persist window
                // instead of overwriting with stale bot_life_state.adena.
                bot.adena = bot.adena.checked_add(drained).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "bot adena overflow on reconcile")
                })?;
            }
        }
        if bot.adena < min_wallet {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insufficient bot adena after reconcile",
            ));
        }
    }

    let Some(post_db_adena) =
        store.transfer_bot_adena_to_items_atomic(bot.id, plan.adena_cost, Some(bot.adena), now_ms)?
    else {
        return Ok(None);
    };
    bot.adena = post_db_adena;

    let mut take: Vec<(u32, i64)> = Vec::with_capacity(agg_mats.len() + usize::from(plan.adena_cost > 0));
    if plan.adena_cost > 0 {
        take.push((ADENA_ITEM_ID, plan.adena_cost));
    }
    let materials_consumed: Vec<(u32, i64)> = agg_mats.into_iter().collect();
    take.extend_from_slice(&materials_consumed);

    let craft_succeeded = plan.roll_pct < plan.success_rate;
    let give = if craft_succeeded {
        vec![AddItemSpec {
            self_id: plan.item_self_id,
            name: plan.item_name.clone(),
            amount: 1,
            enchant: 0,
            slot: 0,
            stackable: false,
        }]
    } else {
        Vec::new()
    };

    let created = match store.exchange_items_unenchanted_debits(bot.id, &take, &give) {
        Ok(items) => items,
        Err(err) => {
            if plan.adena_cost > 0 {
                match store.reconcile_bot_items_adena_to_life_atomic(bot.id, now_ms) {
                    Ok(Some((restored_adena, _))) => {
                        bot.adena = restored_adena;
                    }
                    Ok(None) => {}
                    Err(rec_err) => {
                        eprintln!(
                            "[cold-economy] rollback reconcile failed for bot {}: {rec_err}",
                            bot.id
                        );
                    }
                }
            }
            return Err(err);
        }
    };

    if !craft_succeeded {
        return Ok(Some(ColdGearExecution::CraftFailed {
            character_id: bot.id,
            bot_name: bot.name.clone(),
            item_self_id: plan.item_self_id,
            recipe_or_list_id: plan.recipe_or_list_id,
            materials_consumed,
            adena_spent: plan.adena_cost,
            post_adena: bot.adena,
        }));
    }

    let mut equipped = false;
    let mut assigned_slot = i32::try_from(plan.slot).unwrap_or(0);
    if plan.equip_on_success {
        if let Some(item_rec) = created.first() {
            let equip_changes =
                compute_equip_changes(world, &snap.items, item_rec.id, plan.slot);
            if !equip_changes.is_empty() {
                if let Some(placed) = equip_changes.iter().find(|c| c.item_id == item_rec.id && c.equipped) {
                    assigned_slot = placed.slot;
                }
                match store.apply_equip_changes(bot.id, &equip_changes) {
                    Ok(()) => equipped = true,
                    Err(err) => {
                        eprintln!(
                            "[cold-economy] apply_equip_changes failed for bot {} item {}: {err}",
                            bot.id, item_rec.id
                        );
                    }
                }
            }
        }
    }

    Ok(Some(ColdGearExecution::Upgraded(ColdGearTransition {
        character_id: bot.id,
        bot_name: bot.name.clone(),
        channel: plan.channel,
        item_self_id: plan.item_self_id,
        item_name: plan.item_name.clone(),
        previous_item_self_id: plan.previous_item_self_id,
        slot: assigned_slot,
        equipped,
        target_grade: plan.target_grade,
        adena_spent: plan.adena_cost,
        materials_consumed,
        post_adena: bot.adena,
        recipe_or_list_id: plan.recipe_or_list_id,
        wish_evaluations: plan.wish_evaluations,
        wish_rounds: plan.wish_rounds,
    })))
}

fn execute_bot_material_craft_with_snapshot(
    world: &LoadedWorldData,
    store: &mut WorldStore,
    bot: &mut BotState,
    snap: &ColdEconomyBotSnapshot,
    plan: &PlannedMaterialCraft,
    now_ms: i64,
) -> io::Result<bool> {
    if !is_bot_cold_economy_eligible(bot)
        || bot.id != plan.character_id
        || !snap.has_life_row
        || snap.db_phase_hot
        || snap.has_active_shop
        || plan.product_amount <= 0
        || plan.materials_to_consume.is_empty()
    {
        return Ok(false);
    }
    if !has_inventory_headroom(
        world,
        &snap.items,
        &snap.pet_item_ids,
        snap.race,
        snap.class_id,
        snap.expand_inventory_level,
        &plan.materials_to_consume,
        &[(plan.product_id, plan.product_amount, true)],
    ) {
        return Ok(false);
    }
    let Some(post_db_adena) =
        store.transfer_bot_adena_to_items_atomic(bot.id, 0, Some(bot.adena), now_ms)?
    else {
        return Ok(false);
    };
    bot.adena = post_db_adena;
    let give = [AddItemSpec {
        self_id: plan.product_id,
        name: plan.product_name.clone(),
        amount: plan.product_amount,
        enchant: 0,
        slot: 0,
        stackable: true,
    }];
    store.exchange_items_unenchanted_debits(bot.id, &plan.materials_to_consume, &give)?;
    Ok(true)
}

fn deterministic_roll_pct(bot_id: i64, now_ms: i64, item_self_id: u32) -> i32 {
    let mut x = (bot_id as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (now_ms as u64).rotate_left(17)
        ^ u64::from(item_self_id);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x % 100) as i32
}

/// Runs a bounded round-robin cold-bot gear crafting / Luxury Shop / NPC-shop review pass
/// using `O(1)` bulk SQLite snapshot prefetch (`load_cold_economy_snapshots`).
///
/// Callers should flush any pending `LivingWorld` persist queue before invoking this
/// function so SQLite `bot_life_state` and `items` reflect the latest committed state.
#[allow(clippy::too_many_arguments)]
pub fn tick_cold_gear_economy(
    world: &LoadedWorldData,
    catalog: &ColdGearCatalog,
    bots: &mut [BotState],
    store: &Arc<Mutex<WorldStore>>,
    cursor: usize,
    now_ms: i64,
    policy: ColdEconomyPolicy,
    max_per_review: usize,
    extra_reserves: &HashMap<i64, i64>,
    unavailable_ids: &HashSet<i64>,
) -> ColdEconomyTickSummary {
    let mut summary = ColdEconomyTickSummary {
        next_cursor: cursor,
        ..ColdEconomyTickSummary::default()
    };
    if bots.is_empty() || max_per_review == 0 {
        return summary;
    }
    let n = bots.len();
    let start = cursor % n;
    let mut scanned = 0usize;
    let mut candidates = Vec::new();
    while scanned < n && candidates.len() < max_per_review {
        let idx = (start + scanned) % n;
        scanned += 1;
        let bot = &bots[idx];
        if !is_bot_cold_economy_eligible(bot)
            || unavailable_ids.contains(&bot.id)
            || bot.level < 20
        {
            summary.rejected_ineligible += 1;
            continue;
        }
        candidates.push(idx);
    }
    summary.scanned = scanned;
    summary.eligible = candidates.len();
    summary.next_cursor = (start + scanned) % n;
    if candidates.is_empty() {
        return summary;
    }

    let candidate_ids: Vec<i64> = candidates.iter().map(|&idx| bots[idx].id).collect();
    let Ok(mut st) = store.lock() else {
        return summary;
    };
    let (snapshots, read_queries) = match st.load_cold_economy_snapshots(&candidate_ids) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("[cold-economy] load_cold_economy_snapshots failed: {err}");
            return summary;
        }
    };
    summary.read_queries = read_queries;
    summary.snapshot_bots_loaded = snapshots.len();

    for idx in candidates {
        let bot_id = bots[idx].id;
        let Some(snap) = snapshots.get(&bot_id) else {
            summary.rejected_ineligible += 1;
            continue;
        };
        if !snap.has_life_row || snap.db_phase_hot || snap.has_active_shop {
            summary.rejected_ineligible += 1;
            continue;
        }
        let extra_reserve = extra_reserves.get(&bot_id).copied().unwrap_or(0);
        match plan_bot_cold_gear_excluding(
            world,
            catalog,
            &bots[idx],
            &snap.items,
            &snap.pet_item_ids,
            Some((snap.race, snap.class_id, snap.expand_inventory_level)),
            extra_reserve,
            policy,
            0,
        ) {
            PlanResult::Skipped {
                reason,
                skipped_dwarf_shot_recipes,
            } => {
                summary.skipped_dwarf_shot_recipes += skipped_dwarf_shot_recipes;
                match reason {
                    PlanSkipReason::InsufficientCapacity
                    | PlanSkipReason::InsufficientFunds
                    | PlanSkipReason::InsufficientMaterials => {
                        let mut crafted_mat = false;
                        if summary.material_crafts < MAX_MATERIAL_CRAFTS_PER_REVIEW {
                            if let Some(mat_plan) = plan_bot_material_craft(
                                world,
                                catalog,
                                &bots[idx],
                                &snap.items,
                                &snap.pet_item_ids,
                                policy,
                            ) {
                                match execute_bot_material_craft_with_snapshot(
                                    world,
                                    &mut st,
                                    &mut bots[idx],
                                    snap,
                                    &mat_plan,
                                    now_ms,
                                ) {
                                    Ok(true) => {
                                        summary.material_crafts += 1;
                                        crafted_mat = true;
                                    }
                                    Ok(false) => {}
                                    Err(err) => {
                                        eprintln!(
                                            "[cold-economy] material craft failed for bot {} item {}: {err}",
                                            mat_plan.character_id, mat_plan.product_id
                                        );
                                    }
                                }
                            }
                        }
                        if !crafted_mat {
                            match reason {
                                PlanSkipReason::InsufficientCapacity => {
                                    summary.rejected_capacity += 1
                                }
                                PlanSkipReason::InsufficientFunds => {
                                    summary.rejected_insufficient_funds += 1
                                }
                                PlanSkipReason::InsufficientMaterials => {
                                    summary.rejected_insufficient_materials += 1
                                }
                                _ => {}
                            }
                        }
                    }
                    PlanSkipReason::IneligibleBot | PlanSkipReason::LevelTooLow => {
                        summary.rejected_ineligible += 1
                    }
                    PlanSkipReason::NoUpgradeCandidates | PlanSkipReason::NotAdmitted => {}
                }
            }
            PlanResult::Planned(mut plan) => {
                summary.admitted_attempts += 1;
                plan.roll_pct = deterministic_roll_pct(bot_id, now_ms, plan.item_self_id);
                match execute_bot_cold_gear_with_snapshot(
                    world,
                    &mut st,
                    &mut bots[idx],
                    snap,
                    &plan,
                    now_ms,
                ) {
                    Ok(Some(ColdGearExecution::Upgraded(tr))) => {
                        match tr.channel {
                            AcquisitionChannel::Craft => summary.gear_crafts += 1,
                            AcquisitionChannel::DualSwordCraft => summary.dual_sword_crafts += 1,
                            AcquisitionChannel::NpcShop | AcquisitionChannel::LuxuryShop => {}
                        }
                        summary.transitions.push(tr);
                    }
                    Ok(Some(ColdGearExecution::CraftFailed { .. })) => {
                        summary.failed_crafts += 1;
                    }
                    Ok(None) => {}
                    Err(err)
                        if err.kind() == io::ErrorKind::InvalidInput
                            || err.kind() == io::ErrorKind::NotFound =>
                    {
                        let msg = err.to_string();
                        if msg.contains("material") {
                            summary.rejected_insufficient_materials += 1;
                        } else if msg.contains("capacity") || msg.contains("weight") {
                            summary.rejected_capacity += 1;
                        } else {
                            summary.rejected_insufficient_funds += 1;
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "[cold-economy] failed for bot {} item {}: {err}",
                            plan.character_id, plan.item_self_id
                        );
                    }
                }
            }
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::BotLifeRow;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    struct TestEnv {
        dir: PathBuf,
        world: Arc<LoadedWorldData>,
        catalog: Arc<ColdGearCatalog>,
        store: Arc<Mutex<WorldStore>>,
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn shared_world_and_catalog() -> (Arc<LoadedWorldData>, Arc<ColdGearCatalog>) {
        static CACHE: OnceLock<(Arc<LoadedWorldData>, Arc<ColdGearCatalog>)> = OnceLock::new();
        let (w, c) = CACHE.get_or_init(|| {
            let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
            let world = Arc::new(
                LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 world data"),
            );
            let catalog = Arc::new(ColdGearCatalog::build(&world));
            (world, catalog)
        });
        (Arc::clone(w), Arc::clone(c))
    }

    fn test_env(label: &str) -> TestEnv {
        let dir = std::env::temp_dir().join(format!(
            "l2_cold_economy_{label}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let (world, catalog) = shared_world_and_catalog();
        let db_path = dir.join("world.sqlite");
        let (mut raw_store, _) = WorldStore::open(&db_path).expect("open store");
        raw_store.set_world_data(Arc::clone(&world));
        let store = Arc::new(Mutex::new(raw_store));
        TestEnv {
            dir,
            world,
            catalog,
            store,
        }
    }

    fn spawn_bot(
        env: &TestEnv,
        name: &str,
        class_id: u32,
        race: i32,
        level: i32,
        adena: i64,
        phase: &str,
        activity: &str,
        now_ms: i64,
    ) -> BotState {
        let mut st = env.store.lock().expect("lock store");
        let id = st
            .create_bot_character(
                &format!("bot_{name}"),
                name,
                race,
                0,
                class_id as i32,
                level,
                (0, 0, 0),
                100.0,
                100.0,
                100.0,
                100.0,
            )
            .expect("create bot char");
        st.upsert_bot_life_states(&[BotLifeRow {
            character_id: id,
            account_name: format!("bot_{name}"),
            character_name: name.to_string(),
            level,
            class_id: class_id as i32,
            pvp: 0,
            exp: 0,
            sp: 0,
            adena,
            home_region: Some("human".to_string()),
            current_region: Some("human".to_string()),
            spot_id: Some("test".to_string()),
            activity: activity.to_string(),
            phase: phase.to_string(),
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            party_id: None,
            stats_json: "{}".to_string(),
            activity_started_at: Some(now_ms),
            next_resolve_at: Some(now_ms),
            last_resolved_at: Some(now_ms),
            updated_at: now_ms,
        }])
        .expect("upsert bot life state");
        BotState {
            id,
            account: format!("bot_{name}"),
            name: name.to_string(),
            class_id,
            race,
            sex: 0,
            level,
            exp: 0,
            sp: 0,
            adena,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            home_region: "human".to_string(),
            current_region: "human".to_string(),
            spot_id: "test".to_string(),
            spot_x: 0,
            spot_y: 0,
            spot_z: 0,
            mob_id: 0,
            mob_name: String::new(),
            mob_level: 1.0,
            mob_exp: 0.0,
            mob_sp: 0.0,
            mob_max_hp: 1.0,
            activity: activity.to_string(),
            phase: phase.to_string(),
            role: "fighter".to_string(),
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            target_x: 0,
            target_y: 0,
            target_z: 0,
            kill_progress: 0.0,
            next_resolve_ms: now_ms,
            last_resolved_ms: now_ms,
            activity_started_ms: now_ms,
            clan_id: 0,
            karma: 0,
            pvp: 0,
            party_id: None,
            dead: false,
            respawn_at_ms: 0,
            kills: 0,
            deaths: 0,
            town: "Giran".to_string(),
            merchant_title: None,
            market_stock: None,
            market_revision: 0,
            move_started_ms: 0,
            move_ends_ms: 0,
            move_from: (0, 0, 0),
            move_progress_sample_ms: 0,
            move_progress_loc: (0, 0, 0),
            move_stalled_samples: 0,
            observing_raid: None,
            route: Vec::new(),
            next_ambient_move_ms: 0,
            needs_geo_snap: false,
            geo_snap_epoch: 0,
            extra_stats: serde_json::Map::new(),
            afk_shop: None,
            afk_shop_backoff_until_ms: 0,
        }
    }

    fn give_item(env: &TestEnv, char_id: i64, self_id: u32, amount: i64, equip: bool) -> i64 {
        let wire = env.world.item_wire.get(&self_id).expect("item wire exists");
        let mut st = env.store.lock().expect("lock store");
        let created = st
            .add_item(
                char_id,
                AddItemSpec {
                    self_id,
                    name: wire.name.clone(),
                    amount,
                    enchant: 0,
                    slot: 0,
                    stackable: wire.stackable,
                },
            )
            .expect("add item");
        let id = created[0].id;
        if equip {
            st.apply_equip_changes(
                char_id,
                &[EquipStateChange {
                    item_id: id,
                    equipped: true,
                    slot: wire.slot as i32,
                }],
            )
            .expect("equip item");
        }
        id
    }

    fn db_life_adena(env: &TestEnv, char_id: i64) -> i64 {
        env.store
            .lock()
            .expect("lock store")
            .load_bot_life_states()
            .into_iter()
            .find(|r| r.character_id == char_id)
            .expect("life row")
            .adena
    }

    fn item_amount(env: &TestEnv, char_id: i64, self_id: u32) -> i64 {
        env.store
            .lock()
            .expect("lock store")
            .character_by_id(char_id)
            .expect("character")
            .items
            .iter()
            .filter(|i| i.self_id == self_id)
            .map(|i| i.amount)
            .sum()
    }

    #[test]
    fn catalog_loads_real_c4_tables_without_duplicates_or_epic_jewels() {
        let (_world, catalog) = shared_world_and_catalog();
        assert!(catalog.npc_shop_len() > 100, "real NPC shop entries loaded");
        assert!(catalog.luxury_shop_len() >= 30, "Galladucci + Alexandria luxury entries loaded");
        assert!(catalog.craft_recipes_len() > 100, "real C4 gear recipes loaded");
        assert!(catalog.material_recipes_len() > 20, "real C4 refined-material recipes loaded");
        assert!(catalog.npc_material_prices_len() >= 3, "real NPC-shop gemstones loaded");
        // Gear-craft materials present in npc_material_prices must reflect the
        // conservative maximum price across every NPC shop buy list (not first shop).
        for (item_id, expected_max_price) in [(2130, 1500), (2131, 3600), (2132, 12000)] {
            assert_eq!(
                catalog.npc_material_prices.get(&item_id).copied(),
                Some(expected_max_price),
                "expected conservative max NPC price across all shops for material {item_id}"
            );
        }
        // Shot-only NPC materials (Soul/Spirit Ore, Ropes of Magic) are intentionally
        // excluded from npc_material_prices because ColdGearCatalog skips shot recipes.
        for item_id in [1785, 3031, 5192, 5193, 5194, 5195] {
            assert_eq!(
                catalog.npc_material_prices.get(&item_id),
                None,
                "shot-only material {item_id} must stay absent from gear npc_material_prices"
            );
        }
        // Verify non-deduped npc_ids() -> fetch_for_npc() iteration surfaces the true
        // max base_price across all 9 multi-shop craft materials.
        let mut max_shop_prices: HashMap<u32, i64> = HashMap::new();
        for npc_id in npc_shop_ids() {
            for entry in fetch_npc_shop_for_npc(npc_id) {
                let (Ok(self_id), Some(price)) = (
                    u32::try_from(entry.self_id),
                    entry.base_price.and_then(round_positive_price),
                ) else {
                    continue;
                };
                max_shop_prices
                    .entry(self_id)
                    .and_modify(|cur| *cur = (*cur).max(price))
                    .or_insert(price);
            }
        }
        for (item_id, expected_max_price) in [
            (1785, 375),
            (2130, 1500),
            (2131, 3600),
            (2132, 12000),
            (3031, 600),
            (5192, 150),
            (5193, 225),
            (5194, 375),
            (5195, 480),
        ] {
            assert_eq!(
                max_shop_prices.get(&item_id).copied(),
                Some(expected_max_price),
                "expected max NPC buy-list price across all shops for material {item_id}"
            );
        }
        assert!(catalog.dual_swords_len() > 10, "real dual-sword combos loaded");
        assert!(catalog.shot_recipe_count() >= 5, "real graded shot recipes detected");
        assert_eq!(catalog.crystal_d_price(), Some(650));
        for id in EPIC_BOSS_JEWEL_IDS {
            assert!(!catalog.npc_shop.iter().any(|x| x.item.self_id == *id));
            assert!(!catalog.luxury_shop.iter().any(|x| x.item.self_id == *id));
            assert!(!catalog.craft_recipes.iter().any(|x| x.item.self_id == *id));
        }
    }

    #[test]
    fn npc_shop_uses_conservative_max_price_across_all_shops() {
        let (world, catalog) = shared_world_and_catalog();
        let mut first_seen_price: HashMap<u32, i64> = HashMap::new();
        let mut expected_max_price: HashMap<u32, i64> = HashMap::new();
        let mut distinct_prices: HashMap<u32, HashSet<i64>> = HashMap::new();
        for npc_id in npc_shop_ids() {
            for entry in fetch_npc_shop_for_npc(npc_id) {
                let Ok(self_id) = u32::try_from(entry.self_id) else {
                    continue;
                };
                let raw_price = entry
                    .base_price
                    .filter(|p| p.is_finite() && *p >= 1.0)
                    .or_else(|| {
                        world
                            .static_world
                            .get_item(self_id)
                            .map(|t| t.price)
                            .filter(|p| p.is_finite() && *p >= 1.0)
                    });
                let Some(price) = raw_price.and_then(round_positive_price) else {
                    continue;
                };
                first_seen_price.entry(self_id).or_insert(price);
                expected_max_price
                    .entry(self_id)
                    .and_modify(|cur| *cur = (*cur).max(price))
                    .or_insert(price);
                distinct_prices.entry(self_id).or_default().insert(price);
            }
        }

        // Catalog must be strictly sorted with no duplicate item ids.
        for pair in catalog.npc_shop.windows(2) {
            assert!(
                pair[0].item.self_id < pair[1].item.self_id,
                "npc_shop must be strictly sorted and deduplicated: {} vs {}",
                pair[0].item.self_id,
                pair[1].item.self_id
            );
        }

        // Every gear item priced in any NPC shop must appear with the exact cross-shop max.
        let mut catalog_prices: HashMap<u32, i64> = HashMap::with_capacity(catalog.npc_shop.len());
        let mut multi_price_gear_count = 0usize;
        let mut underpriced_first_seen_count = 0usize;
        for offer in &catalog.npc_shop {
            let self_id = offer.item.self_id;
            let expected = expected_max_price
                .get(&self_id)
                .copied()
                .unwrap_or_else(|| panic!("npc_shop item {self_id} missing from NPC buy lists"));
            assert_eq!(
                offer.price, expected,
                "npc_shop item {self_id} ({}) must use conservative max price across all shops",
                offer.item.name
            );
            if distinct_prices
                .get(&self_id)
                .is_some_and(|prices| prices.len() > 1)
            {
                multi_price_gear_count += 1;
                if first_seen_price.get(&self_id).copied() < Some(expected) {
                    underpriced_first_seen_count += 1;
                }
            }
            catalog_prices.insert(self_id, offer.price);
        }

        let expected_gear_count = expected_max_price
            .keys()
            .filter(|&&self_id| resolve_gear_item_def(&world, self_id).is_some())
            .count();
        assert_eq!(
            catalog.npc_shop.len(),
            expected_gear_count,
            "every gear item with a positive NPC shop price must be included in catalog.npc_shop"
        );

        // Pin the worst multi-price gear items (previously underpriced by first-seen dedup).
        for (item_id, expected_first, expected_max) in [
            (321u32, 1_672_000i64, 1_824_000i64),
            (1660, 1_540_000, 1_680_000),
            (318, 1_540_000, 1_680_000),
            (294, 1_540_000, 1_680_000),
            (279, 1_540_000, 1_680_000),
        ] {
            assert_eq!(
                first_seen_price.get(&item_id).copied(),
                Some(expected_first),
                "unexpected first-seen NPC shop price for gear item {item_id}"
            );
            assert_eq!(
                expected_max_price.get(&item_id).copied(),
                Some(expected_max),
                "unexpected max NPC shop price across all shops for gear item {item_id}"
            );
            assert_eq!(
                catalog_prices.get(&item_id).copied(),
                Some(expected_max),
                "catalog.npc_shop must price gear item {item_id} at cross-shop max"
            );
        }

        // Non-gear consumables have higher cross-shop max prices too, yet must stay
        // excluded from the gear-only catalog.npc_shop list.
        for (item_id, expected_max) in [(17u32, 3i64), (1060, 135)] {
            assert_eq!(
                expected_max_price.get(&item_id).copied(),
                Some(expected_max),
                "unexpected max NPC shop price across all shops for consumable {item_id}"
            );
            assert!(
                resolve_gear_item_def(&world, item_id).is_none(),
                "consumable {item_id} must not resolve as gear"
            );
            assert_eq!(
                catalog_prices.get(&item_id),
                None,
                "consumable {item_id} must stay absent from catalog.npc_shop"
            );
        }

        assert_eq!(multi_price_gear_count, 166);
        assert_eq!(underpriced_first_seen_count, 166);
    }

    #[test]
    fn npc_shop_upgrade_conserves_adena_equips_and_is_idempotent() {
        let env = test_env("npc_shop");
        let now_ms = 1_750_000_000_000i64;
        let offer = env
            .catalog
            .npc_shop
            .iter()
            .find(|o| o.item.grade == EnchantGrade::D && o.item.category == ItemCategory::Weapon && !o.item.is_magic_weapon && o.item.kind == "Weapon.Sword")
            .expect("real D-grade fighter sword in NPC shop")
            .clone();
        let reserve = personal_refill_reserve(EnchantGrade::D);
        let starting_adena = offer.price * 2 + reserve + 5_000;
        let mut bot = spawn_bot(&env, "NpcBuyer", 1, 0, 25, starting_adena, "cold", "hunting", now_ms);
        // Equip starter Short Sword (1) + Small Shield (19) so we verify real replacement.
        give_item(&env, bot.id, 1, 1, true);
        give_item(&env, bot.id, 19, 1, true);

        let plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::NpcShop,
            item_self_id: offer.item.self_id,
            item_name: offer.item.name.clone(),
            slot: offer.item.slot,
            target_grade: offer.item.grade,
            previous_item_self_id: Some(1),
            adena_cost: offer.price,
            materials_to_consume: Vec::new(),
            refill_reserve: reserve,
            recipe_or_list_id: None,
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        {
            let mut st = env.store.lock().expect("lock store");
            let res = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
                .expect("execute ok");
            let Some(ColdGearExecution::Upgraded(tr)) = res else {
                panic!("expected Upgraded transition, got {res:?}");
            };
            assert_eq!(tr.channel, AcquisitionChannel::NpcShop);
            assert_eq!(tr.adena_spent, offer.price);
            assert_eq!(tr.post_adena, starting_adena - offer.price);
            assert!(tr.equipped);
        }
        assert_eq!(bot.adena, starting_adena - offer.price);
        assert_eq!(db_life_adena(&env, bot.id), starting_adena - offer.price);
        assert_eq!(item_amount(&env, bot.id, ADENA_ITEM_ID), 0, "no stranded items(57)");
        assert_eq!(item_amount(&env, bot.id, offer.item.self_id), 1);

        // Retry with same plan is idempotent (already owned -> Ok(None), zero debit).
        {
            let mut st = env.store.lock().expect("lock store");
            let retry = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms + 1)
                .expect("retry ok");
            assert_eq!(retry, None);
        }
        assert_eq!(bot.adena, starting_adena - offer.price);
        assert_eq!(item_amount(&env, bot.id, offer.item.self_id), 1);
    }

    #[test]
    fn insufficient_adena_above_refill_reserve_rejects_with_zero_mutation() {
        let env = test_env("reserve_guard");
        let now_ms = 1_750_000_000_000i64;
        let offer = env
            .catalog
            .npc_shop
            .iter()
            .find(|o| o.item.grade == EnchantGrade::D && o.item.category == ItemCategory::Weapon)
            .expect("D-grade weapon")
            .clone();
        let reserve = personal_refill_reserve(EnchantGrade::D);
        // Wallet exceeds item price itself, but is 1 Adena short of price + reserve.
        let starting_adena = offer.price + reserve - 1;
        let mut bot = spawn_bot(&env, "PoorBuyer", 1, 0, 25, starting_adena, "cold", "hunting", now_ms);
        let plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::NpcShop,
            item_self_id: offer.item.self_id,
            item_name: offer.item.name.clone(),
            slot: offer.item.slot,
            target_grade: offer.item.grade,
            previous_item_self_id: None,
            adena_cost: offer.price,
            materials_to_consume: Vec::new(),
            refill_reserve: reserve,
            recipe_or_list_id: None,
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        let err = {
            let mut st = env.store.lock().expect("lock store");
            execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
                .expect_err("must reject shortfall below reserve")
        };
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(bot.adena, starting_adena);
        assert_eq!(db_life_adena(&env, bot.id), starting_adena);
        assert_eq!(item_amount(&env, bot.id, offer.item.self_id), 0);
        assert_eq!(item_amount(&env, bot.id, ADENA_ITEM_ID), 0);
    }

    #[test]
    fn craft_consumes_materials_atomically_and_rejects_shortfall_without_partial_debit() {
        let env = test_env("craft_mat");
        let now_ms = 1_750_000_000_000i64;
        let recipe = env
            .catalog
            .craft_recipes
            .iter()
            .find(|r| r.materials.len() >= 2 && r.success_rate == 100 && r.item.grade == EnchantGrade::D)
            .expect("multi-material 100% D-grade recipe")
            .clone();
        let mut bot = spawn_bot(&env, "Crafter", 1, 0, 30, 50_000, "cold", "hunting", now_ms);
        // Grant exact first material, but 1 unit short on the second material.
        give_item(&env, bot.id, recipe.materials[0].0, recipe.materials[0].1, false);
        give_item(&env, bot.id, recipe.materials[1].0, (recipe.materials[1].1 - 1).max(0), false);
        for &(mid, amt) in &recipe.materials[2..] {
            give_item(&env, bot.id, mid, amt, false);
        }
        let plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::Craft,
            item_self_id: recipe.item.self_id,
            item_name: recipe.item.name.clone(),
            slot: recipe.item.slot,
            target_grade: recipe.item.grade,
            previous_item_self_id: None,
            adena_cost: 0,
            materials_to_consume: recipe.materials.clone(),
            refill_reserve: personal_refill_reserve(EnchantGrade::D),
            recipe_or_list_id: Some(recipe.recipe_id),
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        {
            let mut st = env.store.lock().expect("lock store");
            let err = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
                .expect_err("must reject missing material");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }
        assert_eq!(item_amount(&env, bot.id, recipe.materials[0].0), recipe.materials[0].1, "zero partial debit");
        assert_eq!(item_amount(&env, bot.id, recipe.item.self_id), 0, "zero phantom product");

        // Add the missing 1 unit; atomic craft succeeds and consumes all materials to 0.
        give_item(&env, bot.id, recipe.materials[1].0, 1, false);
        {
            let mut st = env.store.lock().expect("lock store");
            let res = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms + 10)
                .expect("craft succeeds");
            let Some(ColdGearExecution::Upgraded(tr)) = res else {
                panic!("expected Upgraded craft, got {res:?}");
            };
            assert_eq!(tr.channel, AcquisitionChannel::Craft);
            assert_eq!(tr.adena_spent, 0);
            assert_eq!(tr.recipe_or_list_id, Some(recipe.recipe_id));
            assert!(tr.equipped);
        }
        for &(mid, _) in &recipe.materials {
            assert_eq!(item_amount(&env, bot.id, mid), 0);
        }
        assert_eq!(item_amount(&env, bot.id, recipe.item.self_id), 1);
    }

    #[test]
    fn failed_non_100_craft_consumes_materials_with_zero_product_duplication() {
        let env = test_env("craft_fail_roll");
        let now_ms = 1_750_000_000_000i64;
        let recipe = env
            .catalog
            .craft_recipes
            .iter()
            .find(|r| r.success_rate > 0 && r.success_rate < 100 && !r.materials.is_empty())
            .expect("real non-100% recipe")
            .clone();
        let mut bot = spawn_bot(&env, "RiskyCrafter", 1, 0, 62, 500_000, "cold", "hunting", now_ms);
        for &(mid, amt) in &recipe.materials {
            give_item(&env, bot.id, mid, amt, false);
        }
        let plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::Craft,
            item_self_id: recipe.item.self_id,
            item_name: recipe.item.name.clone(),
            slot: recipe.item.slot,
            target_grade: recipe.item.grade,
            previous_item_self_id: None,
            adena_cost: 0,
            materials_to_consume: recipe.materials.clone(),
            refill_reserve: personal_refill_reserve(EnchantGrade::A),
            recipe_or_list_id: Some(recipe.recipe_id),
            success_rate: recipe.success_rate,
            roll_pct: recipe.success_rate, // guaranteed failure
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        let mut st = env.store.lock().expect("lock store");
        let res = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
            .expect("failed craft executes cleanly");
        assert!(matches!(res, Some(ColdGearExecution::CraftFailed { .. })));
        drop(st);
        for &(mid, _) in &recipe.materials {
            assert_eq!(item_amount(&env, bot.id, mid), 0);
        }
        assert_eq!(item_amount(&env, bot.id, recipe.item.self_id), 0);
        assert_eq!(bot.adena, 500_000);
    }

    #[test]
    fn cold_dwarf_shots_on_credit_and_luxury_c_crystal_and_stamp_exemptions() {
        let env = test_env("exemptions");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();

        // 1. Dwarf shots-on-credit exemption (+ negative controls).
        assert!(is_exempt_cold_dwarf_shot_recipe(57, 4, 1463, policy));
        assert!(is_exempt_cold_dwarf_shot_recipe(53, 0, 2510, policy));
        assert!(!is_exempt_cold_dwarf_shot_recipe(1, 0, 1463, policy), "non-dwarf not exempt");
        assert!(
            !is_exempt_cold_dwarf_shot_recipe(
                57,
                4,
                1463,
                ColdEconomyPolicy {
                    cold_dwarf_shots_on_credit: false,
                    ..policy
                }
            ),
            "exemption off disables dwarf credit"
        );
        assert!(!is_exempt_cold_dwarf_shot_recipe(57, 4, 71, policy), "non-shot item not exempt");

        // 2. Luxury Shop C-grade crystal exemption (+ unwaived negative control + D-crystal Adena fallback).
        let lux = env
            .catalog
            .luxury_shop
            .iter()
            .find(|o| o.list_id == GALLADUCCI_NPC_ID && o.item.self_id == 71)
            .expect("Flamberge in Galladucci 7097")
            .clone();
        let d_req = lux.required.iter().find(|r| r.0 == CRYSTAL_D_ID).expect("D crystals").1;
        let c_req = lux.required.iter().find(|r| r.0 == CRYSTAL_C_ID).expect("C crystals").1;
        assert!(c_req > 0 && d_req > 0);

        let mut bot = spawn_bot(&env, "LuxBuyer", 2, 0, 42, 2_000_000, "cold", "hunting", now_ms);
        // Zero C crystals, partial D crystals (100 held, remaining paid in Adena at real price 650).
        give_item(&env, bot.id, CRYSTAL_D_ID, 100, false);
        let ch = env.store.lock().expect("lock").character_by_id(bot.id).expect("char");
        let plan_waived = plan_bot_cold_gear(&env.world, &env.catalog, &bot, &ch.items, 0, policy, 0);
        let PlanResult::Planned(act) = plan_waived else {
            panic!("expected waived Luxury plan via admit_gear, got {plan_waived:?}");
        };
        assert!(act.wish_evaluations > 0 && act.wish_rounds >= 1);
        assert_eq!(
            act.channel,
            AcquisitionChannel::LuxuryShop,
            "plan_bot_cold_gear must actually select a LuxuryShop upgrade, got {:?}",
            act
        );
        let selected_lux = env
            .catalog
            .luxury_shop
            .iter()
            .find(|o| o.item.self_id == act.item_self_id)
            .expect("planned Luxury item must exist in real catalog")
            .clone();
        assert!(
            selected_lux.required.iter().any(|r| r.0 == CRYSTAL_C_ID),
            "planned Luxury item {} must exercise C-crystal waiver",
            selected_lux.item.self_id
        );
        // Verify unwaived policy rejects the exact planned Luxury item for missing C crystals.
        let unwaived = ColdEconomyPolicy {
            waive_luxury_c_crystals: false,
            luxury_d_crystal_adena_fallback: false,
            ..policy
        };
        let held = unequipped_item_totals(&ch.items).expect("held");
        let unwaived_cost = resolve_candidate_cost(
            AcquisitionChannel::LuxuryShop,
            &selected_lux.required,
            None,
            &held,
            &env.catalog,
            unwaived,
        )
        .expect("cost");
        assert!(unwaived_cost.missing_materials, "unwaived Luxury Shop must require C crystals");

        // Also check Flamberge (71) specifically for partial D-crystal Adena fallback math at 650.
        let flamberge_unwaived = resolve_candidate_cost(
            AcquisitionChannel::LuxuryShop,
            &lux.required,
            None,
            &held,
            &env.catalog,
            unwaived,
        )
        .expect("flamberge unwaived cost");
        assert!(flamberge_unwaived.missing_materials);
        let waived_cost = resolve_candidate_cost(
            AcquisitionChannel::LuxuryShop,
            &lux.required,
            None,
            &held,
            &env.catalog,
            policy,
        )
        .expect("waived cost");
        assert!(!waived_cost.missing_materials);
        let expected_adena = (d_req - 100) * 650;
        assert_eq!(waived_cost.adena_cost, expected_adena);
        assert_eq!(waived_cost.materials_to_consume, vec![(CRYSTAL_D_ID, 100)]);

        // Execute the exact plan returned by plan_bot_cold_gear (no manual reconstruction).
        let planned_expected_cost = resolve_candidate_cost(
            AcquisitionChannel::LuxuryShop,
            &selected_lux.required,
            None,
            &held,
            &env.catalog,
            policy,
        )
        .expect("planned luxury cost");
        assert_eq!(act.adena_cost, planned_expected_cost.adena_cost);
        assert!(
            act.adena_cost > 0,
            "planned Luxury item {} must exercise partial D-crystal Adena fallback",
            act.item_self_id
        );
        assert_eq!(act.materials_to_consume, planned_expected_cost.materials_to_consume);
        let held_d_before = item_amount(&env, bot.id, CRYSTAL_D_ID);
        let consumed_d = planned_expected_cost
            .materials_to_consume
            .iter()
            .filter(|r| r.0 == CRYSTAL_D_ID)
            .map(|r| r.1)
            .sum::<i64>();
        {
            let mut st = env.store.lock().expect("lock");
            let exec = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &act, now_ms)
                .expect("execute luxury ok");
            assert!(matches!(exec, Some(ColdGearExecution::Upgraded(_))));
        }
        assert_eq!(item_amount(&env, bot.id, CRYSTAL_D_ID), held_d_before - consumed_d);
        assert_eq!(item_amount(&env, bot.id, CRYSTAL_C_ID), 0);
        assert_eq!(bot.adena, 2_000_000 - act.adena_cost);
        assert_eq!(db_life_adena(&env, bot.id), 2_000_000 - act.adena_cost);
        assert_eq!(item_amount(&env, bot.id, act.item_self_id), 1);

        // 3. Dualsword Craft Stamp (5126) exemption (+ negative control).
        let dual = env
            .catalog
            .dual_swords
            .iter()
            .find(|d| d.required.iter().any(|r| r.0 == DUAL_CRAFT_STAMP_ID))
            .expect("real dual-sword entry requiring Dualsword Craft Stamp 5126")
            .clone();
        let req_waived = effective_exchange_requirements(
            AcquisitionChannel::DualSwordCraft,
            &dual.required,
            policy,
        )
        .expect("waived req");
        assert!(!req_waived.iter().any(|r| r.0 == DUAL_CRAFT_STAMP_ID));
        let req_unwaived = effective_exchange_requirements(
            AcquisitionChannel::DualSwordCraft,
            &dual.required,
            ColdEconomyPolicy {
                waive_dual_craft_stamp: false,
                ..policy
            },
        )
        .expect("unwaived req");
        assert!(req_unwaived.iter().any(|r| r.0 == DUAL_CRAFT_STAMP_ID));
        // Duplicate requirement rows aggregate cleanly via checked_add.
        let dup = effective_exchange_requirements(
            AcquisitionChannel::DualSwordCraft,
            &[(123, 1), (123, 1), (DUAL_CRAFT_STAMP_ID, 1)],
            policy,
        )
        .expect("dup aggregate");
        assert_eq!(dup, vec![(123, 2)]);
        assert_eq!(
            effective_exchange_requirements(
                AcquisitionChannel::Craft,
                &[(1864, i64::MAX), (1864, 1)],
                policy
            ),
            None,
            "overflow must reject cleanly"
        );
    }

    #[test]
    fn failed_exchange_rolls_back_staged_adena_to_life_state() {
        let env = test_env("rollback_adena");
        let now_ms = 1_750_000_000_000i64;
        let lux = env
            .catalog
            .luxury_shop
            .iter()
            .find(|o| o.list_id == GALLADUCCI_NPC_ID && o.item.self_id == 71)
            .expect("Flamberge")
            .clone();
        let start_adena = 2_000_000i64;
        let mut bot = spawn_bot(&env, "RollbackBot", 2, 0, 42, start_adena, "cold", "hunting", now_ms);
        // Put 100 D crystals in inventory, then simulate a race by passing an extra non-existent material
        // inside a direct store transaction check. Here we verify pre-flight catches shortfall with zero debit.
        give_item(&env, bot.id, CRYSTAL_D_ID, 100, false);
        let plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::LuxuryShop,
            item_self_id: lux.item.self_id,
            item_name: lux.item.name.clone(),
            slot: lux.item.slot,
            target_grade: lux.item.grade,
            previous_item_self_id: None,
            adena_cost: 500_000,
            materials_to_consume: vec![(CRYSTAL_D_ID, 200)],
            refill_reserve: personal_refill_reserve(EnchantGrade::C),
            recipe_or_list_id: Some(GALLADUCCI_NPC_ID),
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        let mut st = env.store.lock().expect("lock");
        let err = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
            .expect_err("must reject material shortfall");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        drop(st);
        assert_eq!(bot.adena, start_adena);
        assert_eq!(db_life_adena(&env, bot.id), start_adena);
        assert_eq!(item_amount(&env, bot.id, ADENA_ITEM_ID), 0);
        assert_eq!(item_amount(&env, bot.id, CRYSTAL_D_ID), 100);
        assert_eq!(item_amount(&env, bot.id, 71), 0);

        // Also test live mid-flight rollback if `exchange_items` fails after adena staging.
        let mut st = env.store.lock().expect("lock");
        let post = st
            .transfer_bot_adena_to_items_atomic(bot.id, 500_000, Some(bot.adena), now_ms + 1)
            .expect("stage")
            .expect("some");
        bot.adena = post;
        let _ = st
            .exchange_items(
                bot.id,
                &[(ADENA_ITEM_ID, 500_000), (CRYSTAL_D_ID, 9_999)],
                &[AddItemSpec {
                    self_id: 71,
                    name: "Flamberge".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                }],
            )
            .expect_err("shortfall aborts exchange_items");
        let (restored, _) = st
            .reconcile_bot_items_adena_to_life_atomic(bot.id, now_ms + 2)
            .expect("reconcile")
            .expect("some");
        bot.adena = restored;
        drop(st);
        assert_eq!(bot.adena, start_adena);
        assert_eq!(db_life_adena(&env, bot.id), start_adena);
        assert_eq!(item_amount(&env, bot.id, ADENA_ITEM_ID), 0);
        assert_eq!(item_amount(&env, bot.id, 71), 0);
    }

    #[test]
    fn negative_controls_block_dead_seated_companion_hot_and_under_level_bots() {
        let env = test_env("neg_controls");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();

        let mut dead = spawn_bot(&env, "Dead", 1, 0, 45, 5_000_000, "cold", "hunting", now_ms);
        dead.dead = true;
        let seated_merchant = spawn_bot(&env, "Merch", 1, 0, 45, 5_000_000, "cold", "merchant", now_ms);
        let mut seated_craft = spawn_bot(&env, "CraftShop", 57, 4, 45, 5_000_000, "cold", "crafting", now_ms);
        seated_craft
            .extra_stats
            .insert("craftShop".to_string(), serde_json::json!({ "open": true }));
        let companion = spawn_bot(&env, "Comp", 1, 0, 45, 5_000_000, "hot", "party_companion", now_ms);
        let hot = spawn_bot(&env, "Hot", 1, 0, 45, 5_000_000, "hot", "hunting", now_ms);
        let low_lv = spawn_bot(&env, "Newbie", 1, 0, 19, 5_000_000, "cold", "hunting", now_ms);
        let poor = spawn_bot(&env, "Poor", 1, 0, 45, 5_000, "cold", "hunting", now_ms);
        let leader = spawn_bot(&env, "Leader", 1, 0, 45, 5_000_000, "cold", "hunting", now_ms);

        let mut bots = vec![dead, seated_merchant, seated_craft, companion, hot, low_lv, poor, leader];
        let mut extra_reserves = HashMap::new();
        extra_reserves.insert(bots[7].id, 5_000_000);

        let summary = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots,
            &env.store,
            0,
            now_ms,
            policy,
            COLD_ECONOMY_MAX_PER_REVIEW,
            &extra_reserves,
            &HashSet::new(),
        );
        assert!(summary.transitions.is_empty(), "none of the negative-control bots may upgrade");
        assert!(summary.rejected_ineligible >= 6);
        assert!(summary.rejected_insufficient_funds >= 2);
        for bot in &bots {
            assert_eq!(db_life_adena(&env, bot.id), bot.adena);
        }
    }

    #[test]
    fn tick_advances_d_to_c_and_second_tick_skips_duplicate_and_emits_no_fake_events() {
        let env = test_env("tier_prog");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();

        // Equip NG Short Sword (1) and advance Lv 42 fighter with Adena to buy C-grade upgrade.
        let bot = spawn_bot(&env, "Climber", 2, 0, 42, 3_000_000, "cold", "hunting", now_ms);
        give_item(&env, bot.id, 1, 1, true);
        let mut bots = vec![bot];
        let reserves = HashMap::new();

        let first = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots,
            &env.store,
            0,
            now_ms,
            policy,
            1,
            &reserves,
            &HashSet::new(),
        );
        assert_eq!(first.transitions.len(), 1);
        let tr = &first.transitions[0];
        assert!(tr.target_grade >= EnchantGrade::D && tr.target_grade <= EnchantGrade::C);
        assert!(tr.wish_evaluations > 0 && tr.wish_rounds >= 1);
        assert_eq!(db_life_adena(&env, bots[0].id), tr.post_adena);
        assert_eq!(item_amount(&env, bots[0].id, tr.item_self_id), 1);

        // Two-handed equip rule check: equipping a 2H weapon unequips shield (19).
        let char_items = env
            .store
            .lock()
            .expect("lock")
            .character_by_id(bots[0].id)
            .expect("char")
            .items;
        let dummy_shield_id = give_item(&env, bots[0].id, 19, 1, true);
        let with_shield = env
            .store
            .lock()
            .expect("lock")
            .character_by_id(bots[0].id)
            .expect("char")
            .items;
        let eq_changes = compute_equip_changes(&env.world, &with_shield, 999_999, 14);
        assert!(eq_changes.iter().any(|c| c.item_id == dummy_shield_id && !c.equipped));
        assert!(eq_changes.iter().any(|c| c.item_id == 999_999 && c.equipped && c.slot == 14));
        assert!(char_items.iter().any(|i| i.self_id == tr.item_self_id && i.equipped));

        // Second tick while still richly funded must skip the already-owned item (never duplicate).
        let adena_before_second = bots[0].adena;
        assert!(adena_before_second > personal_refill_reserve(EnchantGrade::C) + 500_000);
        let second = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots,
            &env.store,
            0,
            now_ms + 10_000,
            policy,
            1,
            &reserves,
            &HashSet::new(),
        );
        assert!(
            second.transitions.iter().all(|t| t.item_self_id != tr.item_self_id),
            "funded second tick must never re-buy already-owned item {}",
            tr.item_self_id
        );
        assert_eq!(item_amount(&env, bots[0].id, tr.item_self_id), 1);

        // Drain funds to reserve -> third tick emits zero fake transitions.
        bots[0].adena = personal_refill_reserve(EnchantGrade::C);
        env.store
            .lock()
            .expect("lock")
            .upsert_bot_life_states(&[BotLifeRow {
                character_id: bots[0].id,
                account_name: bots[0].account.clone(),
                character_name: bots[0].name.clone(),
                level: bots[0].level,
                class_id: bots[0].class_id as i32,
                pvp: 0,
                exp: 0,
                sp: 0,
                adena: bots[0].adena,
                home_region: Some("human".to_string()),
                current_region: Some("human".to_string()),
                spot_id: Some("test".to_string()),
                activity: "hunting".to_string(),
                phase: "cold".to_string(),
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                party_id: None,
                stats_json: "{}".to_string(),
                activity_started_at: Some(now_ms),
                next_resolve_at: Some(now_ms),
                last_resolved_at: Some(now_ms),
                updated_at: now_ms,
            }])
            .expect("update adena");
        let third = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots,
            &env.store,
            0,
            now_ms + 20_000,
            policy,
            1,
            &reserves,
            &HashSet::new(),
        );
        assert!(third.transitions.is_empty());
        assert_eq!(item_amount(&env, bots[0].id, tr.item_self_id), 1);
    }

    #[test]
    fn dwarf_tick_reports_skipped_shot_recipes() {
        let env = test_env("dwarf_shots");
        let now_ms = 1_750_000_000_000i64;
        let mut dwarf = spawn_bot(&env, "DwarfArtisan", 57, 4, 42, 10_000, "cold", "hunting", now_ms);
        let mut bots = vec![dwarf];
        let reserves = HashMap::new();
        let summary = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots,
            &env.store,
            0,
            now_ms,
            ColdEconomyPolicy::default(),
            1,
            &reserves,
            &HashSet::new(),
        );
        assert!(summary.skipped_dwarf_shot_recipes >= 5);
        assert!(summary.transitions.is_empty());
        // Check non-dwarf gets zero dwarf-shot credit skips.
        dwarf = spawn_bot(&env, "HumanFighter", 2, 0, 42, 10_000, "cold", "hunting", now_ms);
        let mut hbots = vec![dwarf];
        let hsummary = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut hbots,
            &env.store,
            0,
            now_ms,
            ColdEconomyPolicy::default(),
            1,
            &reserves,
            &HashSet::new(),
        );
        assert_eq!(hsummary.skipped_dwarf_shot_recipes, 0);
    }

    #[test]
    fn dual_sword_forge_waives_stamp_conserves_ingredients_and_rejects_unwaived() {
        let env = test_env("dual_sword");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();
        let dual = env
            .catalog
            .dual_swords
            .iter()
            .find(|d| d.required.iter().any(|r| r.0 == DUAL_CRAFT_STAMP_ID))
            .expect("real dual sword requiring stamp 5126")
            .clone();
        let waived_req = effective_exchange_requirements(
            AcquisitionChannel::DualSwordCraft,
            &dual.required,
            policy,
        )
        .expect("waived req");
        assert!(!waived_req.iter().any(|r| r.0 == DUAL_CRAFT_STAMP_ID));

        let mut bot = spawn_bot(
            &env,
            "DualSmith",
            2,
            0,
            dual.item.grade.level_for_grade().max(48),
            500_000,
            "cold",
            "hunting",
            now_ms,
        );
        // Grant exact non-stamp ingredients (zero 5126 stamp).
        for &(id, amt) in &waived_req {
            give_item(&env, bot.id, id, amt, false);
        }
        let ch = env.store.lock().expect("lock").character_by_id(bot.id).expect("char");
        let held = unequipped_item_totals(&ch.items).expect("held");
        let unwaived_cost = resolve_candidate_cost(
            AcquisitionChannel::DualSwordCraft,
            &dual.required,
            None,
            &held,
            &env.catalog,
            ColdEconomyPolicy {
                waive_dual_craft_stamp: false,
                ..policy
            },
        )
        .expect("unwaived cost");
        assert!(unwaived_cost.missing_materials, "unwaived dual-sword must require stamp 5126");

        let waived_cost = resolve_candidate_cost(
            AcquisitionChannel::DualSwordCraft,
            &dual.required,
            None,
            &held,
            &env.catalog,
            policy,
        )
        .expect("waived cost");
        assert!(!waived_cost.missing_materials);
        let plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::DualSwordCraft,
            item_self_id: dual.item.self_id,
            item_name: dual.item.name.clone(),
            slot: dual.item.slot,
            target_grade: dual.item.grade,
            previous_item_self_id: None,
            adena_cost: waived_cost.adena_cost,
            materials_to_consume: waived_cost.materials_to_consume.clone(),
            refill_reserve: personal_refill_reserve(dual.item.grade),
            recipe_or_list_id: None,
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        {
            let mut st = env.store.lock().expect("lock");
            let res = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
                .expect("dual-sword forge succeeds without stamp 5126");
            assert!(matches!(res, Some(ColdGearExecution::Upgraded(_))));
        }
        assert_eq!(item_amount(&env, bot.id, DUAL_CRAFT_STAMP_ID), 0);
        assert_eq!(item_amount(&env, bot.id, dual.item.self_id), 1);
        for &(id, _) in &waived_cost.materials_to_consume {
            assert_eq!(item_amount(&env, bot.id, id), 0, "ingredient {id} consumed");
        }
    }

    #[test]
    fn full_tier_d_to_c_to_b_progression_and_armor_slot_rules() {
        let env = test_env("d_c_b_tiers");
        let now_ms = 1_750_000_000_000i64;
        let d_wpn = env
            .catalog
            .npc_shop
            .iter()
            .chain(std::iter::empty())
            .find(|o| o.item.grade == EnchantGrade::D && o.item.kind == "Weapon.Sword" && !o.item.is_magic_weapon)
            .cloned()
            .or_else(|| {
                env.catalog
                    .craft_recipes
                    .iter()
                    .find(|r| r.item.grade == EnchantGrade::D && r.item.kind == "Weapon.Sword" && !r.item.is_magic_weapon)
                    .map(|r| NpcShopGearDef {
                        item: r.item.clone(),
                        price: 409_000,
                    })
            })
            .expect("D-grade sword");
        let c_wpn = env
            .catalog
            .luxury_shop
            .iter()
            .find(|o| o.list_id == GALLADUCCI_NPC_ID && o.item.grade == EnchantGrade::C && o.item.kind == "Weapon.Sword" && !o.item.is_magic_weapon)
            .expect("C-grade sword in Galladucci")
            .clone();
        let b_recipe = env
            .catalog
            .craft_recipes
            .iter()
            .find(|r| r.item.grade == EnchantGrade::B && r.item.category == ItemCategory::Weapon && !r.item.is_magic_weapon)
            .expect("B-grade weapon recipe")
            .clone();

        let mut bot = spawn_bot(&env, "TierClimber", 2, 0, 25, 20_000_000, "cold", "hunting", now_ms);
        // Step 1: D-grade equipped via real NPC/starter upgrade.
        give_item(&env, bot.id, d_wpn.item.self_id, 1, true);
        // Step 2: Advance to Lv 45; Luxury C-grade sword replaces D-grade (C crystals waived, D crystals held).
        bot.level = 45;
        let c_d_amt = c_wpn.required.iter().find(|r| r.0 == CRYSTAL_D_ID).expect("D crystals").1;
        give_item(&env, bot.id, CRYSTAL_D_ID, c_d_amt, false);
        let c_plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::LuxuryShop,
            item_self_id: c_wpn.item.self_id,
            item_name: c_wpn.item.name.clone(),
            slot: c_wpn.item.slot,
            target_grade: EnchantGrade::C,
            previous_item_self_id: Some(d_wpn.item.self_id),
            adena_cost: 0,
            materials_to_consume: vec![(CRYSTAL_D_ID, c_d_amt)],
            refill_reserve: personal_refill_reserve(EnchantGrade::C),
            recipe_or_list_id: Some(GALLADUCCI_NPC_ID),
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        {
            let mut st = env.store.lock().expect("lock");
            let r = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &c_plan, now_ms)
                .expect("C upgrade ok");
            assert!(matches!(r, Some(ColdGearExecution::Upgraded(_))));
        }
        // Step 3: Advance to Lv 55; real B-grade weapon craft replaces C-grade.
        bot.level = 55;
        for &(mid, amt) in &b_recipe.materials {
            give_item(&env, bot.id, mid, amt, false);
        }
        let b_plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::Craft,
            item_self_id: b_recipe.item.self_id,
            item_name: b_recipe.item.name.clone(),
            slot: b_recipe.item.slot,
            target_grade: EnchantGrade::B,
            previous_item_self_id: Some(c_wpn.item.self_id),
            adena_cost: 0,
            materials_to_consume: b_recipe.materials.clone(),
            refill_reserve: personal_refill_reserve(EnchantGrade::B),
            recipe_or_list_id: Some(b_recipe.recipe_id),
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        {
            let mut st = env.store.lock().expect("lock");
            let r = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &b_plan, now_ms + 1)
                .expect("B upgrade ok");
            assert!(matches!(r, Some(ColdGearExecution::Upgraded(_))));
        }
        let ch = env.store.lock().expect("lock").character_by_id(bot.id).expect("char");
        let equipped_wpns: Vec<u32> = ch
            .items
            .iter()
            .filter(|i| i.equipped && i.self_id != 0)
            .map(|i| i.self_id)
            .collect();
        assert_eq!(equipped_wpns, vec![b_recipe.item.self_id], "only B-grade weapon equipped");
        assert!(!is_strict_upgrade(
            &d_wpn.item,
            EnchantGrade::B,
            &baseline_for_slot(&equipped_items_with_defs(&env.world, &ch.items), d_wpn.item.slot),
            &ch.items.iter().map(|i| i.self_id).collect(),
        ), "downgrade to D must be rejected");
        assert!(!is_strict_upgrade(
            &c_wpn.item,
            EnchantGrade::B,
            &baseline_for_slot(&equipped_items_with_defs(&env.world, &ch.items), c_wpn.item.slot),
            &ch.items.iter().map(|i| i.self_id).collect(),
        ), "downgrade to C must be rejected");

        // Full-body armor (slot 15) unequips chest (10) + legs (11).
        let chest_id = give_item(&env, bot.id, 26, 1, true); // Bronze Breastplate (slot 10)
        let legs_id = give_item(&env, bot.id, 34, 1, true); // Bronze Gaiters (slot 11)
        let items_with_body = env.store.lock().expect("lock").character_by_id(bot.id).expect("char").items;
        let fb_changes = compute_equip_changes(&env.world, &items_with_body, 888_888, 15);
        assert!(fb_changes.iter().any(|c| c.item_id == chest_id && !c.equipped));
        assert!(fb_changes.iter().any(|c| c.item_id == legs_id && !c.equipped));
        assert!(fb_changes.iter().any(|c| c.item_id == 888_888 && c.equipped && c.slot == 15));

        // Negative adena cost rejected with zero mutation.
        let bad_plan = PlannedColdGearAction {
            adena_cost: -1,
            ..b_plan
        };
        let mut st = env.store.lock().expect("lock");
        assert!(execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &bad_plan, now_ms + 2).is_err());
    }

    #[test]
    fn paired_accessories_assign_left_slots_and_displace_weakest_slot() {
        let env = test_env("paired_slots");
        let now_ms = 1_750_000_000_000i64;
        let bot = spawn_bot(&env, "JewelWearer", 2, 0, 45, 5_000_000, "cold", "hunting", now_ms);

        // Two distinct C-grade rings (883 Aquastone Ring, 885 Ring of Ages; canonical slot 4).
        let ring1_id = give_item(&env, bot.id, 883, 1, false);
        let empty = env.store.lock().expect("lock").character_by_id(bot.id).expect("char").items;
        let eq1 = compute_equip_changes(&env.world, &empty, ring1_id, SLOT_FINGER_R as u32);
        assert_eq!(eq1, vec![EquipStateChange { item_id: ring1_id, equipped: true, slot: SLOT_FINGER_R }]);
        env.store.lock().expect("lock").apply_equip_changes(bot.id, &eq1).expect("equip r1");

        let ring2_id = give_item(&env, bot.id, 885, 1, false);
        let with_r1 = env.store.lock().expect("lock").character_by_id(bot.id).expect("char").items;
        let eq2 = compute_equip_changes(&env.world, &with_r1, ring2_id, SLOT_FINGER_R as u32);
        assert_eq!(eq2, vec![EquipStateChange { item_id: ring2_id, equipped: true, slot: SLOT_FINGER_L }]);
        env.store.lock().expect("lock").apply_equip_changes(bot.id, &eq2).expect("equip r2");

        // Place a weaker D-grade ring (881) in SLOT_FINGER_L while SLOT_FINGER_R holds 883;
        // equipping 885 must displace SLOT_FINGER_L and leave SLOT_FINGER_R intact.
        let weak_r_id = give_item(&env, bot.id, 881, 1, false);
        env.store
            .lock()
            .expect("lock")
            .apply_equip_changes(
                bot.id,
                &[
                    EquipStateChange { item_id: ring2_id, equipped: false, slot: 0 },
                    EquipStateChange { item_id: weak_r_id, equipped: true, slot: SLOT_FINGER_L },
                ],
            )
            .expect("swap weak ring into SLOT_FINGER_L");
        let with_both = env.store.lock().expect("lock").character_by_id(bot.id).expect("char").items;
        let eq3 = compute_equip_changes(&env.world, &with_both, ring2_id, SLOT_FINGER_R as u32);
        assert!(eq3.iter().any(|c| c.item_id == weak_r_id && !c.equipped));
        assert!(eq3.iter().any(|c| c.item_id == ring2_id && c.equipped && c.slot == SLOT_FINGER_L));
        assert!(!eq3.iter().any(|c| c.item_id == ring1_id), "stronger SLOT_FINGER_R ring must stay equipped");

        // Same invariant for paired earrings (852 Moonstone Earring, 854 Earring of Binding; canonical slot 1).
        let ear1_id = give_item(&env, bot.id, 852, 1, false);
        let with_e0 = env.store.lock().expect("lock").character_by_id(bot.id).expect("char").items;
        let ee1 = compute_equip_changes(&env.world, &with_e0, ear1_id, SLOT_EAR_R as u32);
        assert_eq!(ee1, vec![EquipStateChange { item_id: ear1_id, equipped: true, slot: SLOT_EAR_R }]);
        env.store.lock().expect("lock").apply_equip_changes(bot.id, &ee1).expect("equip e1");

        let ear2_id = give_item(&env, bot.id, 854, 1, false);
        let with_e1 = env.store.lock().expect("lock").character_by_id(bot.id).expect("char").items;
        let ee2 = compute_equip_changes(&env.world, &with_e1, ear2_id, SLOT_EAR_R as u32);
        assert_eq!(ee2, vec![EquipStateChange { item_id: ear2_id, equipped: true, slot: SLOT_EAR_L }]);
    }

    #[test]
    fn mat_desc_arena_isolates_stocked_only_from_luxury_adena_fallback_both_directions() {
        // End-to-end admit_gear check in both insertion orders:
        // (1) stocked-only (325 D <= 400 owned, buy_unit_price = 0) vs
        // (2) Luxury Shop partial fallback (2865 D > 400 owned, buy_unit_price = 650 -> 1_602_250.0) vs
        // (3) Luxury Shop zero-owned fallback (635 D, owned = 0, buy_unit_price = 650 -> 412_750.0) vs
        // (4) Craft/DualSwordCraft shortfall (635 D > 400 owned, buy_unit_price = 0 -> executable = false).
        let run_case = |fallback_first: bool, hour_adena: f64| {
            let mut map = HashMap::new();
            let mut descs = Vec::new();
            let mut paths = Vec::new();
            let mut reqs = Vec::new();
            let mut cands = Vec::new();
            let mut cand_keys = Vec::new();
            let mut stock_idx = Vec::new();
            let mut stock_owned = Vec::new();
            let mut stock_inc = Vec::new();

            let mut push_cand = |family: i32, rank: u32, req_amt: u64, owned: i64, buy_px: i64, val_h: f64| -> usize {
                let m_desc = resolve_or_insert_mat_desc(&mut map, &mut descs, &mut paths, CRYSTAL_D_ID, owned, buy_px);
                let req_start = reqs.len();
                reqs.push(WishReq {
                    child_node: m_desc,
                    amount: req_amt as f64,
                    once: false,
                    free_units: f64::INFINITY,
                    orig_index: 0,
                });
                let p_start = paths.len();
                paths.push(wish_craft_path(req_start, 1, 1.0));
                let target_desc = descs.len();
                descs.push(ArenaDescriptor {
                    is_item: true,
                    invalid: false,
                    path_start: p_start,
                    path_len: 1,
                    exit_or_price: 0.0,
                });
                let k_start = cand_keys.len();
                cand_keys.push(m_desc as i32);
                cand_keys.push(target_desc as i32);
                let s_start = stock_idx.len();
                stock_idx.push(m_desc as i32);
                stock_owned.push(owned.max(0) as u64);
                stock_inc.push(0);
                stock_idx.push(target_desc as i32);
                stock_owned.push(0);
                stock_inc.push(0);
                cands.push(make_admit_candidate(
                    family,
                    target_desc,
                    k_start,
                    2,
                    s_start,
                    2,
                    rank,
                    0.0,
                    val_h,
                    2.0,
                ));
                m_desc
            };

            let (d_stocked, d_fallback, d_craft_short);
            if fallback_first {
                d_fallback = push_cand(1, 0, 2_865, 400, 650, 500.0);
                d_stocked = push_cand(2, 1, 325, 400, 0, 400.0);
                d_craft_short = push_cand(3, 2, 635, 400, 0, 300.0);
            } else {
                d_stocked = push_cand(2, 1, 325, 400, 0, 400.0);
                d_fallback = push_cand(1, 0, 2_865, 400, 650, 500.0);
                d_craft_short = push_cand(3, 2, 635, 400, 0, 300.0);
            }
            let d_zero_owned = push_cand(4, 3, 635, 0, 650, 250.0);
            assert_ne!(d_stocked, d_fallback);
            assert_eq!(d_stocked, d_craft_short, "same (mat_id, 0) shares stocked-only descriptor");
            assert_ne!(d_zero_owned, d_craft_short);

            let path_trip_rows = vec![TripRow { fees: 0.0, hours: 0.0 }; paths.len()];
            let out = admit_gear(
                &descs,
                &paths,
                &reqs,
                &path_trip_rows,
                0,
                &cands,
                &cand_keys,
                &stock_idx,
                &stock_owned,
                &stock_inc,
                AdmitParams {
                    hour_adena,
                    wallet: 2_000_000.0,
                    refill_reserve: 0.0,
                    has_stock_for: true,
                    luxury: true,
                    gear_roots_limit: 8,
                    gear_rounds_limit: 8,
                    max_nodes: MAX_NODES,
                },
            )
            .expect("admit_gear ok");
            let by_rank = |r: u32| {
                out.admitted
                    .iter()
                    .find(|w| cands[w.cand_idx as usize].key_lex_rank == r)
            };
            let w_fb = by_rank(0).expect("partial fallback candidate must be admitted");
            assert!(w_fb.supported && w_fb.resolved, "partial fallback must be supported & resolved");
            assert_eq!(w_fb.price, ((2_865 - 400) * 650) as f64, "partial D-crystal fallback must price exact shortfall");

            let w_stocked = by_rank(1).expect("fully stocked candidate must be admitted");
            assert!(w_stocked.supported && w_stocked.resolved);
            assert_eq!(w_stocked.price, 0.0, "fully stocked candidate must cost 0.0");

            // `resolve_or_insert_mat_desc` retains `wish_owned_path` for `buy_unit_price == 0`,
            // so assert explicitly that rank 2 never leaks Luxury buy(650) pricing.
            // (Production filters `cost.missing_materials` before calling `admit_gear`.)
            let w_craft = by_rank(2).expect("stocked-only rank 2 candidate must be admitted");
            assert_ne!(
                w_craft.price,
                ((635 - 400) * 650) as f64,
                "Craft shortfall without buy path must NEVER leak Luxury buy(650) pricing"
            );
            assert_eq!(w_craft.price, 0.0, "stocked-only descriptor must have no buy price");

            let w_zero = by_rank(3).expect("zero-owned fallback candidate must be admitted");
            assert!(w_zero.supported && w_zero.resolved);
            assert_eq!(w_zero.price, (635 * 650) as f64, "zero-owned fallback must price full quantity, not single unit");

            assert!(w_fb.effort.is_finite(), "partial fallback effort must be finite (hour_adena={hour_adena})");
            assert!(w_stocked.effort.is_finite(), "fully stocked effort must be finite (hour_adena={hour_adena})");
            assert!(w_craft.effort.is_finite(), "stocked-only effort must be finite (hour_adena={hour_adena})");
            assert!(w_zero.effort.is_finite(), "zero-owned fallback effort must be finite (hour_adena={hour_adena})");
        };

        run_case(false, 100_000.0);
        run_case(true, 100_000.0);
        run_case(false, 0.0);
        run_case(true, 0.0);
    }

    #[test]
    fn reconcile_preserves_unsaved_in_memory_adena_when_draining_stray_items_adena() {
        let env = test_env("unsaved_adena");
        let now_ms = 1_700_000_000_000;
        let shop = env
            .catalog
            .npc_shop
            .iter()
            .find(|s| s.item.grade == EnchantGrade::D && s.price > 0)
            .expect("D-grade npc shop item")
            .clone();
        let reserve = personal_refill_reserve(EnchantGrade::D);
        let persisted_adena = reserve + shop.price;
        let unsaved_earnings = 99_500;
        let stray_items_adena = 500;
        let mut bot = spawn_bot(
            &env,
            "HeadlessUnsaved",
            0,
            0,
            30,
            persisted_adena,
            "cold",
            "hunting",
            now_ms,
        );
        give_item(&env, bot.id, ADENA_ITEM_ID, stray_items_adena, false);
        // Simulate earnings accrued in memory inside the periodic persist window.
        bot.adena += unsaved_earnings;

        let plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::NpcShop,
            item_self_id: shop.item.self_id,
            item_name: shop.item.name.clone(),
            slot: shop.item.slot,
            target_grade: shop.item.grade,
            previous_item_self_id: None,
            adena_cost: shop.price,
            materials_to_consume: Vec::new(),
            refill_reserve: reserve,
            recipe_or_list_id: None,
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        let expected_after = persisted_adena + unsaved_earnings + stray_items_adena - shop.price;
        {
            let mut st = env.store.lock().expect("lock");
            let res = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
                .expect("execute ok");
            assert!(matches!(res, Some(ColdGearExecution::Upgraded(_))));
        }
        assert_eq!(bot.adena, expected_after, "unsaved earnings and drained adena must both survive");
        assert_eq!(db_life_adena(&env, bot.id), expected_after);
        assert_eq!(item_amount(&env, bot.id, ADENA_ITEM_ID), 0);
        assert_eq!(item_amount(&env, bot.id, shop.item.self_id), 1);
    }

    #[test]
    fn formal_wear_alldress_is_excluded_from_candidates_but_unequipped_on_conflict() {
        let env = test_env("alldress_visibility");
        let now_ms = 1_700_000_000_000;
        assert!(
            resolve_gear_item_def(&env.world, 6408).is_none(),
            "Formal Wear (SLOT_ALLDRESS) must not be treated as an upgrade candidate"
        );
        let bot = spawn_bot(&env, "FormalBot", 0, 0, 30, 1_000_000, "cold", "hunting", now_ms);
        let dress_id = give_item(&env, bot.id, 6408, 1, true);
        let with_dress = env
            .store
            .lock()
            .expect("lock")
            .character_by_id(bot.id)
            .expect("char")
            .items;

        let chest_changes = compute_equip_changes(&env.world, &with_dress, 777_001, 10);
        assert!(
            chest_changes
                .iter()
                .any(|c| c.item_id == dress_id && !c.equipped && c.slot == 0),
            "equipping chest slot 10 must unequip Formal Wear (SLOT_ALLDRESS)"
        );
        assert!(
            chest_changes
                .iter()
                .any(|c| c.item_id == 777_001 && c.equipped && c.slot == 10)
        );

        let ring_changes = compute_equip_changes(&env.world, &with_dress, 777_002, SLOT_FINGER_R as u32);
        assert!(
            !ring_changes.iter().any(|c| c.item_id == dress_id),
            "equipping ring slot must leave Formal Wear equipped"
        );
        assert!(
            ring_changes
                .iter()
                .any(|c| c.item_id == 777_002 && c.equipped && c.slot == SLOT_FINGER_R)
        );
    }

    #[test]
    fn enchanted_unequipped_weapon_is_never_counted_or_consumed_as_ingredient() {
        let env = test_env("enchant_debit_guard");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();
        let dual = env
            .catalog
            .dual_swords
            .iter()
            .find(|d| {
                d.required.iter().any(|r| {
                    r.0 != ADENA_ITEM_ID
                        && r.0 != DUAL_CRAFT_STAMP_ID
                        && r.1 == 1
                        && env
                            .world
                            .item_wire
                            .get(&r.0)
                            .is_some_and(|w| !w.stackable)
                })
            })
            .expect("real dual sword consuming a non-stackable weapon")
            .clone();
        let waived_req = effective_exchange_requirements(
            AcquisitionChannel::DualSwordCraft,
            &dual.required,
            policy,
        )
        .expect("waived req");
        let weapon_id = waived_req
            .iter()
            .find(|&&(id, amt)| {
                id != ADENA_ITEM_ID
                    && amt == 1
                    && env.world.item_wire.get(&id).is_some_and(|w| !w.stackable)
            })
            .expect("non-stackable weapon ingredient")
            .0;

        let mut bot = spawn_bot(
            &env,
            "EnchGuard",
            2,
            0,
            dual.item.grade.level_for_grade().max(48),
            500_000,
            "cold",
            "hunting",
            now_ms,
        );

        // Insert the +7 enchanted copy FIRST so it holds the smaller SQLite row id.
        let enchanted_row_id = {
            let wire = env.world.item_wire.get(&weapon_id).expect("weapon wire");
            let mut st = env.store.lock().expect("lock store");
            st.add_item(
                bot.id,
                AddItemSpec {
                    self_id: weapon_id,
                    name: wire.name.clone(),
                    amount: 1,
                    enchant: 7,
                    slot: 0,
                    stackable: false,
                },
            )
            .expect("add +7 weapon")[0]
                .id
        };
        for &(id, amt) in &waived_req {
            if id != weapon_id {
                give_item(&env, bot.id, id, amt, false);
            }
        }

        // Only +7 copy exists: unequipped_item_totals must exclude it, planner marks missing,
        // and both direct DB debit and execute_bot_cold_gear_atomic must refuse consumption.
        let ch_only_ench = env
            .store
            .lock()
            .expect("lock")
            .character_by_id(bot.id)
            .expect("char");
        let held_only_ench = unequipped_item_totals(&ch_only_ench.items).expect("held");
        assert_eq!(held_only_ench.get(&weapon_id).copied().unwrap_or(0), 0);
        let cost_only_ench = resolve_candidate_cost(
            AcquisitionChannel::DualSwordCraft,
            &dual.required,
            None,
            &held_only_ench,
            &env.catalog,
            policy,
        )
        .expect("cost");
        assert!(cost_only_ench.missing_materials);

        let plan = PlannedColdGearAction {
            character_id: bot.id,
            channel: AcquisitionChannel::DualSwordCraft,
            item_self_id: dual.item.self_id,
            item_name: dual.item.name.clone(),
            slot: dual.item.slot,
            target_grade: dual.item.grade,
            previous_item_self_id: None,
            adena_cost: cost_only_ench.adena_cost,
            materials_to_consume: waived_req,
            refill_reserve: personal_refill_reserve(dual.item.grade),
            recipe_or_list_id: None,
            success_rate: 100,
            roll_pct: 0,
            equip_on_success: true,
            wish_evaluations: 1,
            wish_rounds: 1,
        };
        {
            let mut st = env.store.lock().expect("lock");
            assert!(
                st.exchange_items_unenchanted_debits(bot.id, &[(weapon_id, 1)], &[])
                    .is_err(),
                "unenchanted debit guard must reject +7 weapon"
            );
            assert!(
                execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
                    .is_err(),
                "cold gear executor must reject consuming +7 weapon"
            );
        }

        // Now add a +0 copy SECOND (larger SQLite row id). Only the +0 copy may be counted
        // and consumed while the earlier +7 row remains untouched.
        let plain_row_id = give_item(&env, bot.id, weapon_id, 1, false);
        assert!(enchanted_row_id < plain_row_id);
        let ch_both = env
            .store
            .lock()
            .expect("lock")
            .character_by_id(bot.id)
            .expect("char");
        let held_both = unequipped_item_totals(&ch_both.items).expect("held");
        assert_eq!(held_both.get(&weapon_id).copied().unwrap_or(0), 1);

        {
            let mut st = env.store.lock().expect("lock");
            let res = execute_bot_cold_gear_atomic(&env.world, &mut st, &mut bot, &plan, now_ms)
                .expect("dual-sword craft consumes +0 copy");
            assert!(matches!(res, Some(ColdGearExecution::Upgraded(_))));
        }

        let ch_after = env
            .store
            .lock()
            .expect("lock")
            .character_by_id(bot.id)
            .expect("char");
        let kept_ench = ch_after
            .items
            .iter()
            .find(|it| it.id == enchanted_row_id)
            .expect("+7 weapon must survive");
        assert_eq!(kept_ench.enchant, 7);
        assert!(
            !ch_after.items.iter().any(|it| it.id == plain_row_id),
            "+0 weapon copy must be consumed"
        );
        assert_eq!(item_amount(&env, bot.id, dual.item.self_id), 1);
    }

    #[test]
    fn cold_economy_eligibility_excludes_siege_and_raid_observers() {
        let env = test_env("eligibility");
        let mut bot = spawn_bot(&env, "EligBot", 2, 0, 40, 100_000, "cold", "hunting", 1_000);
        assert!(is_bot_cold_economy_eligible(&bot));

        for excluded_activity in [
            "siege",
            "siege_defend",
            "party_companion",
            "merchant",
            "olympiad",
        ] {
            bot.activity = excluded_activity.to_string();
            assert!(
                !is_bot_cold_economy_eligible(&bot),
                "activity {excluded_activity} must be ineligible"
            );
        }

        bot.activity = "hunting".to_string();
        bot.observing_raid = Some(12_372);
        assert!(!is_bot_cold_economy_eligible(&bot));

        bot.observing_raid = None;
        bot.phase = "hot".to_string();
        assert!(!is_bot_cold_economy_eligible(&bot));

        bot.phase = "cold".to_string();
        bot.dead = true;
        assert!(!is_bot_cold_economy_eligible(&bot));
    }

    fn find_mob_dropping(world: &LoadedWorldData, item_id: u32, want_spoil: bool) -> Option<(u32, f64, f64)> {
        let mut best: Option<(u32, f64, f64)> = None;
        for (&npc_id, tmpl) in &world.npc_templates {
            if tmpl.raid_boss || npc_id >= 10_000 || !tmpl.is_attackable() || tmpl.level <= 0 {
                continue;
            }
            let Some(rec) = world.static_world.get_reward(npc_id) else {
                continue;
            };
            let groups = if want_spoil { &rec.spoils } else { &rec.rewards };
            for g in groups {
                if g.epic || g.has_adena {
                    continue;
                }
                let ov = if g.overall.is_finite() { g.overall.max(0.0) } else { 0.0 };
                let total_w: f64 = g
                    .items
                    .iter()
                    .map(|x| (ov * x.chance.max(0.0) / 100.0).min(100.0))
                    .sum();
                if !(total_w > 0.0) {
                    continue;
                }
                for it in &g.items {
                    if it.item_id == item_id && it.chance > 0.0 {
                        let score = if want_spoil {
                            (ov * it.chance.max(0.0) / 100.0 / 100.0) * f64::from(it.max.max(1))
                        } else {
                            let w = (ov * it.chance.max(0.0) / 100.0).min(100.0);
                            (ov.min(100.0) / 100.0) * (w / total_w) * f64::from(it.max.max(1))
                        };
                        if best.is_none_or(|(_, _, prev)| score > prev) {
                            best = Some((npc_id, f64::from(tmpl.level), score));
                        }
                    }
                }
            }
        }
        best
    }

    fn allowed_non_adena_items(world: &LoadedWorldData, npc_id: u32, include_spoils: bool) -> HashSet<u32> {
        let mut allowed = HashSet::new();
        let Some(rec) = world.static_world.get_reward(npc_id) else {
            return allowed;
        };
        for g in &rec.rewards {
            if g.epic || g.has_adena {
                continue;
            }
            for it in &g.items {
                if it.item_id != ADENA_ITEM_ID {
                    allowed.insert(it.item_id);
                }
            }
        }
        if include_spoils {
            for g in &rec.spoils {
                if g.epic || g.has_adena {
                    continue;
                }
                for it in &g.items {
                    if it.item_id != ADENA_ITEM_ID {
                        allowed.insert(it.item_id);
                    }
                }
            }
        }
        allowed
    }

    #[test]
    fn cold_hunting_drops_and_spoils_respect_tables_spoiler_class_and_deep_blue() {
        let env = test_env("cold_loot_tables");
        let now_ms = 1_750_000_000_000i64;

        // Verify C4 spoiler class gating across full dwarf lineage.
        assert!(is_spoiler_bot(54)); // Scavenger
        assert!(is_spoiler_bot(55)); // Bounty Hunter
        assert!(is_spoiler_bot(117)); // Fortune Seeker
        for non_spoiler in [1u32, 2, 53, 56, 57, 118] {
            assert!(!is_spoiler_bot(non_spoiler), "class {non_spoiler} must not spoil");
        }

        // Real mob (Lv <= 50 so +25 truly triggers Deep Blue gap >= 9) whose spoil table has an item absent from its drops.
        let mut picked: Option<(u32, f64, u32)> = None;
        for (&npc_id, tmpl) in &env.world.npc_templates {
            if tmpl.raid_boss || npc_id >= 10_000 || !tmpl.is_attackable() || tmpl.level <= 0 || tmpl.level > 50 {
                continue;
            }
            let Some(rec) = env.world.static_world.get_reward(npc_id) else {
                continue;
            };
            let drop_only = allowed_non_adena_items(&env.world, npc_id, false);
            for g in &rec.spoils {
                if g.epic || g.has_adena {
                    continue;
                }
                for it in &g.items {
                    if it.item_id != ADENA_ITEM_ID
                        && !drop_only.contains(&it.item_id)
                        && it.chance >= 10.0
                    {
                        picked = Some((npc_id, f64::from(tmpl.level), it.item_id));
                        break;
                    }
                }
                if picked.is_some() {
                    break;
                }
            }
            if picked.is_some() {
                break;
            }
        }
        let (mob_id, mob_lv, spoil_only_item) =
            picked.expect("real C4 mob with high-chance spoil-only item");
        let drop_allowed = allowed_non_adena_items(&env.world, mob_id, false);
        let spoil_allowed = allowed_non_adena_items(&env.world, mob_id, true);
        let rates = RateProfile::default();

        // Scavenger rolls spoil-only items strictly inside reward+spoil tables and never Adena (57).
        let mut scavenger = spawn_bot(
            &env,
            "Scav",
            54,
            4,
            (mob_lv.round() as i32).max(1),
            10_000,
            "cold",
            "hunting",
            now_ms,
        );
        scavenger.mob_id = mob_id;
        scavenger.mob_level = mob_lv;
        scavenger.mob_exp = 100.0;
        let scav_specs = roll_cold_hunting_loot(&env.world, &scavenger, mob_id, mob_lv, 120, &rates, now_ms);
        assert!(!scav_specs.is_empty());
        assert!(scav_specs.iter().all(|s| s.self_id != ADENA_ITEM_ID));
        assert!(scav_specs.iter().all(|s| spoil_allowed.contains(&s.self_id)));
        assert!(
            scav_specs.iter().any(|s| s.self_id == spoil_only_item),
            "spoiler bot must accrue real spoil-only item {spoil_only_item} from mob {mob_id}"
        );

        // Non-spoiler Artisan (56) and Human Fighter (2) NEVER roll spoil-only items.
        for (label, cls, race) in [("Artisan", 56u32, 4), ("Fighter", 2u32, 0)] {
            let mut other = spawn_bot(
                &env,
                label,
                cls,
                race,
                (mob_lv.round() as i32).max(1),
                10_000,
                "cold",
                "hunting",
                now_ms,
            );
            other.mob_id = mob_id;
            other.mob_level = mob_lv;
            other.mob_exp = 100.0;
            let specs = roll_cold_hunting_loot(&env.world, &other, mob_id, mob_lv, 120, &rates, now_ms);
            assert!(specs.iter().all(|s| s.self_id != ADENA_ITEM_ID));
            assert!(
                specs.iter().all(|s| drop_allowed.contains(&s.self_id)),
                "non-spoiler class {cls} must never roll spoil items"
            );
            assert!(specs.iter().all(|s| s.self_id != spoil_only_item));
        }

        // Deep Blue negative control: bot 25 levels above mob suffers severe chance penalty.
        let normal_units: u64 = scav_specs.iter().map(|s| s.amount as u64).sum();
        scavenger.level = (mob_lv.round() as i32 + 25).min(78);
        let deep_units: u64 = roll_cold_hunting_loot(
            &env.world,
            &scavenger,
            mob_id,
            mob_lv,
            120,
            &rates,
            now_ms,
        )
        .iter()
        .map(|s| s.amount as u64)
        .sum();
        assert!(
            deep_units < normal_units,
            "Deep Blue must reduce drop/spoil yield: normal={normal_units}, deep={deep_units}"
        );

        // Catalog must never expose crystals (1458..=1462) as NPC-purchasable or craftable materials.
        for cid in CRYSTAL_IDS {
            assert!(!env.catalog.npc_material_prices.contains_key(cid));
            assert!(!env.catalog.material_recipes_by_product.contains_key(cid));
        }
    }

    #[test]
    fn cold_hunting_accrues_real_materials_and_drives_genuine_gear_and_material_craft() {
        let env = test_env("cold_hunt_to_craft");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();
        let rates = RateProfile::default();

        // Real D-grade zero-crystal 100% accessory recipe: Necklace of Devotion (910)
        // — compatible with every class (including Scavenger 54), uses spoiled key part 1899
        // plus multi-tier refined materials (1878 -> 1886, 1879 -> 1886) and NPC Gemstone D (2130).
        let target_recipe = env
            .catalog
            .craft_recipes
            .iter()
            .find(|r| r.item.self_id == 910 && r.success_rate == 100)
            .expect("real Necklace of Devotion (910) recipe")
            .clone();
        assert!(
            target_recipe.materials.iter().all(|&(mid, _)| !CRYSTAL_IDS.contains(&mid)),
            "Necklace of Devotion (910) uses zero crystals"
        );
        let mut needed_leaves: BTreeMap<u32, i64> = BTreeMap::new();
        let mut stack: Vec<(u32, i64)> = target_recipe.materials.clone();
        while let Some((mid, amt)) = stack.pop() {
            if env.catalog.npc_material_prices.contains_key(&mid) {
                continue;
            }
            if let Some(idxs) = env.catalog.material_recipes_by_product.get(&mid) {
                let def = &env.catalog.material_recipes[idxs[0]];
                let batches = (amt - 1) / def.product_count + 1;
                for &(in_id, per_b) in &def.materials {
                    stack.push((in_id, per_b * batches));
                }
            } else {
                *needed_leaves.entry(mid).or_insert(0) += amt;
            }
        }
        assert!(!needed_leaves.is_empty());

        let mut mob_plan: Vec<(u32, u32, f64, bool)> = Vec::new();
        for &leaf_id in needed_leaves.keys() {
            let drop_m = find_mob_dropping(&env.world, leaf_id, false);
            let spoil_m = find_mob_dropping(&env.world, leaf_id, true);
            match (drop_m, spoil_m) {
                (Some((_nid, _lv, ds)), Some((snid, slv, ss))) if ss > ds => {
                    mob_plan.push((leaf_id, snid, slv, true));
                }
                (Some((nid, lv, _)), _) => mob_plan.push((leaf_id, nid, lv, false)),
                (None, Some((snid, slv, _))) => mob_plan.push((leaf_id, snid, slv, true)),
                (None, None) => panic!("no real C4 mob drops/spoils leaf material {leaf_id}"),
            }
        }

        // Scavenger Lv 32 (D-grade eligible, spoiler class 54) with starter Short Sword (1) and modest
        // Adena strictly enough for NPC Gemstone D (2130 x2) + reserve.
        let gem_d_price = *env
            .catalog
            .npc_material_prices
            .get(&2130)
            .expect("Gemstone D 2130 in real NPC shop");
        let gem_d_req = target_recipe
            .materials
            .iter()
            .find(|r| r.0 == 2130)
            .map(|r| r.1)
            .unwrap_or(2);
        let start_adena = personal_refill_reserve(EnchantGrade::D) + gem_d_price * gem_d_req;
        let mut bot = spawn_bot(&env, "HuntCrafter", 54, 4, 32, start_adena, "cold", "hunting", now_ms);
        give_item(&env, bot.id, 1, 1, true);

        // Hunt each real C4 mob via record_pending_cold_kills + flush_cold_hunting_loot (ZERO give_item of mats!).
        let mut pending: HashMap<i64, PendingColdKills> = HashMap::new();
        let mut by_id = HashMap::new();
        by_id.insert(bot.id, 0usize);
        let mut loot_cursor = 0usize;
        let empty_unavail = HashSet::new();
        let mut tick_ms = now_ms;
        for (leaf_id, mob_id, mob_lv, _is_spoil) in mob_plan {
            let target_amt = needed_leaves[&leaf_id];
            bot.mob_id = mob_id;
            bot.mob_level = mob_lv;
            bot.mob_exp = 100.0;
            bot.level = (mob_lv.round() as i32).max(20);
            for _ in 0..80 {
                if item_amount(&env, bot.id, leaf_id) >= target_amt {
                    break;
                }
                tick_ms += 1_000;
                record_pending_cold_kills(&mut pending, &bot, COLD_LOOT_MAX_KILLS_PER_RESOLVE, tick_ms);
                let _ = flush_cold_hunting_loot(
                    &env.world,
                    &mut pending,
                    std::slice::from_ref(&bot),
                    &by_id,
                    &empty_unavail,
                    &rates,
                    &env.store,
                    &mut loot_cursor,
                    COLD_LOOT_MAX_BOTS_PER_FLUSH,
                );
            }
            assert!(
                item_amount(&env, bot.id, leaf_id) >= target_amt,
                "failed to farm leaf {leaf_id} (need {target_amt}, got {}) from mob {mob_id}",
                item_amount(&env, bot.id, leaf_id)
            );
        }

        // Restore Lv 32 for D-grade crafting review; zero Adena stranded in items(57).
        bot.level = 32;
        assert_eq!(item_amount(&env, bot.id, ADENA_ITEM_ID), 0);
        let mut bots = vec![bot];
        let reserves = HashMap::new();
        let mut total_mat_crafts = 0usize;
        let mut total_gear_crafts = 0usize;
        let mut last_summary = ColdEconomyTickSummary::default();
        for step in 0..16 {
            let summary = tick_cold_gear_economy(
                &env.world,
                &env.catalog,
                &mut bots,
                &env.store,
                0,
                tick_ms + step * 1_000,
                policy,
                1,
                &reserves,
                &empty_unavail,
            );
            total_mat_crafts += summary.material_crafts;
            total_gear_crafts += summary.gear_crafts;
            last_summary = summary;
            if total_gear_crafts > 0 {
                break;
            }
        }
        assert!(
            total_mat_crafts > 0,
            "expected real refined-material crafts from hunting drops (last={last_summary:?})"
        );
        assert!(
            total_gear_crafts > 0,
            "expected genuine gear craft > 0 from hunting drops (mats={total_mat_crafts}, last={last_summary:?})"
        );
        assert_eq!(item_amount(&env, bots[0].id, 910), 1, "crafted Necklace of Devotion (910) owned");
        assert_eq!(item_amount(&env, bots[0].id, ADENA_ITEM_ID), 0, "zero stranded items(57)");
        assert_eq!(db_life_adena(&env, bots[0].id), bots[0].adena);
        assert!(bots[0].adena >= personal_refill_reserve(EnchantGrade::D));

        // Follow-up tick must NOT duplicate Necklace of Devotion (910) or refine materials
        // for an already-owned item (any single material craft here must belong to another
        // unowned key part genuinely dropped during the same hunting run).
        let post = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots,
            &env.store,
            0,
            tick_ms + 99_000,
            policy,
            1,
            &reserves,
            &empty_unavail,
        );
        assert_eq!(post.gear_crafts, 0);
        assert!(post.transitions.iter().all(|t| t.item_self_id != 910));
        assert!(post.material_crafts <= 1, "bounded to at most 1 material craft per bot per pass");
        assert_eq!(item_amount(&env, bots[0].id, 910), 1);

        // Negative control for material crafting: a bot holding raw mats (Stem 1864) with
        // NO compatible unowned key part must craft 0 refined materials (no hoarding/inflation).
        let no_key_bot = spawn_bot(&env, "NoKeyBot", 54, 4, 32, personal_refill_reserve(EnchantGrade::D), "cold", "hunting", tick_ms);
        give_item(&env, no_key_bot.id, 1864, 50, false);
        let mut no_key_bots = vec![no_key_bot];
        let no_key_sum = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut no_key_bots,
            &env.store,
            0,
            tick_ms + 100_000,
            policy,
            1,
            &reserves,
            &empty_unavail,
        );
        assert_eq!(no_key_sum.material_crafts, 0, "must never refine materials without a real key part");
        assert_eq!(item_amount(&env, no_key_bots[0].id, 1864), 50);
    }

    #[test]
    fn cold_hunting_drops_drive_genuine_dual_sword_craft() {
        let env = test_env("cold_hunt_to_dual");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();
        let rates = RateProfile::default();

        // Real crystal-free Wilbert dual-sword recipe: Samurai*Samurai (2626) requiring
        // Samurai Longsword (135) x2 + Purity (1875) x500 (zero crystals, zero stamps).
        // Locate real non-raid C4 mobs strictly from `LoadedWorldData` (zero give_item).
        // Uses server rate multiplier `drop = 100.0` (standard accelerated config preset)
        // because non-raid `135` drops at ~0.00132% (~76k kills/sword at 1x).
        let dual_rates = RateProfile {
            drop: 100.0,
            spoil: 100.0,
            ..rates
        };
        let dual = env
            .catalog
            .dual_swords
            .iter()
            .find(|d| d.item.self_id == 2626)
            .expect("real Samurai*Samurai (2626) dual-sword entry")
            .clone();
        let waived = effective_exchange_requirements(
            AcquisitionChannel::DualSwordCraft,
            &dual.required,
            policy,
        )
        .expect("waived req");
        assert!(waived.iter().all(|&(id, _)| !CRYSTAL_IDS.contains(&id)));
        let mut sources = Vec::new();
        for &(req_id, amt) in &waived {
            if req_id == ADENA_ITEM_ID {
                continue;
            }
            let (nid, lv, _) = find_mob_dropping(&env.world, req_id, false)
                .expect("real non-raid C4 mob dropping dual-sword ingredient");
            sources.push((req_id, amt, nid, lv));
        }
        let adena_fee: i64 = waived
            .iter()
            .filter(|r| r.0 == ADENA_ITEM_ID)
            .map(|r| r.1)
            .sum();
        let dual_lv = dual.item.grade.level_for_grade().max(52);
        let reserve = personal_refill_reserve(grade_for_level(f64::from(dual_lv)));
        let mut bot = spawn_bot(
            &env,
            "DualHunter",
            2,
            0,
            dual_lv,
            reserve + adena_fee,
            "cold",
            "hunting",
            now_ms,
        );

        let mut pending: HashMap<i64, PendingColdKills> = HashMap::new();
        let mut by_id = HashMap::new();
        by_id.insert(bot.id, 0usize);
        let mut loot_cursor = 0usize;
        let empty_unavail = HashSet::new();
        let mut tick_ms = now_ms;
        for (req_id, req_amt, mob_id, mob_lv) in sources {
            bot.mob_id = mob_id;
            bot.mob_level = mob_lv;
            bot.mob_exp = 100.0;
            bot.level = (mob_lv.round() as i32).max(20);
            for _ in 0..200 {
                if item_amount(&env, bot.id, req_id) >= req_amt {
                    break;
                }
                tick_ms += 1_000;
                record_pending_cold_kills(&mut pending, &bot, COLD_LOOT_MAX_KILLS_PER_RESOLVE, tick_ms);
                let _ = flush_cold_hunting_loot(
                    &env.world,
                    &mut pending,
                    std::slice::from_ref(&bot),
                    &by_id,
                    &empty_unavail,
                    &dual_rates,
                    &env.store,
                    &mut loot_cursor,
                    COLD_LOOT_MAX_BOTS_PER_FLUSH,
                );
            }
            assert!(
                item_amount(&env, bot.id, req_id) >= req_amt,
                "could not drop ingredient {req_id} x{req_amt} (got {}) for dual {} from mob {mob_id}",
                item_amount(&env, bot.id, req_id),
                dual.item.self_id
            );
        }

        // Restore exact grade level and run tick_cold_gear_economy -> genuine dual_sword_craft > 0!
        bot.level = dual_lv;
        let mut bots = vec![bot];
        let reserves = HashMap::new();
        let summary = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots,
            &env.store,
            0,
            tick_ms + 5_000,
            policy,
            1,
            &reserves,
            &empty_unavail,
        );
        assert!(
            summary.dual_sword_crafts > 0,
            "expected genuine dual_sword_craft > 0 from dropped base swords, got {summary:?}"
        );
        assert!(summary.transitions.iter().any(|t| t.channel == AcquisitionChannel::DualSwordCraft));
        assert_eq!(item_amount(&env, bots[0].id, DUAL_CRAFT_STAMP_ID), 0);
        assert_eq!(item_amount(&env, bots[0].id, ADENA_ITEM_ID), 0);
        assert_eq!(db_life_adena(&env, bots[0].id), bots[0].adena);
    }

    #[test]
    fn cold_economy_o1_sql_queries_and_exclusion_negative_controls() {
        let env = test_env("o1_sql_and_exclusions");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();
        let rates = RateProfile::default();

        // 1. O(1) SQL read query count: 1 bot vs 24 bots both issue exactly 2 bulk SELECTs.
        let (loot_mob_id, loot_mob_lv, _) =
            find_mob_dropping(&env.world, 1864, false).expect("real C4 mob dropping Stem 1864");
        let mut bots_24 = Vec::new();
        let mut by_id_24 = HashMap::new();
        let mut pending_24 = HashMap::new();
        for i in 0..24 {
            let mut b = spawn_bot(
                &env,
                &format!("Batch{i}"),
                2,
                0,
                (loot_mob_lv.round() as i32).max(25),
                10_000,
                "cold",
                "hunting",
                now_ms,
            );
            b.mob_id = loot_mob_id;
            b.mob_level = loot_mob_lv;
            b.mob_exp = 50.0;
            by_id_24.insert(b.id, i);
            record_pending_cold_kills(&mut pending_24, &b, 80, now_ms);
            bots_24.push(b);
        }
        let mut cursor = 0usize;
        let empty = HashSet::new();
        let reserves = HashMap::new();

        let one_summary = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots_24[..1],
            &env.store,
            0,
            now_ms,
            policy,
            24,
            &reserves,
            &empty,
        );
        assert_eq!(one_summary.read_queries, 2);
        assert_eq!(one_summary.snapshot_bots_loaded, 1);

        let all_summary = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots_24,
            &env.store,
            0,
            now_ms + 1,
            policy,
            24,
            &reserves,
            &empty,
        );
        assert_eq!(all_summary.read_queries, 2, "must stay O(1) = 2 SELECTs for 24 bots");
        assert_eq!(all_summary.snapshot_bots_loaded, 24);

        let mut single_pending = HashMap::new();
        record_pending_cold_kills(&mut single_pending, &bots_24[0], 10, now_ms);
        let loot_1 = flush_cold_hunting_loot(
            &env.world,
            &mut single_pending,
            &bots_24,
            &by_id_24,
            &empty,
            &rates,
            &env.store,
            &mut cursor,
            24,
        );
        assert!(loot_1.accepted_items > 0, "single Stem mob batch must emit loot");
        assert_eq!(loot_1.read_queries, 2);
        let loot_24 = flush_cold_hunting_loot(
            &env.world,
            &mut pending_24,
            &bots_24,
            &by_id_24,
            &empty,
            &rates,
            &env.store,
            &mut cursor,
            24,
        );
        assert!(loot_24.accepted_items > 0, "real Stem mob must produce non-empty cold loot batch");
        assert_eq!(loot_24.read_queries, 2, "cold loot batch must stay O(1) = 2 SELECTs for 24 bots");

        // 2. Negative controls: live char_to_conn, DB-only phase='hot', observing_raid, full inventory,
        //    overweight inventory, ADENA_ITEM_ID grant rejection, and petData craft material exclusion.
        let live_bot = spawn_bot(&env, "LiveSession", 2, 0, 42, 5_000_000, "cold", "hunting", now_ms);
        let db_hot = spawn_bot(&env, "DbHot", 2, 0, 42, 5_000_000, "hot", "hunting", now_ms);
        let mut db_hot_stale_mem = db_hot.clone();
        db_hot_stale_mem.phase = "cold".to_string(); // DB still says "hot"
        let mut raid_obs = spawn_bot(&env, "RaidObs", 2, 0, 42, 5_000_000, "cold", "hunting", now_ms);
        raid_obs.observing_raid = Some(12_001);
        let full_inv = spawn_bot(&env, "FullInv", 2, 0, 42, 5_000_000, "cold", "hunting", now_ms);
        // Fill all 80 human inventory slots with non-stackable Short Swords (1).
        let cap = inventory_capacity(0, 0);
        for _ in 0..cap {
            give_item(&env, full_inv.id, 1, 1, false);
        }

        let full_inv_id = full_inv.id;
        let mut unavail = HashSet::new();
        unavail.insert(live_bot.id);
        let mut neg_bots = vec![live_bot, db_hot_stale_mem, raid_obs, full_inv];
        let neg_summary = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut neg_bots,
            &env.store,
            0,
            now_ms,
            policy,
            24,
            &reserves,
            &unavail,
        );
        assert!(neg_summary.transitions.is_empty(), "all negative-control bots must be skipped");
        assert_eq!(neg_summary.admitted_attempts, 0, "full-inventory bot must be rejected before admit/execute");
        assert_eq!(neg_summary.rejected_capacity, 1, "full-inventory bot must classify as rejected_capacity");
        assert_eq!(neg_summary.rejected_insufficient_funds, 0, "full-inventory bot must not misclassify as funds");
        assert!(neg_summary.rejected_ineligible >= 3);

        // Cold loot batch rejects ADENA_ITEM_ID, DB-hot, and full-slot bots.
        let loot_neg = env
            .store
            .lock()
            .expect("lock")
            .grant_cold_loot_batch_atomic(&[
                (
                    db_hot.id,
                    vec![AddItemSpec {
                        self_id: 1864,
                        name: "Stem".to_string(),
                        amount: 5,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    }],
                ),
                (
                    full_inv_id,
                    vec![
                        AddItemSpec {
                            self_id: ADENA_ITEM_ID,
                            name: "Adena".to_string(),
                            amount: 100,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        },
                        AddItemSpec {
                            self_id: 1864,
                            name: "Stem".to_string(),
                            amount: 5,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        },
                    ],
                ),
            ])
            .expect("grant batch ok");
        assert_eq!(loot_neg.accepted_items, 0);
        assert_eq!(loot_neg.skipped_ineligible, 1);
        assert_eq!(loot_neg.skipped_adena, 1);
        assert_eq!(loot_neg.skipped_slots, 1);
        assert_eq!(item_amount(&env, db_hot.id, 1864), 0);
        assert_eq!(item_amount(&env, full_inv_id, 1864), 0);
        assert_eq!(item_amount(&env, full_inv_id, ADENA_ITEM_ID), 0);

        // Weight cap negative control: overweight bot rejects heavy non-zero-mass drop.
        let heavy_bot = spawn_bot(&env, "HeavyBot", 2, 0, 42, 50_000, "cold", "hunting", now_ms);
        let max_load = env.world.max_load_for(2);
        let stem_mass = item_unit_mass(&env.world, 1864).max(1.0);
        let over_qty = ((max_load / stem_mass).ceil() as i64) + 10;
        let heavy_rep = env
            .store
            .lock()
            .expect("lock")
            .grant_cold_loot_batch_atomic(&[(
                heavy_bot.id,
                vec![AddItemSpec {
                    self_id: 1864,
                    name: "Stem".to_string(),
                    amount: over_qty,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                }],
            )])
            .expect("heavy batch ok");
        assert_eq!(heavy_rep.accepted_items, 0);
        assert_eq!(heavy_rep.skipped_weight, 1);
        assert_eq!(item_amount(&env, heavy_bot.id, 1864), 0);

        // petData IS NOT NULL row is excluded by load_cold_economy_snapshots and unequipped_item_totals_excluding.
        let pet_bot = spawn_bot(&env, "PetBot", 2, 0, 42, 50_000, "cold", "hunting", now_ms);
        let pet_row_id = give_item(&env, pet_bot.id, 1864, 50, false);
        {
            let raw_conn = rusqlite::Connection::open(env.dir.join("world.sqlite"))
                .expect("open raw sqlite for petData fixture");
            raw_conn
                .execute(
                    "UPDATE items SET petData = '{}' WHERE id = ?1 AND characterId = ?2",
                    rusqlite::params![pet_row_id, pet_bot.id],
                )
                .expect("set petData on test row");
        }
        let (pet_snaps, pet_q) = env
            .store
            .lock()
            .expect("lock")
            .load_cold_economy_snapshots(&[pet_bot.id])
            .expect("load pet snap");
        assert_eq!(pet_q, 2);
        let ps = pet_snaps.get(&pet_bot.id).expect("pet snap");
        assert!(ps.pet_item_ids.contains(&pet_row_id));
        let held = unequipped_item_totals_excluding(&ps.items, &ps.pet_item_ids).expect("held");
        assert_eq!(held.get(&1864).copied().unwrap_or(0), 0);
    }

    #[test]
    fn multi_sub_material_dag_skips_blocked_first_branch_and_crafts_ready_second_branch() {
        let env = test_env("multi_sub_dag");
        let now_ms = 1_750_000_000_000i64;
        let policy = ColdEconomyPolicy::default();

        // Necklace of Devotion (910) needs Silver Mold (1886) = Braided Hemp (1878) x5 +
        // Cokes (1879) x5 + Silver Nugget (1873) x10. Provide key mat 1899 x4 and ONLY the
        // raw inputs for the SECOND sub-material (1879 Cokes = Coal 1870 x3 + Charcoal 1871 x3),
        // leaving the FIRST sub-material (1878 Braided Hemp = Stem 1864 x5) blocked.
        let bot = spawn_bot(
            &env,
            "DagBot",
            54,
            4,
            32,
            personal_refill_reserve(EnchantGrade::D),
            "cold",
            "hunting",
            now_ms,
        );
        give_item(&env, bot.id, 1899, 4, false);
        give_item(&env, bot.id, 1870, 15, false);
        give_item(&env, bot.id, 1871, 15, false);

        let mut bots = vec![bot];
        let reserves = HashMap::new();
        let empty = HashSet::new();
        let summary = tick_cold_gear_economy(
            &env.world,
            &env.catalog,
            &mut bots,
            &env.store,
            0,
            now_ms,
            policy,
            1,
            &reserves,
            &empty,
        );
        assert_eq!(
            summary.material_crafts, 1,
            "must skip blocked first branch (1878) and refine ready second branch (1879)"
        );
        assert_eq!(item_amount(&env, bots[0].id, 1879), 5);
        assert_eq!(item_amount(&env, bots[0].id, 1878), 0);
        assert_eq!(item_amount(&env, bots[0].id, 1870), 0);
        assert_eq!(item_amount(&env, bots[0].id, 1871), 0);
    }

    #[test]
    fn flush_cold_hunting_loot_defers_overflow_bot_and_preserves_cursor_order() {
        let env = test_env("flush_defer_cursor");
        let now_ms = 1_750_000_000_000i64;
        let rates = RateProfile::default();

        // Pick a real C4 mob whose deterministic roll yields multiple distinct stacks
        // so queuing enough bots reliably crosses COLD_LOOT_MAX_SPECS_PER_FLUSH (96).
        let mut best: Option<(u32, f64, Vec<AddItemSpec>)> = None;
        let probe_bot = spawn_bot(&env, "ProbeMob", 54, 4, 40, 10_000, "cold", "hunting", now_ms);
        for (&mob_id, tmpl) in &env.world.npc_templates {
            if tmpl.raid_boss || mob_id >= 10_000 || !tmpl.is_attackable() || tmpl.level <= 0 {
                continue;
            }
            let Some(rec) = env.world.static_world.get_reward(mob_id) else {
                continue;
            };
            if rec.rewards.len() + rec.spoils.len() < 4 {
                continue;
            }
            let mob_lv = f64::from(tmpl.level.max(1));
            let specs = roll_cold_hunting_loot(
                &env.world,
                &probe_bot,
                mob_id,
                mob_lv,
                COLD_LOOT_MAX_KILLS_PER_RESOLVE,
                &rates,
                now_ms,
            );
            if specs.len() >= 10
                && best.as_ref().is_none_or(|(prev_id, _, prev)| {
                    (specs.len(), std::cmp::Reverse(mob_id))
                        > (prev.len(), std::cmp::Reverse(*prev_id))
                })
            {
                best = Some((mob_id, mob_lv, specs));
            }
        }
        let (mob_id, mob_lv, probe_specs) =
            best.expect("real C4 mob yielding >= 10 distinct loot stacks");
        let per_bot_est = probe_specs.len();
        let approx_fit = COLD_LOOT_MAX_SPECS_PER_FLUSH / per_bot_est;
        assert!(approx_fit >= 1, "single mob roll should fit within flush cap");
        let total_bots = approx_fit + 4;

        let mut bots = Vec::with_capacity(total_bots);
        let mut by_id = HashMap::new();
        let mut pending = HashMap::new();
        let mut per_bot_rolls: Vec<Vec<AddItemSpec>> = Vec::with_capacity(total_bots);
        for i in 0..total_bots {
            let mut b = spawn_bot(
                &env,
                &format!("Defer{i}"),
                54,
                4,
                (mob_lv.round() as i32).max(40),
                10_000,
                "cold",
                "hunting",
                now_ms,
            );
            b.mob_id = mob_id;
            b.mob_level = mob_lv;
            b.mob_exp = 50.0;
            let specs = roll_cold_hunting_loot(
                &env.world,
                &b,
                mob_id,
                mob_lv,
                COLD_LOOT_MAX_KILLS_PER_RESOLVE,
                &rates,
                now_ms,
            );
            by_id.insert(b.id, i);
            record_pending_cold_kills(&mut pending, &b, COLD_LOOT_MAX_KILLS_PER_RESOLVE, now_ms);
            per_bot_rolls.push(specs);
            bots.push(b);
        }

        let mut cum_specs = 0usize;
        let mut defer_idx = None;
        for (i, specs) in per_bot_rolls.iter().enumerate() {
            if cum_specs + specs.len() > COLD_LOOT_MAX_SPECS_PER_FLUSH {
                defer_idx = Some(i);
                break;
            }
            cum_specs += specs.len();
        }
        let defer_idx = defer_idx.expect("queued bots must cross COLD_LOOT_MAX_SPECS_PER_FLUSH");
        assert!(defer_idx >= 1, "at least one bot must fit before deferral");
        let deferred_specs = &per_bot_rolls[defer_idx];
        assert!(deferred_specs.len() >= 2, "deferred bot must have multiple stacks");
        let deferred_highest = deferred_specs.last().expect("non-empty deferred specs");

        // First flush must defer the overflowing bot intact (no truncation, still pending).
        let mut cursor = 0usize;
        let empty = HashSet::new();
        let r1 = flush_cold_hunting_loot(
            &env.world,
            &mut pending,
            &bots,
            &by_id,
            &empty,
            &rates,
            &env.store,
            &mut cursor,
            total_bots,
        );
        assert_eq!(
            pending.len(),
            total_bots - defer_idx,
            "overflowing bot and trailing bots must stay pending"
        );
        assert!(pending.contains_key(&bots[defer_idx].id));
        assert_eq!(r1.accepted_items, cum_specs);
        assert_eq!(item_amount(&env, bots[defer_idx].id, deferred_highest.self_id), 0);
        assert_eq!(cursor, 0, "remaining sorted ids start at the deferred bot");

        // Second flush must resume on the deferred bot and grant every stack including the highest item id.
        let r2 = flush_cold_hunting_loot(
            &env.world,
            &mut pending,
            &bots,
            &by_id,
            &empty,
            &rates,
            &env.store,
            &mut cursor,
            total_bots,
        );
        assert!(!pending.contains_key(&bots[defer_idx].id));
        assert!(r2.accepted_items >= deferred_specs.len());
        for spec in deferred_specs {
            assert_eq!(
                item_amount(&env, bots[defer_idx].id, spec.self_id),
                spec.amount,
                "deferred bot must receive full un-truncated stack for item {}",
                spec.self_id
            );
        }

        // Cursor wrap regression: 5 pending bots [0,1,2,3,4], start=1, max_bots=2 drains {1,2};
        // next flush must start at bot 3 (NOT bot 0).
        let mut cursor_bots = Vec::with_capacity(5);
        let mut cursor_by_id = HashMap::new();
        let mut cursor_pending = HashMap::new();
        for i in 0..5 {
            let mut b = spawn_bot(
                &env,
                &format!("Cur{i}"),
                54,
                4,
                (mob_lv.round() as i32).max(40),
                10_000,
                "cold",
                "hunting",
                now_ms,
            );
            b.mob_id = mob_id;
            b.mob_level = mob_lv;
            b.mob_exp = 50.0;
            cursor_by_id.insert(b.id, i);
            record_pending_cold_kills(
                &mut cursor_pending,
                &b,
                COLD_LOOT_MAX_KILLS_PER_RESOLVE,
                now_ms,
            );
            cursor_bots.push(b);
        }
        let mut cur = 1usize;
        let _ = flush_cold_hunting_loot(
            &env.world,
            &mut cursor_pending,
            &cursor_bots,
            &cursor_by_id,
            &empty,
            &rates,
            &env.store,
            &mut cur,
            2,
        );
        assert!(!cursor_pending.contains_key(&cursor_bots[1].id));
        assert!(!cursor_pending.contains_key(&cursor_bots[2].id));
        assert!(cursor_pending.contains_key(&cursor_bots[0].id));
        assert!(cursor_pending.contains_key(&cursor_bots[3].id));
        assert!(cursor_pending.contains_key(&cursor_bots[4].id));
        assert_eq!(cur, 1, "remaining sorted [0,3,4] must point at index 1 (bot 3)");

        let _ = flush_cold_hunting_loot(
            &env.world,
            &mut cursor_pending,
            &cursor_bots,
            &cursor_by_id,
            &empty,
            &rates,
            &env.store,
            &mut cur,
            1,
        );
        assert!(!cursor_pending.contains_key(&cursor_bots[3].id), "must flush bot 3 next, not bot 0");
        assert!(cursor_pending.contains_key(&cursor_bots[0].id));
        assert!(cursor_pending.contains_key(&cursor_bots[4].id));
        assert_eq!(cur, 1, "remaining sorted [0,4] must point at index 1 (bot 4)");
    }
}
