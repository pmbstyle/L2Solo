//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_economy_core::trade_intent_waiters`
//! (`NativeMarketBuyerWaiters`, `botEcoTrade*`, `NativeFirstPriceEngine`).
//! Zero global mutable state, zero `unsafe`, zero `.unwrap()` / `.expect()` / `panic!()`.

use std::collections::{HashMap, HashSet};

use l2_bot_economy_core::market_counters::{classify_item, CounterKey, CounterKind, Grade};
use l2_bot_economy_core::price_belief::PacketWish;
use l2_bot_economy_core::trade_intent_waiters::{
    decode_certificate, diff_record_offers, encode_certificate, eval_item_drop_yield,
    is_native_source, meeting_purchase, meeting_terms, merge_retained_projects, native_purchase,
    npc_owns_purchase, prepared_project, purchase_worth, root_key_f64, root_tuple, shot_recipe_cap,
    watch_rows, BuyerWant, CrystalRank, DropGroup, DropItem, EncodeCertificateInput,
    FirstPriceCatalog, FirstPriceDetails, FirstPriceEngine, FirstPriceItem, FirstPriceNpcReward,
    FirstPriceRates, FirstPriceRecipe, FirstPriceSource, FirstPriceSpot, HuntIncomeEntry,
    IntentQuote, IntentRow, MarketBuyerWaitersEngine, MeetingLineInput, MeetingOfferTerms,
    MeetingStateSlice, NetworkActivityLeaf, RecipeMaterial, RecordLineSnapshot, RecordSnapshot,
    RevisionStamp, RewardKind, ShotRecipeContext, ShotRecipeDemand, ShotRecipeInfo, SpotNpcEntry,
    SpotRoleStats, WakeCandidate, WishEntry, WishNetworkSnapshot, WishPlanNode, WishRequirement,
    ADENA_ITEM_ID, MAX_CRAFT_DEPTH,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;

#[inline]
fn try_i64(v: f64) -> Option<i64> {
    if v.is_finite() && v.fract() == 0.0 && v.abs() <= MAX_SAFE_INT_F64 {
        Some(v as i64)
    } else {
        None
    }
}

#[inline]
fn to_i64_checked(v: f64, name: &str) -> Result<i64> {
    try_i64(v).ok_or_else(|| Error::new(Status::InvalidArg, format!("{name} must be a safe integer")))
}

#[inline]
fn try_u64(v: f64) -> Option<u64> {
    if v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= MAX_SAFE_INT_F64 {
        Some(v as u64)
    } else {
        None
    }
}

#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    if (-0.5..0.0).contains(&x) {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

// ============================================================================
// Section A — NativeMarketBuyerWaiters (`MarketBuyerWaiters.js`)
// ============================================================================

#[napi(object)]
pub struct JsBuyerWant {
    pub item_id: u32,
    pub budget: f64,
}

#[napi(object)]
pub struct JsRegisterResult {
    pub registered: u32,
    pub capped: bool,
}

#[napi(object)]
pub struct JsWaitersSize {
    pub owners: u32,
    pub items: u32,
}

#[napi(object)]
pub struct JsRecordLineSnapshot {
    pub line_id: Option<f64>,
    pub store_type: i32,
    pub self_id: u32,
    pub owner_id: f64,
    pub town: Option<String>,
    pub enchant: i32,
    pub count: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsRecordSnapshot {
    pub owner_id: f64,
    pub store_type: i32,
    pub town: Option<String>,
    pub lines: Vec<JsRecordLineSnapshot>,
}

#[napi(object)]
pub struct JsPriceOffer {
    pub item_id: u32,
    pub price: f64,
}

#[napi(object)]
pub struct JsWakeCandidate {
    pub owner_id: f64,
    pub item_id: u32,
    pub price: f64,
    pub budget: f64,
    pub sequence: f64,
    pub owner_gen: f64,
}

fn line_to_core(l: &JsRecordLineSnapshot, fallback_line_id: i64) -> RecordLineSnapshot {
    RecordLineSnapshot {
        line_id: l.line_id.and_then(try_i64).unwrap_or(fallback_line_id),
        store_type: l.store_type,
        self_id: l.self_id,
        owner_id: try_i64(l.owner_id).unwrap_or(i64::MIN),
        town: l.town.clone(),
        enchant: l.enchant,
        count: l.count,
        price: l.price,
    }
}

/// Per-isolate indexed max-heap of buyer wants (`MarketBuyerWaiters.js`).
#[napi]
#[derive(Default)]
pub struct NativeMarketBuyerWaiters {
    inner: MarketBuyerWaitersEngine,
}

#[napi]
impl NativeMarketBuyerWaiters {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn size(&self) -> JsWaitersSize {
        let s = self.inner.size();
        JsWaitersSize {
            owners: u32::try_from(s.owners).unwrap_or(u32::MAX),
            items: u32::try_from(s.items).unwrap_or(u32::MAX),
        }
    }

    #[napi]
    pub fn contains_owner(&self, owner_id: f64) -> bool {
        try_i64(owner_id).is_some_and(|id| self.inner.contains_owner(id))
    }

    #[napi]
    pub fn owner_want_count(&self, owner_id: f64) -> u32 {
        try_i64(owner_id)
            .map(|id| u32::try_from(self.inner.owner_want_count(id)).unwrap_or(u32::MAX))
            .unwrap_or(0)
    }

    #[napi]
    pub fn unregister(&mut self, owner_id: f64) -> bool {
        try_i64(owner_id).is_some_and(|id| self.inner.unregister(id))
    }

    #[napi]
    pub fn register(&mut self, owner_id: f64, wants: Vec<JsBuyerWant>) -> Result<JsRegisterResult> {
        let oid = to_i64_checked(owner_id, "ownerId")?;
        let core_wants: Vec<BuyerWant> = wants
            .into_iter()
            .map(|w| BuyerWant {
                item_id: w.item_id,
                budget: w.budget,
            })
            .collect();
        let res = self.inner.register(oid, &core_wants);
        Ok(JsRegisterResult {
            registered: u32::try_from(res.registered).unwrap_or(u32::MAX),
            capped: res.capped,
        })
    }

    #[napi]
    pub fn diff_record_offers(
        &self,
        record: JsRecordSnapshot,
        previous: Vec<JsRecordLineSnapshot>,
    ) -> Vec<JsPriceOffer> {
        let prev_core: Vec<RecordLineSnapshot> = previous
            .iter()
            .filter_map(|l| {
                let lid = l.line_id.and_then(try_i64)?;
                Some(line_to_core(l, lid))
            })
            .collect();
        let rec_lines: Vec<RecordLineSnapshot> = record
            .lines
            .iter()
            .enumerate()
            .map(|(idx, l)| {
                // Distinct negative fallback prevents matching any valid line_id in `previous`.
                let sentinel = i64::MIN + (idx as i64).min(1_000_000);
                let mut snap = line_to_core(l, sentinel);
                if l.line_id.and_then(try_i64).is_none() {
                    snap.line_id = i64::MIN;
                }
                snap
            })
            .collect();
        let rec_core = RecordSnapshot {
            owner_id: try_i64(record.owner_id).unwrap_or(i64::MIN),
            store_type: record.store_type,
            town: record.town,
            lines: rec_lines,
        };
        diff_record_offers(&rec_core, &prev_core)
            .into_iter()
            .map(|o| JsPriceOffer {
                item_id: o.item_id,
                price: o.price,
            })
            .collect()
    }

    #[napi]
    pub fn pop_wakes_for_price(
        &mut self,
        item_id: u32,
        price: f64,
        exclude_owner_id: Option<f64>,
        limit: u32,
    ) -> Vec<JsWakeCandidate> {
        let exclude = exclude_owner_id.and_then(try_i64);
        self.inner
            .pop_wakes_for_price(item_id, price, exclude, limit as usize)
            .into_iter()
            .map(|c| JsWakeCandidate {
                owner_id: c.owner_id as f64,
                item_id: c.item_id,
                price: c.price,
                budget: c.budget,
                sequence: c.sequence as f64,
                owner_gen: c.owner_gen as f64,
            })
            .collect()
    }

    #[napi]
    pub fn restore_waiters(&mut self, candidates: Vec<JsWakeCandidate>) {
        let core_cands: Vec<WakeCandidate> = candidates
            .into_iter()
            .filter_map(|c| {
                Some(WakeCandidate {
                    owner_id: try_i64(c.owner_id)?,
                    item_id: c.item_id,
                    price: c.price,
                    budget: c.budget,
                    sequence: try_u64(c.sequence)?,
                    owner_gen: try_u64(c.owner_gen)?,
                })
            })
            .collect();
        self.inner.restore_waiters(&core_cands);
    }
}

// ============================================================================
// Section B — TradeIntent (`botEcoTrade*`)
// ============================================================================

#[napi(object)]
pub struct JsDecodedCertificate {
    pub item_id: f64,
    pub amount: f64,
    pub price: f64,
    pub key: String,
    pub recipe_id: f64,
    pub value_hours: f64,
    pub value_rate: f64,
}

#[napi(object)]
pub struct JsEncodeCertificateInput {
    pub item_id: f64,
    pub amount: f64,
    pub price: f64,
    pub key: String,
    pub recipe_id: f64,
    pub value_hours: f64,
    pub value_rate: f64,
}

#[napi(object)]
pub struct JsShotRecipeDemand {
    pub item_id: u32,
    pub recipe_id: u32,
    pub max_spend: f64,
    pub batches: f64,
    pub input_cash: f64,
}

#[napi(object)]
pub struct JsShotRecipeInfo {
    pub recipe_id: u32,
    pub recipe_item_id: u32,
    pub product_id: u32,
    pub product_count: f64,
}

#[napi(object)]
pub struct JsMeetingLineInput {
    pub payer: f64,
    pub certificate: Option<Vec<f64>>,
}

#[napi(object)]
pub struct JsMeetingTerms {
    pub r: f64,
    pub root: Option<u32>,
}

#[napi(object)]
pub struct JsIntentQuote {
    pub price: f64,
    pub town: String,
    pub amount: f64,
}

#[napi(object)]
pub struct JsIntentRow {
    pub item_id: u32,
    pub amount: f64,
    pub worth: f64,
    pub kind: Option<String>,
    pub key: String,
    pub recipe_id: f64,
    pub value_hours: f64,
    pub value_rate: f64,
    pub quote: Option<JsIntentQuote>,
    pub retained_project: Option<bool>,
    pub shot_recipe_investment: Option<bool>,
}

impl From<IntentRow> for JsIntentRow {
    fn from(r: IntentRow) -> Self {
        Self {
            item_id: r.item_id,
            amount: r.amount,
            worth: r.worth,
            kind: r.kind,
            key: r.key,
            recipe_id: r.recipe_id as f64,
            value_hours: r.value_hours,
            value_rate: r.value_rate,
            quote: r.quote.map(|q| JsIntentQuote {
                price: q.price as f64,
                town: q.town,
                amount: q.amount,
            }),
            retained_project: if r.retained_project { Some(true) } else { None },
            shot_recipe_investment: if r.shot_recipe_investment { Some(true) } else { None },
        }
    }
}

fn intent_row_to_core(r: JsIntentRow) -> IntentRow {
    IntentRow {
        item_id: r.item_id,
        amount: r.amount,
        worth: r.worth,
        kind: r.kind,
        key: r.key,
        recipe_id: try_u64(r.recipe_id).unwrap_or(0),
        value_hours: r.value_hours,
        value_rate: r.value_rate,
        quote: r.quote.and_then(|q| {
            Some(IntentQuote {
                price: try_u64(q.price)?,
                town: q.town,
                amount: q.amount,
            })
        }),
        retained_project: r.retained_project == Some(true),
        shot_recipe_investment: r.shot_recipe_investment == Some(true),
    }
}

#[napi(object)]
pub struct JsWishRequirement {
    pub key: String,
    pub amount: f64,
    pub plan_idx: Option<u32>,
}

#[napi(object)]
pub struct JsWishPlanNode {
    pub missing_amount: f64,
    pub kind: String,
    pub source_type: Option<String>,
    pub quoted: bool,
    pub executable: bool,
    pub unit_price: f64,
    pub available_units: f64,
    pub town: Option<String>,
    pub recipe_id: f64,
    pub key_inputs: Vec<String>,
    pub requirements: Vec<JsWishRequirement>,
    pub execution_idx: Option<u32>,
    pub intention_path_idx: Option<u32>,
}

#[napi(object)]
pub struct JsWishEntry {
    pub key: String,
    pub has_object_target: bool,
    pub object_item_id: Option<u32>,
    pub object_kind: Option<String>,
    pub object_amount: f64,
    pub value_hours: f64,
    pub ratio: f64,
    pub funded: bool,
    pub supported: bool,
    pub resolved: bool,
    pub price: f64,
    pub reserved: f64,
    pub plan_idx: Option<u32>,
}

#[napi(object)]
pub struct JsPacketWishInput {
    pub key: String,
    pub item_id: u32,
    pub supported: bool,
    pub resolved: bool,
    pub funded: bool,
    pub ratio: f64,
    pub price: f64,
    pub reserved: f64,
}

#[napi(object)]
pub struct JsNetworkActivityLeaf {
    pub kind: String,
    pub activity: String,
    pub source_type: Option<String>,
    pub quoted: bool,
    pub executable: bool,
    pub item_id: u32,
    pub town: Option<String>,
    pub amount: f64,
    pub unit_price: f64,
    pub available_units: f64,
    pub value_hours: f64,
    pub root_key: String,
}

#[napi(object)]
pub struct JsWishNetworkSnapshot {
    pub quantity_prepared: bool,
    pub money_price: f64,
    pub hour_adena: f64,
    pub queue: Vec<JsWishEntry>,
    pub gap: Option<JsPacketWishInput>,
    pub activity: Option<JsNetworkActivityLeaf>,
}

#[napi(object)]
pub struct JsWorthEntry {
    pub item_id: u32,
    pub worth: f64,
}

#[napi(object)]
pub struct JsShotRecipeContext {
    pub demand: JsShotRecipeDemand,
    pub recipe: JsShotRecipeInfo,
    pub adena: f64,
    pub escrow: f64,
    pub clan_credit: f64,
    pub survival_reserve: f64,
    pub raid_budget: Option<f64>,
}

#[napi(object)]
pub struct JsMeetingOfferTerms {
    pub self_id: u32,
    pub count: f64,
    pub price: f64,
    pub town: String,
    pub enchant: i32,
}

#[napi(object)]
pub struct JsMeetingStateSlice {
    pub wish_focus_first: Option<String>,
    pub money_packet: Option<Vec<f64>>,
}

#[napi(object)]
pub struct JsMeetingPurchaseResult {
    pub row: Option<JsIntentRow>,
    pub ordinary_idx: Option<u32>,
}

fn nodes_to_core(nodes: Vec<JsWishPlanNode>) -> Vec<WishPlanNode> {
    nodes
        .into_iter()
        .map(|n| WishPlanNode {
            missing_amount: n.missing_amount,
            kind: n.kind,
            source_type: n.source_type,
            quoted: n.quoted,
            executable: n.executable,
            unit_price: n.unit_price,
            available_units: n.available_units,
            town: n.town,
            recipe_id: try_u64(n.recipe_id).unwrap_or(0),
            key_inputs: n.key_inputs,
            requirements: n
                .requirements
                .into_iter()
                .map(|r| WishRequirement {
                    key: r.key,
                    amount: r.amount,
                    plan_idx: r.plan_idx.map(|i| i as usize),
                })
                .collect(),
            execution_idx: n.execution_idx.map(|i| i as usize),
            intention_path_idx: n.intention_path_idx.map(|i| i as usize),
        })
        .collect()
}

fn wish_to_core(w: JsWishEntry) -> WishEntry {
    WishEntry {
        key: w.key,
        has_object_target: w.has_object_target,
        object_item_id: w.object_item_id,
        object_kind: w.object_kind,
        object_amount: w.object_amount,
        value_hours: w.value_hours,
        ratio: w.ratio,
        funded: w.funded,
        supported: w.supported,
        resolved: w.resolved,
        price: w.price,
        reserved: w.reserved,
        plan_idx: w.plan_idx.map(|i| i as usize),
    }
}

fn network_to_core(n: JsWishNetworkSnapshot) -> WishNetworkSnapshot {
    WishNetworkSnapshot {
        quantity_prepared: n.quantity_prepared,
        money_price: n.money_price,
        hour_adena: n.hour_adena,
        queue: n.queue.into_iter().map(wish_to_core).collect(),
        gap: n.gap.map(|g| PacketWish {
            key: g.key,
            item_id: g.item_id,
            supported: g.supported,
            resolved: g.resolved,
            funded: g.funded,
            ratio: g.ratio,
            price: g.price,
            reserved: g.reserved,
        }),
        activity: n.activity.map(|a| NetworkActivityLeaf {
            kind: a.kind,
            activity: a.activity,
            source_type: a.source_type,
            quoted: a.quoted,
            executable: a.executable,
            item_id: a.item_id,
            town: a.town,
            amount: a.amount,
            unit_price: a.unit_price,
            available_units: a.available_units,
            value_hours: a.value_hours,
            root_key: a.root_key,
        }),
    }
}

fn worth_map(entries: Vec<JsWorthEntry>) -> HashMap<u32, f64> {
    let mut map = HashMap::with_capacity(entries.len());
    for e in entries {
        map.insert(e.item_id, e.worth);
    }
    map
}

#[napi]
pub fn bot_eco_trade_root_tuple(key: String) -> Result<Vec<f64>> {
    let tuple = root_tuple(&key).map_err(|e| Error::from_reason(e.as_str()))?;
    Ok(vec![tuple[0] as f64, tuple[1] as f64, tuple[2] as f64])
}

#[napi]
pub fn bot_eco_trade_root_key(kind: f64, a: f64, b: f64) -> Result<String> {
    root_key_f64(kind, a, b).map_err(|e| Error::from_reason(e.as_str()))
}

#[napi]
pub fn bot_eco_trade_decode(row: Vec<f64>) -> Result<JsDecodedCertificate> {
    let d = decode_certificate(&row).map_err(|e| Error::from_reason(e.as_str()))?;
    Ok(JsDecodedCertificate {
        item_id: d.item_id as f64,
        amount: d.amount as f64,
        price: d.price as f64,
        key: d.key,
        recipe_id: d.recipe_id as f64,
        value_hours: d.value_hours,
        value_rate: d.value_rate,
    })
}

#[napi]
pub fn bot_eco_trade_encode(row: JsEncodeCertificateInput) -> Result<Vec<f64>> {
    let tuple = encode_certificate(&EncodeCertificateInput {
        item_id: row.item_id,
        amount: row.amount,
        price: row.price,
        key: row.key,
        recipe_id: row.recipe_id,
        value_hours: row.value_hours,
        value_rate: row.value_rate,
    })
    .map_err(|e| Error::from_reason(e.as_str()))?;
    Ok(tuple.to_vec())
}

#[napi]
pub fn bot_eco_trade_is_native_source(source: String) -> bool {
    is_native_source(&source)
}

#[napi]
pub fn bot_eco_trade_npc_owns_purchase(
    intent_pending: bool,
    source_type: Option<String>,
    quoted: bool,
    executable: bool,
    watch_list_item_ids: Vec<u32>,
    self_id: u32,
) -> bool {
    let native_ok = native_purchase(source_type.as_deref(), quoted, executable);
    npc_owns_purchase(intent_pending, native_ok, &watch_list_item_ids, self_id)
}

#[napi]
pub fn bot_eco_trade_purchase_worth(
    intent_key: Option<String>,
    value_hours: f64,
    amount: f64,
    worth: f64,
    money_price_val: f64,
) -> f64 {
    purchase_worth(intent_key.as_deref(), value_hours, amount, worth, money_price_val)
}

#[napi]
pub fn bot_eco_trade_shot_recipe_cap(
    demand: Option<JsShotRecipeDemand>,
    recipe: Option<JsShotRecipeInfo>,
    self_id: u32,
    spendable: f64,
) -> f64 {
    let core_demand = demand.and_then(|d| {
        Some(ShotRecipeDemand {
            item_id: d.item_id,
            recipe_id: d.recipe_id,
            max_spend: d.max_spend,
            batches: try_u64(d.batches)?,
            input_cash: d.input_cash,
        })
    });
    let core_recipe = recipe.and_then(|r| {
        Some(ShotRecipeInfo {
            recipe_id: r.recipe_id,
            recipe_item_id: r.recipe_item_id,
            product_id: r.product_id,
            product_count: try_u64(r.product_count)?,
        })
    });
    shot_recipe_cap(core_demand.as_ref(), core_recipe.as_ref(), self_id, spendable)
}

#[napi]
pub fn bot_eco_trade_meeting_terms(
    lines: Vec<JsMeetingLineInput>,
    side: f64,
) -> Result<JsMeetingTerms> {
    let Some(side_id) = try_i64(side) else {
        return Ok(JsMeetingTerms {
            r: f64::INFINITY,
            root: None,
        });
    };
    let core_lines: Vec<MeetingLineInput> = lines
        .into_iter()
        .filter_map(|l| {
            let payer = try_i64(l.payer)?;
            Some(MeetingLineInput {
                payer,
                certificate: l.certificate,
            })
        })
        .collect();
    let res = meeting_terms(&core_lines, side_id).map_err(|e| Error::from_reason(e.as_str()))?;
    Ok(JsMeetingTerms {
        r: res.r,
        root: res.root,
    })
}

#[napi]
pub fn bot_eco_trade_watch_rows(
    queue: Vec<JsWishEntry>,
    nodes: Vec<JsWishPlanNode>,
    worth: Vec<JsWorthEntry>,
) -> Option<Vec<JsIntentRow>> {
    let core_queue: Vec<WishEntry> = queue.into_iter().map(wish_to_core).collect();
    let core_nodes = nodes_to_core(nodes);
    let core_worth = worth_map(worth);
    watch_rows(&core_queue, &core_nodes, &core_worth)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

#[napi]
pub fn bot_eco_trade_prepared_project(
    network: JsWishNetworkSnapshot,
    nodes: Vec<JsWishPlanNode>,
    worth: Vec<JsWorthEntry>,
    limit: u32,
    shot_recipe_ctx: Option<JsShotRecipeContext>,
) -> Option<Vec<JsIntentRow>> {
    let core_net = network_to_core(network);
    let core_nodes = nodes_to_core(nodes);
    let core_worth = worth_map(worth);
    let core_ctx = shot_recipe_ctx.and_then(|c| {
        Some(ShotRecipeContext {
            demand: ShotRecipeDemand {
                item_id: c.demand.item_id,
                recipe_id: c.demand.recipe_id,
                max_spend: c.demand.max_spend,
                batches: try_u64(c.demand.batches)?,
                input_cash: c.demand.input_cash,
            },
            recipe: ShotRecipeInfo {
                recipe_id: c.recipe.recipe_id,
                recipe_item_id: c.recipe.recipe_item_id,
                product_id: c.recipe.product_id,
                product_count: try_u64(c.recipe.product_count)?,
            },
            adena: c.adena,
            escrow: c.escrow,
            clan_credit: c.clan_credit,
            survival_reserve: c.survival_reserve,
            raid_budget: c.raid_budget,
        })
    });
    prepared_project(
        &core_net,
        &core_nodes,
        &core_worth,
        limit as usize,
        core_ctx.as_ref(),
    )
    .map(|rows| rows.into_iter().map(Into::into).collect())
}

#[napi]
pub fn bot_eco_trade_merge_retained_projects(
    regular: Vec<JsIntentRow>,
    retained: Vec<JsIntentRow>,
    limit: u32,
    money_price_val: f64,
) -> Vec<JsIntentRow> {
    let core_reg: Vec<IntentRow> = regular.into_iter().map(intent_row_to_core).collect();
    let core_ret: Vec<IntentRow> = retained.into_iter().map(intent_row_to_core).collect();
    merge_retained_projects(core_reg, &core_ret, limit as usize, money_price_val)
        .into_iter()
        .map(Into::into)
        .collect()
}

#[napi]
pub fn bot_eco_trade_meeting_purchase(
    network: JsWishNetworkSnapshot,
    nodes: Vec<JsWishPlanNode>,
    intents: Vec<JsIntentRow>,
    terms: JsMeetingOfferTerms,
    state: Option<JsMeetingStateSlice>,
) -> JsMeetingPurchaseResult {
    let core_net = network_to_core(network);
    let core_nodes = nodes_to_core(nodes);
    let core_intents: Vec<IntentRow> = intents.into_iter().map(intent_row_to_core).collect();
    let core_terms = MeetingOfferTerms {
        self_id: terms.self_id,
        count: terms.count,
        price: terms.price,
        town: terms.town,
        enchant: terms.enchant,
    };
    let core_state = state.map(|s| MeetingStateSlice {
        wish_focus_first: s.wish_focus_first,
        money_packet: s.money_packet,
    });

    let ord_idx = core_intents.iter().position(|row| {
        row.item_id == core_terms.self_id
            && row.amount >= core_terms.count
            && purchase_worth(
                Some(&row.key),
                row.value_hours,
                row.amount,
                row.worth,
                core_net.money_price,
            ) >= core_terms.price
    });

    let res = meeting_purchase(
        &core_net,
        &core_nodes,
        &core_intents,
        &core_terms,
        core_state.as_ref(),
    );

    let untouched_idx = match (ord_idx, &res) {
        (Some(idx), Some(out)) if out == &core_intents[idx] => {
            let valid_int_terms = try_u64(core_terms.count).is_some_and(|c| c > 0)
                && try_u64(core_terms.price).is_some_and(|p| p > 0);
            let leaf_overrode = valid_int_terms
                && core_net.activity.as_ref().is_some_and(|l| {
                    let native_q =
                        native_purchase(l.source_type.as_deref(), l.quoted, l.executable) && l.value_hours > 0.0;
                    l.kind == "buy"
                        && l.activity == "shopping"
                        && (l.source_type.as_deref() == Some("afk") || native_q)
                        && l.quoted
                        && l.executable
                        && l.item_id == core_terms.self_id
                        && l.town.as_deref() == Some(core_terms.town.as_str())
                        && core_terms.enchant == 0
                        && try_u64(l.amount).is_some_and(|a| a > 0)
                        && try_u64(l.unit_price).is_some_and(|p| p > 0)
                        && core_terms.count <= l.amount
                        && l.available_units >= core_terms.count
                        && core_terms.price <= l.unit_price
                        && core_net
                            .queue
                            .iter()
                            .any(|w| w.funded && w.key == l.root_key)
                });
            if leaf_overrode {
                None
            } else {
                u32::try_from(idx).ok()
            }
        }
        _ => None,
    };

    JsMeetingPurchaseResult {
        row: res.map(Into::into),
        ordinary_idx: untouched_idx,
    }
}

// ============================================================================
// Section C — NativeFirstPriceEngine (`FirstPrice.js`)
// ============================================================================

#[napi(object)]
pub struct JsRevisionStamp {
    pub sources_rev: f64,
    pub table_rev: f64,
    pub spots_rev: f64,
    pub npc_rev: f64,
    pub rates_rev: f64,
    pub consumables_rev: Option<f64>,
}

#[napi(object)]
pub struct JsFirstPriceRates {
    pub drop: f64,
    pub spoil: f64,
    pub adena: f64,
    pub epic_drop: f64,
    pub shop_multiplier: f64,
}

#[napi(object)]
pub struct JsFirstPriceItem {
    pub self_id: u32,
    pub base_price: f64,
    pub has_source: bool,
    pub has_slot: bool,
    pub kind: String,
    pub name: String,
    pub crystals: u32,
    pub crystal_rank: Option<String>,
}

#[napi(object)]
pub struct JsRecipeMaterial {
    pub self_id: u32,
    pub amount: f64,
}

#[napi(object)]
pub struct JsFirstPriceRecipe {
    pub recipe_id: u32,
    pub product_id: u32,
    pub product_count: u32,
    pub level: u32,
    pub mp_cost: f64,
    pub allowed: bool,
    pub materials: Vec<JsRecipeMaterial>,
}

#[napi(object)]
pub struct JsSpotNpcEntry {
    pub self_id: u32,
    pub name: String,
    pub count: f64,
}

#[napi(object)]
pub struct JsFirstPriceSpot {
    pub id: String,
    pub raid_boss: bool,
    pub avg_level: f64,
    pub npc_entries: Vec<JsSpotNpcEntry>,
}

#[napi(object)]
pub struct JsDropItem {
    pub self_id: u32,
    pub chance: f64,
    pub min: f64,
    pub max: f64,
}

#[napi(object)]
pub struct JsDropGroup {
    pub overall: f64,
    pub epic: bool,
    pub has_adena: bool,
    pub items: Vec<JsDropItem>,
}

#[napi(object)]
pub struct JsFirstPriceNpcReward {
    pub self_id: u32,
    pub name: String,
    pub npc_level: f64,
    pub protected_raid: bool,
    pub drops: Vec<JsDropGroup>,
    pub spoils: Vec<JsDropGroup>,
}

#[napi(object)]
pub struct JsNpcSellPrice {
    pub self_id: u32,
    pub price: f64,
}

#[napi(object)]
pub struct JsCrafterLevelEntry {
    pub craft_level: u32,
    pub char_level: u32,
}

#[napi(object)]
pub struct JsCrafterMpRateEntry {
    pub char_level: u32,
    pub mp_per_second: f64,
}

#[napi(object)]
pub struct JsFirstPriceCatalogInput {
    pub revisions: JsRevisionStamp,
    pub rates: JsFirstPriceRates,
    pub items: Vec<JsFirstPriceItem>,
    pub recipes: Vec<JsFirstPriceRecipe>,
    pub spots: Vec<JsFirstPriceSpot>,
    pub npc_rewards: Vec<JsFirstPriceNpcReward>,
    pub spot_roles: Vec<String>,
    pub npc_sell_prices: Vec<JsNpcSellPrice>,
    pub crafter_levels: Vec<JsCrafterLevelEntry>,
    pub crafter_mp_rates: Vec<JsCrafterMpRateEntry>,
}

#[napi(object)]
pub struct JsSpotRoleKillRow {
    pub spot_id: String,
    pub role: String,
    pub reference_level: u32,
    pub kills_per_hour: f64,
}

#[napi(object)]
pub struct JsHuntIncomeRow {
    pub level: u32,
    pub shot_key: u32,
    pub shots_cost: f64,
    pub potions_cost: f64,
    pub per_hour: f64,
    pub per_kill: f64,
}

#[napi(object)]
pub struct JsFirstPriceResult {
    pub price: f64,
    pub source: String,
    pub kills: Option<f64>,
    pub hours: Option<f64>,
    pub spot_id: Option<String>,
    pub npc_id: Option<u32>,
    pub kind: Option<String>,
    pub level: Option<u32>,
    pub materials: Option<f64>,
    pub labour: Option<f64>,
    pub crafter_level: Option<u32>,
    pub gear_id: Option<u32>,
}

#[napi(object)]
pub struct JsCachedPriceLookup {
    pub hit: bool,
    pub price: Option<f64>,
}

impl From<FirstPriceResultJsProxy> for JsFirstPriceResult {
    fn from(r: FirstPriceResultJsProxy) -> Self {
        r.0
    }
}

struct FirstPriceResultJsProxy(JsFirstPriceResult);

impl From<l2_bot_economy_core::trade_intent_waiters::FirstPriceResult> for FirstPriceResultJsProxy {
    fn from(res: l2_bot_economy_core::trade_intent_waiters::FirstPriceResult) -> Self {
        let source = match res.source {
            FirstPriceSource::Drop => "drop",
            FirstPriceSource::Craft => "craft",
            FirstPriceSource::Crystal => "crystal",
            FirstPriceSource::Npc => "npc",
            FirstPriceSource::Buyback => "buyback",
        }
        .to_string();
        let mut out = JsFirstPriceResult {
            price: res.price,
            source,
            kills: None,
            hours: None,
            spot_id: None,
            npc_id: None,
            kind: None,
            level: None,
            materials: None,
            labour: None,
            crafter_level: None,
            gear_id: None,
        };
        match res.details {
            FirstPriceDetails::Drop {
                kills,
                hours,
                spot_id,
                npc_id,
                kind,
                level,
            } => {
                out.kills = Some(kills);
                out.hours = Some(hours);
                out.spot_id = Some(spot_id);
                out.npc_id = Some(npc_id);
                out.kind = Some(
                    match kind {
                        RewardKind::Drop => "drop",
                        RewardKind::Spoil => "spoil",
                    }
                    .to_string(),
                );
                out.level = Some(level);
            }
            FirstPriceDetails::Craft {
                materials,
                labour,
                crafter_level,
            } => {
                out.materials = Some(materials);
                out.labour = Some(labour);
                out.crafter_level = Some(crafter_level);
            }
            FirstPriceDetails::Crystal { gear_id } => {
                out.gear_id = Some(gear_id);
            }
            FirstPriceDetails::Npc | FirstPriceDetails::Buyback => {}
        }
        Self(out)
    }
}

#[derive(Clone, Copy)]
struct SourceRec {
    spot_idx: usize,
    reward_idx: usize,
    kind: RewardKind,
    npc_level: f64,
}

fn map_drop_groups(groups: Vec<JsDropGroup>) -> Vec<DropGroup> {
    groups
        .into_iter()
        .map(|g| DropGroup {
            overall: g.overall,
            epic: g.epic,
            has_adena: g.has_adena,
            items: g
                .items
                .into_iter()
                .map(|i| DropItem {
                    self_id: i.self_id,
                    chance: i.chance,
                    min: i.min,
                    max: i.max,
                })
                .collect(),
        })
        .collect()
}

/// Per-isolate revision-keyed first-price valuation engine (`FirstPrice.js`).
#[napi]
#[derive(Default)]
pub struct NativeFirstPriceEngine {
    engine: FirstPriceEngine,
    catalog: FirstPriceCatalog,
    dirty: bool,
    synced_revs: Option<RevisionStamp>,
    source_records: HashMap<u32, Vec<SourceRec>>,
    crystal_to_gears: HashMap<u32, Vec<u32>>,
    index_rev: Option<(u64, u64)>,
    populated_spots: HashSet<String>,
    populated_table_rev: Option<u64>,
    cached_item_ids: HashSet<u32>,
    catalog_rev: u64,
}

impl NativeFirstPriceEngine {
    fn ensure_helper_index(&mut self) {
        let rev = (self.catalog.revisions.spots_rev, self.catalog.revisions.sources_rev);
        if self.index_rev == Some(rev) {
            return;
        }
        self.index_rev = Some(rev);
        self.source_records.clear();
        self.crystal_to_gears.clear();

        for &gear_id in &self.catalog.item_order {
            let Some(gear) = self.catalog.items.get(&gear_id) else {
                continue;
            };
            if !gear.has_source || gear.crystals == 0 {
                continue;
            }
            if let Some(rank) = gear.crystal_rank {
                self.crystal_to_gears
                    .entry(rank.crystal_id())
                    .or_default()
                    .push(gear_id);
            }
        }

        if self.catalog.spots.is_empty() {
            return;
        }

        let mut spot_by_npc: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut spot_by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (spot_idx, spot) in self.catalog.spots.iter().enumerate() {
            for entry in &spot.npc_entries {
                if entry.self_id != 0 {
                    let list = spot_by_npc.entry(entry.self_id).or_default();
                    if !list.contains(&spot_idx) {
                        list.push(spot_idx);
                    }
                }
                let norm = entry.name.trim().to_ascii_lowercase();
                if !norm.is_empty() {
                    let list = spot_by_name.entry(norm).or_default();
                    if !list.contains(&spot_idx) {
                        list.push(spot_idx);
                    }
                }
            }
        }

        for (reward_idx, reward) in self.catalog.npc_rewards.iter().enumerate() {
            let mut eligible_spots: Vec<usize> = Vec::new();
            if let Some(by_id) = spot_by_npc.get(&reward.self_id) {
                for &s in by_id {
                    if !eligible_spots.contains(&s) {
                        eligible_spots.push(s);
                    }
                }
            }
            let norm_name = reward.name.trim().to_ascii_lowercase();
            if !norm_name.is_empty() {
                if let Some(by_n) = spot_by_name.get(&norm_name) {
                    for &s in by_n {
                        if !eligible_spots.contains(&s) {
                            eligible_spots.push(s);
                        }
                    }
                }
            }
            if eligible_spots.is_empty() {
                continue;
            }

            let mut drop_items: Vec<u32> = Vec::new();
            let mut drop_seen: HashSet<u32> = HashSet::new();
            for group in &reward.drops {
                for it in &group.items {
                    if it.self_id != 0 && drop_seen.insert(it.self_id) {
                        drop_items.push(it.self_id);
                    }
                }
            }
            let mut spoil_items: Vec<u32> = Vec::new();
            let mut spoil_seen: HashSet<u32> = HashSet::new();
            for group in &reward.spoils {
                for it in &group.items {
                    if it.self_id != 0 && spoil_seen.insert(it.self_id) {
                        spoil_items.push(it.self_id);
                    }
                }
            }

            for spot_idx in eligible_spots {
                let Some(spot) = self.catalog.spots.get(spot_idx) else {
                    continue;
                };
                if reward.protected_raid != spot.raid_boss {
                    continue;
                }
                let npc_level = if reward.npc_level > 0.0 {
                    reward.npc_level
                } else if spot.avg_level > 0.0 {
                    spot.avg_level
                } else {
                    1.0
                };
                for &item_id in &drop_items {
                    self.source_records.entry(item_id).or_default().push(SourceRec {
                        spot_idx,
                        reward_idx,
                        kind: RewardKind::Drop,
                        npc_level,
                    });
                }
                for &item_id in &spoil_items {
                    self.source_records.entry(item_id).or_default().push(SourceRec {
                        spot_idx,
                        reward_idx,
                        kind: RewardKind::Spoil,
                        npc_level,
                    });
                }
            }
        }
    }

    fn collect_missing_spots(
        &self,
        id: u32,
        depth: usize,
        visiting: &mut HashSet<u32>,
        seen_spots: &mut HashSet<String>,
        out: &mut Vec<String>,
    ) {
        let Some(item) = self.catalog.items.get(&id) else {
            return;
        };
        if !item.has_source || id == ADENA_ITEM_ID || item.base_price <= 0.0 || item.base_price.is_nan() {
            return;
        }
        if let Some(recs) = self.source_records.get(&id) {
            for rec in recs {
                if let Some(spot) = self.catalog.spots.get(rec.spot_idx) {
                    if !spot.raid_boss
                        && !self.populated_spots.contains(&spot.id)
                        && seen_spots.insert(spot.id.clone())
                    {
                        out.push(spot.id.clone());
                    }
                }
            }
        }
        if depth < MAX_CRAFT_DEPTH && visiting.insert(id) {
            if let Some(rec) = self.catalog.recipes.get(&id).filter(|r| r.allowed) {
                for mat in &rec.materials {
                    let has_npc = self
                        .catalog
                        .npc_sell_prices
                        .get(&mat.self_id)
                        .is_some_and(|p| p.is_finite());
                    if !has_npc {
                        self.collect_missing_spots(mat.self_id, depth + 1, visiting, seen_spots, out);
                    }
                }
            }
            visiting.remove(&id);
        }
        if let Some(gears) = self.crystal_to_gears.get(&id) {
            for &gear_id in gears {
                if let Some(recs) = self.source_records.get(&gear_id) {
                    for rec in recs {
                        if let Some(spot) = self.catalog.spots.get(rec.spot_idx) {
                            if !spot.raid_boss
                                && !self.populated_spots.contains(&spot.id)
                                && seen_spots.insert(spot.id.clone())
                            {
                                out.push(spot.id.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    fn best_drop_level(&self, id: u32) -> Option<u32> {
        let recs = self.source_records.get(&id)?;
        let mut best_per_hour = 0.0_f64;
        let mut best_level: Option<u32> = None;

        for rec in recs {
            let spot = self.catalog.spots.get(rec.spot_idx)?;
            if spot.raid_boss || spot.npc_entries.is_empty() {
                continue;
            }
            let reward = self.catalog.npc_rewards.get(rec.reward_idx)?;
            let reward_name = reward.name.trim().to_ascii_lowercase();
            let mut total = 0.0;
            let mut matched = 0.0;
            for entry in &spot.npc_entries {
                let count = if entry.count.is_finite() && entry.count > 1.0 {
                    entry.count
                } else {
                    1.0
                };
                total += count;
                if entry.self_id == reward.self_id
                    || (!reward_name.is_empty() && entry.name.trim().to_ascii_lowercase() == reward_name)
                {
                    matched += count;
                }
            }
            let share = if total > 0.0 { matched / total } else { 0.0 };
            if share <= 0.0 || share.is_nan() {
                continue;
            }

            let mut kills = 0.0;
            let mut levels = 0.0;
            let mut count = 0usize;
            if rec.kind == RewardKind::Spoil {
                if let Some(stats) = self
                    .catalog
                    .spot_role_kills
                    .get(&(spot.id.clone(), "spoiler".to_string()))
                {
                    if stats.kills_per_hour > 0.0 {
                        kills += stats.kills_per_hour;
                        levels += f64::from(stats.reference_level);
                        count += 1;
                    }
                }
            } else {
                for role in &self.catalog.spot_roles {
                    if let Some(stats) = self
                        .catalog
                        .spot_role_kills
                        .get(&(spot.id.clone(), role.clone()))
                    {
                        if stats.kills_per_hour > 0.0 {
                            kills += stats.kills_per_hour;
                            levels += f64::from(stats.reference_level);
                            count += 1;
                        }
                    }
                }
            }
            if count == 0 {
                continue;
            }
            let avg_kills = kills / (count as f64);
            let killer_level = js_round(levels / (count as f64)).max(1.0) as u32;
            let expected_yield = eval_item_drop_yield(
                reward,
                id,
                rec.kind,
                rec.npc_level,
                f64::from(killer_level),
                self.catalog.rates,
            );
            let per_hour = avg_kills * share * expected_yield;
            if per_hour > best_per_hour {
                best_per_hour = per_hour;
                best_level = Some(killer_level);
            }
        }
        best_level
    }

    fn crafter_level_for(&self, craft_level: u32) -> Option<u32> {
        let start = craft_level.max(1);
        for wanted in start..=10 {
            if let Some(&lvl) = self.catalog.crafter_levels.get(&wanted) {
                return Some(lvl);
            }
        }
        None
    }

    fn collect_missing_levels(
        &self,
        id: u32,
        depth: usize,
        visiting: &mut HashSet<u32>,
        seen_levels: &mut HashSet<u32>,
        out: &mut Vec<u32>,
    ) {
        let Some(item) = self.catalog.items.get(&id) else {
            return;
        };
        if !item.has_source || id == ADENA_ITEM_ID || item.base_price <= 0.0 || item.base_price.is_nan() {
            return;
        }
        if let Some(lvl) = self.best_drop_level(id) {
            if !self.catalog.hunt_incomes.contains_key(&lvl) && seen_levels.insert(lvl) {
                out.push(lvl);
            }
            return;
        }
        if depth < MAX_CRAFT_DEPTH && visiting.insert(id) {
            if let Some(rec) = self.catalog.recipes.get(&id).filter(|r| r.allowed) {
                for mat in &rec.materials {
                    let has_npc = self
                        .catalog
                        .npc_sell_prices
                        .get(&mat.self_id)
                        .is_some_and(|p| p.is_finite());
                    if !has_npc {
                        self.collect_missing_levels(mat.self_id, depth + 1, visiting, seen_levels, out);
                    }
                }
                if let Some(clvl) = self.crafter_level_for(rec.level) {
                    if !self.catalog.hunt_incomes.contains_key(&clvl) && seen_levels.insert(clvl) {
                        out.push(clvl);
                    }
                }
            }
            visiting.remove(&id);
        }
        if let Some(gears) = self.crystal_to_gears.get(&id) {
            for &gear_id in gears {
                if let Some(lvl) = self.best_drop_level(gear_id) {
                    if !self.catalog.hunt_incomes.contains_key(&lvl) && seen_levels.insert(lvl) {
                        out.push(lvl);
                    }
                }
            }
        }
    }

    fn flush_catalog(&mut self) {
        if self.dirty {
            self.engine.set_catalog(self.catalog.clone());
            self.dirty = false;
        }
    }
}

#[napi]
impl NativeFirstPriceEngine {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    #[napi]
    pub fn reset_cache(&mut self) {
        self.engine.reset_cache();
        self.catalog.spot_role_kills.clear();
        self.catalog.hunt_incomes.clear();
        self.populated_spots.clear();
        self.populated_table_rev = None;
        self.cached_item_ids.clear();
        self.synced_revs = None;
        self.index_rev = None;
        self.catalog_rev += 1;
        self.catalog.revisions.catalog_rev = self.catalog_rev;
        self.dirty = true;
    }

    #[napi]
    pub fn sync_catalog(&mut self, input: JsFirstPriceCatalogInput) {
        self.catalog_rev += 1;
        let rev = RevisionStamp {
            sources_rev: try_u64(input.revisions.sources_rev).unwrap_or(0),
            table_rev: try_u64(input.revisions.table_rev).unwrap_or(0),
            spots_rev: try_u64(input.revisions.spots_rev).unwrap_or(0),
            npc_rev: try_u64(input.revisions.npc_rev).unwrap_or(0),
            rates_rev: try_u64(input.revisions.rates_rev).unwrap_or(0),
            consumables_rev: input.revisions.consumables_rev.and_then(try_u64).unwrap_or(0),
            catalog_rev: self.catalog_rev,
        };
        if self.synced_revs != Some(rev) {
            self.cached_item_ids.clear();
        }
        if self.populated_table_rev != Some(rev.table_rev) {
            self.populated_spots.clear();
            self.catalog.spot_role_kills.clear();
            self.catalog.hunt_incomes.clear();
            self.populated_table_rev = Some(rev.table_rev);
        } else if self.synced_revs.is_some_and(|prev| {
            prev.rates_rev != rev.rates_rev
                || prev.npc_rev != rev.npc_rev
                || prev.consumables_rev != rev.consumables_rev
        }) {
            self.catalog.hunt_incomes.clear();
        }

        let shot_none_key = CounterKey::new(CounterKind::Shot, Grade::None);
        let mut items = HashMap::with_capacity(input.items.len());
        let mut item_order = Vec::with_capacity(input.items.len());
        for it in input.items {
            let is_ng_shot = classify_item(
                it.has_slot,
                it.crystal_rank.as_deref(),
                &it.kind,
                &it.name,
                None,
                None,
            ) == shot_none_key;
            item_order.push(it.self_id);
            items.insert(
                it.self_id,
                FirstPriceItem {
                    self_id: it.self_id,
                    base_price: it.base_price,
                    has_source: it.has_source,
                    is_no_grade_shot: is_ng_shot,
                    crystals: it.crystals,
                    crystal_rank: it.crystal_rank.as_deref().and_then(CrystalRank::from_str_lossy),
                },
            );
        }

        let mut recipes = HashMap::with_capacity(input.recipes.len());
        for r in input.recipes {
            recipes.insert(
                r.product_id,
                FirstPriceRecipe {
                    recipe_id: r.recipe_id,
                    product_id: r.product_id,
                    product_count: r.product_count.max(1),
                    level: r.level,
                    mp_cost: r.mp_cost,
                    allowed: r.allowed,
                    materials: r
                        .materials
                        .into_iter()
                        .map(|m| RecipeMaterial {
                            self_id: m.self_id,
                            amount: m.amount,
                        })
                        .collect(),
                },
            );
        }

        let spots: Vec<FirstPriceSpot> = input
            .spots
            .into_iter()
            .map(|s| FirstPriceSpot {
                id: s.id,
                raid_boss: s.raid_boss,
                avg_level: s.avg_level,
                npc_entries: s
                    .npc_entries
                    .into_iter()
                    .map(|e| SpotNpcEntry {
                        self_id: e.self_id,
                        name: e.name,
                        count: e.count,
                    })
                    .collect(),
            })
            .collect();

        let npc_rewards: Vec<FirstPriceNpcReward> = input
            .npc_rewards
            .into_iter()
            .map(|rw| FirstPriceNpcReward {
                self_id: rw.self_id,
                name: rw.name,
                npc_level: rw.npc_level,
                protected_raid: rw.protected_raid,
                drops: map_drop_groups(rw.drops),
                spoils: map_drop_groups(rw.spoils),
            })
            .collect();

        let mut npc_sell_prices = HashMap::with_capacity(input.npc_sell_prices.len());
        for p in input.npc_sell_prices {
            npc_sell_prices.insert(p.self_id, p.price);
        }
        let mut crafter_levels = HashMap::with_capacity(input.crafter_levels.len());
        for c in input.crafter_levels {
            crafter_levels.insert(c.craft_level, c.char_level);
        }
        let mut crafter_mp_rates = HashMap::with_capacity(input.crafter_mp_rates.len());
        for m in input.crafter_mp_rates {
            crafter_mp_rates.insert(m.char_level, m.mp_per_second);
        }

        self.catalog.revisions = rev;
        self.catalog.rates = FirstPriceRates {
            drop: input.rates.drop,
            spoil: input.rates.spoil,
            adena: input.rates.adena,
            epic_drop: input.rates.epic_drop,
            shop_multiplier: input.rates.shop_multiplier,
        };
        self.catalog.items = items;
        self.catalog.item_order = item_order;
        self.catalog.recipes = recipes;
        self.catalog.spots = spots;
        self.catalog.npc_rewards = npc_rewards;
        self.catalog.spot_roles = input.spot_roles;
        self.catalog.npc_sell_prices = npc_sell_prices;
        self.catalog.crafter_levels = crafter_levels;
        self.catalog.crafter_mp_rates = crafter_mp_rates;

        self.synced_revs = Some(rev);
        self.index_rev = None;
        self.dirty = true;
    }

    #[napi]
    pub fn try_cached_first_price(&mut self, item_id: u32) -> JsCachedPriceLookup {
        if !self.dirty && self.cached_item_ids.contains(&item_id) {
            return JsCachedPriceLookup {
                hit: true,
                price: self.engine.cached_first_price(item_id),
            };
        }
        JsCachedPriceLookup {
            hit: false,
            price: None,
        }
    }

    #[napi]
    pub fn missing_spot_ids(&mut self, item_id: u32) -> Vec<String> {
        self.ensure_helper_index();
        let mut visiting = HashSet::new();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        self.collect_missing_spots(item_id, 0, &mut visiting, &mut seen, &mut out);
        out
    }

    #[napi]
    pub fn add_spot_kills(&mut self, spot_ids: Vec<String>, rows: Vec<JsSpotRoleKillRow>) {
        if spot_ids.is_empty() && rows.is_empty() {
            return;
        }
        for spot_id in spot_ids {
            self.populated_spots.insert(spot_id);
        }
        for r in rows {
            self.catalog.spot_role_kills.insert(
                (r.spot_id, r.role),
                SpotRoleStats {
                    reference_level: r.reference_level,
                    kills_per_hour: r.kills_per_hour,
                },
            );
        }
        self.catalog_rev += 1;
        self.catalog.revisions.catalog_rev = self.catalog_rev;
        self.cached_item_ids.clear();
        self.dirty = true;
    }

    #[napi]
    pub fn missing_income_levels(&mut self, item_id: u32) -> Vec<u32> {
        self.ensure_helper_index();
        let mut visiting = HashSet::new();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        self.collect_missing_levels(item_id, 0, &mut visiting, &mut seen, &mut out);
        out
    }

    #[napi]
    pub fn add_hunt_incomes(&mut self, rows: Vec<JsHuntIncomeRow>) {
        if rows.is_empty() {
            return;
        }
        for r in rows {
            self.catalog.hunt_incomes.insert(
                r.level,
                HuntIncomeEntry {
                    shot_key: u8::try_from(r.shot_key).unwrap_or(0),
                    shots_cost: r.shots_cost,
                    potions_cost: r.potions_cost,
                    per_hour: r.per_hour,
                    per_kill: r.per_kill,
                },
            );
        }
        self.catalog_rev += 1;
        self.catalog.revisions.catalog_rev = self.catalog_rev;
        self.cached_item_ids.clear();
        self.dirty = true;
    }

    #[napi]
    pub fn first_price(&mut self, item_id: u32) -> Option<JsFirstPriceResult> {
        self.flush_catalog();
        // Ensure `engine.drop_moved_inputs()` invalidates `engine.cache` before recursive material lookups.
        let _ = self.engine.cached_first_price(0);
        self.engine
            .first_price(item_id)
            .map(|r| FirstPriceResultJsProxy::from(r).into())
    }

    #[napi]
    pub fn cached_first_price(&mut self, item_id: u32) -> Option<f64> {
        self.flush_catalog();
        let price = self.engine.cached_first_price(item_id);
        self.cached_item_ids.insert(item_id);
        price
    }
}
