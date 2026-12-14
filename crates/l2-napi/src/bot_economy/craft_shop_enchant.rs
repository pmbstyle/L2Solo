//! Thin, stateless, `worker_threads`-safe Node-API bindings for
//! `l2_bot_economy_core::craft_shop_enchant` (`botEcoCraft*`, `botEcoEnchant*`).
//! Zero global mutable state, zero `unsafe`, zero `.unwrap()` / `.expect()` / `panic!()`.

use std::collections::{BTreeMap, HashMap, HashSet};

use l2_bot_economy_core::craft_shop_enchant::{
    available_recipes, can_attempt_safe_enchant, consumed_inventory, craft_stations,
    giran_craft_stalls, has_potential, inventory_scrolls, is_station_service, listing,
    location_for, plan, product_price, profile_for, published_station_recipes, scroll_purchase,
    scroll_restock, station_crafter, station_for, station_for_slot, station_recipes, summary,
    target_needs, top_weapon_recipes, unique_recipe_ids, warehouse_requests, CraftLoc,
    CraftRecipe, CraftShopEntry, CraftShopState, CraftStation, CustomCraftShop, EnchantOperation,
    EquippedInstance, InventoryItemRow, InventorySummaryItem, ListingOutcome, SafeEnchantConfig,
    SafeEnchantState, WarehouseItemRow, WorkshopEntry, WorkshopListing, NORMAL_WEAPON_SCROLLS,
    STATION_LAYOUT,
};
use napi_derive::napi;

const MAX_SAFE_INT: f64 = 9_007_199_254_740_991.0;

#[inline]
fn f64_to_i32_or(value: f64, fallback: i32) -> i32 {
    if value.is_finite() && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX) {
        value.trunc() as i32
    } else {
        fallback
    }
}

#[inline]
fn f64_to_i32_exact(value: f64) -> Option<i32> {
    if value.is_finite()
        && value.fract() == 0.0
        && value >= f64::from(i32::MIN)
        && value <= f64::from(i32::MAX)
    {
        Some(value as i32)
    } else {
        None
    }
}

#[inline]
fn f64_to_i64_or(value: f64, fallback: i64) -> i64 {
    if value.is_finite() && value.abs() <= MAX_SAFE_INT {
        value.trunc() as i64
    } else {
        fallback
    }
}

// ============================================================================
// Section A — CraftShopService (`botEcoCraft*`)
// ============================================================================

#[napi(object)]
#[derive(Clone, Copy)]
pub struct JsCraftLoc {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

impl From<CraftLoc> for JsCraftLoc {
    #[inline]
    fn from(loc: CraftLoc) -> Self {
        Self {
            loc_x: loc.loc_x,
            loc_y: loc.loc_y,
            loc_z: loc.loc_z,
        }
    }
}

#[napi(object)]
pub struct JsCraftLocInput {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

impl From<&JsCraftLocInput> for CraftLoc {
    #[inline]
    fn from(loc: &JsCraftLocInput) -> Self {
        Self {
            loc_x: f64_to_i32_or(loc.loc_x, 0),
            loc_y: f64_to_i32_or(loc.loc_y, 0),
            loc_z: f64_to_i32_or(loc.loc_z, 0),
        }
    }
}

#[napi(object)]
pub struct JsCraftStation {
    pub id: String,
    pub grade: String,
    pub category: String,
    pub title: String,
    pub recipe_ids: Option<Vec<i32>>,
    pub loc: JsCraftLoc,
}

impl From<CraftStation> for JsCraftStation {
    fn from(station: CraftStation) -> Self {
        Self {
            id: station.id.to_string(),
            grade: station.grade.to_string(),
            category: station.category.to_string(),
            title: station.title.to_string(),
            recipe_ids: station.recipe_ids.map(|ids| ids.to_vec()),
            loc: station.loc.into(),
        }
    }
}

#[napi(object)]
pub struct JsStationCrafter {
    pub class_id: i32,
    pub level: i32,
}

#[napi(object)]
pub struct JsCraftRecipe {
    pub recipe_id: f64,
    pub level: f64,
    pub product_id: f64,
    pub product_count: f64,
    pub mp_cost: f64,
    pub success_rate: f64,
    pub product_price: f64,
    pub product_kind: String,
    pub product_rank: String,
}

impl From<JsCraftRecipe> for CraftRecipe {
    fn from(r: JsCraftRecipe) -> Self {
        Self {
            recipe_id: f64_to_i32_exact(r.recipe_id).unwrap_or(-1),
            level: r.level,
            product_id: f64_to_i32_or(r.product_id, 0),
            product_count: r.product_count,
            mp_cost: r.mp_cost,
            success_rate: r.success_rate,
            product_price: r.product_price,
            product_kind: r.product_kind,
            product_rank: r.product_rank,
        }
    }
}

#[napi(object)]
pub struct JsCraftShopEntry {
    pub recipe_id: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsCraftShopEntryOut {
    pub recipe_id: i32,
    pub price: f64,
}

#[napi(object)]
pub struct JsCustomCraftShop {
    pub title: Option<String>,
    pub loc: Option<JsCraftLocInput>,
    pub entries: Option<Vec<JsCraftShopEntry>>,
}

#[napi(object)]
pub struct JsWorkshopEntryIn {
    pub recipe_id: f64,
    pub price: f64,
    pub first_price: f64,
    pub earned: f64,
    pub fills: f64,
}

#[napi(object)]
pub struct JsWorkshopEntryOut {
    pub recipe_id: i32,
    pub price: f64,
    pub first_price: f64,
}

impl From<WorkshopEntry> for JsWorkshopEntryOut {
    fn from(entry: WorkshopEntry) -> Self {
        Self {
            recipe_id: entry.recipe_id,
            price: entry.price as f64,
            first_price: entry.first_price as f64,
        }
    }
}

#[napi(object)]
pub struct JsWorkshopListingIn {
    pub title: Option<String>,
    pub entries: Option<Vec<JsWorkshopEntryIn>>,
    pub town: Option<String>,
    pub loc: Option<JsCraftLocInput>,
}

#[napi(object)]
pub struct JsWorkshopListingOut {
    pub title: String,
    pub entries: Vec<JsWorkshopEntryOut>,
    pub town: Option<String>,
    pub loc: Option<JsCraftLoc>,
}

#[napi(object)]
pub struct JsCraftShopState {
    pub character_id: f64,
    pub name: String,
    pub account_name: Option<String>,
    pub username: Option<String>,
    pub class_id: f64,
    pub level: f64,
    pub craft_level: Option<f64>,
    pub dwarven_craft_level: Option<f64>,
    pub tree_craft_level: Option<f64>,
    pub generated_index: Option<f64>,
    pub craft_station_id: Option<String>,
    pub current_region: Option<String>,
    pub loc: Option<JsCraftLocInput>,
    pub custom_shop: Option<JsCustomCraftShop>,
    pub workshop: Option<JsWorkshopListingIn>,
}

impl From<JsCraftShopState> for CraftShopState {
    fn from(s: JsCraftShopState) -> Self {
        let custom_shop = s.custom_shop.map(|c| CustomCraftShop {
            title: c.title,
            loc: c.loc.as_ref().map(CraftLoc::from),
            entries: c
                .entries
                .unwrap_or_default()
                .into_iter()
                .filter_map(|e| {
                    f64_to_i32_exact(e.recipe_id).map(|recipe_id| CraftShopEntry {
                        recipe_id,
                        price: e.price,
                    })
                })
                .collect(),
        });
        let workshop = s.workshop.map(|w| WorkshopListing {
            title: w.title.unwrap_or_default(),
            entries: w
                .entries
                .unwrap_or_default()
                .into_iter()
                .map(|e| WorkshopEntry {
                    recipe_id: f64_to_i32_exact(e.recipe_id).unwrap_or(-1),
                    price: f64_to_i64_or(e.price, 0),
                    first_price: f64_to_i64_or(e.first_price, 0),
                    earned: e.earned,
                    fills: e.fills,
                })
                .collect(),
            town: w.town,
            loc: w.loc.as_ref().map(CraftLoc::from),
        });
        Self {
            character_id: s.character_id,
            name: s.name,
            account_name: s.account_name,
            username: s.username,
            class_id: f64_to_i32_or(s.class_id, 0),
            level: f64_to_i32_or(s.level, 1),
            craft_level: s.craft_level,
            dwarven_craft_level: s.dwarven_craft_level,
            tree_craft_level: s.tree_craft_level,
            generated_index: s.generated_index,
            craft_station_id: s.craft_station_id,
            current_region: s.current_region,
            loc: s.loc.as_ref().map(CraftLoc::from),
            custom_shop,
            workshop,
        }
    }
}

#[napi(object)]
pub struct JsCraftShopProfile {
    #[napi(js_name = "type")]
    pub shop_type: String,
    pub title: String,
    pub town: String,
    pub loc: JsCraftLoc,
    pub station_id: String,
    pub entries: Vec<JsCraftShopEntryOut>,
}

#[napi(object)]
pub struct JsPublishedStationRecipe {
    pub recipe_id: i32,
    pub station_index: u32,
}

#[napi(object)]
pub struct JsRivalFeeEntry {
    pub recipe_id: i32,
    pub fees: Vec<f64>,
}

#[napi]
pub fn bot_eco_craft_giran_stalls() -> Vec<JsCraftLoc> {
    giran_craft_stalls().into_iter().map(Into::into).collect()
}

#[napi]
pub fn bot_eco_craft_stations() -> Vec<JsCraftStation> {
    craft_stations().into_iter().map(Into::into).collect()
}

#[napi]
pub fn bot_eco_craft_station_crafter(max_level: f64, content_cap: f64) -> JsStationCrafter {
    let crafter = station_crafter(
        f64_to_i32_or(max_level, 78),
        f64_to_i32_or(content_cap, 78),
    );
    JsStationCrafter {
        class_id: crafter.class_id,
        level: crafter.level,
    }
}

#[napi]
pub fn bot_eco_craft_station_index_for_slot(slot: f64) -> u32 {
    let station = station_for_slot(slot);
    STATION_LAYOUT
        .iter()
        .position(|spec| spec.id == station.id)
        .unwrap_or(0) as u32
}

#[napi]
pub fn bot_eco_craft_station_index_for(state: JsCraftShopState) -> u32 {
    let core_state = CraftShopState::from(state);
    let station = station_for(&core_state);
    STATION_LAYOUT
        .iter()
        .position(|spec| spec.id == station.id)
        .unwrap_or(0) as u32
}

#[napi]
pub fn bot_eco_craft_location_for(character_id: f64) -> JsCraftLoc {
    location_for(character_id).into()
}

#[napi]
pub fn bot_eco_craft_is_station_service(state: JsCraftShopState) -> bool {
    is_station_service(&CraftShopState::from(state))
}

#[napi]
pub fn bot_eco_craft_product_price(recipe: JsCraftRecipe, adena_rate: f64) -> f64 {
    product_price(&CraftRecipe::from(recipe), adena_rate) as f64
}

#[napi]
pub fn bot_eco_craft_available_recipes(
    state: JsCraftShopState,
    dwarven_recipes: Vec<JsCraftRecipe>,
) -> Vec<i32> {
    let core_state = CraftShopState::from(state);
    let core_recipes: Vec<CraftRecipe> = dwarven_recipes.into_iter().map(Into::into).collect();
    available_recipes(&core_state, &core_recipes)
        .into_iter()
        .map(|r| r.recipe_id)
        .collect()
}

#[napi]
pub fn bot_eco_craft_station_recipes(
    station_id: String,
    station_grade: String,
    station_category: String,
    station_recipe_ids: Option<Vec<i32>>,
    allowed_recipes: Vec<JsCraftRecipe>,
) -> Vec<i32> {
    let core_recipes: Vec<CraftRecipe> = allowed_recipes.into_iter().map(Into::into).collect();
    let refs: Vec<&CraftRecipe> = core_recipes.iter().collect();
    if let Some(spec) = STATION_LAYOUT.iter().find(|spec| spec.id == station_id) {
        let same_ids = match (spec.recipe_ids, station_recipe_ids.as_deref()) {
            (Some(a), Some(b)) => a == b,
            (None, None) => true,
            _ => false,
        };
        if same_ids {
            return station_recipes(spec, &refs)
                .into_iter()
                .map(|r| r.recipe_id)
                .collect();
        }
    }
    if let Some(ids) = station_recipe_ids {
        let by_id: HashMap<i32, &CraftRecipe> =
            refs.iter().copied().map(|r| (r.recipe_id, r)).collect();
        return ids
            .into_iter()
            .filter_map(|id| by_id.get(&id).map(|r| r.recipe_id))
            .collect();
    }
    if station_category == "weapons" {
        top_weapon_recipes(&station_grade, &refs)
            .into_iter()
            .map(|r| r.recipe_id)
            .collect()
    } else {
        Vec::new()
    }
}

#[napi]
pub fn bot_eco_craft_published_station_recipes(
    state: JsCraftShopState,
    dwarven_recipes: Vec<JsCraftRecipe>,
) -> Vec<JsPublishedStationRecipe> {
    let core_state = CraftShopState::from(state);
    let core_recipes: Vec<CraftRecipe> = dwarven_recipes.into_iter().map(Into::into).collect();
    let allowed = available_recipes(&core_state, &core_recipes);
    let published = published_station_recipes(&allowed);
    published
        .recipes
        .into_iter()
        .filter_map(|recipe| {
            published
                .station_by_recipe_id
                .get(&recipe.recipe_id)
                .map(|&station_index| JsPublishedStationRecipe {
                    recipe_id: recipe.recipe_id,
                    station_index: station_index as u32,
                })
        })
        .collect()
}

#[napi]
pub fn bot_eco_craft_profile_for(
    state: JsCraftShopState,
    dwarven_recipes: Vec<JsCraftRecipe>,
    adena_rate: f64,
) -> JsCraftShopProfile {
    let core_state = CraftShopState::from(state);
    let core_recipes: Vec<CraftRecipe> = dwarven_recipes.into_iter().map(Into::into).collect();
    let prof = profile_for(&core_state, &core_recipes, adena_rate);
    JsCraftShopProfile {
        shop_type: prof.shop_type.to_string(),
        title: prof.title,
        town: prof.town.to_string(),
        loc: prof.loc.into(),
        station_id: prof.station_id.to_string(),
        entries: prof
            .entries
            .into_iter()
            .map(|e| JsCraftShopEntryOut {
                recipe_id: e.recipe_id,
                price: e.price,
            })
            .collect(),
    }
}

#[napi]
pub fn bot_eco_craft_listing(
    state: JsCraftShopState,
    book_recipes: Vec<Option<JsCraftRecipe>>,
    dwarven_recipes: Vec<JsCraftRecipe>,
    rival_fees: Vec<JsRivalFeeEntry>,
    adena_rate: f64,
) -> Option<JsWorkshopListingOut> {
    let core_state = CraftShopState::from(state);
    let core_book: Vec<Option<CraftRecipe>> = book_recipes
        .into_iter()
        .map(|opt| opt.map(CraftRecipe::from))
        .collect();
    let core_dwarven: Vec<CraftRecipe> = dwarven_recipes.into_iter().map(Into::into).collect();
    let mut rival_map: HashMap<i32, Vec<f64>> = HashMap::with_capacity(rival_fees.len());
    for entry in rival_fees {
        rival_map.insert(entry.recipe_id, entry.fees);
    }
    match listing(
        &core_state,
        &core_book,
        &core_dwarven,
        &rival_map,
        adena_rate,
    ) {
        ListingOutcome::Unchanged => None,
        ListingOutcome::Updated(ws) => Some(JsWorkshopListingOut {
            title: ws.title,
            entries: ws.entries.into_iter().map(Into::into).collect(),
            town: ws.town,
            loc: ws.loc.map(Into::into),
        }),
    }
}

#[napi]
pub fn bot_eco_craft_unique_recipe_ids(entries: Vec<JsCraftShopEntry>) -> Vec<i32> {
    let core_entries: Vec<CraftShopEntry> = entries
        .into_iter()
        .filter_map(|e| {
            f64_to_i32_exact(e.recipe_id).map(|recipe_id| CraftShopEntry {
                recipe_id,
                price: e.price,
            })
        })
        .collect();
    unique_recipe_ids(&core_entries)
}

// ============================================================================
// Section B — ColdSafeEnchantService (`botEcoEnchant*`)
// ============================================================================

#[napi(object)]
pub struct JsSafeEnchantConfig {
    pub safe_max: f64,
    pub safe_max_full: f64,
    pub max_weapon: f64,
    pub max_armor: f64,
    pub max_accessory: f64,
}

impl From<&JsSafeEnchantConfig> for SafeEnchantConfig {
    fn from(c: &JsSafeEnchantConfig) -> Self {
        Self {
            safe_max: c.safe_max,
            safe_max_full: c.safe_max_full,
            max_weapon: c.max_weapon,
            max_armor: c.max_armor,
            max_accessory: c.max_accessory,
        }
    }
}

#[napi(object)]
pub struct JsEquippedInstance {
    pub equipped: bool,
    pub enchant: f64,
    pub slot: f64,
}

#[napi(object)]
pub struct JsInventorySummaryItem {
    pub self_id: f64,
    pub amount: f64,
    pub enchant: f64,
    pub equipped: bool,
    pub slot: f64,
    pub equipped_slots: Vec<f64>,
    pub equipped_count: f64,
    pub instances: Option<Vec<JsEquippedInstance>>,
    pub kind: String,
    pub rank: String,
}

#[napi(object)]
pub struct JsSafeEnchantState {
    pub character_id: f64,
    pub phase: String,
    pub level: f64,
    pub adena: f64,
    pub inventory: Vec<JsInventorySummaryItem>,
}

impl From<JsSafeEnchantState> for SafeEnchantState {
    fn from(s: JsSafeEnchantState) -> Self {
        let inventory = s
            .inventory
            .into_iter()
            .map(|item| InventorySummaryItem {
                self_id: f64_to_i32_exact(item.self_id).unwrap_or(0),
                amount: item.amount,
                enchant: item.enchant,
                equipped: item.equipped,
                slot: f64_to_i32_or(item.slot, 0),
                equipped_slots: item
                    .equipped_slots
                    .into_iter()
                    .map(|sl| f64_to_i32_or(sl, 0))
                    .collect(),
                equipped_count: item.equipped_count,
                instances: item.instances.map(|list| {
                    list.into_iter()
                        .map(|inst| EquippedInstance {
                            equipped: inst.equipped,
                            enchant: inst.enchant,
                            slot: f64_to_i32_or(inst.slot, 0),
                        })
                        .collect()
                }),
                kind: item.kind,
                rank: item.rank,
            })
            .collect();
        Self {
            character_id: f64_to_i64_or(s.character_id, 0),
            phase: s.phase,
            level: s.level,
            adena: s.adena,
            inventory,
        }
    }
}

#[napi(object)]
pub struct JsScrollNeedEntry {
    pub key: String,
    pub count: f64,
}

#[napi(object)]
pub struct JsInventoryItemRow {
    pub id: f64,
    pub self_id: f64,
    pub amount: f64,
    pub enchant: f64,
    pub equipped: f64,
    pub slot: f64,
    pub kind: String,
    pub rank: String,
    pub base_price: f64,
}

impl From<JsInventoryItemRow> for InventoryItemRow {
    fn from(r: JsInventoryItemRow) -> Self {
        Self {
            id: f64_to_i64_or(r.id, 0),
            self_id: f64_to_i32_exact(r.self_id).unwrap_or(0),
            amount: r.amount,
            enchant: r.enchant,
            equipped: if r.equipped == 1.0 { 1 } else { 0 },
            slot: f64_to_i32_or(r.slot, 0),
            kind: r.kind,
            rank: r.rank,
            base_price: r.base_price,
        }
    }
}

#[napi(object)]
pub struct JsEnchantOperation {
    pub scroll_id: f64,
    pub scroll_self_id: i32,
    pub target_id: f64,
    pub target_self_id: i32,
    pub expected_enchant: i32,
    pub enchant_level: i32,
}

impl From<EnchantOperation> for JsEnchantOperation {
    fn from(op: EnchantOperation) -> Self {
        Self {
            scroll_id: op.scroll_id as f64,
            scroll_self_id: op.scroll_self_id,
            target_id: op.target_id as f64,
            target_self_id: op.target_self_id,
            expected_enchant: op.expected_enchant,
            enchant_level: op.enchant_level,
        }
    }
}

impl From<JsEnchantOperation> for EnchantOperation {
    fn from(op: JsEnchantOperation) -> Self {
        Self {
            scroll_id: f64_to_i64_or(op.scroll_id, 0),
            scroll_self_id: op.scroll_self_id,
            target_id: f64_to_i64_or(op.target_id, 0),
            target_self_id: op.target_self_id,
            expected_enchant: op.expected_enchant,
            enchant_level: op.enchant_level,
        }
    }
}

#[napi(object)]
pub struct JsEnchantSummaryItem {
    pub self_id: i32,
    pub from: i32,
    pub to: i32,
    pub scrolls: u32,
}

#[napi(object)]
pub struct JsScrollPurchasePlan {
    pub self_id: i32,
    pub amount: f64,
    pub money: f64,
    pub weapon_self_id: i32,
}

#[napi(object)]
pub struct JsScrollRestockPlan {
    pub self_id: i32,
    pub amount: f64,
    pub money: f64,
}

#[napi(object)]
pub struct JsIdPriceEntry {
    pub self_id: i32,
    pub price: f64,
}

#[napi(object)]
pub struct JsWarehouseItemRow {
    pub self_id: f64,
    pub amount: f64,
}

#[napi(object)]
pub struct JsColdMaterialEntry {
    pub self_id: f64,
    pub missing: f64,
}

#[napi(object)]
pub struct JsWarehouseRequest {
    pub self_id: i32,
    pub amount: f64,
    pub reason: String,
}

#[napi(object)]
pub struct JsConsumedInventoryUpdate {
    pub self_id: i32,
    pub amount: Option<f64>,
}

#[napi]
pub fn bot_eco_enchant_normal_weapon_scroll_ids() -> Vec<i32> {
    NORMAL_WEAPON_SCROLLS
        .iter()
        .map(|(_, self_id)| *self_id)
        .collect()
}

#[napi]
pub fn bot_eco_enchant_can_attempt(state: JsSafeEnchantState) -> bool {
    can_attempt_safe_enchant(&SafeEnchantState::from(state))
}

#[napi]
pub fn bot_eco_enchant_has_potential(state: JsSafeEnchantState) -> bool {
    has_potential(&SafeEnchantState::from(state))
}

#[napi]
pub fn bot_eco_enchant_target_needs(
    state: JsSafeEnchantState,
    config: JsSafeEnchantConfig,
) -> Vec<JsScrollNeedEntry> {
    target_needs(&SafeEnchantState::from(state), &SafeEnchantConfig::from(&config))
        .into_iter()
        .map(|(k, count)| JsScrollNeedEntry {
            key: k.format_key(),
            count: count as f64,
        })
        .collect()
}

#[napi]
pub fn bot_eco_enchant_inventory_scrolls(state: JsSafeEnchantState) -> Vec<JsScrollNeedEntry> {
    inventory_scrolls(&SafeEnchantState::from(state))
        .into_iter()
        .map(|(k, count)| JsScrollNeedEntry {
            key: k.format_key(),
            count,
        })
        .collect()
}

#[napi]
pub fn bot_eco_enchant_scroll_purchase(
    state: JsSafeEnchantState,
    weapon_prices: Vec<JsIdPriceEntry>,
    config: JsSafeEnchantConfig,
) -> Option<JsScrollPurchasePlan> {
    let prices: HashMap<i32, f64> = weapon_prices
        .into_iter()
        .map(|entry| (entry.self_id, entry.price))
        .collect();
    scroll_purchase(
        &SafeEnchantState::from(state),
        &prices,
        &SafeEnchantConfig::from(&config),
    )
    .map(|p| JsScrollPurchasePlan {
        self_id: p.self_id,
        amount: p.amount as f64,
        money: p.money as f64,
        weapon_self_id: p.weapon_self_id,
    })
}

#[napi]
pub fn bot_eco_enchant_scroll_restock(
    state: JsSafeEnchantState,
    sold_scrolls: Vec<i32>,
    scroll_prices: Vec<JsIdPriceEntry>,
) -> Vec<JsScrollRestockPlan> {
    let sold: HashSet<i32> = sold_scrolls.into_iter().collect();
    let prices: HashMap<i32, f64> = scroll_prices
        .into_iter()
        .map(|entry| (entry.self_id, entry.price))
        .collect();
    scroll_restock(&SafeEnchantState::from(state), &sold, &prices)
        .into_iter()
        .map(|p| JsScrollRestockPlan {
            self_id: p.self_id,
            amount: p.amount as f64,
            money: p.money as f64,
        })
        .collect()
}

#[napi]
pub fn bot_eco_enchant_warehouse_requests(
    state: JsSafeEnchantState,
    warehouse_items: Vec<JsWarehouseItemRow>,
    cold_materials: Vec<JsColdMaterialEntry>,
    config: JsSafeEnchantConfig,
) -> Vec<JsWarehouseRequest> {
    let wh_rows: Vec<WarehouseItemRow> = warehouse_items
        .into_iter()
        .map(|r| WarehouseItemRow {
            self_id: f64_to_i32_exact(r.self_id).unwrap_or(0),
            amount: r.amount,
        })
        .collect();
    let mats: Vec<(i32, f64)> = cold_materials
        .into_iter()
        .filter_map(|m| f64_to_i32_exact(m.self_id).map(|id| (id, m.missing)))
        .collect();
    warehouse_requests(
        &SafeEnchantState::from(state),
        &wh_rows,
        &mats,
        &SafeEnchantConfig::from(&config),
    )
    .into_iter()
    .map(|req| JsWarehouseRequest {
        self_id: req.self_id,
        amount: req.amount as f64,
        reason: req.reason.as_str().to_string(),
    })
    .collect()
}

#[napi]
pub fn bot_eco_enchant_plan(
    rows: Vec<JsInventoryItemRow>,
    max_operations: Option<f64>,
    config: JsSafeEnchantConfig,
) -> Vec<JsEnchantOperation> {
    let core_rows: Vec<InventoryItemRow> = rows.into_iter().map(Into::into).collect();
    plan(&core_rows, max_operations, &SafeEnchantConfig::from(&config))
        .into_iter()
        .map(Into::into)
        .collect()
}

#[napi]
pub fn bot_eco_enchant_summary(operations: Vec<JsEnchantOperation>) -> Vec<JsEnchantSummaryItem> {
    let core_ops: Vec<EnchantOperation> = operations.into_iter().map(Into::into).collect();
    summary(&core_ops)
        .into_iter()
        .map(|item| JsEnchantSummaryItem {
            self_id: item.self_id,
            from: item.from,
            to: item.to,
            scrolls: item.scrolls as u32,
        })
        .collect()
}

#[napi]
pub fn bot_eco_enchant_consumed_inventory(
    state: JsSafeEnchantState,
    operations: Vec<JsEnchantOperation>,
) -> Vec<JsConsumedInventoryUpdate> {
    let core_state = SafeEnchantState::from(state);
    let core_ops: Vec<EnchantOperation> = operations.into_iter().map(Into::into).collect();
    let prev_map: BTreeMap<i32, InventorySummaryItem> = core_state
        .inventory
        .into_iter()
        .map(|item| (item.self_id, item))
        .collect();
    let next = consumed_inventory(&prev_map, &core_ops);
    let mut updates = Vec::new();
    for (&self_id, prev) in &prev_map {
        match next.get(&self_id) {
            None => updates.push(JsConsumedInventoryUpdate {
                self_id,
                amount: None,
            }),
            Some(after) if after.amount != prev.amount => updates.push(JsConsumedInventoryUpdate {
                self_id,
                amount: Some(after.amount),
            }),
            Some(_) => {}
        }
    }
    updates
}
