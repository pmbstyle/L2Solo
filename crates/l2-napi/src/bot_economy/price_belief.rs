//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_economy_core::price_belief`
//! (`NativePriceBeliefCache`, `botEcoBelief*`, `botEcoFund*`).
//! Zero global mutable state, zero `unsafe`, zero `.unwrap()` / `.expect()` / `panic!()`.

use l2_bot_economy_core::price_belief::{
    budget_for, demand_value, learn, line_observations, own_bids, packet_after_purchase,
    packet_for, payable_from_spendable, sigma_of_k, significant, spendable_core, BeliefObservation,
    BoardLine, DerivedDemandInput, LineObservationInput, PacketWish, PriceBelief,
    PriceBeliefCache, PriceMixtureInputs, SpendableInput, SpendableOptions, SpendableReason,
    StoreType, MIXTURE_LIMIT,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ============================================================================
// Section A — PriceBelief (`NativePriceBeliefCache`, `botEcoBelief*`)
// ============================================================================

#[napi(object)]
pub struct JsPriceMixtureInputs {
    pub deals_log_median: Option<f64>,
    pub deals_count: f64,
    pub ask_price: f64,
    pub bid_price: f64,
    pub first_price: Option<f64>,
    pub counter_index: Option<f64>,
    pub demand_value: Option<f64>,
}

impl From<&JsPriceMixtureInputs> for PriceMixtureInputs {
    fn from(v: &JsPriceMixtureInputs) -> Self {
        Self {
            deals_log_median: v.deals_log_median,
            deals_count: v.deals_count,
            ask_price: v.ask_price,
            bid_price: v.bid_price,
            first_price: v.first_price,
            counter_index: v.counter_index,
            demand_value: v.demand_value,
        }
    }
}

#[napi(object)]
pub struct JsMixtureLookup {
    pub mu: f64,
    pub k: f64,
    pub known: bool,
    pub cache_hit: bool,
}

#[napi(object)]
pub struct JsBeliefLearnResult {
    pub updated: bool,
    pub mu: f64,
    pub k: f64,
}

#[napi(object)]
pub struct JsLineObservationInput {
    pub store_type: i32,
    pub fills: f64,
    pub seen_fills: f64,
    pub seen_counter: f64,
    pub price: f64,
    pub counter_deals: f64,
    pub visit: bool,
}

#[napi(object)]
pub struct JsBeliefObservation {
    pub value: f64,
    pub weight: f64,
}

#[napi(object)]
pub struct JsDerivedDemandInput {
    pub known: bool,
    pub supported: Option<bool>,
    pub value: f64,
    pub owner_id: Option<f64>,
}

/// Per-isolate LRU cache for 6-source log-normal price mixtures (`MIXTURE_LIMIT = 1024`).
#[napi]
pub struct NativePriceBeliefCache {
    inner: PriceBeliefCache,
}

impl Default for NativePriceBeliefCache {
    fn default() -> Self {
        Self {
            inner: PriceBeliefCache::new(MIXTURE_LIMIT),
        }
    }
}

#[napi]
impl NativePriceBeliefCache {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn mixture(&mut self, self_id: f64, input: JsPriceMixtureInputs) -> JsMixtureLookup {
        let lookup = self
            .inner
            .mixture_for_f64(self_id, PriceMixtureInputs::from(&input));
        JsMixtureLookup {
            mu: lookup.mixture.mu,
            k: lookup.mixture.k,
            known: lookup.mixture.known,
            cache_hit: lookup.cache_hit,
        }
    }
}

#[napi]
pub fn bot_eco_belief_sigma(k: f64) -> f64 {
    sigma_of_k(k)
}

#[napi]
pub fn bot_eco_belief_learn(mu: f64, k: f64, obs_flat: Float64Array) -> Result<JsBeliefLearnResult> {
    let slice = obs_flat.as_ref();
    if !slice.len().is_multiple_of(2) {
        return Err(Error::from_reason(
            "obs_flat length must be a multiple of 2 (value, weight pairs)",
        ));
    }
    let mut observations = Vec::with_capacity(slice.len() / 2);
    for pair in slice.as_chunks::<2>().0 {
        observations.push(BeliefObservation {
            value: pair[0],
            weight: pair[1],
        });
    }
    let mut belief = PriceBelief {
        self_id: 0,
        mu,
        k,
        bias: 0.0,
    };
    let updated = learn(&mut belief, &observations);
    Ok(JsBeliefLearnResult {
        updated,
        mu: belief.mu,
        k: belief.k,
    })
}

#[napi]
pub fn bot_eco_belief_line_observations(
    input: JsLineObservationInput,
    mu: f64,
    k: f64,
) -> Vec<JsBeliefObservation> {
    let store_type = if input.store_type == StoreType::Buy as i32 {
        StoreType::Buy
    } else {
        StoreType::Sell
    };
    let core_in = LineObservationInput {
        store_type,
        fills: input.fills,
        seen_fills: input.seen_fills,
        seen_counter: input.seen_counter,
        price: input.price,
        counter_deals: input.counter_deals,
        visit: input.visit,
    };
    let belief = PriceBelief {
        self_id: 0,
        mu,
        k,
        bias: 0.0,
    };
    line_observations(&core_in, &belief)
        .into_iter()
        .map(|o| JsBeliefObservation {
            value: o.value,
            weight: o.weight,
        })
        .collect()
}

#[napi]
pub fn bot_eco_belief_demand_value(
    prepared: Option<JsDerivedDemandInput>,
    character_id: Option<f64>,
) -> Option<f64> {
    let d = prepared?;
    demand_value(
        Some(DerivedDemandInput {
            known: d.known,
            supported: d.supported.unwrap_or(true),
            value: d.value,
            owner_id: d.owner_id,
        }),
        character_id,
    )
}

// ============================================================================
// Section D — PurchaseFunding (`botEcoFund*`)
// ============================================================================

#[napi(object)]
pub struct JsBudgetAllocation {
    pub available: f64,
    pub priority_reserve: f64,
}

#[napi(object)]
pub struct JsSpendableOptions {
    pub item_id: Option<u32>,
    pub r: Option<f64>,
    pub root: Option<u32>,
    pub value_hours: Option<f64>,
    pub survival_cost: Option<f64>,
    pub survival_share: Option<f64>,
    pub side: Option<f64>,
    pub free: Option<bool>,
    pub whole_wallet: Option<bool>,
    pub upper_bound: Option<bool>,
    pub quote_scale: Option<f64>,
    pub clan_part: Option<f64>,
}

impl From<&JsSpendableOptions> for SpendableOptions {
    fn from(o: &JsSpendableOptions) -> Self {
        Self {
            item_id: o.item_id.unwrap_or(0),
            r: o.r,
            root: o.root.unwrap_or(0),
            value_hours: o.value_hours,
            survival_cost: o.survival_cost.unwrap_or(0.0),
            survival_share: o.survival_share,
            side: o.side,
            free: o.free.unwrap_or(false),
            whole_wallet: o.whole_wallet.unwrap_or(false),
            upper_bound: o.upper_bound.unwrap_or(false),
            quote_scale: o.quote_scale,
            clan_part: o.clan_part,
        }
    }
}

#[napi(object)]
pub struct JsSpendableInput {
    pub adena: f64,
    pub escrow: f64,
    pub clan_credit: f64,
    pub operating_reserve: f64,
    pub money_packet: Option<Vec<f64>>,
    pub raid_budget: Option<f64>,
    pub options: JsSpendableOptions,
}

#[napi(object)]
pub struct JsSpendableResult {
    pub available: f64,
    pub reason: String,
    pub priority_reserve: Option<f64>,
}

#[napi(object)]
pub struct JsPayableResult {
    pub available: f64,
    pub spendable: f64,
    pub reason: String,
    pub priority_reserve: Option<f64>,
}

#[napi(object)]
pub struct JsPacketWish {
    pub key: String,
    pub item_id: u32,
    pub supported: bool,
    pub resolved: bool,
    pub funded: bool,
    pub ratio: f64,
    pub price: f64,
    pub reserved: f64,
}

impl From<&JsPacketWish> for PacketWish {
    fn from(w: &JsPacketWish) -> Self {
        Self {
            key: w.key.clone(),
            item_id: w.item_id,
            supported: w.supported,
            resolved: w.resolved,
            funded: w.funded,
            ratio: w.ratio,
            price: w.price,
            reserved: w.reserved,
        }
    }
}

#[napi(object)]
pub struct JsPacketForInput {
    pub network_money_price: f64,
    pub gap: Option<JsPacketWish>,
    pub queue: Vec<JsPacketWish>,
    pub hour_adena: f64,
    pub reserve: f64,
}

#[napi(object)]
pub struct JsBoardLine {
    pub self_id: u32,
    pub store_type: f64,
    pub custody_policy: f64,
    pub count: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsOwnBidEntry {
    pub self_id: u32,
    pub amount: f64,
}

fn spendable_reason_str(reason: SpendableReason) -> &'static str {
    match reason {
        SpendableReason::RaidSupply => "raid_supply",
        SpendableReason::WeaponBridge => "weapon_bridge",
        SpendableReason::MoneyPacketMissing => "money_packet_missing",
        SpendableReason::UpperBound => "upper_bound",
        SpendableReason::FreeMoney => "free_money",
        SpendableReason::FundingGap => "funding_gap",
        SpendableReason::FundedRatio => "funded_ratio",
        SpendableReason::RatioBelowMoneyPrice => "ratio_below_money_price",
        SpendableReason::FiniteValue => "finite_value",
        SpendableReason::Side => "side",
    }
}

#[napi]
pub fn bot_eco_fund_significant(value: f64) -> f64 {
    significant(value)
}

#[napi]
pub fn bot_eco_fund_budget_for(
    packet: Vec<f64>,
    wallet: f64,
    escrow: f64,
    r: f64,
    root: u32,
) -> JsBudgetAllocation {
    let alloc = budget_for(&packet, wallet, escrow, r, root);
    JsBudgetAllocation {
        available: alloc.available,
        priority_reserve: alloc.priority_reserve,
    }
}

#[napi]
pub fn bot_eco_fund_packet_for(input: JsPacketForInput) -> Vec<f64> {
    let gap = input.gap.as_ref().map(PacketWish::from);
    let queue: Vec<PacketWish> = input.queue.iter().map(PacketWish::from).collect();
    packet_for(
        input.network_money_price,
        gap.as_ref(),
        &queue,
        input.hour_adena,
        input.reserve,
    )
}

#[napi]
pub fn bot_eco_fund_packet_after_purchase(
    packet: Vec<f64>,
    spent: f64,
    funding: JsSpendableOptions,
) -> Option<Vec<f64>> {
    let next = packet_after_purchase(&packet, spent, &SpendableOptions::from(&funding));
    let same = next.len() == packet.len()
        && next.iter().zip(packet.iter()).all(|(a, b)| {
            (a.is_nan() && b.is_nan()) || (*a == *b && a.is_sign_positive() == b.is_sign_positive())
        });
    if same {
        None
    } else {
        Some(next)
    }
}

fn to_spendable_input(input: &JsSpendableInput) -> SpendableInput<'_> {
    SpendableInput {
        adena: input.adena,
        escrow: input.escrow,
        clan_credit: input.clan_credit,
        operating_reserve: input.operating_reserve,
        money_packet: input.money_packet.as_deref(),
        raid_budget: input.raid_budget,
        options: SpendableOptions::from(&input.options),
    }
}

#[napi]
pub fn bot_eco_fund_spendable(input: JsSpendableInput) -> JsSpendableResult {
    let res = spendable_core(&to_spendable_input(&input));
    JsSpendableResult {
        available: res.available,
        reason: spendable_reason_str(res.reason).to_string(),
        priority_reserve: res.priority_reserve,
    }
}

#[napi]
pub fn bot_eco_fund_payable(input: JsSpendableInput, step_bids_amount: f64) -> JsPayableResult {
    let core_in = to_spendable_input(&input);
    let spend = spendable_core(&core_in);
    let pay = payable_from_spendable(&core_in, &spend, step_bids_amount);
    JsPayableResult {
        available: pay,
        spendable: spend.available,
        reason: spendable_reason_str(spend.reason).to_string(),
        priority_reserve: spend.priority_reserve,
    }
}

#[napi]
pub fn bot_eco_fund_own_bids(lines: Vec<JsBoardLine>) -> Vec<JsOwnBidEntry> {
    let mut core_lines = Vec::with_capacity(lines.len());
    for line in lines {
        if line.store_type != f64::from(StoreType::Buy as i32) || line.custody_policy == 1.0 {
            continue;
        }
        core_lines.push(BoardLine {
            self_id: line.self_id,
            store_type: StoreType::Buy as i32,
            custody_policy: 0,
            count: line.count,
            price: line.price,
        });
    }
    own_bids(&core_lines)
        .into_iter()
        .map(|(self_id, amount)| JsOwnBidEntry { self_id, amount })
        .collect()
}
