//! Pure-safe, zero-dependency Rust port of L2Solo bot economy buyer waiters,
//! typed trade-intent root certificates & wish-tree projection, and first-price
//! valuation.
//!
//! Covers:
//! - Section A: [`MarketBuyerWaitersEngine`] (`MarketBuyerWaiters.js`)
//! - Section B: `TradeIntent` codec, wish-tree traversal, projection, and
//!   meeting consent (`TradeIntent.js`)
//! - Section C: [`FirstPriceEngine`] (`FirstPrice.js`)

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;

use crate::price_anchor::npc_buy_price;
use crate::price_belief::{
    funded_item, funded_ratio, funded_root, funded_rows, intent_terms, money_price, packet_for,
    root_id, significant, spendable_core, PacketWish, SpendableInput,
};

const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;
const MAX_SAFE_INT_U128: u128 = 9_007_199_254_740_991;

/// JS-exact `Math.round(x)` (half toward `+Infinity`, preserving `-0.0` for `[-0.5, 0)`).
#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if x.abs() >= 4_503_599_627_370_496.0 {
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

/// JS-exact `Math.min(a, b)` (propagates `NaN`).
#[inline]
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b {
        a
    } else {
        b
    }
}

/// JS-exact `Math.max(a, b)` (propagates `NaN`).
#[inline]
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else {
        b
    }
}

#[inline]
fn is_safe_nonneg_int(v: f64) -> bool {
    v.is_finite() && (0.0..=MAX_SAFE_INT_F64).contains(&v) && v.fract() == 0.0
}

#[inline]
fn is_safe_pos_int(v: f64) -> bool {
    v.is_finite() && (1.0..=MAX_SAFE_INT_F64).contains(&v) && v.fract() == 0.0
}

// ============================================================================
// Section A — MarketBuyerWaitersEngine (`MarketBuyerWaiters.js`)
// ============================================================================

/// Maximum distinct item wants held per bot (`MarketBuyerWaiters.MAX_WANTS`).
pub const MAX_WANTS: usize = 8;

/// Maximum buyers woken by a single board record change (`MarketBuyerWaiters.WAKES_PER_RECORD`).
pub const WAKES_PER_RECORD: usize = 5;

/// Store type for a SELL listing (`BoardIndex.SELL = 1`).
pub const STORE_TYPE_SELL: i32 = 1;

/// A single buyer want registered for an item with a unit price budget.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuyerWant {
    pub item_id: u32,
    pub budget: f64,
}

/// Summary returned by [`MarketBuyerWaitersEngine::register`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterResult {
    pub registered: usize,
    pub capped: bool,
}

/// Active index counts returned by [`MarketBuyerWaitersEngine::size`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitersSize {
    pub owners: usize,
    pub items: usize,
}

/// One line in a board record snapshot for [`diff_record_offers`].
#[derive(Debug, Clone, PartialEq)]
pub struct RecordLineSnapshot {
    pub line_id: i64,
    pub store_type: i32,
    pub self_id: u32,
    pub owner_id: i64,
    pub town: Option<String>,
    pub enchant: i32,
    pub count: f64,
    pub price: f64,
}

/// A board record snapshot passed to [`diff_record_offers`].
#[derive(Debug, Clone, PartialEq)]
pub struct RecordSnapshot {
    pub owner_id: i64,
    pub store_type: i32,
    pub town: Option<String>,
    pub lines: Vec<RecordLineSnapshot>,
}

/// An item price offer extracted from a changed SELL record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceOffer {
    pub item_id: u32,
    pub price: f64,
}

/// A wake candidate popped from an item's max-heap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WakeCandidate {
    pub owner_id: i64,
    pub item_id: u32,
    pub price: f64,
    pub budget: f64,
    pub sequence: u64,
    pub owner_gen: u64,
}

#[derive(Debug, Clone)]
struct WaiterNode {
    owner_id: i64,
    item_id: u32,
    budget: f64,
    sequence: u64,
    owner_gen: u64,
    heap_pos: usize,
    alive: bool,
}

/// Per-isolate indexed binary max-heap of buyer wants keyed by `item_id`
/// and ordered by `(budget DESC, sequence ASC)`.
#[derive(Debug, Clone, Default)]
pub struct MarketBuyerWaitersEngine {
    nodes: Vec<WaiterNode>,
    free_slots: Vec<usize>,
    items: HashMap<u32, Vec<usize>>,
    owners: HashMap<i64, Vec<usize>>,
    owner_gens: HashMap<i64, u64>,
    sequence: u64,
}

impl MarketBuyerWaitersEngine {
    /// Creates an empty waiter index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Removes all indexed wants and owners while keeping the monotonic sequence.
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.free_slots.clear();
        self.items.clear();
        self.owners.clear();
        self.owner_gens.clear();
    }

    /// Returns the number of registered owners and distinct indexed items.
    pub fn size(&self) -> WaitersSize {
        WaitersSize {
            owners: self.owners.len(),
            items: self.items.len(),
        }
    }

    /// Returns `true` if `owner_id` currently holds at least one indexed want.
    pub fn contains_owner(&self, owner_id: i64) -> bool {
        self.owners.contains_key(&owner_id)
    }

    /// Returns the number of wants currently indexed for `owner_id`.
    pub fn owner_want_count(&self, owner_id: i64) -> usize {
        self.owners.get(&owner_id).map_or(0, Vec::len)
    }

    #[inline]
    fn node_before(a: &WaiterNode, b: &WaiterNode) -> bool {
        match b.budget.total_cmp(&a.budget) {
            Ordering::Less => true,
            Ordering::Greater => false,
            Ordering::Equal => a.sequence < b.sequence,
        }
    }

    fn alloc_node(&mut self, node: WaiterNode) -> usize {
        if let Some(slot) = self.free_slots.pop() {
            if let Some(dest) = self.nodes.get_mut(slot) {
                *dest = node;
                return slot;
            }
        }
        let slot = self.nodes.len();
        self.nodes.push(node);
        slot
    }

    fn free_slot(&mut self, slot: usize) {
        if let Some(node) = self.nodes.get_mut(slot) {
            node.alive = false;
            node.heap_pos = usize::MAX;
            self.free_slots.push(slot);
        }
    }

    fn heap_swap(nodes: &mut [WaiterNode], heap: &mut [usize], a: usize, b: usize) {
        heap.swap(a, b);
        if let Some(&sa) = heap.get(a) {
            if let Some(na) = nodes.get_mut(sa) {
                na.heap_pos = a;
            }
        }
        if let Some(&sb) = heap.get(b) {
            if let Some(nb) = nodes.get_mut(sb) {
                nb.heap_pos = b;
            }
        }
    }

    fn sift_up(nodes: &mut [WaiterNode], heap: &mut [usize], mut at: usize) {
        while at > 0 {
            let parent = (at - 1) >> 1;
            let (Some(&child_slot), Some(&parent_slot)) = (heap.get(at), heap.get(parent)) else {
                break;
            };
            let (Some(child_node), Some(parent_node)) =
                (nodes.get(child_slot), nodes.get(parent_slot))
            else {
                break;
            };
            if !Self::node_before(child_node, parent_node) {
                break;
            }
            Self::heap_swap(nodes, heap, at, parent);
            at = parent;
        }
    }

    fn sift_down(nodes: &mut [WaiterNode], heap: &mut [usize], mut at: usize) {
        let len = heap.len();
        while at * 2 + 1 < len {
            let mut child = at * 2 + 1;
            if child + 1 < len {
                let (Some(&right_slot), Some(&left_slot)) = (heap.get(child + 1), heap.get(child))
                else {
                    break;
                };
                if let (Some(right_node), Some(left_node)) =
                    (nodes.get(right_slot), nodes.get(left_slot))
                {
                    if Self::node_before(right_node, left_node) {
                        child += 1;
                    }
                }
            }
            let (Some(&child_slot), Some(&cur_slot)) = (heap.get(child), heap.get(at)) else {
                break;
            };
            let (Some(child_node), Some(cur_node)) = (nodes.get(child_slot), nodes.get(cur_slot))
            else {
                break;
            };
            if !Self::node_before(child_node, cur_node) {
                break;
            }
            Self::heap_swap(nodes, heap, at, child);
            at = child;
        }
    }

    fn heap_add(&mut self, slot: usize) {
        let Some(item_id) = self.nodes.get(slot).map(|n| n.item_id) else {
            return;
        };
        let heap = self.items.entry(item_id).or_default();
        let pos = heap.len();
        heap.push(slot);
        if let Some(node) = self.nodes.get_mut(slot) {
            node.heap_pos = pos;
        }
        Self::sift_up(&mut self.nodes, heap, pos);
    }

    fn heap_remove(&mut self, slot: usize) {
        let Some((item_id, at, alive)) = self
            .nodes
            .get(slot)
            .map(|n| (n.item_id, n.heap_pos, n.alive))
        else {
            return;
        };
        if !alive {
            return;
        }
        let empty = if let Some(heap) = self.items.get_mut(&item_id) {
            if heap.get(at) != Some(&slot) {
                return;
            }
            let Some(last) = heap.pop() else {
                return;
            };
            if let Some(node) = self.nodes.get_mut(slot) {
                node.heap_pos = usize::MAX;
            }
            if at < heap.len() {
                if let Some(dest) = heap.get_mut(at) {
                    *dest = last;
                }
                if let Some(last_node) = self.nodes.get_mut(last) {
                    last_node.heap_pos = at;
                }
                Self::sift_up(&mut self.nodes, heap, at);
                let new_pos = self.nodes.get(last).map_or(at, |n| n.heap_pos);
                Self::sift_down(&mut self.nodes, heap, new_pos);
            }
            heap.is_empty()
        } else {
            false
        };
        if empty {
            self.items.remove(&item_id);
        }
    }

    /// Removes all registered wants for `owner_id`.
    pub fn unregister(&mut self, owner_id: i64) -> bool {
        let next_gen = self.owner_gens.get(&owner_id).copied().unwrap_or(0) + 1;
        self.owner_gens.insert(owner_id, next_gen);
        let Some(slots) = self.owners.remove(&owner_id) else {
            return false;
        };
        for slot in slots {
            self.heap_remove(slot);
            self.free_slot(slot);
        }
        true
    }

    /// Replaces `owner_id`'s wants, deduplicating by `item_id` (keeping max budget)
    /// and enforcing `MAX_WANTS` in insertion order.
    pub fn register(&mut self, owner_id: i64, wants: &[BuyerWant]) -> RegisterResult {
        self.unregister(owner_id);
        let generation = self.owner_gens.get(&owner_id).copied().unwrap_or(1);

        // Preserve first-seen insertion order while taking max budget per item_id.
        let mut by_item: Vec<(u32, f64)> = Vec::new();
        let mut pos_by_item: HashMap<u32, usize> = HashMap::new();
        for want in wants {
            if want.item_id == 0 || !want.budget.is_finite() || want.budget <= 0.0 {
                continue;
            }
            if let Some(&idx) = pos_by_item.get(&want.item_id) {
                if let Some(entry) = by_item.get_mut(idx) {
                    if want.budget > entry.1 {
                        entry.1 = want.budget;
                    }
                }
            } else {
                pos_by_item.insert(want.item_id, by_item.len());
                by_item.push((want.item_id, want.budget));
            }
        }

        let mut owner_slots = Vec::new();
        let mut capped = false;
        for (item_id, budget) in by_item {
            if owner_slots.len() >= MAX_WANTS {
                capped = true;
                break;
            }
            self.sequence += 1;
            let seq = self.sequence;
            let slot = self.alloc_node(WaiterNode {
                owner_id,
                item_id,
                budget,
                sequence: seq,
                owner_gen: generation,
                heap_pos: usize::MAX,
                alive: true,
            });
            self.heap_add(slot);
            owner_slots.push(slot);
        }

        let registered = owner_slots.len();
        if !owner_slots.is_empty() {
            self.owners.insert(owner_id, owner_slots);
        }
        RegisterResult { registered, capped }
    }

    /// Pops up to `limit` highest-priority candidates for `item_id` whose `budget >= price`,
    /// excluding `exclude_owner_id` (whose nodes remain in the index).
    pub fn pop_wakes_for_price(
        &mut self,
        item_id: u32,
        price: f64,
        exclude_owner_id: Option<i64>,
        limit: usize,
    ) -> Vec<WakeCandidate> {
        if limit == 0 || !price.is_finite() || price <= 0.0 {
            return Vec::new();
        }
        let mut wakes = Vec::new();
        let mut held_excluded: Vec<usize> = Vec::new();

        while wakes.len() < limit {
            let Some(top_slot) = self.items.get(&item_id).and_then(|h| h.first().copied()) else {
                break;
            };
            let Some((owner_id, budget, sequence, owner_gen)) = self
                .nodes
                .get(top_slot)
                .map(|n| (n.owner_id, n.budget, n.sequence, n.owner_gen))
            else {
                break;
            };
            if budget < price || budget.is_nan() || price.is_nan() {
                break;
            }
            self.heap_remove(top_slot);
            if exclude_owner_id == Some(owner_id) {
                held_excluded.push(top_slot);
                continue;
            }
            if let Some(slots) = self.owners.get_mut(&owner_id) {
                if let Some(idx) = slots.iter().position(|&s| s == top_slot) {
                    slots.swap_remove(idx);
                }
                if slots.is_empty() {
                    self.owners.remove(&owner_id);
                }
            }
            self.free_slot(top_slot);
            wakes.push(WakeCandidate {
                owner_id,
                item_id,
                price,
                budget,
                sequence,
                owner_gen,
            });
        }

        for slot in held_excluded {
            self.heap_add(slot);
        }

        wakes
    }

    /// Restores refused or unconsumed wake candidates back into their item heaps,
    /// preserving their original sequence numbers if the owner has not since
    /// unregistered or re-registered.
    pub fn restore_waiters(&mut self, candidates: &[WakeCandidate]) {
        for cand in candidates {
            if cand.item_id == 0 || !cand.budget.is_finite() || cand.budget <= 0.0 {
                continue;
            }
            let current_gen = self.owner_gens.get(&cand.owner_id).copied().unwrap_or(0);
            if current_gen != cand.owner_gen {
                continue;
            }
            let already_present = self.owners.get(&cand.owner_id).is_some_and(|slots| {
                slots.iter().any(|&s| {
                    self.nodes
                        .get(s)
                        .is_some_and(|n| n.alive && n.item_id == cand.item_id)
                })
            });
            if already_present {
                continue;
            }
            let count = self.owners.get(&cand.owner_id).map_or(0, Vec::len);
            if count >= MAX_WANTS {
                continue;
            }
            let slot = self.alloc_node(WaiterNode {
                owner_id: cand.owner_id,
                item_id: cand.item_id,
                budget: cand.budget,
                sequence: cand.sequence,
                owner_gen: cand.owner_gen,
                heap_pos: usize::MAX,
                alive: true,
            });
            self.heap_add(slot);
            self.owners.entry(cand.owner_id).or_default().push(slot);
        }
    }
}

#[inline]
fn norm_town(town: Option<&str>) -> Option<&str> {
    town.filter(|s| !s.is_empty())
}

/// Computes the exact ordered `(item_id, min_price)` offers added or improved by
/// a SELL record update (`MarketBuyerWaiters.recordChanged` diff step).
pub fn diff_record_offers(
    record: &RecordSnapshot,
    previous: &[RecordLineSnapshot],
) -> Vec<PriceOffer> {
    if record.store_type != STORE_TYPE_SELL {
        return Vec::new();
    }
    let old: HashMap<i64, &RecordLineSnapshot> =
        previous.iter().map(|line| (line.line_id, line)).collect();
    let mut offers: Vec<PriceOffer> = Vec::new();
    let mut idx_by_item: HashMap<u32, usize> = HashMap::new();
    let rec_town = norm_town(record.town.as_deref());

    for line in &record.lines {
        if line.self_id == 0
            || !line.price.is_finite()
            || line.price <= 0.0
            || line.count <= 0.0
            || line.count.is_nan()
        {
            continue;
        }
        if let Some(before) = old.get(&line.line_id) {
            if before.store_type == STORE_TYPE_SELL
                && before.self_id == line.self_id
                && line.price >= before.price
                && line.count <= before.count
                && before.owner_id == record.owner_id
                && norm_town(before.town.as_deref()) == rec_town
                && before.enchant == line.enchant
            {
                continue;
            }
        }
        if let Some(&idx) = idx_by_item.get(&line.self_id) {
            if let Some(existing) = offers.get_mut(idx) {
                if line.price < existing.price {
                    existing.price = line.price;
                }
            }
        } else {
            idx_by_item.insert(line.self_id, offers.len());
            offers.push(PriceOffer {
                item_id: line.self_id,
                price: line.price,
            });
        }
    }

    offers
}

// ============================================================================
// Section B — TradeIntent Core (`TradeIntent.js`)
// ============================================================================

/// Maximum recursive traversal depth in `wish_rows` (`WishNetwork.MAX_DEPTH`).
pub const WISH_MAX_DEPTH: usize = 6;

/// Canonical root certificate type names (`roots[1..=9]` in `TradeIntent.js`).
pub const ROOTS: [&str; 9] = [
    "power",
    "stock",
    "book",
    "enchant",
    "sa",
    "henna",
    "status",
    "resale",
    "production",
];

/// Canonical stock sub-kinds (`stockKinds[1..=3]` in `TradeIntent.js`).
pub const STOCK_KINDS: [&str; 3] = ["shots", "potions", "scrolls"];

/// Graded shot item IDs (`ProductionPolicy.GRADED_SHOTS`).
pub const GRADED_SHOTS: [u32; 15] = [
    1463, 1464, 1465, 1466, 1467, 2510, 2511, 2512, 2513, 2514, 3948, 3949, 3950, 3951, 3952,
];

/// Returns `true` when `product_id` is a graded soulshot, spiritshot, or blessed spiritshot.
#[inline]
pub fn is_graded_shot(product_id: u32) -> bool {
    GRADED_SHOTS.contains(&product_id)
}

/// Exact error variants thrown by `TradeIntent.js` codec functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeIntentError {
    UnknownRoot,
    InvalidRoot,
    InvalidCertificate,
}

impl TradeIntentError {
    /// Exact JS error string.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::UnknownRoot => "trade_intent_unknown_root",
            Self::InvalidRoot => "trade_intent_invalid_root",
            Self::InvalidCertificate => "trade_intent_invalid_certificate",
        }
    }
}

impl fmt::Display for TradeIntentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for TradeIntentError {}

/// Decoded version-1 typed trade-intent certificate (`TradeIntent.decode`).
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedCertificate {
    pub item_id: u64,
    pub amount: u64,
    pub price: u64,
    pub key: String,
    pub recipe_id: u64,
    pub value_hours: f64,
    pub value_rate: f64,
}

/// Input record for [`encode_certificate`] (`TradeIntent.encode`).
#[derive(Debug, Clone, PartialEq)]
pub struct EncodeCertificateInput {
    pub item_id: f64,
    pub amount: f64,
    pub price: f64,
    pub key: String,
    pub recipe_id: f64,
    pub value_hours: f64,
    pub value_rate: f64,
}

#[inline]
fn root_arity(kind: usize) -> usize {
    if matches!(kind, 1 | 4 | 5) {
        3
    } else {
        2
    }
}

fn parse_js_pos_safe_int(part: &str) -> Option<u64> {
    let trimmed = part.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val = trimmed.parse::<f64>().ok()?;
    if is_safe_pos_int(val) {
        Some(val as u64)
    } else {
        None
    }
}

/// Parses a root key string (`"power:101:7"`, `"stock:shots"`, `"book:123"`, ...)
/// into `[kind, a, b]` (`TradeIntent.rootTuple`).
pub fn root_tuple(key: &str) -> Result<[u64; 3], TradeIntentError> {
    let parts: Vec<&str> = key.split(':').collect();
    let kind_name = parts.first().copied().unwrap_or("");
    let kind = ROOTS
        .iter()
        .position(|&r| r == kind_name)
        .map(|i| i + 1)
        .ok_or(TradeIntentError::UnknownRoot)?;

    let arity = root_arity(kind);
    if parts.len() != arity {
        return Err(TradeIntentError::InvalidRoot);
    }

    let a = if kind == 2 {
        let sk = parts.get(1).copied().unwrap_or("");
        STOCK_KINDS
            .iter()
            .position(|&s| s == sk)
            .map(|i| (i + 1) as u64)
            .ok_or(TradeIntentError::InvalidRoot)?
    } else {
        parts
            .get(1)
            .and_then(|p| parse_js_pos_safe_int(p))
            .ok_or(TradeIntentError::InvalidRoot)?
    };

    let b = if arity == 3 {
        parts
            .get(2)
            .and_then(|p| parse_js_pos_safe_int(p))
            .ok_or(TradeIntentError::InvalidRoot)?
    } else {
        0
    };

    Ok([kind as u64, a, b])
}

/// Formats `[kind, a, b]` into its canonical root key string (`TradeIntent.rootKey`).
pub fn root_key(kind: u64, a: u64, b: u64) -> Result<String, TradeIntentError> {
    root_key_f64(kind as f64, a as f64, b as f64)
}

/// Formats floating-point `(kind, a, b)` tuple fields into a root key string (`TradeIntent.rootKey`).
pub fn root_key_f64(kind: f64, a: f64, b: f64) -> Result<String, TradeIntentError> {
    if !is_safe_pos_int(kind) || kind > ROOTS.len() as f64 {
        return Err(TradeIntentError::InvalidRoot);
    }
    let kind_idx = kind as usize;
    if !is_safe_pos_int(a) || !is_safe_nonneg_int(b) {
        return Err(TradeIntentError::InvalidRoot);
    }
    let a_int = a as u64;
    let b_int = b as u64;

    let key = if kind_idx == 2 {
        let Some(&sk) = STOCK_KINDS.get((a_int - 1) as usize) else {
            return Err(TradeIntentError::InvalidRoot);
        };
        format!("stock:{sk}")
    } else if root_arity(kind_idx) == 3 {
        format!("{}:{a_int}:{b_int}", ROOTS[kind_idx - 1])
    } else {
        format!("{}:{a_int}", ROOTS[kind_idx - 1])
    };

    let tuple = root_tuple(&key)?;
    if tuple != [kind_idx as u64, a_int, b_int] {
        return Err(TradeIntentError::InvalidRoot);
    }
    Ok(key)
}

/// Decodes a 9-element numeric certificate tuple (`TradeIntent.decode`).
pub fn decode_certificate(row: &[f64]) -> Result<DecodedCertificate, TradeIntentError> {
    if row.len() != 9 {
        return Err(TradeIntentError::InvalidCertificate);
    }
    let item_id = row[0];
    let amount = row[1];
    let price = row[2];
    let kind = row[3];
    let a = row[4];
    let b = row[5];
    let recipe_id = row[6];
    let value_hours = row[7];
    let value_rate = row[8];

    if !is_safe_pos_int(item_id)
        || !is_safe_pos_int(amount)
        || !is_safe_pos_int(price)
        || !is_safe_nonneg_int(recipe_id)
        || !value_hours.is_finite()
        || value_hours < 0.0
        || !value_rate.is_finite()
        || value_rate < 0.0
    {
        return Err(TradeIntentError::InvalidCertificate);
    }
    let product = (amount as u128).saturating_mul(price as u128);
    if product > MAX_SAFE_INT_U128 {
        return Err(TradeIntentError::InvalidCertificate);
    }

    let key = root_key_f64(kind, a, b)?;
    Ok(DecodedCertificate {
        item_id: item_id as u64,
        amount: amount as u64,
        price: price as u64,
        key,
        recipe_id: recipe_id as u64,
        value_hours,
        value_rate,
    })
}

/// Encodes a certificate input into its validated 9-element tuple (`TradeIntent.encode`).
pub fn encode_certificate(row: &EncodeCertificateInput) -> Result<[f64; 9], TradeIntentError> {
    let [kind, a, b] = root_tuple(&row.key)?;
    let tuple = [
        row.item_id,
        row.amount,
        row.price,
        kind as f64,
        a as f64,
        b as f64,
        row.recipe_id,
        row.value_hours,
        row.value_rate,
    ];
    decode_certificate(&tuple)?;
    Ok(tuple)
}

/// Returns `true` when `source` is an NPC or configured store (`TradeIntent.isNativeSource`).
#[inline]
pub fn is_native_source(source: &str) -> bool {
    source == "npc" || source == "configured_store"
}

/// Returns `true` when a plan node is a quoted, executable native purchase.
#[inline]
pub fn native_purchase(source_type: Option<&str>, quoted: bool, executable: bool) -> bool {
    source_type.is_some_and(is_native_source) && quoted && executable
}

/// Returns `true` when an NPC/configured store already owns `self_id` and no
/// public watch row keeps an alternative player supply bid (`TradeIntent.npcOwnsPurchase`).
pub fn npc_owns_purchase(
    intent_pending: bool,
    plan_native_executable: bool,
    watch_list_item_ids: &[u32],
    self_id: u32,
) -> bool {
    !intent_pending && plan_native_executable && !watch_list_item_ids.contains(&self_id)
}

/// Adena unit worth of an intent row at `money_price` (`TradeIntent.purchaseWorth`).
#[inline]
pub fn purchase_worth(
    intent_key: Option<&str>,
    value_hours: f64,
    amount: f64,
    worth: f64,
    money_price_val: f64,
) -> f64 {
    if intent_key.is_some_and(|k| !k.is_empty()) && money_price_val > 0.0 {
        value_hours / js_max(amount, 1.0) / money_price_val
    } else {
        worth
    }
}

/// Pending shot-recipe investment demand (`state.stats.shotRecipeDemand`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShotRecipeDemand {
    pub item_id: u32,
    pub recipe_id: u32,
    pub max_spend: f64,
    pub batches: u64,
    pub input_cash: f64,
}

/// Recipe metadata needed by `shot_recipe_cap` and `shot_recipe_investment`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShotRecipeInfo {
    pub recipe_id: u32,
    pub recipe_item_id: u32,
    pub product_id: u32,
    pub product_count: u64,
}

/// Repricing cap for a graded shot recipe scroll (`TradeIntent.shotRecipeCap`).
pub fn shot_recipe_cap(
    demand: Option<&ShotRecipeDemand>,
    recipe: Option<&ShotRecipeInfo>,
    self_id: u32,
    spendable: f64,
) -> f64 {
    let Some(wanted) = demand else {
        return f64::INFINITY;
    };
    if wanted.item_id != self_id || !wanted.max_spend.is_finite() {
        return f64::INFINITY;
    }
    let Some(rec) = recipe else {
        return f64::INFINITY;
    };
    if rec.recipe_id != wanted.recipe_id
        || rec.recipe_item_id != self_id
        || !is_graded_shot(rec.product_id)
    {
        return f64::INFINITY;
    }
    let input_cash = if wanted.input_cash.is_finite() && wanted.input_cash >= 0.0 {
        wanted.input_cash
    } else {
        0.0
    };
    js_max(js_min(wanted.max_spend, spendable - input_cash), 0.0)
}

/// A meeting line carrying an optional payer and encoded certificate.
#[derive(Debug, Clone, PartialEq)]
pub struct MeetingLineInput {
    pub payer: i64,
    pub certificate: Option<Vec<f64>>,
}

/// Funding terms for a meeting side (`TradeIntent.meetingTerms`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeetingTerms {
    pub r: f64,
    pub root: Option<u32>,
}

/// Computes a meeting side's lowest-ranked certificate funding terms (`TradeIntent.meetingTerms`).
pub fn meeting_terms(
    lines: &[MeetingLineInput],
    side: i64,
) -> Result<MeetingTerms, TradeIntentError> {
    let mut lowest: Option<DecodedCertificate> = None;
    for line in lines {
        if line.payer != side {
            continue;
        }
        let Some(cert) = line.certificate.as_deref() else {
            continue;
        };
        let intent = decode_certificate(cert)?;
        let replace = match &lowest {
            None => true,
            Some(prev) => intent.value_rate < prev.value_rate,
        };
        if replace {
            lowest = Some(intent);
        }
    }
    Ok(match lowest {
        Some(intent) => MeetingTerms {
            r: intent.value_rate,
            root: Some(root_id(&intent.key)),
        },
        None => MeetingTerms {
            r: f64::INFINITY,
            root: None,
        },
    })
}

/// Concrete AFK board quote carried on an intent row.
#[derive(Debug, Clone, PartialEq)]
pub struct IntentQuote {
    pub price: u64,
    pub town: String,
    pub amount: f64,
}

/// Projected or consented trade intent row (`TradeIntent.wishRows` / `watchRows` / `meetingPurchase`).
#[derive(Debug, Clone, PartialEq)]
pub struct IntentRow {
    pub item_id: u32,
    pub amount: f64,
    pub worth: f64,
    pub kind: Option<String>,
    pub key: String,
    pub recipe_id: u64,
    pub value_hours: f64,
    pub value_rate: f64,
    pub quote: Option<IntentQuote>,
    pub retained_project: bool,
    pub shot_recipe_investment: bool,
}

/// Requirement edge inside a flat wish-tree node.
#[derive(Debug, Clone, PartialEq)]
pub struct WishRequirement {
    pub key: String,
    pub amount: f64,
    pub plan_idx: Option<usize>,
}

/// Flat node representation of a `WishNetwork` plan node for zero-callback Rust traversal.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WishPlanNode {
    pub missing_amount: f64,
    pub kind: String,
    pub source_type: Option<String>,
    pub quoted: bool,
    pub executable: bool,
    pub unit_price: f64,
    pub available_units: f64,
    pub town: Option<String>,
    pub recipe_id: u64,
    pub key_inputs: Vec<String>,
    pub requirements: Vec<WishRequirement>,
    pub execution_idx: Option<usize>,
    pub intention_path_idx: Option<usize>,
}

/// Wish queue entry passed to `wish_rows`, `watch_rows`, `prepared_project`, and `meeting_purchase`.
#[derive(Debug, Clone, PartialEq)]
pub struct WishEntry {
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
    pub plan_idx: Option<usize>,
}

/// Active selected shopping leaf on `network.activity` for `meeting_purchase`.
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkActivityLeaf {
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

/// Flat snapshot of a prepared `WishNetwork` for `prepared_project` and `meeting_purchase`.
#[derive(Debug, Clone, PartialEq)]
pub struct WishNetworkSnapshot {
    pub quantity_prepared: bool,
    pub money_price: f64,
    pub hour_adena: f64,
    pub queue: Vec<WishEntry>,
    pub gap: Option<PacketWish>,
    pub activity: Option<NetworkActivityLeaf>,
}

/// Funding context needed by `shot_recipe_investment` inside `prepared_project`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShotRecipeContext {
    pub demand: ShotRecipeDemand,
    pub recipe: ShotRecipeInfo,
    pub adena: f64,
    pub escrow: f64,
    pub clan_credit: f64,
    pub survival_reserve: f64,
    pub raid_budget: Option<f64>,
}

/// Offer parameters passed to `meeting_purchase`.
#[derive(Debug, Clone, PartialEq)]
pub struct MeetingOfferTerms {
    pub self_id: u32,
    pub count: f64,
    pub price: f64,
    pub town: String,
    pub enchant: i32,
}

/// Optional state fields read by `meeting_purchase` for native funded bucket matching.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MeetingStateSlice {
    pub wish_focus_first: Option<String>,
    pub money_packet: Option<Vec<f64>>,
}

fn parse_item_key_id(key: &str) -> u32 {
    let Some(rest) = key.strip_prefix("item:") else {
        return 0;
    };
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let Ok(val) = trimmed.parse::<f64>() else {
        return 0;
    };
    if is_safe_pos_int(val) && val <= f64::from(u32::MAX) {
        val as u32
    } else {
        0
    }
}

struct WishRowsVisitor<'a> {
    wish: &'a WishEntry,
    nodes: &'a [WishPlanNode],
    worth: &'a HashMap<u32, f64>,
    alternatives: bool,
    rows: Vec<IntentRow>,
    idx_by_id: HashMap<u32, usize>,
    value_rate: f64,
}

impl<'a> WishRowsVisitor<'a> {
    fn visit(&mut self, key: &str, plan_idx: Option<usize>, value: f64, recipe_id: u64, depth: usize) {
        let Some(p_idx) = plan_idx else {
            return;
        };
        let Some(plan) = self.nodes.get(p_idx) else {
            return;
        };
        if depth > WISH_MAX_DEPTH || plan.missing_amount <= 0.0 || plan.missing_amount.is_nan() {
            return;
        }
        let id = parse_item_key_id(key);
        if id > 0
            && value > 0.0
            && !native_purchase(plan.source_type.as_deref(), plan.quoted, plan.executable)
        {
            let prev = self.idx_by_id.get(&id).and_then(|&i| self.rows.get(i));
            let prev_amount = prev.map_or(0.0, |r| r.amount);
            let prev_value_hours = prev.map_or(0.0, |r| r.value_hours);

            let quote = if plan.kind == "buy"
                && plan.source_type.as_deref() == Some("afk")
                && plan.quoted
                && plan.executable
                && is_safe_pos_int(plan.unit_price)
            {
                if let Some(town) = plan.town.as_ref().filter(|t| !t.is_empty()) {
                    let q_amt = js_min(plan.missing_amount, plan.available_units);
                    if is_safe_pos_int(q_amt) {
                        Some(IntentQuote {
                            price: plan.unit_price as u64,
                            town: town.clone(),
                            amount: q_amt,
                        })
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            let row = IntentRow {
                item_id: id,
                amount: plan.missing_amount + prev_amount,
                worth: self.worth.get(&id).copied().unwrap_or(0.0),
                kind: self.wish.object_kind.clone(),
                key: self.wish.key.clone(),
                recipe_id,
                value_hours: value + prev_value_hours,
                value_rate: self.value_rate,
                quote,
                retained_project: false,
                shot_recipe_investment: false,
            };

            if let Some(&at) = self.idx_by_id.get(&id) {
                if let Some(slot) = self.rows.get_mut(at) {
                    *slot = row;
                }
            } else {
                self.idx_by_id.insert(id, self.rows.len());
                self.rows.push(row);
            }
        }

        let path = if self.alternatives {
            plan.intention_path_idx
                .and_then(|i| self.nodes.get(i))
                .unwrap_or(plan)
        } else {
            plan
        };
        let (has_execution, command) = match path.execution_idx.and_then(|i| self.nodes.get(i)) {
            Some(exec) => (true, exec),
            None => (false, path),
        };
        let all = &command.requirements;
        let keys = if !path.key_inputs.is_empty() {
            &path.key_inputs
        } else {
            &command.key_inputs
        };
        let staged: Vec<&WishRequirement> = if !keys.is_empty() {
            all.iter().filter(|r| keys.contains(&r.key)).collect()
        } else {
            Vec::new()
        };
        let requirements: Vec<&WishRequirement> = if !staged.is_empty() {
            staged
        } else {
            all.iter().collect()
        };
        let share = if has_execution {
            js_min(command.available_units / plan.missing_amount, 1.0)
        } else {
            1.0
        };
        let total: f64 = requirements.iter().map(|r| r.amount).sum();
        let denom = js_max(total, 1.0);
        let next_recipe = if path.recipe_id != 0 {
            path.recipe_id
        } else {
            recipe_id
        };
        for req in requirements {
            self.visit(
                &req.key,
                req.plan_idx,
                value * share * req.amount / denom,
                next_recipe,
                depth + 1,
            );
        }
    }
}

/// Traverses a single wish's plan tree and aggregates per-item demand rows
/// in insertion order (`TradeIntent.wishRows`).
pub fn wish_rows(
    wish: &WishEntry,
    nodes: &[WishPlanNode],
    worth: &HashMap<u32, f64>,
    alternatives: bool,
) -> Vec<IntentRow> {
    let mut visitor = WishRowsVisitor {
        wish,
        nodes,
        worth,
        alternatives,
        rows: Vec::new(),
        idx_by_id: HashMap::new(),
        value_rate: significant(wish.ratio),
    };
    visitor.visit(&wish.key, wish.plan_idx, wish.value_hours, 0, 0);
    visitor.rows
}

/// Collects deduplicated watch rows across a prioritized wish queue (`TradeIntent.watchRows`).
/// Returns `None` if any targeted wish carries an unencodable root key.
pub fn watch_rows(
    queue: &[WishEntry],
    nodes: &[WishPlanNode],
    worth: &HashMap<u32, f64>,
) -> Option<Vec<IntentRow>> {
    let mut watched: HashSet<u32> = HashSet::new();
    let mut result: Vec<IntentRow> = Vec::new();
    for wish in queue {
        if !wish.has_object_target && !wish.object_item_id.is_some_and(|id| id > 0) {
            continue;
        }
        if root_tuple(&wish.key).is_err() {
            return None;
        }
        let mut combined = wish_rows(wish, nodes, worth, false);
        let mut seen_in_wish: HashSet<u32> = combined.iter().map(|r| r.item_id).collect();
        for row in wish_rows(wish, nodes, worth, true) {
            if seen_in_wish.insert(row.item_id) {
                combined.push(row);
            }
        }
        for row in combined {
            if watched.insert(row.item_id) {
                result.push(row);
            }
        }
    }
    Some(result)
}

/// Reprices a graded shot recipe scroll row using the wish's funded packet budget
/// (`TradeIntent.shotRecipeInvestment`).
pub fn shot_recipe_investment(
    network: &WishNetworkSnapshot,
    nodes: &[WishPlanNode],
    wish: &WishEntry,
    row: IntentRow,
    ctx: Option<&ShotRecipeContext>,
) -> IntentRow {
    let Some(c) = ctx else {
        return row;
    };
    let wanted = &c.demand;
    let recipe = &c.recipe;
    if wanted.item_id != row.item_id
        || row.amount != 1.0
        || (wanted.recipe_id as u64) != row.recipe_id
        || !wanted.max_spend.is_finite()
        || wanted.max_spend <= 0.0
        || wanted.batches < 1
        || network.money_price <= 0.0
        || network.money_price.is_nan()
        || wish.ratio < network.money_price
        || wish.ratio.is_nan()
    {
        return row;
    }
    if (recipe.recipe_id as u64) != row.recipe_id
        || recipe.recipe_item_id != row.item_id
        || !is_graded_shot(recipe.product_id)
        || row.key != format!("resale:{}", recipe.product_id)
        || wish.object_amount != (recipe.product_count.saturating_mul(wanted.batches)) as f64
    {
        return row;
    }
    let Some(wish_plan) = wish.plan_idx.and_then(|i| nodes.get(i)) else {
        return row;
    };
    if wish_plan.kind != "craft" || wish_plan.recipe_id != row.recipe_id {
        return row;
    }
    let item_key = format!("item:{}", row.item_id);
    let leaf = wish_plan
        .requirements
        .iter()
        .find(|input| input.key == item_key)
        .and_then(|input| input.plan_idx)
        .and_then(|i| nodes.get(i));
    let Some(leaf_node) = leaf else {
        return row;
    };
    if leaf_node.missing_amount != 1.0
        || !wanted.input_cash.is_finite()
        || wanted.input_cash < 0.0
    {
        return row;
    }

    let mut packet_wishes = Vec::new();
    for w in &network.queue {
        if !w.supported || !w.resolved {
            continue;
        }
        if !w.funded {
            break;
        }
        packet_wishes.push(PacketWish {
            key: w.key.clone(),
            item_id: w.object_item_id.unwrap_or(0),
            supported: w.supported,
            resolved: w.resolved,
            funded: w.funded,
            ratio: w.ratio,
            price: w.price,
            reserved: w.reserved,
        });
    }
    let money_packet = packet_for(
        network.money_price,
        network.gap.as_ref(),
        &packet_wishes,
        network.hour_adena,
        c.survival_reserve,
    );
    let spend = spendable_core(&SpendableInput {
        adena: c.adena,
        escrow: c.escrow,
        clan_credit: c.clan_credit,
        operating_reserve: c.survival_reserve,
        money_packet: Some(&money_packet),
        raid_budget: c.raid_budget,
        options: intent_terms(row.value_rate, &row.key),
    });

    let input_cash = wanted.input_cash;
    let cap = js_max(
        js_min(
            js_min(wanted.max_spend, wish.value_hours / network.money_price - input_cash),
            spend.available - input_cash,
        )
        .floor(),
        0.0,
    );
    IntentRow {
        worth: cap,
        value_hours: cap * network.money_price,
        shot_recipe_investment: true,
        ..row
    }
}

/// Projects watch rows from a quantity-prepared network, applying `shot_recipe_investment`
/// and truncating to `limit` (`TradeIntent.preparedProject`).
pub fn prepared_project(
    network: &WishNetworkSnapshot,
    nodes: &[WishPlanNode],
    worth: &HashMap<u32, f64>,
    limit: usize,
    shot_recipe_ctx: Option<&ShotRecipeContext>,
) -> Option<Vec<IntentRow>> {
    if !network.quantity_prepared {
        return None;
    }
    let mut watched: HashSet<u32> = HashSet::new();
    let mut result: Vec<IntentRow> = Vec::new();
    for wish in &network.queue {
        if !wish.has_object_target && !wish.object_item_id.is_some_and(|id| id > 0) {
            continue;
        }
        if root_tuple(&wish.key).is_err() {
            return None;
        }
        if result.len() >= limit {
            continue;
        }
        let mut combined = wish_rows(wish, nodes, worth, false);
        let mut seen_in_wish: HashSet<u32> = combined.iter().map(|r| r.item_id).collect();
        for row in wish_rows(wish, nodes, worth, true) {
            if seen_in_wish.insert(row.item_id) {
                combined.push(row);
            }
        }
        for row in combined {
            if watched.insert(row.item_id) {
                let priced = shot_recipe_investment(network, nodes, wish, row, shot_recipe_ctx);
                result.push(priced);
            }
        }
    }
    result.truncate(limit);
    Some(result)
}

/// Merges retained equipment project bids into regular projected intents, preferring
/// larger amount (or higher `purchase_worth` at equal amount) while honoring `limit`
/// (`TradeIntent.project`).
pub fn merge_retained_projects(
    mut regular: Vec<IntentRow>,
    retained: &[IntentRow],
    limit: usize,
    money_price_val: f64,
) -> Vec<IntentRow> {
    if retained.is_empty() {
        return regular;
    }
    let mut regular_by_id: HashMap<u32, usize> = HashMap::with_capacity(regular.len());
    for (at, row) in regular.iter().enumerate() {
        regular_by_id.entry(row.item_id).or_insert(at);
    }
    let mut extra: Vec<IntentRow> = Vec::new();
    let mut extra_by_id: HashMap<u32, usize> = HashMap::new();

    let replaces = |candidate: &IntentRow, existing: &IntentRow| -> bool {
        candidate.amount > existing.amount
            || (candidate.amount == existing.amount
                && purchase_worth(
                    Some(&candidate.key),
                    candidate.value_hours,
                    candidate.amount,
                    candidate.worth,
                    money_price_val,
                ) > purchase_worth(
                    Some(&existing.key),
                    existing.value_hours,
                    existing.amount,
                    existing.worth,
                    money_price_val,
                ))
    };

    for row in retained {
        if let Some(&regular_at) = regular_by_id.get(&row.item_id) {
            if let Some(existing) = regular.get_mut(regular_at) {
                if replaces(row, existing) {
                    *existing = row.clone();
                }
            }
            continue;
        }
        if let Some(&extra_at) = extra_by_id.get(&row.item_id) {
            if let Some(existing) = extra.get_mut(extra_at) {
                if replaces(row, existing) {
                    *existing = row.clone();
                }
            }
        } else if extra.len() < limit {
            extra_by_id.insert(row.item_id, extra.len());
            extra.push(row.clone());
        }
    }

    regular.extend(extra);
    regular.truncate(limit);
    regular
}

/// Authorizes a concrete meeting purchase from standing intents, funded prerequisite
/// quotes, or the selected active shopping leaf (`TradeIntent.meetingPurchase`).
pub fn meeting_purchase(
    network: &WishNetworkSnapshot,
    nodes: &[WishPlanNode],
    intents: &[IntentRow],
    terms: &MeetingOfferTerms,
    state: Option<&MeetingStateSlice>,
) -> Option<IntentRow> {
    if !network.quantity_prepared {
        return None;
    }
    let ordinary = intents.iter().find(|row| {
        row.item_id == terms.self_id
            && row.amount >= terms.count
            && purchase_worth(
                Some(&row.key),
                row.value_hours,
                row.amount,
                row.worth,
                network.money_price,
            ) >= terms.price
    });

    let leaf = network.activity.as_ref();
    let native_quote = leaf.is_some_and(|l| {
        native_purchase(l.source_type.as_deref(), l.quoted, l.executable) && l.value_hours > 0.0
    });

    let empty_worth = HashMap::new();
    let mut actual: Vec<IntentRow> = Vec::new();
    for wish in &network.queue {
        if !wish.funded {
            continue;
        }
        if let Some(row) = wish_rows(wish, nodes, &empty_worth, false)
            .into_iter()
            .find(|r| r.item_id == terms.self_id)
        {
            actual.push(row);
        }
    }

    let leaf_matches_item = leaf.is_some_and(|l| l.item_id == terms.self_id);
    let leaf_root_funded = leaf.is_some_and(|l| {
        network
            .queue
            .iter()
            .any(|wish| wish.funded && wish.key == l.root_key)
    });

    let count_pos_int = is_safe_pos_int(terms.count);
    let price_pos_int = is_safe_pos_int(terms.price);
    let required = if ordinary.is_none()
        && terms.enchant == 0
        && count_pos_int
        && price_pos_int
        && (!leaf_matches_item || leaf_root_funded)
    {
        actual.iter().find(|row| {
            let key_ok = !leaf_matches_item || leaf.is_some_and(|l| row.key != l.root_key);
            if !key_ok || row.amount < terms.count {
                return false;
            }
            row.quote.as_ref().is_some_and(|q| {
                q.amount >= terms.count
                    && q.town == terms.town
                    && (q.price as f64) >= terms.price
            })
        })
    } else {
        None
    };

    let quoted = required.and_then(|r| {
        r.quote.as_ref().map(|q| IntentRow {
            amount: q.amount,
            worth: q.price as f64,
            value_hours: r.value_hours * q.amount / r.amount,
            ..r.clone()
        })
    });

    let Some(l) = leaf else {
        return ordinary.cloned().or(quoted);
    };
    let leaf_ok = l.kind == "buy"
        && l.activity == "shopping"
        && (l.source_type.as_deref() == Some("afk") || native_quote)
        && l.quoted
        && l.executable
        && l.item_id == terms.self_id
        && l.town.as_deref() == Some(terms.town.as_str())
        && terms.enchant == 0
        && is_safe_pos_int(l.amount)
        && is_safe_pos_int(l.unit_price)
        && count_pos_int
        && terms.count <= l.amount
        && l.available_units >= terms.count
        && price_pos_int
        && terms.price <= l.unit_price;

    if !leaf_ok {
        return ordinary.cloned().or(quoted);
    }

    let wish = network
        .queue
        .iter()
        .find(|row| row.funded && row.key == l.root_key);
    let intent = wish.and_then(|w| {
        actual
            .iter()
            .find(|row| row.key == w.key && row.amount >= l.amount)
            .cloned()
            .or_else(|| {
                if native_quote {
                    Some(IntentRow {
                        item_id: terms.self_id,
                        amount: l.amount,
                        worth: 0.0,
                        kind: None,
                        key: w.key.clone(),
                        recipe_id: 0,
                        value_hours: l.value_hours,
                        value_rate: significant(w.ratio),
                        quote: None,
                        retained_project: false,
                        shot_recipe_investment: false,
                    })
                } else {
                    None
                }
            })
    });

    let (Some(w), Some(intent_row)) = (wish, intent) else {
        return ordinary.cloned().or(quoted);
    };

    let mut value_rate = intent_row.value_rate;
    if let Some(st) = state {
        let focus_match =
            st.wish_focus_first.as_deref() == Some(w.key.as_str()) || w.key.starts_with("stock:");
        if focus_match {
            if let Some(packet) = st.money_packet.as_deref() {
                let target_root = root_id(&w.key);
                let pkt_mp = money_price(packet).unwrap_or(f64::NAN);
                for r_idx in 0..funded_rows(packet) {
                    let ratio = funded_ratio(packet, r_idx).unwrap_or(0.0);
                    let own = funded_root(packet, r_idx);
                    let matched = if own != 0 {
                        own == target_root
                    } else {
                        w.object_item_id
                            .is_some_and(|oid| funded_item(packet, r_idx) == Some(f64::from(oid)))
                    };
                    if matched && ratio > 0.0 && ratio >= pkt_mp {
                        value_rate = ratio;
                        break;
                    }
                }
            }
        }
    }

    if let Some(ord) = ordinary.filter(|o| o.key == w.key) {
        Some(IntentRow {
            value_rate,
            ..ord.clone()
        })
    } else {
        Some(IntentRow {
            amount: l.amount,
            worth: l.unit_price,
            value_rate,
            value_hours: intent_row.value_hours * l.amount / intent_row.amount,
            ..intent_row
        })
    }
}

// ============================================================================
// Section C — FirstPriceEngine (`FirstPrice.js`)
// ============================================================================

/// Maximum spot-level hunt entries cached in `FirstPriceEngine` (`FirstPrice.MAX_HUNT_CACHE`).
pub const MAX_HUNT_CACHE: usize = 4096;

/// Maximum base hunt income entries cached in `FirstPriceEngine` (`FirstPrice.MAX_BASE_INCOME_CACHE`).
pub const MAX_BASE_INCOME_CACHE: usize = 512;

/// Maximum NPC share cache entries per spot (`FirstPrice.npcShare` cap).
pub const MAX_NPC_SHARE_PER_SPOT: usize = 256;

/// Maximum craft chain depth (`FirstPrice.MAX_CRAFT_DEPTH`).
pub const MAX_CRAFT_DEPTH: usize = 5;

/// Hard cycle/depth safety ceiling (`FirstPrice` guard).
pub const FIRST_PRICE_MAX_DEPTH: usize = 7;

/// Adena item ID excluded from first-price valuation.
pub const ADENA_ITEM_ID: u32 = 57;

const DEEP_BLUE_LEVEL_GAP: f64 = 9.0;
const DEEP_BLUE_PENALTY_PER_LEVEL: f64 = 9.0;
const DEEP_BLUE_CHANCE_DIVISOR: f64 = 3.0;
const MIN_DEEP_BLUE_CHANCE: f64 = 0.0001;

/// Equipment crystal grade (`C4EnchantRules.CRYSTAL_IDS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrystalRank {
    D,
    C,
    B,
    A,
    S,
}

impl CrystalRank {
    /// Returns the crystal item ID for this grade (`1458..=1462`).
    pub const fn crystal_id(self) -> u32 {
        match self {
            Self::D => 1458,
            Self::C => 1459,
            Self::B => 1460,
            Self::A => 1461,
            Self::S => 1462,
        }
    }

    /// Parses a rank string (`"d"`, `"D"`, ..., `"s"`, `"S"`).
    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "D" => Some(Self::D),
            "C" => Some(Self::C),
            "B" => Some(Self::B),
            "A" => Some(Self::A),
            "S" => Some(Self::S),
            _ => None,
        }
    }
}

/// Drop or spoil acquisition kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RewardKind {
    Drop,
    Spoil,
}

/// Valuation source classification returned by [`FirstPriceEngine::first_price`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstPriceSource {
    Drop,
    Craft,
    Crystal,
    Npc,
    Buyback,
}

/// Detailed breakdown produced by [`FirstPriceEngine::first_price`].
#[derive(Debug, Clone, PartialEq)]
pub enum FirstPriceDetails {
    Drop {
        kills: f64,
        hours: f64,
        spot_id: String,
        npc_id: u32,
        kind: RewardKind,
        level: u32,
    },
    Craft {
        materials: f64,
        labour: f64,
        crafter_level: u32,
    },
    Crystal {
        gear_id: u32,
    },
    Npc,
    Buyback,
}

/// Full result returned by [`FirstPriceEngine::first_price`].
#[derive(Debug, Clone, PartialEq)]
pub struct FirstPriceResult {
    pub price: f64,
    pub source: FirstPriceSource,
    pub details: FirstPriceDetails,
}

/// Revision stamps controlling `FirstPriceEngine` cache invalidation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RevisionStamp {
    pub sources_rev: u64,
    pub table_rev: u64,
    pub spots_rev: u64,
    pub npc_rev: u64,
    pub rates_rev: u64,
    pub consumables_rev: u64,
    pub catalog_rev: u64,
}

/// Server progression rate multipliers used by `FirstPriceEngine`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FirstPriceRates {
    pub drop: f64,
    pub spoil: f64,
    pub adena: f64,
    pub epic_drop: f64,
    pub shop_multiplier: f64,
}

impl Default for FirstPriceRates {
    fn default() -> Self {
        Self {
            drop: 1.0,
            spoil: 1.0,
            adena: 1.0,
            epic_drop: 1.0,
            shop_multiplier: 1.0,
        }
    }
}

/// Static item entry in [`FirstPriceCatalog`].
#[derive(Debug, Clone, PartialEq)]
pub struct FirstPriceItem {
    pub self_id: u32,
    pub base_price: f64,
    pub has_source: bool,
    pub is_no_grade_shot: bool,
    pub crystals: u32,
    pub crystal_rank: Option<CrystalRank>,
}

/// Recipe material requirement in [`FirstPriceRecipe`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecipeMaterial {
    pub self_id: u32,
    pub amount: f64,
}

/// Static recipe entry in [`FirstPriceCatalog`].
#[derive(Debug, Clone, PartialEq)]
pub struct FirstPriceRecipe {
    pub recipe_id: u32,
    pub product_id: u32,
    pub product_count: u32,
    pub level: u32,
    pub mp_cost: f64,
    pub allowed: bool,
    pub materials: Vec<RecipeMaterial>,
}

/// One NPC spawn entry within a hunting spot.
#[derive(Debug, Clone, PartialEq)]
pub struct SpotNpcEntry {
    pub self_id: u32,
    pub name: String,
    pub count: f64,
}

/// Hunting spot entry in [`FirstPriceCatalog`].
#[derive(Debug, Clone, PartialEq)]
pub struct FirstPriceSpot {
    pub id: String,
    pub raid_boss: bool,
    pub avg_level: f64,
    pub npc_entries: Vec<SpotNpcEntry>,
}

/// One item row inside a monster's drop or spoil group.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropItem {
    pub self_id: u32,
    pub chance: f64,
    pub min: f64,
    pub max: f64,
}

/// One categorized drop or spoil group on an NPC.
#[derive(Debug, Clone, PartialEq)]
pub struct DropGroup {
    pub overall: f64,
    pub epic: bool,
    pub has_adena: bool,
    pub items: Vec<DropItem>,
}

/// Static NPC drop/spoil table record.
#[derive(Debug, Clone, PartialEq)]
pub struct FirstPriceNpcReward {
    pub self_id: u32,
    pub name: String,
    pub npc_level: f64,
    pub protected_raid: bool,
    pub drops: Vec<DropGroup>,
    pub spoils: Vec<DropGroup>,
}

/// Role kills/level entry from `SpotValueTable`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotRoleStats {
    pub reference_level: u32,
    pub kills_per_hour: f64,
}

/// Base table-only hunt income entry for a character level (`BotHuntEfficiency.huntIncome`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HuntIncomeEntry {
    pub shot_key: u8,
    pub shots_cost: f64,
    pub potions_cost: f64,
    pub per_hour: f64,
    pub per_kill: f64,
}

/// Complete per-revision catalog snapshot consumed by [`FirstPriceEngine`].
#[derive(Debug, Clone, Default)]
pub struct FirstPriceCatalog {
    pub revisions: RevisionStamp,
    pub rates: FirstPriceRates,
    pub items: HashMap<u32, FirstPriceItem>,
    pub item_order: Vec<u32>,
    pub recipes: HashMap<u32, FirstPriceRecipe>,
    pub spots: Vec<FirstPriceSpot>,
    pub npc_rewards: Vec<FirstPriceNpcReward>,
    pub spot_roles: Vec<String>,
    pub spot_role_kills: HashMap<(String, String), SpotRoleStats>,
    pub npc_sell_prices: HashMap<u32, f64>,
    pub hunt_incomes: HashMap<u32, HuntIncomeEntry>,
    pub crafter_levels: HashMap<u32, u32>,
    pub crafter_mp_rates: HashMap<u32, f64>,
}

#[derive(Debug, Clone)]
struct SourceIndexRecord {
    spot_idx: usize,
    reward_idx: usize,
    kind: RewardKind,
    npc_level: f64,
}

#[derive(Debug, Clone, Copy)]
struct HuntSpotSummary {
    kills: f64,
    level: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BaseIncomeKey {
    level: u32,
    shot_key: u8,
    shots_bits: u64,
    potions_bits: u64,
}

#[derive(Debug, Clone, Copy)]
struct GearCrystalRef {
    gear_id: u32,
    crystals: u32,
}

#[derive(Debug, Clone, Copy)]
struct CachedPriceEntry {
    value: Option<f64>,
    cut: bool,
}

/// Converts seated rest duration in milliseconds (for 10,000 MP) to MP/second (`FirstPrice.seatedMpPerSecond`).
#[inline]
pub fn mp_per_second_from_rest_ms(rest_ms: f64) -> f64 {
    10_000.0 / js_max(rest_ms / 1000.0, 1.0)
}

/// C4 NPC shop sell price scaling (`NpcShopPriceScale.price`).
#[inline]
pub fn npc_shop_price_scale(base_price: f64, _multiplier: f64) -> f64 {
    let base = if base_price.is_finite() && base_price > 0.0 {
        base_price
    } else {
        0.0
    };
    if base == 0.0 {
        return 0.0;
    }
    js_max(js_round(base), 1.0)
}

#[inline]
fn deep_blue_params(npc_level: f64, killer_level: f64) -> (bool, f64, f64) {
    let highest = if killer_level.is_finite() && killer_level > 0.0 {
        killer_level
    } else {
        0.0
    };
    let npc = if npc_level.is_finite() && npc_level > 0.0 {
        npc_level
    } else {
        0.0
    };
    if npc == 0.0 || highest == 0.0 {
        return (false, 1.0, 0.0);
    }
    let gap = highest - npc;
    if gap < DEEP_BLUE_LEVEL_GAP {
        return (false, 1.0, 0.0);
    }
    let penalty_pct = (gap - (DEEP_BLUE_LEVEL_GAP - 1.0)) * DEEP_BLUE_PENALTY_PER_LEVEL;
    let mult = js_max((100.0 - penalty_pct) / 100.0, 0.0) / DEEP_BLUE_CHANCE_DIVISOR;
    (true, mult, MIN_DEEP_BLUE_CHANCE)
}

/// Evaluates `GearAcquisitionPlanner.itemDropYield` for an NPC reward record.
pub fn eval_item_drop_yield(
    reward: &FirstPriceNpcReward,
    item_id: u32,
    kind: RewardKind,
    npc_level: f64,
    killer_level: f64,
    rates: FirstPriceRates,
) -> f64 {
    let (db_active, db_mult, db_min_chance) = deep_blue_params(npc_level, killer_level);
    let mut expected_yield = 0.0;

    match kind {
        RewardKind::Spoil => {
            for group in &reward.spoils {
                let has_adena =
                    group.has_adena || group.items.iter().any(|it| it.self_id == ADENA_ITEM_ID);
                let base_rate = if has_adena { rates.adena } else { rates.spoil };
                let group_overall = if group.overall.is_finite() {
                    js_max(group.overall, 0.0)
                } else {
                    0.0
                };
                for item in &group.items {
                    if item.self_id != item_id {
                        continue;
                    }
                    let mut rate = base_rate;
                    if db_active {
                        rate *= db_mult;
                        if item.self_id == ADENA_ITEM_ID {
                            rate = if rates.drop > 0.0 {
                                rate / rates.drop
                            } else {
                                0.0
                            };
                        }
                    }
                    let base_chance = group_overall * js_max(item.chance, 0.0) / 100.0;
                    let scaled = if base_rate > 0.0 && base_chance > 0.0 {
                        js_max(
                            js_round(base_chance * rate * 10_000.0) / 10_000.0,
                            MIN_DEEP_BLUE_CHANCE,
                        )
                    } else {
                        0.0
                    };
                    let min_raw = if item.min.is_finite() && item.min != 0.0 {
                        item.min
                    } else {
                        1.0
                    };
                    let min_a = js_max(min_raw.floor(), 1.0);
                    let max_raw = if item.max.is_finite() && item.max != 0.0 {
                        item.max
                    } else {
                        min_a
                    };
                    let max_a = js_max(max_raw.floor(), min_a);
                    expected_yield += scaled / 100.0 * (min_a + max_a) / 2.0;
                }
            }
        }
        RewardKind::Drop => {
            for group in &reward.drops {
                if !group.items.iter().any(|it| it.self_id == item_id) {
                    continue;
                }
                let has_adena =
                    group.has_adena || group.items.iter().any(|it| it.self_id == ADENA_ITEM_ID);
                let base_rate = if group.epic {
                    rates.epic_drop
                } else if has_adena {
                    rates.adena
                } else {
                    rates.drop
                };
                let mut rate = base_rate;
                if db_active {
                    rate *= db_mult;
                    if has_adena {
                        rate = if rates.drop > 0.0 {
                            rate / rates.drop
                        } else {
                            0.0
                        };
                    }
                }
                let group_overall = if group.overall.is_finite() {
                    js_max(group.overall, 0.0)
                } else {
                    0.0
                };
                let scaled_group = group_overall * rate;
                let group_chance = js_min(js_max(scaled_group, db_min_chance), 100.0) / 100.0;

                let mut total_weight = 0.0;
                for cand in &group.items {
                    let bc = group_overall * js_max(cand.chance, 0.0) / 100.0;
                    total_weight += js_min(bc * base_rate, 100.0);
                }
                if total_weight <= 0.0 || total_weight.is_nan() {
                    continue;
                }

                let mut selected_yield = 0.0;
                for item in &group.items {
                    if item.self_id != item_id {
                        continue;
                    }
                    let bc = group_overall * js_max(item.chance, 0.0) / 100.0;
                    let w = js_min(bc * base_rate, 100.0);
                    let sel = w / total_weight;
                    let scaled_item = js_max(bc * base_rate, 100.0);
                    let min_a = if item.min.is_finite() {
                        js_max(item.min.floor(), 0.0)
                    } else {
                        0.0
                    };
                    let max_raw = if item.max.is_finite() && item.max != 0.0 {
                        item.max
                    } else {
                        min_a
                    };
                    let max_a = js_max(max_raw.floor(), min_a);
                    let exp_amt = (scaled_item / 100.0) * (min_a + max_a) / 2.0;
                    selected_yield += sel * exp_amt;
                }
                expected_yield += group_chance * selected_yield;
            }
        }
    }

    expected_yield
}

/// Stateful per-isolate revision-keyed first-price valuation engine (`FirstPrice.js`).
#[derive(Debug, Clone, Default)]
pub struct FirstPriceEngine {
    catalog: FirstPriceCatalog,
    source_index: HashMap<u32, Vec<SourceIndexRecord>>,
    source_index_rev: Option<(u64, u64)>,

    npc_share_cache: Vec<HashMap<String, f64>>,
    npc_share_spots_rev: Option<u64>,

    hunt_table_rev: Option<u64>,
    hunt_roles: Vec<String>,
    hunt_drop_cache: HashMap<String, Option<HuntSpotSummary>>,
    hunt_drop_order: VecDeque<String>,
    hunt_spoil_cache: HashMap<String, Option<HuntSpotSummary>>,
    hunt_spoil_order: VecDeque<String>,

    base_income_rev: Option<(u64, u64, u64, u64)>,
    base_income_cache: HashMap<BaseIncomeKey, HuntIncomeEntry>,
    base_income_order: VecDeque<BaseIncomeKey>,

    crafter_levels_cache: Option<HashMap<u32, u32>>,
    mp_per_second_cache: HashMap<u32, f64>,

    gear_by_crystal: Option<HashMap<u32, Vec<GearCrystalRef>>>,
    crystal_revision: Option<u64>,

    held: Option<RevisionStamp>,
    cache: HashMap<u32, CachedPriceEntry>,
    cut_cache: HashMap<u64, CachedPriceEntry>,
}

impl FirstPriceEngine {
    /// Creates an empty engine with default empty catalog.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an engine initialized with `catalog`.
    pub fn with_catalog(catalog: FirstPriceCatalog) -> Self {
        let mut engine = Self::new();
        engine.set_catalog(catalog);
        engine
    }

    /// Replaces the catalog snapshot; clears derived and revision-keyed caches so
    /// updated spot kills, incomes, or catalog entries take effect immediately.
    pub fn set_catalog(&mut self, catalog: FirstPriceCatalog) {
        self.catalog = catalog;
        self.source_index.clear();
        self.source_index_rev = None;
        self.npc_share_cache.clear();
        self.npc_share_spots_rev = None;
        self.hunt_table_rev = None;
        self.hunt_roles.clear();
        self.hunt_drop_cache.clear();
        self.hunt_drop_order.clear();
        self.hunt_spoil_cache.clear();
        self.hunt_spoil_order.clear();
        self.base_income_rev = None;
        self.base_income_cache.clear();
        self.base_income_order.clear();
        self.crafter_levels_cache = None;
        self.mp_per_second_cache.clear();
        self.gear_by_crystal = None;
        self.crystal_revision = None;
        self.held = None;
        self.cache.clear();
        self.cut_cache.clear();
    }

    /// Returns a reference to the active catalog snapshot.
    pub fn catalog(&self) -> &FirstPriceCatalog {
        &self.catalog
    }

    /// Clears all valuation and intermediate caches (`FirstPrice.resetCache`).
    pub fn reset_cache(&mut self) {
        self.cache.clear();
        self.cut_cache.clear();
        self.npc_share_cache.clear();
        self.npc_share_spots_rev = None;
        self.hunt_table_rev = None;
        self.hunt_roles.clear();
        self.hunt_drop_cache.clear();
        self.hunt_drop_order.clear();
        self.hunt_spoil_cache.clear();
        self.hunt_spoil_order.clear();
        self.base_income_rev = None;
        self.base_income_cache.clear();
        self.base_income_order.clear();
        self.crafter_levels_cache = None;
        self.mp_per_second_cache.clear();
        self.gear_by_crystal = None;
        self.crystal_revision = None;
        self.held = None;
    }

    /// Current cache entry counts `(cache_len, cut_cache_len, hunt_len, base_income_len)`.
    pub fn cache_counts(&self) -> (usize, usize, usize, usize) {
        (
            self.cache.len(),
            self.cut_cache.len(),
            self.hunt_drop_cache.len() + self.hunt_spoil_cache.len(),
            self.base_income_cache.len(),
        )
    }

    fn ensure_source_index(&mut self) {
        let rev = (self.catalog.revisions.spots_rev, self.catalog.revisions.sources_rev);
        if self.source_index_rev == Some(rev) {
            return;
        }
        self.source_index.clear();
        self.source_index_rev = Some(rev);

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
                    self.source_index
                        .entry(item_id)
                        .or_default()
                        .push(SourceIndexRecord {
                            spot_idx,
                            reward_idx,
                            kind: RewardKind::Drop,
                            npc_level,
                        });
                }
                for &item_id in &spoil_items {
                    self.source_index
                        .entry(item_id)
                        .or_default()
                        .push(SourceIndexRecord {
                            spot_idx,
                            reward_idx,
                            kind: RewardKind::Spoil,
                            npc_level,
                        });
                }
            }
        }
    }

    fn npc_share(&mut self, spot_idx: usize, reward_idx: usize) -> f64 {
        let spots_rev = self.catalog.revisions.spots_rev;
        if self.npc_share_spots_rev != Some(spots_rev)
            || self.npc_share_cache.len() != self.catalog.spots.len()
        {
            self.npc_share_cache = vec![HashMap::new(); self.catalog.spots.len()];
            self.npc_share_spots_rev = Some(spots_rev);
        }
        let Some(spot) = self.catalog.spots.get(spot_idx) else {
            return 0.0;
        };
        if spot.npc_entries.is_empty() {
            return 0.0;
        }
        let Some(reward) = self.catalog.npc_rewards.get(reward_idx) else {
            return 0.0;
        };
        let reward_id = reward.self_id;
        let reward_name = reward.name.trim().to_ascii_lowercase();
        let cache_key = format!("{reward_id}\0{reward_name}");

        if let Some(&cached) = self
            .npc_share_cache
            .get(spot_idx)
            .and_then(|m| m.get(&cache_key))
        {
            return cached;
        }

        let mut total = 0.0;
        let mut matched = 0.0;
        for entry in &spot.npc_entries {
            let count = if entry.count.is_finite() && entry.count > 1.0 {
                entry.count
            } else {
                1.0
            };
            total += count;
            if entry.self_id == reward_id
                || (!reward_name.is_empty()
                    && entry.name.trim().to_ascii_lowercase() == reward_name)
            {
                matched += count;
            }
        }
        let result = if total > 0.0 { matched / total } else { 0.0 };
        if let Some(m) = self.npc_share_cache.get_mut(spot_idx) {
            if m.len() < MAX_NPC_SHARE_PER_SPOT {
                m.insert(cache_key, result);
            }
        }
        result
    }

    fn hunt_for(&mut self, spot_id: &str, spoil: bool) -> Option<HuntSpotSummary> {
        let table_rev = self.catalog.revisions.table_rev;
        if self.hunt_table_rev != Some(table_rev) || self.hunt_roles != self.catalog.spot_roles {
            self.hunt_table_rev = Some(table_rev);
            self.hunt_roles = self.catalog.spot_roles.clone();
            self.hunt_drop_cache.clear();
            self.hunt_drop_order.clear();
            self.hunt_spoil_cache.clear();
            self.hunt_spoil_order.clear();
        }

        if spoil {
            if let Some(&cached) = self.hunt_spoil_cache.get(spot_id) {
                return cached;
            }
        } else if let Some(&cached) = self.hunt_drop_cache.get(spot_id) {
            return cached;
        }

        let mut kills = 0.0;
        let mut levels = 0.0;
        let mut count = 0usize;

        if spoil {
            let key = (spot_id.to_string(), "spoiler".to_string());
            if let Some(stats) = self.catalog.spot_role_kills.get(&key) {
                if stats.kills_per_hour > 0.0 {
                    kills += stats.kills_per_hour;
                    levels += f64::from(stats.reference_level);
                    count += 1;
                }
            }
        } else {
            for role in &self.hunt_roles {
                let key = (spot_id.to_string(), role.clone());
                if let Some(stats) = self.catalog.spot_role_kills.get(&key) {
                    if stats.kills_per_hour > 0.0 {
                        kills += stats.kills_per_hour;
                        levels += f64::from(stats.reference_level);
                        count += 1;
                    }
                }
            }
        }

        let value = if count > 0 {
            Some(HuntSpotSummary {
                kills: kills / (count as f64),
                level: js_max(js_round(levels / (count as f64)), 1.0) as u32,
            })
        } else {
            None
        };

        let (cache, order) = if spoil {
            (&mut self.hunt_spoil_cache, &mut self.hunt_spoil_order)
        } else {
            (&mut self.hunt_drop_cache, &mut self.hunt_drop_order)
        };
        if cache.len() >= MAX_HUNT_CACHE {
            if let Some(oldest) = order.pop_front() {
                cache.remove(&oldest);
            }
        }
        let owned_id = spot_id.to_string();
        order.push_back(owned_id.clone());
        cache.insert(owned_id, value);
        value
    }

    fn base_hunt_income(&mut self, level: u32) -> Option<HuntIncomeEntry> {
        let rev = (
            self.catalog.revisions.table_rev,
            self.catalog.revisions.rates_rev,
            self.catalog.revisions.consumables_rev,
            self.catalog.revisions.catalog_rev,
        );
        if self.base_income_rev != Some(rev) {
            self.base_income_rev = Some(rev);
            self.base_income_cache.clear();
            self.base_income_order.clear();
        }
        let entry = self.catalog.hunt_incomes.get(&level).copied()?;
        let key = BaseIncomeKey {
            level,
            shot_key: entry.shot_key,
            shots_bits: entry.shots_cost.to_bits(),
            potions_bits: entry.potions_cost.to_bits(),
        };
        if let Some(&cached) = self.base_income_cache.get(&key) {
            return Some(cached);
        }
        if self.base_income_cache.len() >= MAX_BASE_INCOME_CACHE {
            if let Some(oldest) = self.base_income_order.pop_front() {
                self.base_income_cache.remove(&oldest);
            }
        }
        self.base_income_order.push_back(key);
        self.base_income_cache.insert(key, entry);
        Some(entry)
    }

    fn within_walls(&self, item: &FirstPriceItem, mut price: f64, made: bool) -> f64 {
        let base = item.base_price;
        if base > 0.0 {
            let floor = npc_buy_price(base);
            let has_npc = self
                .catalog
                .npc_sell_prices
                .get(&item.self_id)
                .is_some_and(|p| p.is_finite());
            let open = made && !has_npc;
            let ceiling = if open {
                f64::INFINITY
            } else {
                npc_shop_price_scale(base, self.catalog.rates.shop_multiplier)
            };
            price = js_min(js_max(price, floor), ceiling);
        }
        js_max(js_round(price), 1.0)
    }

    fn drop_price(&mut self, id: u32, item: &FirstPriceItem) -> Option<FirstPriceResult> {
        self.ensure_source_index();
        let records = self.source_index.get(&id)?.clone();
        let rates = self.catalog.rates;

        struct BestDrop {
            per_hour: f64,
            per_kill: f64,
            level: u32,
            spot_id: String,
            npc_id: u32,
            kind: RewardKind,
        }
        let mut best: Option<BestDrop> = None;

        for rec in records {
            let Some(spot) = self.catalog.spots.get(rec.spot_idx) else {
                continue;
            };
            if spot.raid_boss {
                continue;
            }
            let spot_id = spot.id.clone();
            let share = self.npc_share(rec.spot_idx, rec.reward_idx);
            if share <= 0.0 || share.is_nan() {
                continue;
            }
            let Some(where_hunt) = self.hunt_for(&spot_id, rec.kind == RewardKind::Spoil) else {
                continue;
            };
            let Some(reward) = self.catalog.npc_rewards.get(rec.reward_idx) else {
                continue;
            };
            let npc_id = reward.self_id;
            let expected_yield = eval_item_drop_yield(
                reward,
                id,
                rec.kind,
                rec.npc_level,
                f64::from(where_hunt.level),
                rates,
            );
            let per_kill = share * expected_yield;
            let per_hour = where_hunt.kills * per_kill;
            if per_hour <= 0.0 || per_hour.is_nan() {
                continue;
            }
            if let Some(ref b) = best {
                if per_hour <= b.per_hour {
                    continue;
                }
            }
            best = Some(BestDrop {
                per_hour,
                per_kill,
                level: where_hunt.level,
                spot_id,
                npc_id,
                kind: rec.kind,
            });
        }

        let b = best?;
        let kills = 1.0 / b.per_kill;
        let hour = self.base_hunt_income(b.level)?;
        let price = self.within_walls(item, kills * hour.per_kill, false);
        let hours = if hour.per_hour > 0.0 {
            kills * hour.per_kill / hour.per_hour
        } else {
            0.0
        };
        Some(FirstPriceResult {
            price,
            source: FirstPriceSource::Drop,
            details: FirstPriceDetails::Drop {
                kills,
                hours,
                spot_id: b.spot_id,
                npc_id: b.npc_id,
                kind: b.kind,
                level: b.level,
            },
        })
    }

    fn crafter_level(&mut self, craft_level: u32) -> Option<u32> {
        if self.crafter_levels_cache.is_none() {
            self.crafter_levels_cache = Some(self.catalog.crafter_levels.clone());
        }
        let map = self.crafter_levels_cache.as_ref()?;
        let start = craft_level.max(1);
        for wanted in start..=10 {
            if let Some(&lvl) = map.get(&wanted) {
                return Some(lvl);
            }
        }
        None
    }

    fn seated_mp_per_second(&mut self, level: u32) -> Option<f64> {
        if let Some(&rate) = self.mp_per_second_cache.get(&level) {
            return Some(rate);
        }
        let rate = self.catalog.crafter_mp_rates.get(&level).copied()?;
        if !rate.is_finite() || rate <= 0.0 {
            return None;
        }
        self.mp_per_second_cache.insert(level, rate);
        Some(rate)
    }

    fn craft_price(
        &mut self,
        id: u32,
        item: &FirstPriceItem,
        depth: usize,
        visiting: &mut HashSet<u32>,
        cut: &mut bool,
    ) -> Option<FirstPriceResult> {
        let recipe = self.catalog.recipes.get(&id)?.clone();
        if !recipe.allowed {
            return None;
        }
        if depth >= MAX_CRAFT_DEPTH || depth >= FIRST_PRICE_MAX_DEPTH || visiting.contains(&id) {
            *cut = true;
            return None;
        }

        visiting.insert(id);
        let mut materials = 0.0;
        let mut failed = false;
        for mat in &recipe.materials {
            let npc_unit = self
                .catalog
                .npc_sell_prices
                .get(&mat.self_id)
                .copied()
                .filter(|p| p.is_finite());
            let unit = match npc_unit {
                Some(p) => Some(p),
                None => self.cached_first_price_inner(mat.self_id, depth + 1, visiting, cut),
            };
            let Some(u) = unit.filter(|&u| u > 0.0 && u.is_finite()) else {
                failed = true;
                break;
            };
            materials += u * js_max(mat.amount, 0.0);
        }
        visiting.remove(&id);

        if failed {
            return None;
        }
        let level = self.crafter_level(recipe.level)?;
        let mp_rate = self.seated_mp_per_second(level)?;
        let seconds = js_max(recipe.mp_cost, 0.0) / mp_rate;
        let hour = self.base_hunt_income(level)?;
        let labour = seconds / 3600.0 * hour.per_hour;
        let count = f64::from(recipe.product_count.max(1));
        let price = self.within_walls(item, (materials + labour) / count, true);
        Some(FirstPriceResult {
            price,
            source: FirstPriceSource::Craft,
            details: FirstPriceDetails::Craft {
                materials: materials / count,
                labour: labour / count,
                crafter_level: level,
            },
        })
    }

    fn crystal_sources(&mut self, id: u32) -> Vec<GearCrystalRef> {
        let rev = self.catalog.revisions.sources_rev;
        if self.gear_by_crystal.is_none() || self.crystal_revision != Some(rev) {
            self.crystal_revision = Some(rev);
            let mut map: HashMap<u32, Vec<GearCrystalRef>> = HashMap::new();
            let ordered_ids: Vec<u32> = if !self.catalog.item_order.is_empty() {
                self.catalog.item_order.clone()
            } else {
                let mut keys: Vec<u32> = self.catalog.items.keys().copied().collect();
                keys.sort_unstable();
                keys
            };
            for gear_id in ordered_ids {
                let Some(gear) = self.catalog.items.get(&gear_id) else {
                    continue;
                };
                if !gear.has_source || gear.crystals == 0 {
                    continue;
                }
                let Some(rank) = gear.crystal_rank else {
                    continue;
                };
                let crystal_id = rank.crystal_id();
                map.entry(crystal_id).or_default().push(GearCrystalRef {
                    gear_id,
                    crystals: gear.crystals,
                });
            }
            self.gear_by_crystal = Some(map);
        }
        self.gear_by_crystal
            .as_ref()
            .and_then(|m| m.get(&id))
            .cloned()
            .unwrap_or_default()
    }

    fn crystal_price(&mut self, id: u32, item: &FirstPriceItem) -> Option<FirstPriceResult> {
        let sources = self.crystal_sources(id);
        if sources.is_empty() {
            return None;
        }
        let mut best: Option<(f64, u32)> = None;
        for src in sources {
            let Some(gear_item) = self.catalog.items.get(&src.gear_id).cloned() else {
                continue;
            };
            let Some(drop) = self.drop_price(src.gear_id, &gear_item) else {
                continue;
            };
            let unit = drop.price / f64::from(src.crystals);
            if !unit.is_finite() {
                continue;
            }
            let best_less = match best {
                None => true,
                Some((best_unit, _)) => unit.total_cmp(&best_unit) == Ordering::Less,
            };
            if best_less {
                best = Some((unit, src.gear_id));
            }
        }
        let (best_unit, gear_id) = best?;
        let price = self.within_walls(item, best_unit, true);
        Some(FirstPriceResult {
            price,
            source: FirstPriceSource::Crystal,
            details: FirstPriceDetails::Crystal { gear_id },
        })
    }

    fn no_grade_shot_price(&self, item: &FirstPriceItem) -> Option<FirstPriceResult> {
        if !item.is_no_grade_shot {
            return None;
        }
        let npc = self
            .catalog
            .npc_sell_prices
            .get(&item.self_id)
            .copied()
            .filter(|p| p.is_finite())?;
        Some(FirstPriceResult {
            price: js_max(js_round(npc), 1.0),
            source: FirstPriceSource::Npc,
            details: FirstPriceDetails::Npc,
        })
    }

    fn price_of(
        &mut self,
        id: u32,
        depth: usize,
        visiting: &mut HashSet<u32>,
        cut: &mut bool,
    ) -> Option<FirstPriceResult> {
        if depth >= FIRST_PRICE_MAX_DEPTH {
            *cut = true;
            return None;
        }
        let item = self.catalog.items.get(&id)?.clone();
        if !item.has_source
            || id == ADENA_ITEM_ID
            || item.base_price <= 0.0
            || item.base_price.is_nan()
        {
            return None;
        }
        if let Some(res) = self.drop_price(id, &item) {
            return Some(res);
        }
        if let Some(res) = self.craft_price(id, &item, depth, visiting, cut) {
            return Some(res);
        }
        if let Some(res) = self.crystal_price(id, &item) {
            return Some(res);
        }
        if let Some(res) = self.no_grade_shot_price(&item) {
            return Some(res);
        }
        Some(FirstPriceResult {
            price: npc_buy_price(item.base_price),
            source: FirstPriceSource::Buyback,
            details: FirstPriceDetails::Buyback,
        })
    }

    fn drop_moved_inputs(&mut self) {
        let current = self.catalog.revisions;
        if self.held == Some(current) {
            return;
        }
        self.held = Some(current);
        self.cache.clear();
        self.cut_cache.clear();
    }

    fn cached_first_price_inner(
        &mut self,
        item_id: u32,
        depth: usize,
        visiting: &mut HashSet<u32>,
        parent_cut: &mut bool,
    ) -> Option<f64> {
        if depth == 0 {
            self.drop_moved_inputs();
        }
        let cut_key = u64::from(item_id) * 8 + (depth as u64);
        let kept = self
            .cache
            .get(&item_id)
            .copied()
            .or_else(|| if depth > 0 { self.cut_cache.get(&cut_key).copied() } else { None });
        if let Some(entry) = kept {
            if entry.cut {
                *parent_cut = true;
            }
            return entry.value;
        }
        let mut own_cut = false;
        let value = self
            .price_of(item_id, depth, visiting, &mut own_cut)
            .map(|r| r.price);
        if own_cut {
            *parent_cut = true;
        }
        let entry = CachedPriceEntry {
            value,
            cut: own_cut,
        };
        if own_cut && depth > 0 {
            self.cut_cache.insert(cut_key, entry);
        } else {
            self.cache.insert(item_id, entry);
        }
        value
    }

    /// Computes uncached full first-price breakdown for `item_id` (`FirstPrice.firstPrice`).
    pub fn first_price(&mut self, item_id: u32) -> Option<FirstPriceResult> {
        let mut visiting = HashSet::new();
        let mut cut = false;
        self.price_of(item_id, 0, &mut visiting, &mut cut)
    }

    /// Computes and caches the scalar first price for `item_id` (`FirstPrice.cachedFirstPrice`),
    /// invalidating automatically on catalog revision changes and keeping depth-cut entries isolated.
    pub fn cached_first_price(&mut self, item_id: u32) -> Option<f64> {
        let mut visiting = HashSet::new();
        let mut cut = false;
        self.cached_first_price_inner(item_id, 0, &mut visiting, &mut cut)
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    // ------------------------------------------------------------------------
    // Section A Tests — MarketBuyerWaitersEngine
    // ------------------------------------------------------------------------

    #[test]
    fn waiters_heap_priority_tie_break_and_cap() {
        let mut engine = MarketBuyerWaitersEngine::new();

        // Register 12 buyers for item 99 with equal budget: FIFO sequence tie-break.
        for id in 1..=12 {
            let res = engine.register(
                id,
                &[BuyerWant {
                    item_id: 99,
                    budget: 1500.0,
                }],
            );
            assert_eq!(res, RegisterResult { registered: 1, capped: false });
        }
        assert_eq!(engine.size(), WaitersSize { owners: 12, items: 1 });

        let first_five = engine.pop_wakes_for_price(99, 100.0, Some(900), WAKES_PER_RECORD);
        assert_eq!(
            first_five.iter().map(|c| c.owner_id).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5]
        );

        let next_five = engine.pop_wakes_for_price(99, 90.0, Some(900), WAKES_PER_RECORD);
        assert_eq!(
            next_five.iter().map(|c| c.owner_id).collect::<Vec<_>>(),
            vec![6, 7, 8, 9, 10]
        );

        // Higher budget jumps ahead of earlier lower-budget sequences.
        engine.register(
            50,
            &[BuyerWant {
                item_id: 99,
                budget: 5000.0,
            }],
        );
        // Excluded owner 51 stays in heap and does not consume a wake slot.
        engine.register(
            51,
            &[BuyerWant {
                item_id: 99,
                budget: 9000.0,
            }],
        );
        let top = engine.pop_wakes_for_price(99, 100.0, Some(51), WAKES_PER_RECORD);
        assert_eq!(
            top.iter().map(|c| c.owner_id).collect::<Vec<_>>(),
            vec![50, 11, 12]
        );
        assert!(engine.contains_owner(51));

        // Exceeding MAX_WANTS caps at 8 and reports capped = true; duplicate item keeps max budget.
        let mut many: Vec<BuyerWant> = (0..MAX_WANTS + 2)
            .map(|i| BuyerWant {
                item_id: 500 + i as u32,
                budget: 10.0,
            })
            .collect();
        many.push(BuyerWant {
            item_id: 500,
            budget: 99.0,
        });
        let cap_res = engine.register(200, &many);
        assert_eq!(
            cap_res,
            RegisterResult {
                registered: MAX_WANTS,
                capped: true
            }
        );
        assert_eq!(engine.owner_want_count(200), MAX_WANTS);
        let popped_500 = engine.pop_wakes_for_price(500, 95.0, None, 5);
        assert_eq!(popped_500.len(), 1);
        assert_eq!(popped_500[0].owner_id, 200);
        assert_eq!(popped_500[0].budget, 99.0);
    }

    #[test]
    fn waiters_restore_and_unregister_and_diff_record_offers() {
        let mut engine = MarketBuyerWaitersEngine::new();
        engine.register(
            1,
            &[
                BuyerWant {
                    item_id: 77,
                    budget: 1000.0,
                },
                BuyerWant {
                    item_id: 88,
                    budget: 1000.0,
                },
            ],
        );
        engine.register(
            2,
            &[BuyerWant {
                item_id: 77,
                budget: 1000.0,
            }],
        );

        let popped = engine.pop_wakes_for_price(77, 100.0, None, 1);
        assert_eq!(popped.len(), 1);
        assert_eq!(popped[0].owner_id, 1);

        // Refused wake restores with original sequence ahead of owner 2.
        engine.restore_waiters(&popped);
        let retry = engine.pop_wakes_for_price(77, 100.0, None, 2);
        assert_eq!(
            retry.iter().map(|c| c.owner_id).collect::<Vec<_>>(),
            vec![1, 2]
        );

        // Stale candidate after unregister is ignored on restore.
        engine.unregister(1);
        assert!(!engine.contains_owner(1));
        engine.restore_waiters(&[retry[0]]);
        assert!(!engine.contains_owner(1));

        // Diff record offers ignores non-SELL, unchanged, higher price, or lower count.
        let prev = vec![RecordLineSnapshot {
            line_id: 7,
            store_type: STORE_TYPE_SELL,
            self_id: 99,
            owner_id: 900,
            town: Some("Giran".to_string()),
            enchant: 0,
            count: 10.0,
            price: 100.0,
        }];
        let same_or_smaller = RecordSnapshot {
            owner_id: 900,
            store_type: STORE_TYPE_SELL,
            town: Some("Giran".to_string()),
            lines: vec![RecordLineSnapshot {
                line_id: 7,
                store_type: STORE_TYPE_SELL,
                self_id: 99,
                owner_id: 900,
                town: Some("Giran".to_string()),
                enchant: 0,
                count: 9.0,
                price: 100.0,
            }],
        };
        assert!(diff_record_offers(&same_or_smaller, &prev).is_empty());

        let cheaper = RecordSnapshot {
            owner_id: 900,
            store_type: STORE_TYPE_SELL,
            town: Some("Giran".to_string()),
            lines: vec![
                RecordLineSnapshot {
                    line_id: 7,
                    store_type: STORE_TYPE_SELL,
                    self_id: 99,
                    owner_id: 900,
                    town: Some("Giran".to_string()),
                    enchant: 0,
                    count: 9.0,
                    price: 90.0,
                },
                RecordLineSnapshot {
                    line_id: 8,
                    store_type: STORE_TYPE_SELL,
                    self_id: 99,
                    owner_id: 900,
                    town: Some("Giran".to_string()),
                    enchant: 0,
                    count: 5.0,
                    price: 85.0,
                },
            ],
        };
        assert_eq!(
            diff_record_offers(&cheaper, &prev),
            vec![PriceOffer {
                item_id: 99,
                price: 85.0
            }]
        );
    }

    // ------------------------------------------------------------------------
    // Section B Tests — TradeIntent Core
    // ------------------------------------------------------------------------

    #[test]
    fn trade_intent_certificate_roundtrip_and_errors() {
        let keys = [
            "power:101:7",
            "stock:shots",
            "stock:potions",
            "stock:scrolls",
            "book:123",
            "enchant:123:4",
            "sa:123:555",
            "henna:10",
            "status:101",
            "resale:101",
            "production:45",
        ];
        for key in keys {
            let input = EncodeCertificateInput {
                item_id: 202.0,
                amount: 6.0,
                price: 11.0,
                key: key.to_string(),
                recipe_id: 301.0,
                value_hours: 2.0,
                value_rate: 0.01,
            };
            let encoded = encode_certificate(&input).unwrap();
            let decoded = decode_certificate(&encoded).unwrap();
            assert_eq!(decoded.key, key);
            assert_eq!(decoded.item_id, 202);
            assert_eq!(decoded.amount, 6);
            assert_eq!(decoded.price, 11);
            assert_eq!(decoded.recipe_id, 301);
            assert_eq!(decoded.value_hours, 2.0);
            assert_eq!(decoded.value_rate, 0.01);
        }

        // Exact error strings
        assert_eq!(
            root_tuple("unknown:1").unwrap_err().as_str(),
            "trade_intent_unknown_root"
        );
        for bad_root in ["stock:food", "power:1", "book:1:2", "power:NaN:7"] {
            assert_eq!(
                root_tuple(bad_root).unwrap_err().as_str(),
                "trade_intent_invalid_root",
                "bad root {bad_root}"
            );
        }
        assert_eq!(
            root_key(2, 4, 0).unwrap_err().as_str(),
            "trade_intent_invalid_root"
        );
        assert_eq!(
            root_key(3, 100, 5).unwrap_err().as_str(),
            "trade_intent_invalid_root"
        );

        // Invalid certificate lengths, values, and safe-integer overflow on amount * price
        assert_eq!(
            decode_certificate(&[1.0, 2.0]).unwrap_err().as_str(),
            "trade_intent_invalid_certificate"
        );
        assert_eq!(
            decode_certificate(&[
                202.0,
                1_000_000_000.0,
                10_000_000.0,
                3.0,
                123.0,
                0.0,
                0.0,
                1.0,
                0.01
            ])
            .unwrap_err()
            .as_str(),
            "trade_intent_invalid_certificate"
        );
        for bad_f in [f64::NAN, f64::INFINITY, -1.0] {
            assert_eq!(
                encode_certificate(&EncodeCertificateInput {
                    item_id: 1.0,
                    amount: 1.0,
                    price: 1.0,
                    key: "book:1".to_string(),
                    recipe_id: 0.0,
                    value_hours: bad_f,
                    value_rate: 1.0,
                })
                .unwrap_err()
                .as_str(),
                "trade_intent_invalid_certificate"
            );
        }
    }

    #[test]
    fn trade_intent_wish_rows_watch_rows_and_meeting_purchase() {
        let leaf_node = |source_type: Option<&str>,
                         quoted: bool,
                         executable: bool,
                         count: f64,
                         unit_price: f64,
                         town: Option<&str>| WishPlanNode {
            missing_amount: count,
            kind: "buy".to_string(),
            source_type: source_type.map(str::to_string),
            quoted,
            executable,
            unit_price,
            available_units: if executable { count } else { 0.0 },
            town: town.map(str::to_string),
            ..Default::default()
        };

        // Node 0: leaf for item 202 (afk quoted at 1459 in Dion, missing 10, avail 2)
        let mut leaf_202 = leaf_node(Some("afk"), true, true, 10.0, 1459.0, Some("Dion"));
        leaf_202.available_units = 2.0;
        // Node 1: root wrapper for power:101:7 -> item:202
        let root_plan = WishPlanNode {
            missing_amount: 1.0,
            requirements: vec![WishRequirement {
                key: "item:202".to_string(),
                amount: 10.0,
                plan_idx: Some(0),
            }],
            ..Default::default()
        };
        // Node 2: native NPC leaf for item 300
        let npc_leaf = leaf_node(Some("npc"), true, true, 1.0, 100.0, Some("Giran"));
        // Node 3: craft alternative intentionPath on node 2 -> item 202
        let craft_alt = WishPlanNode {
            kind: "craft".to_string(),
            recipe_id: 301,
            missing_amount: 1.0,
            requirements: vec![WishRequirement {
                key: "item:202".to_string(),
                amount: 6.0,
                plan_idx: Some(4),
            }],
            ..Default::default()
        };
        let mat_202 = leaf_node(None, false, false, 6.0, 0.0, None);
        let mut npc_with_alt = npc_leaf.clone();
        npc_with_alt.intention_path_idx = Some(3);
        let alt_root_plan = WishPlanNode {
            missing_amount: 1.0,
            requirements: vec![WishRequirement {
                key: "item:300".to_string(),
                amount: 1.0,
                plan_idx: Some(5),
            }],
            ..Default::default()
        };

        let nodes = vec![leaf_202, root_plan, npc_leaf, craft_alt, mat_202, npc_with_alt, alt_root_plan];
        let wish1 = WishEntry {
            key: "power:101:7".to_string(),
            has_object_target: true,
            object_item_id: Some(202),
            object_kind: None,
            object_amount: 1.0,
            value_hours: 1.0,
            ratio: 1.0 / 90155.0,
            funded: true,
            supported: true,
            resolved: true,
            price: 14590.0,
            reserved: 0.0,
            plan_idx: Some(1),
        };
        let wish2 = WishEntry {
            key: "henna:501".to_string(),
            has_object_target: true,
            object_item_id: Some(300),
            object_kind: None,
            object_amount: 1.0,
            value_hours: 1.0,
            ratio: 0.1,
            funded: true,
            supported: true,
            resolved: true,
            price: 100.0,
            reserved: 0.0,
            plan_idx: Some(6),
        };

        let mut worth = HashMap::new();
        worth.insert(202, 378.0);
        worth.insert(300, 100.0);

        // NPC finished-good purchase is omitted while craft alternative traverses its inputs.
        let alt_rows = watch_rows(&[wish2], &nodes, &worth).unwrap();
        assert_eq!(alt_rows.len(), 1);
        assert_eq!(alt_rows[0].item_id, 202);
        assert_eq!(alt_rows[0].amount, 6.0);
        assert_eq!(alt_rows[0].recipe_id, 301);

        // Selected funded AFK quote authorizes meeting purchase for its finite selected units.
        let net = WishNetworkSnapshot {
            quantity_prepared: true,
            money_price: 0.001,
            hour_adena: 90155.0,
            queue: vec![wish1.clone()],
            gap: None,
            activity: Some(NetworkActivityLeaf {
                kind: "buy".to_string(),
                activity: "shopping".to_string(),
                source_type: Some("afk".to_string()),
                quoted: true,
                executable: true,
                item_id: 202,
                town: Some("Dion".to_string()),
                amount: 2.0,
                unit_price: 1459.0,
                available_units: 2.0,
                value_hours: 0.2,
                root_key: "power:101:7".to_string(),
            }),
        };
        let standing = prepared_project(&net, &nodes, &worth, 40, None).unwrap();
        assert_eq!(standing[0].worth, 378.0);
        let terms = MeetingOfferTerms {
            self_id: 202,
            count: 2.0,
            price: 1459.0,
            town: "Dion".to_string(),
            enchant: 0,
        };
        let agreed = meeting_purchase(&net, &nodes, &standing, &terms, None).unwrap();
        assert_eq!(agreed.amount, 2.0);
        assert_eq!(agreed.worth, 1459.0);
        assert!((agreed.value_hours - 0.2).abs() < 1e-12);

        // Native packet override uses same goal's funded bucket.
        let state = MeetingStateSlice {
            wish_focus_first: Some("power:101:7".to_string()),
            money_packet: Some(vec![100.0, 0.01, 0.0, 0.0, 0.01, 20000.0, 202.0]),
        };
        let agreed_with_pkt =
            meeting_purchase(&net, &nodes, &standing, &terms, Some(&state)).unwrap();
        assert_eq!(agreed_with_pkt.value_rate, 0.01);

        // Unmatched town or higher price is rejected.
        let bad_town = MeetingOfferTerms {
            town: "Giran".to_string(),
            ..terms.clone()
        };
        assert!(meeting_purchase(&net, &nodes, &standing, &bad_town, None).is_none());

        // meetingTerms selects lowest valueRate certificate for the side and uses root_id().
        let cert_high = encode_certificate(&EncodeCertificateInput {
            item_id: 202.0,
            amount: 2.0,
            price: 100.0,
            key: "power:101:7".to_string(),
            recipe_id: 0.0,
            value_hours: 1.0,
            value_rate: 0.05,
        })
        .unwrap()
        .to_vec();
        let cert_low = encode_certificate(&EncodeCertificateInput {
            item_id: 202.0,
            amount: 2.0,
            price: 100.0,
            key: "book:123".to_string(),
            recipe_id: 0.0,
            value_hours: 1.0,
            value_rate: 0.01,
        })
        .unwrap()
        .to_vec();
        let m_terms = meeting_terms(
            &[
                MeetingLineInput {
                    payer: 1,
                    certificate: Some(cert_high),
                },
                MeetingLineInput {
                    payer: 1,
                    certificate: Some(cert_low),
                },
                MeetingLineInput {
                    payer: 2,
                    certificate: None,
                },
            ],
            1,
        )
        .unwrap();
        assert_eq!(m_terms.r, 0.01);
        assert_eq!(m_terms.root, Some(root_id("book:123")));
        let empty_terms = meeting_terms(&[], 1).unwrap();
        assert_eq!(empty_terms.r, f64::INFINITY);
        assert_eq!(empty_terms.root, None);
    }

    // ------------------------------------------------------------------------
    // Section C Tests — FirstPriceEngine
    // ------------------------------------------------------------------------

    fn make_sample_catalog() -> FirstPriceCatalog {
        let mut items = HashMap::new();
        let mut item_order = Vec::new();
        let mut add_item = |it: FirstPriceItem| {
            item_order.push(it.self_id);
            items.insert(it.self_id, it);
        };

        // 57: Adena (excluded)
        add_item(FirstPriceItem {
            self_id: 57,
            base_price: 1.0,
            has_source: true,
            is_no_grade_shot: false,
            crystals: 0,
            crystal_rank: None,
        });
        // 1924: Dropped item (base price 10000 -> buyback 5000, NPC ceiling 10000)
        add_item(FirstPriceItem {
            self_id: 1924,
            base_price: 10_000.0,
            has_source: true,
            is_no_grade_shot: false,
            crystals: 0,
            crystal_rank: None,
        });
        // 220: D-grade gear dropping from mob 207, breaks into 743 D crystals
        add_item(FirstPriceItem {
            self_id: 220,
            base_price: 500_000.0,
            has_source: true,
            is_no_grade_shot: false,
            crystals: 743,
            crystal_rank: Some(CrystalRank::D),
        });
        // 1458: Crystal D-grade (no NPC sell -> open ceiling)
        add_item(FirstPriceItem {
            self_id: 1458,
            base_price: 500.0,
            has_source: true,
            is_no_grade_shot: false,
            crystals: 0,
            crystal_rank: None,
        });
        // 1864: Stem (craft material bought from NPC at 100)
        add_item(FirstPriceItem {
            self_id: 1864,
            base_price: 100.0,
            has_source: true,
            is_no_grade_shot: false,
            crystals: 0,
            crystal_rank: None,
        });
        // 1463: Soulshot D-grade (crafted, no NPC sell -> open ceiling)
        add_item(FirstPriceItem {
            self_id: 1463,
            base_price: 10.0,
            has_source: true,
            is_no_grade_shot: false,
            crystals: 0,
            crystal_rank: None,
        });
        // 1835: Soulshot No-Grade (NPC shot)
        add_item(FirstPriceItem {
            self_id: 1835,
            base_price: 10.0,
            has_source: true,
            is_no_grade_shot: true,
            crystals: 0,
            crystal_rank: None,
        });
        // 1804: Unsourced recipe / fallback buyback
        add_item(FirstPriceItem {
            self_id: 1804,
            base_price: 400.0,
            has_source: true,
            is_no_grade_shot: false,
            crystals: 0,
            crystal_rank: None,
        });
        // 9001..=9007: 7-item craft depth chain (chain[0] -> ... -> chain[6])
        for id in 9001..=9007 {
            add_item(FirstPriceItem {
                self_id: id,
                base_price: 100.0,
                has_source: true,
                is_no_grade_shot: false,
                crystals: 0,
                crystal_rank: None,
            });
        }

        let mut recipes = HashMap::new();
        // D-shot recipe: uses 1x 1458 (Crystal D) + 10x 1864 (Stem), makes 100 shots, mp=60
        recipes.insert(
            1463,
            FirstPriceRecipe {
                recipe_id: 10,
                product_id: 1463,
                product_count: 100,
                level: 2,
                mp_cost: 60.0,
                allowed: true,
                materials: vec![
                    RecipeMaterial {
                        self_id: 1458,
                        amount: 1.0,
                    },
                    RecipeMaterial {
                        self_id: 1864,
                        amount: 10.0,
                    },
                ],
            },
        );
        // Depth chain: 9001 -> 9002 -> 9003 -> 9004 -> 9005 -> 9006 -> 9007
        for id in 9001..=9006 {
            recipes.insert(
                id,
                FirstPriceRecipe {
                    recipe_id: id,
                    product_id: id,
                    product_count: 1,
                    level: 1,
                    mp_cost: 0.0,
                    allowed: true,
                    materials: vec![RecipeMaterial {
                        self_id: id + 1,
                        amount: 2.0,
                    }],
                },
            );
        }

        let spots = vec![
            FirstPriceSpot {
                id: "S1".to_string(),
                raid_boss: false,
                avg_level: 18.0,
                npc_entries: vec![
                    SpotNpcEntry {
                        self_id: 39,
                        name: "Scavenger Wererat".to_string(),
                        count: 3.0,
                    },
                    SpotNpcEntry {
                        self_id: 40,
                        name: "Sukar Wererat".to_string(),
                        count: 1.0,
                    },
                ],
            },
            FirstPriceSpot {
                id: "S2".to_string(),
                raid_boss: false,
                avg_level: 26.0,
                npc_entries: vec![SpotNpcEntry {
                    self_id: 207,
                    name: "Ol Mahum Guerilla".to_string(),
                    count: 1.0,
                }],
            },
        ];

        let npc_rewards = vec![
            FirstPriceNpcReward {
                self_id: 39,
                name: "Scavenger Wererat".to_string(),
                npc_level: 18.0,
                protected_raid: false,
                drops: vec![DropGroup {
                    overall: 10.0,
                    epic: false,
                    has_adena: false,
                    items: vec![DropItem {
                        self_id: 1924,
                        chance: 100.0,
                        min: 1.0,
                        max: 1.0,
                    }],
                }],
                spoils: vec![],
            },
            FirstPriceNpcReward {
                self_id: 207,
                name: "Ol Mahum Guerilla".to_string(),
                npc_level: 26.0,
                protected_raid: false,
                drops: vec![DropGroup {
                    overall: 0.1,
                    epic: false,
                    has_adena: false,
                    items: vec![DropItem {
                        self_id: 220,
                        chance: 100.0,
                        min: 1.0,
                        max: 1.0,
                    }],
                }],
                spoils: vec![],
            },
        ];

        let mut spot_role_kills = HashMap::new();
        spot_role_kills.insert(
            ("S1".to_string(), "dps".to_string()),
            SpotRoleStats {
                reference_level: 24,
                kills_per_hour: 120.0,
            },
        );
        spot_role_kills.insert(
            ("S2".to_string(), "dps".to_string()),
            SpotRoleStats {
                reference_level: 26,
                kills_per_hour: 100.0,
            },
        );

        let mut npc_sell_prices = HashMap::new();
        npc_sell_prices.insert(1864, 100.0);
        npc_sell_prices.insert(1835, 7.0);

        let mut hunt_incomes = HashMap::new();
        hunt_incomes.insert(
            24,
            HuntIncomeEntry {
                shot_key: 1,
                shots_cost: 7.0,
                potions_cost: 50.0,
                per_hour: 60_000.0,
                per_kill: 600.0,
            },
        );
        hunt_incomes.insert(
            26,
            HuntIncomeEntry {
                shot_key: 1,
                shots_cost: 7.0,
                potions_cost: 50.0,
                per_hour: 74_300.0,
                per_kill: 743.0,
            },
        );
        hunt_incomes.insert(
            20,
            HuntIncomeEntry {
                shot_key: 1,
                shots_cost: 7.0,
                potions_cost: 50.0,
                per_hour: 36_000.0,
                per_kill: 300.0,
            },
        );
        hunt_incomes.insert(
            5,
            HuntIncomeEntry {
                shot_key: 0,
                shots_cost: 0.0,
                potions_cost: 50.0,
                per_hour: 3_600.0,
                per_kill: 30.0,
            },
        );

        let mut crafter_levels = HashMap::new();
        crafter_levels.insert(1, 5);
        crafter_levels.insert(2, 20);

        let mut crafter_mp_rates = HashMap::new();
        crafter_mp_rates.insert(5, 5.0);
        crafter_mp_rates.insert(20, 10.0);

        FirstPriceCatalog {
            revisions: RevisionStamp {
                sources_rev: 1,
                table_rev: 1,
                spots_rev: 1,
                npc_rev: 1,
                rates_rev: 1,
                consumables_rev: 1,
                catalog_rev: 1,
            },
            rates: FirstPriceRates::default(),
            items,
            item_order,
            recipes,
            spots,
            npc_rewards,
            spot_roles: vec!["dps".to_string()],
            spot_role_kills,
            npc_sell_prices,
            hunt_incomes,
            crafter_levels,
            crafter_mp_rates,
        }
    }

    #[test]
    fn first_price_drop_craft_crystal_npc_buyback_and_walls() {
        let mut engine = FirstPriceEngine::with_catalog(make_sample_catalog());

        // Adena has no first price
        assert!(engine.first_price(57).is_none());

        // Drop item 1924: share = 3/4 = 0.75, yield = 0.1, per_kill = 0.075, kills = 1/0.075 = 13.3333...
        // raw price = 13.3333 * 600 = 8000 (inside [5000, 10000])
        let drop = engine.first_price(1924).unwrap();
        assert_eq!(drop.source, FirstPriceSource::Drop);
        assert_eq!(drop.price, 8000.0);

        // Gear 220 drop: share = 1.0, yield = 0.001, kills = 1000, raw = 743,000 -> clamped to ceiling 500,000
        let gear = engine.first_price(220).unwrap();
        assert_eq!(gear.source, FirstPriceSource::Drop);
        assert_eq!(gear.price, 500_000.0);

        // Crystal 1458 from gear 220: 500,000 / 743 = 672.947... -> rounded 673 (no NPC ceiling!)
        let crystal = engine.first_price(1458).unwrap();
        assert_eq!(crystal.source, FirstPriceSource::Crystal);
        assert_eq!(crystal.price, 673.0);

        // Crafted D-shot 1463: materials = 673 + 10*100 = 1673; seconds = 60/10 = 6s;
        // labour = 6/3600 * 36000 = 60; total = 1733 / 100 = 17.33 -> rounded 17 (above buyback 5, open ceiling!)
        let shot_d = engine.first_price(1463).unwrap();
        assert_eq!(shot_d.source, FirstPriceSource::Craft);
        assert_eq!(shot_d.price, 17.0);

        // No-grade shot 1835: NPC price 7
        let ng_shot = engine.first_price(1835).unwrap();
        assert_eq!(ng_shot.source, FirstPriceSource::Npc);
        assert_eq!(ng_shot.price, 7.0);

        // Buyback fallback 1804: base 400 -> 200
        let bb = engine.first_price(1804).unwrap();
        assert_eq!(bb.source, FirstPriceSource::Buyback);
        assert_eq!(bb.price, 200.0);
    }

    #[test]
    fn first_price_depth_cut_isolation_cycle_guard_and_revision_invalidation() {
        let mut engine = FirstPriceEngine::with_catalog(make_sample_catalog());

        // Chain 9001 -> ... -> 9006 -> 9007 (each x2).
        // Asking top 9001 hits MAX_CRAFT_DEPTH=5 at 9006, which cuts to buyback (50).
        // Asking 9006 directly at depth=0 must NOT reuse the cut price from cut_cache:
        // 9007 buyback = 50 -> 9006 = 2 * 50 = 100!
        let _top = engine.cached_first_price(9001).unwrap();
        let full_9006 = engine.cached_first_price(9006).unwrap();
        assert_eq!(full_9006, 100.0);
        assert_eq!(full_9006, engine.first_price(9006).unwrap().price);

        // Cycle guard: 9007 -> 9001 creates a craft cycle; terminates cleanly without overflow.
        let mut cyc_cat = make_sample_catalog();
        cyc_cat.recipes.insert(
            9007,
            FirstPriceRecipe {
                recipe_id: 9007,
                product_id: 9007,
                product_count: 1,
                level: 1,
                mp_cost: 0.0,
                allowed: true,
                materials: vec![RecipeMaterial {
                    self_id: 9001,
                    amount: 1.0,
                }],
            },
        );
        engine.set_catalog(cyc_cat);
        let cyc_price = engine.first_price(9001).unwrap().price;
        assert!(cyc_price >= 50.0);

        // Revision invalidation drops cached values when table_rev moves.
        let mut rev_cat = make_sample_catalog();
        rev_cat.revisions.table_rev = 2;
        if let Some(h) = rev_cat.hunt_incomes.get_mut(&24) {
            h.per_kill = 375.0; // kills=13.333 * 375 = 5000 (buyback floor)
        }
        engine.set_catalog(rev_cat);
        assert_eq!(engine.cached_first_price(1924), Some(5000.0));
    }

    #[test]
    fn first_price_x10_npc_shop_ceiling_stays_at_x1() {
        assert_eq!(npc_shop_price_scale(0.0, 10.0), 0.0);
        assert_eq!(npc_shop_price_scale(-5.0, 10.0), 0.0);
        assert_eq!(npc_shop_price_scale(f64::NAN, 10.0), 0.0);
        assert_eq!(npc_shop_price_scale(0.1, 10.0), 1.0);
        assert_eq!(npc_shop_price_scale(10.0, 10.0), 10.0);

        let mut cat = make_sample_catalog();
        cat.rates.shop_multiplier = 10.0;
        // Crafted item 8801 (base_price = 10) from 1x material 8802 (NPC price = 95, mp_cost = 0).
        cat.items.insert(
            8801,
            FirstPriceItem {
                self_id: 8801,
                base_price: 10.0,
                has_source: true,
                is_no_grade_shot: false,
                crystals: 0,
                crystal_rank: None,
            },
        );
        cat.items.insert(
            8802,
            FirstPriceItem {
                self_id: 8802,
                base_price: 95.0,
                has_source: true,
                is_no_grade_shot: false,
                crystals: 0,
                crystal_rank: None,
            },
        );
        cat.npc_sell_prices.insert(8802, 95.0);
        cat.recipes.insert(
            8801,
            FirstPriceRecipe {
                recipe_id: 8801,
                product_id: 8801,
                product_count: 1,
                level: 1,
                mp_cost: 0.0,
                allowed: true,
                materials: vec![RecipeMaterial {
                    self_id: 8802,
                    amount: 1.0,
                }],
            },
        );

        let mut engine = FirstPriceEngine::with_catalog(cat.clone());
        let open = engine.first_price(8801).unwrap();
        assert_eq!(open.source, FirstPriceSource::Craft);
        assert_eq!(open.price, 95.0);

        cat.npc_sell_prices.insert(8801, 10.0);
        cat.revisions.npc_rev += 1;
        engine.set_catalog(cat);
        let capped = engine.first_price(8801).unwrap();
        assert_eq!(capped.source, FirstPriceSource::Craft);
        assert_eq!(capped.price, 10.0);
    }

    #[test]
    fn nan_propagation_matches_js_min_max_in_trade_intent() {
        // 1) plan.available_units = f64::NAN produces quote: None (positive control: finite gives Some)
        let mut leaf_nan = WishPlanNode {
            missing_amount: 5.0,
            kind: "buy".to_string(),
            source_type: Some("afk".to_string()),
            quoted: true,
            executable: true,
            unit_price: 100.0,
            available_units: f64::NAN,
            town: Some("Dion".to_string()),
            ..Default::default()
        };
        let root_plan = WishPlanNode {
            missing_amount: 1.0,
            requirements: vec![WishRequirement {
                key: "item:202".to_string(),
                amount: 5.0,
                plan_idx: Some(0),
            }],
            ..Default::default()
        };
        let wish = WishEntry {
            key: "power:101:7".to_string(),
            has_object_target: true,
            object_item_id: Some(202),
            object_kind: None,
            object_amount: 1.0,
            value_hours: 1.0,
            ratio: 0.01,
            funded: true,
            supported: true,
            resolved: true,
            price: 500.0,
            reserved: 0.0,
            plan_idx: Some(1),
        };
        let worth = HashMap::new();
        let rows_nan = wish_rows(&wish, &[leaf_nan.clone(), root_plan.clone()], &worth, false);
        assert_eq!(rows_nan.len(), 1);
        assert!(rows_nan[0].quote.is_none());

        leaf_nan.available_units = 3.0;
        let rows_ok = wish_rows(&wish, &[leaf_nan, root_plan], &worth, false);
        assert_eq!(rows_ok[0].quote.as_ref().map(|q| q.amount), Some(3.0));

        // 2) spendable = f64::NAN in shot_recipe_cap propagates NaN instead of returning max_spend
        let demand = ShotRecipeDemand {
            item_id: 1805,
            recipe_id: 10,
            max_spend: 5000.0,
            batches: 1,
            input_cash: 100.0,
        };
        let recipe = ShotRecipeInfo {
            recipe_id: 10,
            recipe_item_id: 1805,
            product_id: 1463,
            product_count: 100,
        };
        assert!(shot_recipe_cap(Some(&demand), Some(&recipe), 1805, f64::NAN).is_nan());
        assert_eq!(shot_recipe_cap(Some(&demand), Some(&recipe), 1805, 1000.0), 900.0);

        // 3) NaN share in child propagation stops propagation instead of propagating 100%
        let child_leaf = WishPlanNode {
            missing_amount: 2.0,
            kind: "buy".to_string(),
            ..Default::default()
        };
        let exec_nan = WishPlanNode {
            missing_amount: 1.0,
            available_units: f64::NAN,
            requirements: vec![WishRequirement {
                key: "item:303".to_string(),
                amount: 2.0,
                plan_idx: Some(0),
            }],
            ..Default::default()
        };
        let parent_craft = WishPlanNode {
            missing_amount: 1.0,
            kind: "craft".to_string(),
            execution_idx: Some(1),
            ..Default::default()
        };
        let parent_root = WishPlanNode {
            missing_amount: 1.0,
            requirements: vec![WishRequirement {
                key: "item:202".to_string(),
                amount: 1.0,
                plan_idx: Some(2),
            }],
            ..Default::default()
        };
        let craft_wish = WishEntry {
            plan_idx: Some(3),
            ..wish
        };
        let prop_nan = wish_rows(
            &craft_wish,
            &[child_leaf.clone(), exec_nan.clone(), parent_craft.clone(), parent_root.clone()],
            &worth,
            false,
        );
        assert!(prop_nan.iter().all(|r| r.item_id != 303));

        let mut exec_ok = exec_nan;
        exec_ok.available_units = 1.0;
        let prop_ok = wish_rows(
            &craft_wish,
            &[child_leaf, exec_ok, parent_craft, parent_root],
            &worth,
            false,
        );
        assert!(prop_ok.iter().any(|r| r.item_id == 303));
    }

    #[test]
    fn prepared_project_validates_all_roots_and_respects_zero_limit() {
        let leaf = WishPlanNode {
            missing_amount: 1.0,
            kind: "buy".to_string(),
            ..Default::default()
        };
        let root_a = WishPlanNode {
            missing_amount: 1.0,
            requirements: vec![WishRequirement {
                key: "item:201".to_string(),
                amount: 1.0,
                plan_idx: Some(0),
            }],
            ..Default::default()
        };
        let root_b = WishPlanNode {
            missing_amount: 1.0,
            requirements: vec![WishRequirement {
                key: "item:202".to_string(),
                amount: 1.0,
                plan_idx: Some(0),
            }],
            ..Default::default()
        };
        let nodes = vec![leaf, root_a, root_b];
        let wish_a = WishEntry {
            key: "power:101:7".to_string(),
            has_object_target: true,
            object_item_id: Some(201),
            object_kind: None,
            object_amount: 1.0,
            value_hours: 1.0,
            ratio: 0.1,
            funded: true,
            supported: true,
            resolved: true,
            price: 100.0,
            reserved: 0.0,
            plan_idx: Some(1),
        };
        let wish_b_valid = WishEntry {
            key: "book:202".to_string(),
            object_item_id: Some(202),
            plan_idx: Some(2),
            ..wish_a.clone()
        };
        let wish_b_invalid = WishEntry {
            key: "stock:food".to_string(),
            object_item_id: Some(202),
            plan_idx: Some(2),
            ..wish_a.clone()
        };
        let worth = HashMap::new();

        // limit == 0 with all valid roots returns Some([])
        let net_valid = WishNetworkSnapshot {
            quantity_prepared: true,
            money_price: 0.01,
            hour_adena: 10_000.0,
            queue: vec![wish_a.clone(), wish_b_valid],
            gap: None,
            activity: None,
        };
        assert_eq!(prepared_project(&net_valid, &nodes, &worth, 0, None), Some(vec![]));

        // Positive control: limit == 1 with all valid roots returns 1 row
        let one = prepared_project(&net_valid, &nodes, &worth, 1, None).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].item_id, 201);

        // limit == 1 (and limit == 0) with invalid root on 2nd wish returns None
        let net_invalid_second = WishNetworkSnapshot {
            queue: vec![wish_a, wish_b_invalid],
            ..net_valid
        };
        assert!(prepared_project(&net_invalid_second, &nodes, &worth, 1, None).is_none());
        assert!(prepared_project(&net_invalid_second, &nodes, &worth, 0, None).is_none());
    }

    #[test]
    fn first_price_set_catalog_clears_poisoned_hunt_none_before_add_spot_kills() {
        let mut cat = make_sample_catalog();
        // Remove spot S1 kills initially so item 1924 caches None in hunt_drop_cache and falls back to buyback.
        cat.spot_role_kills.remove(&("S1".to_string(), "dps".to_string()));
        let mut engine = FirstPriceEngine::with_catalog(cat.clone());
        let before = engine.first_price(1924).unwrap();
        assert_eq!(before.source, FirstPriceSource::Buyback);
        assert_eq!(before.price, 5000.0);
        assert_eq!(engine.cached_first_price(1924), Some(5000.0));

        // Now populate S1 kills WITHOUT changing table_rev, and call set_catalog.
        cat.spot_role_kills.insert(
            ("S1".to_string(), "dps".to_string()),
            SpotRoleStats {
                reference_level: 24,
                kills_per_hour: 120.0,
            },
        );
        engine.set_catalog(cat);
        let after = engine.first_price(1924).unwrap();
        assert_eq!(after.source, FirstPriceSource::Drop);
        assert_eq!(after.price, 8000.0);
        assert_eq!(engine.cached_first_price(1924), Some(8000.0));
    }

    #[test]
    fn meeting_purchase_allows_ordinary_match_on_fractional_count_or_price() {
        let net = WishNetworkSnapshot {
            quantity_prepared: true,
            money_price: 0.001,
            hour_adena: 90_000.0,
            queue: vec![],
            gap: None,
            activity: None,
        };
        let ordinary_row = IntentRow {
            item_id: 202,
            amount: 5.0,
            worth: 200.0,
            kind: None,
            key: "power:101:7".to_string(),
            recipe_id: 0,
            value_hours: 1.0,
            value_rate: 0.01,
            quote: None,
            retained_project: false,
            shot_recipe_investment: false,
        };
        let frac_terms = MeetingOfferTerms {
            self_id: 202,
            count: 1.5,
            price: 150.5,
            town: "Dion".to_string(),
            enchant: 0,
        };
        let matched = meeting_purchase(&net, &[], std::slice::from_ref(&ordinary_row), &frac_terms, None);
        assert_eq!(matched, Some(ordinary_row.clone()));

        // Negative control: price exceeding worth does not match
        let too_high = MeetingOfferTerms {
            price: 250.5,
            ..frac_terms
        };
        assert!(meeting_purchase(&net, &[], &[ordinary_row], &too_high, None).is_none());
    }
}
