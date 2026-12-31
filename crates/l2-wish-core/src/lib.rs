#![forbid(unsafe_code)]
//! Full-parity pure safe Rust solver for L2Solo's `WishNetwork.createSolver`.
//!
//! Uses `l2_wish_verified` (proven in Lean 4 via Charon -> Aeneas) for discrete
//! stock allocation (`allocate_item_stock` / `remaining_quantity`), alternative-path
//! stock bound merge (`merge_used_bound`), craft batch ceiling (`ceil_batches`),
//! native command draw count (`command_draws`), and branch-cap helper (`merged_branches`),
//! while keeping zero `napi-rs` coupling so this exact crate works both inside Node.js
//! (`l2-napi`) and in a future standalone Rust server binary.

use l2_wish_verified::{
    allocate_item_stock, ceil_batches, command_draws, merge_used_bound, merged_branches,
    MAX_BRANCHES, MAX_DEPTH,
};
use std::cmp::Ordering;

pub mod admit;
pub use admit::*;

pub const MAX_NODES: usize = 64;
pub const MAX_TRIPS: usize = 256;
pub const TRIP_MASK_WORDS: usize = 4;
pub const MAX_SAFE_INT: u64 = 9_007_199_254_740_991;
pub const MISSING_NODE: usize = usize::MAX;

#[inline]
fn trip_mask_is_empty(mask: &[u64; TRIP_MASK_WORDS]) -> bool {
    (mask[0] | mask[1] | mask[2] | mask[3]) == 0
}

#[inline]
fn trip_mask_insert(mask: &mut [u64; TRIP_MASK_WORDS], ti: u16) -> bool {
    let idx = ti as usize;
    let word = idx >> 6;
    let bit = 1u64 << (idx & 63);
    if (mask[word] & bit) != 0 {
        return false;
    }
    mask[word] |= bit;
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PathKind {
    Other = 0,
    Owned = 1,
    Buy = 2,
    Craft = 3,
    Crystallize = 4,
}

impl PathKind {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => PathKind::Owned,
            2 => PathKind::Buy,
            3 => PathKind::Craft,
            4 => PathKind::Crystallize,
            _ => PathKind::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolveError {
    Cyclic,
    MissingRequirement,
    InvalidInput(&'static str),
}

#[derive(Debug, Clone, Copy)]
pub struct WishReq {
    pub child_node: usize, // MISSING_NODE if not in byKey
    pub amount: f64,
    pub once: bool,
    pub free_units: f64, // path.freeUnits?.[itemId] ?? INFINITY (for crystallize)
    pub orig_index: u32, // index into JS path's input array
}

#[derive(Debug, Clone, Copy)]
pub struct WishPath {
    pub kind: PathKind,
    pub available: bool,
    pub raw_available: bool,
    pub executable: bool,
    pub supported: bool,
    pub quoted: bool,
    pub repeatable: bool,
    pub has_valuation: bool,
    pub val_price: f64,
    pub val_effort: f64,
    pub val_hours: f64,
    pub unit_price: f64,
    pub unit_hours: f64,
    pub stockless_unit_effort: f64,
    pub alloc_unit_effort: f64,
    pub product_count: f64,
    pub per_command: u64,
    pub available_units: f64,
    pub batch_limit: f64,
    pub acquisition_order: f64,
    pub success_probability: f64,
    pub trip_index: i32, // -1 if none, else 0..255
    pub stockless_req_start: usize,
    pub stockless_req_len: usize,
    pub alloc_req_start: usize,
    pub alloc_req_len: usize,
    pub orig_path_index: u32, // u32::MAX for synthetic fallback owned path
}

#[derive(Debug, Clone, Copy)]
pub struct WishNode {
    pub is_item: bool,
    pub exit_or_price: f64, // nonnegative(isFinite(node.exitValue) ? node.exitValue : node.price)
    pub path_start: usize,
    pub path_len: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct TripRow {
    pub fees: f64,
    pub hours: f64,
}

#[derive(Debug, Clone)]
pub struct PlanReqRef {
    pub orig_req_index: u32,
    pub amount: f64,
    pub child_plan_id: usize,
}

pub const QUOTED_FALSE: u8 = 0;
pub const QUOTED_TRUE: u8 = 1;
pub const QUOTED_UNDEF: u8 = 2;

#[inline]
fn merge_quoted(cur: u8, child: u8) -> u8 {
    if cur == QUOTED_TRUE {
        QUOTED_TRUE
    } else {
        child
    }
}

#[derive(Debug, Clone)]
pub struct PlanRecord {
    pub node_idx: usize,
    pub path_idx: usize,      // usize::MAX for stock-covered owned-only plan
    pub orig_path_index: u32, // u32::MAX for owned-only / synthetic path
    pub is_owned_only: bool,
    pub is_allocation: bool,
    pub executable: bool,
    pub supported: bool,
    pub resolved: bool,
    pub quoted: u8, // 0=false, 1=true, 2=undefined (matches JS `quoted ||= child.quoted`)
    pub until_success: bool,
    pub awaiting_incoming: bool,
    pub branches: u64,
    pub height: u32,
    pub trip_mask: [u64; TRIP_MASK_WORDS],
    pub trip_entries: Vec<u16>,
    pub success_probability: f64,
    pub attempt_probability: f64,
    pub requested_amount: f64,
    pub missing_amount: f64,
    pub batches: f64,
    pub base_price: f64,
    pub base_effort: f64,
    pub base_hours: f64,
    pub price: f64,
    pub effort: f64,
    pub hours: f64,
    pub product_count: f64,
    pub per_command: u64,
    pub available_units: f64,
    pub override_available_units: bool,
    pub has_null_execution: bool,
    pub reqs: Vec<PlanReqRef>,
    pub execution_plan_id: Option<usize>,
    pub intention_plan_id: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct SolvedTree {
    pub root_plan_id: Option<usize>,
    pub records: Vec<PlanRecord>,
    pub used_out: Vec<u64>,
    /// Post-order `(node_idx, plan_id_in_records_or_None)` emitted by non-planning stockless solves
    /// to keep JS `plans.set(key, best)` 100% identical (including insertion order & references).
    pub plan_updates: Vec<(usize, Option<usize>)>,
}

#[derive(Debug, Clone, Copy)]
enum MemoSlot {
    Empty,
    None,
    Some(usize),
}

pub struct CompiledWishGraph {
    pub nodes: Vec<WishNode>,
    pub paths: Vec<WishPath>,
    pub reqs: Vec<WishReq>,
    pub trips: Vec<TripRow>,
    pub hour_adena: f64,
    pub adena_to_hours: f64,
    pub spendable: f64,
    pub wallet: f64,
    pub path_all_inputs_repeatable: Vec<bool>,
    // Shared stockless memo across all roots solved on this solver instance.
    stockless_arena: Vec<PlanRecord>,
    stockless_memo: Vec<MemoSlot>, // [mode (4) * (MAX_DEPTH+1) (7) * num_nodes]
}

#[inline]
pub(crate) fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

#[inline]
pub(crate) fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// Converts an adena shortfall into waiting hours without turning
/// `0.0 * INFINITY` into `NaN`, while preserving `0.0` for non-positive
/// shortfalls and propagating `NaN`.
#[inline]
pub(crate) fn shortfall_wait_hours(shortfall: f64, adena_to_hours: f64) -> f64 {
    if shortfall.is_nan() {
        f64::NAN
    } else if shortfall > 0.0 {
        shortfall * adena_to_hours
    } else {
        0.0
    }
}

#[inline]
pub(crate) fn cmp_js_diff(a: f64, b: f64) -> Ordering {
    let d = a - b;
    if d < 0.0 {
        Ordering::Less
    } else if d > 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// V8 TimSort run-detection + binary insertion sort.
/// Matches V8's `Array.prototype.sort` pair-comparison order even when a JS-parity
/// comparator is non-transitive (NaN/Infinity or multi-key priority cycles), and
/// avoids Rust `slice::sort_by` total-order panic assertions.
pub(crate) fn sort_v8_by<T, F>(items: &mut [T], mut cmp: F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = items.len();
    if n <= 1 {
        return;
    }
    let mut run_len = 2;
    if cmp(&items[1], &items[0]) == Ordering::Less {
        while run_len < n && cmp(&items[run_len], &items[run_len - 1]) == Ordering::Less {
            run_len += 1;
        }
        items[..run_len].reverse();
    } else {
        while run_len < n && cmp(&items[run_len], &items[run_len - 1]) != Ordering::Less {
            run_len += 1;
        }
    }
    for start in run_len..n {
        let mut lo = 0;
        let mut hi = start;
        while lo < hi {
            let mid = (lo + hi) >> 1;
            if cmp(&items[start], &items[mid]) == Ordering::Less {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        if lo < start {
            items[lo..=start].rotate_right(1);
        }
    }
}

#[inline]
fn to_safe_u64(v: f64) -> Option<u64> {
    if !v.is_finite() || v <= 0.0 || v > MAX_SAFE_INT as f64 {
        return None;
    }
    if v.fract() != 0.0 {
        return None;
    }
    Some(v as u64)
}

#[inline]
fn ceil_units(amount: u64, product_count: f64) -> Option<u64> {
    if !product_count.is_finite() || product_count <= 0.0 {
        return None;
    }
    if product_count.fract() == 0.0 && product_count <= MAX_SAFE_INT as f64 {
        let pc = product_count as u64;
        return Some(ceil_batches(amount, pc));
    }
    let u = (amount as f64 / product_count).ceil();
    to_safe_u64(u)
}

impl CompiledWishGraph {
    pub fn new(
        nodes: Vec<WishNode>,
        paths: Vec<WishPath>,
        reqs: Vec<WishReq>,
        trips: Vec<TripRow>,
        hour_adena: f64,
        wallet: f64,
        refill_reserve: f64,
    ) -> Result<Self, &'static str> {
        let n = nodes.len();
        if n > MAX_NODES {
            return Err("nodes exceed MAX_NODES");
        }
        if trips.len() > MAX_TRIPS {
            return Err("trips exceed MAX_TRIPS");
        }
        for node in &nodes {
            if node
                .path_start
                .checked_add(node.path_len)
                .is_none_or(|end| end > paths.len())
            {
                return Err("node path range out of bounds");
            }
        }
        for path in &paths {
            if path
                .stockless_req_start
                .checked_add(path.stockless_req_len)
                .is_none_or(|end| end > reqs.len())
            {
                return Err("path stockless req range out of bounds");
            }
            if path
                .alloc_req_start
                .checked_add(path.alloc_req_len)
                .is_none_or(|end| end > reqs.len())
            {
                return Err("path alloc req range out of bounds");
            }
            if path.trip_index < -1
                || (path.trip_index >= 0 && (path.trip_index as usize) >= trips.len())
            {
                return Err("path trip_index out of bounds");
            }
        }
        for req in &reqs {
            if req.child_node != MISSING_NODE && req.child_node >= n {
                return Err("req child_node out of bounds");
            }
        }

        let adena_to_hours = if hour_adena > 0.0 {
            1.0 / hour_adena
        } else {
            f64::INFINITY
        };
        let spendable = js_max(0.0, wallet - refill_reserve);

        // Precompute `repeatable(node_idx)` matching WishNetwork.js:295-305.
        let mut rep_state: Vec<u8> = vec![0; n]; // 0 = unknown, 1 = false, 2 = true
        fn compute_rep(
            idx: usize,
            nodes: &[WishNode],
            paths: &[WishPath],
            reqs: &[WishReq],
            state: &mut [u8],
        ) -> bool {
            if idx >= nodes.len() {
                return false;
            }
            if state[idx] != 0 {
                return state[idx] == 2;
            }
            state[idx] = 1; // cycle guard
            let node = nodes[idx];
            let mut ok = false;
            for p_off in 0..node.path_len {
                let p = paths[node.path_start + p_off];
                if !p.raw_available
                    || p.kind == PathKind::Owned
                    || !p.repeatable
                    || !p.executable
                    || p.available_units == 0.0
                {
                    continue;
                }
                let mut all_ok = true;
                for r_off in 0..p.alloc_req_len {
                    let r = reqs[p.alloc_req_start + r_off];
                    if r.once {
                        continue;
                    }
                    if r.child_node == MISSING_NODE
                        || !compute_rep(r.child_node, nodes, paths, reqs, state)
                    {
                        all_ok = false;
                        break;
                    }
                }
                if all_ok {
                    ok = true;
                    break;
                }
            }
            state[idx] = if ok { 2 } else { 1 };
            ok
        }

        for i in 0..n {
            compute_rep(i, &nodes, &paths, &reqs, &mut rep_state);
        }

        let mut path_all_inputs_repeatable = Vec::with_capacity(paths.len());
        for p in &paths {
            let mut all_rep = true;
            for r_off in 0..p.alloc_req_len {
                let r = reqs[p.alloc_req_start + r_off];
                if !r.once
                    && (r.child_node == MISSING_NODE
                        || r.child_node >= n
                        || rep_state[r.child_node] != 2)
                {
                    all_rep = false;
                    break;
                }
            }
            path_all_inputs_repeatable.push(all_rep);
        }

        let memo_len = 4 * (MAX_DEPTH + 1) * n;
        Ok(Self {
            nodes,
            paths,
            reqs,
            trips,
            hour_adena,
            adena_to_hours,
            spendable,
            wallet,
            path_all_inputs_repeatable,
            stockless_arena: Vec::with_capacity(64),
            stockless_memo: vec![MemoSlot::Empty; memo_len],
        })
    }

    #[inline]
    fn sum_trips(&self, trip_entries: &[u16]) -> (f64, f64, f64) {
        let mut fees = 0.0;
        let mut hours = 0.0;
        for &idx_u16 in trip_entries {
            let idx = idx_u16 as usize;
            if idx < self.trips.len() {
                fees += self.trips[idx].fees;
                hours += self.trips[idx].hours;
            }
        }
        let effort = hours + if fees > 0.0 { fees * self.adena_to_hours } else { 0.0 };
        (fees, effort, hours)
    }

    #[inline]
    fn completion_hours(&self, rec: &PlanRecord) -> f64 {
        let wait = if self.adena_to_hours > 0.0 {
            shortfall_wait_hours(js_max(0.0, rec.price - self.spendable), self.adena_to_hours)
        } else if rec.price > self.wallet {
            f64::INFINITY
        } else {
            0.0
        };
        rec.hours + wait
    }

    #[inline]
    fn cmp_choices(
        &self,
        a: &PlanRecord,
        b: &PlanRecord,
        planning: bool,
        completion_first: bool,
    ) -> Ordering {
        if a.supported && a.resolved && b.supported && b.resolved {
            let pa = self.paths[a.path_idx];
            let pb = self.paths[b.path_idx];
            let oa = if pa.acquisition_order == 1.0
                && pa.kind == PathKind::Buy
                && a.price > self.spendable
            {
                3.0
            } else {
                pa.acquisition_order
            };
            let ob = if pb.acquisition_order == 1.0
                && pb.kind == PathKind::Buy
                && b.price > self.spendable
            {
                3.0
            } else {
                pb.acquisition_order
            };
            let ord = cmp_js_diff(oa, ob);
            if ord != Ordering::Equal {
                return ord;
            }
        }

        if completion_first {
            if a.supported != b.supported {
                return if a.supported {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            let ch = cmp_js_diff(self.completion_hours(a), self.completion_hours(b));
            if ch != Ordering::Equal {
                return ch;
            }
            cmp_js_diff(a.effort, b.effort)
        } else if planning {
            let ef = cmp_js_diff(a.effort, b.effort);
            if ef != Ordering::Equal {
                return ef;
            }
            if a.supported != b.supported {
                return if a.supported {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            if a.executable != b.executable {
                return if a.executable {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            cmp_js_diff(a.price, b.price)
        } else {
            if a.executable != b.executable {
                return if a.executable {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            if a.supported != b.supported {
                return if a.supported {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            let ef = cmp_js_diff(a.effort, b.effort);
            if ef != Ordering::Equal {
                return ef;
            }
            cmp_js_diff(a.price, b.price)
        }
    }

    pub fn clear_stockless_memo(&mut self) {
        self.stockless_arena.clear();
        self.stockless_memo.fill(MemoSlot::Empty);
    }

    fn sort_choices_v8(
        &self,
        choices: &mut [PlanRecord],
        planning: bool,
        completion_first: bool,
    ) {
        sort_v8_by(choices, |a, b| {
            self.cmp_choices(a, b, planning, completion_first)
        });
    }

    pub fn solve_stockless(
        &mut self,
        root_idx: usize,
        planning: bool,
        completion_first: bool,
    ) -> Result<Option<SolvedTree>, SolveError> {
        let mut plan_updates: Vec<(usize, Option<usize>)> = Vec::new();
        let id = self.solve_stockless_rec(
            root_idx,
            0,
            1,
            planning,
            completion_first,
            0,
            &mut plan_updates,
        )?;
        if id.is_none() && plan_updates.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.compact_tree(
            &self.stockless_arena,
            id,
            Vec::new(),
            &plan_updates,
        )))
    }

    #[allow(clippy::too_many_arguments)]
    fn solve_stockless_rec(
        &mut self,
        node_idx: usize,
        depth: usize,
        requested: u64,
        planning: bool,
        completion_first: bool,
        visiting: u64,
        plan_updates: &mut Vec<(usize, Option<usize>)>,
    ) -> Result<Option<usize>, SolveError> {
        if node_idx == MISSING_NODE || node_idx >= self.nodes.len() {
            return Err(SolveError::MissingRequirement);
        }
        let bit = 1u64 << (node_idx as u32);
        if (visiting & bit) != 0 {
            return Err(SolveError::Cyclic);
        }
        if depth > MAX_DEPTH {
            return Ok(None);
        }
        let mode = (if completion_first { 2 } else { 0 }) + (if planning { 1 } else { 0 });
        let memo_idx = (mode * (MAX_DEPTH + 1) + depth) * self.nodes.len() + node_idx;
        match self.stockless_memo[memo_idx] {
            MemoSlot::Some(id) => return Ok(Some(id)),
            MemoSlot::None => return Ok(None),
            MemoSlot::Empty => {}
        }

        let node = self.nodes[node_idx];
        let next_visiting = visiting | bit;
        let mut choices: Vec<PlanRecord> = Vec::with_capacity(node.path_len);

        for p_off in 0..node.path_len {
            let p_idx = node.path_start + p_off;
            let p = self.paths[p_idx];
            if !p.available {
                continue;
            }
            let units: u64 = 1;
            let mut price = p.unit_price;
            let mut effort = p.stockless_unit_effort;
            let mut hours = p.unit_hours;
            if p.has_valuation {
                price = p.val_price;
                effort = p.val_effort;
                hours = p.val_hours;
            }
            let mut available = true;
            let mut executable = p.executable;
            let mut supported = p.supported;
            let mut resolved = true;
            let mut probability = 1.0_f64;
            let mut branches: u64 = 1;
            let mut once_cash = 0.0_f64;
            let mut once_effort = 0.0_f64;
            let mut once_hours = 0.0_f64;
            let mut height: u32 = 0;
            let mut trip_mask = [0u64; TRIP_MASK_WORDS];
            let mut trip_entries: Vec<u16> = Vec::new();
            if p.trip_index >= 0 {
                let ti = p.trip_index as u16;
                trip_mask_insert(&mut trip_mask, ti);
                trip_entries.push(ti);
            }
            let mut quoted: u8 = if p.quoted { QUOTED_TRUE } else { QUOTED_FALSE };
            let mut req_refs: Vec<PlanReqRef> = Vec::with_capacity(p.stockless_req_len);

            let until_success = !planning
                && p.kind == PathKind::Craft
                && p.success_probability > 0.0
                && p.success_probability < 1.0
                && self.path_all_inputs_repeatable[p_idx];

            for r_off in 0..p.stockless_req_len {
                let req = self.reqs[p.stockless_req_start + r_off];
                let Some(req_amount) = to_safe_u64(req.amount) else {
                    available = false;
                    break;
                };
                let child_opt = self.solve_stockless_rec(
                    req.child_node,
                    depth + 1,
                    req_amount,
                    planning,
                    completion_first,
                    next_visiting,
                    plan_updates,
                )?;
                let Some(child_id) = child_opt else {
                    available = false;
                    break;
                };
                let child = &self.stockless_arena[child_id];
                if !child.executable || child.available_units < (req_amount as f64) {
                    executable = false;
                }
                supported = supported && child.supported;
                resolved = resolved && child.resolved;
                let Some(child_batches) = ceil_units(req_amount, child.product_count) else {
                    available = false;
                    break;
                };
                let child_draws = command_draws(child_batches, child.per_command);
                probability *= child.success_probability.powf(child_draws as f64);
                branches = branches.saturating_mul(merged_branches(child.branches, child_draws));
                let cb = child_batches as f64;
                let c_price = child.base_price * cb;
                let c_effort = child.base_effort * cb;
                let c_hours = child.base_hours.max(0.0) * cb;
                if req.once {
                    once_cash += c_price;
                    once_effort += c_effort;
                    once_hours += c_hours;
                } else {
                    price += c_price;
                    effort += c_effort;
                    hours += c_hours;
                }
                if !trip_mask_is_empty(&child.trip_mask) {
                    for &ti in &child.trip_entries {
                        if trip_mask_insert(&mut trip_mask, ti) {
                            trip_entries.push(ti);
                        }
                    }
                }
                quoted = merge_quoted(quoted, child.quoted);
                if 1 + child.height > height {
                    height = 1 + child.height;
                }
                req_refs.push(PlanReqRef {
                    orig_req_index: req.orig_index,
                    amount: req_amount as f64,
                    child_plan_id: child_id,
                });
            }

            if !available {
                continue;
            }
            if until_success {
                price /= p.success_probability;
                effort /= p.success_probability;
                hours /= p.success_probability;
            } else if p.success_probability < 1.0 {
                let draws = command_draws(units, p.per_command);
                probability *= p.success_probability.powf(draws as f64);
                branches = branches.saturating_add(merged_branches(2, draws).saturating_sub(1));
            }
            price += once_cash;
            effort += once_effort;
            hours += once_hours;
            resolved = resolved && branches <= MAX_BRANCHES;
            let base_price = price;
            let base_effort = effort;
            let base_hours = hours;
            let (t_fees, t_effort, t_hours) = self.sum_trips(&trip_entries);
            price += t_fees;
            effort += t_effort;
            hours += t_hours;

            choices.push(PlanRecord {
                node_idx,
                path_idx: p_idx,
                orig_path_index: p.orig_path_index,
                is_owned_only: false,
                is_allocation: false,
                executable,
                supported,
                resolved,
                quoted,
                until_success,
                awaiting_incoming: false,
                branches,
                height,
                trip_mask,
                trip_entries,
                success_probability: probability,
                attempt_probability: p.success_probability,
                requested_amount: requested as f64,
                missing_amount: 0.0,
                batches: 1.0,
                base_price,
                base_effort,
                base_hours,
                price,
                effort,
                hours,
                product_count: p.product_count,
                per_command: p.per_command,
                available_units: p.available_units,
                override_available_units: false,
                has_null_execution: false,
                reqs: req_refs,
                execution_plan_id: None,
                intention_plan_id: None,
            });
        }

        if choices.is_empty() {
            self.stockless_memo[memo_idx] = MemoSlot::None;
            if !planning {
                plan_updates.push((node_idx, None));
            }
            return Ok(None);
        }
        self.sort_choices_v8(&mut choices, planning, completion_first);
        let best = choices.swap_remove(0);
        let id = self.stockless_arena.len();
        self.stockless_arena.push(best);
        self.stockless_memo[memo_idx] = MemoSlot::Some(id);
        if !planning {
            plan_updates.push((node_idx, Some(id)));
        }
        Ok(Some(id))
    }

    pub fn solve_allocated(
        &self,
        root_idx: usize,
        requested: u64,
        planning: bool,
        completion_first: bool,
        stock_owned: &[u64],
        stock_incoming: &[u64],
        initial_used: &[u64],
    ) -> Result<Option<SolvedTree>, SolveError> {
        if requested > MAX_SAFE_INT {
            return Err(SolveError::InvalidInput("requested exceeds MAX_SAFE_INT"));
        }
        let mut used = [0u64; MAX_NODES];
        let n = self.nodes.len();
        for i in 0..n {
            if i < stock_owned.len() && stock_owned[i] > MAX_SAFE_INT {
                return Err(SolveError::InvalidInput("stock_owned exceeds MAX_SAFE_INT"));
            }
            if i < stock_incoming.len() && stock_incoming[i] > MAX_SAFE_INT {
                return Err(SolveError::InvalidInput(
                    "stock_incoming exceeds MAX_SAFE_INT",
                ));
            }
            if i < initial_used.len() {
                if initial_used[i] > MAX_SAFE_INT {
                    return Err(SolveError::InvalidInput("initial_used exceeds MAX_SAFE_INT"));
                }
                used[i] = initial_used[i];
            }
        }
        let initial_snapshot = used;
        let mut arena: Vec<PlanRecord> = Vec::with_capacity(64);
        let id = self.solve_alloc_rec(
            root_idx,
            0,
            requested,
            planning,
            completion_first,
            0,
            stock_owned,
            stock_incoming,
            &mut used,
            &mut arena,
        )?;
        match id {
            None => {
                // Match JS: if an item:* root claimed stock before all its paths failed,
                // preserve the updated `used` map in `SolvedTree` with `root_plan_id = None`.
                if used[..n] != initial_snapshot[..n] {
                    Ok(Some(SolvedTree {
                        root_plan_id: None,
                        records: Vec::new(),
                        used_out: used[..n].to_vec(),
                        plan_updates: Vec::new(),
                    }))
                } else {
                    Ok(None)
                }
            }
            Some(root_id) => Ok(Some(self.compact_tree(
                &arena,
                Some(root_id),
                used[..n].to_vec(),
                &[],
            ))),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn solve_alloc_rec(
        &self,
        node_idx: usize,
        depth: usize,
        requested: u64,
        planning: bool,
        completion_first: bool,
        visiting: u64,
        stock_owned: &[u64],
        stock_incoming: &[u64],
        used: &mut [u64; MAX_NODES],
        arena: &mut Vec<PlanRecord>,
    ) -> Result<Option<usize>, SolveError> {
        if node_idx == MISSING_NODE || node_idx >= self.nodes.len() {
            return Err(SolveError::MissingRequirement);
        }
        let bit = 1u64 << (node_idx as u32);
        if (visiting & bit) != 0 {
            return Err(SolveError::Cyclic);
        }
        if depth > MAX_DEPTH {
            return Ok(None);
        }

        let node = self.nodes[node_idx];
        let mut amount = requested;
        let mut own_value = 0.0_f64;
        let mut incoming_held: u64 = 0;

        if node.is_item {
            let owned_s = if node_idx < stock_owned.len() {
                stock_owned[node_idx]
            } else {
                0
            };
            let inc_s = if node_idx < stock_incoming.len() {
                stock_incoming[node_idx]
            } else {
                0
            };
            let prior = used[node_idx];
            // Lean-4-verified stock allocation invariant (`l2_wish_verified::allocate_item_stock`)!
            let (step, new_used) = allocate_item_stock(owned_s, inc_s, prior, requested);
            incoming_held = step.incoming_claimed;
            amount = step.to_order;
            own_value = (step.owned_claimed as f64) * node.exit_or_price;
            if step.owned_claimed > 0 || step.incoming_claimed > 0 {
                used[node_idx] = new_used;
            }
            if step.fully_covered {
                let own_effort = if own_value > 0.0 {
                    own_value * self.adena_to_hours
                } else {
                    0.0
                };
                let id = arena.len();
                arena.push(PlanRecord {
                    node_idx,
                    path_idx: usize::MAX,
                    orig_path_index: u32::MAX,
                    is_owned_only: true,
                    is_allocation: true,
                    executable: incoming_held == 0,
                    supported: true,
                    resolved: true,
                    quoted: QUOTED_UNDEF,
                    until_success: false,
                    awaiting_incoming: incoming_held > 0,
                    branches: 1,
                    height: 0,
                    trip_mask: [0u64; TRIP_MASK_WORDS],
                    trip_entries: Vec::new(),
                    success_probability: 1.0,
                    attempt_probability: 1.0,
                    requested_amount: requested as f64,
                    missing_amount: 0.0,
                    batches: 0.0,
                    base_price: 0.0,
                    base_effort: own_effort,
                    base_hours: 0.0,
                    price: 0.0,
                    effort: own_effort,
                    hours: 0.0,
                    product_count: 1.0,
                    per_command: 1,
                    available_units: f64::INFINITY,
                    override_available_units: false,
                    has_null_execution: false,
                    reqs: Vec::new(),
                    execution_plan_id: None,
                    intention_plan_id: None,
                });
                return Ok(Some(id));
            }
        }

        let next_visiting = visiting | bit;
        let base_used = *used;
        let mut alt_used = *used;
        let n = self.nodes.len().min(MAX_NODES);
        let mut choices: Vec<PlanRecord> = Vec::with_capacity(node.path_len);

        for p_off in 0..node.path_len {
            let p_idx = node.path_start + p_off;
            let p = self.paths[p_idx];
            if !p.available {
                continue;
            }
            let units_opt = if p.kind == PathKind::Craft || p.kind == PathKind::Crystallize {
                ceil_units(amount, p.product_count)
            } else {
                Some(amount)
            };
            let Some(units) = units_opt else {
                continue;
            };
            if units == 0 || units > MAX_SAFE_INT {
                continue;
            }

            let eval_opt = self.eval_alloc_path(
                node_idx,
                p_idx,
                depth,
                requested,
                amount,
                units,
                false,
                own_value,
                incoming_held,
                planning,
                completion_first,
                next_visiting,
                stock_owned,
                stock_incoming,
                &base_used,
                &mut alt_used,
                n,
                arena,
            )?;
            let Some(mut choice) = eval_opt else {
                continue;
            };

            // Crystallize bounded execution sub-plan (WishNetwork.js:507-528)
            if p.kind == PathKind::Crystallize {
                let mut phys_batches = f64::INFINITY;
                for r_off in 0..p.alloc_req_len {
                    let req = self.reqs[p.alloc_req_start + r_off];
                    let physical = if req.child_node != MISSING_NODE
                        && req.child_node < self.nodes.len()
                        && self.nodes[req.child_node].is_item
                    {
                        let owned_s = if req.child_node < stock_owned.len() {
                            stock_owned[req.child_node]
                        } else {
                            0
                        };
                        let avail_phys = owned_s.saturating_sub(base_used[req.child_node]) as f64;
                        js_min(avail_phys, req.free_units)
                    } else {
                        0.0
                    };
                    let req_amt = if req.amount > 0.0 { req.amount } else { 1.0 };
                    let b = if req.once {
                        if physical >= req_amt {
                            f64::INFINITY
                        } else {
                            0.0
                        }
                    } else {
                        (physical / req_amt).floor()
                    };
                    phys_batches = js_min(phys_batches, b);
                }
                let eff_phys = if phys_batches == 0.0 {
                    f64::INFINITY
                } else {
                    phys_batches
                };
                let cmd_units_f = js_min(js_min(units as f64, p.batch_limit), eff_phys);
                if let Some(cmd_units) = to_safe_u64(cmd_units_f) {
                    if cmd_units > 0 && cmd_units < units {
                        let mut dummy_alt = base_used;
                        if let Some(mut exec_rec) = self.eval_alloc_path(
                            node_idx,
                            p_idx,
                            depth,
                            requested,
                            amount,
                            cmd_units,
                            true,
                            own_value,
                            incoming_held,
                            planning,
                            completion_first,
                            next_visiting,
                            stock_owned,
                            stock_incoming,
                            &base_used,
                            &mut dummy_alt,
                            n,
                            arena,
                        )? {
                            let pc = if p.product_count > 0.0 {
                                p.product_count
                            } else {
                                1.0
                            };
                            exec_rec.available_units =
                                js_min(p.available_units, (cmd_units as f64) * pc);
                            exec_rec.override_available_units = true;
                            let exec_id = arena.len();
                            arena.push(exec_rec);
                            choice.execution_plan_id = Some(exec_id);
                        } else {
                            choice.has_null_execution = true;
                        }
                    }
                }
            }

            choices.push(choice);
        }

        *used = alt_used;
        if choices.is_empty() {
            return Ok(None);
        }
        self.sort_choices_v8(&mut choices, planning, completion_first);
        let mut chosen = choices.remove(0);
        // Attach intentionPath: first craft alternative when chosen is NOT already a craft
        // (exact parity with JS `choices.find(c => c.path.kind === 'craft'); if (t && t !== chosen)`).
        if self.paths[chosen.path_idx].kind != PathKind::Craft {
            if let Some(pos) = choices
                .iter()
                .position(|c| self.paths[c.path_idx].kind == PathKind::Craft)
            {
                let trans = choices.swap_remove(pos);
                let trans_id = arena.len();
                arena.push(trans);
                chosen.intention_plan_id = Some(trans_id);
            }
        }
        let id = arena.len();
        arena.push(chosen);
        Ok(Some(id))
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_alloc_path(
        &self,
        node_idx: usize,
        p_idx: usize,
        depth: usize,
        requested: u64,
        amount: u64,
        units: u64,
        command: bool,
        own_value: f64,
        incoming_held: u64,
        planning: bool,
        completion_first: bool,
        next_visiting: u64,
        stock_owned: &[u64],
        stock_incoming: &[u64],
        base_used: &[u64; MAX_NODES],
        alt_used: &mut [u64; MAX_NODES],
        n: usize,
        arena: &mut Vec<PlanRecord>,
    ) -> Result<Option<PlanRecord>, SolveError> {
        let p = self.paths[p_idx];
        let leaf = p.alloc_req_len == 0;
        let mut local_used = *base_used;
        let units_f = units as f64;
        let mut price = p.unit_price * units_f;
        let mut effort = p.alloc_unit_effort * units_f;
        let mut hours = p.unit_hours * units_f;
        if !command && own_value > 0.0 {
            effort += own_value * self.adena_to_hours;
        }
        if p.has_valuation {
            price = p.val_price;
            effort = p.val_effort;
            hours = p.val_hours;
        }
        let mut available = true;
        let mut executable = p.executable;
        let mut supported = p.supported;
        let mut resolved = true;
        let mut awaiting_incoming = !command && incoming_held > 0;
        let mut probability = 1.0_f64;
        let mut branches: u64 = 1;
        let mut once_cash = 0.0_f64;
        let mut once_effort = 0.0_f64;
        let mut once_hours = 0.0_f64;
        let mut height: u32 = 0;
        let mut trip_mask = [0u64; TRIP_MASK_WORDS];
        let mut trip_entries: Vec<u16> = Vec::new();
        if p.trip_index >= 0 {
            let ti = p.trip_index as u16;
            trip_mask_insert(&mut trip_mask, ti);
            trip_entries.push(ti);
        }
        let mut quoted: u8 = if p.quoted { QUOTED_TRUE } else { QUOTED_FALSE };
        let mut req_refs: Vec<PlanReqRef> = Vec::with_capacity(p.alloc_req_len);

        let until_success = !planning
            && p.kind == PathKind::Craft
            && p.success_probability > 0.0
            && p.success_probability < 1.0
            && self.path_all_inputs_repeatable[p_idx];

        for r_off in 0..p.alloc_req_len {
            let req = self.reqs[p.alloc_req_start + r_off];
            let req_amount_f = req.amount * if req.once { 1.0 } else { units_f };
            let Some(req_amount) = to_safe_u64(req_amount_f) else {
                available = false;
                break;
            };
            let child_opt = self.solve_alloc_rec(
                req.child_node,
                depth + 1,
                req_amount,
                planning,
                completion_first,
                next_visiting,
                stock_owned,
                stock_incoming,
                &mut local_used,
                arena,
            )?;
            let Some(child_id) = child_opt else {
                available = false;
                break;
            };
            let child = &arena[child_id];
            if !child.executable || child.available_units < (req_amount as f64) {
                executable = false;
            }
            supported = supported && child.supported;
            resolved = resolved && child.resolved;
            probability *= child.success_probability;
            branches = branches.saturating_mul(merged_branches(child.branches, 1));
            let c_price = child.base_price;
            let c_effort = child.base_effort;
            let c_hours = child.base_hours.max(0.0);
            if req.once {
                once_cash += c_price;
                once_effort += c_effort;
                once_hours += c_hours;
            } else {
                price += c_price;
                effort += c_effort;
                hours += c_hours;
            }
            awaiting_incoming = awaiting_incoming || child.awaiting_incoming;
            if !trip_mask_is_empty(&child.trip_mask) {
                for &ti in &child.trip_entries {
                    if trip_mask_insert(&mut trip_mask, ti) {
                        trip_entries.push(ti);
                    }
                }
            }
            quoted = merge_quoted(quoted, child.quoted);
            if 1 + child.height > height {
                height = 1 + child.height;
            }
            if child.missing_amount > 0.0 || child.awaiting_incoming {
                req_refs.push(PlanReqRef {
                    orig_req_index: req.orig_index,
                    amount: if child.missing_amount > 0.0 {
                        child.missing_amount
                    } else {
                        req_amount as f64
                    },
                    child_plan_id: child_id,
                });
            }
        }

        if !available {
            return Ok(None);
        }
        if until_success {
            price /= p.success_probability;
            effort /= p.success_probability;
            hours /= p.success_probability;
        } else if p.success_probability < 1.0 {
            let draws = command_draws(units, p.per_command);
            probability *= p.success_probability.powf(draws as f64);
            branches = branches.saturating_add(merged_branches(2, draws).saturating_sub(1));
        }
        price += once_cash;
        effort += once_effort;
        hours += once_hours;
        resolved = resolved && branches <= MAX_BRANCHES;
        let base_price = price;
        let base_effort = effort;
        let base_hours = hours;
        let (t_fees, t_effort, t_hours) = self.sum_trips(&trip_entries);
        price += t_fees;
        effort += t_effort;
        hours += t_hours;

        if !leaf && !command {
            // Lean-4-verified alternative-path stock bound merge (`l2_wish_verified::merge_used_bound`).
            for i in 0..n {
                alt_used[i] = merge_used_bound(alt_used[i], local_used[i]);
            }
        }

        Ok(Some(PlanRecord {
            node_idx,
            path_idx: p_idx,
            orig_path_index: p.orig_path_index,
            is_owned_only: false,
            is_allocation: true,
            executable,
            supported,
            resolved,
            quoted,
            until_success,
            awaiting_incoming,
            branches,
            height,
            trip_mask,
            trip_entries,
            success_probability: probability,
            attempt_probability: p.success_probability,
            requested_amount: requested as f64,
            missing_amount: amount as f64,
            batches: units_f,
            base_price,
            base_effort,
            base_hours,
            price,
            effort,
            hours,
            product_count: p.product_count,
            per_command: p.per_command,
            available_units: p.available_units,
            override_available_units: false,
            has_null_execution: false,
            reqs: req_refs,
            execution_plan_id: None,
            intention_plan_id: None,
        }))
    }

    /// Extracts only reachable records of the winning plan tree (plus any non-planning
    /// stockless `plan_updates`) into a tiny dense vector, deduplicating shared arena IDs.
    fn compact_tree(
        &self,
        arena: &[PlanRecord],
        root_id: Option<usize>,
        used_out: Vec<u64>,
        raw_plan_updates: &[(usize, Option<usize>)],
    ) -> SolvedTree {
        let mut out: Vec<PlanRecord> = Vec::with_capacity(8);
        let mut mapped: Vec<i32> = vec![-1; arena.len()];
        fn copy_rec(
            arena: &[PlanRecord],
            id: usize,
            out: &mut Vec<PlanRecord>,
            mapped: &mut [i32],
        ) -> usize {
            if mapped[id] >= 0 {
                return mapped[id] as usize;
            }
            let src = &arena[id];
            let mut reqs = Vec::with_capacity(src.reqs.len());
            for r in &src.reqs {
                let new_child = copy_rec(arena, r.child_plan_id, out, mapped);
                reqs.push(PlanReqRef {
                    orig_req_index: r.orig_req_index,
                    amount: r.amount,
                    child_plan_id: new_child,
                });
            }
            let exec_id = src
                .execution_plan_id
                .map(|eid| copy_rec(arena, eid, out, mapped));
            let int_id = src
                .intention_plan_id
                .map(|iid| copy_rec(arena, iid, out, mapped));
            let mut cloned = src.clone();
            cloned.reqs = reqs;
            cloned.execution_plan_id = exec_id;
            cloned.intention_plan_id = int_id;
            let new_id = out.len();
            out.push(cloned);
            mapped[id] = new_id as i32;
            new_id
        }
        let mut plan_updates = Vec::with_capacity(raw_plan_updates.len());
        for &(node_idx, pid_opt) in raw_plan_updates {
            let mapped_pid = pid_opt.map(|pid| copy_rec(arena, pid, &mut out, &mut mapped));
            plan_updates.push((node_idx, mapped_pid));
        }
        let new_root = root_id.map(|rid| copy_rec(arena, rid, &mut out, &mut mapped));
        SolvedTree {
            root_plan_id: new_root,
            records: out,
            used_out,
            plan_updates,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple_path(kind: PathKind, price: f64) -> WishPath {
        WishPath {
            kind,
            available: true,
            raw_available: true,
            executable: true,
            supported: true,
            quoted: false,
            repeatable: true,
            has_valuation: false,
            val_price: 0.0,
            val_effort: 0.0,
            val_hours: 0.0,
            unit_price: price,
            unit_hours: 0.0,
            stockless_unit_effort: price / 100.0,
            alloc_unit_effort: price / 100.0,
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

    #[test]
    fn rejects_out_of_bounds_graph_inputs() {
        let too_many_nodes = vec![
            WishNode {
                is_item: false,
                exit_or_price: 0.0,
                path_start: 0,
                path_len: 0,
            };
            MAX_NODES + 1
        ];
        assert!(CompiledWishGraph::new(too_many_nodes, vec![], vec![], vec![], 100.0, 0.0, 0.0).is_err());

        let bad_node_range = vec![WishNode {
            is_item: false,
            exit_or_price: 0.0,
            path_start: 0,
            path_len: 2,
        }];
        assert!(CompiledWishGraph::new(bad_node_range, vec![], vec![], vec![], 100.0, 0.0, 0.0).is_err());

        let mut bad_trip = simple_path(PathKind::Buy, 10.0);
        bad_trip.trip_index = 0;
        let nodes = vec![WishNode {
            is_item: true,
            exit_or_price: 10.0,
            path_start: 0,
            path_len: 1,
        }];
        assert!(CompiledWishGraph::new(nodes, vec![bad_trip], vec![], vec![], 100.0, 0.0, 0.0).is_err());

        let bad_req = WishReq {
            child_node: 5,
            amount: 1.0,
            once: false,
            free_units: f64::INFINITY,
            orig_index: 0,
        };
        assert!(CompiledWishGraph::new(vec![], vec![], vec![bad_req], vec![], 100.0, 0.0, 0.0).is_err());
    }

    #[test]
    fn rejects_unsafe_stock_bounds_without_overflow() {
        let nodes = vec![WishNode {
            is_item: true,
            exit_or_price: 10.0,
            path_start: 0,
            path_len: 1,
        }];
        let g = CompiledWishGraph::new(nodes, vec![simple_path(PathKind::Buy, 10.0)], vec![], vec![], 100.0, 100.0, 0.0)
            .expect("valid graph");
        let err = g.solve_allocated(0, 1, false, false, &[u64::MAX], &[u64::MAX], &[0]);
        assert!(matches!(err, Err(SolveError::InvalidInput(_))));
    }

    #[test]
    fn js_min_max_propagate_nan() {
        assert!(js_min(2.0, f64::NAN).is_nan());
        assert!(js_min(f64::NAN, 2.0).is_nan());
        assert!(js_max(0.0, f64::NAN).is_nan());
        assert_eq!(js_min(2.0, 5.0), 2.0);
        assert_eq!(js_max(2.0, 5.0), 5.0);
    }

    #[test]
    fn crystallize_nan_batch_limit_skips_execution_subplan() {
        let nodes = vec![
            WishNode { is_item: true, exit_or_price: 10.0, path_start: 0, path_len: 1 },
            WishNode { is_item: true, exit_or_price: 5.0, path_start: 1, path_len: 1 },
        ];
        let mut crys = simple_path(PathKind::Crystallize, 0.0);
        crys.batch_limit = f64::NAN;
        crys.alloc_req_start = 0;
        crys.alloc_req_len = 1;
        let buy_mat = simple_path(PathKind::Buy, 5.0);
        let reqs = vec![WishReq {
            child_node: 1,
            amount: 1.0,
            once: false,
            free_units: f64::INFINITY,
            orig_index: 0,
        }];
        let g = CompiledWishGraph::new(nodes, vec![crys, buy_mat], reqs, vec![], 100.0, 1000.0, 0.0)
            .expect("valid graph");
        let tree = g
            .solve_allocated(0, 4, false, false, &[0, 2], &[0, 0], &[0, 0])
            .expect("ok")
            .expect("tree");
        let root_rec = &tree.records[tree.root_plan_id.expect("root")];
        assert!(root_rec.execution_plan_id.is_none());
        assert!(!root_rec.has_null_execution);
    }

    #[test]
    fn failed_item_root_preserves_claimed_stock() {
        let mut unavail = simple_path(PathKind::Buy, 10.0);
        unavail.available = false;
        let nodes = vec![WishNode {
            is_item: true,
            exit_or_price: 10.0,
            path_start: 0,
            path_len: 1,
        }];
        let g = CompiledWishGraph::new(nodes, vec![unavail], vec![], vec![], 100.0, 100.0, 0.0)
            .expect("valid graph");
        let tree = g
            .solve_allocated(0, 5, false, false, &[3], &[0], &[0])
            .expect("ok")
            .expect("claimed stock preserved");
        assert!(tree.root_plan_id.is_none());
        assert_eq!(tree.used_out, vec![3]);
    }

    #[test]
    fn supports_over_64_distinct_trips_with_dedup() {
        // 40 nodes: root + 39 leaves, 200 trips registered; leaf i uses trip index 100 + i
        // (spanning words 1 and 2 of the 256-bit trip mask), plus root shares trip 100.
        let mut nodes = Vec::with_capacity(40);
        let mut paths = Vec::with_capacity(40);
        let mut reqs = Vec::with_capacity(39);
        let mut root_path = simple_path(PathKind::Other, 0.0);
        root_path.trip_index = 100;
        root_path.stockless_req_start = 0;
        root_path.stockless_req_len = 39;
        root_path.alloc_req_start = 0;
        root_path.alloc_req_len = 39;
        paths.push(root_path);
        nodes.push(WishNode {
            is_item: false,
            exit_or_price: 0.0,
            path_start: 0,
            path_len: 1,
        });
        for i in 0..39usize {
            let mut leaf = simple_path(PathKind::Buy, 10.0);
            leaf.trip_index = (100 + i) as i32;
            paths.push(leaf);
            nodes.push(WishNode {
                is_item: true,
                exit_or_price: 10.0,
                path_start: 1 + i,
                path_len: 1,
            });
            reqs.push(WishReq {
                child_node: 1 + i,
                amount: 1.0,
                once: false,
                free_units: f64::INFINITY,
                orig_index: i as u32,
            });
        }
        let trips = vec![TripRow { fees: 100.0, hours: 1.0 }; 200];
        let mut g = CompiledWishGraph::new(nodes, paths, reqs, trips, 100.0, 100_000.0, 0.0)
            .expect("200 trips within MAX_TRIPS=256");
        let tree = g
            .solve_stockless(0, false, false)
            .expect("ok")
            .expect("tree");
        let root = &tree.records[tree.root_plan_id.expect("root")];
        // Trip 100 is shared between root and leaf 0 -> 39 unique trips total, not 40.
        assert_eq!(root.trip_entries.len(), 39);
        assert_eq!(root.price, 39.0 * 10.0 + 39.0 * 100.0);
    }

    #[test]
    fn completion_hours_guards_zero_shortfall_with_infinite_adena_to_hours() {
        let mut p_unaffordable = simple_path(PathKind::Buy, 900.0);
        p_unaffordable.unit_hours = 0.5;
        let mut p_slow = simple_path(PathKind::Buy, 100.0);
        p_slow.unit_hours = 3.0;
        let mut p_fast = simple_path(PathKind::Buy, 500.0); // boundary: price == spendable
        p_fast.unit_hours = 1.0;

        let paths = vec![p_unaffordable, p_slow, p_fast];
        let nodes = vec![WishNode {
            is_item: true,
            exit_or_price: 100.0,
            path_start: 0,
            path_len: 3,
        }];
        // hour_adena == 0.0 => adena_to_hours == INFINITY; zero shortfall must yield 0.0, not NaN.
        let mut g_inf = CompiledWishGraph::new(
            nodes.clone(),
            paths.clone(),
            vec![],
            vec![],
            0.0,
            500.0,
            0.0,
        )
        .expect("valid graph");
        assert!(g_inf.adena_to_hours.is_infinite());

        let tree = g_inf
            .solve_stockless(0, false, true)
            .expect("ok")
            .expect("tree");
        let chosen = &tree.records[tree.root_plan_id.expect("root")];
        assert_eq!(chosen.path_idx, 2, "affordable fast path (hours=1.0) must win");
        let ch = g_inf.completion_hours(chosen);
        assert!(ch.is_finite());
        assert_eq!(ch, 1.0);

        // Negative control: shortfall > 0.0 still produces INFINITY when adena_to_hours is INFINITY.
        let mut rec_over = chosen.clone();
        rec_over.price = 501.0;
        rec_over.hours = 0.5;
        assert_eq!(g_inf.completion_hours(&rec_over), f64::INFINITY);

        // Positive control: normal positive hour_adena computes shortfall * (1 / hour_adena).
        let g_pos = CompiledWishGraph::new(nodes, paths, vec![], vec![], 100.0, 150.0, 0.0)
            .expect("valid graph");
        let mut rec_affordable = chosen.clone();
        rec_affordable.price = 100.0;
        rec_affordable.hours = 2.0;
        assert_eq!(g_pos.completion_hours(&rec_affordable), 2.0);
        let mut rec_shortfall = chosen.clone();
        rec_shortfall.price = 250.0;
        rec_shortfall.hours = 2.0;
        assert_eq!(g_pos.completion_hours(&rec_shortfall), 3.0);

        // Negative shortfall (price < spendable) yields 0.0 wait even with INFINITY rate.
        let mut rec_surplus = chosen.clone();
        rec_surplus.price = 100.0;
        rec_surplus.hours = 1.25;
        assert_eq!(g_inf.completion_hours(&rec_surplus), 1.25);

        // NaN shortfall must propagate NaN rather than collapsing to 0.0.
        let mut rec_nan = chosen.clone();
        rec_nan.price = f64::NAN;
        rec_nan.hours = 1.0;
        assert!(g_inf.completion_hours(&rec_nan).is_nan());
        assert!(g_pos.completion_hours(&rec_nan).is_nan());
        assert_eq!(shortfall_wait_hours(0.0, f64::INFINITY), 0.0);
        assert_eq!(shortfall_wait_hours(-25.0, f64::INFINITY), 0.0);
        assert_eq!(shortfall_wait_hours(-25.0, 2.0), 0.0);
        assert!(shortfall_wait_hours(f64::NAN, 2.0).is_nan());
        assert!(shortfall_wait_hours(f64::NAN, f64::INFINITY).is_nan());
    }
}
