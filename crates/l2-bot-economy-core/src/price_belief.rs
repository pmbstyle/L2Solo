//! Pure-safe Rust port of L2Solo bot economy price beliefs, stats money-packet
//! codecs, and wallet priority-queue funding.
//!
//! Covers:
//! - Section A: `PriceBelief` (6-source log-normal belief mixture with deterministic
//!   LRU cache, `sigma`, `learn`, `line_observations`, `demand_value`, `prior`)
//! - Section C: `StatsPacket` (FNV-1a `root_id` and money packet codecs)
//! - Section D: `PurchaseFunding` (wallet priority-queue solver, `budget_for`,
//!   `packet_for`, `packet_after_purchase`, `spendable`, `payable`, `own_bids`)

use std::collections::HashMap;

// ============================================================================
// Shared JS-Parity Float Helpers
// ============================================================================

/// JS-compatible `Math.max(0, Number(value) || 0)`.
#[inline]
fn nonnegative(value: f64) -> f64 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else {
        value
    }
}

/// JS-compatible `Math.max(a, b)` propagating `NaN` and preserving `+0.0 > -0.0`.
#[inline]
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_positive() || b.is_sign_positive() {
            0.0
        } else {
            -0.0
        }
    } else if a > b {
        a
    } else {
        b
    }
}

/// JS-compatible `Math.min(a, b)` propagating `NaN` and preserving `-0.0 < +0.0`.
#[inline]
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() || b.is_sign_negative() {
            -0.0
        } else {
            0.0
        }
    } else if a < b {
        a
    } else {
        b
    }
}

/// JS-compatible `Object.is(a, b)` for `f64` values.
#[inline]
fn same_f64(a: f64, b: f64) -> bool {
    if a.is_nan() && b.is_nan() {
        true
    } else if a == 0.0 && b == 0.0 {
        a.is_sign_positive() == b.is_sign_positive()
    } else {
        a == b
    }
}

/// JS-compatible `Object.is` for `Option<f64>`.
#[inline]
fn same_opt_f64(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => same_f64(x, y),
        _ => false,
    }
}

/// JS-compatible `Math.round(x)`.
#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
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

#[inline]
fn clean_or_zero(value: f64) -> f64 {
    if value.is_nan() || value == 0.0 {
        0.0
    } else {
        value
    }
}

// ============================================================================
// Section A — PriceBelief
// ============================================================================

/// Maximum number of per-item mixtures retained in the LRU cache.
pub const MIXTURE_LIMIT: usize = 1024;
/// Base log-price uncertainty prior width (`S0`).
pub const S0: f64 = 0.6;
/// Maximum accumulated belief weight (`K_MAX`).
pub const K_MAX: f64 = 60.0;
/// Maximum passed-deal observation weight per tick (`PASSED_MAX`).
pub const PASSED_MAX: f64 = 10.0;
/// Maximum weight attributed to item deal history (`DEALS_WEIGHT_MAX`).
pub const DEALS_WEIGHT_MAX: f64 = 10.0;
/// Minimum personal market error floor (`PriceLearning.ERROR_FLOOR`).
pub const MARKET_ERROR_FLOOR: f64 = 0.03;
/// Trait-driven market error span (`PriceLearning.TRAIT_ERROR`).
pub const MARKET_TRAIT_ERROR: f64 = 0.17;
/// Economic learning half-life in own deals (`KnowledgeLearning.FIRST_ECONOMIC_HALF_LIFE`).
pub const MARKET_HALF_LIFE: f64 = 3.0;

/// Board listing store type (`SELL = 1`, `BUY = 3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum StoreType {
    /// Selling line (`BoardIndex.SELL = 1`).
    Sell = 1,
    /// Buying line (`BoardIndex.BUY = 3`).
    Buy = 3,
}

impl StoreType {
    /// Converts a raw integer store type (`1` or `3`) to [`StoreType`].
    pub fn from_raw(value: i32) -> Option<Self> {
        match value {
            1 => Some(Self::Sell),
            3 => Some(Self::Buy),
            _ => None,
        }
    }
}

/// Prepared derived-demand ceiling entry supplied by the owner's calculation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DerivedDemandInput {
    /// Whether the derived demand calculation succeeded.
    pub known: bool,
    /// Whether the derived demand path is supported (`supported !== false`).
    pub supported: bool,
    /// Derived demand ceiling value in Adena.
    pub value: f64,
    /// Optional owning character ID when prepared per-owner.
    pub owner_id: Option<f64>,
}

/// Evaluates whether a prepared derived-demand ceiling is valid for `character_id`.
pub fn demand_value(
    prepared: Option<DerivedDemandInput>,
    character_id: Option<f64>,
) -> Option<f64> {
    let d = prepared?;
    if !d.known || !d.supported || !d.value.is_finite() || d.value <= 0.0 {
        return None;
    }
    if let Some(owner_id) = d.owner_id {
        match character_id {
            Some(cid) if owner_id == cid => {}
            _ => return None,
        }
    }
    Some(d.value)
}

/// Raw inputs for the 6-source log-normal price mixture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceMixtureInputs {
    /// Median log deal price from item deal history, if any.
    pub deals_log_median: Option<f64>,
    /// Total observed deal count for the item.
    pub deals_count: f64,
    /// Best rival sell ask price (`0.0` or non-positive if absent).
    pub ask_price: f64,
    /// Best rival buy bid price (`0.0` or non-positive if absent).
    pub bid_price: f64,
    /// Reference first price (`None` or non-positive if absent).
    pub first_price: Option<f64>,
    /// Category counter market index (`None` if unindexed).
    pub counter_index: Option<f64>,
    /// Validated derived demand ceiling (`None` if unknown/unsupported).
    pub demand_value: Option<f64>,
}

/// Normalized mixture input signature used for `Object.is`-equivalent cache hit checks.
#[derive(Debug, Clone, Copy)]
pub struct NormalizedMixtureInputs {
    pub deals_log_median: Option<f64>,
    pub deals_weight: f64,
    pub ask_price: f64,
    pub bid_price: f64,
    pub first_price: Option<f64>,
    pub counter_index: Option<f64>,
    pub demand_value: Option<f64>,
}

impl NormalizedMixtureInputs {
    /// Normalizes raw [`PriceMixtureInputs`] to match JS `PriceBelief.prior` input tuple.
    pub fn from_raw(raw: PriceMixtureInputs) -> Self {
        Self {
            deals_log_median: raw.deals_log_median,
            deals_weight: js_min(DEALS_WEIGHT_MAX, raw.deals_count),
            ask_price: if raw.ask_price > 0.0 {
                raw.ask_price
            } else {
                0.0
            },
            bid_price: if raw.bid_price > 0.0 {
                raw.bid_price
            } else {
                0.0
            },
            first_price: raw.first_price,
            counter_index: raw.counter_index,
            demand_value: raw.demand_value,
        }
    }

    /// Returns `true` when all 7 fields match using JS `Object.is` semantics.
    pub fn matches(&self, other: &Self) -> bool {
        same_opt_f64(self.deals_log_median, other.deals_log_median)
            && same_f64(self.deals_weight, other.deals_weight)
            && same_f64(self.ask_price, other.ask_price)
            && same_f64(self.bid_price, other.bid_price)
            && same_opt_f64(self.first_price, other.first_price)
            && same_opt_f64(self.counter_index, other.counter_index)
            && same_opt_f64(self.demand_value, other.demand_value)
    }
}

impl PartialEq for NormalizedMixtureInputs {
    fn eq(&self, other: &Self) -> bool {
        self.matches(other)
    }
}

/// Cached 6-source log-normal price mixture for a single item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceMixture {
    /// Normalized source signature that produced this mixture.
    pub inputs: NormalizedMixtureInputs,
    /// Weighted log-price centre.
    pub mu: f64,
    /// Total observation weight.
    pub k: f64,
    /// Whether at least one valid source contributed to the mixture.
    pub known: bool,
}

/// Outcome of querying [`PriceBeliefCache::mixture`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MixtureLookup {
    /// Resulting mixture.
    pub mixture: PriceMixture,
    /// `true` if served from cache without recomputing; `false` if rebuilt.
    pub cache_hit: bool,
}

/// Computes the 6-source log-normal price mixture directly from raw inputs.
pub fn compute_mixture(raw: PriceMixtureInputs) -> PriceMixture {
    let inputs = NormalizedMixtureInputs::from_raw(raw);
    let mut weight = 0.0;
    let mut sum = 0.0;
    let mut count = 0usize;

    let mut push = |value: f64, w: f64| {
        weight += w;
        sum += value * w;
        count += 1;
    };

    if let Some(log_median) = inputs.deals_log_median {
        push(log_median, inputs.deals_weight);
    }
    if inputs.ask_price > 0.0 {
        push(inputs.ask_price.ln(), 1.0);
    }
    if inputs.bid_price > 0.0 {
        push(inputs.bid_price.ln(), 1.0);
    }
    if let (Some(first), Some(idx)) = (inputs.first_price, inputs.counter_index) {
        if first > 0.0 {
            push(first.ln() + idx, 0.5);
        }
    }
    if let Some(demand) = inputs.demand_value {
        if demand > 0.0 {
            push(demand.ln(), 0.3);
        }
    }
    if let Some(first) = inputs.first_price {
        if first > 0.0 {
            push(first.ln(), 0.3);
        }
    }

    PriceMixture {
        inputs,
        mu: sum / weight,
        k: weight,
        known: count > 0,
    }
}

#[derive(Debug, Clone, Copy)]
struct LruNode {
    self_id: u32,
    mixture: PriceMixture,
    prev: Option<usize>,
    next: Option<usize>,
}

/// Deterministic O(1) LRU cache for per-item [`PriceMixture`]s (`MIXTURE_LIMIT = 1024`).
#[derive(Debug, Clone)]
pub struct PriceBeliefCache {
    limit: usize,
    nodes: Vec<LruNode>,
    index: HashMap<u32, usize>,
    head: Option<usize>,
    tail: Option<usize>,
}

impl Default for PriceBeliefCache {
    fn default() -> Self {
        Self::new(MIXTURE_LIMIT)
    }
}

impl PriceBeliefCache {
    /// Creates an empty cache with the given capacity limit.
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            nodes: Vec::new(),
            index: HashMap::new(),
            head: None,
            tail: None,
        }
    }

    /// Returns the number of cached item mixtures.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Returns `true` when no mixtures are cached.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Returns the configured maximum capacity.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Returns `true` if `self_id` is currently in the cache.
    pub fn contains(&self, self_id: u32) -> bool {
        self.index.contains_key(&self_id)
    }

    /// Peeks at the cached mixture for `self_id` without altering LRU order.
    pub fn get_cached(&self, self_id: u32) -> Option<&PriceMixture> {
        self.index
            .get(&self_id)
            .and_then(|&slot| self.nodes.get(slot))
            .map(|node| &node.mixture)
    }

    /// Returns all cached item IDs in LRU-to-MRU order (oldest first).
    pub fn lru_order_ids(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.index.len());
        let mut cur = self.head;
        while let Some(idx) = cur {
            if let Some(node) = self.nodes.get(idx) {
                out.push(node.self_id);
                cur = node.next;
            } else {
                break;
            }
        }
        out
    }

    /// Clears all cached mixtures (`PriceBelief.resetCaches`).
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.index.clear();
        self.head = None;
        self.tail = None;
    }

    fn unlink(&mut self, idx: usize) {
        let (prev, next) = match self.nodes.get(idx) {
            Some(node) => (node.prev, node.next),
            None => return,
        };
        if let Some(p) = prev {
            if let Some(pn) = self.nodes.get_mut(p) {
                pn.next = next;
            }
        } else {
            self.head = next;
        }
        if let Some(n) = next {
            if let Some(nn) = self.nodes.get_mut(n) {
                nn.prev = prev;
            }
        } else {
            self.tail = prev;
        }
        if let Some(node) = self.nodes.get_mut(idx) {
            node.prev = None;
            node.next = None;
        }
    }

    fn push_tail(&mut self, idx: usize) {
        let old_tail = self.tail;
        if let Some(node) = self.nodes.get_mut(idx) {
            node.prev = old_tail;
            node.next = None;
        }
        if let Some(t) = old_tail {
            if let Some(tn) = self.nodes.get_mut(t) {
                tn.next = Some(idx);
            }
        } else {
            self.head = Some(idx);
        }
        self.tail = Some(idx);
    }

    /// Looks up or rebuilds the mixture for `self_id`, updating LRU recency.
    pub fn mixture(&mut self, self_id: u32, raw: PriceMixtureInputs) -> MixtureLookup {
        let normalized = NormalizedMixtureInputs::from_raw(raw);
        if self.limit == 0 {
            return MixtureLookup {
                mixture: compute_mixture(raw),
                cache_hit: false,
            };
        }

        if let Some(&idx) = self.index.get(&self_id) {
            if let Some(existing) = self.nodes.get(idx) {
                if existing.mixture.inputs.matches(&normalized) {
                    let mixture = existing.mixture;
                    self.unlink(idx);
                    self.push_tail(idx);
                    return MixtureLookup {
                        mixture,
                        cache_hit: true,
                    };
                }
            }
            let mixture = compute_mixture(raw);
            if let Some(node) = self.nodes.get_mut(idx) {
                node.mixture = mixture;
            }
            self.unlink(idx);
            self.push_tail(idx);
            return MixtureLookup {
                mixture,
                cache_hit: false,
            };
        }

        let mixture = compute_mixture(raw);
        if self.index.len() >= self.limit {
            if let Some(evict_idx) = self.head {
                if let Some(evicted_id) = self.nodes.get(evict_idx).map(|n| n.self_id) {
                    self.index.remove(&evicted_id);
                }
                self.unlink(evict_idx);
                if let Some(node) = self.nodes.get_mut(evict_idx) {
                    node.self_id = self_id;
                    node.mixture = mixture;
                }
                self.push_tail(evict_idx);
                self.index.insert(self_id, evict_idx);
                return MixtureLookup {
                    mixture,
                    cache_hit: false,
                };
            }
        }

        let new_idx = self.nodes.len();
        self.nodes.push(LruNode {
            self_id,
            mixture,
            prev: None,
            next: None,
        });
        self.push_tail(new_idx);
        self.index.insert(self_id, new_idx);
        MixtureLookup {
            mixture,
            cache_hit: false,
        }
    }

    /// Looks up or rebuilds the mixture for a JS numeric `self_id`.
    /// Out-of-`u32` IDs (negative, fractional, non-finite, or `> u32::MAX`)
    /// bypass the `u32`-keyed LRU cache so distinct IDs never collide via `>>> 0`.
    pub fn mixture_for_f64(&mut self, self_id: f64, raw: PriceMixtureInputs) -> MixtureLookup {
        if self_id.is_finite()
            && self_id >= 0.0
            && self_id <= f64::from(u32::MAX)
            && self_id.fract() == 0.0
        {
            self.mixture(self_id as u32, raw)
        } else {
            MixtureLookup {
                mixture: compute_mixture(raw),
                cache_hit: false,
            }
        }
    }

    /// Computes a bot's personal [`PriceBelief`] prior for `self_id`, caching its mixture.
    pub fn prior(&mut self, input: &PriceBeliefPriorInput) -> Option<PriceBelief> {
        let lookup = self.mixture(input.self_id, input.mixture_inputs);
        prior_from_mixture(
            input.self_id,
            &lookup.mixture,
            input.character_id,
            input.understanding,
            input.market_trades,
            input.knowledge_enabled,
        )
    }
}

/// Inputs for computing a bot's personal [`PriceBelief`] prior.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceBeliefPriorInput {
    /// Item ID.
    pub self_id: u32,
    /// Public mixture source inputs.
    pub mixture_inputs: PriceMixtureInputs,
    /// Bot character ID (`None` if absent).
    pub character_id: Option<i64>,
    /// Bot market understanding trait in `[0, 1]` (defaults to `0.3` if non-finite).
    pub understanding: f64,
    /// Bot's own completed deals on this item's counter.
    pub market_trades: f64,
    /// Whether knowledge errors are enabled.
    pub knowledge_enabled: bool,
}

/// Log-normal price belief for one `(bot, item)` pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceBelief {
    /// Item ID.
    pub self_id: u32,
    /// Log-space belief mean.
    pub mu: f64,
    /// Belief precision weight (`<= K_MAX`).
    pub k: f64,
    /// Signed fractional personal bias applied to the public mixture.
    pub bias: f64,
}

impl PriceBelief {
    /// Uncertainty width `S0 / sqrt(1 + K)` for this belief.
    #[inline]
    pub fn sigma(&self) -> f64 {
        sigma(self)
    }
}

/// Uncertainty width `S0 / sqrt(1 + belief.k)`.
#[inline]
pub fn sigma(belief: &PriceBelief) -> f64 {
    S0 / (1.0 + belief.k).sqrt()
}

/// Uncertainty width directly from precision weight `k`.
#[inline]
pub fn sigma_of_k(k: f64) -> f64 {
    S0 / (1.0 + k).sqrt()
}

/// Deterministic `TendencyRoll.roll(...parts)` using FNV-1a (UTF-16 code points) + Mulberry32.
pub fn tendency_roll(parts: &[Option<&str>]) -> f64 {
    const FNV_OFFSET: u32 = 2_166_136_261;
    const FNV_PRIME: u32 = 16_777_619;

    fn hash_text(mut h: u32, text: &str) -> u32 {
        let mut units = text.encode_utf16().peekable();
        while let Some(unit) = units.next() {
            h = (h ^ u32::from(unit)).wrapping_mul(FNV_PRIME);
            if (0xD800..=0xDBFF).contains(&unit) {
                if let Some(&next) = units.peek() {
                    if (0xDC00..=0xDFFF).contains(&next) {
                        let _ = units.next();
                    }
                }
            }
        }
        h
    }

    let mut h = FNV_OFFSET;
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            h = (h ^ 0x3A).wrapping_mul(FNV_PRIME);
        }
        if let Some(text) = part {
            h = hash_text(h, text);
        }
    }
    let seed = h.wrapping_add(0x6D2B_79F5);
    let mut t = (seed ^ (seed >> 15)).wrapping_mul(1 | seed);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
    f64::from(t ^ (t >> 14)) / 4_294_967_296.0
}

/// Market price error magnitude (`PriceLearning.errorOf`).
pub fn market_error_of(understanding: f64, own_counter_deals: f64) -> f64 {
    let understood = if understanding.is_finite() {
        js_max(0.0, js_min(1.0, understanding))
    } else {
        0.3
    };
    let base = MARKET_ERROR_FLOOR + MARKET_TRAIT_ERROR * (1.0 - understood);
    let experience = nonnegative(own_counter_deals);
    MARKET_ERROR_FLOOR
        + (base - MARKET_ERROR_FLOOR) * 0.5_f64.powf(experience / MARKET_HALF_LIFE)
}

/// Builds a personal [`PriceBelief`] from a public [`PriceMixture`].
pub fn prior_from_mixture(
    self_id: u32,
    mixture: &PriceMixture,
    character_id: Option<i64>,
    understanding: f64,
    market_trades: f64,
    knowledge_enabled: bool,
) -> Option<PriceBelief> {
    if !mixture.known {
        return None;
    }
    let experience = nonnegative(market_trades);
    let bias = if knowledge_enabled {
        let char_str = character_id.map(|id| id.to_string());
        let item_str = self_id.to_string();
        let r = tendency_roll(&[Some("n45e"), char_str.as_deref(), Some(item_str.as_str())]);
        (2.0 * r - 1.0) * market_error_of(understanding, experience)
    } else {
        0.0
    };
    Some(PriceBelief {
        self_id,
        mu: mixture.mu + bias.ln_1p(),
        k: mixture.k,
        bias,
    })
}

/// Builds a personal [`PriceBelief`] from a public [`PriceMixture`] and an explicit bias.
pub fn prior_with_bias(self_id: u32, mixture: &PriceMixture, bias: f64) -> Option<PriceBelief> {
    if !mixture.known {
        return None;
    }
    Some(PriceBelief {
        self_id,
        mu: mixture.mu + bias.ln_1p(),
        k: mixture.k,
        bias,
    })
}

/// Weighted log-space price observation `(value, weight)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeliefObservation {
    /// Log-price target value.
    pub value: f64,
    /// Positive observation weight.
    pub weight: f64,
}

/// Incorporates weighted log-price observations into `belief`, capping `k` at [`K_MAX`].
pub fn learn(belief: &mut PriceBelief, observations: &[BeliefObservation]) -> bool {
    let mut weight = 0.0;
    let mut sum = 0.0;
    for obs in observations {
        if !obs.weight.is_finite() || obs.weight <= 0.0 || !obs.value.is_finite() {
            continue;
        }
        weight += obs.weight;
        sum += obs.value * obs.weight;
    }
    if weight <= 0.0 || weight.is_nan() {
        return false;
    }
    belief.mu = (belief.k * belief.mu + sum) / (belief.k + weight);
    belief.k = js_min(K_MAX, belief.k + weight);
    true
}

/// Inputs for deriving fill and passed-deal observations for an open board line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineObservationInput {
    /// Store direction (`Sell` or `Buy`).
    pub store_type: StoreType,
    /// Current fill count on the line.
    pub fills: f64,
    /// Previously seen fill count (`pricing.seenFills`).
    pub seen_fills: f64,
    /// Previously seen counter deal total (`pricing.seenCounter`).
    pub seen_counter: f64,
    /// Line unit price (`pricing.price`).
    pub price: f64,
    /// Current counter deal total (`counter.deals`).
    pub counter_deals: f64,
    /// Whether this observation comes from an active town look (`ctx.visit`).
    pub visit: bool,
}

/// Extracts fill and passed-deal observations for an active board line (`PriceBelief.lineObservations`).
pub fn line_observations(
    input: &LineObservationInput,
    belief: &PriceBelief,
) -> Vec<BeliefObservation> {
    let fills = js_max(
        0.0,
        clean_or_zero(input.fills) - clean_or_zero(input.seen_fills),
    );
    let unanswered = if input.visit && input.store_type == StoreType::Buy && fills == 0.0 {
        1.0
    } else {
        0.0
    };
    let passed = js_min(
        PASSED_MAX,
        js_max(unanswered, input.counter_deals - input.seen_counter - fills),
    );
    let mut observations = Vec::new();
    if input.price > 0.0 {
        let direction = if input.store_type == StoreType::Buy {
            -1.0
        } else {
            1.0
        };
        let width = sigma(belief);
        let log_price = input.price.ln();
        let toward = log_price + direction * 0.5 * width;
        let away = log_price - direction * 0.5 * width;
        let at_least = if direction > 0.0 {
            js_max(belief.mu, toward)
        } else {
            js_min(belief.mu, toward)
        };
        let at_most = if direction > 0.0 {
            js_min(belief.mu, away)
        } else {
            js_max(belief.mu, away)
        };
        if fills > 0.0 {
            observations.push(BeliefObservation {
                value: at_least,
                weight: fills,
            });
        }
        if passed > 0.0 {
            observations.push(BeliefObservation {
                value: at_most,
                weight: passed,
            });
        }
    }
    observations
}

// ============================================================================
// Section C — StatsPacket
// ============================================================================

/// Money packet slot index: hourly Adena income.
pub const MONEY_HOUR: usize = 0;
/// Money packet slot index: marginal price of money (hours per Adena).
pub const MONEY_PRICE: usize = 1;
/// Money packet slot index: operating refill reserve.
pub const MONEY_RESERVE: usize = 2;
/// Money packet slot index: first unfunded wish cash gap.
pub const MONEY_GAP: usize = 3;
/// Money packet header length (`QUEUE = 4`).
pub const MONEY_QUEUE: usize = 4;
/// Stride of each funded queue row `(ratio, cumulative, itemId)`.
pub const MONEY_ROW_STRIDE: usize = 3;
/// Sentinel terminating a rooted money packet.
pub const MONEY_ROOTED: f64 = -1.0;
/// Maximum funded queue rows carried in a money packet (`StatsPacket.MONEY_ROWS`).
pub const MONEY_ROWS: usize = 8;

/// Exact 32-bit FNV-1a digest over UTF-16 code units (`Fnv1a.fnv1a32`).
pub fn fnv1a32(text: &str, seed: u32) -> u32 {
    let mut hash = seed;
    for unit in text.encode_utf16() {
        hash = (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193);
    }
    hash
}

/// Root identifier hash for a wish key (`StatsPacket.rootId`). Empty key maps to `0`.
pub fn root_id(key: &str) -> u32 {
    if key.is_empty() {
        0
    } else {
        fnv1a32(key, 0x811c_9dc5)
    }
}

/// Header fields of `stats.money`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoneyHeader {
    pub hour_adena: f64,
    pub money_price: f64,
    pub refill_reserve: f64,
    pub first_unfunded_price: f64,
}

/// One decoded row from `stats.money`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FundedRow {
    pub ratio: f64,
    pub cumulative: f64,
    pub item_id: u32,
    pub root_id: u32,
}

/// Encodes the 4-element `stats.money` header (`StatsPacket.money`).
pub fn encode_money_header(header: MoneyHeader) -> Vec<f64> {
    vec![
        header.hour_adena,
        header.money_price,
        header.refill_reserve,
        header.first_unfunded_price,
    ]
}

/// Returns `true` if `packet` carries at least the 4-slot money header.
#[inline]
pub fn has_money(packet: &[f64]) -> bool {
    packet.len() >= MONEY_QUEUE
}

/// Returns `true` when `packet` carries trailing root IDs (`ROOTED = -1`).
#[inline]
pub fn is_rooted(packet: &[f64]) -> bool {
    packet.len() > MONEY_QUEUE + 1 && packet.last().copied() == Some(MONEY_ROOTED)
}

/// Reads `hourAdena` from `stats.money`.
#[inline]
pub fn hour_adena(packet: &[f64]) -> Option<f64> {
    packet.get(MONEY_HOUR).copied()
}

/// Reads `moneyPrice` from `stats.money`.
#[inline]
pub fn money_price(packet: &[f64]) -> Option<f64> {
    packet.get(MONEY_PRICE).copied()
}

/// Reads `refillReserve` from `stats.money`.
#[inline]
pub fn refill_reserve(packet: &[f64]) -> Option<f64> {
    packet.get(MONEY_RESERVE).copied()
}

/// Reads `firstUnfundedPrice` from `stats.money`.
#[inline]
pub fn first_unfunded_price(packet: &[f64]) -> Option<f64> {
    packet.get(MONEY_GAP).copied()
}

/// Number of complete funded rows in `packet`, guarding against malformed/truncated packets.
pub fn funded_rows(packet: &[f64]) -> usize {
    if packet.len() < MONEY_QUEUE {
        return 0;
    }
    if is_rooted(packet) {
        let raw_count = packet[packet.len() - 2];
        if !raw_count.is_finite() || raw_count < 0.0 || raw_count.fract() != 0.0 {
            return 0;
        }
        let max_fit = (packet.len() - MONEY_QUEUE - 2) / (MONEY_ROW_STRIDE + 1);
        let count = raw_count as usize;
        if count <= max_fit {
            count
        } else {
            0
        }
    } else {
        (packet.len() - MONEY_QUEUE) / MONEY_ROW_STRIDE
    }
}

/// Reads row `row`'s `ratio` (`StatsPacket.fundedRatio`).
pub fn funded_ratio(packet: &[f64], row: usize) -> Option<f64> {
    if row >= funded_rows(packet) {
        return None;
    }
    packet.get(MONEY_QUEUE + MONEY_ROW_STRIDE * row).copied()
}

/// Reads row `row`'s `cumulative` cost (`StatsPacket.fundedCumulative`).
pub fn funded_cumulative(packet: &[f64], row: usize) -> Option<f64> {
    if row >= funded_rows(packet) {
        return None;
    }
    packet
        .get(MONEY_QUEUE + MONEY_ROW_STRIDE * row + 1)
        .copied()
}

/// Reads row `row`'s `itemId` (`StatsPacket.fundedItem`).
pub fn funded_item(packet: &[f64], row: usize) -> Option<f64> {
    if row >= funded_rows(packet) {
        return None;
    }
    packet
        .get(MONEY_QUEUE + MONEY_ROW_STRIDE * row + 2)
        .copied()
}

/// Reads row `row`'s `rootId`, returning `0` if unrooted, merged, or invalid.
pub fn funded_root(packet: &[f64], row: usize) -> u32 {
    if !is_rooted(packet) {
        return 0;
    }
    let count = funded_rows(packet);
    if row >= count {
        return 0;
    }
    let val = packet
        .get(MONEY_QUEUE + MONEY_ROW_STRIDE * count + row)
        .copied()
        .unwrap_or(0.0);
    if val.is_finite() && val >= 0.0 && val <= f64::from(u32::MAX) && val.fract() == 0.0 {
        val as u32
    } else {
        0
    }
}

/// Overwrites `row`'s cumulative field in-place (`StatsPacket.setFundedCumulative`).
pub fn set_funded_cumulative(packet: &mut [f64], row: usize, cumulative: f64) -> bool {
    if row >= funded_rows(packet) {
        return false;
    }
    let idx = MONEY_QUEUE + MONEY_ROW_STRIDE * row + 1;
    if let Some(slot) = packet.get_mut(idx) {
        *slot = cumulative;
        true
    } else {
        false
    }
}

/// Appends a funded wish row to `packet`, merging the tail once `rows` capacity is reached.
pub fn add_funded(
    packet: &mut Vec<f64>,
    ratio: f64,
    cumulative: f64,
    item_id: u32,
    rows: usize,
    root: Option<&str>,
) {
    if rows == 0 {
        return;
    }
    let count = funded_rows(packet);
    let mut ids = Vec::with_capacity(count + 1);
    for row in 0..count {
        ids.push(funded_root(packet, row));
    }
    packet.resize(MONEY_QUEUE + MONEY_ROW_STRIDE * count, 0.0);
    if count < rows {
        packet.push(ratio);
        packet.push(cumulative);
        packet.push(f64::from(item_id));
        ids.push(root.map_or(0, root_id));
    } else {
        let last = MONEY_QUEUE + MONEY_ROW_STRIDE * (rows - 1);
        packet[last] = ratio;
        packet[last + 1] = cumulative;
        packet[last + 2] = f64::from(item_id);
        ids[rows - 1] = 0;
    }
    if ids.iter().any(|&id| id != 0) {
        for &id in &ids {
            packet.push(f64::from(id));
        }
        packet.push(ids.len() as f64);
        packet.push(MONEY_ROOTED);
    }
}

/// Decodes a `stats.money` packet into its header and funded rows.
pub fn decode_money_packet(packet: &[f64]) -> Option<(MoneyHeader, Vec<FundedRow>)> {
    if !has_money(packet) {
        return None;
    }
    let header = MoneyHeader {
        hour_adena: packet[MONEY_HOUR],
        money_price: packet[MONEY_PRICE],
        refill_reserve: packet[MONEY_RESERVE],
        first_unfunded_price: packet[MONEY_GAP],
    };
    let count = funded_rows(packet);
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let raw_item = funded_item(packet, i).unwrap_or(0.0);
        let item_id = if raw_item.is_finite()
            && raw_item >= 0.0
            && raw_item <= f64::from(u32::MAX)
        {
            raw_item as u32
        } else {
            0
        };
        rows.push(FundedRow {
            ratio: funded_ratio(packet, i).unwrap_or(0.0),
            cumulative: funded_cumulative(packet, i).unwrap_or(0.0),
            item_id,
            root_id: funded_root(packet, i),
        });
    }
    Some((header, rows))
}

// ============================================================================
// Section D — PurchaseFunding
// ============================================================================

/// Maximum funded rows kept in a money packet (`PurchaseFunding.PACKET_ROWS`).
pub const PACKET_ROWS: usize = MONEY_ROWS;
/// Maximum board bid items named on a shop step (`PurchaseFunding.STEP_BIDS`).
pub const STEP_BIDS: usize = 8;

/// Upward 3-significant-digit rounding for funding value rates (`PurchaseFunding.significant`).
///
/// Rounds `value` upward to 3 significant decimal digits using its shortest
/// round-trip decimal representation (`{v:e}`), preserving `>= v`, monotonicity,
/// and strict idempotency (`significant(significant(x)) == significant(x)`) across
/// all finite magnitudes without IEEE-754 power-of-10 scaling drift.
pub fn significant(value: f64) -> f64 {
    let v = nonnegative(value);
    if v == 0.0 {
        return 0.0;
    }
    if !v.is_finite() {
        return f64::NAN;
    }
    let formatted = format!("{v:e}");
    let Some((mant_str, exp_str)) = formatted.split_once('e') else {
        return v;
    };
    let Ok(mut exp) = exp_str.parse::<i32>() else {
        return v;
    };

    let mut lead: u32 = 0;
    let mut lead_count: u8 = 0;
    let mut has_nonzero_tail = false;
    for b in mant_str.bytes() {
        if b == b'.' {
            continue;
        }
        if !b.is_ascii_digit() {
            return v;
        }
        let d = u32::from(b - b'0');
        if lead_count < 3 {
            lead = lead * 10 + d;
            lead_count += 1;
        } else if d != 0 {
            has_nonzero_tail = true;
            break;
        }
    }
    while lead_count < 3 {
        lead *= 10;
        lead_count += 1;
    }
    if has_nonzero_tail {
        lead += 1;
        if lead >= 1000 {
            lead = 100;
            exp += 1;
        }
    }
    format!("{lead}e{}", exp - 2).parse::<f64>().unwrap_or(v)
}

/// Physical Adena plus escrow held by active buy lines (`PurchaseFunding.budget`).
#[inline]
pub fn budget(adena: f64, escrow: f64) -> f64 {
    nonnegative(adena) + nonnegative(escrow)
}

/// Cash shortfall for a purchase plus reserve (`PurchaseFunding.shortfall`).
#[inline]
pub fn shortfall(adena: f64, price: f64, reserve: f64, escrow: f64) -> f64 {
    js_max(
        0.0,
        nonnegative(price) + nonnegative(reserve) - budget(adena, escrow),
    )
}

/// Cash surplus above purchase price and reserve (`PurchaseFunding.surplus`).
#[inline]
pub fn surplus(adena: f64, price: f64, reserve: f64) -> f64 {
    js_max(
        0.0,
        budget(adena, 0.0) - nonnegative(price) - nonnegative(reserve),
    )
}

/// Locates the funded packet row matching `(r, root)` (`PurchaseFunding.fundedRow`).
pub fn funded_row(packet: &[f64], r: f64, root: u32) -> Option<usize> {
    if !r.is_finite() || r <= 0.0 {
        return None;
    }
    let exact = r;
    let rank = significant(exact);
    let rows = funded_rows(packet);
    for row in 0..rows {
        let own = if root != 0 {
            funded_root(packet, row)
        } else {
            0
        };
        if own != 0 {
            if own == root {
                return Some(row);
            }
            continue;
        }
        if let Some(ratio) = funded_ratio(packet, row) {
            if ratio == exact || ratio == rank {
                return Some(row);
            }
        }
    }
    None
}

/// Returns the stored packet ratio for `(r, root)` if funded (`PurchaseFunding.fundedRank`).
pub fn funded_rank(packet: &[f64], r: f64, root: u32) -> Option<f64> {
    funded_row(packet, r, root).and_then(|row| funded_ratio(packet, row))
}

/// Output of [`budget_for`]: available cash and captured priority reserve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BudgetAllocation {
    pub available: f64,
    pub priority_reserve: f64,
}

/// Cash a spend at `(r, root)` may take after operating reserve and higher-priority rows (`PurchaseFunding.budgetFor`).
pub fn budget_for(
    packet: &[f64],
    wallet: f64,
    escrow: f64,
    r: f64,
    root: u32,
) -> BudgetAllocation {
    let is_inf = r == f64::INFINITY;
    let rows = if is_inf { 0 } else { funded_rows(packet) };
    let own = if is_inf {
        None
    } else {
        funded_row(packet, r, root)
    };
    let ahead = own.unwrap_or(rows);
    let prior = if ahead > 0 {
        funded_cumulative(packet, ahead - 1).unwrap_or(0.0)
    } else {
        0.0
    };
    let reserve = nonnegative(refill_reserve(packet).unwrap_or(0.0));
    let available = js_max(
        0.0,
        nonnegative(wallet) + nonnegative(escrow) - reserve - prior,
    );
    BudgetAllocation {
        available,
        priority_reserve: nonnegative(prior),
    }
}

/// Funding options controlling [`spendable_core`], [`payable_core`], and [`packet_after_purchase`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SpendableOptions {
    pub item_id: u32,
    pub r: Option<f64>,
    pub root: u32,
    pub value_hours: Option<f64>,
    pub survival_cost: f64,
    pub survival_share: Option<f64>,
    pub side: Option<f64>,
    pub free: bool,
    pub whole_wallet: bool,
    pub upper_bound: bool,
    pub quote_scale: Option<f64>,
    pub clan_part: Option<f64>,
}

/// Reduces funded cumulative reserves in `packet` after spending `spent` (`PurchaseFunding.packetAfterPurchase`).
pub fn packet_after_purchase(
    packet: &[f64],
    spent: f64,
    funding: &SpendableOptions,
) -> Vec<f64> {
    if !has_money(packet)
        || !spent.is_finite()
        || spent <= 0.0
        || funding.free
        || funding.side.is_some()
    {
        return packet.to_vec();
    }

    let rows = funded_rows(packet);
    let root = funding.root;
    let mut rate: Option<f64> = None;
    let mut item_row_idx: Option<usize> = None;

    match funding.r {
        Some(r_val) if r_val != f64::INFINITY => {
            if !r_val.is_finite() || r_val <= 0.0 {
                return packet.to_vec();
            }
            rate = Some(significant(r_val));
            if root != 0 {
                if let Some(own) = funded_row(packet, r_val, root) {
                    if funded_root(packet, own) == root {
                        item_row_idx = Some(own);
                        rate = None;
                    }
                }
            }
        }
        _ if funding.value_hours.is_none() && funding.item_id > 0 => {
            item_row_idx = item_row(packet, funding.item_id);
            if item_row_idx.is_none() {
                return packet.to_vec();
            }
        }
        _ => return packet.to_vec(),
    }

    let mut next = packet.to_vec();
    let mut previous = 0.0;
    let mut cumulative = 0.0;
    let mut remaining = spent;
    let mut changed = false;

    for row in 0..rows {
        let original = nonnegative(funded_cumulative(packet, row).unwrap_or(0.0));
        let mut contribution = js_max(0.0, original - previous);
        previous = original;
        let matches_row = item_row_idx == Some(row)
            || (rate.is_some()
                && funded_ratio(packet, row) == rate
                && !(root != 0 && funded_root(packet, row) != 0));
        if matches_row {
            let paid = js_min(remaining, contribution);
            contribution -= paid;
            remaining -= paid;
            if paid > 0.0 {
                changed = true;
            }
        }
        cumulative += contribution;
        set_funded_cumulative(&mut next, row, cumulative);
    }

    if changed {
        next
    } else {
        packet.to_vec()
    }
}

/// Converts a finite value in hours to its Adena worth at `moneyPrice` (`PurchaseFunding.worth`).
pub fn worth(packet: &[f64], value_hours: f64) -> f64 {
    match money_price(packet) {
        Some(price) if price > 0.0 => nonnegative(value_hours) / price,
        _ => f64::INFINITY,
    }
}

/// First row index in `packet` carrying `item_id` (`PurchaseFunding.itemRow`).
pub fn item_row(packet: &[f64], item_id: u32) -> Option<usize> {
    let target = f64::from(item_id);
    (0..funded_rows(packet)).find(|&row| funded_item(packet, row) == Some(target))
}

/// Funded ratio of `item_id`'s first row in `packet` (`PurchaseFunding.itemRate`).
pub fn item_rate(packet: &[f64], item_id: u32) -> Option<f64> {
    item_row(packet, item_id).and_then(|row| funded_ratio(packet, row))
}

/// Pending clan errand entry for [`clan_credit`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingClanErrand {
    pub is_clan: bool,
    pub clan_id: Option<i64>,
    pub self_id: u32,
    pub clan_part: f64,
}

/// Own clan errand identity excluded from held treasury credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnClanErrand {
    pub clan_id: Option<i64>,
    pub self_id: u32,
}

/// Treasury Adena reserved by pending clan errands other than `own` (`PurchaseFunding.clanCredit`).
pub fn clan_credit(errands: &[PendingClanErrand], own: Option<OwnClanErrand>) -> f64 {
    let mut held = 0.0;
    for errand in errands {
        if !errand.is_clan {
            continue;
        }
        if let Some(o) = own {
            let clan_match = o.clan_id.is_none() || errand.clan_id == o.clan_id;
            if clan_match && errand.self_id == o.self_id {
                continue;
            }
        }
        held += nonnegative(errand.clan_part);
    }
    held
}

/// Reason classification recorded by [`spendable_core`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpendableReason {
    RaidSupply,
    WeaponBridge,
    MoneyPacketMissing,
    UpperBound,
    FreeMoney,
    FundingGap,
    FundedRatio,
    RatioBelowMoneyPrice,
    FiniteValue,
    Side,
}

/// Full result of [`spendable_core`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpendableResult {
    pub available: f64,
    pub reason: SpendableReason,
    pub priority_reserve: Option<f64>,
}

/// Inputs for [`spendable_core`] and [`payable_core`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpendableInput<'a> {
    pub adena: f64,
    pub escrow: f64,
    pub clan_credit: f64,
    pub operating_reserve: f64,
    pub money_packet: Option<&'a [f64]>,
    pub raid_budget: Option<f64>,
    pub options: SpendableOptions,
}

/// Core wallet spendability solver (`PurchaseFunding.spendable`).
pub fn spendable_core(input: &SpendableInput<'_>) -> SpendableResult {
    if let Some(raid) = input.raid_budget {
        return SpendableResult {
            available: raid,
            reason: SpendableReason::RaidSupply,
            priority_reserve: None,
        };
    }

    let wallet = js_max(0.0, budget(input.adena, input.escrow) - input.clan_credit);
    let opts = input.options;
    let pkt = input.money_packet.filter(|p| has_money(p));

    let mut queue_budget = 0.0;
    let mut reason = SpendableReason::RatioBelowMoneyPrice;
    let mut priority_reserve: Option<f64> = None;

    match pkt {
        None => {
            if opts.whole_wallet {
                reason = SpendableReason::WeaponBridge;
                queue_budget = wallet;
            } else {
                reason = SpendableReason::MoneyPacketMissing;
                queue_budget = js_max(0.0, wallet - input.operating_reserve);
            }
        }
        Some(packet) => {
            if opts.whole_wallet {
                reason = SpendableReason::WeaponBridge;
                queue_budget = wallet;
            } else if opts.upper_bound {
                reason = SpendableReason::UpperBound;
                queue_budget = js_max(0.0, wallet - refill_reserve(packet).unwrap_or(0.0));
            } else if opts.free {
                let clan_part = js_min(wallet, nonnegative(opts.clan_part.unwrap_or(0.0)));
                let gap = first_unfunded_price(packet).unwrap_or(0.0);
                if gap == 0.0 {
                    reason = SpendableReason::FreeMoney;
                    let alloc = budget_for(packet, wallet - clan_part, 0.0, f64::NEG_INFINITY, 0);
                    priority_reserve = Some(alloc.priority_reserve);
                    queue_budget = clan_part + alloc.available;
                } else {
                    reason = SpendableReason::FundingGap;
                    queue_budget = clan_part;
                }
            } else {
                let mut r = opts.r.unwrap_or(0.0);
                let mut root = opts.root;
                if opts.item_id != 0 && opts.r.is_none() {
                    if let Some(row) = item_row(packet, opts.item_id) {
                        r = funded_ratio(packet, row).unwrap_or(0.0);
                        root = funded_root(packet, row);
                    }
                }
                let quoted = match opts.quote_scale {
                    Some(scale) if scale > 0.0 => r * scale,
                    _ => r,
                };
                if quoted >= money_price(packet).unwrap_or(f64::NAN) {
                    reason = SpendableReason::FundedRatio;
                    let alloc = budget_for(packet, wallet, 0.0, r, root);
                    priority_reserve = Some(alloc.priority_reserve);
                    queue_budget = alloc.available;
                }
            }

            if !opts.upper_bound && !opts.whole_wallet {
                if let Some(value_hours) = opts.value_hours {
                    reason = SpendableReason::FiniteValue;
                    let rank = opts
                        .r
                        .and_then(|rv| funded_rank(packet, rv, opts.root))
                        .unwrap_or(f64::NEG_INFINITY);
                    let alloc = budget_for(packet, wallet, 0.0, rank, opts.root);
                    priority_reserve = Some(alloc.priority_reserve);
                    queue_budget = js_min(worth(packet, value_hours), alloc.available);
                }

                if let Some(side) = opts.side {
                    reason = SpendableReason::Side;
                    if side >= money_price(packet).unwrap_or(f64::NAN) {
                        let alloc = budget_for(packet, wallet, 0.0, f64::NEG_INFINITY, 0);
                        priority_reserve = Some(alloc.priority_reserve);
                        queue_budget = alloc.available;
                    } else {
                        queue_budget = 0.0;
                    }
                }
            }
        }
    }

    let survival_cost = nonnegative(opts.survival_cost);
    let survival_share = js_min(
        survival_cost,
        nonnegative(opts.survival_share.unwrap_or(opts.survival_cost)),
    );
    let available = js_min(
        wallet,
        js_max(queue_budget + js_min(wallet, survival_share), survival_cost),
    );
    SpendableResult {
        available,
        reason,
        priority_reserve,
    }
}

/// Core immediate cash payable now from bag plus reclaimed `step_bids` given a precomputed `spend` result.
pub fn payable_from_spendable(
    input: &SpendableInput<'_>,
    spend: &SpendableResult,
    step_bids_amount: f64,
) -> f64 {
    let bag = js_max(
        0.0,
        budget(input.adena, 0.0) + nonnegative(step_bids_amount) - input.clan_credit,
    );
    js_min(bag, spend.available)
}

/// Core immediate cash payable now from bag plus reclaimed `step_bids` (`PurchaseFunding.payable`).
pub fn payable_core(input: &SpendableInput<'_>, step_bids_amount: f64) -> f64 {
    let spend = spendable_core(input);
    payable_from_spendable(input, &spend, step_bids_amount)
}

/// Board line entry used by [`own_bids`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardLine {
    pub self_id: u32,
    pub store_type: i32,
    pub custody_policy: i32,
    pub count: f64,
    pub price: f64,
}

/// Totals backed BUY-line escrow per item ID (`PurchaseFunding.ownBids`).
pub fn own_bids(lines: &[BoardLine]) -> HashMap<u32, f64> {
    let mut held = HashMap::new();
    for line in lines {
        if line.store_type != StoreType::Buy as i32 || line.custody_policy == 1 {
            continue;
        }
        let amount = nonnegative(line.count) * nonnegative(line.price);
        *held.entry(line.self_id).or_insert(0.0) += amount;
    }
    held
}

/// Sums held bid escrow across `items` (`PurchaseFunding.bidMoney`).
pub fn bid_money(own: &HashMap<u32, f64>, items: &[u32]) -> f64 {
    let mut money = 0.0;
    for id in items {
        money += own.get(id).copied().unwrap_or(0.0);
    }
    money
}

/// Sums held bid escrow across at most [`STEP_BIDS`] named step bids (`PurchaseFunding.stepBids`).
pub fn step_bids(own: &HashMap<u32, f64>, bids: &[u32]) -> f64 {
    if own.is_empty() || bids.is_empty() {
        return 0.0;
    }
    let len = bids.len().min(STEP_BIDS);
    bid_money(own, &bids[..len])
}

/// Ratio multiplier lowering a wish's value per Adena when `quote` exceeds `estimate` (`PurchaseFunding.quoteScale`).
#[inline]
pub fn quote_scale(estimate: f64, quote: f64) -> f64 {
    if estimate > 0.0 && quote > 0.0 {
        estimate / quote
    } else {
        1.0
    }
}

/// Builds funding options for a stock restock (`PurchaseFunding.stockTerms`).
pub fn stock_terms(
    wish_ratio: Option<f64>,
    wish_key: Option<&str>,
    item_id: u32,
    survival_cost: f64,
    survival_share: Option<f64>,
) -> SpendableOptions {
    let share = survival_share.unwrap_or(survival_cost);
    SpendableOptions {
        item_id,
        r: wish_ratio.map(significant),
        root: wish_key.map_or(0, root_id),
        survival_cost,
        survival_share: if share != survival_cost {
            Some(share)
        } else {
            None
        },
        ..SpendableOptions::default()
    }
}

/// Sanitizes funding options (`PurchaseFunding.nativeTerms`).
pub fn native_terms(options: &SpendableOptions, item_id: u32) -> SpendableOptions {
    SpendableOptions {
        item_id,
        r: options
            .r
            .filter(|v| v.is_finite() || *v == f64::INFINITY),
        root: options.root,
        value_hours: options
            .value_hours
            .filter(|v| v.is_finite())
            .map(nonnegative),
        survival_cost: if options.survival_cost.is_finite() {
            nonnegative(options.survival_cost)
        } else {
            0.0
        },
        survival_share: options
            .survival_share
            .filter(|v| v.is_finite())
            .map(nonnegative),
        side: options.side.filter(|v| v.is_finite()).map(nonnegative),
        free: options.free,
        whole_wallet: options.whole_wallet,
        upper_bound: options.upper_bound,
        quote_scale: options
            .quote_scale
            .filter(|v| v.is_finite() && *v > 0.0),
        clan_part: options
            .clan_part
            .filter(|v| v.is_finite() && *v >= 0.0),
    }
}

/// Priority funding options for a player companion errand (`PurchaseFunding.companionTerms`).
#[inline]
pub fn companion_terms(item_id: u32) -> SpendableOptions {
    SpendableOptions {
        item_id,
        r: Some(f64::INFINITY),
        ..SpendableOptions::default()
    }
}

/// Returns a funded root's rounded queue ratio, else `0.0` (`PurchaseFunding.rootRatio`).
#[inline]
pub fn root_ratio(funded: bool, ratio: f64) -> f64 {
    if funded && ratio > 0.0 {
        significant(ratio)
    } else {
        0.0
    }
}

/// Resolves a leaf's queue ratio from its own `r` or its funded root (`PurchaseFunding.leafRatio`).
#[inline]
pub fn leaf_ratio(leaf_r: Option<f64>, funded: bool, wish_ratio: f64) -> f64 {
    match leaf_r {
        Some(r) if r > 0.0 => r,
        _ => root_ratio(funded, wish_ratio),
    }
}

/// Builds funding options for a buy goal (`PurchaseFunding.goalTerms`).
pub fn goal_terms(
    weapon_bridge: bool,
    value_rate: Option<f64>,
    wish_key: Option<&str>,
    item_id: u32,
) -> SpendableOptions {
    if weapon_bridge {
        return SpendableOptions {
            item_id,
            whole_wallet: true,
            ..SpendableOptions::default()
        };
    }
    match value_rate {
        None => SpendableOptions {
            item_id,
            ..SpendableOptions::default()
        },
        Some(rate) => SpendableOptions {
            r: Some(rate),
            root: wish_key.map_or(0, root_id),
            ..SpendableOptions::default()
        },
    }
}

/// Builds funding options for a trade intent (`PurchaseFunding.intentTerms`).
#[inline]
pub fn intent_terms(value_rate: f64, key: &str) -> SpendableOptions {
    SpendableOptions {
        r: Some(value_rate),
        root: root_id(key),
        ..SpendableOptions::default()
    }
}

/// Slice of funded wishes that own a dedicated `itemId` row in `packet_for` (`PurchaseFunding.packetRowWishes`).
#[inline]
pub fn packet_row_wishes<T>(funded: &[T]) -> &[T] {
    if funded.len() <= PACKET_ROWS {
        funded
    } else {
        &funded[..PACKET_ROWS - 1]
    }
}

/// Wish queue entry consumed by [`packet_for`].
#[derive(Debug, Clone, PartialEq)]
pub struct PacketWish {
    pub key: String,
    pub item_id: u32,
    pub supported: bool,
    pub resolved: bool,
    pub funded: bool,
    pub ratio: f64,
    pub price: f64,
    pub reserved: f64,
}

impl PacketWish {
    /// Whether this wish can hold queue money (`WishNetwork.fundable`).
    #[inline]
    pub fn fundable(&self) -> bool {
        self.supported && self.resolved
    }

    /// Net queue cash charge after survival reserve (`WishNetwork.cashCharge`).
    #[inline]
    pub fn cash_charge(&self) -> f64 {
        js_max(0.0, nonnegative(self.price) - nonnegative(self.reserved))
    }
}

/// Encodes the full `stats.money` packet from a prioritized wish queue (`PurchaseFunding.packetFor`).
pub fn packet_for(
    network_money_price: f64,
    gap: Option<&PacketWish>,
    queue: &[PacketWish],
    hour_adena_val: f64,
    reserve: f64,
) -> Vec<f64> {
    // Preserve the JS PurchaseFunding packet for callers supplying its
    // original prefix. The native allocator also supports parked entries.
    packet_from_rows(
        network_money_price, gap,
        queue.iter().take_while(|w| !w.fundable() || w.funded),
        hour_adena_val, reserve,
    )
}

pub(crate) fn packet_from_rows<'a>(
    network_money_price: f64,
    gap: Option<&PacketWish>,
    queue: impl Iterator<Item = &'a PacketWish>,
    hour_adena_val: f64,
    reserve: f64,
) -> Vec<f64> {
    let mut packet = encode_money_header(MoneyHeader {
        hour_adena: js_round(hour_adena_val),
        money_price: significant(network_money_price),
        refill_reserve: js_round(reserve),
        first_unfunded_price: js_round(gap.map_or(0.0, PacketWish::cash_charge)),
    });
    let mut cumulative = 0.0;
    let mut count = 0usize;
    for wish in queue {
        if !wish.fundable() || !wish.funded {
            continue;
        }
        cumulative += wish.cash_charge();
        count += 1;
        let row_item = if count <= PACKET_ROWS { wish.item_id } else { 0 };
        let key_opt = if wish.key.is_empty() {
            None
        } else {
            Some(wish.key.as_str())
        };
        add_funded(
            &mut packet,
            significant(wish.ratio),
            js_round(cumulative),
            row_item,
            PACKET_ROWS,
            key_opt,
        );
    }
    packet
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64, tol: f64) {
        assert!(
            (a - b).abs() <= tol,
            "expected {a} ≈ {b} (diff {}, tol {tol})",
            (a - b).abs()
        );
    }

    // ------------------------------------------------------------------------
    // Section A: PriceBelief tests
    // ------------------------------------------------------------------------

    #[test]
    fn price_belief_mixture_combines_all_six_sources() {
        let inputs = PriceMixtureInputs {
            deals_log_median: Some(100.0_f64.ln()),
            deals_count: 15.0, // capped at 10.0
            ask_price: 120.0,
            bid_price: 90.0,
            first_price: Some(110.0),
            counter_index: Some(0.1),
            demand_value: Some(95.0),
        };
        let m = compute_mixture(inputs);
        assert!(m.known);
        // Weights: 10 + 1 + 1 + 0.5 + 0.3 + 0.3 = 13.1
        approx_eq(m.k, 13.1, 1e-12);
        let expected_sum = 10.0 * 100.0_f64.ln()
            + 120.0_f64.ln()
            + 90.0_f64.ln()
            + 0.5 * (110.0_f64.ln() + 0.1)
            + 0.3 * 95.0_f64.ln()
            + 0.3 * 110.0_f64.ln();
        approx_eq(m.mu, expected_sum / 13.1, 1e-12);
    }

    #[test]
    fn price_belief_mixture_unknown_when_no_sources() {
        let m = compute_mixture(PriceMixtureInputs {
            deals_log_median: None,
            deals_count: 0.0,
            ask_price: 0.0,
            bid_price: -5.0,
            first_price: None,
            counter_index: Some(0.2),
            demand_value: Some(0.0),
        });
        assert!(!m.known);
        assert_eq!(m.k, 0.0);
        assert!(m.mu.is_nan());
    }

    #[test]
    fn price_belief_lru_eviction_at_1024_and_recency_refresh() {
        let mut cache = PriceBeliefCache::default();
        assert_eq!(cache.limit(), MIXTURE_LIMIT);

        let mk = |price: f64| PriceMixtureInputs {
            deals_log_median: None,
            deals_count: 0.0,
            ask_price: price,
            bid_price: 0.0,
            first_price: None,
            counter_index: None,
            demand_value: None,
        };

        for id in 1..=1024_u32 {
            let res = cache.mixture(id, mk(100.0 + f64::from(id)));
            assert!(!res.cache_hit);
        }
        assert_eq!(cache.len(), 1024);

        // Touch id=1 with identical inputs -> cache hit, moves id=1 to MRU tail.
        let hit = cache.mixture(1, mk(101.0));
        assert!(hit.cache_hit);
        assert_eq!(cache.lru_order_ids().first().copied(), Some(2));
        assert_eq!(cache.lru_order_ids().last().copied(), Some(1));

        // Insert id=1025 -> evicts id=2 (the LRU head), keeps id=1!
        let ins = cache.mixture(1025, mk(2000.0));
        assert!(!ins.cache_hit);
        assert_eq!(cache.len(), 1024);
        assert!(!cache.contains(2));
        assert!(cache.contains(1));
        assert!(cache.contains(1025));

        // Changed inputs on id=1 -> cache miss and rebuild.
        let miss = cache.mixture(1, mk(999.0));
        assert!(!miss.cache_hit);
        approx_eq(miss.mixture.mu, 999.0_f64.ln(), 1e-12);

        cache.clear();
        assert!(cache.is_empty());
        assert!(!cache.contains(1));
    }

    #[test]
    fn price_belief_sigma_learn_demand_value_and_line_observations() {
        let mut belief = PriceBelief {
            self_id: 57,
            mu: 100.0_f64.ln(),
            k: 3.0,
            bias: 0.0,
        };
        approx_eq(sigma(&belief), S0 / 2.0, 1e-12);

        // Invalid observations are ignored; valid ones update mu and cap k at K_MAX.
        assert!(!learn(
            &mut belief,
            &[
                BeliefObservation {
                    value: f64::NAN,
                    weight: 2.0
                },
                BeliefObservation {
                    value: 5.0,
                    weight: 0.0
                },
            ]
        ));
        assert!(learn(
            &mut belief,
            &[BeliefObservation {
                value: 200.0_f64.ln(),
                weight: 100.0
            }]
        ));
        assert_eq!(belief.k, K_MAX);

        // demand_value validation
        let valid_demand = DerivedDemandInput {
            known: true,
            supported: true,
            value: 500.0,
            owner_id: Some(42.0),
        };
        assert_eq!(demand_value(Some(valid_demand), Some(42.0)), Some(500.0));
        assert_eq!(demand_value(Some(valid_demand), Some(99.0)), None);
        assert_eq!(demand_value(Some(valid_demand), None), None);
        assert_eq!(
            demand_value(
                Some(DerivedDemandInput {
                    owner_id: Some(1.5),
                    ..valid_demand
                }),
                Some(1.7)
            ),
            None
        );
        assert_eq!(
            demand_value(
                Some(DerivedDemandInput {
                    owner_id: Some(1.5),
                    ..valid_demand
                }),
                Some(1.5)
            ),
            Some(500.0)
        );
        assert_eq!(
            demand_value(
                Some(DerivedDemandInput {
                    owner_id: Some(f64::NAN),
                    ..valid_demand
                }),
                Some(f64::NAN)
            ),
            None
        );
        assert_eq!(
            demand_value(
                Some(DerivedDemandInput {
                    supported: false,
                    ..valid_demand
                }),
                Some(42.0)
            ),
            None
        );

        // line_observations for unanswered BUY line on town visit
        let obs = line_observations(
            &LineObservationInput {
                store_type: StoreType::Buy,
                fills: 0.0,
                seen_fills: 0.0,
                seen_counter: 5.0,
                price: 150.0,
                counter_deals: 5.0,
                visit: true,
            },
            &belief,
        );
        assert_eq!(obs.len(), 1);
        assert_eq!(obs[0].weight, 1.0); // unanswered = 1

        // prior_from_mixture with knowledge disabled vs enabled
        let mix = compute_mixture(PriceMixtureInputs {
            deals_log_median: None,
            deals_count: 0.0,
            ask_price: 1000.0,
            bid_price: 0.0,
            first_price: None,
            counter_index: None,
            demand_value: None,
        });
        let p0 = prior_from_mixture(1835, &mix, Some(1001), 0.5, 0.0, false);
        assert!(p0.is_some());
        let b0 = p0.as_ref().map(|p| p.bias);
        assert_eq!(b0, Some(0.0));

        let p1 = prior_from_mixture(1835, &mix, Some(1001), 0.5, 0.0, true);
        assert!(p1.is_some());
        if let Some(b) = p1 {
            assert!(b.bias.abs() <= market_error_of(0.5, 0.0) + 1e-12);
            approx_eq(b.mu, mix.mu + b.bias.ln_1p(), 1e-12);
        }
    }

    // ------------------------------------------------------------------------
    // Section C: StatsPacket tests
    // ------------------------------------------------------------------------

    #[test]
    fn stats_packet_fnv1a_root_id_golden_vectors() {
        assert_eq!(root_id(""), 0);
        assert_eq!(fnv1a32("hello", 0x811c_9dc5), 0x4f9f_2cab);
        assert_eq!(root_id("power:1835:1"), 0xd316_97c4);
        approx_eq(
            tendency_roll(&[Some("n45e"), Some("1001"), Some("1835")]),
            0.038_687_434_978_783_13,
            1e-15,
        );
        assert_eq!(significant(0.0501), 0.0501);
        assert_eq!(significant(0.05), 0.05);
        assert_eq!(significant(1234.1), 1240.0);
        assert_eq!(significant(-5.0), 0.0);
    }

    #[test]
    fn significant_exact_decimal_idempotency_monotonicity_and_packet_roundtrip() {
        // Edge cases and exact V8-aligned 3-sig-fig upward rounding
        assert_eq!(significant(0.0), 0.0);
        assert_eq!(significant(-0.0), 0.0);
        assert_eq!(significant(f64::NAN), 0.0);
        assert!(significant(f64::INFINITY).is_nan());
        assert_eq!(significant(10_000_000.0), 10_000_000.0);
        assert_eq!(significant(1e-100), 1e-100);
        assert_eq!(significant(1e-306), 1e-306);
        assert_eq!(significant(0.002_038_35), 0.002_04);
        assert_eq!(significant(0.000_012_7), 0.000_012_7);
        assert_eq!(significant(12345.0), 12400.0);
        assert_eq!(significant(9.991), 10.0);

        // Idempotency, upward bound (>= x), and monotonicity across exponents -306..=306
        for e in -306..=306_i32 {
            let mut prev = 0.0_f64;
            for mant in ["1", "1.0001", "1.23", "1.234", "5.55", "9.99", "9.991"] {
                let parsed = format!("{mant}e{e}").parse::<f64>();
                assert!(parsed.is_ok());
                if let Ok(x) = parsed {
                    let s = significant(x);
                    assert!(s >= x, "expected significant({x}) = {s} >= {x}");
                    assert_eq!(significant(s), s, "expected idempotency at {x} -> {s}");
                    assert!(s >= prev, "expected monotonicity at exp {e}: {prev} <= {s}");
                    prev = s;
                }
            }
        }

        // All 900 3-digit mantissas in [1e7, 1e8)
        let mut prev = 0.0_f64;
        for m in 100..=999_u32 {
            let x = f64::from(m) * 100_000.0;
            let s = significant(x);
            assert_eq!(s, x);
            assert_eq!(significant(s), x);
            assert!(s >= prev);
            prev = s;

            let bumped = x + 1.0;
            let sb = significant(bumped);
            assert!(sb >= bumped);
            assert_eq!(significant(sb), sb);
            assert!(sb >= s);
        }

        // End-to-end packet_for + packet_after_purchase roundtrip at ratio 10_000_000.0
        let wishes = vec![PacketWish {
            key: String::new(),
            item_id: 100,
            supported: true,
            resolved: true,
            funded: true,
            ratio: 10_000_000.0,
            price: 500.0,
            reserved: 0.0,
        }];
        let pkt = packet_for(1000.0, None, &wishes, 1_000_000.0, 100.0);
        assert_eq!(funded_ratio(&pkt, 0), Some(10_000_000.0));
        assert_eq!(funded_cumulative(&pkt, 0), Some(500.0));

        let after = packet_after_purchase(
            &pkt,
            200.0,
            &SpendableOptions {
                r: Some(10_000_000.0),
                ..SpendableOptions::default()
            },
        );
        assert_eq!(funded_cumulative(&after, 0), Some(300.0));
    }

    #[test]
    fn stats_packet_money_encode_decode_and_malformed_handling() {
        let mut pkt = encode_money_header(MoneyHeader {
            hour_adena: 12000.0,
            money_price: 0.001,
            refill_reserve: 5000.0,
            first_unfunded_price: 3000.0,
        });
        assert!(has_money(&pkt));
        assert_eq!(funded_rows(&pkt), 0);

        add_funded(&mut pkt, 0.02, 1000.0, 1835, MONEY_ROWS, Some("power:1835:0"));
        add_funded(&mut pkt, 0.01, 2500.0, 1060, MONEY_ROWS, Some("care:1060"));
        assert_eq!(funded_rows(&pkt), 2);
        assert_eq!(funded_root(&pkt, 0), root_id("power:1835:0"));
        assert_eq!(funded_root(&pkt, 1), root_id("care:1060"));

        let decoded = decode_money_packet(&pkt);
        assert!(decoded.is_some());
        if let Some((hdr, rows)) = decoded {
            assert_eq!(hdr.hour_adena, 12000.0);
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[1].item_id, 1060);
            assert_eq!(rows[1].cumulative, 2500.0);
        }

        // Fill past MONEY_ROWS (8) -> 9th row replaces tail with last itemId and clears rootId to 0.
        for i in 2..10_u32 {
            add_funded(
                &mut pkt,
                0.005,
                3000.0 + f64::from(i) * 100.0,
                2000 + i,
                MONEY_ROWS,
                Some("k"),
            );
        }
        assert_eq!(funded_rows(&pkt), MONEY_ROWS);
        assert_eq!(funded_item(&pkt, MONEY_ROWS - 1), Some(2009.0));
        assert_eq!(funded_root(&pkt, MONEY_ROWS - 1), 0);

        // Short / malformed packets never panic and return safe defaults.
        assert!(!has_money(&[1.0, 2.0, 3.0]));
        assert_eq!(funded_rows(&[1.0, 2.0, 3.0]), 0);
        assert_eq!(funded_rows(&[1.0, 2.0, 3.0, 4.0, 99.0, -1.0]), 0);
        assert_eq!(funded_rows(&[1.0, 2.0, 3.0, 4.0, f64::NAN, -1.0]), 0);
        assert_eq!(funded_ratio(&[1.0, 2.0, 3.0, 4.0, 99.0, -1.0], 0), None);
        assert_eq!(decode_money_packet(&[1.0, 2.0]), None);
    }

    // ------------------------------------------------------------------------
    // Section D: PurchaseFunding tests
    // ------------------------------------------------------------------------

    #[test]
    fn purchase_funding_packet_for_budget_for_and_after_purchase() {
        let wishes = vec![
            PacketWish {
                key: "power:100:1".to_string(),
                item_id: 100,
                supported: true,
                resolved: true,
                funded: true,
                ratio: 0.0501,
                price: 1200.0,
                reserved: 200.0,
            },
            PacketWish {
                key: "power:200:2".to_string(),
                item_id: 200,
                supported: true,
                resolved: true,
                funded: true,
                ratio: 0.0501, // same ratio, different root!
                price: 500.0,
                reserved: 0.0,
            },
            PacketWish {
                key: "power:300:3".to_string(),
                item_id: 300,
                supported: true,
                resolved: true,
                funded: false,
                ratio: 0.001,
                price: 900.0,
                reserved: 0.0,
            },
        ];
        let pkt = packet_for(0.01, Some(&wishes[2]), &wishes, 500.0, 300.0);
        assert_eq!(funded_rows(&pkt), 2);
        assert_eq!(first_unfunded_price(&pkt), Some(900.0));
        assert_eq!(funded_cumulative(&pkt, 0), Some(1000.0));
        assert_eq!(funded_cumulative(&pkt, 1), Some(1500.0));

        // Root-disambiguated funded_rank & budget_for:
        let r2 = root_id("power:200:2");
        assert!(funded_rank(&pkt, 0.0501, r2).is_some());
        let alloc_row1 = budget_for(&pkt, 2000.0, 0.0, 0.0501, r2);
        // wallet 2000 - reserve 300 - prior(row 0 = 1000) = 700
        assert_eq!(alloc_row1.priority_reserve, 1000.0);
        assert_eq!(alloc_row1.available, 700.0);

        // Infinity priority stands ahead of the entire queue.
        let alloc_inf = budget_for(&pkt, 2000.0, 0.0, f64::INFINITY, 0);
        assert_eq!(alloc_inf.priority_reserve, 0.0);
        assert_eq!(alloc_inf.available, 1700.0);

        // Unfunded / -Infinity stands behind all funded rows.
        let alloc_tail = budget_for(&pkt, 2000.0, 0.0, f64::NEG_INFINITY, 0);
        assert_eq!(alloc_tail.priority_reserve, 1500.0);
        assert_eq!(alloc_tail.available, 200.0);

        // packet_after_purchase on root 1 pays ONLY row 0, reducing both cumulatives by 400.
        let r1 = root_id("power:100:1");
        let after = packet_after_purchase(
            &pkt,
            400.0,
            &SpendableOptions {
                r: Some(0.0501),
                root: r1,
                ..SpendableOptions::default()
            },
        );
        assert_eq!(funded_cumulative(&after, 0), Some(600.0));
        assert_eq!(funded_cumulative(&after, 1), Some(1100.0));
    }

    #[test]
    fn purchase_funding_spendable_payable_and_own_bids() {
        let mut pkt = encode_money_header(MoneyHeader {
            hour_adena: 500.0,
            money_price: 0.01,
            refill_reserve: 200.0,
            first_unfunded_price: 0.0,
        });
        add_funded(&mut pkt, 0.05, 400.0, 100, MONEY_ROWS, Some("power:100:1"));

        // Free money when gap == 0 sees money above funded rows (1000 - 200 - 400 = 400).
        let free_ok = spendable_core(&SpendableInput {
            adena: 1000.0,
            escrow: 0.0,
            clan_credit: 0.0,
            operating_reserve: 200.0,
            money_packet: Some(&pkt),
            raid_budget: None,
            options: SpendableOptions {
                free: true,
                ..SpendableOptions::default()
            },
        });
        assert_eq!(free_ok.reason, SpendableReason::FreeMoney);
        assert_eq!(free_ok.available, 400.0);

        // Finite value hours clips against worth(valueHours) and queue room.
        let finite = spendable_core(&SpendableInput {
            adena: 1000.0,
            escrow: 0.0,
            clan_credit: 0.0,
            operating_reserve: 200.0,
            money_packet: Some(&pkt),
            raid_budget: None,
            options: SpendableOptions {
                value_hours: Some(2.5), // worth = 2.5 / 0.01 = 250
                ..SpendableOptions::default()
            },
        });
        assert_eq!(finite.reason, SpendableReason::FiniteValue);
        assert_eq!(finite.available, 250.0);

        // Survival cost is protected up to wallet even when ratio is below money_price.
        let survival = spendable_core(&SpendableInput {
            adena: 300.0,
            escrow: 0.0,
            clan_credit: 0.0,
            operating_reserve: 200.0,
            money_packet: Some(&pkt),
            raid_budget: None,
            options: SpendableOptions {
                r: Some(0.001), // below 0.01
                survival_cost: 150.0,
                survival_share: Some(100.0),
                ..SpendableOptions::default()
            },
        });
        assert_eq!(survival.available, 150.0);

        // payable caps spendable against bag + step_bids.
        let bids = own_bids(&[
            BoardLine {
                self_id: 100,
                store_type: StoreType::Buy as i32,
                custody_policy: 0,
                count: 2.0,
                price: 50.0,
            },
            BoardLine {
                self_id: 200,
                store_type: StoreType::Buy as i32,
                custody_policy: 1, // conditional holds no escrow
                count: 5.0,
                price: 50.0,
            },
        ]);
        let reclaimed = step_bids(&bids, &[100, 200]);
        assert_eq!(reclaimed, 100.0);

        let pay = payable_core(
            &SpendableInput {
                adena: 200.0,
                escrow: 100.0,
                clan_credit: 0.0,
                operating_reserve: 0.0,
                money_packet: Some(&pkt),
                raid_budget: None,
                options: SpendableOptions {
                    whole_wallet: true,
                    ..SpendableOptions::default()
                },
            },
            reclaimed,
        );
        // spendable = 300, bag(200) + step_bids(100) = 300 -> 300
        assert_eq!(pay, 300.0);
    }

    #[test]
    fn spendable_priority_reserve_is_some_only_when_budget_for_executes() {
        let mut pkt = encode_money_header(MoneyHeader {
            hour_adena: 500.0,
            money_price: 0.01,
            refill_reserve: 200.0,
            first_unfunded_price: 0.0,
        });
        add_funded(&mut pkt, 0.05, 400.0, 100, MONEY_ROWS, Some("power:100:1"));

        let mut pkt_with_gap = encode_money_header(MoneyHeader {
            hour_adena: 500.0,
            money_price: 0.01,
            refill_reserve: 200.0,
            first_unfunded_price: 900.0,
        });
        add_funded(&mut pkt_with_gap, 0.05, 400.0, 100, MONEY_ROWS, Some("power:100:1"));

        let base = |packet, options| SpendableInput {
            adena: 1000.0,
            escrow: 0.0,
            clan_credit: 0.0,
            operating_reserve: 150.0,
            money_packet: packet,
            raid_budget: None,
            options,
        };

        // Non-budget_for branches -> priority_reserve == None
        let missing = spendable_core(&base(None, SpendableOptions::default()));
        assert_eq!(missing.reason, SpendableReason::MoneyPacketMissing);
        assert_eq!(missing.priority_reserve, None);

        let upper = spendable_core(&base(
            Some(&pkt),
            SpendableOptions {
                upper_bound: true,
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(upper.reason, SpendableReason::UpperBound);
        assert_eq!(upper.priority_reserve, None);

        let below = spendable_core(&base(
            Some(&pkt),
            SpendableOptions {
                r: Some(0.005),
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(below.reason, SpendableReason::RatioBelowMoneyPrice);
        assert_eq!(below.priority_reserve, None);

        let gap = spendable_core(&base(
            Some(&pkt_with_gap),
            SpendableOptions {
                free: true,
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(gap.reason, SpendableReason::FundingGap);
        assert_eq!(gap.priority_reserve, None);

        let side_below = spendable_core(&base(
            Some(&pkt),
            SpendableOptions {
                side: Some(0.005),
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(side_below.reason, SpendableReason::Side);
        assert_eq!(side_below.priority_reserve, None);

        let weapon_bridge = spendable_core(&base(
            Some(&pkt),
            SpendableOptions {
                whole_wallet: true,
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(weapon_bridge.reason, SpendableReason::WeaponBridge);
        assert_eq!(weapon_bridge.priority_reserve, None);

        // budget_for branches -> priority_reserve == Some(...)
        let free_ok = spendable_core(&base(
            Some(&pkt),
            SpendableOptions {
                free: true,
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(free_ok.reason, SpendableReason::FreeMoney);
        assert_eq!(free_ok.priority_reserve, Some(400.0));

        let funded = spendable_core(&base(
            Some(&pkt),
            SpendableOptions {
                r: Some(0.05),
                root: root_id("power:100:1"),
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(funded.reason, SpendableReason::FundedRatio);
        assert_eq!(funded.priority_reserve, Some(0.0));

        let finite_val = spendable_core(&base(
            Some(&pkt),
            SpendableOptions {
                value_hours: Some(5.0),
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(finite_val.reason, SpendableReason::FiniteValue);
        assert_eq!(finite_val.priority_reserve, Some(400.0));

        let side_ok = spendable_core(&base(
            Some(&pkt),
            SpendableOptions {
                side: Some(0.02),
                ..SpendableOptions::default()
            },
        ));
        assert_eq!(side_ok.reason, SpendableReason::Side);
        assert_eq!(side_ok.priority_reserve, Some(400.0));
    }

    #[test]
    fn mixture_for_f64_avoids_u32_wrap_collisions() {
        let mut cache = PriceBeliefCache::default();
        let mk = |price: f64| PriceMixtureInputs {
            deals_log_median: None,
            deals_count: 0.0,
            ask_price: price,
            bid_price: 0.0,
            first_price: None,
            counter_index: None,
            demand_value: None,
        };
        assert!(!cache.mixture_for_f64(57.0, mk(100.0)).cache_hit);
        assert!(cache.mixture_for_f64(57.0, mk(100.0)).cache_hit);

        // 2^32 + 57 wraps to 57 under >>> 0, but must bypass cache and not collide.
        let wrapped = cache.mixture_for_f64(4_294_967_353.0, mk(200.0));
        assert!(!wrapped.cache_hit);
        approx_eq(wrapped.mixture.mu, 200.0_f64.ln(), 1e-12);
        // Valid 57 entry remains untouched!
        assert!(cache.mixture_for_f64(57.0, mk(100.0)).cache_hit);

        // -1.0 wraps to u32::MAX under >>> 0, must bypass cache and not collide.
        assert!(!cache.mixture_for_f64(f64::from(u32::MAX), mk(300.0)).cache_hit);
        assert!(!cache.mixture_for_f64(-1.0, mk(400.0)).cache_hit);
        assert!(cache.mixture_for_f64(f64::from(u32::MAX), mk(300.0)).cache_hit);
    }
}
