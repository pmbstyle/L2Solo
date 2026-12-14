//! Thin, worker-safe Node-API bridge exposing `l2_bot_economy_core::market_counters`
//! (`NativeMarketCounters`, `NativeTradeDemand`, and stateless helpers) to Node.js.
//! Zero global mutable state, zero `unsafe`, zero `.unwrap()` / `.expect()` / `panic!()`.

use l2_bot_economy_core::market_counters::{
    forecast_trade_demand_row, read_counter_snapshot, read_item_deals_snapshot,
    read_item_price_evidence_snapshot, read_town_demand_snapshot, towns_trade_demand_row,
    CounterKey, CounterSnapshotRow, CounterView, FlowSnapshotRow, ItemDealsView, ItemDescriptor,
    ItemPriceEvidence, ItemSnapshotRow, MarketCountersEngine, RecipeDescriptor, TownDemandView,
    TownRateEntry, TownSnapshotRow, TradeDemandEngine, TradeDemandReceipt, TradeDemandRow,
    TradeDemandTownRow, TradeForecast, STARTING_MOVE,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;

fn to_u64_checked(v: f64, name: &str) -> Result<u64> {
    try_u64(v).ok_or_else(|| {
        Error::new(
            Status::InvalidArg,
            format!("{name} must be a non-negative safe integer"),
        )
    })
}

fn try_u64(v: f64) -> Option<u64> {
    if v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= MAX_SAFE_INT_F64 {
        Some(v as u64)
    } else {
        None
    }
}

fn try_i64_or_zero(v: Option<f64>) -> i64 {
    match v {
        Some(n) if n.is_finite() && n.fract() == 0.0 && n.abs() <= MAX_SAFE_INT_F64 => n as i64,
        _ => 0,
    }
}

fn to_i64_checked(v: f64, name: &str) -> Result<i64> {
    if !v.is_finite() || v.fract() != 0.0 || v.abs() > MAX_SAFE_INT_F64 {
        return Err(Error::new(
            Status::InvalidArg,
            format!("{name} must be a safe integer"),
        ));
    }
    Ok(v as i64)
}

fn parse_counter_key(key: &str) -> Result<CounterKey> {
    CounterKey::parse(key)
        .ok_or_else(|| Error::new(Status::InvalidArg, format!("invalid counter key: {key}")))
}

#[napi(object)]
pub struct ItemDescriptorJs {
    pub self_id: u32,
    pub name: String,
    pub kind: String,
    pub has_slot: bool,
    pub rank: Option<String>,
}

impl From<ItemDescriptorJs> for ItemDescriptor {
    fn from(d: ItemDescriptorJs) -> Self {
        Self {
            self_id: d.self_id,
            name: d.name,
            kind: d.kind,
            has_slot: d.has_slot,
            rank: d.rank,
        }
    }
}

#[napi(object)]
pub struct RecipeDescriptorJs {
    pub recipe_item_id: u32,
    pub product_id: u32,
    pub material_ids: Vec<u32>,
}

impl From<RecipeDescriptorJs> for RecipeDescriptor {
    fn from(r: RecipeDescriptorJs) -> Self {
        Self {
            recipe_item_id: r.recipe_item_id,
            product_id: r.product_id,
            material_ids: r.material_ids,
        }
    }
}

#[napi(object)]
pub struct ItemDealTotalJs {
    pub self_id: u32,
    pub deals: f64,
}

#[napi(object)]
pub struct CounterViewJs {
    pub key: String,
    pub deals: f64,
    pub per_hour: f64,
    pub index: Option<f64>,
    #[napi(js_name = "move")]
    pub move_rate: Option<f64>,
}

impl From<CounterView> for CounterViewJs {
    fn from(v: CounterView) -> Self {
        Self {
            key: v.key.to_string(),
            deals: v.deals as f64,
            per_hour: v.per_hour,
            index: v.index,
            move_rate: v.move_rate,
        }
    }
}

#[napi(object)]
pub struct TownDemandViewJs {
    pub town: String,
    pub per_hour: f64,
}

impl From<TownDemandView> for TownDemandViewJs {
    fn from(v: TownDemandView) -> Self {
        Self {
            town: v.town,
            per_hour: v.per_hour,
        }
    }
}

#[napi(object)]
pub struct ItemDealsViewJs {
    pub deals: f64,
    pub units: f64,
    pub prices: Vec<f64>,
    pub sellers: Vec<f64>,
    pub buyers: Vec<f64>,
}

impl From<ItemDealsView> for ItemDealsViewJs {
    fn from(v: ItemDealsView) -> Self {
        Self {
            deals: v.deals as f64,
            units: v.units,
            prices: v.prices,
            sellers: v.sellers.into_iter().map(|id| id as f64).collect(),
            buyers: v.buyers.into_iter().map(|id| id as f64).collect(),
        }
    }
}

#[napi(object)]
pub struct ItemPriceEvidenceJs {
    pub deals: f64,
    pub log_median: Option<f64>,
}

impl From<ItemPriceEvidence> for ItemPriceEvidenceJs {
    fn from(e: ItemPriceEvidence) -> Self {
        Self {
            deals: e.deals as f64,
            log_median: e.log_median,
        }
    }
}

#[napi(object)]
pub struct CounterSnapshotRowJs {
    pub key: String,
    pub deals: f64,
    pub rate: f64,
    pub at: f64,
    pub index: f64,
    pub indexed: bool,
    pub move_rate: Option<f64>,
}

impl From<CounterSnapshotRow> for CounterSnapshotRowJs {
    fn from(r: CounterSnapshotRow) -> Self {
        Self {
            key: r.key,
            deals: r.deals as f64,
            rate: r.rate,
            at: r.at,
            index: r.index,
            indexed: r.indexed,
            move_rate: r.move_rate,
        }
    }
}

impl CounterSnapshotRowJs {
    fn try_into_core(self) -> Option<CounterSnapshotRow> {
        Some(CounterSnapshotRow {
            key: self.key,
            deals: try_u64(self.deals)?,
            rate: self.rate,
            at: self.at,
            index: self.index,
            indexed: self.indexed,
            move_rate: self.move_rate,
        })
    }
}

#[napi(object)]
pub struct ItemSnapshotRowJs {
    pub self_id: u32,
    pub deals: f64,
    pub units: f64,
    pub prices: Vec<Option<f64>>,
    pub sellers: Vec<Option<f64>>,
    pub buyers: Vec<Option<f64>>,
}

impl From<ItemSnapshotRow> for ItemSnapshotRowJs {
    fn from(r: ItemSnapshotRow) -> Self {
        Self {
            self_id: r.self_id,
            deals: r.deals as f64,
            units: r.units,
            prices: r.prices.into_iter().map(Some).collect(),
            sellers: r.sellers.into_iter().map(|id| Some(id as f64)).collect(),
            buyers: r.buyers.into_iter().map(|id| Some(id as f64)).collect(),
        }
    }
}

impl ItemSnapshotRowJs {
    fn try_into_core(self) -> Option<ItemSnapshotRow> {
        let deals = try_u64(self.deals)?;
        let len = self
            .prices
            .len()
            .min(self.sellers.len())
            .min(self.buyers.len());
        let mut prices = Vec::with_capacity(len);
        let mut sellers = Vec::with_capacity(len);
        let mut buyers = Vec::with_capacity(len);
        for idx in 0..len {
            prices.push(self.prices[idx].unwrap_or(f64::NAN));
            sellers.push(try_i64_or_zero(self.sellers[idx]));
            buyers.push(try_i64_or_zero(self.buyers[idx]));
        }
        Some(ItemSnapshotRow {
            self_id: self.self_id,
            deals,
            units: self.units,
            prices,
            sellers,
            buyers,
        })
    }
}

#[napi(object)]
pub struct TownRateEntryJs {
    pub town: String,
    pub rate: f64,
    pub at: f64,
}

impl From<TownRateEntry> for TownRateEntryJs {
    fn from(e: TownRateEntry) -> Self {
        Self {
            town: e.town,
            rate: e.rate,
            at: e.at,
        }
    }
}

impl From<TownRateEntryJs> for TownRateEntry {
    fn from(e: TownRateEntryJs) -> Self {
        Self {
            town: e.town,
            rate: e.rate,
            at: e.at,
        }
    }
}

#[napi(object)]
pub struct TownSnapshotRowJs {
    pub key: String,
    pub entries: Vec<TownRateEntryJs>,
}

impl From<TownSnapshotRow> for TownSnapshotRowJs {
    fn from(r: TownSnapshotRow) -> Self {
        Self {
            key: r.key,
            entries: r.entries.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<TownSnapshotRowJs> for TownSnapshotRow {
    fn from(r: TownSnapshotRowJs) -> Self {
        Self {
            key: r.key,
            entries: r.entries.into_iter().map(Into::into).collect(),
        }
    }
}

#[napi(object)]
pub struct FlowSnapshotRowJs {
    pub key: String,
    pub count: f64,
}

impl From<FlowSnapshotRow> for FlowSnapshotRowJs {
    fn from(r: FlowSnapshotRow) -> Self {
        Self {
            key: r.key,
            count: r.count as f64,
        }
    }
}

#[napi(object)]
pub struct TradeDemandTownRowJs {
    pub town: String,
    pub units: f64,
    pub arrivals: f64,
    pub at: f64,
}

impl From<TradeDemandTownRow> for TradeDemandTownRowJs {
    fn from(r: TradeDemandTownRow) -> Self {
        Self {
            town: r.town,
            units: r.units,
            arrivals: r.arrivals,
            at: r.at,
        }
    }
}

impl From<TradeDemandTownRowJs> for TradeDemandTownRow {
    fn from(r: TradeDemandTownRowJs) -> Self {
        Self {
            town: r.town,
            units: r.units,
            arrivals: r.arrivals,
            at: r.at,
        }
    }
}

#[napi(object)]
pub struct TradeDemandRowJs {
    pub self_id: u32,
    pub deals: f64,
    pub towns: Vec<TradeDemandTownRowJs>,
}

impl From<TradeDemandRow> for TradeDemandRowJs {
    fn from(r: TradeDemandRow) -> Self {
        Self {
            self_id: r.self_id,
            deals: r.deals as f64,
            towns: r.towns.into_iter().map(Into::into).collect(),
        }
    }
}

impl TradeDemandRowJs {
    fn try_into_core(self) -> Option<TradeDemandRow> {
        Some(TradeDemandRow {
            self_id: self.self_id,
            deals: try_u64(self.deals)?,
            towns: self.towns.into_iter().map(Into::into).collect(),
        })
    }
}

#[napi(object)]
pub struct TradeForecastAuthorityJs {
    pub self_id: u32,
    pub revision: f64,
}

#[napi(object)]
pub struct TradeForecastAvailabilityJs {
    pub from: f64,
    pub until: f64,
}

#[napi(object)]
pub struct TradeForecastJs {
    pub known: bool,
    pub self_id: u32,
    pub enchant: i32,
    pub town: Option<String>,
    pub origin: String,
    pub authority: TradeForecastAuthorityJs,
    pub applicable_units: f64,
    pub arrivals_per_hour: f64,
    pub delay_hours: f64,
    pub observed_at: f64,
    pub availability: TradeForecastAvailabilityJs,
    pub guaranteed: bool,
    pub repeatable: bool,
}

impl From<TradeForecast> for TradeForecastJs {
    fn from(f: TradeForecast) -> Self {
        Self {
            known: f.known,
            self_id: f.self_id,
            enchant: f.enchant,
            town: f.town,
            origin: f.origin.to_string(),
            authority: TradeForecastAuthorityJs {
                self_id: f.authority_self_id,
                revision: f.authority_revision as f64,
            },
            applicable_units: f.applicable_units as f64,
            arrivals_per_hour: f.arrivals_per_hour,
            delay_hours: f.delay_hours,
            observed_at: f.observed_at,
            availability: TradeForecastAvailabilityJs {
                from: f.availability_from,
                until: f.availability_until,
            },
            guaranteed: f.guaranteed,
            repeatable: f.repeatable,
        }
    }
}

#[napi(object)]
pub struct TradeDemandReceiptJs {
    pub self_id: u32,
    pub quantity: f64,
    pub town: String,
    pub occurred_at: f64,
    pub enchant: Option<i32>,
}

impl From<TradeDemandReceiptJs> for TradeDemandReceipt {
    fn from(r: TradeDemandReceiptJs) -> Self {
        Self {
            self_id: r.self_id,
            quantity: r.quantity,
            town: r.town,
            occurred_at: r.occurred_at,
            enchant: r.enchant,
        }
    }
}

/// Per-isolate stateful market counters engine exposed to Node.js.
#[napi]
pub struct NativeMarketCounters {
    inner: MarketCountersEngine,
}

#[napi]
impl NativeMarketCounters {
    #[napi(constructor)]
    pub fn new(server_started_at: f64) -> Self {
        Self {
            inner: MarketCountersEngine::new(server_started_at),
        }
    }

    #[napi]
    pub fn set_server_started_at(&mut self, server_started_at: f64) {
        self.inner.set_server_started_at(server_started_at);
    }

    #[napi]
    pub fn set_catalog(
        &mut self,
        items: Vec<ItemDescriptorJs>,
        recipes: Vec<RecipeDescriptorJs>,
    ) {
        let converted_items: Vec<ItemDescriptor> = items.into_iter().map(Into::into).collect();
        let converted_recipes: Vec<RecipeDescriptor> =
            recipes.into_iter().map(Into::into).collect();
        self.inner.set_catalog(&converted_items, &converted_recipes);
    }

    #[napi]
    pub fn counter_of(&mut self, self_id: u32) -> String {
        self.inner.counter_of(self_id).as_str().to_string()
    }

    #[napi]
    pub fn grade_of(&mut self, self_id: u32) -> String {
        self.inner.grade_of(self_id).as_str().to_string()
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn record_deal(
        &mut self,
        self_id: u32,
        unit_price: f64,
        quantity: f64,
        timestamp: f64,
        seller_id: f64,
        town: Option<String>,
        buyer_id: f64,
        first_price: Option<f64>,
    ) -> Result<Option<String>> {
        let seller = to_i64_checked(seller_id, "seller_id")?;
        let buyer = to_i64_checked(buyer_id, "buyer_id")?;
        Ok(self
            .inner
            .record_deal(
                self_id,
                unit_price,
                quantity,
                timestamp,
                seller,
                town.as_deref(),
                buyer,
                first_price,
            )
            .map(|k| k.as_str().to_string()))
    }

    #[napi]
    pub fn apply_item_deal_totals(&mut self, totals: Vec<ItemDealTotalJs>) -> Result<()> {
        let converted: Vec<(u32, u64)> = totals
            .into_iter()
            .map(|t| Ok((t.self_id, to_u64_checked(t.deals, "deals")?)))
            .collect::<Result<_>>()?;
        self.inner.apply_item_deal_totals(&converted);
        Ok(())
    }

    #[napi]
    pub fn record_flow(&mut self, key: String) -> Result<()> {
        let parsed = parse_counter_key(&key)?;
        self.inner.record_flow(parsed);
        Ok(())
    }

    #[napi]
    pub fn set_flow(&mut self, key: String, count: f64) -> Result<()> {
        let parsed = parse_counter_key(&key)?;
        let n = to_u64_checked(count, "count")?;
        self.inner.set_flow(parsed, n);
        Ok(())
    }

    #[napi]
    pub fn flow_count(&self, key: String) -> Result<f64> {
        let parsed = parse_counter_key(&key)?;
        Ok(self.inner.flow_count(parsed) as f64)
    }

    #[napi]
    pub fn read_counter(&self, key: String, timestamp: f64) -> Result<CounterViewJs> {
        let parsed = parse_counter_key(&key)?;
        Ok(self.inner.read_counter(parsed, timestamp).into())
    }

    #[napi]
    pub fn read_counter_row(
        &self,
        row: CounterSnapshotRowJs,
        timestamp: f64,
    ) -> Option<CounterViewJs> {
        let converted = row.try_into_core()?;
        read_counter_snapshot(&converted, timestamp, self.inner.server_started_at()).map(Into::into)
    }

    #[napi]
    pub fn index_of(&self, key: String) -> Result<Option<f64>> {
        let parsed = parse_counter_key(&key)?;
        Ok(self.inner.index_of(parsed))
    }

    #[napi]
    pub fn measured_move(&self, key: String) -> Result<Option<f64>> {
        let parsed = parse_counter_key(&key)?;
        Ok(self.inner.measured_move(parsed))
    }

    #[napi]
    pub fn has_cached_mean_move(&self) -> bool {
        self.inner.has_cached_mean_move()
    }

    #[napi]
    pub fn mean_move(&mut self) -> f64 {
        self.inner.mean_move()
    }

    #[napi]
    pub fn moves_changed(&mut self) {
        self.inner.moves_changed();
    }

    #[napi]
    pub fn town_demand(&self, key: String, timestamp: f64) -> Result<Vec<TownDemandViewJs>> {
        let parsed = parse_counter_key(&key)?;
        Ok(self
            .inner
            .town_demand(parsed, timestamp)
            .into_iter()
            .map(Into::into)
            .collect())
    }

    #[napi]
    pub fn town_demand_row(
        &self,
        row: TownSnapshotRowJs,
        timestamp: f64,
    ) -> Vec<TownDemandViewJs> {
        let converted: TownSnapshotRow = row.into();
        read_town_demand_snapshot(&converted, timestamp, self.inner.server_started_at())
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn item_deals(&self, self_id: u32) -> ItemDealsViewJs {
        self.inner.item_deals(self_id).into()
    }

    #[napi]
    pub fn item_deals_row(&self, row: ItemSnapshotRowJs) -> Option<ItemDealsViewJs> {
        let converted = row.try_into_core()?;
        read_item_deals_snapshot(&converted).map(Into::into)
    }

    #[napi]
    pub fn item_price_evidence(&mut self, self_id: u32) -> ItemPriceEvidenceJs {
        self.inner.item_price_evidence(self_id).into()
    }

    #[napi]
    pub fn item_price_evidence_row(&self, row: ItemSnapshotRowJs) -> Option<ItemPriceEvidenceJs> {
        let converted = row.try_into_core()?;
        read_item_price_evidence_snapshot(&converted).map(Into::into)
    }

    #[napi]
    pub fn revision_of(&self, key: String) -> Result<String> {
        let parsed = parse_counter_key(&key)?;
        Ok(self.inner.revision_of(parsed))
    }

    #[napi]
    pub fn meeting_revision_of(&self, key: String) -> Result<String> {
        let parsed = parse_counter_key(&key)?;
        Ok(self.inner.meeting_revision_of(parsed))
    }

    #[napi]
    pub fn resets(&self) -> f64 {
        self.inner.resets() as f64
    }

    #[napi]
    pub fn counter_snapshot(&self, key: String) -> Result<Option<CounterSnapshotRowJs>> {
        let parsed = parse_counter_key(&key)?;
        Ok(self.inner.counter_snapshot(parsed).map(Into::into))
    }

    #[napi]
    pub fn counters_snapshot(&self) -> Vec<CounterSnapshotRowJs> {
        self.inner
            .counters_snapshot()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn item_snapshot(&self, self_id: u32) -> Option<ItemSnapshotRowJs> {
        self.inner.item_snapshot(self_id).map(Into::into)
    }

    #[napi]
    pub fn items_snapshot(&self) -> Vec<ItemSnapshotRowJs> {
        self.inner
            .items_snapshot()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn town_snapshot(&self, key: String) -> Result<Option<TownSnapshotRowJs>> {
        let parsed = parse_counter_key(&key)?;
        Ok(self.inner.town_snapshot(parsed).map(Into::into))
    }

    #[napi]
    pub fn towns_snapshot(&self) -> Vec<TownSnapshotRowJs> {
        self.inner
            .towns_snapshot()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn flows_snapshot(&self) -> Vec<FlowSnapshotRowJs> {
        self.inner
            .flows_snapshot()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}

/// Per-isolate stateful public item trade-demand engine exposed to Node.js.
#[napi]
pub struct NativeTradeDemand {
    inner: TradeDemandEngine,
}

#[napi]
impl NativeTradeDemand {
    #[napi(constructor)]
    pub fn new(server_started_at: f64, supply_scale: f64) -> Self {
        Self {
            inner: TradeDemandEngine::new(server_started_at, supply_scale),
        }
    }

    #[napi]
    pub fn set_server_started_at(&mut self, server_started_at: f64) {
        self.inner.set_server_started_at(server_started_at);
    }

    #[napi]
    pub fn set_supply_scale(&mut self, supply_scale: f64) {
        self.inner.set_supply_scale(supply_scale);
    }

    #[napi]
    pub fn replay_ms(&self) -> f64 {
        self.inner.replay_ms()
    }

    #[napi]
    pub fn deal(
        &mut self,
        self_id: u32,
        quantity: f64,
        town: String,
        timestamp: f64,
        enchant: Option<i32>,
    ) -> Option<TradeDemandRowJs> {
        self.inner
            .deal(self_id, quantity, &town, timestamp, enchant)
            .map(Into::into)
    }

    #[napi]
    pub fn export(&self) -> Vec<TradeDemandRowJs> {
        self.inner.export().into_iter().map(Into::into).collect()
    }

    #[napi]
    pub fn forecast(
        &self,
        self_id: u32,
        town: Option<String>,
        timestamp: f64,
    ) -> Option<TradeForecastJs> {
        self.inner
            .forecast(self_id, town.as_deref(), timestamp)
            .map(Into::into)
    }

    #[napi]
    pub fn forecast_row(
        &self,
        row: TradeDemandRowJs,
        town: Option<String>,
        timestamp: f64,
    ) -> Option<TradeForecastJs> {
        let converted = row.try_into_core()?;
        forecast_trade_demand_row(
            &converted,
            town.as_deref(),
            timestamp,
            self.inner.server_started_at(),
            self.inner.supply_scale(),
        )
        .map(Into::into)
    }

    #[napi]
    pub fn towns(&self, self_id: u32, timestamp: f64) -> Vec<String> {
        self.inner.towns(self_id, timestamp)
    }

    #[napi]
    pub fn towns_row(&self, row: TradeDemandRowJs, timestamp: f64) -> Vec<String> {
        let Some(converted) = row.try_into_core() else {
            return Vec::new();
        };
        towns_trade_demand_row(
            &converted,
            timestamp,
            self.inner.server_started_at(),
            self.inner.supply_scale(),
        )
    }

    #[napi]
    pub fn load(&mut self, receipts: Vec<TradeDemandReceiptJs>) {
        let converted: Vec<TradeDemandReceipt> = receipts.into_iter().map(Into::into).collect();
        self.inner.load(&converted);
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}

#[napi]
pub fn bot_eco_mean_move(moves: Vec<Option<f64>>) -> f64 {
    let mut sum = 0.0;
    let mut count = 0_usize;
    for mv in moves.into_iter().flatten() {
        if mv.is_finite() {
            sum += mv;
            count += 1;
        }
    }
    if count > 0 {
        sum / (count as f64)
    } else {
        STARTING_MOVE
    }
}
