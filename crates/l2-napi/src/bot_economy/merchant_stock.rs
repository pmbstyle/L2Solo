//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_economy_core::merchant_stock` (`NativeMerchantCatalog`,
//! `botEcoSupplier*`, `botEcoCrafter*`).
//! Zero global mutable state, zero `unsafe`, zero `.unwrap()` / `.expect()` / `panic!()`.

use std::collections::{BTreeMap, HashMap, HashSet};

use l2_bot_economy_core::merchant_stock::{
    consign_patch, is_crafter, owed, role_of, seat_town, settlement,
    AllowanceEntry, BuyerContext, COST_RATE, CrafterOffer, GnomeStockEntry, Grade, GradeGroup,
    HUBS, HUB_SHARE, ItemCatalogEntry, MerchantCatalogEngine, MerchantStoreConfig,
    MerchantStoreLineConfig, RateProfile, RecipeCatalogEntry, RestockActorInput, ROLES, SEATS,
    SupplierRole, TRADER_TOWNS,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

fn pairs_to_u32_map(flat: &[f64], name: &str) -> Result<HashMap<u32, f64>> {
    if !flat.len().is_multiple_of(2) {
        return Err(Error::new(
            Status::InvalidArg,
            format!("{name} length must be a multiple of 2"),
        ));
    }
    let mut map = HashMap::with_capacity(flat.len() / 2);
    for &[raw_id, val] in flat.as_chunks::<2>().0 {
        if raw_id.is_finite()
            && raw_id >= 0.0
            && raw_id <= f64::from(u32::MAX)
            && raw_id.fract() == 0.0
        {
            map.insert(raw_id as u32, val);
        }
    }
    Ok(map)
}

fn quads_to_gnome_stock(flat: &[f64], name: &str) -> Result<BTreeMap<u32, GnomeStockEntry>> {
    if !flat.len().is_multiple_of(4) {
        return Err(Error::new(
            Status::InvalidArg,
            format!("{name} length must be a multiple of 4"),
        ));
    }
    let mut map = BTreeMap::new();
    for &[raw_id, cost, ceiling, owed_units] in flat.as_chunks::<4>().0 {
        if raw_id.is_finite()
            && raw_id >= 0.0
            && raw_id <= f64::from(u32::MAX)
            && raw_id.fract() == 0.0
        {
            map.insert(
                raw_id as u32,
                GnomeStockEntry {
                    cost,
                    ceiling,
                    owed: owed_units,
                },
            );
        }
    }
    Ok(map)
}

fn arrivals_to_map(entries: Vec<JsTownArrival>) -> HashMap<String, f64> {
    let mut map = HashMap::with_capacity(entries.len());
    for entry in entries {
        map.insert(entry.town, entry.count);
    }
    map
}

// ============================================================================
// Section 1: SupplierRoles N-API Types & Functions
// ============================================================================

#[napi(object)]
pub struct JsRoleSpec {
    pub role: String,
    pub classes: Option<Vec<u32>>,
    pub share: f64,
    pub gate: String,
    pub shots: bool,
    pub bids: bool,
}

#[napi(object)]
pub struct JsTraderTownSpec {
    pub town: String,
    pub count: u32,
    pub grades: Vec<String>,
}

#[napi(object)]
pub struct JsTraderSeat {
    pub slot: u32,
    pub town: String,
}

#[napi(object)]
pub struct JsHubShare {
    pub group: String,
    pub share: f64,
}

#[napi(object)]
pub struct JsHub {
    pub group: String,
    pub town: String,
}

#[napi(object)]
pub struct JsSupplierTables {
    pub cost_rate: f64,
    pub roles: Vec<JsRoleSpec>,
    pub trader_towns: Vec<JsTraderTownSpec>,
    pub seats: Vec<JsTraderSeat>,
    pub hub_share: Vec<JsHubShare>,
    pub hubs: Vec<JsHub>,
}

#[napi(object)]
pub struct JsTownArrival {
    pub town: String,
    pub count: f64,
}

#[napi]
pub fn bot_eco_supplier_tables() -> JsSupplierTables {
    let roles = ROLES
        .iter()
        .map(|spec| {
            let gate = match spec.gate {
                l2_bot_economy_core::merchant_stock::SupplierGate::Craft => "craft",
                l2_bot_economy_core::merchant_stock::SupplierGate::Wear => "wear",
                l2_bot_economy_core::merchant_stock::SupplierGate::None => "none",
            };
            JsRoleSpec {
                role: spec.role.as_str().to_string(),
                classes: if spec.classes.is_empty() {
                    None
                } else {
                    Some(spec.classes.to_vec())
                },
                share: spec.share,
                gate: gate.to_string(),
                shots: spec.shots,
                bids: spec.bids,
            }
        })
        .collect();
    let trader_towns = TRADER_TOWNS
        .iter()
        .map(|t| JsTraderTownSpec {
            town: t.town.to_string(),
            count: t.count as u32,
            grades: t
                .grades
                .iter()
                .map(|g| g.as_str().to_ascii_uppercase())
                .collect(),
        })
        .collect();
    let seats = SEATS
        .iter()
        .map(|s| JsTraderSeat {
            slot: s.slot as u32,
            town: s.town.to_string(),
        })
        .collect();
    let hub_share = HUB_SHARE
        .iter()
        .map(|(g, share)| JsHubShare {
            group: g.as_str().to_string(),
            share: *share,
        })
        .collect();
    let hubs = HUBS
        .iter()
        .map(|(g, town)| JsHub {
            group: g.as_str().to_string(),
            town: (*town).to_string(),
        })
        .collect();
    JsSupplierTables {
        cost_rate: COST_RATE,
        roles,
        trader_towns,
        seats,
        hub_share,
        hubs,
    }
}

#[napi]
pub fn bot_eco_supplier_role_of(
    has_station_trader: bool,
    role_class_id: Option<u32>,
) -> Option<String> {
    role_of(has_station_trader, role_class_id).map(|r| r.as_str().to_string())
}

#[napi]
pub fn bot_eco_supplier_seat_town(
    group: String,
    seat: f64,
    arrivals: Vec<JsTownArrival>,
    towns: Vec<String>,
) -> Option<String> {
    let parsed = GradeGroup::parse(&group)?;
    let map = arrivals_to_map(arrivals);
    Some(seat_town(parsed, seat, &map, &towns))
}

// ============================================================================
// Section 2: CrafterStock Stateless N-API Functions & Types
// ============================================================================

#[napi(object)]
pub struct JsOwedSummary {
    pub pieces: f64,
    pub money: f64,
}

#[napi(object)]
pub struct JsGnomeStockEntry {
    pub cost: f64,
    pub ceiling: f64,
    pub owed: f64,
}

#[napi(object)]
pub struct JsSettlementRow {
    pub self_id: u32,
    pub units: f64,
    pub money: f64,
    pub cost: f64,
}

#[napi]
pub fn bot_eco_crafter_is_crafter(role_class_id: Option<u32>) -> bool {
    is_crafter(role_class_id)
}

#[napi]
pub fn bot_eco_crafter_owed(gnome_stock_flat: Float64Array) -> Result<JsOwedSummary> {
    let stock = quads_to_gnome_stock(gnome_stock_flat.as_ref(), "gnome_stock_flat")?;
    let summary = owed(&stock);
    Ok(JsOwedSummary {
        pieces: summary.pieces,
        money: summary.money,
    })
}

#[napi]
pub fn bot_eco_crafter_consign_patch(
    existing_owed: Option<f64>,
    price: f64,
    ceiling: f64,
    units: f64,
) -> JsGnomeStockEntry {
    let offer = CrafterOffer {
        self_id: 0,
        price,
        ceiling,
        recipe_level: 0.0,
        grade: None,
        group: String::new(),
    };
    let entry = consign_patch(existing_owed, &offer, units);
    JsGnomeStockEntry {
        cost: entry.cost,
        ceiling: entry.ceiling,
        owed: entry.owed,
    }
}

#[napi]
pub fn bot_eco_crafter_settlement(
    adena: f64,
    gnome_stock_flat: Float64Array,
    held_flat: Float64Array,
) -> Result<Vec<JsSettlementRow>> {
    let stock = quads_to_gnome_stock(gnome_stock_flat.as_ref(), "gnome_stock_flat")?;
    let held = pairs_to_u32_map(held_flat.as_ref(), "held_flat")?;
    Ok(settlement(adena, &stock, &held)
        .into_iter()
        .map(|row| JsSettlementRow {
            self_id: row.self_id,
            units: row.units,
            money: row.money,
            cost: row.cost,
        })
        .collect())
}

// ============================================================================
// Section 3: Shared Per-Isolate NativeMerchantCatalog
// ============================================================================

#[napi(object)]
pub struct JsRateProfile {
    pub adena: f64,
    pub exp: f64,
    pub supply_scale: f64,
}

#[napi(object)]
pub struct JsMerchantStoreLineConfig {
    pub self_id: u32,
    pub count: Option<f64>,
    pub price: Option<f64>,
    pub price_rate: Option<f64>,
    pub reserve: bool,
    pub npc_rate: Option<f64>,
    pub board_markup: Option<f64>,
    pub buyer_classes: Option<Vec<u32>>,
    pub hourly_stock: Option<f64>,
    pub buyer_role: Option<String>,
    pub consignment: bool,
}

impl From<JsMerchantStoreLineConfig> for MerchantStoreLineConfig {
    fn from(l: JsMerchantStoreLineConfig) -> Self {
        Self {
            self_id: l.self_id,
            count: l.count,
            price: l.price,
            price_rate: l.price_rate,
            reserve: l.reserve,
            npc_rate: l.npc_rate,
            board_markup: l.board_markup,
            buyer_classes: l.buyer_classes,
            hourly_stock: l.hourly_stock,
            buyer_role: l.buyer_role,
            consignment: l.consignment,
        }
    }
}

#[napi(object)]
pub struct JsMerchantStoreConfig {
    pub source_name: String,
    pub store_type: i32,
    pub town: Option<String>,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub items: Vec<JsMerchantStoreLineConfig>,
}

#[napi(object)]
pub struct JsItemCatalogEntry {
    pub self_id: u32,
    pub name: String,
    pub base_price: f64,
    pub mass: f64,
    pub kind: String,
    pub rank: String,
    pub slot: u32,
}

#[napi(object)]
pub struct JsRecipeCatalogEntry {
    pub product_id: u32,
    pub is_dwarven: bool,
    pub level: f64,
    pub allowed: bool,
    pub material_ids: Vec<u32>,
}

impl From<JsRecipeCatalogEntry> for RecipeCatalogEntry {
    fn from(r: JsRecipeCatalogEntry) -> Self {
        Self {
            product_id: r.product_id,
            is_dwarven: r.is_dwarven,
            level: r.level,
            allowed: r.allowed,
            material_ids: r.material_ids,
        }
    }
}

#[napi(object)]
pub struct JsBuyerContext {
    pub raw_class_id: Option<u32>,
    pub role_class_id: Option<u32>,
    pub is_station_trader: bool,
}

impl From<JsBuyerContext> for BuyerContext {
    fn from(b: JsBuyerContext) -> Self {
        Self {
            raw_class_id: b.raw_class_id,
            role_class_id: b.role_class_id,
            is_station_trader: b.is_station_trader,
        }
    }
}

#[napi(object)]
pub struct JsSellerRow {
    pub town: String,
    pub price: f64,
    pub source_name: String,
    pub reserve: bool,
    pub buyer_classes: Option<Vec<u32>>,
    pub hourly_stock: Option<f64>,
    pub buyer_role: Option<String>,
    pub consignment: Option<bool>,
    pub board_markup: Option<f64>,
}

#[napi(object)]
pub struct JsFixedOffer {
    pub source_type: String,
    pub source_id: String,
    pub seller_kind: String,
    pub self_id: u32,
    pub item_name: String,
    pub town: String,
    pub price: f64,
    pub source_name: String,
    pub reserve: bool,
    pub buyer_classes: Option<Vec<u32>>,
    pub hourly_stock: Option<f64>,
    pub buyer_role: Option<String>,
    pub consignment: Option<bool>,
    pub board_markup: Option<f64>,
    pub count: f64,
    pub available: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

impl From<l2_bot_economy_core::merchant_stock::FixedOffer> for JsFixedOffer {
    fn from(o: l2_bot_economy_core::merchant_stock::FixedOffer) -> Self {
        Self {
            source_type: o.source_type.to_string(),
            source_id: o.source_id,
            seller_kind: o.seller_kind.to_string(),
            self_id: o.self_id,
            item_name: o.item_name,
            town: o.town,
            price: o.price,
            source_name: o.source_name,
            reserve: o.reserve,
            buyer_classes: o.buyer_classes,
            hourly_stock: o.hourly_stock,
            buyer_role: o.buyer_role,
            consignment: o.consignment.then_some(true),
            board_markup: o.board_markup,
            count: o.count,
            available: o.available,
            loc_x: o.loc_x,
            loc_y: o.loc_y,
            loc_z: o.loc_z,
        }
    }
}

#[napi(object)]
pub struct JsFixedTakeResult {
    pub granted: f64,
    pub refused_delta: f64,
}

#[napi(object)]
pub struct JsGearSlot {
    pub grade: String,
    pub group: String,
    pub grade_group: String,
}

#[napi(object)]
pub struct JsAllowanceEntry {
    pub pieces: f64,
    pub at: f64,
}

#[napi(object)]
pub struct JsGradeAllowanceEntry {
    pub grade: String,
    pub pieces: f64,
    pub at: f64,
}

#[napi(object)]
pub struct JsCrafterOffer {
    pub self_id: u32,
    pub price: f64,
    pub ceiling: f64,
    pub recipe_level: f64,
    pub grade: Option<String>,
    pub group: String,
}

impl From<CrafterOffer> for JsCrafterOffer {
    fn from(o: CrafterOffer) -> Self {
        Self {
            self_id: o.self_id,
            price: o.price,
            ceiling: o.ceiling,
            recipe_level: o.recipe_level,
            grade: o.grade.map(|g| g.as_str().to_string()),
            group: o.group,
        }
    }
}

#[napi(object)]
pub struct JsRestockActorInput {
    pub role: Option<String>,
    pub level: f64,
    pub craft_level: f64,
    pub carry_room: f64,
    pub gnome_allowance: Vec<JsGradeAllowanceEntry>,
    pub gnome_stock_flat: Float64Array,
}

#[napi(object)]
pub struct JsRestockRow {
    pub self_id: u32,
    pub amount: f64,
    pub money: f64,
    pub unit: f64,
    pub ceiling: f64,
    pub grade: Option<String>,
}

#[napi(object)]
pub struct JsRestockResult {
    pub rows: Vec<JsRestockRow>,
    pub allowance: Option<Vec<JsGradeAllowanceEntry>>,
    pub owed_limit_pieces_hits: u32,
    pub owed_limit_money_hits: u32,
}

#[napi(object)]
pub struct JsMaterialBidLine {
    pub self_id: u32,
    pub count: f64,
    pub price: f64,
}

#[napi]
pub struct NativeMerchantCatalog {
    inner: MerchantCatalogEngine,
    static_rev: u32,
    anchors_rev: u32,
    recipes_rev: u32,
    markup_ids: HashSet<u32>,
}

impl Default for NativeMerchantCatalog {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl NativeMerchantCatalog {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: MerchantCatalogEngine::new(),
            static_rev: 0,
            anchors_rev: 0,
            recipes_rev: 0,
            markup_ids: HashSet::new(),
        }
    }

    #[napi]
    pub fn set_rates(&mut self, rates: JsRateProfile) {
        let prev = self.inner.rates();
        let pricing_changed = prev.adena.to_bits() != rates.adena.to_bits()
            || prev.exp.to_bits() != rates.exp.to_bits();
        self.inner.set_rates(RateProfile {
            adena: rates.adena,
            exp: rates.exp,
            supply_scale: rates.supply_scale,
        });
        if pricing_changed {
            self.static_rev = self.static_rev.wrapping_add(1);
        }
    }

    #[napi]
    pub fn set_shots_disabled(&mut self, disabled: bool) {
        self.inner.set_shots_disabled(disabled);
    }

    #[napi]
    pub fn set_stores(&mut self, stores: Vec<JsMerchantStoreConfig>) {
        self.markup_ids.clear();
        let core_stores: Vec<MerchantStoreConfig> = stores
            .into_iter()
            .map(|s| {
                let items: Vec<MerchantStoreLineConfig> = s
                    .items
                    .into_iter()
                    .map(|l| {
                        if l.reserve
                            && l.board_markup
                                .is_some_and(|m| m != 0.0 && !m.is_nan())
                        {
                            self.markup_ids.insert(l.self_id);
                        }
                        MerchantStoreLineConfig::from(l)
                    })
                    .collect();
                MerchantStoreConfig {
                    source_name: s.source_name,
                    store_type: s.store_type,
                    town: s.town,
                    loc_x: s.loc_x,
                    loc_y: s.loc_y,
                    loc_z: s.loc_z,
                    items,
                }
            })
            .collect();
        self.inner.set_stores(core_stores);
        self.static_rev = self.static_rev.wrapping_add(1);
    }

    #[napi]
    pub fn set_items(&mut self, items: Vec<JsItemCatalogEntry>) {
        let core_items = items
            .into_iter()
            .map(|it| ItemCatalogEntry {
                self_id: it.self_id,
                name: it.name,
                base_price: it.base_price,
                mass: it.mass,
                kind: it.kind,
                rank: it.rank,
                slot: it.slot,
            })
            .collect();
        self.inner.set_items(core_items);
        self.static_rev = self.static_rev.wrapping_add(1);
    }

    #[napi]
    pub fn set_anchors(
        &mut self,
        anchors_flat: Float64Array,
        shot_anchors_flat: Float64Array,
    ) -> Result<()> {
        let anchors = pairs_to_u32_map(anchors_flat.as_ref(), "anchors_flat")?;
        let shot_anchors = pairs_to_u32_map(shot_anchors_flat.as_ref(), "shot_anchors_flat")?;
        self.inner.set_anchors(anchors, shot_anchors);
        self.anchors_rev = self.anchors_rev.wrapping_add(1);
        self.static_rev = self.static_rev.wrapping_add(1);
        Ok(())
    }

    #[napi]
    pub fn set_npc_prices(&mut self, npc_prices_flat: Float64Array) -> Result<()> {
        let prices = pairs_to_u32_map(npc_prices_flat.as_ref(), "npc_prices_flat")?;
        self.inner.set_npc_prices(prices);
        Ok(())
    }

    #[napi]
    pub fn set_recipes(
        &mut self,
        recipe_item_rows: Vec<JsRecipeCatalogEntry>,
        by_product_overrides: Option<Vec<JsRecipeCatalogEntry>>,
    ) {
        let rows: Vec<RecipeCatalogEntry> = recipe_item_rows.into_iter().map(Into::into).collect();
        let overrides: Option<Vec<RecipeCatalogEntry>> =
            by_product_overrides.map(|list| list.into_iter().map(Into::into).collect());
        self.inner.set_recipes(rows, overrides);
        self.recipes_rev = self.recipes_rev.wrapping_add(1);
    }

    #[napi]
    pub fn version(&self) -> i64 {
        self.inner.version()
    }

    #[napi]
    pub fn static_version(&self) -> u32 {
        self.static_rev
    }

    #[napi]
    pub fn anchors_rev(&self) -> u32 {
        self.anchors_rev
    }

    #[napi]
    pub fn recipes_rev(&self) -> u32 {
        self.recipes_rev
    }

    #[napi]
    pub fn has_markup(&self, self_id: u32) -> bool {
        self.markup_ids.contains(&self_id)
    }

    #[napi]
    pub fn all_offers(
        &self,
        buyer: Option<JsBuyerContext>,
        consignment: bool,
    ) -> Vec<JsFixedOffer> {
        self.inner
            .all_offers(buyer.map(Into::into), consignment)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn offers(
        &self,
        self_id: u32,
        buyer: Option<JsBuyerContext>,
        consignment: bool,
        log_median: Option<f64>,
    ) -> Vec<JsFixedOffer> {
        self.inner
            .offers(self_id, buyer.map(Into::into), consignment, log_median)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn town_offers(
        &self,
        town: String,
        buyer: Option<JsBuyerContext>,
        consignment: bool,
    ) -> Vec<JsFixedOffer> {
        self.inner
            .town_offers(&town, buyer.map(Into::into), consignment)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn lowest_price(&self, self_id: u32, log_median: Option<f64>) -> f64 {
        self.inner.lowest_price(self_id, log_median)
    }

    #[napi]
    pub fn take(&mut self, self_id: u32, amount: f64, now: f64) -> JsFixedTakeResult {
        let res = self.inner.take(self_id, amount, now);
        JsFixedTakeResult {
            granted: res.granted,
            refused_delta: res.refused_delta,
        }
    }

    #[napi]
    pub fn restore(&mut self, self_id: u32, amount: f64, now: f64) {
        self.inner.restore(self_id, amount, now);
    }

    #[napi]
    pub fn refused(&self, self_id: u32) -> f64 {
        self.inner.refused(self_id)
    }

    #[napi]
    pub fn configured_price(&self, line: JsMerchantStoreLineConfig) -> f64 {
        self.inner
            .configured_price(&MerchantStoreLineConfig::from(line))
    }

    #[napi]
    pub fn buy_ceiling(&self, self_id: u32) -> f64 {
        self.inner.buy_ceiling(self_id)
    }

    #[napi]
    pub fn bot_price_for(&self, store_type: i32, line: JsMerchantStoreLineConfig) -> f64 {
        self.inner
            .bot_price_for(store_type, &MerchantStoreLineConfig::from(line))
    }

    #[napi]
    pub fn cheapest_purchase(
        &self,
        self_id: u32,
        for_bot: bool,
        log_median: Option<f64>,
    ) -> f64 {
        self.inner.cheapest_purchase(self_id, for_bot, log_median)
    }

    #[napi]
    pub fn bot_npc_list_price(&self, self_id: u32) -> f64 {
        self.inner.bot_npc_list_price(self_id)
    }

    #[napi]
    pub fn bot_buy_price(
        &self,
        self_id: u32,
        board_best_ask: Option<f64>,
        log_median: Option<f64>,
        first_price: Option<f64>,
    ) -> f64 {
        self.inner
            .bot_buy_price(self_id, board_best_ask, log_median, first_price)
    }

    #[napi]
    pub fn sellers_of(&self, self_id: u32) -> Vec<JsSellerRow> {
        self.inner
            .sellers_of(self_id)
            .iter()
            .map(|r| JsSellerRow {
                town: r.town.clone(),
                price: r.price,
                source_name: r.source_name.clone(),
                reserve: r.reserve,
                buyer_classes: r.buyer_classes.clone(),
                hourly_stock: r.hourly_stock,
                buyer_role: r.buyer_role.clone(),
                consignment: r.consignment.then_some(true),
                board_markup: r.board_markup,
            })
            .collect()
    }

    #[napi]
    pub fn grade_group_of(
        &self,
        role: Option<String>,
        bot_level: f64,
        craft_level: f64,
    ) -> Option<String> {
        let parsed = role.as_deref().and_then(SupplierRole::parse);
        self.inner
            .grade_group_of(parsed, bot_level, craft_level)
            .map(|g| g.as_str().to_string())
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn store_town_select(
        &self,
        has_station_trader: bool,
        role: Option<String>,
        bot_level: f64,
        craft_level: f64,
        character_id: f64,
        arrivals_d: Vec<JsTownArrival>,
        arrivals_c_plus: Vec<JsTownArrival>,
        shop_towns: Vec<String>,
    ) -> Option<String> {
        let parsed = role.as_deref().and_then(SupplierRole::parse);
        let d_map = arrivals_to_map(arrivals_d);
        let c_map = arrivals_to_map(arrivals_c_plus);
        self.inner.store_town_select(
            has_station_trader,
            parsed,
            bot_level,
            craft_level,
            character_id,
            &d_map,
            &c_map,
            &shop_towns,
        )
    }

    #[napi]
    pub fn ask_ceiling(&self, self_id: u32) -> f64 {
        self.inner.ask_ceiling(self_id)
    }

    #[napi]
    pub fn shot_ceiling(&self, self_id: u32) -> f64 {
        self.inner.shot_ceiling(self_id)
    }

    #[napi]
    pub fn gear_slot(&self, self_id: u32) -> Option<JsGearSlot> {
        self.inner.gear_slot(self_id).map(|slot| JsGearSlot {
            grade: slot.grade.as_str().to_string(),
            group: slot.group,
            grade_group: slot.grade_group,
        })
    }

    #[napi]
    pub fn allowance(
        &self,
        role: Option<String>,
        held: Option<JsAllowanceEntry>,
        now: f64,
    ) -> JsAllowanceEntry {
        let parsed = role.as_deref().and_then(SupplierRole::parse);
        let core_held = held.map(|h| AllowanceEntry {
            pieces: h.pieces,
            at: h.at,
        });
        let out = self.inner.allowance(parsed, core_held, now);
        JsAllowanceEntry {
            pieces: out.pieces,
            at: out.at,
        }
    }

    #[napi]
    pub fn crafter_town_offers(
        &self,
        role: String,
        region: String,
        buyer: JsBuyerContext,
    ) -> Result<Vec<JsCrafterOffer>> {
        let parsed = SupplierRole::parse(&role).ok_or_else(|| {
            Error::new(Status::InvalidArg, format!("invalid supplier role: {role}"))
        })?;
        Ok(self
            .inner
            .crafter_town_offers(parsed, &region, BuyerContext::from(buyer))
            .into_iter()
            .map(Into::into)
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn restock(
        &self,
        actor: JsRestockActorInput,
        offers: Vec<JsCrafterOffer>,
        demand_flat: Float64Array,
        held_flat: Float64Array,
        parked_flat: Float64Array,
        listed_flat: Float64Array,
        shown: Vec<String>,
        now: f64,
    ) -> Result<JsRestockResult> {
        let mut gnome_allowance = BTreeMap::new();
        for entry in actor.gnome_allowance {
            if let Some(grade) = Grade::from_rank_str(&entry.grade) {
                gnome_allowance.insert(
                    grade,
                    AllowanceEntry {
                        pieces: entry.pieces,
                        at: entry.at,
                    },
                );
            }
        }
        let core_actor = RestockActorInput {
            role: actor.role.as_deref().and_then(SupplierRole::parse),
            level: actor.level,
            craft_level: actor.craft_level,
            carry_room: actor.carry_room,
            gnome_allowance,
            gnome_stock: quads_to_gnome_stock(
                actor.gnome_stock_flat.as_ref(),
                "actor.gnome_stock_flat",
            )?,
        };
        let core_offers: Vec<CrafterOffer> = offers
            .into_iter()
            .map(|o| CrafterOffer {
                self_id: o.self_id,
                price: o.price,
                ceiling: o.ceiling,
                recipe_level: o.recipe_level,
                grade: o.grade.as_deref().and_then(Grade::from_rank_str),
                group: o.group,
            })
            .collect();
        let demand = pairs_to_u32_map(demand_flat.as_ref(), "demand_flat")?;
        let held = pairs_to_u32_map(held_flat.as_ref(), "held_flat")?;
        let parked = pairs_to_u32_map(parked_flat.as_ref(), "parked_flat")?;
        let listed = pairs_to_u32_map(listed_flat.as_ref(), "listed_flat")?;
        let shown_set: HashSet<String> = shown.into_iter().collect();

        let res = self.inner.restock(
            &core_actor,
            &core_offers,
            &demand,
            &held,
            &parked,
            &listed,
            &shown_set,
            now,
        );
        Ok(JsRestockResult {
            rows: res
                .rows
                .into_iter()
                .map(|r| JsRestockRow {
                    self_id: r.self_id,
                    amount: r.amount,
                    money: r.money,
                    unit: r.unit,
                    ceiling: r.ceiling,
                    grade: r.grade.map(|g| g.as_str().to_string()),
                })
                .collect(),
            allowance: res.allowance.map(|map| {
                map.into_iter()
                    .map(|(g, a)| JsGradeAllowanceEntry {
                        grade: g.as_str().to_string(),
                        pieces: a.pieces,
                        at: a.at,
                    })
                    .collect()
            }),
            owed_limit_pieces_hits: res.owed_limit_pieces_hits,
            owed_limit_money_hits: res.owed_limit_money_hits,
        })
    }

    #[napi]
    pub fn bid_recipe_product_ids(&self, craft_level: f64) -> Vec<u32> {
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        for recipe in self.inner.bid_recipes(craft_level) {
            if seen.insert(recipe.product_id) {
                ids.push(recipe.product_id);
            }
        }
        ids
    }

    #[napi]
    pub fn material_bids(
        &self,
        role: Option<String>,
        craft_level: f64,
        character_id: f64,
        gnome_stock_flat: Float64Array,
        demanded_products: Vec<u32>,
        inventory_flat: Float64Array,
    ) -> Result<Vec<JsMaterialBidLine>> {
        let parsed = role.as_deref().and_then(SupplierRole::parse);
        let gnome_stock = quads_to_gnome_stock(gnome_stock_flat.as_ref(), "gnome_stock_flat")?;
        let demanded: HashSet<u32> = demanded_products.into_iter().collect();
        let inventory = pairs_to_u32_map(inventory_flat.as_ref(), "inventory_flat")?;
        Ok(self
            .inner
            .material_bids(
                parsed,
                craft_level,
                character_id,
                &gnome_stock,
                &demanded,
                &inventory,
            )
            .into_iter()
            .map(|l| JsMaterialBidLine {
                self_id: l.self_id,
                count: l.count,
                price: l.price,
            })
            .collect())
    }
}
