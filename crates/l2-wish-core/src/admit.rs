#![forbid(unsafe_code)]
//! Coarse-grained pure-safe Rust batch admission engine for `WishProviders.admitGear`.
//!
//! Eliminates dozens of per-candidate JS<->Rust N-API `createNativeBackend` / `solveAllocated`
//! crossings and full JS plan-tree `unpackBuffer` allocations per bot economy review by
//! decoding shared item descriptors once into Rust memory and running all admission rounds
//! (initial evaluation, family winner selection, `GEAR_ROOTS`/`GEAR_ROUNDS` claim propagation,
//! and shared held-stock re-allocation) inside a single pure-safe Rust pass over
//! `CompiledWishGraph` + Lean-4-verified `l2_wish_verified`.

use std::cmp::Ordering;

use crate::{
    cmp_js_diff, js_max, js_min, shortfall_wait_hours, sort_v8_by, CompiledWishGraph, PathKind,
    PlanRecord, SolveError, SolvedTree, TripRow, WishNode, WishPath, WishReq, MAX_NODES,
    MAX_SAFE_INT, MAX_TRIPS, MISSING_NODE,
};

pub const MAX_ARENA_DESCRIPTORS: usize = 2048;
pub const MAX_ARENA_CANDIDATES: usize = 512;

#[derive(Debug, Clone, Copy)]
pub struct ArenaDescriptor {
    pub is_item: bool,
    pub invalid: bool,
    pub path_start: usize,
    pub path_len: usize,
    pub exit_or_price: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct AdmitCandidate {
    pub family_id: i32,
    pub target_desc_idx: usize,
    pub keys_start: usize,
    pub keys_len: usize,
    pub key_lex_rank: u32,
    pub key_locale_rank: u32,
    pub first_weapon_grade: bool,
    pub is_completion_key: bool,
    pub invalid_node: bool,
    pub has_node_price: bool,
    pub has_null_horizon: bool,
    pub stock_start: usize,
    pub stock_len: usize,
    pub node_price: f64,
    pub value_hours: f64,
    pub progression_priority: f64,
    pub benefit_per_hour: f64,
    pub not_before_hours: f64,
    pub horizon_hours: f64,
    pub reserved: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct AdmitParams {
    pub hour_adena: f64,
    pub wallet: f64,
    pub refill_reserve: f64,
    pub has_stock_for: bool,
    pub luxury: bool,
    pub gear_roots_limit: usize,
    pub gear_rounds_limit: usize,
    pub max_nodes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PendingReason {
    NodeLimit = 1,
    NoPath = 2,
    EvaluationLimit = 3,
    NotReadyInHorizon = 4,
}

#[derive(Debug, Clone, Copy)]
pub struct AdmittedWitness {
    pub cand_idx: u32,
    pub evaluations: u32,
    pub price: f64,
    pub effort: f64,
    pub value_hours: f64,
    pub supported: bool,
    pub resolved: bool,
}

#[derive(Debug, Clone)]
pub struct AdmitOutcome {
    pub evaluations: u32,
    pub rounds: u32,
    pub gear_roots_dropped: u32,
    pub admitted: Vec<AdmittedWitness>,
    pub pending: Vec<(u32, PendingReason)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandStatus {
    Limit,
    NoPath,
    NotReady,
    Evaluated,
}

struct BuiltCandGraph {
    graph: CompiledWishGraph,
    /// Maps local node index `0..k` back to arena descriptor index.
    local_to_desc: Vec<usize>,
    /// Local index of `cand.target_desc_idx` (or `MISSING_NODE`).
    target_local: usize,
    /// Per-local-node stock arrays (indexed by `0..k+1`), populated once from candidate stock slices.
    stock_owned: Vec<u64>,
    stock_incoming: Vec<u64>,
}

#[derive(Debug, Clone)]
struct CandState {
    evaluations: u32,
    status: CandStatus,
    price: f64,
    effort: f64,
    value_hours: f64,
    full_value_hours: f64,
    supported: bool,
    resolved: bool,
    ready_gear: bool,
    funded_now: bool,
    /// Non-empty only when `has_stock_for` and `plan.is_some()`.
    has_claims: bool,
    /// Sparse `(desc_idx, used_amount)` pairs for claimed item descriptors (`used_amount > 0`).
    claims: Vec<(usize, u64)>,
}

impl Default for CandState {
    fn default() -> Self {
        Self {
            evaluations: 0,
            status: CandStatus::Limit,
            price: f64::INFINITY,
            effort: f64::INFINITY,
            value_hours: 0.0,
            full_value_hours: 0.0,
            supported: true,
            resolved: true,
            ready_gear: false,
            funded_now: false,
            has_claims: false,
            claims: Vec::new(),
        }
    }
}

#[inline]
fn nonnegative(v: f64) -> f64 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
fn fundable(st: &CandState) -> bool {
    st.supported && st.resolved
}

#[inline]
fn cash_charge(price: f64, reserved: f64) -> f64 {
    js_max(0.0, nonnegative(price) - nonnegative(reserved))
}

#[inline]
fn funding_delay(required_cash: f64, spendable_cash: f64, income_per_hour: f64) -> Option<f64> {
    let shortfall = nonnegative(required_cash) - nonnegative(spendable_cash);
    if shortfall.is_nan() {
        return None;
    }
    if shortfall <= 0.0 {
        return Some(0.0);
    }
    if income_per_hour.is_finite() && income_per_hour > 0.0 && shortfall.is_finite() {
        Some(shortfall / income_per_hour)
    } else {
        None
    }
}

#[inline]
fn ready_benefit(
    value_hours: f64,
    benefit_per_hour: f64,
    horizon_hours: f64,
    not_before_hours: f64,
    delay_hours: Option<f64>,
) -> Option<f64> {
    let delay = delay_hours?;
    if !delay.is_finite() || delay < 0.0 {
        return None;
    }
    let horizon = if horizon_hours.is_finite() && horizon_hours >= 0.0 {
        horizon_hours
    } else {
        f64::INFINITY
    };
    let eff = js_max(0.0, js_min(horizon, delay) - nonnegative(not_before_hours));
    Some(js_max(0.0, nonnegative(value_hours) - nonnegative(benefit_per_hour) * eff))
}

#[inline]
fn compute_ready_gear(
    graph: &CompiledWishGraph,
    tree: &SolvedTree,
    root_plan: &PlanRecord,
    target_local: usize,
    spendable: f64,
) -> bool {
    let mut acq: &PlanRecord = root_plan;
    if target_local != MISSING_NODE {
        for req in &root_plan.reqs {
            let child = &tree.records[req.child_plan_id];
            if child.node_idx == target_local {
                acq = child;
                break;
            }
        }
    }
    let cmd = match acq.execution_plan_id {
        Some(eid) => &tree.records[eid],
        None => acq,
    };
    if !cmd.executable || cmd.awaiting_incoming || !cmd.reqs.is_empty() {
        return false;
    }
    let avail_units = if cmd.is_owned_only {
        f64::INFINITY
    } else if cmd.override_available_units {
        cmd.available_units
    } else {
        let node = graph.nodes[cmd.node_idx];
        let p_off = if cmd.orig_path_index == u32::MAX {
            0
        } else {
            cmd.orig_path_index as usize
        };
        if p_off < node.path_len {
            graph.paths[node.path_start + p_off].available_units
        } else {
            f64::INFINITY
        }
    };
    if !(avail_units >= 1.0) {
        return false;
    }
    let cmd_price = if cmd.price.is_nan() { 0.0 } else { cmd.price };
    cmd_price <= spendable
}

fn finish_wish_eval(
    cand: &AdmitCandidate,
    graph: &CompiledWishGraph,
    tree: Option<&SolvedTree>,
    is_allocated: bool,
    target_local: usize,
    hour_adena: f64,
    adena_to_hours: f64,
    spendable: f64,
    st: &mut CandState,
) {
    let root_plan = tree.and_then(|t| t.root_plan_id.map(|id| (t, &t.records[id])));
    let (price, mut effort, supported, resolved_init) = match root_plan {
        Some((_, p)) => {
            let pr = if is_allocated {
                p.price
            } else if p.quoted == 1 {
                nonnegative(p.price)
            } else if cand.has_node_price {
                nonnegative(cand.node_price)
            } else {
                nonnegative(p.price)
            };
            (pr, p.effort, p.supported, p.resolved)
        }
        None => (f64::INFINITY, f64::INFINITY, true, true),
    };

    let base = nonnegative(cand.value_hours);
    let mut resolved = resolved_init;
    let value_hours = match root_plan {
        Some((_, p)) => {
            if nonnegative(cand.benefit_per_hour) > 0.0 {
                let delay = funding_delay(price, spendable, hour_adena);
                let total_delay = delay.map(|d| d + nonnegative(p.hours));
                let ready_horizon = if cand.has_null_horizon {
                    0.0
                } else {
                    cand.horizon_hours
                };
                match ready_benefit(
                    base,
                    cand.benefit_per_hour,
                    ready_horizon,
                    cand.not_before_hours,
                    total_delay,
                ) {
                    Some(ready) => ready * p.success_probability,
                    None => {
                        resolved = false;
                        base * p.success_probability
                    }
                }
            } else {
                base * p.success_probability
            }
        }
        None => 0.0,
    };
    let full_value_hours = match root_plan {
        Some((_, p)) => base * p.success_probability,
        None => 0.0,
    };

    if cand.progression_priority > 0.0 {
        if let Some((_, p)) = root_plan {
            let wait_hours =
                shortfall_wait_hours(js_max(0.0, p.price - spendable), adena_to_hours);
            let floor_effort = p.hours + wait_hours;
            effort = js_max(effort, floor_effort);
        }
    }

    st.price = price;
    st.effort = effort;
    st.supported = supported;
    st.resolved = resolved;
    st.value_hours = value_hours;
    st.full_value_hours = full_value_hours;
    st.ready_gear = match root_plan {
        Some((t, p)) => compute_ready_gear(graph, t, p, target_local, spendable),
        None => false,
    };
    st.funded_now = fundable(st) && cash_charge(price, cand.reserved) <= spendable;
    st.status = match root_plan {
        None => CandStatus::NoPath,
        Some((_, p)) => {
            let gate_horizon = if cand.has_null_horizon {
                0.0
            } else {
                cand.horizon_hours
            };
            if value_hours > 0.0 && nonnegative(p.hours) < gate_horizon {
                CandStatus::Evaluated
            } else if full_value_hours > 0.0 {
                CandStatus::NotReady
            } else {
                CandStatus::NoPath
            }
        }
    };
}

#[inline]
fn cand_score(st: &CandState) -> f64 {
    st.value_hours / js_max(1.0 / 3600.0, st.effort)
}

#[inline]
fn before(a_c: &AdmitCandidate, a_s: &CandState, b_c: &AdmitCandidate, b_s: &CandState) -> bool {
    if a_c.first_weapon_grade && b_c.first_weapon_grade && a_s.ready_gear != b_s.ready_gear {
        return a_s.ready_gear;
    }
    if a_c.progression_priority > 0.0
        && a_c.progression_priority == b_c.progression_priority
        && a_s.funded_now != b_s.funded_now
    {
        return a_s.funded_now;
    }
    if a_c.progression_priority != b_c.progression_priority {
        return a_c.progression_priority > b_c.progression_priority;
    }
    if a_c.is_completion_key != b_c.is_completion_key {
        return a_c.is_completion_key;
    }
    let sa = cand_score(a_s);
    let sb = cand_score(b_s);
    sa > sb || (sa == sb && a_c.key_lex_rank < b_c.key_lex_rank)
}

#[allow(clippy::too_many_arguments)]
fn build_candidate_graph(
    cand: &AdmitCandidate,
    descs: &[ArenaDescriptor],
    arena_paths: &[WishPath],
    arena_reqs: &[WishReq],
    path_trip_rows: &[TripRow],
    n_trip_keys: usize,
    cand_keys: &[i32],
    cand_stock_idx: &[i32],
    cand_stock_owned: &[u64],
    cand_stock_incoming: &[u64],
    params: &AdmitParams,
    desc_to_local: &mut [usize],
    trip_key_to_local: &mut [i32],
) -> Result<BuiltCandGraph, ()> {
    if cand.invalid_node || cand.keys_len + 1 > params.max_nodes || cand.keys_len + 1 > MAX_NODES {
        return Err(());
    }
    let keys = &cand_keys[cand.keys_start..cand.keys_start + cand.keys_len];
    let k = keys.len();
    let mut local_to_desc = Vec::with_capacity(k);
    let mut valid = true;
    for (li, &d_raw) in keys.iter().enumerate() {
        if d_raw < 0 || (d_raw as usize) >= descs.len() {
            valid = false;
            break;
        }
        let d = d_raw as usize;
        if descs[d].invalid || desc_to_local[d] != MISSING_NODE {
            valid = false;
            break;
        }
        desc_to_local[d] = li;
        local_to_desc.push(d);
    }
    if !valid {
        for &d in &local_to_desc {
            desc_to_local[d] = MISSING_NODE;
        }
        return Err(());
    }

    let target_local = if cand.target_desc_idx < descs.len() {
        desc_to_local[cand.target_desc_idx]
    } else {
        MISSING_NODE
    };

    let mut local_nodes = Vec::with_capacity(k + 1);
    let mut local_paths = Vec::with_capacity(k * 2 + 1);
    let mut local_reqs = Vec::with_capacity(k * 4 + 2);
    let mut local_trips: Vec<TripRow> = Vec::new();
    let mut touched_trip_keys: Vec<usize> = Vec::new();

    for &d in &local_to_desc {
        let desc = descs[d];
        let p_start = local_paths.len();
        for p_off in 0..desc.path_len {
            let p_idx = desc.path_start + p_off;
            let mut p = arena_paths[p_idx];
            if p.trip_index >= 0 {
                let tk = p.trip_index as usize;
                if tk >= n_trip_keys {
                    for &dd in &local_to_desc {
                        desc_to_local[dd] = MISSING_NODE;
                    }
                    for &ttk in &touched_trip_keys {
                        trip_key_to_local[ttk] = -1;
                    }
                    return Err(());
                }
                let mapped = trip_key_to_local[tk];
                if mapped >= 0 {
                    p.trip_index = mapped;
                } else {
                    if local_trips.len() >= MAX_TRIPS {
                        for &dd in &local_to_desc {
                            desc_to_local[dd] = MISSING_NODE;
                        }
                        for &ttk in &touched_trip_keys {
                            trip_key_to_local[ttk] = -1;
                        }
                        return Err(());
                    }
                    let ni = local_trips.len() as i32;
                    trip_key_to_local[tk] = ni;
                    touched_trip_keys.push(tk);
                    local_trips.push(path_trip_rows[p_idx]);
                    p.trip_index = ni;
                }
            }
            let s_start = local_reqs.len();
            for r_off in 0..p.stockless_req_len {
                let mut r = arena_reqs[p.stockless_req_start + r_off];
                r.child_node = if r.child_node < descs.len() {
                    desc_to_local[r.child_node]
                } else {
                    MISSING_NODE
                };
                local_reqs.push(r);
            }
            let a_start = local_reqs.len();
            for r_off in 0..p.alloc_req_len {
                let mut r = arena_reqs[p.alloc_req_start + r_off];
                r.child_node = if r.child_node < descs.len() {
                    desc_to_local[r.child_node]
                } else {
                    MISSING_NODE
                };
                local_reqs.push(r);
            }
            p.stockless_req_start = s_start;
            p.alloc_req_start = a_start;
            local_paths.push(p);
        }
        local_nodes.push(WishNode {
            is_item: desc.is_item,
            exit_or_price: desc.exit_or_price,
            path_start: p_start,
            path_len: desc.path_len,
        });
    }

    for &ttk in &touched_trip_keys {
        trip_key_to_local[ttk] = -1;
    }

    // Synthetic candidate root node at local index `k`: 1 path requiring `target_local` x 1.
    let root_p_start = local_paths.len();
    let root_s_start = local_reqs.len();
    local_reqs.push(WishReq {
        child_node: target_local,
        amount: 1.0,
        once: false,
        free_units: f64::INFINITY,
        orig_index: 0,
    });
    let root_a_start = local_reqs.len();
    local_reqs.push(WishReq {
        child_node: target_local,
        amount: 1.0,
        once: false,
        free_units: f64::INFINITY,
        orig_index: 0,
    });
    local_paths.push(WishPath {
        kind: PathKind::Other,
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
        unit_price: 0.0,
        unit_hours: 0.0,
        stockless_unit_effort: 0.0,
        alloc_unit_effort: 0.0,
        product_count: 1.0,
        per_command: 1,
        available_units: f64::INFINITY,
        batch_limit: f64::INFINITY,
        acquisition_order: 0.0,
        success_probability: 1.0,
        trip_index: -1,
        stockless_req_start: root_s_start,
        stockless_req_len: 1,
        alloc_req_start: root_a_start,
        alloc_req_len: 1,
        orig_path_index: 0,
    });
    local_nodes.push(WishNode {
        is_item: false,
        exit_or_price: nonnegative(cand.node_price),
        path_start: root_p_start,
        path_len: 1,
    });

    let mut stock_owned = vec![0u64; k + 1];
    let mut stock_incoming = vec![0u64; k + 1];
    if params.has_stock_for && cand.stock_len > 0 {
        for s_off in 0..cand.stock_len {
            let si = cand.stock_start + s_off;
            let d_raw = cand_stock_idx[si];
            if d_raw >= 0 && (d_raw as usize) < descs.len() {
                let li = desc_to_local[d_raw as usize];
                if li < k {
                    stock_owned[li] = cand_stock_owned[si].min(MAX_SAFE_INT);
                    stock_incoming[li] = cand_stock_incoming[si].min(MAX_SAFE_INT);
                }
            }
        }
    }

    for &d in &local_to_desc {
        desc_to_local[d] = MISSING_NODE;
    }

    let graph = CompiledWishGraph::new(
        local_nodes,
        local_paths,
        local_reqs,
        local_trips,
        params.hour_adena,
        params.wallet,
        params.refill_reserve,
    )
    .map_err(|_| ())?;

    Ok(BuiltCandGraph {
        graph,
        local_to_desc,
        target_local,
        stock_owned,
        stock_incoming,
    })
}

/// Runs the complete `WishProviders.admitGear` admission pipeline inside Rust.
#[allow(clippy::too_many_arguments)]
pub fn admit_gear(
    descs: &[ArenaDescriptor],
    arena_paths: &[WishPath],
    arena_reqs: &[WishReq],
    path_trip_rows: &[TripRow],
    n_trip_keys: usize,
    cands: &[AdmitCandidate],
    cand_keys: &[i32],
    cand_stock_idx: &[i32],
    cand_stock_owned: &[u64],
    cand_stock_incoming: &[u64],
    params: AdmitParams,
) -> Result<AdmitOutcome, &'static str> {
    if descs.len() > MAX_ARENA_DESCRIPTORS {
        return Err("descriptors exceed MAX_ARENA_DESCRIPTORS");
    }
    if cands.len() > MAX_ARENA_CANDIDATES {
        return Err("candidates exceed MAX_ARENA_CANDIDATES");
    }
    if path_trip_rows.len() != arena_paths.len() {
        return Err("path_trip_rows length mismatch");
    }
    if n_trip_keys > arena_paths.len() {
        return Err("n_trip_keys exceeds arena_paths length");
    }
    for d in descs {
        if d.path_start
            .checked_add(d.path_len)
            .is_none_or(|e| e > arena_paths.len())
        {
            return Err("descriptor path range out of bounds");
        }
    }
    for p in arena_paths {
        if p.stockless_req_start
            .checked_add(p.stockless_req_len)
            .is_none_or(|e| e > arena_reqs.len())
        {
            return Err("arena stockless req range out of bounds");
        }
        if p.alloc_req_start
            .checked_add(p.alloc_req_len)
            .is_none_or(|e| e > arena_reqs.len())
        {
            return Err("arena alloc req range out of bounds");
        }
        if p.trip_index < -1
            || (p.trip_index >= 0 && (p.trip_index as usize) >= n_trip_keys)
        {
            return Err("arena trip_index out of bounds");
        }
    }
    for r in arena_reqs {
        if r.child_node != MISSING_NODE && r.child_node >= descs.len() {
            return Err("arena req child_node out of bounds");
        }
    }
    for c in cands {
        if c.keys_start
            .checked_add(c.keys_len)
            .is_none_or(|e| e > cand_keys.len())
        {
            return Err("candidate keys range out of bounds");
        }
        if c.stock_start
            .checked_add(c.stock_len)
            .is_none_or(|e| e > cand_stock_idx.len())
            || c.stock_start + c.stock_len > cand_stock_owned.len()
            || c.stock_start + c.stock_len > cand_stock_incoming.len()
        {
            return Err("candidate stock range out of bounds");
        }
    }

    let n_cands = cands.len();
    if n_cands == 0 {
        return Ok(AdmitOutcome {
            evaluations: 0,
            rounds: 0,
            gear_roots_dropped: 0,
            admitted: Vec::new(),
            pending: Vec::new(),
        });
    }

    let n_descs = descs.len();
    let adena_to_hours = if params.hour_adena > 0.0 {
        1.0 / params.hour_adena
    } else {
        f64::INFINITY
    };
    let spendable = js_max(0.0, nonnegative(params.wallet) - nonnegative(params.refill_reserve));

    let mut desc_to_local = vec![MISSING_NODE; n_descs];
    let mut trip_key_to_local = vec![-1i32; n_trip_keys];
    let mut graphs: Vec<Option<Result<BuiltCandGraph, ()>>> = (0..n_cands).map(|_| None).collect();
    let mut states: Vec<CandState> = vec![CandState::default(); n_cands];
    let mut total_evals: u32 = 0;

    let mut local_used_buf = [0u64; MAX_NODES];

    let mut evaluate_cand = |ci: usize,
                             used_by_desc: &[u64],
                             graphs: &mut [Option<Result<BuiltCandGraph, ()>>],
                             states: &mut [CandState],
                             desc_to_local: &mut [usize],
                             trip_key_to_local: &mut [i32]| {
        total_evals += 1;
        let st = &mut states[ci];
        st.evaluations += 1;
        st.status = CandStatus::Limit;
        st.has_claims = false;
        st.claims.clear();
        let cand = &cands[ci];
        if cand.keys_len + 1 > params.max_nodes {
            return;
        }
        if graphs[ci].is_none() {
            graphs[ci] = Some(build_candidate_graph(
                cand,
                descs,
                arena_paths,
                arena_reqs,
                path_trip_rows,
                n_trip_keys,
                cand_keys,
                cand_stock_idx,
                cand_stock_owned,
                cand_stock_incoming,
                &params,
                desc_to_local,
                trip_key_to_local,
            ));
        }
        let Some(Ok(built)) = graphs[ci].as_mut() else {
            return;
        };
        let k = built.local_to_desc.len();
        let completion_first = cand.progression_priority > 0.0;
        if params.has_stock_for {
            for (li, &d) in built.local_to_desc.iter().enumerate() {
                local_used_buf[li] = used_by_desc[d].min(MAX_SAFE_INT);
            }
            local_used_buf[k] = 0;
            let solved = match built.graph.solve_allocated(
                k,
                1,
                false,
                completion_first,
                &built.stock_owned,
                &built.stock_incoming,
                &local_used_buf[..=k],
            ) {
                Ok(t) => t,
                Err(SolveError::Cyclic | SolveError::MissingRequirement) => return,
                Err(SolveError::InvalidInput(_)) => return,
            };
            finish_wish_eval(
                cand,
                &built.graph,
                solved.as_ref(),
                true,
                built.target_local,
                params.hour_adena,
                adena_to_hours,
                spendable,
                st,
            );
            if let Some(tree) = &solved {
                if tree.root_plan_id.is_some() {
                    st.has_claims = true;
                    // Retain both newly updated local item claims and prior global used_by_desc
                    // implicitly via sparse diffs against `used_by_desc` (caller merges max).
                    for (li, &d) in built.local_to_desc.iter().enumerate() {
                        if descs[d].is_item && li < tree.used_out.len() && tree.used_out[li] > 0 {
                            st.claims.push((d, tree.used_out[li]));
                        }
                    }
                }
            }
        } else {
            let solved = match built.graph.solve_stockless(k, false, completion_first) {
                Ok(t) => t,
                Err(SolveError::Cyclic | SolveError::MissingRequirement) => return,
                Err(SolveError::InvalidInput(_)) => return,
            };
            finish_wish_eval(
                cand,
                &built.graph,
                solved.as_ref(),
                false,
                built.target_local,
                params.hour_adena,
                adena_to_hours,
                spendable,
                st,
            );
        }
    };

    // Round 1: initial evaluation of all candidates against zero used stock.
    let mut used_by_desc = vec![0u64; n_descs];
    for ci in 0..n_cands {
        evaluate_cand(
            ci,
            &used_by_desc,
            &mut graphs,
            &mut states,
            &mut desc_to_local,
            &mut trip_key_to_local,
        );
    }
    let mut rounds: u32 = 1;

    // Collect dense family list in first-seen candidate order to match JS Map iteration order.
    let mut family_ids: Vec<i32> = Vec::new();
    let mut cand_family_slot: Vec<usize> = Vec::with_capacity(n_cands);
    for c in cands {
        if let Some(pos) = family_ids.iter().position(|&f| f == c.family_id) {
            cand_family_slot.push(pos);
        } else {
            cand_family_slot.push(family_ids.len());
            family_ids.push(c.family_id);
        }
    }
    let n_families = family_ids.len();
    let mut closed_family = vec![false; n_families];
    let mut union_desc = vec![false; n_descs];
    let mut union_size: usize = 0;
    let mut admitted: Vec<usize> = Vec::with_capacity(params.gear_roots_limit.min(n_cands));
    let mut pending: Vec<(u32, PendingReason)> = Vec::new();
    let mut claimed_mark = vec![false; n_descs];

    let collect_winners = |closed: &[bool], states: &[CandState]| -> Vec<usize> {
        let mut best_by_fam: Vec<Option<usize>> = vec![None; n_families];
        for ci in 0..n_cands {
            if states[ci].status != CandStatus::Evaluated {
                continue;
            }
            let fs = cand_family_slot[ci];
            if closed[fs] {
                continue;
            }
            let f_cur = fundable(&states[ci]) as i32;
            let replace = match best_by_fam[fs] {
                None => true,
                Some(hi) => {
                    let f_held = fundable(&states[hi]) as i32;
                    f_cur > f_held
                        || (f_cur == f_held && before(&cands[ci], &states[ci], &cands[hi], &states[hi]))
                }
            };
            if replace {
                best_by_fam[fs] = Some(ci);
            }
        }
        let mut out: Vec<usize> = best_by_fam.into_iter().flatten().collect();
        sort_v8_by(&mut out, |&ai, &bi| {
            let p_ord = cmp_js_diff(cands[bi].progression_priority, cands[ai].progression_priority);
            if p_ord != Ordering::Equal {
                return p_ord;
            }
            if params.luxury {
                let f_ord = (fundable(&states[bi]) as i32).cmp(&(fundable(&states[ai]) as i32));
                if f_ord != Ordering::Equal {
                    return f_ord;
                }
            }
            if before(&cands[ai], &states[ai], &cands[bi], &states[bi]) {
                Ordering::Less
            } else if before(&cands[bi], &states[bi], &cands[ai], &states[ai]) {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        });
        out
    };

    let mut desc_seen_tmp = vec![false; n_descs];
    loop {
        if admitted.len() >= params.gear_roots_limit {
            break;
        }
        let w_list = collect_winners(&closed_family, &states);
        let winner = match w_list.first() {
            Some(&ci) => ci,
            None => break,
        };
        closed_family[cand_family_slot[winner]] = true;

        // Union check matching `[...winner.keys, winner.node.key].filter(k => !union.has(k)).length + union.size > MAX_NODES`.
        let w_keys = &cand_keys[cands[winner].keys_start..cands[winner].keys_start + cands[winner].keys_len];
        let mut new_count: usize = 1; // winner.node.key is unique per candidate
        for &d_raw in w_keys {
            if d_raw >= 0 && (d_raw as usize) < n_descs {
                let d = d_raw as usize;
                if !union_desc[d] && !desc_seen_tmp[d] {
                    desc_seen_tmp[d] = true;
                    new_count += 1;
                }
            }
        }
        for &d_raw in w_keys {
            if d_raw >= 0 && (d_raw as usize) < n_descs {
                desc_seen_tmp[d_raw as usize] = false;
            }
        }
        if union_size + new_count > params.max_nodes {
            pending.push((winner as u32, PendingReason::NodeLimit));
            continue;
        }
        for &d_raw in w_keys {
            if d_raw >= 0 && (d_raw as usize) < n_descs {
                let d = d_raw as usize;
                if !union_desc[d] {
                    union_desc[d] = true;
                    union_size += 1;
                }
            }
        }
        union_size += 1; // winner.node.key
        admitted.push(winner);

        if admitted.len() >= params.gear_roots_limit
            || !states[winner].has_claims
            || (rounds as usize) >= params.gear_rounds_limit
        {
            continue;
        }
        let mut any_claimed = false;
        for &(d, count) in &states[winner].claims {
            if count > used_by_desc[d] {
                claimed_mark[d] = true;
                any_claimed = true;
                used_by_desc[d] = count;
            }
        }
        if !any_claimed {
            continue;
        }
        let mut affected: Vec<usize> = Vec::new();
        for ci in 0..n_cands {
            if closed_family[cand_family_slot[ci]] {
                continue;
            }
            let c_keys = &cand_keys[cands[ci].keys_start..cands[ci].keys_start + cands[ci].keys_len];
            if c_keys
                .iter()
                .any(|&d_raw| d_raw >= 0 && (d_raw as usize) < n_descs && claimed_mark[d_raw as usize])
            {
                affected.push(ci);
            }
        }
        for &(d, _) in &states[winner].claims {
            claimed_mark[d] = false;
        }
        if affected.is_empty() {
            continue;
        }
        rounds += 1;
        for ci in affected {
            evaluate_cand(
                ci,
                &used_by_desc,
                &mut graphs,
                &mut states,
                &mut desc_to_local,
                &mut trip_key_to_local,
            );
        }
    }

    let gear_roots_dropped = if admitted.len() >= params.gear_roots_limit {
        collect_winners(&closed_family, &states).len() as u32
    } else {
        0
    };

    // Shared held-stock re-allocation pass (WishProviders.js:1237-1274).
    if params.has_stock_for && admitted.len() >= 2 {
        let mut seen_count = vec![0u8; n_descs];
        for &ci in &admitted {
            let c_keys = &cand_keys[cands[ci].keys_start..cands[ci].keys_start + cands[ci].keys_len];
            for &d_raw in c_keys {
                if d_raw >= 0 && (d_raw as usize) < n_descs {
                    let d = d_raw as usize;
                    if !desc_seen_tmp[d] {
                        desc_seen_tmp[d] = true;
                        seen_count[d] = seen_count[d].saturating_add(1);
                    }
                }
            }
            for &d_raw in c_keys {
                if d_raw >= 0 && (d_raw as usize) < n_descs {
                    desc_seen_tmp[d_raw as usize] = false;
                }
            }
        }
        let shared_claimed = (0..n_descs).any(|d| {
            descs[d].is_item
                && seen_count[d] >= 2
                && admitted
                    .iter()
                    .any(|&ci| states[ci].claims.iter().any(|&(cd, cnt)| cd == d && cnt > 0))
        });

        if shared_claimed {
            struct SharedRow {
                ci: usize,
                base_full_value: f64,
                base_price: f64,
            }
            let mut rows: Vec<SharedRow> = Vec::with_capacity(admitted.len());
            for &ci in &admitted {
                total_evals += 1;
                let st = &mut states[ci];
                st.evaluations += 1;
                st.status = CandStatus::Limit;
                st.has_claims = false;
                st.claims.clear();
                let cand = &cands[ci];
                if graphs[ci].is_none() {
                    graphs[ci] = Some(build_candidate_graph(
                        cand,
                        descs,
                        arena_paths,
                        arena_reqs,
                        path_trip_rows,
                        n_trip_keys,
                        cand_keys,
                        cand_stock_idx,
                        cand_stock_owned,
                        cand_stock_incoming,
                        &params,
                        &mut desc_to_local,
                        &mut trip_key_to_local,
                    ));
                }
                let Some(Ok(b_ref)) = graphs[ci].as_mut() else {
                    continue;
                };
                b_ref.graph.clear_stockless_memo();
                let k = b_ref.local_to_desc.len();
                let solved = match b_ref
                    .graph
                    .solve_stockless(k, false, cand.progression_priority > 0.0)
                {
                    Ok(t) => t,
                    Err(SolveError::Cyclic | SolveError::MissingRequirement | SolveError::InvalidInput(_)) => {
                        continue
                    }
                };
                let mut base_st = CandState::default();
                finish_wish_eval(
                    cand,
                    &b_ref.graph,
                    solved.as_ref(),
                    false,
                    b_ref.target_local,
                    params.hour_adena,
                    adena_to_hours,
                    spendable,
                    &mut base_st,
                );
                let has_plan = solved.as_ref().and_then(|t| t.root_plan_id).is_some();
                if has_plan && base_st.full_value_hours > 0.0 {
                    rows.push(SharedRow {
                        ci,
                        base_full_value: base_st.full_value_hours,
                        base_price: base_st.price,
                    });
                } else {
                    st.status = CandStatus::NoPath;
                }
            }

            sort_v8_by(&mut rows, |a, b| {
                let comp_ord =
                    (cands[b.ci].is_completion_key as i32).cmp(&(cands[a.ci].is_completion_key as i32));
                if comp_ord != Ordering::Equal {
                    return comp_ord;
                }
                let ra = a.base_full_value / js_max(1.0, a.base_price);
                let rb = b.base_full_value / js_max(1.0, b.base_price);
                let r_ord = cmp_js_diff(rb, ra);
                if r_ord != Ordering::Equal {
                    return r_ord;
                }
                cands[a.ci].key_locale_rank.cmp(&cands[b.ci].key_locale_rank)
            });

            used_by_desc.fill(0);
            for row in rows {
                let ci = row.ci;
                let cand = &cands[ci];
                let st = &mut states[ci];
                let Some(Ok(built)) = graphs[ci].as_ref() else {
                    st.status = CandStatus::Limit;
                    continue;
                };
                let k = built.local_to_desc.len();
                for (li, &d) in built.local_to_desc.iter().enumerate() {
                    local_used_buf[li] = used_by_desc[d].min(MAX_SAFE_INT);
                }
                local_used_buf[k] = 0;
                let solved = match built.graph.solve_allocated(
                    k,
                    1,
                    false,
                    cand.progression_priority > 0.0,
                    &built.stock_owned,
                    &built.stock_incoming,
                    &local_used_buf[..=k],
                ) {
                    Ok(t) => t,
                    Err(_) => {
                        st.status = CandStatus::Limit;
                        continue;
                    }
                };
                finish_wish_eval(
                    cand,
                    &built.graph,
                    solved.as_ref(),
                    true,
                    built.target_local,
                    params.hour_adena,
                    adena_to_hours,
                    spendable,
                    st,
                );
                if st.status == CandStatus::Evaluated {
                    if let Some(tree) = &solved {
                        if tree.root_plan_id.is_some() {
                            st.has_claims = true;
                            for (li, &d) in built.local_to_desc.iter().enumerate() {
                                if descs[d].is_item && li < tree.used_out.len() && tree.used_out[li] > 0 {
                                    used_by_desc[d] = tree.used_out[li];
                                    st.claims.push((d, tree.used_out[li]));
                                }
                            }
                        }
                    }
                }
            }

            let mut idx = admitted.len();
            while idx > 0 {
                idx -= 1;
                let ci = admitted[idx];
                if states[ci].status != CandStatus::Evaluated {
                    if states[ci].status == CandStatus::NoPath {
                        pending.push((ci as u32, PendingReason::NoPath));
                    }
                    admitted.remove(idx);
                }
            }
        }
    }

    let mut is_admitted = vec![false; n_cands];
    for &ci in &admitted {
        is_admitted[ci] = true;
    }
    for ci in 0..n_cands {
        if states[ci].status == CandStatus::Limit && !is_admitted[ci] {
            pending.push((ci as u32, PendingReason::EvaluationLimit));
        }
    }
    for ci in 0..n_cands {
        if states[ci].status == CandStatus::NotReady {
            pending.push((ci as u32, PendingReason::NotReadyInHorizon));
        }
    }

    let admitted_witnesses = admitted
        .into_iter()
        .map(|ci| {
            let st = &states[ci];
            AdmittedWitness {
                cand_idx: ci as u32,
                evaluations: st.evaluations,
                price: st.price,
                effort: st.effort,
                value_hours: st.value_hours,
                supported: st.supported,
                resolved: st.resolved,
            }
        })
        .collect();

    Ok(AdmitOutcome {
        evaluations: total_evals,
        rounds,
        gear_roots_dropped,
        admitted: admitted_witnesses,
        pending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buy_path(price: f64, avail: f64, hour_adena: f64) -> WishPath {
        WishPath {
            kind: PathKind::Buy,
            available: true,
            raw_available: true,
            executable: true,
            supported: avail != 0.0,
            quoted: true,
            repeatable: true,
            has_valuation: false,
            val_price: 0.0,
            val_effort: 0.0,
            val_hours: 0.0,
            unit_price: price,
            unit_hours: 0.0,
            stockless_unit_effort: price / hour_adena,
            alloc_unit_effort: price / hour_adena,
            product_count: 1.0,
            per_command: 1,
            available_units: avail,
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

    fn craft_path(req_start: usize, req_len: usize) -> WishPath {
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
            success_probability: 1.0,
            trip_index: -1,
            stockless_req_start: req_start,
            stockless_req_len: req_len,
            alloc_req_start: req_start,
            alloc_req_len: req_len,
            orig_path_index: 0,
        }
    }

    fn base_cand(family_id: i32, target: usize, keys_start: usize, keys_len: usize, rank: u32) -> AdmitCandidate {
        AdmitCandidate {
            family_id,
            target_desc_idx: target,
            keys_start,
            keys_len,
            key_lex_rank: rank,
            key_locale_rank: rank,
            first_weapon_grade: false,
            is_completion_key: false,
            invalid_node: false,
            has_node_price: true,
            has_null_horizon: false,
            stock_start: 0,
            stock_len: 0,
            node_price: 1000.0,
            value_hours: 10.0,
            progression_priority: 0.0,
            benefit_per_hour: 0.0,
            not_before_hours: 0.0,
            horizon_hours: 100.0,
            reserved: 0.0,
        }
    }

    fn zero_trips(n: usize) -> Vec<TripRow> {
        vec![TripRow { fees: 0.0, hours: 0.0 }; n]
    }

    #[test]
    fn admits_best_per_family_and_respects_gear_roots_cap() {
        let hour_adena = 1000.0;
        let mut descs = Vec::new();
        let mut paths = Vec::new();
        let mut cands = Vec::new();
        let mut keys = Vec::new();
        for i in 0..6 {
            descs.push(ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: i,
                path_len: 1,
                exit_or_price: 500.0 + i as f64 * 100.0,
            });
            paths.push(buy_path(500.0 + i as f64 * 100.0, 10.0, hour_adena));
            keys.push(i as i32);
            let mut c = base_cand(if i < 2 { -1 } else { i as i32 }, i, i, 1, i as u32);
            c.value_hours = 10.0 - i as f64;
            c.node_price = 500.0 + i as f64 * 100.0;
            cands.push(c);
        }
        let path_trips = zero_trips(paths.len());
        let outcome = admit_gear(
            &descs,
            &paths,
            &[],
            &path_trips,
            0,
            &cands,
            &keys,
            &[],
            &[],
            &[],
            AdmitParams {
                hour_adena,
                wallet: 5000.0,
                refill_reserve: 0.0,
                has_stock_for: false,
                luxury: false,
                gear_roots_limit: 4,
                gear_rounds_limit: 4,
                max_nodes: 40,
            },
        )
        .expect("ok");
        assert_eq!(outcome.rounds, 1);
        assert_eq!(outcome.evaluations, 6);
        assert_eq!(outcome.admitted.len(), 4);
        assert_eq!(outcome.gear_roots_dropped, 1); // 5 families, 4 admitted -> 1 family dropped
        assert_eq!(outcome.admitted[0].cand_idx, 0); // best of weapon family (-1)
        assert_eq!(outcome.admitted[1].cand_idx, 2);
        assert_eq!(outcome.admitted[2].cand_idx, 3);
        assert_eq!(outcome.admitted[3].cand_idx, 4);
    }

    #[test]
    fn shared_stock_triggers_reeval_and_realloc_in_value_per_price_order() {
        // Material desc 0: owned=1, cannot be bought (no buy path).
        // Craft item desc 1 (family 1): requires 1x desc 0, high value/price (val=10, price=100).
        // Craft item desc 2 (family 2): requires 1x desc 0, lower value/price (val=6, price=100),
        // also has an expensive buy path (price=10000) so it survives stockless and falls back in realloc!
        let hour_adena = 1000.0;
        let descs = vec![
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 0,
                path_len: 1,
                exit_or_price: 50.0,
            },
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 1,
                path_len: 1,
                exit_or_price: 100.0,
            },
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 2,
                path_len: 2,
                exit_or_price: 100.0,
            },
        ];
        let mut unavail_mat = buy_path(50.0, 0.0, hour_adena);
        unavail_mat.executable = false;
        unavail_mat.supported = false;
        unavail_mat.quoted = false;
        let paths = vec![
            unavail_mat,
            craft_path(0, 1),
            craft_path(1, 1),
            buy_path(10000.0, 5.0, hour_adena),
        ];
        let reqs = vec![
            WishReq {
                child_node: 0,
                amount: 1.0,
                once: false,
                free_units: f64::INFINITY,
                orig_index: 0,
            },
            WishReq {
                child_node: 0,
                amount: 1.0,
                once: false,
                free_units: f64::INFINITY,
                orig_index: 0,
            },
        ];
        let keys = vec![0, 1, 0, 2];
        let stock_idx = vec![0, 1, 0, 2];
        let stock_owned = vec![1, 0, 1, 0];
        let stock_incoming = vec![0, 0, 0, 0];
        let mut c0 = base_cand(1, 1, 0, 2, 0);
        c0.value_hours = 10.0;
        c0.node_price = 100.0;
        c0.stock_start = 0;
        c0.stock_len = 2;
        let mut c1 = base_cand(2, 2, 2, 2, 1);
        c1.value_hours = 6.0;
        c1.node_price = 100.0;
        c1.stock_start = 2;
        c1.stock_len = 2;

        let path_trips = zero_trips(paths.len());
        let outcome = admit_gear(
            &descs,
            &paths,
            &reqs,
            &path_trips,
            0,
            &[c0, c1],
            &keys,
            &stock_idx,
            &stock_owned,
            &stock_incoming,
            AdmitParams {
                hour_adena,
                wallet: 20000.0,
                refill_reserve: 0.0,
                has_stock_for: true,
                luxury: false,
                gear_roots_limit: 4,
                gear_rounds_limit: 4,
                max_nodes: 40,
            },
        )
        .expect("ok");

        // Round 1 evaluates both (2); winner c0 claims desc 0 -> Round 2 re-evaluates c1 (3);
        // c1 falls back to buy(10000) and is admitted; shared-stock pass sees desc 0 shared & claimed -> +2 evals (5).
        assert_eq!(outcome.rounds, 2);
        assert_eq!(outcome.evaluations, 5);
        assert_eq!(outcome.admitted.len(), 2);
        assert_eq!(outcome.admitted[0].cand_idx, 0);
        assert_eq!(outcome.admitted[0].price, 0.0); // crafted from owned mat
        assert_eq!(outcome.admitted[1].cand_idx, 1);
        assert_eq!(outcome.admitted[1].price, 10000.0); // bought after c0 claimed mat
    }

    #[test]
    fn respects_limit_and_not_ready_pending_reasons() {
        let hour_adena = 100.0;
        let descs = vec![
            ArenaDescriptor {
                is_item: true,
                invalid: true,
                path_start: 0,
                path_len: 0,
                exit_or_price: 0.0,
            },
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 0,
                path_len: 1,
                exit_or_price: 50000.0,
            },
        ];
        let paths = vec![buy_path(50000.0, 1.0, hour_adena)];
        let keys = vec![0, 1];
        let c_invalid = base_cand(1, 0, 0, 1, 0);
        let mut c_not_ready = base_cand(2, 1, 1, 1, 1);
        c_not_ready.value_hours = 10.0;
        c_not_ready.benefit_per_hour = 1.0;
        c_not_ready.horizon_hours = 10.0; // delay = 50000/100 = 500h > 10h -> readyBenefit = 0 -> NotReady!
        let path_trips = zero_trips(paths.len());
        let outcome = admit_gear(
            &descs,
            &paths,
            &[],
            &path_trips,
            0,
            &[c_invalid, c_not_ready],
            &keys,
            &[],
            &[],
            &[],
            AdmitParams {
                hour_adena,
                wallet: 0.0,
                refill_reserve: 0.0,
                has_stock_for: false,
                luxury: false,
                gear_roots_limit: 4,
                gear_rounds_limit: 4,
                max_nodes: 40,
            },
        )
        .expect("ok");
        assert!(outcome.admitted.is_empty());
        assert_eq!(
            outcome.pending,
            vec![
                (0, PendingReason::EvaluationLimit),
                (1, PendingReason::NotReadyInHorizon)
            ]
        );
    }

    #[test]
    fn does_not_panic_on_non_transitive_or_nan_winner_order() {
        let hour_adena = 1000.0;
        let mut descs = Vec::new();
        let mut paths = Vec::new();
        let mut cands = Vec::new();
        let mut keys = Vec::new();
        // Construct > 12 families including NaN progressionPriority and mixed first_weapon_grade
        // so both TimSort runs and non-transitive comparator edges are exercised without panicking.
        for i in 0..16usize {
            descs.push(ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: i,
                path_len: 1,
                exit_or_price: 500.0 + (i as f64) * 50.0,
            });
            paths.push(buy_path(500.0 + (i as f64) * 50.0, 10.0, hour_adena));
            keys.push(i as i32);
            let mut c = base_cand(i as i32, i, i, 1, i as u32);
            c.value_hours = 10.0 + ((i % 3) as f64);
            c.node_price = 500.0 + (i as f64) * 50.0;
            c.first_weapon_grade = i % 3 == 0;
            c.progression_priority = if i % 4 == 1 { f64::NAN } else { (i % 2) as f64 };
            cands.push(c);
        }
        let path_trips = zero_trips(paths.len());
        let outcome = admit_gear(
            &descs,
            &paths,
            &[],
            &path_trips,
            0,
            &cands,
            &keys,
            &[],
            &[],
            &[],
            AdmitParams {
                hour_adena,
                wallet: 50000.0,
                refill_reserve: 0.0,
                has_stock_for: false,
                luxury: false,
                gear_roots_limit: 4,
                gear_rounds_limit: 4,
                max_nodes: 40,
            },
        )
        .expect("ok");
        assert_eq!(outcome.admitted.len(), 4);
    }

    #[test]
    fn isolates_conflicting_trip_costs_across_candidates() {
        let hour_adena = 1000.0;
        let descs = vec![
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 0,
                path_len: 1,
                exit_or_price: 500.0,
            },
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 1,
                path_len: 1,
                exit_or_price: 500.0,
            },
        ];
        let mut p0 = buy_path(500.0, 10.0, hour_adena);
        p0.trip_index = 0;
        let mut p1 = buy_path(500.0, 10.0, hour_adena);
        p1.trip_index = 0; // Same trip key string, different { fees, hours }!
        let paths = vec![p0, p1];
        let path_trips = vec![
            TripRow { fees: 100.0, hours: 0.5 },
            TripRow { fees: 9000.0, hours: 10.0 },
        ];
        let keys = vec![0, 1];
        let mut c0 = base_cand(1, 0, 0, 1, 0);
        c0.value_hours = 20.0;
        let mut c1 = base_cand(2, 1, 1, 1, 1);
        c1.value_hours = 20.0;
        let outcome = admit_gear(
            &descs,
            &paths,
            &[],
            &path_trips,
            1,
            &[c0, c1],
            &keys,
            &[],
            &[],
            &[],
            AdmitParams {
                hour_adena,
                wallet: 50000.0,
                refill_reserve: 0.0,
                has_stock_for: false,
                luxury: false,
                gear_roots_limit: 4,
                gear_rounds_limit: 4,
                max_nodes: 40,
            },
        )
        .expect("ok");
        assert_eq!(outcome.admitted.len(), 2);
        let w0 = outcome.admitted.iter().find(|w| w.cand_idx == 0).unwrap();
        let w1 = outcome.admitted.iter().find(|w| w.cand_idx == 1).unwrap();
        assert_eq!(w0.price, 600.0); // 500 + 100 trip fee
        assert_eq!(w1.price, 9500.0); // 500 + 9000 trip fee (NOT overwritten by desc 0!)
    }

    #[test]
    fn handles_null_horizon_distinct_from_undefined() {
        let hour_adena = 100.0;
        let descs = vec![ArenaDescriptor {
            is_item: true,
            invalid: false,
            path_start: 0,
            path_len: 1,
            exit_or_price: 1000.0,
        }];
        let paths = vec![buy_path(1000.0, 1.0, hour_adena)];
        let path_trips = zero_trips(1);
        let keys = vec![0, 0, 0];
        // `c_undef`: horizon = Infinity, valueHours = 20, delay = 10h -> readyBenefit = 10, 0 < Inf -> admitted!
        let mut c_undef = base_cand(1, 0, 0, 1, 0);
        c_undef.value_hours = 20.0;
        c_undef.horizon_hours = f64::INFINITY;
        c_undef.has_null_horizon = false;
        c_undef.benefit_per_hour = 1.0;
        // `c_null`: horizon = null -> JS `0 < null` is `0 < 0` = false -> NotReadyInHorizon!
        let mut c_null = base_cand(2, 0, 1, 1, 1);
        c_null.value_hours = 20.0;
        c_null.horizon_hours = f64::INFINITY;
        c_null.has_null_horizon = true;
        c_null.benefit_per_hour = 1.0;
        // Also verify `ready_benefit` directly matches JS `Number(null) === 0` (delay capped at 0).
        assert_eq!(ready_benefit(20.0, 1.0, 0.0, 0.0, Some(10.0)), Some(20.0));
        assert_eq!(ready_benefit(20.0, 1.0, f64::INFINITY, 0.0, Some(10.0)), Some(10.0));
        // And `n_trip_keys > arena_paths.len()` is rejected upfront before allocating `trip_key_to_local`.
        assert!(admit_gear(
            &descs,
            &paths,
            &[],
            &path_trips,
            2,
            &[c_undef],
            &keys[..1],
            &[],
            &[],
            &[],
            AdmitParams {
                hour_adena,
                wallet: 0.0,
                refill_reserve: 0.0,
                has_stock_for: false,
                luxury: false,
                gear_roots_limit: 4,
                gear_rounds_limit: 4,
                max_nodes: 40,
            },
        )
        .is_err());

        let outcome = admit_gear(
            &descs,
            &paths,
            &[],
            &path_trips,
            0,
            &[c_undef, c_null],
            &keys[..2],
            &[],
            &[],
            &[],
            AdmitParams {
                hour_adena,
                wallet: 0.0,
                refill_reserve: 0.0,
                has_stock_for: false,
                luxury: false,
                gear_roots_limit: 4,
                gear_rounds_limit: 4,
                max_nodes: 40,
            },
        )
        .expect("ok");
        assert_eq!(outcome.admitted.len(), 1);
        assert_eq!(outcome.admitted[0].cand_idx, 0);
        assert_eq!(outcome.admitted[0].value_hours, 10.0);
        assert_eq!(outcome.pending, vec![(1, PendingReason::NotReadyInHorizon)]);
    }

    #[test]
    fn zero_hour_adena_progression_priority_keeps_effort_finite_for_affordable_candidates() {
        let descs = vec![
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 0,
                path_len: 1,
                exit_or_price: 100.0,
            },
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 1,
                path_len: 1,
                exit_or_price: 100.0,
            },
            ArenaDescriptor {
                is_item: true,
                invalid: false,
                path_start: 2,
                path_len: 1,
                exit_or_price: 900.0,
            },
        ];
        // Under `hour_adena == 0.0`, `adena_to_hours` is `INFINITY`. Affordable
        // candidates have `shortfall == 0.0`; previously `0.0 * INFINITY == NaN`
        // poisoned `effort` and broke value/effort ordering in `before()`.
        let paths = vec![
            buy_path(100.0, 1.0, 100.0),
            buy_path(100.0, 1.0, 100.0),
            buy_path(900.0, 1.0, 100.0),
        ];
        let path_trips = zero_trips(paths.len());
        let mut c0 = base_cand(1, 0, 0, 1, 0);
        c0.value_hours = 5.0;
        c0.progression_priority = 1.0;
        let mut c1 = base_cand(2, 1, 1, 1, 1);
        c1.value_hours = 20.0;
        c1.progression_priority = 1.0;
        let mut c_unaffordable = base_cand(3, 2, 2, 1, 2);
        c_unaffordable.value_hours = 50.0;
        c_unaffordable.progression_priority = 1.0;
        let keys = vec![0i32, 1i32, 2i32];
        let outcome = admit_gear(
            &descs,
            &paths,
            &[],
            &path_trips,
            0,
            &[c0, c1, c_unaffordable],
            &keys,
            &[],
            &[],
            &[],
            AdmitParams {
                hour_adena: 0.0,
                wallet: 500.0,
                refill_reserve: 0.0,
                has_stock_for: false,
                luxury: false,
                gear_roots_limit: 4,
                gear_rounds_limit: 4,
                max_nodes: 40,
            },
        )
        .expect("ok");
        assert_eq!(outcome.admitted.len(), 3);
        assert!(outcome.admitted[0].effort.is_finite());
        assert!(outcome.admitted[1].effort.is_finite());
        assert_eq!(
            outcome.admitted[0].cand_idx, 1,
            "higher value funded candidate must rank first when effort is finite"
        );
        assert_eq!(outcome.admitted[1].cand_idx, 0);
        assert_eq!(outcome.admitted[2].cand_idx, 2);
        assert!(
            outcome.admitted[2].price > 500.0 && outcome.admitted[2].effort == f64::INFINITY,
            "unaffordable candidate must keep infinite effort when hour_adena == 0.0"
        );
    }

    #[test]
    fn shortfall_guards_propagate_nan_and_zero_negative_shortfalls() {
        assert_eq!(funding_delay(100.0, 200.0, 0.0), Some(0.0));
        assert_eq!(funding_delay(100.0, 100.0, f64::INFINITY), Some(0.0));
        assert_eq!(funding_delay(f64::INFINITY, f64::INFINITY, 100.0), None);
        assert_eq!(funding_delay(200.0, 100.0, 50.0), Some(2.0));

        let nodes = vec![WishNode {
            is_item: true,
            exit_or_price: 100.0,
            path_start: 0,
            path_len: 1,
        }];
        let paths = vec![buy_path(100.0, 1.0, 100.0)];
        let mut graph = CompiledWishGraph::new(nodes, paths, vec![], vec![], 0.0, 500.0, 0.0)
            .expect("valid graph");
        let base_tree = graph
            .solve_stockless(0, false, false)
            .expect("ok")
            .expect("tree");
        let root_id = base_tree.root_plan_id.expect("root");
        let mut cand = base_cand(1, 0, 0, 1, 0);
        cand.value_hours = 10.0;
        cand.progression_priority = 1.0;

        // 0.0 * INFINITY == 0.0 (boundary price == spendable).
        let mut exact_tree = base_tree.clone();
        exact_tree.records[root_id].price = 500.0;
        let mut st_exact = CandState::default();
        finish_wish_eval(
            &cand,
            &graph,
            Some(&exact_tree),
            false,
            0,
            0.0,
            f64::INFINITY,
            500.0,
            &mut st_exact,
        );
        assert_eq!(st_exact.effort, 1.0);

        // Negative shortfall (price < spendable) produces 0.0 wait hours even with INFINITY rate.
        let mut surplus_tree = base_tree.clone();
        surplus_tree.records[root_id].price = 100.0;
        let mut st_surplus = CandState::default();
        finish_wish_eval(
            &cand,
            &graph,
            Some(&surplus_tree),
            false,
            0,
            0.0,
            f64::INFINITY,
            500.0,
            &mut st_surplus,
        );
        assert_eq!(st_surplus.effort, 1.0);

        // NaN shortfall (e.g. NaN price or Inf - Inf) must propagate NaN into effort.
        let mut nan_tree = base_tree;
        nan_tree.records[root_id].price = f64::NAN;
        let mut st_nan = CandState::default();
        finish_wish_eval(
            &cand,
            &graph,
            Some(&nan_tree),
            false,
            0,
            0.0,
            f64::INFINITY,
            500.0,
            &mut st_nan,
        );
        assert!(st_nan.effort.is_nan());
    }
}
