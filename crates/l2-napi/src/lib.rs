#![forbid(unsafe_code)]
//! Thin, stateless, `worker_threads`-safe Node-API adapter for L2Solo Rust kernels.
//! Zero global mutable state: every `NativeWishGraph` instance owns its graph, memo,
//! and optional pending overflow `SolvedTree`.
//! Uses flat `Int32Array` + `Float64Array` scratch buffers (zero `napi_set_named_property`
//! FFI calls per solve) with strict boundary validation so invalid FFI inputs return `Err`
//! instead of ever panicking across the Node-API boundary.

use l2_geodata_core::{
    CastleBarriers, CastleDoorPlane, CellSlot, DynamicBarriers, FindPathOptions, FindPathOutcome,
    GeodataWorld, LosOutcome, NearbyPostsOutcome, ObstacleShape, RegionData, StepFindPathOutcome,
    WalkStraightOutcome, MAX_ASTAR_NODES_CAP, MAX_CASTLES, MAX_DOORS_PER_CASTLE, MAX_GOE_DOORS,
    MAX_OBSTACLES_PER_REGION, MAX_POLYGON_POINTS, MAX_REGION_BYTES,
};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock, RwLock, Weak};
use l2_matchup_core::{
    skill_selector::{
        calc_mana_price_rate, calc_policy_adjustment, select_turn_ephemeral,
        CompiledCombatSkillSet, MAX_COMBAT_SKILLS,
    },
    AttackChannel, AttackerProfile, BotAttackSkill, CombatView, CompiledProfileSet, MobDamageSkill,
    NpcCatalog, NpcRecord, PetOverride, PetSustain, SoloSurvivalOut, SpotCatalog, SpotRecord,
    VitalsOverride, MAX_PROFILES_PER_SET, MAX_SKILLS_PER_NPC, MAX_SKILLS_PER_PROFILE, NUM_BONUSES,
    NUM_VULNS,
};
use l2_planner_core::{
    spot_habit_roll, BestSourceQuery, GroundBotState, NpcRewardRecord, PlannerCatalog,
    RaidEstimateOpt, RatesConfig, RewardGroup, RewardItem, SourceRecord, SpeciesLink, SpotMeta,
    WishFilterQuery, MAX_ITEMS_PER_GROUP, MAX_LEVEL_COUNTS_PER_SPOT, MAX_REWARD_GROUPS_PER_NPC,
    MAX_SOURCES_PER_ITEM, MAX_SPECIES_PER_SPOT,
};
use l2_stat_core::{
    ClassVitals, ConditionalBlock, EffectBlockSlice, GearSituation, NumbersPassInput, PassiveSpec,
    RuleGuard, SituationalBlockSlice, StatCatalog, StatDelta, COMBAT_STATS_LEN,
    FORMULA_POWER_OUT_LEN, FORMULA_POWER_TERMS_LEN, MAX_DELTAS_PER_BLOCK, MAX_DYNAMIC_STATS,
    MAX_EFFECT_BLOCKS_PER_CALL, MAX_PASSIVES_PER_CALL, MAX_SITUATIONAL_BLOCKS_PER_CALL,
    NUMBERS_PASS_OUT_LEN, REST_DECISION_OUT_LEN,
};
use l2_wish_core::{
    admit_gear, AdmitCandidate, AdmitParams, ArenaDescriptor, CompiledWishGraph, PathKind,
    SolveError, SolvedTree, TripRow, WishNode, WishPath, WishReq, MAX_ARENA_CANDIDATES,
    MAX_ARENA_DESCRIPTORS, MAX_NODES, MAX_SAFE_INT, MAX_TRIPS, MISSING_NODE,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

mod world_data;
pub use world_data::{
    clear_shared_world_data, try_attach_shared_world_data, NativeWorldData, WorldCharacterTables,
    WorldColdTables,
};
pub mod bot_ai;
pub mod bot_ai_planning;
pub mod bot_economy;
pub mod bot_policy;
pub mod bot_population;
pub mod cold_world;
pub mod cold_resolver;
pub mod cold_fight;
pub mod bot_travel;
pub mod clan;
pub mod population_state;
pub mod bot_ops;
pub mod bot_party;
pub mod persist_wal;
pub mod c4_protocol;
pub mod c4_protocol_ext;
pub mod game_requests;
pub mod net_tokio;
pub mod items;
pub mod quest;
pub mod siege;
pub mod skills;
pub mod trade;

fn map_solve_err(err: SolveError) -> Error {
    match err {
        SolveError::Cyclic => Error::new(Status::InvalidArg, "cyclic_wish_network"),
        SolveError::MissingRequirement => Error::new(Status::InvalidArg, "missing_wish_requirement"),
        SolveError::InvalidInput(msg) => Error::new(Status::InvalidArg, msg),
    }
}

fn validate_nonneg_i32(v: i32, name: &str) -> Result<usize> {
    if v < 0 {
        return Err(Error::from_reason(format!("{name} must be non-negative")));
    }
    Ok(v as usize)
}

fn validate_safe_u64(v: f64, name: &str) -> Result<u64> {
    if !v.is_finite() || v < 0.0 || v > MAX_SAFE_INT as f64 || v.fract() != 0.0 {
        return Err(Error::from_reason(format!("{name} must be a safe non-negative integer")));
    }
    Ok(v as u64)
}

fn required_buffer_sizes(tree: &SolvedTree) -> (usize, usize) {
    let mut need_i32 = 4 + tree.plan_updates.len() * 2;
    let mut need_f64 = tree.used_out.len();
    for r in &tree.records {
        need_i32 += 10 + r.reqs.len() * 2 + r.trip_entries.len();
        need_f64 += 13 + r.reqs.len();
    }
    (need_i32, need_f64)
}

/// Packs a `SolvedTree` into caller-provided flat `Int32Array` + `Float64Array` scratch buffers.
/// Returns `1` on success. If either output buffer is too small, writes `(need_i32, need_f64)`
/// into `out_i32[0..2]` (when `out_i32.len() >= 2`) and returns `-1`.
fn pack_tree(tree: &SolvedTree, out_i32: &mut [i32], out_f64: &mut [f64]) -> i32 {
    let (need_i32, need_f64) = required_buffer_sizes(tree);
    if need_i32 > out_i32.len() || need_f64 > out_f64.len() {
        if out_i32.len() >= 2 {
            out_i32[0] = need_i32.min(i32::MAX as usize) as i32;
            out_i32[1] = need_f64.min(i32::MAX as usize) as i32;
        }
        return -1;
    }

    let n_recs = tree.records.len();
    let n_updates = tree.plan_updates.len();
    let n_used = tree.used_out.len();

    out_i32[0] = tree.root_plan_id.map(|id| id as i32).unwrap_or(-1);
    out_i32[1] = n_recs as i32;
    out_i32[2] = n_updates as i32;
    out_i32[3] = n_used as i32;

    let mut ip: usize = 4;
    let mut fp: usize = 0;

    for r in &tree.records {
        let mut flags: i32 = 0;
        if r.is_owned_only {
            flags |= 1;
        }
        if r.executable {
            flags |= 2;
        }
        if r.supported {
            flags |= 4;
        }
        if r.resolved {
            flags |= 8;
        }
        if r.until_success {
            flags |= 16;
        }
        if r.awaiting_incoming {
            flags |= 32;
        }
        if r.override_available_units {
            flags |= 64;
        }
        if r.has_null_execution {
            flags |= 128;
        }

        out_i32[ip] = r.node_idx as i32;
        out_i32[ip + 1] = if r.orig_path_index == u32::MAX {
            -1
        } else {
            r.orig_path_index as i32
        };
        out_i32[ip + 2] = flags;
        out_i32[ip + 3] = r.height as i32;
        out_i32[ip + 4] = r.reqs.len() as i32;
        out_i32[ip + 5] = r.trip_entries.len() as i32;
        out_i32[ip + 6] = r.execution_plan_id.map(|id| id as i32).unwrap_or(-1);
        out_i32[ip + 7] = r.intention_plan_id.map(|id| id as i32).unwrap_or(-1);
        out_i32[ip + 8] = r.quoted as i32;
        out_i32[ip + 9] = 0;
        ip += 10;

        out_f64[fp] = r.branches as f64;
        out_f64[fp + 1] = r.success_probability;
        out_f64[fp + 2] = r.attempt_probability;
        out_f64[fp + 3] = r.requested_amount;
        out_f64[fp + 4] = r.missing_amount;
        out_f64[fp + 5] = r.batches;
        out_f64[fp + 6] = r.base_price;
        out_f64[fp + 7] = r.base_effort;
        out_f64[fp + 8] = r.base_hours;
        out_f64[fp + 9] = r.price;
        out_f64[fp + 10] = r.effort;
        out_f64[fp + 11] = r.hours;
        out_f64[fp + 12] = r.available_units;
        fp += 13;

        for q in &r.reqs {
            out_i32[ip] = q.orig_req_index as i32;
            out_i32[ip + 1] = q.child_plan_id as i32;
            ip += 2;
            out_f64[fp] = q.amount;
            fp += 1;
        }
        for &ti in &r.trip_entries {
            out_i32[ip] = ti as i32;
            ip += 1;
        }
    }

    for &(node_idx, pid_opt) in &tree.plan_updates {
        out_i32[ip] = node_idx as i32;
        out_i32[ip + 1] = pid_opt.map(|id| id as i32).unwrap_or(-1);
        ip += 2;
    }

    for &u in &tree.used_out {
        out_f64[fp] = u as f64;
        fp += 1;
    }

    1
}

/// Compiled WishNetwork graph compiled once per `createSolver()` and reused across
/// all stockless `rootWish()` and allocated `allocate()` calls.
#[napi]
pub struct NativeWishGraph {
    inner: CompiledWishGraph,
    /// Caches a solved tree if the caller's scratch buffers were too small on the first pack,
    /// so `drain_pending_buf` delivers it (including all `plan_updates`) without re-solving.
    pending: Option<SolvedTree>,
}

#[napi]
impl NativeWishGraph {
    #[napi(constructor)]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        n_nodes_u32: u32,
        n_paths_u32: u32,
        n_reqs_u32: u32,
        n_trips_u32: u32,
        node_i32: Int32Array,
        node_f64: Float64Array,
        path_i32: Int32Array,
        path_f64: Float64Array,
        req_i32: Int32Array,
        req_f64: Float64Array,
        trip_f64: Float64Array,
        hour_adena: f64,
        wallet: f64,
        refill_reserve: f64,
    ) -> Result<Self> {
        let n_nodes = n_nodes_u32 as usize;
        let n_paths = n_paths_u32 as usize;
        let n_reqs = n_reqs_u32 as usize;
        let n_trips = n_trips_u32 as usize;

        if n_nodes > MAX_NODES {
            return Err(Error::from_reason("n_nodes exceeds MAX_NODES"));
        }
        if n_trips > MAX_TRIPS {
            return Err(Error::from_reason("n_trips exceeds MAX_TRIPS"));
        }
        if node_i32.len() < n_nodes.saturating_mul(3) || node_f64.len() < n_nodes {
            return Err(Error::from_reason("node buffer too small"));
        }
        if path_i32.len() < n_paths.saturating_mul(8)
            || path_f64.len() < n_paths.saturating_mul(13)
        {
            return Err(Error::from_reason("path buffer too small"));
        }
        if req_i32.len() < n_reqs.saturating_mul(3) || req_f64.len() < n_reqs.saturating_mul(2) {
            return Err(Error::from_reason("req buffer too small"));
        }
        if trip_f64.len() < n_trips.saturating_mul(2) {
            return Err(Error::from_reason("trip buffer too small"));
        }

        let mut nodes = Vec::with_capacity(n_nodes);
        for i in 0..n_nodes {
            let b = i * 3;
            let path_start = validate_nonneg_i32(node_i32[b + 1], "path_start")?;
            let path_len = validate_nonneg_i32(node_i32[b + 2], "path_len")?;
            if path_start.checked_add(path_len).is_none_or(|e| e > n_paths) {
                return Err(Error::from_reason("node path range out of bounds"));
            }
            nodes.push(WishNode {
                is_item: node_i32[b] != 0,
                path_start,
                path_len,
                exit_or_price: node_f64[i],
            });
        }

        let mut paths = Vec::with_capacity(n_paths);
        for i in 0..n_paths {
            let bi = i * 8;
            let bf = i * 13;
            let flags = path_i32[bi + 1];
            let trip_index = path_i32[bi + 2];
            if trip_index < -1 || (trip_index >= 0 && (trip_index as usize) >= n_trips) {
                return Err(Error::from_reason("trip_index out of bounds"));
            }
            let s_start = validate_nonneg_i32(path_i32[bi + 3], "stockless_req_start")?;
            let s_len = validate_nonneg_i32(path_i32[bi + 4], "stockless_req_len")?;
            if s_start.checked_add(s_len).is_none_or(|e| e > n_reqs) {
                return Err(Error::from_reason("stockless req range out of bounds"));
            }
            let a_start = validate_nonneg_i32(path_i32[bi + 5], "alloc_req_start")?;
            let a_len = validate_nonneg_i32(path_i32[bi + 6], "alloc_req_len")?;
            if a_start.checked_add(a_len).is_none_or(|e| e > n_reqs) {
                return Err(Error::from_reason("alloc req range out of bounds"));
            }
            let orig = path_i32[bi + 7];
            let per_cmd_f = path_f64[bf + 8];
            let per_command = if per_cmd_f.is_finite()
                && per_cmd_f >= 1.0
                && per_cmd_f <= MAX_SAFE_INT as f64
                && per_cmd_f.fract() == 0.0
            {
                per_cmd_f as u64
            } else {
                1
            };
            paths.push(WishPath {
                kind: PathKind::from_u8(path_i32[bi] as u8),
                available: (flags & 1) != 0,
                raw_available: (flags & 64) != 0,
                executable: (flags & 2) != 0,
                supported: (flags & 4) != 0,
                quoted: (flags & 8) != 0,
                repeatable: (flags & 16) != 0,
                has_valuation: (flags & 32) != 0,
                trip_index,
                stockless_req_start: s_start,
                stockless_req_len: s_len,
                alloc_req_start: a_start,
                alloc_req_len: a_len,
                orig_path_index: if orig < 0 { u32::MAX } else { orig as u32 },
                val_price: path_f64[bf],
                val_effort: path_f64[bf + 1],
                val_hours: path_f64[bf + 2],
                unit_price: path_f64[bf + 3],
                unit_hours: path_f64[bf + 4],
                stockless_unit_effort: path_f64[bf + 5],
                alloc_unit_effort: path_f64[bf + 6],
                product_count: path_f64[bf + 7],
                per_command,
                available_units: path_f64[bf + 9],
                batch_limit: path_f64[bf + 10],
                acquisition_order: path_f64[bf + 11],
                success_probability: path_f64[bf + 12],
            });
        }

        let mut reqs = Vec::with_capacity(n_reqs);
        for i in 0..n_reqs {
            let bi = i * 3;
            let bf = i * 2;
            let child = req_i32[bi];
            let child_node = if child < 0 {
                MISSING_NODE
            } else {
                let c = child as usize;
                if c >= n_nodes {
                    return Err(Error::from_reason("req child_node out of bounds"));
                }
                c
            };
            let orig_index = validate_nonneg_i32(req_i32[bi + 2], "orig_index")? as u32;
            reqs.push(WishReq {
                child_node,
                once: req_i32[bi + 1] != 0,
                orig_index,
                amount: req_f64[bf],
                free_units: req_f64[bf + 1],
            });
        }

        let mut trips = Vec::with_capacity(n_trips);
        for i in 0..n_trips {
            trips.push(TripRow {
                fees: trip_f64[i * 2],
                hours: trip_f64[i * 2 + 1],
            });
        }

        let inner = CompiledWishGraph::new(
            nodes,
            paths,
            reqs,
            trips,
            hour_adena,
            wallet,
            refill_reserve,
        )
        .map_err(Error::from_reason)?;

        Ok(Self {
            inner,
            pending: None,
        })
    }

    #[napi]
    pub fn solve_stockless_buf(
        &mut self,
        root_idx: u32,
        planning: bool,
        completion_first: bool,
        mut out_i32: Int32Array,
        mut out_f64: Float64Array,
    ) -> Result<i32> {
        self.pending = None;
        match self
            .inner
            .solve_stockless(root_idx as usize, planning, completion_first)
        {
            Ok(Some(tree)) => {
                let status = pack_tree(&tree, &mut out_i32, &mut out_f64);
                if status == -1 {
                    self.pending = Some(tree);
                }
                Ok(status)
            }
            Ok(None) => Ok(0),
            Err(e) => Err(map_solve_err(e)),
        }
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn solve_allocated_buf(
        &mut self,
        root_idx: u32,
        requested: f64,
        planning: bool,
        completion_first: bool,
        n_nodes_u32: u32,
        stock_owned: Float64Array,
        stock_incoming: Float64Array,
        initial_used: Float64Array,
        mut out_i32: Int32Array,
        mut out_f64: Float64Array,
    ) -> Result<i32> {
        self.pending = None;
        let req_u64 = validate_safe_u64(requested, "requested")?;
        let n = n_nodes_u32 as usize;
        if n > MAX_NODES || n != self.inner.nodes.len() {
            return Err(Error::from_reason("n_nodes mismatch"));
        }
        if stock_owned.len() < n || stock_incoming.len() < n || initial_used.len() < n {
            return Err(Error::from_reason("stock buffer too small"));
        }
        let mut owned = [0u64; MAX_NODES];
        let mut incoming = [0u64; MAX_NODES];
        let mut used = [0u64; MAX_NODES];
        for i in 0..n {
            owned[i] = validate_safe_u64(stock_owned[i], "stock_owned")?;
            incoming[i] = validate_safe_u64(stock_incoming[i], "stock_incoming")?;
            used[i] = validate_safe_u64(initial_used[i], "initial_used")?;
        }
        match self.inner.solve_allocated(
            root_idx as usize,
            req_u64,
            planning,
            completion_first,
            &owned[..n],
            &incoming[..n],
            &used[..n],
        ) {
            Ok(Some(tree)) => {
                let status = pack_tree(&tree, &mut out_i32, &mut out_f64);
                if status == -1 {
                    self.pending = Some(tree);
                }
                Ok(status)
            }
            Ok(None) => Ok(0),
            Err(e) => Err(map_solve_err(e)),
        }
    }

    #[napi]
    pub fn drain_pending_buf(
        &mut self,
        mut out_i32: Int32Array,
        mut out_f64: Float64Array,
    ) -> Result<i32> {
        let Some(tree) = self.pending.take() else {
            return Ok(0);
        };
        let status = pack_tree(&tree, &mut out_i32, &mut out_f64);
        if status == -1 {
            self.pending = Some(tree);
        }
        Ok(status)
    }
}

/// Coarse-grained batch gear-admission solver for `WishProviders.admitGear`.
/// Decodes shared item descriptors once and executes all admission rounds + shared-stock
/// re-allocation inside pure-safe Rust (`l2-wish-core`), returning compact scalar witnesses.
#[napi]
#[allow(clippy::too_many_arguments)]
pub fn wish_admit_gear(
    counts: Int32Array,
    params_f64: Float64Array,
    desc_i32: Int32Array,
    desc_f64: Float64Array,
    path_i32: Int32Array,
    path_f64: Float64Array,
    req_i32: Int32Array,
    req_f64: Float64Array,
    cand_i32: Int32Array,
    cand_f64: Float64Array,
    cand_keys_i32: Int32Array,
    cand_stock_i32: Int32Array,
    cand_stock_owned_f64: Float64Array,
    cand_stock_incoming_f64: Float64Array,
    mut out_i32: Int32Array,
    mut out_f64: Float64Array,
) -> Result<i32> {
    if counts.len() < 11 || params_f64.len() < 3 {
        return Err(Error::from_reason("wish_admit_gear header buffer too small"));
    }
    let n_descs = validate_nonneg_i32(counts[0], "n_descs")?;
    let n_paths = validate_nonneg_i32(counts[1], "n_paths")?;
    let n_reqs = validate_nonneg_i32(counts[2], "n_reqs")?;
    let n_trip_keys = validate_nonneg_i32(counts[3], "n_trip_keys")?;
    let n_cands = validate_nonneg_i32(counts[4], "n_cands")?;
    let n_cand_keys = validate_nonneg_i32(counts[5], "n_cand_keys")?;
    let n_cand_stock = validate_nonneg_i32(counts[6], "n_cand_stock")?;
    let mode_flags = counts[7];
    let gear_roots_limit = validate_nonneg_i32(counts[8], "gear_roots_limit")?;
    let gear_rounds_limit = validate_nonneg_i32(counts[9], "gear_rounds_limit")?;
    let max_nodes = validate_nonneg_i32(counts[10], "max_nodes")?;

    if n_descs > MAX_ARENA_DESCRIPTORS {
        return Err(Error::from_reason("n_descs exceeds MAX_ARENA_DESCRIPTORS"));
    }
    if n_cands > MAX_ARENA_CANDIDATES {
        return Err(Error::from_reason("n_cands exceeds MAX_ARENA_CANDIDATES"));
    }
    if n_trip_keys > n_paths {
        return Err(Error::from_reason("n_trip_keys exceeds n_paths"));
    }
    if desc_i32.len() < n_descs.saturating_mul(3) || desc_f64.len() < n_descs {
        return Err(Error::from_reason("desc buffer too small"));
    }
    if path_i32.len() < n_paths.saturating_mul(8) || path_f64.len() < n_paths.saturating_mul(15) {
        return Err(Error::from_reason("path buffer too small"));
    }
    if req_i32.len() < n_reqs.saturating_mul(3) || req_f64.len() < n_reqs.saturating_mul(2) {
        return Err(Error::from_reason("req buffer too small"));
    }
    if cand_i32.len() < n_cands.saturating_mul(9) || cand_f64.len() < n_cands.saturating_mul(7) {
        return Err(Error::from_reason("cand buffer too small"));
    }
    if cand_keys_i32.len() < n_cand_keys {
        return Err(Error::from_reason("cand_keys buffer too small"));
    }
    if cand_stock_i32.len() < n_cand_stock
        || cand_stock_owned_f64.len() < n_cand_stock
        || cand_stock_incoming_f64.len() < n_cand_stock
    {
        return Err(Error::from_reason("cand_stock buffer too small"));
    }
    if out_i32.len() < 5 {
        return Err(Error::from_reason("out_i32 buffer too small"));
    }

    let mut descs = Vec::with_capacity(n_descs);
    for i in 0..n_descs {
        let b = i * 3;
        let d_flags = desc_i32[b];
        let path_start = validate_nonneg_i32(desc_i32[b + 1], "desc.path_start")?;
        let path_len = validate_nonneg_i32(desc_i32[b + 2], "desc.path_len")?;
        if path_start.checked_add(path_len).is_none_or(|e| e > n_paths) {
            return Err(Error::from_reason("desc path range out of bounds"));
        }
        descs.push(ArenaDescriptor {
            is_item: (d_flags & 1) != 0,
            invalid: (d_flags & 2) != 0,
            path_start,
            path_len,
            exit_or_price: desc_f64[i],
        });
    }

    let mut paths = Vec::with_capacity(n_paths);
    let mut path_trip_rows = Vec::with_capacity(n_paths);
    for i in 0..n_paths {
        let bi = i * 8;
        let bf = i * 15;
        let flags = path_i32[bi + 1];
        let trip_index = path_i32[bi + 2];
        if trip_index < -1 || (trip_index >= 0 && (trip_index as usize) >= n_trip_keys) {
            return Err(Error::from_reason("trip_index out of bounds"));
        }
        let s_start = validate_nonneg_i32(path_i32[bi + 3], "stockless_req_start")?;
        let s_len = validate_nonneg_i32(path_i32[bi + 4], "stockless_req_len")?;
        if s_start.checked_add(s_len).is_none_or(|e| e > n_reqs) {
            return Err(Error::from_reason("stockless req range out of bounds"));
        }
        let a_start = validate_nonneg_i32(path_i32[bi + 5], "alloc_req_start")?;
        let a_len = validate_nonneg_i32(path_i32[bi + 6], "alloc_req_len")?;
        if a_start.checked_add(a_len).is_none_or(|e| e > n_reqs) {
            return Err(Error::from_reason("alloc req range out of bounds"));
        }
        let orig = path_i32[bi + 7];
        let per_cmd_f = path_f64[bf + 8];
        let per_command = if per_cmd_f.is_finite()
            && per_cmd_f >= 1.0
            && per_cmd_f <= MAX_SAFE_INT as f64
            && per_cmd_f.fract() == 0.0
        {
            per_cmd_f as u64
        } else {
            1
        };
        paths.push(WishPath {
            kind: PathKind::from_u8(path_i32[bi] as u8),
            available: (flags & 1) != 0,
            raw_available: (flags & 64) != 0,
            executable: (flags & 2) != 0,
            supported: (flags & 4) != 0,
            quoted: (flags & 8) != 0,
            repeatable: (flags & 16) != 0,
            has_valuation: (flags & 32) != 0,
            trip_index,
            stockless_req_start: s_start,
            stockless_req_len: s_len,
            alloc_req_start: a_start,
            alloc_req_len: a_len,
            orig_path_index: if orig < 0 { u32::MAX } else { orig as u32 },
            val_price: path_f64[bf],
            val_effort: path_f64[bf + 1],
            val_hours: path_f64[bf + 2],
            unit_price: path_f64[bf + 3],
            unit_hours: path_f64[bf + 4],
            stockless_unit_effort: path_f64[bf + 5],
            alloc_unit_effort: path_f64[bf + 6],
            product_count: path_f64[bf + 7],
            per_command,
            available_units: path_f64[bf + 9],
            batch_limit: path_f64[bf + 10],
            acquisition_order: path_f64[bf + 11],
            success_probability: path_f64[bf + 12],
        });
        path_trip_rows.push(TripRow {
            fees: path_f64[bf + 13],
            hours: path_f64[bf + 14],
        });
    }

    let mut reqs = Vec::with_capacity(n_reqs);
    for i in 0..n_reqs {
        let bi = i * 3;
        let bf = i * 2;
        let child = req_i32[bi];
        let child_node = if child < 0 {
            MISSING_NODE
        } else {
            let c = child as usize;
            if c >= n_descs {
                return Err(Error::from_reason("req child_node out of bounds"));
            }
            c
        };
        let orig_index = validate_nonneg_i32(req_i32[bi + 2], "orig_index")? as u32;
        reqs.push(WishReq {
            child_node,
            once: req_i32[bi + 1] != 0,
            orig_index,
            amount: req_f64[bf],
            free_units: req_f64[bf + 1],
        });
    }

    let mut cands = Vec::with_capacity(n_cands);
    for i in 0..n_cands {
        let bi = i * 9;
        let bf = i * 7;
        let target_raw = cand_i32[bi + 1];
        let target_desc_idx = if target_raw < 0 {
            MISSING_NODE
        } else {
            let t = target_raw as usize;
            if t >= n_descs {
                return Err(Error::from_reason("cand target_desc_idx out of bounds"));
            }
            t
        };
        let keys_start = validate_nonneg_i32(cand_i32[bi + 2], "cand.keys_start")?;
        let keys_len = validate_nonneg_i32(cand_i32[bi + 3], "cand.keys_len")?;
        if keys_start.checked_add(keys_len).is_none_or(|e| e > n_cand_keys) {
            return Err(Error::from_reason("cand keys range out of bounds"));
        }
        let key_lex_rank = validate_nonneg_i32(cand_i32[bi + 4], "cand.key_lex_rank")? as u32;
        let key_locale_rank = validate_nonneg_i32(cand_i32[bi + 5], "cand.key_locale_rank")? as u32;
        let c_flags = cand_i32[bi + 6];
        let stock_start = validate_nonneg_i32(cand_i32[bi + 7], "cand.stock_start")?;
        let stock_len = validate_nonneg_i32(cand_i32[bi + 8], "cand.stock_len")?;
        if stock_start.checked_add(stock_len).is_none_or(|e| e > n_cand_stock) {
            return Err(Error::from_reason("cand stock range out of bounds"));
        }
        cands.push(AdmitCandidate {
            family_id: cand_i32[bi],
            target_desc_idx,
            keys_start,
            keys_len,
            key_lex_rank,
            key_locale_rank,
            first_weapon_grade: (c_flags & 1) != 0,
            is_completion_key: (c_flags & 2) != 0,
            invalid_node: (c_flags & 4) != 0,
            has_node_price: (c_flags & 8) != 0,
            has_null_horizon: (c_flags & 16) != 0,
            stock_start,
            stock_len,
            node_price: cand_f64[bf],
            value_hours: cand_f64[bf + 1],
            progression_priority: cand_f64[bf + 2],
            benefit_per_hour: cand_f64[bf + 3],
            not_before_hours: cand_f64[bf + 4],
            horizon_hours: cand_f64[bf + 5],
            reserved: cand_f64[bf + 6],
        });
    }

    let mut stock_owned = Vec::with_capacity(n_cand_stock);
    let mut stock_incoming = Vec::with_capacity(n_cand_stock);
    for i in 0..n_cand_stock {
        stock_owned.push(validate_safe_u64(cand_stock_owned_f64[i], "cand_stock_owned")?);
        stock_incoming.push(validate_safe_u64(
            cand_stock_incoming_f64[i],
            "cand_stock_incoming",
        )?);
    }

    let outcome = admit_gear(
        &descs,
        &paths,
        &reqs,
        &path_trip_rows,
        n_trip_keys,
        &cands,
        &cand_keys_i32[..n_cand_keys],
        &cand_stock_i32[..n_cand_stock],
        &stock_owned,
        &stock_incoming,
        AdmitParams {
            hour_adena: params_f64[0],
            wallet: params_f64[1],
            refill_reserve: params_f64[2],
            has_stock_for: (mode_flags & 1) != 0,
            luxury: (mode_flags & 2) != 0,
            gear_roots_limit,
            gear_rounds_limit,
            max_nodes,
        },
    )
    .map_err(Error::from_reason)?;

    let need_i32 = 5 + outcome.admitted.len() * 3 + outcome.pending.len() * 2;
    let need_f64 = outcome.admitted.len() * 3;
    if out_i32.len() < need_i32 || out_f64.len() < need_f64 {
        out_i32[0] = need_i32 as i32;
        out_i32[1] = need_f64 as i32;
        return Ok(-1);
    }

    out_i32[0] = outcome.evaluations as i32;
    out_i32[1] = outcome.rounds as i32;
    out_i32[2] = outcome.gear_roots_dropped as i32;
    out_i32[3] = outcome.admitted.len() as i32;
    out_i32[4] = outcome.pending.len() as i32;

    let mut ip = 5;
    let mut fp = 0;
    for w in &outcome.admitted {
        out_i32[ip] = w.cand_idx as i32;
        out_i32[ip + 1] = w.evaluations as i32;
        out_i32[ip + 2] = (if w.supported { 1 } else { 0 }) | (if w.resolved { 2 } else { 0 });
        ip += 3;
        out_f64[fp] = w.price;
        out_f64[fp + 1] = w.effort;
        out_f64[fp + 2] = w.value_hours;
        fp += 3;
    }
    for &(cand_idx, reason) in &outcome.pending {
        out_i32[ip] = cand_idx as i32;
        out_i32[ip + 1] = reason as i32;
        ip += 2;
    }

    Ok(1)
}

const NPC_STATS_STRIDE: usize = 23;
const NPC_SKILL_I32_STRIDE: usize = 2;
const NPC_SKILL_F64_STRIDE: usize = 6;
const PROFILE_I32_STRIDE: usize = 4;
const PROFILE_F64_STRIDE: usize = 62;
const BOT_SKILL_I32_STRIDE: usize = 2;
const BOT_SKILL_F64_STRIDE: usize = 9;
const CUSTOM_CHANNEL_F64_STRIDE: usize = 6;

fn decode_vitals_override(
    flags: u32,
    owner_hp: f64,
    owner_mp: f64,
    pet_mode: u32,
    pet_hp: f64,
    pet_owner_mp: f64,
    pet_summon_cast_sec: f64,
) -> Result<VitalsOverride> {
    let pet = match pet_mode {
        0 => PetOverride::UseCompiled,
        1 => PetOverride::NoPet,
        2 => PetOverride::OverrideFirst {
            hp: pet_hp,
            owner_mp: pet_owner_mp,
            summon_cast_sec: pet_summon_cast_sec,
        },
        _ => return Err(Error::from_reason("invalid pet_mode")),
    };
    Ok(VitalsOverride {
        use_whole_bar: (flags & 1) != 0,
        check_potion_line: (flags & 2) != 0,
        deduct_potion_line: (flags & 4) != 0,
        has_owner_vitals: (flags & 8) != 0,
        owner_hp,
        owner_mp,
        pet,
    })
}

fn pack_survival_out(out: SoloSurvivalOut, out_f64: &mut Float64Array) -> i32 {
    out_f64[0] = out.survival_ratio;
    out_f64[1] = out.area_share;
    out_f64[2] = out.seconds;
    out_f64[3] = out.fight_seconds;
    1 | ((out.potion_line_fail as i32) << 1)
        | ((out.survival_ratio_null as i32) << 2)
        | ((out.eligible as i32) << 3)
        | ((out.ready as i32) << 4)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_npc_record(
    flags: u32,
    race_idx: u32,
    mob_weapon_vuln_idx: u32,
    stats_f64: &[f64],
    vuln_f64: &[f64],
    n_skills: usize,
    skill_i32: &[i32],
    skill_f64: &[f64],
) -> Result<NpcRecord> {
    if stats_f64.len() < NPC_STATS_STRIDE {
        return Err(Error::from_reason("stats_f64 buffer too small"));
    }
    if vuln_f64.len() < NUM_VULNS {
        return Err(Error::from_reason("vuln_f64 buffer too small"));
    }
    if (race_idx as usize) >= NUM_BONUSES {
        return Err(Error::from_reason("race_idx out of bounds"));
    }
    if (mob_weapon_vuln_idx as usize) > NUM_VULNS {
        return Err(Error::from_reason("mob_weapon_vuln_idx out of bounds"));
    }
    if n_skills > MAX_SKILLS_PER_NPC {
        return Err(Error::from_reason("n_skills exceeds MAX_SKILLS_PER_NPC"));
    }
    if skill_i32.len() < n_skills.saturating_mul(NPC_SKILL_I32_STRIDE)
        || skill_f64.len() < n_skills.saturating_mul(NPC_SKILL_F64_STRIDE)
    {
        return Err(Error::from_reason("npc skill buffer too small"));
    }

    let mut vuln = [1.0_f64; NUM_VULNS];
    vuln.copy_from_slice(&vuln_f64[..NUM_VULNS]);

    let mut skills = Vec::with_capacity(n_skills);
    for i in 0..n_skills {
        let bi = i * NPC_SKILL_I32_STRIDE;
        let bf = i * NPC_SKILL_F64_STRIDE;
        let sflags = skill_i32[bi];
        let vuln_idx = validate_idx_u8(skill_i32[bi + 1], NUM_VULNS, "npc_skill.vuln_idx")?;
        skills.push(MobDamageSkill {
            spell: (sflags & 1) != 0,
            blow: (sflags & 2) != 0,
            rolls_magic_level: (sflags & 4) != 0,
            vuln_idx,
            power: skill_f64[bf],
            cast_ms: skill_f64[bf + 1],
            reuse_ms: skill_f64[bf + 2],
            chance_pct: skill_f64[bf + 3],
            magic_level: skill_f64[bf + 4],
            level_depend: skill_f64[bf + 5],
        });
    }

    Ok(NpcRecord {
        huntable: true,
        level: stats_f64[0],
        max_hp: stats_f64[1],
        p_atk: stats_f64[2],
        m_atk: stats_f64[3],
        p_def: stats_f64[4],
        base_p_def: stats_f64[5],
        m_def: stats_f64[6],
        base_m_def: stats_f64[7],
        eff_base_p_def: stats_f64[8],
        eff_base_m_def: stats_f64[9],
        p_def_ratio: stats_f64[10],
        m_def_ratio: stats_f64[11],
        accur: stats_f64[12],
        evasion: stats_f64[13],
        crit_rate: stats_f64[14],
        m_crit_rate: stats_f64[15],
        dex: stats_f64[16],
        shield_p_def: stats_f64[17],
        shield_rate: stats_f64[18],
        atk_radius: stats_f64[19],
        run_spd: stats_f64[20],
        melee_ms: stats_f64[21],
        melee_only: (flags & l2_world_data::NPC_FLAG_MELEE_ONLY) != 0,
        is_bow: (flags & l2_world_data::NPC_FLAG_IS_BOW) != 0,
        undead: (flags & l2_world_data::NPC_FLAG_UNDEAD) != 0,
        race_idx: race_idx as u8,
        mob_weapon_vuln_idx: mob_weapon_vuln_idx as u8,
        vuln,
        max_vuln: stats_f64[22],
        skills,
    })
}

fn validate_idx_u8(v: i32, max: usize, name: &str) -> Result<u8> {
    if v < 0 || (v as usize) > max {
        return Err(Error::from_reason(format!("{name} out of bounds")));
    }
    Ok(v as u8)
}

fn read_combat_view(buf: &[f64], off: usize) -> CombatView {
    CombatView {
        p_atk: buf[off],
        p_atk_rnd: buf[off + 1],
        m_atk: buf[off + 2],
        crit_rate: buf[off + 3],
        crit_damage_mul: buf[off + 4],
        crit_damage_add: buf[off + 5],
        m_crit_rate: buf[off + 6],
        p_def: buf[off + 7],
        m_def: buf[off + 8],
        shield_p_def: buf[off + 9],
        shield_rate: buf[off + 10],
        dex: buf[off + 11],
    }
}

/// Per-worker static C4 NPC template catalog owned in Rust.
#[napi]
pub struct NativeNpcCatalog {
    inner: NpcCatalog,
}

#[napi]
impl NativeNpcCatalog {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: NpcCatalog::new(),
        }
    }

    /// Zero-copy `NativeNpcCatalog` backed directly by a shared `Arc<StaticWorldData>`.
    #[napi(factory)]
    pub fn from_world_data(world: &NativeWorldData) -> Self {
        Self {
            inner: NpcCatalog::from_world(world.arc()),
        }
    }

    #[napi]
    pub fn len(&self) -> u32 {
        self.inner.len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn register_unhuntable(&mut self, self_id: u32) {
        self.inner.register(self_id, NpcRecord::unhuntable());
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn register_npc(
        &mut self,
        self_id: u32,
        flags: u32,
        race_idx: u32,
        mob_weapon_vuln_idx: u32,
        stats_f64: Float64Array,
        vuln_f64: Float64Array,
        n_skills_u32: u32,
        skill_i32: Int32Array,
        skill_f64: Float64Array,
    ) -> Result<()> {
        let record = build_npc_record(
            flags,
            race_idx,
            mob_weapon_vuln_idx,
            &stats_f64,
            &vuln_f64,
            n_skills_u32 as usize,
            &skill_i32,
            &skill_f64,
        )?;
        self.inner.register(self_id, record);
        Ok(())
    }
}

/// Compiled immutable bot profile array with internal verdict & upper-bound caches.
#[napi]
pub struct NativeMatchupProfileSet {
    inner: CompiledProfileSet,
}

#[napi]
impl NativeMatchupProfileSet {
    #[napi(constructor)]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        n_profiles_u32: u32,
        pair_owner: i32,
        pair_pet: i32,
        prof_i32: Int32Array,
        prof_f64: Float64Array,
        n_skills_u32: u32,
        skill_i32: Int32Array,
        skill_f64: Float64Array,
    ) -> Result<Self> {
        let n_profiles = n_profiles_u32 as usize;
        let n_skills = n_skills_u32 as usize;
        if n_profiles > MAX_PROFILES_PER_SET {
            return Err(Error::from_reason("n_profiles exceeds MAX_PROFILES_PER_SET"));
        }
        if prof_i32.len() < n_profiles.saturating_mul(PROFILE_I32_STRIDE)
            || prof_f64.len() < n_profiles.saturating_mul(PROFILE_F64_STRIDE)
        {
            return Err(Error::from_reason("profile buffer too small"));
        }
        if skill_i32.len() < n_skills.saturating_mul(BOT_SKILL_I32_STRIDE)
            || skill_f64.len() < n_skills.saturating_mul(BOT_SKILL_F64_STRIDE)
        {
            return Err(Error::from_reason("bot skill buffer too small"));
        }

        let pair = if pair_owner == -1 && pair_pet == -1 {
            None
        } else if pair_owner >= 0 && pair_pet >= 0 {
            let o = pair_owner as usize;
            let p = pair_pet as usize;
            if o >= n_profiles || p >= n_profiles || o == p {
                return Err(Error::from_reason("invalid solo pair indices"));
            }
            Some((o, p))
        } else {
            return Err(Error::from_reason("inconsistent solo pair indices"));
        };

        let mut profiles = Vec::with_capacity(n_profiles);
        for i in 0..n_profiles {
            let bi = i * PROFILE_I32_STRIDE;
            let bf = i * PROFILE_F64_STRIDE;
            let pflags = prof_i32[bi];
            let weapon_vuln_idx =
                validate_idx_u8(prof_i32[bi + 1], NUM_VULNS, "profile.weapon_vuln_idx")?;
            let sk_start = validate_nonneg_i32(prof_i32[bi + 2], "skill_start")?;
            let sk_len = validate_nonneg_i32(prof_i32[bi + 3], "skill_len")?;
            if sk_len > MAX_SKILLS_PER_PROFILE {
                return Err(Error::from_reason("skill_len exceeds MAX_SKILLS_PER_PROFILE"));
            }
            if sk_start.checked_add(sk_len).is_none_or(|e| e > n_skills) {
                return Err(Error::from_reason("profile skill range out of bounds"));
            }

            let mut skills = Vec::with_capacity(sk_len);
            for s in 0..sk_len {
                let s_idx = sk_start + s;
                let sbi = s_idx * BOT_SKILL_I32_STRIDE;
                let sbf = s_idx * BOT_SKILL_F64_STRIDE;
                let sflags = skill_i32[sbi];
                let vuln_idx =
                    validate_idx_u8(skill_i32[sbi + 1], NUM_VULNS, "bot_skill.vuln_idx")?;
                skills.push(BotAttackSkill {
                    magic: (sflags & 1) != 0,
                    blow: (sflags & 2) != 0,
                    area: (sflags & 4) != 0,
                    undead_only: (sflags & 8) != 0,
                    soulshot: (sflags & 16) != 0,
                    spiritshot: (sflags & 32) != 0,
                    blessed_spiritshot: (sflags & 64) != 0,
                    rolls_magic_level: (sflags & 128) != 0,
                    vuln_idx,
                    power: skill_f64[sbf],
                    skill_crit_rate: skill_f64[sbf + 1],
                    blow_land_chance: skill_f64[sbf + 2],
                    magic_level: skill_f64[sbf + 3],
                    level_depend: skill_f64[sbf + 4],
                    delay_ms: skill_f64[sbf + 5],
                    reuse_sec: skill_f64[sbf + 6],
                    mp_cost: skill_f64[sbf + 7],
                    solo_score: skill_f64[sbf + 8],
                });
            }

            let pet_sustain = if (pflags & 256) != 0 {
                Some(PetSustain {
                    amount: prof_f64[bf + 36],
                    mp: prof_f64[bf + 37],
                    cast_ms: prof_f64[bf + 38],
                    reuse_ms: prof_f64[bf + 39],
                    owner_mp: prof_f64[bf + 40],
                })
            } else {
                None
            };

            let mut attacker_bonus = [1.0_f64; NUM_BONUSES];
            attacker_bonus.copy_from_slice(&prof_f64[bf + 41..bf + 41 + NUM_BONUSES]);

            let mut defender_vuln = [1.0_f64; NUM_VULNS];
            defender_vuln.copy_from_slice(&prof_f64[bf + 49..bf + 49 + NUM_VULNS]);

            profiles.push(AttackerProfile {
                level: prof_f64[bf],
                max_hp: prof_f64[bf + 1],
                whole_bar_max_hp: prof_f64[bf + 2],
                hp_effective: prof_f64[bf + 3],
                p_def: prof_f64[bf + 4],
                m_def: prof_f64[bf + 5],
                accur: prof_f64[bf + 6],
                evasion: prof_f64[bf + 7],
                attacker: read_combat_view(&prof_f64, bf + 8),
                defender: read_combat_view(&prof_f64, bf + 20),
                normal_swing_ms: prof_f64[bf + 32],
                normal_soulshot: (pflags & 1) != 0,
                is_bow: (pflags & 2) != 0,
                is_mage: (pflags & 4) != 0,
                servitor: (pflags & 8) != 0,
                solo_damage_receiver: (pflags & 16) != 0,
                survival_known: (pflags & 32) != 0,
                sits_for_mana_normal_only: (pflags & 64) != 0,
                has_solo_attack_scores: (pflags & 128) != 0,
                in_whole_bar: (pflags & 512) == 0,
                weapon_vuln_idx,
                attack_reach: prof_f64[bf + 33],
                summon_cast_sec: prof_f64[bf + 34],
                reflect_dam: prof_f64[bf + 35],
                pet_sustain,
                attacker_bonus,
                defender_vuln,
                max_mp: prof_f64[bf + 58],
                mp_reserve: prof_f64[bf + 59],
                default_spendable_mp: prof_f64[bf + 60],
                potion_line_hp: prof_f64[bf + 61],
                skills,
            });
        }

        let inner = CompiledProfileSet::new(profiles, pair).map_err(Error::from_reason)?;
        Ok(Self { inner })
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_spot_matchup(
        &mut self,
        catalog: &NativeNpcCatalog,
        solo_safety: bool,
        max_target_level: u32,
        n_entries_u32: u32,
        n_pulls_u32: u32,
        entry_self_ids: Uint32Array,
        entry_weights: Float64Array,
        entry_pull_starts: Uint32Array,
        entry_pull_lens: Uint32Array,
        pull_sizes: Uint32Array,
        pull_parts: Float64Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        let n_entries = n_entries_u32 as usize;
        let n_pulls = n_pulls_u32 as usize;
        if entry_self_ids.len() < n_entries
            || entry_weights.len() < n_entries
            || entry_pull_starts.len() < n_entries
            || entry_pull_lens.len() < n_entries
        {
            return Err(Error::from_reason("spot entry buffer too small"));
        }
        if pull_sizes.len() < n_pulls || pull_parts.len() < n_pulls {
            return Err(Error::from_reason("spot pull buffer too small"));
        }
        if out_f64.len() < 4 {
            return Err(Error::from_reason("out_f64 buffer too small"));
        }
        for e in 0..n_entries {
            let start = entry_pull_starts[e] as usize;
            let len = entry_pull_lens[e] as usize;
            if start.checked_add(len).is_none_or(|end| end > n_pulls) {
                return Err(Error::from_reason("entry pull range out of bounds"));
            }
        }
        let res = self.inner.spot_matchup(
            &catalog.inner,
            solo_safety,
            max_target_level,
            &entry_self_ids[..n_entries],
            &entry_weights[..n_entries],
            &entry_pull_starts[..n_entries],
            &entry_pull_lens[..n_entries],
            &pull_sizes[..n_pulls],
            &pull_parts[..n_pulls],
        );
        out_f64[0] = res.efficiency;
        out_f64[1] = res.safe_fraction;
        out_f64[2] = if res.eligible { 1.0 } else { 0.0 };
        out_f64[3] = res.penalty;
        Ok(())
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_entry_verdict(
        &mut self,
        catalog: &NativeNpcCatalog,
        self_id: u32,
        solo_safety: bool,
        max_target_level: u32,
        n_pulls_u32: u32,
        pull_sizes: Uint32Array,
        pull_parts: Float64Array,
        mut out_allowed: Uint32Array,
        mut out_f64: Float64Array,
    ) -> Result<i32> {
        let n_pulls = n_pulls_u32 as usize;
        if pull_sizes.len() < n_pulls || pull_parts.len() < n_pulls || out_allowed.len() < n_pulls {
            return Err(Error::from_reason("entry pull buffer too small"));
        }
        if out_f64.len() < 2 {
            return Err(Error::from_reason("out_f64 buffer too small"));
        }
        match self.inner.entry_verdict(
            &catalog.inner,
            self_id,
            solo_safety,
            max_target_level,
            &pull_sizes[..n_pulls],
            &pull_parts[..n_pulls],
            &mut out_allowed[..n_pulls],
        ) {
            Some((efficiency, share)) => {
                out_f64[0] = efficiency;
                out_f64[1] = share;
                Ok(1)
            }
            None => Ok(0),
        }
    }

    #[napi]
    pub fn eval_solo_spot_upper_bound(
        &mut self,
        catalog: &NativeNpcCatalog,
        n_entries_u32: u32,
        entry_self_ids: Uint32Array,
        entry_weights: Float64Array,
    ) -> Result<bool> {
        let n_entries = n_entries_u32 as usize;
        if entry_self_ids.len() < n_entries || entry_weights.len() < n_entries {
            return Err(Error::from_reason("upper bound entry buffer too small"));
        }
        Ok(self.inner.solo_spot_upper_bound(
            &catalog.inner,
            &entry_self_ids[..n_entries],
            &entry_weights[..n_entries],
        ))
    }

    #[napi]
    pub fn eval_spot_matchup_by_handle(
        &mut self,
        npc_cat: &NativeNpcCatalog,
        spot_cat: &NativeSpotCatalog,
        handle: u32,
        solo_safety: bool,
        max_target_level: u32,
        mut out_f64: Float64Array,
    ) -> Result<bool> {
        if out_f64.len() < 4 {
            return Err(Error::from_reason("out_f64 buffer too small"));
        }
        let Some(res) = self.inner.spot_matchup_by_handle(
            &npc_cat.inner,
            &spot_cat.inner,
            handle,
            solo_safety,
            max_target_level,
        ) else {
            return Ok(false);
        };
        out_f64[0] = res.efficiency;
        out_f64[1] = res.safe_fraction;
        out_f64[2] = if res.eligible { 1.0 } else { 0.0 };
        out_f64[3] = res.penalty;
        Ok(true)
    }

    #[napi]
    pub fn eval_solo_spot_upper_bound_by_handle(
        &mut self,
        npc_cat: &NativeNpcCatalog,
        spot_cat: &NativeSpotCatalog,
        handle: u32,
    ) -> i32 {
        match self
            .inner
            .solo_spot_upper_bound_by_handle(&npc_cat.inner, &spot_cat.inner, handle)
        {
            Some(true) => 1,
            Some(false) => 0,
            None => -1,
        }
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_solo_survival_catalog(
        &self,
        catalog: &NativeNpcCatalog,
        self_id: u32,
        pull_size: f64,
        target_max_hp_override: f64,
        engaged: bool,
        minimum: f64,
        vitals_flags: u32,
        owner_hp: f64,
        owner_mp: f64,
        pet_mode: u32,
        pet_hp: f64,
        pet_owner_mp: f64,
        pet_summon_cast_sec: f64,
        mut out_f64: Float64Array,
    ) -> Result<i32> {
        if out_f64.len() < 4 {
            return Err(Error::from_reason("out_f64 buffer too small"));
        }
        let vitals = decode_vitals_override(
            vitals_flags,
            owner_hp,
            owner_mp,
            pet_mode,
            pet_hp,
            pet_owner_mp,
            pet_summon_cast_sec,
        )?;
        let Some(out) = self.inner.eval_solo_survival_catalog(
            &catalog.inner,
            self_id,
            pull_size,
            target_max_hp_override,
            engaged,
            minimum,
            &vitals,
        ) else {
            return Ok(-1);
        };
        Ok(pack_survival_out(out, &mut out_f64))
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_solo_survival_adhoc(
        &self,
        npc_flags: u32,
        race_idx: u32,
        mob_weapon_vuln_idx: u32,
        stats_f64: Float64Array,
        vuln_f64: Float64Array,
        n_skills_u32: u32,
        skill_i32: Int32Array,
        skill_f64: Float64Array,
        pull_size: f64,
        init_pack: f64,
        unit_p_atk: f64,
        can_repack: bool,
        target_max_hp: f64,
        engaged: bool,
        minimum: f64,
        vitals_flags: u32,
        owner_hp: f64,
        owner_mp: f64,
        pet_mode: u32,
        pet_hp: f64,
        pet_owner_mp: f64,
        pet_summon_cast_sec: f64,
        custom_ch_counts: Int32Array,
        custom_ch_flags: Int32Array,
        custom_ch_f64: Float64Array,
        mut out_f64: Float64Array,
    ) -> Result<i32> {
        if out_f64.len() < 4 {
            return Err(Error::from_reason("out_f64 buffer too small"));
        }
        let npc = build_npc_record(
            npc_flags,
            race_idx,
            mob_weapon_vuln_idx,
            &stats_f64,
            &vuln_f64,
            n_skills_u32 as usize,
            &skill_i32,
            &skill_f64,
        )?;
        let vitals = decode_vitals_override(
            vitals_flags,
            owner_hp,
            owner_mp,
            pet_mode,
            pet_hp,
            pet_owner_mp,
            pet_summon_cast_sec,
        )?;

        let custom_channels = if custom_ch_counts.is_empty() {
            None
        } else {
            let n_prof = self.inner.profiles.len();
            if custom_ch_counts.len() != n_prof {
                return Err(Error::from_reason("custom_ch_counts length mismatch"));
            }
            let mut total_ch = 0usize;
            for i in 0..n_prof {
                let c = validate_nonneg_i32(custom_ch_counts[i], "custom_ch_count")?;
                if c > MAX_SKILLS_PER_PROFILE + 1 {
                    return Err(Error::from_reason("custom channel count exceeds bound"));
                }
                total_ch = total_ch.saturating_add(c);
            }
            if custom_ch_flags.len() < total_ch
                || custom_ch_f64.len() < total_ch.saturating_mul(CUSTOM_CHANNEL_F64_STRIDE)
            {
                return Err(Error::from_reason("custom channel buffer too small"));
            }
            let mut lists = Vec::with_capacity(n_prof);
            let mut off = 0usize;
            for i in 0..n_prof {
                let c = custom_ch_counts[i] as usize;
                let mut list = Vec::with_capacity(c);
                for _ in 0..c {
                    let cf = custom_ch_flags[off];
                    let fb = off * CUSTOM_CHANNEL_F64_STRIDE;
                    let sw = custom_ch_f64[fb];
                    list.push(AttackChannel {
                        weight: sw,
                        survival_weight: sw,
                        modifier: custom_ch_f64[fb + 1],
                        damage_budget: custom_ch_f64[fb + 2],
                        hit: custom_ch_f64[fb + 3],
                        struck: custom_ch_f64[fb + 4],
                        solo_score: custom_ch_f64[fb + 5],
                        normal: (cf & 1) != 0,
                        area: (cf & 2) != 0,
                        magic: (cf & 4) != 0,
                    });
                    off += 1;
                }
                lists.push(list);
            }
            Some(lists)
        };

        let out = self.inner.eval_solo_survival_npc(
            &npc,
            pull_size,
            init_pack,
            npc.p_atk,
            unit_p_atk,
            can_repack,
            target_max_hp,
            engaged,
            minimum,
            &vitals,
            custom_channels.as_deref(),
        );
        Ok(pack_survival_out(out, &mut out_f64))
    }
}

/// Per-worker handle-indexed catalog of packed spot entries (`l2-matchup-core::SpotCatalog`).
#[napi]
pub struct NativeSpotCatalog {
    inner: SpotCatalog,
}

#[napi]
impl NativeSpotCatalog {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: SpotCatalog::new(),
        }
    }

    #[napi]
    pub fn len(&self) -> u32 {
        self.inner.len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn set_spot(
        &mut self,
        handle: u32,
        n_entries_u32: u32,
        n_pulls_u32: u32,
        entry_self_ids: Uint32Array,
        entry_weights: Float64Array,
        entry_pull_starts: Uint32Array,
        entry_pull_lens: Uint32Array,
        pull_sizes: Uint32Array,
        pull_parts: Float64Array,
    ) -> Result<()> {
        let n_entries = n_entries_u32 as usize;
        let n_pulls = n_pulls_u32 as usize;
        if entry_self_ids.len() < n_entries
            || entry_weights.len() < n_entries
            || entry_pull_starts.len() < n_entries
            || entry_pull_lens.len() < n_entries
        {
            return Err(Error::from_reason("spot entry buffer too small"));
        }
        if pull_sizes.len() < n_pulls || pull_parts.len() < n_pulls {
            return Err(Error::from_reason("spot pull buffer too small"));
        }
        for e in 0..n_entries {
            let start = entry_pull_starts[e] as usize;
            let len = entry_pull_lens[e] as usize;
            if start.checked_add(len).is_none_or(|end| end > n_pulls) {
                return Err(Error::from_reason("spot entry pull range out of bounds"));
            }
        }
        let rec = SpotRecord {
            entry_self_ids: entry_self_ids[..n_entries].to_vec(),
            entry_weights: entry_weights[..n_entries].to_vec(),
            entry_pull_starts: entry_pull_starts[..n_entries].to_vec(),
            entry_pull_lens: entry_pull_lens[..n_entries].to_vec(),
            pull_sizes: pull_sizes[..n_pulls].to_vec(),
            pull_parts: pull_parts[..n_pulls].to_vec(),
        };
        self.inner.set(handle, rec).map_err(Error::from_reason)
    }
}

fn read_rule_guard(buf: &[u32], off: usize, hp_pct_at_most: f64) -> RuleGuard {
    RuleGuard {
        cond_flags: buf[off],
        req_flags: buf[off + 1],
        req_weapon: buf[off + 2],
        req_armor_all: buf[off + 3],
        req_armor_any: buf[off + 4],
        excl_armor: buf[off + 5],
        req_set: buf[off + 6],
        excl_set: buf[off + 7],
        hp_pct_at_most,
    }
}

const GUARD_U32_STRIDE: usize = 8;
const BLOCK_U32_STRIDE: usize = 10;
const SIT_BLOCK_U32_STRIDE: usize = 11;

/// Per-worker data-owning C4 stat & `numbersPass` catalog (`l2-stat-core`).
#[napi]
pub struct NativeStatCatalog {
    inner: StatCatalog,
}

#[napi]
impl NativeStatCatalog {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: StatCatalog::new(),
        }
    }

    /// Create a `NativeStatCatalog` backed zero-copy by a process-shared `NativeWorldData`.
    #[napi(factory)]
    pub fn from_world_data(world: &NativeWorldData) -> Self {
        Self {
            inner: StatCatalog::from_world(world.arc()),
        }
    }

    #[napi]
    pub fn set_revitalize_hp(&mut self, values: Float64Array) {
        self.inner.set_revitalize_hp(values.to_vec());
    }

    #[napi]
    pub fn set_revitalize_mp(&mut self, values: Float64Array) {
        self.inner.set_revitalize_mp(values.to_vec());
    }

    #[napi]
    pub fn register_class(
        &mut self,
        class_id: u32,
        hp: Float64Array,
        mp: Float64Array,
        cp: Float64Array,
    ) -> Result<()> {
        if hp.is_empty() || mp.is_empty() || cp.is_empty() {
            return Err(Error::from_reason("class vital curves must be non-empty"));
        }
        self.inner.register_class(
            class_id,
            ClassVitals {
                hp: hp.to_vec(),
                mp: mp.to_vec(),
                cp: cp.to_vec(),
            },
        );
        Ok(())
    }

    #[napi]
    pub fn has_passive(&self, self_id: u32, level: u32) -> bool {
        self.inner.has_passive(self_id, level)
    }

    #[napi]
    pub fn passive_count(&self) -> u32 {
        self.inner.passive_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn register_passive(
        &mut self,
        self_id: u32,
        level: u32,
        top_guard_u32: Uint32Array,
        top_hp_pct: f64,
        n_base_deltas_u32: u32,
        n_cond_blocks_u32: u32,
        cond_blocks_u32: Uint32Array,
        cond_hp_f64: Float64Array,
        delta_ids: Uint16Array,
        delta_vals: Float64Array,
    ) -> Result<()> {
        if top_guard_u32.len() < GUARD_U32_STRIDE {
            return Err(Error::from_reason("top_guard_u32 buffer too small"));
        }
        let n_base = n_base_deltas_u32 as usize;
        let n_cond = n_cond_blocks_u32 as usize;
        if n_base > MAX_DELTAS_PER_BLOCK {
            return Err(Error::from_reason("n_base_deltas exceeds MAX_DELTAS_PER_BLOCK"));
        }
        if n_cond > MAX_EFFECT_BLOCKS_PER_CALL {
            return Err(Error::from_reason("n_cond_blocks exceeds MAX_EFFECT_BLOCKS_PER_CALL"));
        }
        let need_cond = n_cond
            .checked_mul(BLOCK_U32_STRIDE)
            .ok_or_else(|| Error::from_reason("cond_blocks_u32 length overflow"))?;
        if cond_blocks_u32.len() < need_cond || cond_hp_f64.len() < n_cond {
            return Err(Error::from_reason("cond_blocks buffer too small"));
        }
        if delta_ids.len() < n_base || delta_vals.len() < n_base {
            return Err(Error::from_reason("base delta buffer too small"));
        }
        let top_guard = read_rule_guard(&top_guard_u32, 0, top_hp_pct);
        let mut base_deltas = Vec::with_capacity(n_base);
        for i in 0..n_base {
            let sid = delta_ids[i];
            if (sid as usize) >= MAX_DYNAMIC_STATS {
                return Err(Error::from_reason("stat_id out of bounds"));
            }
            base_deltas.push(StatDelta {
                stat_id: sid,
                value: delta_vals[i],
            });
        }
        let mut conditional_blocks = Vec::with_capacity(n_cond);
        for b in 0..n_cond {
            let off = b * BLOCK_U32_STRIDE;
            let guard = read_rule_guard(&cond_blocks_u32, off, cond_hp_f64[b]);
            let start = cond_blocks_u32[off + 8] as usize;
            let len = cond_blocks_u32[off + 9] as usize;
            if len > MAX_DELTAS_PER_BLOCK {
                return Err(Error::from_reason("conditional delta len exceeds MAX_DELTAS_PER_BLOCK"));
            }
            let end = start
                .checked_add(len)
                .ok_or_else(|| Error::from_reason("conditional delta range overflow"))?;
            if end > delta_ids.len() || end > delta_vals.len() {
                return Err(Error::from_reason("conditional delta range out of bounds"));
            }
            let mut deltas = Vec::with_capacity(len);
            for i in start..end {
                let sid = delta_ids[i];
                if (sid as usize) >= MAX_DYNAMIC_STATS {
                    return Err(Error::from_reason("stat_id out of bounds"));
                }
                deltas.push(StatDelta {
                    stat_id: sid,
                    value: delta_vals[i],
                });
            }
            conditional_blocks.push(ConditionalBlock { guard, deltas });
        }
        self.inner.register_passive(
            self_id,
            level,
            PassiveSpec::new(top_guard, base_deltas, conditional_blocks),
        );
        Ok(())
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_numbers_pass(
        &self,
        class_id: u32,
        level: f64,
        flags: u32,
        gear_u32: Uint32Array,
        base_f64: Float64Array,
        raw_f64: Float64Array,
        n_effect_blocks_u32: u32,
        eff_blocks_u32: Uint32Array,
        eff_hp_f64: Float64Array,
        eff_delta_ids: Uint16Array,
        eff_delta_vals: Float64Array,
        n_passives_u32: u32,
        passive_ids: Uint32Array,
        passive_levels: Uint32Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        if gear_u32.len() < 3 || base_f64.len() < 6 || raw_f64.len() < 10 {
            return Err(Error::from_reason("stat input buffer too small"));
        }
        if out_f64.len() < NUMBERS_PASS_OUT_LEN {
            return Err(Error::from_reason("out_f64 buffer too small"));
        }
        let n_eff = n_effect_blocks_u32 as usize;
        let n_pas = n_passives_u32 as usize;
        if n_eff > MAX_EFFECT_BLOCKS_PER_CALL || n_pas > MAX_PASSIVES_PER_CALL {
            return Err(Error::from_reason("effect or passive count exceeds limit"));
        }
        if eff_blocks_u32.len() < n_eff.saturating_mul(BLOCK_U32_STRIDE) || eff_hp_f64.len() < n_eff
        {
            return Err(Error::from_reason("eff_blocks buffer too small"));
        }
        if passive_ids.len() < n_pas || passive_levels.len() < n_pas {
            return Err(Error::from_reason("passive buffer too small"));
        }

        let mut blocks = Vec::with_capacity(n_eff);
        for b in 0..n_eff {
            let off = b * BLOCK_U32_STRIDE;
            blocks.push(EffectBlockSlice {
                guard: read_rule_guard(&eff_blocks_u32, off, eff_hp_f64[b]),
                delta_start: eff_blocks_u32[off + 8] as usize,
                delta_len: eff_blocks_u32[off + 9] as usize,
            });
        }

        let mut base_stats = [0.0_f64; 6];
        base_stats.copy_from_slice(&base_f64[..6]);
        let mut raw_combat = [0.0_f64; 10];
        raw_combat.copy_from_slice(&raw_f64[..10]);

        let input = NumbersPassInput {
            class_id,
            level,
            has_weapon: (flags & 1) != 0,
            gear: GearSituation::cold(
                gear_u32[0],
                gear_u32[1],
                gear_u32[2],
                (flags & 2) != 0,
                (flags & 4) != 0,
                (flags & 8) != 0,
            ),
            base_stats,
            raw_combat,
            effect_blocks: &blocks,
            effect_delta_ids: &eff_delta_ids,
            effect_delta_vals: &eff_delta_vals,
            passive_ids: &passive_ids[..n_pas],
            passive_levels: &passive_levels[..n_pas],
        };
        self.inner
            .eval_numbers_pass(&input, &mut out_f64)
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_combat_stats(
        &self,
        flags: u32,
        gear_u32: Uint32Array,
        n_effect_blocks_u32: u32,
        eff_blocks_u32: Uint32Array,
        eff_hp_f64: Float64Array,
        eff_delta_ids: Uint16Array,
        eff_delta_vals: Float64Array,
        n_passives_u32: u32,
        passive_ids: Uint32Array,
        passive_levels: Uint32Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        if gear_u32.len() < 3 || out_f64.len() < COMBAT_STATS_LEN {
            return Err(Error::from_reason("combat stats buffer too small"));
        }
        let n_eff = n_effect_blocks_u32 as usize;
        let n_pas = n_passives_u32 as usize;
        if n_eff > MAX_EFFECT_BLOCKS_PER_CALL || n_pas > MAX_PASSIVES_PER_CALL {
            return Err(Error::from_reason("effect or passive count exceeds limit"));
        }
        if eff_blocks_u32.len() < n_eff.saturating_mul(BLOCK_U32_STRIDE) || eff_hp_f64.len() < n_eff
        {
            return Err(Error::from_reason("eff_blocks buffer too small"));
        }
        if passive_ids.len() < n_pas || passive_levels.len() < n_pas {
            return Err(Error::from_reason("passive buffer too small"));
        }

        let mut blocks = Vec::with_capacity(n_eff);
        for b in 0..n_eff {
            let off = b * BLOCK_U32_STRIDE;
            blocks.push(EffectBlockSlice {
                guard: read_rule_guard(&eff_blocks_u32, off, eff_hp_f64[b]),
                delta_start: eff_blocks_u32[off + 8] as usize,
                delta_len: eff_blocks_u32[off + 9] as usize,
            });
        }

        let gear = GearSituation::cold(
            gear_u32[0],
            gear_u32[1],
            gear_u32[2],
            (flags & 2) != 0,
            (flags & 4) != 0,
            (flags & 8) != 0,
        );
        self.inner
            .eval_combat_stats(
                &gear,
                &blocks,
                &eff_delta_ids,
                &eff_delta_vals,
                &passive_ids[..n_pas],
                &passive_levels[..n_pas],
                &mut out_f64,
            )
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_formula_power(
        &self,
        class_id: u32,
        level: f64,
        compute_effective_stats: bool,
        stats_f64: Float64Array,
        equip_f64: Float64Array,
        terms_f64: Float64Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        if stats_f64.len() < 6
            || equip_f64.len() < 8
            || terms_f64.len() < FORMULA_POWER_TERMS_LEN
            || out_f64.len() < FORMULA_POWER_OUT_LEN
        {
            return Err(Error::from_reason("formulaPower buffer too small"));
        }
        let mut stats = [0.0_f64; 6];
        stats.copy_from_slice(&stats_f64[..6]);
        let mut equip = [0.0_f64; 8];
        equip.copy_from_slice(&equip_f64[..8]);
        self.inner
            .eval_formula_power(
                class_id,
                level,
                compute_effective_stats,
                &stats,
                &equip,
                &terms_f64[..FORMULA_POWER_TERMS_LEN],
                &mut out_f64,
            )
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_rest_regen(
        &self,
        class_id: u32,
        level: f64,
        con_opt: f64,
        men_opt: f64,
        posture: u32,
        hp_mul: f64,
        mp_mul: f64,
        flags: u32,
        gear_u32: Uint32Array,
        n_effect_blocks_u32: u32,
        eff_blocks_u32: Uint32Array,
        eff_hp_f64: Float64Array,
        eff_delta_ids: Uint16Array,
        eff_delta_vals: Float64Array,
        n_passives_u32: u32,
        passive_ids: Uint32Array,
        passive_levels: Uint32Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        if gear_u32.len() < 3 || out_f64.len() < 2 {
            return Err(Error::from_reason("rest regen buffer too small"));
        }
        let n_eff = n_effect_blocks_u32 as usize;
        let n_pas = n_passives_u32 as usize;
        if n_eff > MAX_EFFECT_BLOCKS_PER_CALL || n_pas > MAX_PASSIVES_PER_CALL {
            return Err(Error::from_reason("effect or passive count exceeds limit"));
        }
        if eff_blocks_u32.len() < n_eff.saturating_mul(BLOCK_U32_STRIDE) || eff_hp_f64.len() < n_eff
        {
            return Err(Error::from_reason("eff_blocks buffer too small"));
        }
        if passive_ids.len() < n_pas || passive_levels.len() < n_pas {
            return Err(Error::from_reason("passive buffer too small"));
        }
        let mut blocks = Vec::with_capacity(n_eff);
        for b in 0..n_eff {
            let off = b * BLOCK_U32_STRIDE;
            blocks.push(EffectBlockSlice {
                guard: read_rule_guard(&eff_blocks_u32, off, eff_hp_f64[b]),
                delta_start: eff_blocks_u32[off + 8] as usize,
                delta_len: eff_blocks_u32[off + 9] as usize,
            });
        }
        let gear = GearSituation::cold(
            gear_u32[0],
            gear_u32[1],
            gear_u32[2],
            (flags & 2) != 0,
            (flags & 4) != 0,
            (flags & 8) != 0,
        );
        let (hp, mp) = self
            .inner
            .eval_rest_regen(
                class_id,
                level,
                con_opt,
                men_opt,
                posture.min(255) as u8,
                hp_mul,
                mp_mul,
                &gear,
                &blocks,
                &eff_delta_ids,
                &eff_delta_vals,
                &passive_ids[..n_pas],
                &passive_levels[..n_pas],
            )
            .map_err(Error::from_reason)?;
        out_f64[0] = hp;
        out_f64[1] = mp;
        Ok(())
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_rest_decision(
        &self,
        class_id: u32,
        level: f64,
        con_opt: f64,
        men_opt: f64,
        hp_mul: f64,
        mp_mul: f64,
        missing_hp: f64,
        missing_mp: f64,
        require_mana: bool,
        flags: u32,
        gear_u32: Uint32Array,
        n_effect_blocks_u32: u32,
        eff_blocks_u32: Uint32Array,
        eff_hp_f64: Float64Array,
        eff_delta_ids: Uint16Array,
        eff_delta_vals: Float64Array,
        n_passives_u32: u32,
        passive_ids: Uint32Array,
        passive_levels: Uint32Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        if gear_u32.len() < 3 || out_f64.len() < REST_DECISION_OUT_LEN {
            return Err(Error::from_reason("rest decision buffer too small"));
        }
        let n_eff = n_effect_blocks_u32 as usize;
        let n_pas = n_passives_u32 as usize;
        if n_eff > MAX_EFFECT_BLOCKS_PER_CALL || n_pas > MAX_PASSIVES_PER_CALL {
            return Err(Error::from_reason("effect or passive count exceeds limit"));
        }
        if eff_blocks_u32.len() < n_eff.saturating_mul(BLOCK_U32_STRIDE) || eff_hp_f64.len() < n_eff
        {
            return Err(Error::from_reason("eff_blocks buffer too small"));
        }
        if passive_ids.len() < n_pas || passive_levels.len() < n_pas {
            return Err(Error::from_reason("passive buffer too small"));
        }
        let mut blocks = Vec::with_capacity(n_eff);
        for b in 0..n_eff {
            let off = b * BLOCK_U32_STRIDE;
            blocks.push(EffectBlockSlice {
                guard: read_rule_guard(&eff_blocks_u32, off, eff_hp_f64[b]),
                delta_start: eff_blocks_u32[off + 8] as usize,
                delta_len: eff_blocks_u32[off + 9] as usize,
            });
        }
        let gear = GearSituation::cold(
            gear_u32[0],
            gear_u32[1],
            gear_u32[2],
            (flags & 2) != 0,
            false,
            (flags & 8) != 0,
        );
        self.inner
            .eval_rest_decision(
                class_id,
                level,
                con_opt,
                men_opt,
                hp_mul,
                mp_mul,
                missing_hp,
                missing_mp,
                require_mana,
                &gear,
                &blocks,
                &eff_delta_ids,
                &eff_delta_vals,
                &passive_ids[..n_pas],
                &passive_levels[..n_pas],
                &mut out_f64,
            )
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_actor_stats(
        &mut self,
        flags: u32,
        hp: f64,
        max_hp: f64,
        gear_u32: Uint32Array,
        n_effect_blocks_u32: u32,
        eff_blocks_u32: Uint32Array,
        eff_hp_f64: Float64Array,
        eff_delta_ids: Uint16Array,
        eff_delta_vals: Float64Array,
        n_sit_blocks_u32: u32,
        sit_blocks_u32: Uint32Array,
        sit_delta_ids: Uint16Array,
        sit_delta_vals: Float64Array,
        n_passives_u32: u32,
        passive_ids: Uint32Array,
        passive_levels: Uint32Array,
        mut out_stat_ids: Uint16Array,
        mut out_adds: Float64Array,
        mut out_muls: Float64Array,
        mut out_sit_pos: Uint8Array,
        mut out_sit_ids: Uint16Array,
        mut out_sit_muls: Float64Array,
        mut out_meta: Uint32Array,
    ) -> Result<i32> {
        if gear_u32.len() < 3 || out_meta.len() < 4 {
            return Err(Error::from_reason("actor stats header buffer too small"));
        }
        let n_eff = n_effect_blocks_u32 as usize;
        let n_sit = n_sit_blocks_u32 as usize;
        let n_pas = n_passives_u32 as usize;
        if n_eff > MAX_EFFECT_BLOCKS_PER_CALL
            || n_sit > MAX_SITUATIONAL_BLOCKS_PER_CALL
            || n_pas > MAX_PASSIVES_PER_CALL
        {
            return Err(Error::from_reason("actor stats block or passive count exceeds limit"));
        }
        if eff_blocks_u32.len() < n_eff.saturating_mul(BLOCK_U32_STRIDE) || eff_hp_f64.len() < n_eff
        {
            return Err(Error::from_reason("eff_blocks buffer too small"));
        }
        if sit_blocks_u32.len() < n_sit.saturating_mul(SIT_BLOCK_U32_STRIDE) {
            return Err(Error::from_reason("sit_blocks buffer too small"));
        }
        if passive_ids.len() < n_pas || passive_levels.len() < n_pas {
            return Err(Error::from_reason("passive buffer too small"));
        }

        let mut eff_blocks = Vec::with_capacity(n_eff);
        for b in 0..n_eff {
            let off = b * BLOCK_U32_STRIDE;
            eff_blocks.push(EffectBlockSlice {
                guard: read_rule_guard(&eff_blocks_u32, off, eff_hp_f64[b]),
                delta_start: eff_blocks_u32[off + 8] as usize,
                delta_len: eff_blocks_u32[off + 9] as usize,
            });
        }

        let mut sit_blocks = Vec::with_capacity(n_sit);
        for b in 0..n_sit {
            let off = b * SIT_BLOCK_U32_STRIDE;
            let pos = sit_blocks_u32[off].min(u8::MAX as u32) as u8;
            sit_blocks.push(SituationalBlockSlice {
                position: pos,
                guard: read_rule_guard(&sit_blocks_u32, off + 1, 0.0),
                delta_start: sit_blocks_u32[off + 9] as usize,
                delta_len: sit_blocks_u32[off + 10] as usize,
            });
        }

        let gear = GearSituation {
            weapon_bit: gear_u32[0],
            armor_mask: gear_u32[1],
            set_bit: gear_u32[2],
            has_shield: (flags & 2) != 0,
            seated: (flags & 4) != 0,
            is_night: (flags & 8) != 0,
            moving: (flags & 16) != 0,
            walking: (flags & 32) != 0,
            hp,
            max_hp,
        };

        let meta = self
            .inner
            .eval_actor_stats(
                &gear,
                &eff_blocks,
                &eff_delta_ids,
                &eff_delta_vals,
                &sit_blocks,
                &sit_delta_ids,
                &sit_delta_vals,
                &passive_ids[..n_pas],
                &passive_levels[..n_pas],
                &mut out_stat_ids,
                &mut out_adds,
                &mut out_muls,
                &mut out_sit_pos,
                &mut out_sit_ids,
                &mut out_sit_muls,
            )
            .map_err(Error::from_reason)?;

        out_meta[0] = meta.normal_count.min(u32::MAX as usize) as u32;
        out_meta[1] = meta.sit_count.min(u32::MAX as usize) as u32;
        out_meta[2] = meta.watched_cond_mask;
        out_meta[3] = meta.watched_gear_mask;

        if meta.overflow_normal {
            Ok(-1)
        } else if meta.overflow_sit {
            Ok(-2)
        } else {
            Ok(0)
        }
    }
}

/// Data-owning Wave 4 planner catalog wrapping `l2-planner-core::PlannerCatalog`.
/// Composes directly with `NativeProfileSet`, `NativeSpotCatalog`, and `NativeNpcCatalog`
/// inside Rust with zero per-spot FFI hops.
#[napi]
pub struct NativePlannerCatalog {
    inner: PlannerCatalog,
}

#[napi]
impl NativePlannerCatalog {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: PlannerCatalog::new(),
        }
    }

    /// Zero-copy `NativePlannerCatalog` backed by process-shared `Arc<StaticWorldData>` rewards.
    #[napi(factory)]
    pub fn from_world_data(world: &NativeWorldData) -> Self {
        Self {
            inner: PlannerCatalog::from_world(world.arc()),
        }
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn clear_spots_and_sources(&mut self) {
        self.inner.clear_spots_and_sources();
    }

    #[napi]
    pub fn spot_count(&self) -> u32 {
        self.inner.spot_count() as u32
    }

    #[napi]
    pub fn has_item(&self, item_id: u32) -> bool {
        self.inner.has_item(item_id)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn register_npc_reward(
        &mut self,
        npc_id: u32,
        n_drops_u32: u32,
        n_spoils_u32: u32,
        group_f64: Float64Array,
        group_u32: Uint32Array,
        item_u32: Uint32Array,
        item_f64: Float64Array,
    ) -> Result<()> {
        let n_drops = n_drops_u32 as usize;
        let n_spoils = n_spoils_u32 as usize;
        if n_drops > MAX_REWARD_GROUPS_PER_NPC || n_spoils > MAX_REWARD_GROUPS_PER_NPC {
            return Err(Error::from_reason("too_many_reward_groups"));
        }
        let total_groups = n_drops
            .checked_add(n_spoils)
            .ok_or_else(|| Error::from_reason("group_count_overflow"))?;
        if group_f64.len() < total_groups
            || group_u32.len()
                < total_groups
                    .checked_mul(3)
                    .ok_or_else(|| Error::from_reason("group_u32_overflow"))?
        {
            return Err(Error::from_reason("reward group buffers too small"));
        }
        let total_items = item_u32.len();
        if item_f64.len()
            < total_items
                .checked_mul(3)
                .ok_or_else(|| Error::from_reason("item_f64_overflow"))?
        {
            return Err(Error::from_reason("reward item buffers too small"));
        }

        let parse_groups = |start_g: usize, count: usize| -> Result<Vec<RewardGroup>> {
            let mut out = Vec::with_capacity(count);
            for g in start_g..(start_g + count) {
                let flags = group_u32[g * 3];
                let item_start = group_u32[g * 3 + 1] as usize;
                let item_len = group_u32[g * 3 + 2] as usize;
                if item_len > MAX_ITEMS_PER_GROUP {
                    return Err(Error::from_reason("too_many_group_items"));
                }
                let end = item_start
                    .checked_add(item_len)
                    .ok_or_else(|| Error::from_reason("item_slice_overflow"))?;
                if end > total_items {
                    return Err(Error::from_reason("reward item slice out of bounds"));
                }
                let mut items = Vec::with_capacity(item_len);
                for idx in item_start..end {
                    let foff = idx * 3;
                    items.push(RewardItem {
                        self_id: item_u32[idx],
                        chance: item_f64[foff],
                        min: item_f64[foff + 1],
                        max: item_f64[foff + 2],
                    });
                }
                out.push(RewardGroup {
                    overall: group_f64[g],
                    epic: (flags & 1) != 0,
                    has_adena: (flags & 2) != 0,
                    items,
                });
            }
            Ok(out)
        };

        let drops = parse_groups(0, n_drops)?;
        let spoils = parse_groups(n_drops, n_spoils)?;
        self.inner
            .register_npc_reward(npc_id, NpcRewardRecord { drops, spoils })
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn push_spot(
        &mut self,
        spot_id: String,
        meta_f64: Float64Array,
        meta_i32: Int32Array,
        level_keys: Int32Array,
        level_vals: Float64Array,
        species_u32: Uint32Array,
    ) -> Result<u32> {
        if meta_f64.len() < 6 || meta_i32.len() < 3 {
            return Err(Error::from_reason("spot meta buffers too small"));
        }
        if level_keys.len() != level_vals.len() || level_keys.len() > MAX_LEVEL_COUNTS_PER_SPOT {
            return Err(Error::from_reason("invalid level_counts buffers"));
        }
        if species_u32.len() % 3 != 0 {
            return Err(Error::from_reason("species_u32 length must be multiple of 3"));
        }
        let n_species = species_u32.len() / 3;
        if n_species > MAX_SPECIES_PER_SPOT {
            return Err(Error::from_reason("too_many_species_per_spot"));
        }

        let flags = meta_i32[0] as u32;
        let matchup_handle = if meta_i32[2] < 0 {
            u32::MAX
        } else {
            meta_i32[2] as u32
        };

        let mut level_counts = Vec::with_capacity(level_keys.len());
        for i in 0..level_keys.len() {
            level_counts.push((level_keys[i], level_vals[i]));
        }
        let mut species = Vec::with_capacity(n_species);
        for i in 0..n_species {
            let off = i * 3;
            species.push(SpeciesLink {
                npc_id: species_u32[off],
                species_pair_idx: species_u32[off + 1],
                spot_entry_idx: species_u32[off + 2],
            });
        }

        self.inner
            .push_spot(SpotMeta {
                spot_id,
                avg_level: meta_f64[0],
                min_level: meta_f64[1],
                max_level: meta_f64[2],
                density: meta_f64[3],
                raid_boss: (flags & 1) != 0,
                has_level_counts: (flags & 2) != 0,
                level_counts,
                requires_party: (flags & 4) != 0,
                deep_party: (flags & 8) != 0,
                has_configured_grade: (flags & 16) != 0,
                configured_grade_rank: meta_i32[1],
                seven_signs_seal: ((flags >> 5) & 3) as u8,
                ground_min_level: meta_f64[4],
                ground_max_level: meta_f64[5],
                matchup_handle,
                species,
            })
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn set_item_sources(
        &mut self,
        item_id: u32,
        count_u32: u32,
        rec_u32: Uint32Array,
        rec_f64: Float64Array,
    ) -> Result<()> {
        let count = count_u32 as usize;
        if count > MAX_SOURCES_PER_ITEM {
            return Err(Error::from_reason("too_many_sources_for_item"));
        }
        if rec_u32.len()
            < count
                .checked_mul(4)
                .ok_or_else(|| Error::from_reason("rec_u32_overflow"))?
            || rec_f64.len()
                < count
                    .checked_mul(8)
                    .ok_or_else(|| Error::from_reason("rec_f64_overflow"))?
        {
            return Err(Error::from_reason("item source buffers too small"));
        }
        let mut records = Vec::with_capacity(count);
        for i in 0..count {
            let uoff = i * 4;
            let foff = i * 8;
            let flags = rec_u32[uoff + 3];
            records.push(SourceRecord {
                ordinal: rec_u32[uoff],
                spot_idx: rec_u32[uoff + 1],
                npc_id: rec_u32[uoff + 2],
                kind: (flags & 3) as u8,
                raid_boss: (flags & 4) != 0,
                huntable: (flags & 8) != 0,
                has_raid_estimate: (flags & 16) != 0,
                npc_level: rec_f64[foff],
                spot_level: rec_f64[foff + 1],
                raid_roster_size: rec_f64[foff + 2],
                raid_est_chance: rec_f64[foff + 3],
                raid_est_prep: rec_f64[foff + 4],
                raid_est_fight: rec_f64[foff + 5],
                raid_est_rec: rec_f64[foff + 6],
                raw_npc_level: rec_f64[foff + 7],
            });
        }
        self.inner
            .set_item_sources(item_id, records)
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn filter_wish_source_candidates(
        &mut self,
        item_id: u32,
        params_f64: Float64Array,
        params_i32: Int32Array,
        armor_at_least: Uint8Array,
        excluded_spot_bits: Uint8Array,
        mut ground_cells: Uint8Array,
        mut species_cells: Uint8Array,
        profiles: &mut NativeMatchupProfileSet,
        spot_catalog: &NativeSpotCatalog,
        npc_catalog: &NativeNpcCatalog,
        mut out_ordinals: Int32Array,
        mut out_yields: Float64Array,
        mut out_stats: Int32Array,
    ) -> Result<i32> {
        if params_f64.len() < 7 || params_i32.len() < 3 || armor_at_least.len() < 6 {
            return Err(Error::from_reason("wish filter parameter buffers too small"));
        }
        if out_stats.len() < 4 {
            return Err(Error::from_reason("out_stats buffer too small"));
        }
        let flags = params_i32[0] as u32;
        let max_target_level = if params_i32[1] < 0 {
            u32::MAX
        } else {
            params_i32[1] as u32
        };
        let mut armor_arr = [0u8; 6];
        armor_arr.copy_from_slice(&armor_at_least[..6]);
        let query = WishFilterQuery {
            item_id,
            killer_level: params_f64[0],
            economic_lower: (flags & 1) != 0,
            solo_bound: params_f64[1],
            hard_party: (flags & 2) != 0,
            spoiler: (flags & 4) != 0,
            spoil_only: (flags & 8) != 0,
            economic_hunt: (flags & 16) != 0,
            max_target_level,
            ground_bot: GroundBotState {
                grouped: (flags & 32) != 0,
                level: params_f64[2],
                weapon_rank: params_i32[2],
                armor_at_least: armor_arr,
                seven_signs_denied_mask: ((flags >> 7) & 3) as u8,
            },
            excluded_spot_bits: &excluded_spot_bits,
            rates: RatesConfig {
                drop: params_f64[3],
                spoil: params_f64[4],
                adena: params_f64[5],
                epic_drop: params_f64[6],
            },
        };
        let has_species_cells = (flags & 64) != 0;
        let stats = self.inner.filter_wish_source_candidates(
            &query,
            &mut ground_cells,
            &mut species_cells,
            has_species_cells,
            &mut profiles.inner,
            &spot_catalog.inner,
            &npc_catalog.inner,
            &mut out_ordinals,
            &mut out_yields,
        );
        out_stats[0] = stats.survivors.min(i32::MAX as usize) as i32;
        out_stats[1] = stats.total_entries.min(i32::MAX as usize) as i32;
        out_stats[2] = stats.eligible_entries.min(i32::MAX as usize) as i32;
        out_stats[3] = if stats.overflow { 1 } else { 0 };
        if stats.overflow {
            Ok(-1)
        } else {
            Ok(stats.survivors as i32)
        }
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn best_source_for_item(
        &mut self,
        item_id: u32,
        char_id_str: String,
        params_f64: Float64Array,
        params_i32: Int32Array,
        excluded_spot_bits: Uint8Array,
        spoil_provider_levels: Float64Array,
        spoil_denied_pairs_flat: Uint32Array,
        mut out_i32: Int32Array,
        mut out_f64: Float64Array,
    ) -> Result<bool> {
        if params_f64.len() < 12 || params_i32.len() < 2 {
            return Err(Error::from_reason("best_source parameter buffers too small"));
        }
        if out_i32.len() < 2 || out_f64.len() < 3 {
            return Err(Error::from_reason("best_source output buffers too small"));
        }
        if spoil_denied_pairs_flat.len() % 2 != 0 {
            return Err(Error::from_reason("spoil_denied_pairs_flat length must be even"));
        }
        let n_denied = spoil_denied_pairs_flat.len() / 2;
        if n_denied > 16_384 || spoil_provider_levels.len() > 256 {
            return Err(Error::from_reason("spoil provider inputs exceed limit"));
        }
        let mut denied_pairs = Vec::with_capacity(n_denied);
        for i in 0..n_denied {
            denied_pairs.push((spoil_denied_pairs_flat[i * 2], spoil_denied_pairs_flat[i * 2 + 1]));
        }

        let flags = params_i32[0] as u32;
        let opt_raid_estimate = if (flags & 128) != 0 {
            Some(RaidEstimateOpt {
                chance: params_f64[4],
                prep_sec: params_f64[5],
                fight_sec: params_f64[6],
                rec_sec: params_f64[7],
            })
        } else {
            None
        };

        let query = BestSourceQuery {
            item_id,
            killer_level: params_f64[0],
            spoil_capable: (flags & 1) != 0,
            allow_raid: (flags & 2) != 0,
            solo_bound: params_f64[1],
            hard_party: (flags & 4) != 0,
            economic_lower: (flags & 8) != 0,
            has_max_source_level: (flags & 16) != 0,
            max_source_level: params_f64[2],
            clan_crafting: (flags & 32) != 0,
            habit_enabled: (flags & 64) != 0,
            char_id_str: &char_id_str,
            excluded_spot_bits: &excluded_spot_bits,
            opt_raid_roster_size: params_f64[3],
            opt_raid_estimate,
            spoil_filter_active: (flags & 256) != 0,
            spoil_provider_max_gap: params_i32[1],
            spoil_provider_levels: &spoil_provider_levels,
            spoil_denied_pairs: &denied_pairs,
            rates: RatesConfig {
                drop: params_f64[8],
                spoil: params_f64[9],
                adena: params_f64[10],
                epic_drop: params_f64[11],
            },
        };

        let res = self.inner.best_source_for_item(&query);
        if !res.found {
            return Ok(false);
        }
        out_i32[0] = res.ordinal as i32;
        out_i32[1] = if res.habit_picked { 1 } else { 0 };
        out_f64[0] = res.chance;
        out_f64[1] = res.expected_yield;
        out_f64[2] = res.effort;
        Ok(true)
    }
}

#[napi]
pub fn spot_habit_roll_native(char_id_str: String, spot_id: String) -> f64 {
    spot_habit_roll(&char_id_str, &spot_id)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct RegionContentKey {
    bytes_len: usize,
    bytes_hash: u64,
    index_hash: u64,
}

fn hash_bytes_sample(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325 ^ (bytes.len() as u64);
    let step = (bytes.len() / 256).max(1);
    let mut i = 0usize;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x100000001b3);
        i += step;
    }
    for &b in bytes.iter().take(16) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    for &b in bytes.iter().rev().take(16) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hash_index_sample(index: &[i32]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325 ^ (index.len() as u64);
    let step = (index.len() / 256).max(1);
    let mut i = 0usize;
    while i < index.len() {
        h ^= index[i] as u32 as u64;
        h = h.wrapping_mul(0x100000001b3);
        i += step;
    }
    h
}

/// Process-wide weak-reference intern cache so Main and PathfindingWorkers share one
/// immutable `Arc<RegionData>` per `.l2j` region while automatically reclaiming memory
/// when worlds drop (and verifying full slice equality on hits so synthetic test buffers
/// never alias).
fn intern_region_data(index: &[i32], bytes: &[u8]) -> Result<Arc<RegionData>> {
    static INTERN: OnceLock<RwLock<HashMap<RegionContentKey, Vec<Weak<RegionData>>>>> =
        OnceLock::new();
    let cache = INTERN.get_or_init(|| RwLock::new(HashMap::new()));
    let key = RegionContentKey {
        bytes_len: bytes.len(),
        bytes_hash: hash_bytes_sample(bytes),
        index_hash: hash_index_sample(index),
    };

    if let Ok(guard) = cache.read() {
        if let Some(bucket) = guard.get(&key) {
            for weak in bucket {
                if let Some(existing) = weak.upgrade() {
                    if existing.index() == index && existing.bytes() == bytes {
                        return Ok(existing);
                    }
                }
            }
        }
    }

    let created = Arc::new(
        RegionData::new(index.to_vec(), bytes.to_vec()).map_err(Error::from_reason)?,
    );
    if let Ok(mut guard) = cache.write() {
        // Re-check under write lock so concurrent worker threads share one Arc.
        let bucket = guard.entry(key).or_default();
        bucket.retain(|w| w.strong_count() > 0);
        for weak in bucket.iter() {
            if let Some(existing) = weak.upgrade() {
                if existing.index() == index && existing.bytes() == bytes {
                    return Ok(existing);
                }
            }
        }
        bucket.push(Arc::downgrade(&created));
        if guard.len() > 256 {
            guard.retain(|_, v| {
                v.retain(|w| w.strong_count() > 0);
                !v.is_empty()
            });
        }
    }
    Ok(created)
}

#[napi]
pub struct NativeGeodataWorld {
    inner: GeodataWorld,
    scratch: [CellSlot; 4],
    pending_path: Option<Vec<(f64, f64, f64)>>,
}

#[napi]
impl NativeGeodataWorld {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: GeodataWorld::new(),
            scratch: [
                CellSlot::new(),
                CellSlot::new(),
                CellSlot::new(),
                CellSlot::new(),
            ],
            pending_path: None,
        }
    }

    #[napi]
    pub fn clear_regions(&mut self) {
        self.pending_path = None;
        self.inner.clear_regions();
    }

    #[napi]
    pub fn register_region(
        &mut self,
        rx: i32,
        ry: i32,
        index: Int32Array,
        bytes: Uint8Array,
    ) -> Result<()> {
        if index.len() != 65536 {
            return Err(Error::from_reason("region index must have 65536 entries"));
        }
        if bytes.len() > MAX_REGION_BYTES {
            return Err(Error::from_reason("region bytes exceed limit"));
        }
        let shared = intern_region_data(index.as_ref(), bytes.as_ref())?;
        self.inner
            .register_shared_region(rx, ry, shared)
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn register_missing_region(&mut self, rx: i32, ry: i32) -> Result<()> {
        self.inner
            .register_missing_region(rx, ry)
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn has_region_entry(&self, rx: i32, ry: i32) -> bool {
        self.inner.has_region_entry(rx, ry)
    }

    #[napi]
    pub fn clear_obstacles(&mut self) {
        self.inner.clear_obstacles();
    }

    #[napi]
    pub fn set_region_obstacles(
        &mut self,
        rx: i32,
        ry: i32,
        shape_types: Uint8Array,
        shape_f64: Float64Array,
        poly_xy: Float64Array,
    ) -> Result<()> {
        let count = shape_types.len();
        if count > MAX_OBSTACLES_PER_REGION {
            return Err(Error::from_reason("too many obstacles in region"));
        }
        if shape_f64.len()
            < count
                .checked_mul(7)
                .ok_or_else(|| Error::from_reason("shape_f64 overflow"))?
        {
            return Err(Error::from_reason("shape_f64 buffer too small"));
        }
        if poly_xy.len() % 2 != 0 {
            return Err(Error::from_reason("poly_xy length must be even"));
        }
        let total_poly_pts = poly_xy.len() / 2;
        let mut shapes = Vec::with_capacity(count);
        for i in 0..count {
            let off = i * 7;
            match shape_types[i] {
                0 => shapes.push(ObstacleShape::Circle {
                    x: shape_f64[off],
                    y: shape_f64[off + 1],
                    r_sq: shape_f64[off + 2],
                }),
                1 => {
                    let start = validate_nonneg_i32(shape_f64[off] as i32, "poly_start")? as usize;
                    let plen = validate_nonneg_i32(shape_f64[off + 1] as i32, "poly_len")? as usize;
                    if plen > MAX_POLYGON_POINTS || start.saturating_add(plen) > total_poly_pts {
                        return Err(Error::from_reason("polygon slice out of bounds"));
                    }
                    let mut pts = Vec::with_capacity(plen);
                    for p in 0..plen {
                        let po = (start + p) * 2;
                        pts.push((poly_xy[po], poly_xy[po + 1]));
                    }
                    shapes.push(ObstacleShape::Polygon {
                        points: pts,
                        min_x: shape_f64[off + 2],
                        max_x: shape_f64[off + 3],
                        min_y: shape_f64[off + 4],
                        max_y: shape_f64[off + 5],
                    });
                }
                2 => shapes.push(ObstacleShape::BoxDoor {
                    min_x: shape_f64[off],
                    max_x: shape_f64[off + 1],
                    min_y: shape_f64[off + 2],
                    max_y: shape_f64[off + 3],
                    door_wall: shape_f64[off + 4] as u8,
                    door_min: shape_f64[off + 5],
                    door_max: shape_f64[off + 6],
                }),
                3 => shapes.push(ObstacleShape::HorizWall {
                    y: shape_f64[off],
                    min_x: shape_f64[off + 1],
                    max_x: shape_f64[off + 2],
                    gate_x: shape_f64[off + 3],
                    half_gate: shape_f64[off + 4],
                }),
                4 => shapes.push(ObstacleShape::VertWall {
                    x: shape_f64[off],
                    min_y: shape_f64[off + 1],
                    max_y: shape_f64[off + 2],
                    gate_y: shape_f64[off + 3],
                    half_gate: shape_f64[off + 4],
                }),
                _ => return Err(Error::from_reason("unknown obstacle shape type")),
            }
        }
        self.inner
            .set_region_obstacles(rx, ry, shapes)
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn set_siege_castles(
        &mut self,
        castle_bounds: Float64Array,
        castle_door_counts: Uint32Array,
        door_f64: Float64Array,
    ) -> Result<()> {
        let n_castles = castle_door_counts.len();
        if n_castles > MAX_CASTLES {
            return Err(Error::from_reason("too many castles"));
        }
        if castle_bounds.len() < n_castles * 6 {
            return Err(Error::from_reason("castle_bounds too small"));
        }
        let mut total_doors: usize = 0;
        for i in 0..n_castles {
            let d = castle_door_counts[i] as usize;
            if d > MAX_DOORS_PER_CASTLE {
                return Err(Error::from_reason("too many doors in castle"));
            }
            total_doors = total_doors
                .checked_add(d)
                .ok_or_else(|| Error::from_reason("door count overflow"))?;
        }
        if door_f64.len() < total_doors * 12 {
            return Err(Error::from_reason("door_f64 too small"));
        }
        let mut castles = Vec::with_capacity(n_castles);
        let mut d_cursor = 0usize;
        for c in 0..n_castles {
            let bo = c * 6;
            let d_cnt = castle_door_counts[c] as usize;
            let mut doors = Vec::with_capacity(d_cnt);
            for _ in 0..d_cnt {
                let fo = d_cursor * 12;
                doors.push(CastleDoorPlane {
                    pos_x: door_f64[fo],
                    pos_y: door_f64[fo + 1],
                    pos_z: door_f64[fo + 2],
                    tx: door_f64[fo + 3],
                    ty: door_f64[fo + 4],
                    nx: door_f64[fo + 5],
                    ny: door_f64[fo + 6],
                    min_z: door_f64[fo + 7],
                    max_z: door_f64[fo + 8],
                    min_along: door_f64[fo + 9],
                    max_along: door_f64[fo + 10],
                    plane: door_f64[fo + 11],
                });
                d_cursor += 1;
            }
            castles.push(CastleBarriers {
                bounds: [
                    castle_bounds[bo],
                    castle_bounds[bo + 1],
                    castle_bounds[bo + 2],
                    castle_bounds[bo + 3],
                    castle_bounds[bo + 4],
                    castle_bounds[bo + 5],
                ],
                doors,
            });
        }
        self.inner
            .set_siege_castles(castles)
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn set_garden_of_eva_doors(&mut self, door_bounds: Float64Array) -> Result<()> {
        if door_bounds.len() % 6 != 0 {
            return Err(Error::from_reason("door_bounds length must be multiple of 6"));
        }
        let n = door_bounds.len() / 6;
        if n > MAX_GOE_DOORS {
            return Err(Error::from_reason("too many Garden of Eva doors"));
        }
        let mut doors = Vec::with_capacity(n);
        for i in 0..n {
            let o = i * 6;
            doors.push([
                door_bounds[o],
                door_bounds[o + 1],
                door_bounds[o + 2],
                door_bounds[o + 3],
                door_bounds[o + 4],
                door_bounds[o + 5],
            ]);
        }
        self.inner
            .set_garden_of_eva_doors(doors)
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn walk_straight(
        &mut self,
        coords_f64: Float64Array,
        garden_closed: bool,
        siege_masks: Int32Array,
        has_geo_hints: u32,
        mut out_i32: Int32Array,
        mut out_f64: Float64Array,
    ) -> Result<i32> {
        if coords_f64.len() < 6 || out_i32.len() < 2 || out_f64.len() < 1 {
            return Err(Error::from_reason("walk_straight buffers too small"));
        }
        let b = DynamicBarriers {
            garden_closed,
            siege_masks: &siege_masks,
        };
        match self.inner.walk_straight_with(
            coords_f64[0],
            coords_f64[1],
            coords_f64[2],
            coords_f64[3],
            coords_f64[4],
            coords_f64[5],
            b,
            (has_geo_hints & 1) != 0,
            (has_geo_hints & 2) != 0,
            &mut self.scratch[0],
        ) {
            WalkStraightOutcome::Result {
                reached,
                stop_cx,
                stop_cy,
                stop_cz,
            } => {
                out_i32[0] = stop_cx;
                out_i32[1] = stop_cy;
                out_f64[0] = stop_cz;
                Ok(if reached { 1 } else { 0 })
            }
            WalkStraightOutcome::NeedRegion(rx, ry) => {
                out_i32[0] = rx;
                out_i32[1] = ry;
                Ok(-2)
            }
        }
    }

    #[napi]
    pub fn has_line_of_sight(
        &mut self,
        coords_f64: Float64Array,
        garden_closed: bool,
        siege_masks: Int32Array,
        mut out_i32: Int32Array,
    ) -> Result<i32> {
        if coords_f64.len() < 6 || out_i32.len() < 2 {
            return Err(Error::from_reason("has_line_of_sight buffers too small"));
        }
        let b = DynamicBarriers {
            garden_closed,
            siege_masks: &siege_masks,
        };
        match self.inner.has_line_of_sight_with(
            coords_f64[0],
            coords_f64[1],
            coords_f64[2],
            coords_f64[3],
            coords_f64[4],
            coords_f64[5],
            b,
            &mut self.scratch,
        ) {
            LosOutcome::Result(vis) => Ok(if vis { 1 } else { 0 }),
            LosOutcome::NeedRegion(rx, ry) => {
                out_i32[0] = rx;
                out_i32[1] = ry;
                Ok(-2)
            }
        }
    }

    fn write_step_outcome(
        &mut self,
        outcome: StepFindPathOutcome,
        out_points: &mut Float64Array,
        out_meta: &mut Int32Array,
    ) -> i32 {
        match outcome {
            StepFindPathOutcome::Yielded => -3,
            StepFindPathOutcome::SessionInvalidated => -4,
            StepFindPathOutcome::Found {
                points,
                nodes_expanded,
            } => {
                let n = points.len();
                out_meta[0] = nodes_expanded.min(i32::MAX as u32) as i32;
                out_meta[1] = 2; // target_found=1, exhausted=0
                if out_points.len() < n * 3 {
                    out_meta[0] = n.min(i32::MAX as usize) as i32;
                    out_meta[1] = nodes_expanded.min(i32::MAX as u32) as i32;
                    self.pending_path = Some(points);
                    return -1;
                }
                for (i, (x, y, z)) in points.into_iter().enumerate() {
                    let o = i * 3;
                    out_points[o] = x;
                    out_points[o + 1] = y;
                    out_points[o + 2] = z;
                }
                n as i32
            }
            StepFindPathOutcome::NotFound {
                exhausted,
                target_found,
                nodes_expanded,
            } => {
                out_meta[0] = nodes_expanded.min(i32::MAX as u32) as i32;
                out_meta[1] = (if exhausted { 1 } else { 0 }) | (if target_found { 2 } else { 0 });
                0
            }
            StepFindPathOutcome::NeedRegion(rx, ry) => {
                out_meta[0] = rx;
                out_meta[1] = ry;
                -2
            }
        }
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn start_find_path(
        &mut self,
        coords_f64: Float64Array,
        opts_f64: Float64Array,
        opts_i32: Int32Array,
        garden_closed: bool,
        siege_masks: Int32Array,
        has_geo_hints: u32,
        mut out_points: Float64Array,
        mut out_meta: Int32Array,
    ) -> Result<i32> {
        self.pending_path = None;
        if coords_f64.len() < 6
            || opts_f64.len() < 3
            || opts_i32.len() < 2
            || out_meta.len() < 2
        {
            return Err(Error::from_reason("start_find_path parameter buffers too small"));
        }
        let max_nodes = if opts_i32[0] <= 0 {
            0
        } else {
            (opts_i32[0] as u32).min(MAX_ASTAR_NODES_CAP)
        };
        let opts = FindPathOptions {
            max_nodes,
            goal_radius: opts_f64[0],
            goal_z_tolerance: opts_f64[1],
            heuristic_weight: opts_f64[2],
            preserve_turns: opts_i32[1] != 0,
        };
        let b = DynamicBarriers {
            garden_closed,
            siege_masks: &siege_masks,
        };
        let outcome = self.inner.start_find_path(
            coords_f64[0],
            coords_f64[1],
            coords_f64[2],
            coords_f64[3],
            coords_f64[4],
            coords_f64[5],
            opts,
            b,
            (has_geo_hints & 1) != 0,
            (has_geo_hints & 2) != 0,
        );
        Ok(self.write_step_outcome(outcome, &mut out_points, &mut out_meta))
    }

    #[napi]
    pub fn step_find_path(
        &mut self,
        chunk_nodes: u32,
        garden_closed: bool,
        siege_masks: Int32Array,
        mut out_points: Float64Array,
        mut out_meta: Int32Array,
    ) -> Result<i32> {
        self.pending_path = None;
        if out_meta.len() < 2 {
            return Err(Error::from_reason("step_find_path out_meta too small"));
        }
        let b = DynamicBarriers {
            garden_closed,
            siege_masks: &siege_masks,
        };
        let outcome = self.inner.step_find_path(chunk_nodes, b);
        Ok(self.write_step_outcome(outcome, &mut out_points, &mut out_meta))
    }

    #[napi]
    pub fn cancel_find_path(&mut self) {
        self.pending_path = None;
        self.inner.cancel_find_path();
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn find_path(
        &mut self,
        coords_f64: Float64Array,
        opts_f64: Float64Array,
        opts_i32: Int32Array,
        garden_closed: bool,
        siege_masks: Int32Array,
        mut out_points: Float64Array,
        mut out_meta: Int32Array,
    ) -> Result<i32> {
        self.pending_path = None;
        if coords_f64.len() < 6
            || opts_f64.len() < 3
            || opts_i32.len() < 2
            || out_meta.len() < 2
        {
            return Err(Error::from_reason("find_path parameter buffers too small"));
        }
        let max_nodes = if opts_i32[0] <= 0 {
            0
        } else {
            (opts_i32[0] as u32).min(MAX_ASTAR_NODES_CAP)
        };
        let opts = FindPathOptions {
            max_nodes,
            goal_radius: opts_f64[0],
            goal_z_tolerance: opts_f64[1],
            heuristic_weight: opts_f64[2],
            preserve_turns: opts_i32[1] != 0,
        };
        let b = DynamicBarriers {
            garden_closed,
            siege_masks: &siege_masks,
        };
        match self.inner.find_path(
            coords_f64[0],
            coords_f64[1],
            coords_f64[2],
            coords_f64[3],
            coords_f64[4],
            coords_f64[5],
            opts,
            b,
        ) {
            FindPathOutcome::Found {
                points,
                nodes_expanded,
            } => {
                let n = points.len();
                out_meta[0] = nodes_expanded.min(i32::MAX as u32) as i32;
                out_meta[1] = 2;
                if out_points.len() < n * 3 {
                    out_meta[0] = n.min(i32::MAX as usize) as i32;
                    out_meta[1] = nodes_expanded.min(i32::MAX as u32) as i32;
                    self.pending_path = Some(points);
                    return Ok(-1);
                }
                for (i, (x, y, z)) in points.into_iter().enumerate() {
                    let o = i * 3;
                    out_points[o] = x;
                    out_points[o + 1] = y;
                    out_points[o + 2] = z;
                }
                Ok(n as i32)
            }
            FindPathOutcome::NotFound {
                exhausted,
                target_found,
                nodes_expanded,
            } => {
                out_meta[0] = nodes_expanded.min(i32::MAX as u32) as i32;
                out_meta[1] = (if exhausted { 1 } else { 0 }) | (if target_found { 2 } else { 0 });
                Ok(0)
            }
            FindPathOutcome::NeedRegion(rx, ry) => {
                out_meta[0] = rx;
                out_meta[1] = ry;
                Ok(-2)
            }
        }
    }

    #[napi]
    pub fn drain_pending_path(&mut self, mut out_points: Float64Array) -> Result<i32> {
        let Some(points) = self.pending_path.take() else {
            return Ok(0);
        };
        let n = points.len();
        if out_points.len() < n * 3 {
            self.pending_path = Some(points);
            return Ok(-1);
        }
        for (i, (x, y, z)) in points.into_iter().enumerate() {
            let o = i * 3;
            out_points[o] = x;
            out_points[o + 1] = y;
            out_points[o + 2] = z;
        }
        Ok(n as i32)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn find_nearby_field_posts(
        &mut self,
        params_f64: Float64Array,
        areas_f64: Float64Array,
        garden_closed: bool,
        siege_masks: Int32Array,
        max_visited: u32,
        mut out_points: Float64Array,
        mut out_meta: Int32Array,
    ) -> Result<i32> {
        self.pending_path = None;
        if params_f64.len() < 5 || out_meta.len() < 2 {
            return Err(Error::from_reason("find_nearby_field_posts parameter buffers too small"));
        }
        let mut areas = Vec::new();
        let mut cursor = 0usize;
        while cursor < areas_f64.len() {
            if cursor + 7 > areas_f64.len() || areas.len() >= 256 {
                return Err(Error::from_reason("invalid zone area encoding"));
            }
            let min_x = areas_f64[cursor];
            let min_y = areas_f64[cursor + 1];
            let min_z = areas_f64[cursor + 2];
            let max_x = areas_f64[cursor + 3];
            let max_y = areas_f64[cursor + 4];
            let max_z = areas_f64[cursor + 5];
            let pt_count_f = areas_f64[cursor + 6];
            let Some(pt_count_u64) = exact_u64(pt_count_f) else {
                return Err(Error::from_reason("invalid zone polygon point count"));
            };
            if pt_count_u64 > 1024 {
                return Err(Error::from_reason("zone polygon point count exceeds limit"));
            }
            let pt_count = pt_count_u64 as usize;
            cursor += 7;
            if cursor + pt_count * 2 > areas_f64.len() {
                return Err(Error::from_reason("truncated zone polygon coordinates"));
            }
            let mut points = Vec::with_capacity(pt_count);
            for _ in 0..pt_count {
                points.push([areas_f64[cursor], areas_f64[cursor + 1]]);
                cursor += 2;
            }
            areas.push(l2_spatial_core::ZoneArea {
                min_x,
                min_y,
                min_z,
                max_x,
                max_y,
                max_z,
                points,
            });
        }
        let b = DynamicBarriers {
            garden_closed,
            siege_masks: &siege_masks,
        };
        match self.inner.find_nearby_field_posts(
            params_f64[0],
            params_f64[1],
            params_f64[2],
            params_f64[3],
            params_f64[4],
            &areas,
            b,
            max_visited as usize,
        ) {
            NearbyPostsOutcome::Found(points) => {
                let n = points.len();
                out_meta[0] = n.min(i32::MAX as usize) as i32;
                out_meta[1] = 0;
                if out_points.len() < n * 3 {
                    self.pending_path = Some(points);
                    return Ok(-1);
                }
                for (i, (x, y, z)) in points.into_iter().enumerate() {
                    let o = i * 3;
                    out_points[o] = x;
                    out_points[o + 1] = y;
                    out_points[o + 2] = z;
                }
                Ok(n as i32)
            }
            NearbyPostsOutcome::NeedRegion(rx, ry) => {
                out_meta[0] = rx;
                out_meta[1] = ry;
                Ok(-2)
            }
        }
    }
}

#[napi]
pub fn c4_base_stat_mod(stat_kind: u32, stat_val: f64) -> f64 {
    l2_c4_rules_core::base_stat_mod_f64(stat_kind.min(255) as u8, stat_val)
}

#[napi]
pub fn c4_clamp_crit_rate(val: f64) -> f64 {
    if val.is_nan() {
        return 0.0;
    }
    val.clamp(0.0, l2_c4_rules_core::MAX_CRIT_RATE as f64)
}

#[napi]
pub fn c4_clamp_patk_spd(val: f64) -> f64 {
    if val.is_nan() {
        return 1.0;
    }
    val.clamp(1.0, l2_c4_rules_core::MAX_PATK_SPD as f64)
}

#[napi]
pub fn c4_clamp_cast_spd(val: f64) -> f64 {
    if val.is_nan() {
        return 1.0;
    }
    val.clamp(1.0, l2_c4_rules_core::MAX_CAST_SPD as f64)
}

#[napi]
pub fn c4_clamp_run_spd(val: f64) -> f64 {
    if val.is_nan() {
        return 0.0;
    }
    val.clamp(0.0, l2_c4_rules_core::MAX_RUN_SPD as f64)
}

#[napi]
pub fn c4_is_magic_weapon(item_id: u32, kind_id: u32, patk: f64, matk: f64) -> bool {
    l2_c4_rules_core::is_magic_weapon(item_id, kind_id.min(255) as u8, patk, matk)
}

#[napi]
pub fn c4_enchant_stat_bonus(
    is_weapon: bool,
    is_patk: bool,
    item_id: u32,
    kind_id: u32,
    slot: u32,
    grade_id: u32,
    enchant_level: i32,
    patk: f64,
    matk: f64,
) -> i32 {
    l2_c4_rules_core::enchant_stat_bonus(
        is_weapon,
        is_patk,
        item_id,
        kind_id.min(255) as u8,
        slot,
        grade_id.min(255) as u8,
        enchant_level,
        patk,
        matk,
    )
}

#[napi]
pub fn c4_default_weapon_enchant_chance(is_magic_weapon: bool) -> u32 {
    l2_c4_rules_core::default_weapon_enchant_chance_pct(is_magic_weapon)
}

#[napi]
pub fn c4_death_exp_loss_bps(level: u32, quarter_penalty: bool) -> u32 {
    l2_c4_rules_core::death_exp_loss_bps(level, quarter_penalty)
}

#[napi]
pub fn c4_calc_resurrect_restore_pct(base_power: f64, caster_wit: i32) -> f64 {
    l2_c4_rules_core::calc_resurrect_restore_pct(base_power, caster_wit)
}

#[napi]
pub fn c4_calc_skill_effect_success_rate(
    params: Float64Array,
    flags: u32,
    resist_stat: u32,
    target_base_stat: i32,
) -> Result<f64> {
    if params.len() < 8 {
        return Err(Error::from_reason("params must have length >= 8"));
    }
    let magic = (flags & 1) != 0;
    let soulshot = (flags & 2) != 0;
    let spiritshot = (flags & 4) != 0;
    let blessed_spiritshot = (flags & 8) != 0;
    Ok(l2_c4_rules_core::calc_skill_effect_success_rate(
        params[0],
        magic,
        params[1],
        params[2],
        soulshot,
        spiritshot,
        blessed_spiritshot,
        params[3],
        params[4],
        params[5],
        params[6],
        params[7],
        resist_stat.min(255) as u8,
        target_base_stat,
    ))
}

#[napi]
pub fn c4_calc_magic_success_rate(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
) -> f64 {
    l2_c4_rules_core::calc_magic_success_rate(
        attacker_level,
        target_level,
        magic_level,
        level_depend,
    )
}

#[napi]
pub fn c4_magic_resist_outcome(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
    roll1_unit: f64,
    roll2_unit: f64,
) -> u32 {
    l2_c4_rules_core::magic_resist_outcome(
        attacker_level,
        target_level,
        magic_level,
        level_depend,
        roll1_unit,
        roll2_unit,
    ) as u32
}

#[napi]
pub fn c4_weight_penalty_grade(load: f64, max_load: f64) -> u32 {
    if load.is_nan() || max_load.is_nan() || load <= 0.0 || max_load <= 0.0 {
        return 0;
    }
    if max_load.is_infinite() {
        return 0;
    }
    if load.is_infinite() {
        return 4;
    }
    const MAX_EXACT_INT: f64 = 9_007_199_254_740_991.0; // 2^53 - 1
    if load.fract() == 0.0 && max_load.fract() == 0.0 && load <= MAX_EXACT_INT && max_load <= MAX_EXACT_INT {
        return l2_c4_rules_core::weight_penalty_grade(load as u64, max_load as u64) as u32;
    }
    let ratio = load / max_load;
    if !ratio.is_finite() || ratio >= 1.0 {
        return 4;
    }
    // SCALE divisible by 2, 3, and 5 at ~1-ULP granularity so exact C4 thresholds
    // (1/2, 2/3, 4/5) snap cleanly without rounding sub-threshold floats upward.
    const SCALE: u64 = 3_000_000_000_000_000;
    let scaled_load = ((ratio * (SCALE as f64)).round().max(0.0) as u64).min(SCALE - 1);
    l2_c4_rules_core::weight_penalty_grade(scaled_load, SCALE) as u32
}

#[napi]
pub fn c4_servitor_exp_penalty_pct(skill_id: u32) -> u32 {
    l2_c4_rules_core::servitor_exp_penalty_pct(skill_id) as u32
}

#[napi]
pub fn c4_henna_slots(lineage_len: u32) -> u32 {
    l2_c4_rules_core::henna_slots_for_lineage_len(lineage_len) as u32
}

#[napi]
pub fn c4_henna_cancel_fee(wear_fee: f64) -> f64 {
    if !wear_fee.is_finite() || wear_fee <= 0.0 {
        return 0.0;
    }
    let fee = wear_fee.min(u64::MAX as f64) as u64;
    l2_c4_rules_core::henna_cancel_fee(fee) as f64
}

#[napi]
pub fn c4_raid_curse_applies(attacker_level: i32, boss_level: i32) -> bool {
    l2_c4_rules_core::raid_curse_applies(attacker_level, boss_level)
}

#[napi]
pub fn c4_npc_buy_price(base_price: f64) -> f64 {
    if !base_price.is_finite() || base_price <= 0.0 {
        return 0.0;
    }
    let bp = base_price.floor().min(i64::MAX as f64) as i64;
    l2_c4_rules_core::npc_buy_price(bp) as f64
}

#[inline]
fn exact_u64(val: f64) -> Option<u64> {
    const MAX_SAFE: f64 = 9_007_199_254_740_991.0; // 2^53 - 1
    if !val.is_finite() || val < 0.0 || val > MAX_SAFE || val.fract() != 0.0 {
        return None;
    }
    Some(val as u64)
}

#[inline]
fn exact_u16(val: f64) -> Option<u16> {
    let v = exact_u64(val)?;
    u16::try_from(v).ok()
}

#[napi]
pub fn eco_transfer_adena(from_adena: f64, to_adena: f64, amount: f64) -> Option<Vec<f64>> {
    let from = exact_u64(from_adena)?;
    let to = exact_u64(to_adena)?;
    let amt = exact_u64(amount)?;
    let pair = l2_economy_verified::transfer_adena(from, to, amt)?;
    Some(vec![pair.from_adena as f64, pair.to_adena as f64])
}

#[napi]
pub fn eco_split_stack(current: f64, take: f64) -> Option<Vec<f64>> {
    let cur = exact_u64(current)?;
    let t = exact_u64(take)?;
    let pair = l2_economy_verified::split_stack(cur, t)?;
    Some(vec![pair.first as f64, pair.second as f64])
}

#[napi]
pub fn eco_merge_stacks(dst: f64, src: f64, max_stack: f64) -> Option<Vec<f64>> {
    let d = exact_u64(dst)?;
    let s = exact_u64(src)?;
    let m = exact_u64(max_stack)?;
    let pair = l2_economy_verified::merge_stacks(d, s, m)?;
    Some(vec![pair.first as f64, pair.second as f64])
}

#[napi]
pub fn eco_warehouse_deposit_fee(slot_count: f64) -> Option<f64> {
    let slots = exact_u64(slot_count)?;
    l2_economy_verified::warehouse_deposit_fee(slots).map(|fee| fee as f64)
}

#[napi]
pub fn eco_warehouse_deposit(
    inv_adena: f64,
    wh_adena: f64,
    inv_item: f64,
    wh_item: f64,
    item_count: f64,
    fee: f64,
) -> Option<Vec<f64>> {
    let st = l2_economy_verified::WarehouseState {
        inv_adena: exact_u64(inv_adena)?,
        wh_adena: exact_u64(wh_adena)?,
        inv_item: exact_u64(inv_item)?,
        wh_item: exact_u64(wh_item)?,
    };
    let count = exact_u64(item_count)?;
    let fee_u64 = exact_u64(fee)?;
    let out = l2_economy_verified::warehouse_deposit(st, count, fee_u64)?;
    Some(vec![
        out.inv_adena as f64,
        out.wh_adena as f64,
        out.inv_item as f64,
        out.wh_item as f64,
    ])
}

#[napi]
pub fn eco_warehouse_withdraw(
    inv_adena: f64,
    wh_adena: f64,
    inv_item: f64,
    wh_item: f64,
    item_count: f64,
) -> Option<Vec<f64>> {
    let st = l2_economy_verified::WarehouseState {
        inv_adena: exact_u64(inv_adena)?,
        wh_adena: exact_u64(wh_adena)?,
        inv_item: exact_u64(inv_item)?,
        wh_item: exact_u64(wh_item)?,
    };
    let count = exact_u64(item_count)?;
    let out = l2_economy_verified::warehouse_withdraw(st, count)?;
    Some(vec![
        out.inv_adena as f64,
        out.wh_adena as f64,
        out.inv_item as f64,
        out.wh_item as f64,
    ])
}

#[napi]
pub fn eco_apply_enchant(
    level: f64,
    safe_level: f64,
    max_level: f64,
    success: bool,
    blessed: bool,
) -> Option<Vec<u32>> {
    let lv = exact_u16(level)?;
    let safe = exact_u16(safe_level)?;
    let max_lv = exact_u16(max_level)?;
    let out = l2_economy_verified::apply_enchant(lv, safe, max_lv, success, blessed)?;
    Some(vec![out.level as u32, if out.broken { 1 } else { 0 }])
}

#[napi]
pub fn eco_siege_mass_teleporter_delay_ms(all_life_towers_dead: bool) -> f64 {
    l2_economy_verified::siege_mass_teleporter_delay_ms(all_life_towers_dead) as f64
}

#[napi]
pub struct NativeSimClock {
    inner: l2_sim_clock::VirtualClock,
}

#[napi]
impl NativeSimClock {
    #[napi(constructor)]
    pub fn new(start_ms: f64) -> Result<Self> {
        let start = exact_u64(start_ms)
            .ok_or_else(|| Error::from_reason("start_ms must be a safe non-negative integer"))?;
        Ok(Self {
            inner: l2_sim_clock::VirtualClock::new(start),
        })
    }

    #[napi]
    pub fn now_ms(&self) -> f64 {
        use l2_sim_clock::SimClock;
        self.inner.now_ms() as f64
    }

    #[napi]
    pub fn current_tick(&self) -> f64 {
        use l2_sim_clock::SimClock;
        self.inner.current_tick() as f64
    }

    #[napi]
    pub fn advance_tick(&mut self, dt_ms: f64) -> Result<f64> {
        use l2_sim_clock::SimClock;
        let dt = exact_u64(dt_ms)
            .ok_or_else(|| Error::from_reason("dt_ms must be a safe non-negative integer"))?;
        if self.inner.now_ms().checked_add(dt).is_none_or(|next| next > MAX_SAFE_INT) {
            return Err(Error::from_reason("clock advance exceeds JS safe integer range"));
        }
        self.inner.advance_tick(dt);
        Ok(self.inner.now_ms() as f64)
    }

    #[napi]
    pub fn set_now_ms(&mut self, now_ms: f64) -> Result<()> {
        let now = exact_u64(now_ms)
            .ok_or_else(|| Error::from_reason("now_ms must be a safe non-negative integer"))?;
        self.inner.set_now_ms(now);
        Ok(())
    }
}

#[napi]
pub struct NativeSimRng {
    inner: l2_sim_clock::SimRng,
}

#[napi]
impl NativeSimRng {
    #[napi(constructor)]
    pub fn new(seed_lo: u32, seed_hi: u32) -> Self {
        let seed = ((seed_hi as u64) << 32) | (seed_lo as u64);
        Self {
            inner: l2_sim_clock::SimRng::from_seed(seed),
        }
    }

    #[napi]
    pub fn next_float(&mut self) -> f64 {
        self.inner.next_f64()
    }

    #[napi]
    pub fn range_u32(&mut self, low: u32, high_exclusive: u32) -> u32 {
        self.inner.range_u64(low as u64, high_exclusive as u64) as u32
    }
}

#[napi]
pub struct NativeTimingWheel {
    inner: l2_sim_clock::TimingWheel,
}

#[napi]
impl NativeTimingWheel {
    #[napi(constructor)]
    pub fn new(start_ms: f64) -> Result<Self> {
        let start = exact_u64(start_ms)
            .ok_or_else(|| Error::from_reason("start_ms must be a safe non-negative integer"))?;
        Ok(Self {
            inner: l2_sim_clock::TimingWheel::new(start),
        })
    }

    #[napi]
    pub fn now_ms(&self) -> f64 {
        self.inner.now_ms() as f64
    }

    #[napi]
    pub fn pending_count(&self) -> u32 {
        self.inner.pending_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn next_deadline_ms(&self) -> Option<f64> {
        self.inner.next_deadline_ms().map(|d| d as f64)
    }

    #[napi]
    pub fn schedule(&mut self, delay_ms: f64, token: f64) -> Result<f64> {
        let delay = exact_u64(delay_ms)
            .ok_or_else(|| Error::from_reason("delay_ms must be a safe non-negative integer"))?;
        let tok = exact_u64(token)
            .ok_or_else(|| Error::from_reason("token must be a safe non-negative integer"))?;
        if self.inner.now_ms().checked_add(delay).is_none_or(|d| d > MAX_SAFE_INT) {
            return Err(Error::from_reason("timer deadline exceeds JS safe integer range"));
        }
        Ok(self.inner.schedule(delay, tok) as f64)
    }

    #[napi]
    pub fn cancel(&mut self, timer_id: f64) -> bool {
        match exact_u64(timer_id) {
            Some(id) => self.inner.cancel(id),
            None => false,
        }
    }

    #[napi]
    pub fn advance_to(&mut self, target_ms: f64) -> Result<Vec<f64>> {
        let target = exact_u64(target_ms)
            .ok_or_else(|| Error::from_reason("target_ms must be a safe non-negative integer"))?;
        Ok(self
            .inner
            .advance_to(target)
            .into_iter()
            .map(|t| t as f64)
            .collect())
    }
}

// ============================================================================
// Wave 7A: Spatial & 2.5D Siege Flow-Field Bindings (l2-spatial-core)
// ============================================================================

fn exact_u32(val: f64) -> Option<u32> {
    if !val.is_finite() || val < 0.0 || val > u32::MAX as f64 || val.fract() != 0.0 {
        return None;
    }
    Some(val as u32)
}

#[napi]
pub struct NativeSpatialGrid {
    inner: l2_spatial_core::SpatialGrid2D,
}

#[napi]
impl NativeSpatialGrid {
    #[napi(constructor)]
    pub fn new(cell_size: f64) -> Result<Self> {
        let inner = l2_spatial_core::SpatialGrid2D::new(cell_size)
            .map_err(Error::from_reason)?;
        Ok(Self { inner })
    }

    #[napi]
    pub fn len(&self) -> u32 {
        self.inner.len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn upsert(&mut self, id: f64, x: f64, y: f64) -> bool {
        let Some(id) = exact_u32(id) else {
            return false;
        };
        self.inner.upsert(id, x, y)
    }

    #[napi]
    pub fn remove(&mut self, id: f64) -> bool {
        let Some(id) = exact_u32(id) else {
            return false;
        };
        self.inner.remove(id)
    }

    #[napi]
    pub fn query_radius(&self, x: f64, y: f64, radius: f64) -> Uint32Array {
        Uint32Array::new(self.inner.query_radius(x, y, radius))
    }

    #[napi]
    pub fn query_3x3_ids(&self, x: f64, y: f64) -> Uint32Array {
        Uint32Array::new(self.inner.query_3x3_ids(x, y))
    }
}

#[napi]
pub struct NativeAdaptiveSpatialIndex {
    inner: l2_spatial_core::AdaptiveSpatialIndex,
}

#[napi]
impl NativeAdaptiveSpatialIndex {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: l2_spatial_core::AdaptiveSpatialIndex::new(),
        }
    }

    #[napi]
    pub fn len(&self) -> u32 {
        self.inner.len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn uses_morton(&self) -> bool {
        self.inner.uses_morton()
    }

    #[napi]
    pub fn rebuild(&mut self, ids: Uint32Array, xs: Float64Array, ys: Float64Array) -> Result<u32> {
        let valid = self
            .inner
            .rebuild(&ids, &xs, &ys)
            .map_err(Error::from_reason)?;
        Ok(valid.min(u32::MAX as usize) as u32)
    }

    #[napi]
    pub fn query_radius(&self, x: f64, y: f64, radius: f64) -> Uint32Array {
        let mut out = Vec::new();
        self.inner.query_radius_into(x, y, radius, &mut out);
        Uint32Array::new(out)
    }

    #[napi]
    pub fn query_nearest(&self, x: f64, y: f64, max_radius: f64) -> Option<Vec<f64>> {
        self.inner
            .query_nearest(x, y, max_radius)
            .map(|(id, dist)| vec![id as f64, dist])
    }
}

#[napi]
pub struct NativeFlowField25D {
    inner: l2_spatial_core::FlowField25D,
}

#[napi]
impl NativeFlowField25D {
    #[napi(constructor)]
    pub fn new(width: f64, height: f64, layers: f64, nswe: Uint8Array) -> Result<Self> {
        let (Some(width), Some(height), Some(layers)) =
            (exact_u32(width), exact_u32(height), exact_u32(layers))
        else {
            return Err(Error::from_reason(
                "FlowField25D dimensions must be positive 32-bit integers",
            ));
        };
        let inner = l2_spatial_core::FlowField25D::new(
            width as usize,
            height as usize,
            layers as usize,
            nswe.to_vec(),
        )
        .map_err(Error::from_reason)?;
        Ok(Self { inner })
    }

    #[napi]
    pub fn set_blocked(&mut self, layer: f64, x: f64, y: f64, is_blocked: bool) -> bool {
        let (Some(layer), Some(x), Some(y)) = (exact_u32(layer), exact_u32(x), exact_u32(y)) else {
            return false;
        };
        self.inner
            .set_blocked(layer as usize, x as usize, y as usize, is_blocked)
    }

    #[napi]
    pub fn recompute(&mut self, goal_layer: f64, goal_x: f64, goal_y: f64) -> Result<u32> {
        let (Some(goal_layer), Some(goal_x), Some(goal_y)) = (
            exact_u32(goal_layer),
            exact_u32(goal_x),
            exact_u32(goal_y),
        ) else {
            return Err(Error::from_reason(
                "FlowField25D goal coordinates must be non-negative 32-bit integers",
            ));
        };
        let reachable = self
            .inner
            .recompute(goal_layer as usize, goal_x as usize, goal_y as usize)
            .map_err(Error::from_reason)?;
        Ok(reachable.min(u32::MAX as usize) as u32)
    }

    #[napi]
    pub fn sample(&self, layer: f64, x: f64, y: f64) -> Option<Vec<i32>> {
        let (Some(layer), Some(x), Some(y)) = (exact_u32(layer), exact_u32(x), exact_u32(y)) else {
            return None;
        };
        self.inner
            .sample(layer as usize, x as usize, y as usize)
            .map(|(dx, dy, dl, dist)| vec![dx as i32, dy as i32, dl as i32, dist as i32])
    }
}

fn exact_i32(val: f64) -> Option<i32> {
    if !val.is_finite() || val < i32::MIN as f64 || val > i32::MAX as f64 || val.fract() != 0.0 {
        return None;
    }
    Some(val as i32)
}

fn exact_u8(val: f64) -> Option<u8> {
    if !val.is_finite() || val < 0.0 || val > u8::MAX as f64 || val.fract() != 0.0 {
        return None;
    }
    Some(val as u8)
}

#[inline]
fn exact_bool(val: f64) -> bool {
    val.is_finite() && val != 0.0
}

fn decode_combat_view(slice: &[f64]) -> l2_matchup_core::CombatView {
    l2_matchup_core::CombatView {
        p_atk: slice[0],
        p_atk_rnd: slice[1],
        m_atk: slice[2],
        crit_rate: slice[3],
        crit_damage_mul: slice[4],
        crit_damage_add: slice[5],
        m_crit_rate: slice[6],
        p_def: slice[7],
        m_def: slice[8],
        shield_p_def: slice[9],
        shield_rate: slice[10],
        dex: slice[11],
    }
}

fn decode_bot_spec(
    bot_f64: &[f64],
    skills_f64: &[f64],
    pet_f64: &[f64],
) -> Result<l2_spot_eval_core::BotCombatSpec> {
    if bot_f64.len() < 45 {
        return Err(Error::from_reason("bot_f64 must have length >= 45"));
    }
    if skills_f64.len() % 12 != 0 {
        return Err(Error::from_reason("skills_f64 length must be a multiple of 12"));
    }
    let skill_count = skills_f64.len() / 12;
    if skill_count > l2_spot_eval_core::MAX_SIM_SKILLS {
        return Err(Error::from_reason("skills_f64 exceeds MAX_SIM_SKILLS"));
    }
    let Some(flags) = exact_u32(bot_f64[35]) else {
        return Err(Error::from_reason("bot_f64[35] flags must be an exact u32"));
    };
    let shot_mode = ((flags >> 3) & 0x3) as u8;
    if shot_mode > l2_spot_eval_core::SHOT_BLESSED {
        return Err(Error::from_reason("bot_f64[35] shot_mode must be 0, 1, or 2"));
    }
    let Some(weapon_vuln_idx) = exact_u8(bot_f64[37]) else {
        return Err(Error::from_reason("bot_f64[37] weapon_vuln_idx must be an exact u8"));
    };
    let mut skills = Vec::with_capacity(skill_count);
    for chunk in skills_f64.chunks_exact(12) {
        let Some(sf) = exact_u32(chunk[0]) else {
            return Err(Error::from_reason("skills_f64 flags must be an exact u32"));
        };
        let Some(vuln_idx) = exact_u8(chunk[1]) else {
            return Err(Error::from_reason("skills_f64 vuln_idx must be an exact u8"));
        };
        skills.push(l2_spot_eval_core::SimSkill {
            magic: (sf & 1) != 0,
            blow: (sf & 2) != 0,
            area: (sf & 4) != 0,
            undead_only: (sf & 8) != 0,
            rolls_magic_level: (sf & 16) != 0,
            vuln_idx,
            power: chunk[2],
            mp_cost: chunk[3],
            cast_ms: chunk[4],
            reuse_ms: chunk[5],
            skill_crit_rate: chunk[6],
            blow_land_chance: chunk[7],
            magic_level: chunk[8],
            level_depend: chunk[9],
            drain_ratio: chunk[10],
            shots_per_cast: chunk[11],
        });
    }
    let pet = if pet_f64.is_empty() {
        None
    } else if pet_f64.len() >= 33 {
        Some(l2_spot_eval_core::PetSpec {
            attacker: decode_combat_view(&pet_f64[0..12]),
            defender: decode_combat_view(&pet_f64[12..24]),
            max_hp: pet_f64[24],
            accuracy: pet_f64[25],
            evasion: pet_f64[26],
            swing_ms: pet_f64[27],
            heal_amount: pet_f64[28],
            heal_mp: pet_f64[29],
            heal_cast_ms: pet_f64[30],
            heal_reuse_ms: pet_f64[31],
            tanks_pull: exact_bool(pet_f64[32]),
        })
    } else {
        return Err(Error::from_reason("pet_f64 must be empty or have length >= 33"));
    };

    let is_mage = (flags & 4) != 0;
    let (use_soulshot, use_spiritshot, use_blessed) = if (flags & 32) != 0 {
        ((flags & 64) != 0, (flags & 128) != 0, (flags & 256) != 0)
    } else {
        (
            !is_mage && shot_mode >= l2_spot_eval_core::SHOT_PLAIN,
            is_mage && shot_mode == l2_spot_eval_core::SHOT_PLAIN,
            is_mage && shot_mode == l2_spot_eval_core::SHOT_BLESSED,
        )
    };
    let reach = bot_f64.get(45).copied().unwrap_or(40.0);
    let absorb_dam = bot_f64.get(46).copied().unwrap_or(0.0);

    Ok(l2_spot_eval_core::BotCombatSpec {
        attacker: decode_combat_view(&bot_f64[0..12]),
        defender: decode_combat_view(&bot_f64[12..24]),
        level: bot_f64[24],
        max_hp: bot_f64[25],
        max_mp: bot_f64[26],
        accuracy: bot_f64[27],
        evasion: bot_f64[28],
        normal_swing_ms: bot_f64[29],
        normal_mp_per_swing: bot_f64[30],
        hp_regen_stand_per_s: bot_f64[31],
        mp_regen_stand_per_s: bot_f64[32],
        hp_regen_sit_per_s: bot_f64[33],
        mp_regen_sit_per_s: bot_f64[34],
        sits_for_mana: (flags & 1) != 0,
        is_bow: (flags & 2) != 0,
        is_mage,
        shot_mode,
        use_soulshot,
        use_spiritshot,
        use_blessed,
        shots_per_hit: bot_f64[36],
        weapon_vuln_idx,
        reflect_dam: bot_f64[38],
        reach,
        absorb_dam,
        undead_damage_mul: bot_f64[39],
        potion_heal: bot_f64[40],
        potion_threshold_ratio: bot_f64[41],
        potion_cooldown_s: bot_f64[42],
        buff_mp_per_hour: bot_f64[43],
        buff_time_s_per_hour: bot_f64[44],
        skills,
        pet,
    })
}

fn decode_mob_spec(mob_f64: &[f64]) -> Result<l2_spot_eval_core::MobSpec> {
    if mob_f64.len() < 51 {
        return Err(Error::from_reason("mob_f64 must have length >= 51"));
    }
    let mut vuln = [1.0f64; l2_matchup_core::NUM_VULNS];
    vuln.copy_from_slice(&mob_f64[24..33]);
    let Some(mf) = exact_u32(mob_f64[39]) else {
        return Err(Error::from_reason("mob_f64[39] flags must be an exact u32"));
    };
    let Some(npc_id) = exact_u32(mob_f64[33]) else {
        return Err(Error::from_reason("mob_f64[33] npc_id must be an exact u32"));
    };
    let Some(pull_size) = exact_u16(mob_f64[50]) else {
        return Err(Error::from_reason("mob_f64[50] pull_size must be an exact u16"));
    };
    Ok(l2_spot_eval_core::MobSpec {
        attacker: decode_combat_view(&mob_f64[0..12]),
        defender: decode_combat_view(&mob_f64[12..24]),
        vuln,
        npc_id,
        level: mob_f64[34],
        max_hp: mob_f64[35],
        accuracy: mob_f64[36],
        evasion: mob_f64[37],
        melee_ms: mob_f64[38],
        is_bow: (mf & 1) != 0,
        undead: (mf & 2) != 0,
        melee_only: (mf & 4) != 0,
        atk_radius: mob_f64.get(51).copied().unwrap_or(40.0),
        run_spd: mob_f64.get(52).copied().unwrap_or(0.0),
        spell_share: mob_f64[40],
        spell_power: mob_f64[41],
        spell_cast_ms: mob_f64[42],
        spell_magic_level: mob_f64[43],
        spell_level_depend: mob_f64[44],
        exp: mob_f64[45],
        sp: mob_f64[46],
        adena_avg: mob_f64[47],
        loot_avg: mob_f64[48],
        spawn_cap_kph: mob_f64[49],
        pull_size,
    })
}

fn encode_fight_result(res: l2_spot_eval_core::FightEvalResult) -> Float64Array {
    Float64Array::new(vec![
        res.kph,
        res.busy_share,
        res.deaths_per_hour,
        res.fight_s,
        res.rest_s,
        res.taken_per_kill,
        res.spell_taken_per_kill,
        res.hp_lost_per_kill,
        res.mp_lost_per_kill,
        res.shots_per_kill,
        res.potions_per_kill,
        res.exp_per_hour,
        res.sp_per_hour,
        res.adena_per_hour,
        res.loot_per_hour,
        if res.survived { 1.0 } else { 0.0 },
    ])
}

fn decode_drop_streams(streams_f64: &[f64]) -> Result<Vec<l2_spot_eval_core::DropStream>> {
    if streams_f64.len() % 3 != 0 {
        return Err(Error::from_reason("streams_f64 length must be a multiple of 3"));
    }
    let count = (streams_f64.len() / 3).min(l2_spot_eval_core::MAX_DROP_STREAMS);
    let mut out = Vec::with_capacity(count);
    for chunk in streams_f64.chunks_exact(3).take(count) {
        out.push(l2_spot_eval_core::DropStream {
            chance_per_kill: chunk[0],
            stackable: exact_bool(chunk[1]),
            is_spoil: exact_bool(chunk[2]),
        });
    }
    Ok(out)
}

const MAX_SPOT_EVAL_KITS: usize = 4096;

#[napi]
pub struct NativeSpotEvalEngine {
    cache: l2_spot_eval_core::SpotEvalCache,
    kits: HashMap<u32, l2_spot_eval_core::BotKitSpec>,
    kit_order: VecDeque<u32>,
    mobs: HashMap<u32, l2_spot_eval_core::MobCatalogRecord>,
}

#[napi]
impl NativeSpotEvalEngine {
    #[napi(constructor)]
    pub fn new(max_cache_entries: f64) -> Result<Self> {
        let Some(cap) = exact_u32(max_cache_entries) else {
            return Err(Error::from_reason(
                "max_cache_entries must be a positive 32-bit integer",
            ));
        };
        if cap == 0 {
            return Err(Error::from_reason(
                "max_cache_entries must be a positive 32-bit integer",
            ));
        }
        Ok(Self {
            cache: l2_spot_eval_core::SpotEvalCache::new(cap as usize),
            kits: HashMap::with_capacity(64),
            kit_order: VecDeque::with_capacity(64),
            mobs: HashMap::with_capacity(512),
        })
    }

    #[napi]
    pub fn cache_len(&self) -> u32 {
        self.cache.len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn cache_stats(&self) -> Vec<f64> {
        let (h, m, e) = self.cache.stats();
        vec![h as f64, m as f64, e as f64]
    }

    #[napi]
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.kits.clear();
        self.kit_order.clear();
        self.mobs.clear();
    }

    #[napi]
    pub fn has_bot_kit(&self, kit_id: u32) -> bool {
        self.kits.contains_key(&kit_id)
    }

    #[napi]
    pub fn register_bot_kit(
        &mut self,
        kit_id: u32,
        bot_f64: Float64Array,
        skills_f64: Float64Array,
        pet_f64: Float64Array,
        extra_f64: Float64Array,
    ) -> Result<()> {
        if extra_f64.len() < 9 {
            return Err(Error::from_reason("extra_f64 must have length >= 9"));
        }
        let bot = decode_bot_spec(&bot_f64, &skills_f64, &pet_f64)?;
        let fin_nonneg = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        let fin_clamp = |v: f64, lo: f64, hi: f64, fb: f64| {
            if v.is_finite() { v.clamp(lo, hi) } else { fb }
        };
        let sh_amount = extra_f64[4];
        let self_heal = if sh_amount.is_finite() && sh_amount > 0.0 {
            Some(l2_spot_eval_core::SelfHealSpec {
                amount: sh_amount,
                mp: fin_nonneg(extra_f64[5]),
                cast_s: fin_nonneg(extra_f64[6]),
                reuse_s: fin_nonneg(extra_f64[7]),
                hot_duration_s: fin_nonneg(extra_f64[8]),
            })
        } else {
            None
        };
        let spec = l2_spot_eval_core::BotKitSpec {
            bot,
            uptime_share: fin_clamp(extra_f64[0], 0.0, 1.0, 1.0),
            run_spd: fin_nonneg(extra_f64[1]),
            hp_regen_move_per_s: fin_nonneg(extra_f64[2]),
            mp_regen_move_per_s: fin_nonneg(extra_f64[3]),
            self_heal,
        };
        if !self.kits.contains_key(&kit_id) {
            if self.kits.len() >= MAX_SPOT_EVAL_KITS {
                if let Some(evicted) = self.kit_order.pop_front() {
                    self.kits.remove(&evicted);
                }
            }
            self.kit_order.push_back(kit_id);
        }
        self.kits.insert(kit_id, spec);
        Ok(())
    }

    #[napi]
    pub fn has_mob(&self, npc_id: u32) -> bool {
        self.mobs.contains_key(&npc_id)
    }

    #[napi]
    pub fn register_mob(
        &mut self,
        npc_id: u32,
        mob_f64: Float64Array,
        exp: f64,
        sp: f64,
    ) -> Result<()> {
        let mut spec = decode_mob_spec(&mob_f64)?;
        spec.npc_id = npc_id;
        spec.pull_size = 1;
        self.mobs.insert(
            npc_id,
            l2_spot_eval_core::MobCatalogRecord {
                spec,
                exp: if exp.is_finite() && exp > 0.0 { exp } else { 0.0 },
                sp: if sp.is_finite() && sp > 0.0 { sp } else { 0.0 },
            },
        );
        Ok(())
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn eval_spot_combat(
        &mut self,
        npc_cat: &NativeNpcCatalog,
        profiles: &mut NativeMatchupProfileSet,
        kit_id: u32,
        bot_level: u32,
        shot_mode: u32,
        density: f64,
        spawn_area: f64,
        entry_self_ids: Uint32Array,
        entry_counts: Float64Array,
        entry_productions: Float64Array,
        pull_starts: Uint32Array,
        pull_lens: Uint32Array,
        pull_sizes: Uint32Array,
        pull_parts: Float64Array,
        mut out_f64: Float64Array,
        mut out_kill_mix_f64: Float64Array,
    ) -> Result<i32> {
        let n_entries = entry_self_ids.len();
        if entry_counts.len() < n_entries
            || entry_productions.len() < n_entries
            || pull_starts.len() < n_entries
            || pull_lens.len() < n_entries
        {
            return Err(Error::from_reason("spot entry buffer length mismatch"));
        }
        if pull_parts.len() < pull_sizes.len() {
            return Err(Error::from_reason("pull_parts shorter than pull_sizes"));
        }
        if out_f64.len() < 15 {
            return Err(Error::from_reason("out_f64 must have length >= 15"));
        }
        let Some(kit) = self.kits.get(&kit_id) else {
            return Err(Error::from_reason("unregistered bot kit_id"));
        };
        let Some(res) = l2_spot_eval_core::eval_spot_combat_in_process(
            &mut self.cache,
            &npc_cat.inner,
            &mut profiles.inner,
            kit_id,
            kit,
            bot_level.min(u16::MAX as u32) as u16,
            shot_mode.min(u8::MAX as u32) as u8,
            &self.mobs,
            density,
            spawn_area,
            &entry_self_ids,
            &entry_counts[..n_entries],
            &entry_productions[..n_entries],
            &pull_starts[..n_entries],
            &pull_lens[..n_entries],
            &pull_sizes,
            &pull_parts[..pull_sizes.len()],
        ) else {
            return Ok(0);
        };
        let need_mix = res.kill_mix.len().saturating_mul(2);
        if out_kill_mix_f64.len() < need_mix {
            out_f64[0] = need_mix as f64;
            return Ok(-1);
        }
        out_f64[0] = res.kills;
        out_f64[1] = res.exp_per_kill;
        out_f64[2] = res.sp_per_kill;
        out_f64[3] = res.deaths_per_kill;
        out_f64[4] = res.shots_per_kill;
        out_f64[5] = res.potions_per_kill;
        out_f64[6] = res.fight_s;
        out_f64[7] = res.rest_s;
        out_f64[8] = res.taken_per_kill;
        out_f64[9] = res.spell_taken_per_kill;
        out_f64[10] = res.hp_lost_per_kill;
        out_f64[11] = res.mp_lost_per_kill;
        out_f64[12] = res.cap;
        out_f64[13] = res.busy_share;
        out_f64[14] = res.production;
        for (i, &(sid, share)) in res.kill_mix.iter().enumerate() {
            out_kill_mix_f64[i * 2] = sid as f64;
            out_kill_mix_f64[i * 2 + 1] = share;
        }
        Ok(res.kill_mix.len() as i32)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn expected_spot_stacks_per_hour(
        &self,
        world: &NativeWorldData,
        kph: f64,
        kill_mix_f64: Float64Array,
        drop_rate: f64,
        spoil_rate: f64,
        db_factor: f64,
        horizon_hours: f64,
    ) -> f64 {
        l2_spot_eval_core::expected_spot_stacks_per_hour_from_world(
            world.as_world(),
            kph,
            &kill_mix_f64,
            drop_rate,
            spoil_rate,
            db_factor,
            horizon_hours,
        )
    }

    #[napi]
    pub fn simulate_expected_fight(
        &self,
        bot_f64: Float64Array,
        skills_f64: Float64Array,
        pet_f64: Float64Array,
        mob_f64: Float64Array,
    ) -> Result<Float64Array> {
        let bot = decode_bot_spec(&bot_f64, &skills_f64, &pet_f64)?;
        let mob = decode_mob_spec(&mob_f64)?;
        Ok(encode_fight_result(
            l2_spot_eval_core::simulate_expected_fight(&bot, &mob),
        ))
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn get_or_eval_fight(
        &mut self,
        class_line: f64,
        level: f64,
        shot_mode: f64,
        npc_id: f64,
        pull_size: f64,
        bot_f64: Float64Array,
        skills_f64: Float64Array,
        pet_f64: Float64Array,
        mob_f64: Float64Array,
    ) -> Result<Float64Array> {
        let (Some(class_line), Some(level), Some(shot_mode), Some(npc_id), Some(pull_size)) = (
            exact_u32(class_line),
            exact_u16(level),
            exact_u8(shot_mode),
            exact_u32(npc_id),
            exact_u16(pull_size),
        ) else {
            return Err(Error::from_reason("invalid EvalCacheKey integer fields"));
        };
        let key = l2_spot_eval_core::EvalCacheKey {
            class_line,
            level,
            shot_mode,
            npc_id,
            pull_size,
        };
        if let Some(hit) = self.cache.get(key) {
            return Ok(encode_fight_result(hit));
        }
        let bot = decode_bot_spec(&bot_f64, &skills_f64, &pet_f64)?;
        let mob = decode_mob_spec(&mob_f64)?;
        let res = l2_spot_eval_core::simulate_expected_fight(&bot, &mob);
        self.cache.insert(key, res);
        Ok(encode_fight_result(res))
    }

    #[napi]
    pub fn expected_stacks_per_hour(
        &self,
        kph: f64,
        streams_f64: Float64Array,
        rate_drop: f64,
        rate_spoil: f64,
        deep_blue_factor: f64,
        hours: f64,
    ) -> Result<f64> {
        let streams = decode_drop_streams(&streams_f64)?;
        Ok(l2_spot_eval_core::expected_stacks_per_hour(
            kph,
            &streams,
            rate_drop,
            rate_spoil,
            deep_blue_factor,
            hours,
        ))
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_spot(
        &self,
        species_weights_f64: Float64Array,
        fights_f64: Float64Array,
        spot_cap_kph: f64,
        streams_f64: Float64Array,
        rate_drop: f64,
        rate_spoil: f64,
        deep_blue_factor: f64,
    ) -> Result<Float64Array> {
        if species_weights_f64.len() % 2 != 0 || fights_f64.len() % 16 != 0 {
            return Err(Error::from_reason("invalid species or fights buffer stride"));
        }
        let n = species_weights_f64.len() / 2;
        if n != fights_f64.len() / 16 {
            return Err(Error::from_reason(
                "species_weights_f64 and fights_f64 counts must match",
            ));
        }
        let streams = decode_drop_streams(&streams_f64)?;
        let mut pairs = Vec::with_capacity(n);
        for i in 0..n {
            let w = species_weights_f64[i * 2];
            let adm = exact_bool(species_weights_f64[i * 2 + 1]);
            let f = &fights_f64[i * 16..(i + 1) * 16];
            pairs.push((
                l2_spot_eval_core::SpotSpeciesEntry {
                    weight: w,
                    admitted: adm,
                },
                l2_spot_eval_core::FightEvalResult {
                    kph: f[0],
                    busy_share: f[1],
                    deaths_per_hour: f[2],
                    fight_s: f[3],
                    rest_s: f[4],
                    taken_per_kill: f[5],
                    spell_taken_per_kill: f[6],
                    hp_lost_per_kill: f[7],
                    mp_lost_per_kill: f[8],
                    combat_mp_surplus_per_kill: 0.0,
                    shots_per_kill: f[9],
                    potions_per_kill: f[10],
                    exp_per_hour: f[11],
                    sp_per_hour: f[12],
                    adena_per_hour: f[13],
                    loot_per_hour: f[14],
                    survived: exact_bool(f[15]),
                },
            ));
        }
        let row = l2_spot_eval_core::evaluate_spot(
            &pairs,
            spot_cap_kph,
            &streams,
            rate_drop,
            rate_spoil,
            deep_blue_factor,
        );
        Ok(Float64Array::new(vec![
            row.kph,
            row.deaths_per_hour,
            row.exp_per_hour,
            row.sp_per_hour,
            row.adena_per_hour,
            row.loot_per_hour,
            row.shots_per_hour,
            row.potions_per_hour,
            row.stacks_per_hour,
            row.busy_share,
            row.fight_s_per_kill,
            row.rest_s_per_kill,
            row.taken_per_kill,
            row.spell_taken_per_kill,
        ]))
    }
}

#[napi]
pub struct NativeTownWayEngine {
    inner: l2_spot_eval_core::TownWayEngine,
}

#[napi]
impl NativeTownWayEngine {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: l2_spot_eval_core::TownWayEngine::new(),
        }
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn way_count(&self) -> u32 {
        self.inner.way_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn add_town_spur(
        &mut self,
        town_key: String,
        has_npc_id: bool,
        npc_id: f64,
        has_npc_at: bool,
        npc_x: f64,
        npc_y: f64,
        npc_z: f64,
        back_flat: Float64Array,
        into_mode: f64,
        into_flat: Float64Array,
    ) -> Result<()> {
        let npc_opt = if has_npc_id {
            let Some(id) = exact_i32(npc_id) else {
                return Err(Error::from_reason("npc_id must be a 32-bit integer"));
            };
            Some(id)
        } else {
            None
        };
        let Some(mode) = exact_u8(into_mode) else {
            return Err(Error::from_reason("into_mode must be 0, 1, or 2"));
        };
        let npc_at = if has_npc_at {
            Some([npc_x, npc_y, npc_z])
        } else {
            None
        };
        self.inner
            .add_town_spur(&town_key, npc_opt, npc_at, &back_flat, mode, &into_flat)
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn add_way(
        &mut self,
        spot_id: String,
        town_key: String,
        out_flat: Float64Array,
        has_explicit_back: bool,
        back_flat: Float64Array,
        spurs_flat: Float64Array,
        spur_lengths: Uint32Array,
    ) -> Result<u32> {
        let mut offset = 0usize;
        let mut spur_slices: Vec<&[f64]> = Vec::with_capacity(spur_lengths.len());
        let raw_spurs: &[f64] = &spurs_flat;
        for &len in spur_lengths.as_ref() {
            let len_usize = len as usize;
            let end = offset
                .checked_add(len_usize)
                .ok_or_else(|| Error::from_reason("spur_lengths overflow"))?;
            if end > raw_spurs.len() {
                return Err(Error::from_reason("spur_lengths exceeds spurs_flat length"));
            }
            spur_slices.push(&raw_spurs[offset..end]);
            offset = end;
        }
        if offset != raw_spurs.len() {
            return Err(Error::from_reason(
                "spur_lengths sum must equal spurs_flat length",
            ));
        }
        self.inner
            .add_way(
                &spot_id,
                &town_key,
                &out_flat,
                has_explicit_back,
                &back_flat,
                &spur_slices,
            )
            .map_err(Error::from_reason)
    }

    #[napi]
    pub fn lookup_way_idx(&self, spot_id: String) -> Option<u32> {
        self.inner.lookup_way_idx(&spot_id)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn way_point_by_idx(
        &self,
        way_idx: f64,
        fx: f64,
        fy: f64,
        fz: f64,
        outward: bool,
        in_town: bool,
        has_to: bool,
        tx: f64,
        ty: f64,
        tz: f64,
    ) -> Option<Vec<f64>> {
        let idx = exact_u32(way_idx)? as usize;
        let to = if has_to { Some([tx, ty, tz]) } else { None };
        self.inner
            .way_point_by_idx(idx, fx, fy, fz, outward, in_town, to)
            .map(|p| vec![p[0], p[1], p[2]])
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn service_route(
        &self,
        town_key: String,
        fx: f64,
        fy: f64,
        fz: f64,
        npc_id: f64,
        npc_x: f64,
        npc_y: f64,
        npc_z: f64,
    ) -> Option<Float64Array> {
        let npc_id = exact_i32(npc_id)?;
        self.inner
            .service_route(&town_key, fx, fy, fz, npc_id, npc_x, npc_y, npc_z)
            .map(Float64Array::new)
    }
}

#[napi]
pub fn town_way_reached_on_flat(
    points_flat: Float64Array,
    fx: f64,
    fy: f64,
    fz: f64,
    first_reach: f64,
) -> Result<i32> {
    l2_spot_eval_core::reached_on_flat(&points_flat, fx, fy, fz, first_reach)
        .map_err(Error::from_reason)
}

#[napi]
pub fn town_way_next_on_flat(
    points_flat: Float64Array,
    fx: f64,
    fy: f64,
    fz: f64,
) -> Result<Option<Vec<f64>>> {
    l2_spot_eval_core::next_on_flat(&points_flat, fx, fy, fz)
        .map(|opt| opt.map(|p| vec![p[0], p[1], p[2]]))
        .map_err(Error::from_reason)
}

#[napi]
pub struct NativePersistWorld {
    cow: l2_persist_core::ChunkedCowState,
    store: Option<l2_persist_core::AsyncWalStore>,
    pending_ops: Vec<l2_persist_core::WalOp>,
}

#[napi]
impl NativePersistWorld {
    #[napi(constructor)]
    pub fn new(dir: String, bot_count: f64, initial_adena: f64) -> Result<Self> {
        if dir.is_empty() {
            return Err(Error::from_reason("dir must be a non-empty path"));
        }
        let Some(count) = exact_u32(bot_count) else {
            return Err(Error::from_reason(
                "bot_count must be a positive 32-bit integer",
            ));
        };
        if count == 0 || count > l2_persist_core::MAX_STREAM_BOTS {
            return Err(Error::from_reason(
                "bot_count must be in 1..=MAX_STREAM_BOTS",
            ));
        }
        let Some(adena) = exact_u64(initial_adena) else {
            return Err(Error::from_reason(
                "initial_adena must be a safe non-negative integer",
            ));
        };
        if adena > l2_economy_verified::MAX_ADENA {
            return Err(Error::from_reason("initial_adena exceeds MAX_ADENA"));
        }
        let path = std::path::Path::new(&dir);
        let fallback = if path.join("world_v2.snap").exists() {
            Vec::new()
        } else {
            (0..count)
                .map(|id| l2_persist_core::BotPersistRecord::new(id, 0, 1, adena))
                .collect()
        };
        let report = l2_persist_core::recover_dir(path, fallback)
            .map_err(|e| Error::from_reason(format!("recover_dir failed: {e}")))?;
        if report.bots.len() != count as usize {
            return Err(Error::from_reason(format!(
                "bot_count mismatch: recovered {} bots, expected {}",
                report.bots.len(),
                count
            )));
        }
        let mut cow = l2_persist_core::ChunkedCowState::from_bots(report.bots);
        if report.has_base_snap && (report.delta_applied || report.replayed_batches > 0) {
            cow.dirty_since_base.fill(true);
        }
        let base_opt = if report.has_base_snap {
            Some(report.snapshot_seq)
        } else {
            None
        };
        let store = l2_persist_core::AsyncWalStore::open(path, report.last_seq, base_opt)
            .map_err(|e| Error::from_reason(format!("AsyncWalStore::open failed: {e}")))?;
        Ok(Self {
            cow,
            store: Some(store),
            pending_ops: Vec::new(),
        })
    }

    #[napi]
    pub fn bot_count(&self) -> u32 {
        self.cow.bot_count.min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn dirty_chunk_count(&self) -> u32 {
        self.cow.dirty_chunk_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn pending_op_count(&self) -> u32 {
        self.pending_ops.len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn is_faulted(&self) -> bool {
        self.store.as_ref().is_none_or(|s| s.is_faulted())
    }

    #[napi]
    pub fn durable_seq(&self) -> f64 {
        self.store.as_ref().map_or(0.0, |s| s.durable_seq() as f64)
    }

    #[napi]
    pub fn on_disk_base_seq(&self) -> Option<f64> {
        self.store
            .as_ref()
            .and_then(|s| s.on_disk_base_seq())
            .map(|v| v as f64)
    }

    #[napi]
    pub fn total_adena_str(&self) -> String {
        self.cow.total_adena().to_string()
    }

    #[napi]
    pub fn transfer_adena(
        &mut self,
        from_bot_id: f64,
        to_bot_id: f64,
        amount: f64,
    ) -> Result<bool> {
        if self.is_faulted() {
            return Err(Error::from_reason("persist store is closed or faulted"));
        }
        if self.pending_ops.len() >= l2_persist_core::MAX_OPS_PER_BATCH {
            return Err(Error::from_reason("pending_ops exceeds MAX_OPS_PER_BATCH"));
        }
        let (Some(from_id), Some(to_id), Some(amt)) = (
            exact_u32(from_bot_id),
            exact_u32(to_bot_id),
            exact_u64(amount),
        ) else {
            return Ok(false);
        };
        let op = l2_persist_core::WalOp::TransferAdena {
            from_bot_id: from_id,
            to_bot_id: to_id,
            amount: amt,
        };
        if !self.cow.apply_op(&op) {
            return Ok(false);
        }
        self.pending_ops.push(op);
        Ok(true)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn update_vitals(
        &mut self,
        bot_id: f64,
        hp: f64,
        mp: f64,
        x: f64,
        y: f64,
        z: f64,
        deaths: f64,
        spot_id: f64,
    ) -> Result<bool> {
        if self.is_faulted() {
            return Err(Error::from_reason("persist store is closed or faulted"));
        }
        if self.pending_ops.len() >= l2_persist_core::MAX_OPS_PER_BATCH {
            return Err(Error::from_reason("pending_ops exceeds MAX_OPS_PER_BATCH"));
        }
        let (Some(bot_id), Some(x), Some(y), Some(z), Some(deaths), Some(spot_id)) = (
            exact_u32(bot_id),
            exact_i32(x),
            exact_i32(y),
            exact_i32(z),
            exact_u32(deaths),
            exact_u16(spot_id),
        ) else {
            return Ok(false);
        };
        if !hp.is_finite()
            || !mp.is_finite()
            || hp < 0.0
            || mp < 0.0
            || hp > f32::MAX as f64
            || mp > f32::MAX as f64
        {
            return Ok(false);
        }
        let op = l2_persist_core::WalOp::UpdateVitals {
            bot_id,
            hp: hp as f32,
            mp: mp as f32,
            x,
            y,
            z,
            deaths,
            spot_id,
        };
        if !self.cow.apply_op(&op) {
            return Ok(false);
        }
        self.pending_ops.push(op);
        Ok(true)
    }

    #[napi]
    pub fn set_progress(
        &mut self,
        bot_id: f64,
        class_id: f64,
        level: f64,
        exp: f64,
        sp: f64,
    ) -> Result<bool> {
        if self.is_faulted() {
            return Err(Error::from_reason("persist store is closed or faulted"));
        }
        if self.pending_ops.len() >= l2_persist_core::MAX_OPS_PER_BATCH {
            return Err(Error::from_reason("pending_ops exceeds MAX_OPS_PER_BATCH"));
        }
        let (Some(bot_id), Some(class_id), Some(level), Some(exp), Some(sp)) = (
            exact_u32(bot_id),
            exact_u16(class_id),
            exact_u16(level),
            exact_u64(exp),
            exact_u64(sp),
        ) else {
            return Ok(false);
        };
        let op = l2_persist_core::WalOp::SetProgress {
            bot_id,
            class_id,
            level,
            exp,
            sp,
        };
        if !self.cow.apply_op(&op) {
            return Ok(false);
        }
        self.pending_ops.push(op);
        Ok(true)
    }

    #[napi]
    pub fn set_item(&mut self, bot_id: f64, item_id: f64, count: f64) -> Result<bool> {
        if self.is_faulted() {
            return Err(Error::from_reason("persist store is closed or faulted"));
        }
        if self.pending_ops.len() >= l2_persist_core::MAX_OPS_PER_BATCH {
            return Err(Error::from_reason("pending_ops exceeds MAX_OPS_PER_BATCH"));
        }
        let (Some(bot_id), Some(item_id), Some(count)) = (
            exact_u32(bot_id),
            exact_u32(item_id),
            exact_u64(count),
        ) else {
            return Ok(false);
        };
        if item_id == l2_persist_core::ADENA_ITEM_ID && count > l2_economy_verified::MAX_ADENA {
            return Ok(false);
        }
        let op = l2_persist_core::WalOp::SetItem {
            bot_id,
            item_id,
            count,
        };
        if !self.cow.apply_op(&op) {
            return Ok(false);
        }
        self.pending_ops.push(op);
        Ok(true)
    }

    #[napi]
    pub fn commit_batch(&mut self, tick: f64, wait_durable: bool) -> Result<f64> {
        let Some(tick_u64) = exact_u64(tick) else {
            return Err(Error::from_reason("tick must be a safe non-negative integer"));
        };
        let Some(store) = self.store.as_mut() else {
            return Err(Error::from_reason("persist store is closed"));
        };
        if store.is_faulted() {
            return Err(Error::from_reason("wal persistence faulted"));
        }
        if self.pending_ops.is_empty() {
            return Ok(store.durable_seq() as f64);
        }
        if store.next_seq() > MAX_SAFE_INT {
            return Err(Error::from_reason("WAL sequence exceeds JS safe integer range"));
        }
        let ops = std::mem::take(&mut self.pending_ops);
        match store.enqueue_batch(tick_u64, ops) {
            Ok((seq, rx)) => {
                if wait_durable {
                    rx.recv()
                        .map_err(|_| Error::from_reason("wal commit failed or writer closed"))?;
                }
                Ok(seq as f64)
            }
            Err((e, returned_ops)) => {
                self.pending_ops = returned_ops;
                Err(Error::from_reason(format!("enqueue_batch failed: {e}")))
            }
        }
    }

    #[napi]
    pub fn trigger_full_snapshot(&mut self, wait_complete: bool) -> Result<Vec<f64>> {
        if !self.pending_ops.is_empty() {
            return Err(Error::from_reason(
                "commit pending ops before triggering a full snapshot",
            ));
        }
        let Some(store) = self.store.as_mut() else {
            return Err(Error::from_reason("persist store is closed"));
        };
        let chunks = self.cow.capture_full_cow();
        let expected_seq = store.next_seq().saturating_sub(1);
        let rx = store
            .trigger_full_snapshot(self.cow.bot_count as u32, chunks)
            .map_err(|e| Error::from_reason(format!("trigger_full_snapshot failed: {e}")))?;
        self.cow.clear_dirty_after_full();
        if wait_complete {
            let (seq, bytes) = rx
                .recv()
                .map_err(|_| Error::from_reason("full snapshot failed or aborted"))?;
            Ok(vec![seq as f64, bytes as f64])
        } else {
            Ok(vec![expected_seq as f64, 0.0])
        }
    }

    #[napi]
    pub fn trigger_delta_snapshot(&mut self, wait_complete: bool) -> Result<Vec<f64>> {
        if !self.pending_ops.is_empty() {
            return Err(Error::from_reason(
                "commit pending ops before triggering a delta snapshot",
            ));
        }
        let Some(store) = self.store.as_ref() else {
            return Err(Error::from_reason("persist store is closed"));
        };
        let dirty = self.cow.capture_dirty_cow();
        let expected_seq = store.next_seq().saturating_sub(1);
        let rx = store
            .trigger_delta_snapshot(self.cow.bot_count as u32, dirty)
            .map_err(|e| Error::from_reason(format!("trigger_delta_snapshot failed: {e}")))?;
        if wait_complete {
            let (seq, bytes) = rx
                .recv()
                .map_err(|_| Error::from_reason("delta snapshot failed or aborted"))?;
            Ok(vec![seq as f64, bytes as f64])
        } else {
            Ok(vec![expected_seq as f64, 0.0])
        }
    }

    #[napi]
    pub fn flush(&self) -> Result<bool> {
        let Some(store) = self.store.as_ref() else {
            return Err(Error::from_reason("persist store is closed"));
        };
        store
            .flush()
            .map_err(|e| Error::from_reason(format!("flush failed: {e}")))
    }

    #[napi]
    pub fn get_bot(&self, bot_id: f64) -> Option<Vec<f64>> {
        let id = exact_u32(bot_id)? as usize;
        let b = self.cow.get(id)?;
        Some(vec![
            b.bot_id as f64,
            b.class_id as f64,
            b.level as f64,
            b.spot_id as f64,
            b.hp as f64,
            b.mp as f64,
            b.x as f64,
            b.y as f64,
            b.z as f64,
            b.exp as f64,
            b.sp as f64,
            b.adena as f64,
            b.deaths as f64,
            b.revision as f64,
            b.inventory.len() as f64,
        ])
    }

    #[napi]
    pub fn close(&mut self) {
        if let Some(store) = self.store.take() {
            store.shutdown();
        }
    }
}

#[napi]
pub fn persist_recover_summary(dir: String) -> Result<Vec<f64>> {
    if dir.is_empty() {
        return Err(Error::from_reason("dir must be a non-empty path"));
    }
    let report = l2_persist_core::recover_dir_readonly(std::path::Path::new(&dir), Vec::new())
        .map_err(|e| Error::from_reason(format!("recover_dir_readonly failed: {e}")))?;
    Ok(vec![
        if report.has_base_snap { 1.0 } else { 0.0 },
        report.snapshot_seq as f64,
        report.last_seq as f64,
        if report.delta_applied { 1.0 } else { 0.0 },
        report.replayed_batches as f64,
        report.torn_tails_trimmed as f64,
        report.bots.len() as f64,
    ])
}

#[napi]
pub fn persist_crc32(data: Buffer) -> u32 {
    l2_persist_core::crc32_hash(&data)
}

// ============================================================================
// Wave 9: Pure-safe AoSoA-16 hot-world simulation & Multi-Rate 32 Hz scheduler
// ============================================================================

const HOT_ENTITY_SPEC_STRIDE: usize = 18;

fn checked_f32(v: f64) -> Option<f32> {
    if !v.is_finite() || v.abs() > f32::MAX as f64 {
        return None;
    }
    Some(v as f32)
}

fn decode_hot_entity_spec(slice: &[f64]) -> Result<l2_hot_world_core::EntitySpec> {
    if slice.len() != HOT_ENTITY_SPEC_STRIDE {
        return Err(Error::from_reason(
            "entity spec must have exactly 18 Float64 elements",
        ));
    }
    let Some(entity_id) = exact_u32(slice[0]) else {
        return Err(Error::from_reason("entity_id must be an exact u32"));
    };
    let Some(flags) = exact_u32(slice[1]) else {
        return Err(Error::from_reason("flags must be an exact u32"));
    };
    let Some(aggro_eligible_at_ms) = exact_u64(slice[16]) else {
        return Err(Error::from_reason(
            "aggro_eligible_at_ms must be a safe non-negative integer",
        ));
    };
    let Some(lod_tier) = exact_u8(slice[17]) else {
        return Err(Error::from_reason("lod_tier must be an exact u8"));
    };
    let (
        Some(hp),
        Some(max_hp),
        Some(mp),
        Some(max_mp),
        Some(cp),
        Some(max_cp),
        Some(hp_regen),
        Some(mp_regen),
        Some(cp_regen),
        Some(x),
        Some(y),
        Some(z),
        Some(move_speed),
        Some(aggro_radius),
    ) = (
        checked_f32(slice[2]),
        checked_f32(slice[3]),
        checked_f32(slice[4]),
        checked_f32(slice[5]),
        checked_f32(slice[6]),
        checked_f32(slice[7]),
        checked_f32(slice[8]),
        checked_f32(slice[9]),
        checked_f32(slice[10]),
        checked_f32(slice[11]),
        checked_f32(slice[12]),
        checked_f32(slice[13]),
        checked_f32(slice[14]),
        checked_f32(slice[15]),
    )
    else {
        return Err(Error::from_reason(
            "entity numeric fields must be finite f32 values",
        ));
    };
    Ok(l2_hot_world_core::EntitySpec {
        entity_id,
        flags,
        hp,
        max_hp,
        mp,
        max_mp,
        cp,
        max_cp,
        hp_regen,
        mp_regen,
        cp_regen,
        x,
        y,
        z,
        move_speed,
        aggro_radius,
        aggro_eligible_at_ms,
        lod_tier,
    })
}

#[napi]
pub struct NativeHotWorld {
    inner: l2_hot_world_core::HotWorldEngine,
}

#[napi]
impl NativeHotWorld {
    #[napi(constructor)]
    pub fn new(cell_size: f64) -> Result<Self> {
        let inner = l2_hot_world_core::HotWorldEngine::new(cell_size)
            .map_err(|e| Error::from_reason(format!("HotWorldEngine::new failed: {e}")))?;
        Ok(Self { inner })
    }

    #[napi]
    pub fn len(&self) -> u32 {
        self.inner.len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    #[napi]
    pub fn block_count(&self) -> u32 {
        self.inner.block_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn real_player_count(&self) -> u32 {
        self.inner.real_player_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn current_tick(&self) -> f64 {
        self.inner.current_tick() as f64
    }

    #[napi]
    pub fn advance_tick(&mut self) -> f64 {
        self.inner.advance_tick() as f64
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn upsert_entity(&mut self, spec: Float64Array) -> Result<bool> {
        let parsed = decode_hot_entity_spec(spec.as_ref())?;
        self.inner
            .upsert_entity(parsed)
            .map_err(|e| Error::from_reason(format!("upsert_entity failed: {e}")))
    }

    #[napi]
    pub fn upsert_entities_batch(&mut self, packed: Float64Array) -> Result<u32> {
        let slice = packed.as_ref();
        #[allow(clippy::manual_is_multiple_of)]
        if slice.len() % HOT_ENTITY_SPEC_STRIDE != 0 {
            return Err(Error::from_reason(
                "packed entities length must be a multiple of 18",
            ));
        }
        let count = slice.len() / HOT_ENTITY_SPEC_STRIDE;
        if count > l2_hot_world_core::MAX_HOT_ENTITIES {
            return Err(Error::from_reason("batch exceeds MAX_HOT_ENTITIES"));
        }
        // Decode and atomically validate every spec in l2-hot-world-core before mutating world state.
        let mut specs = Vec::with_capacity(count);
        for i in 0..count {
            let start = i * HOT_ENTITY_SPEC_STRIDE;
            specs.push(decode_hot_entity_spec(
                &slice[start..start + HOT_ENTITY_SPEC_STRIDE],
            )?);
        }
        let applied = self
            .inner
            .upsert_entities_batch(&specs)
            .map_err(|e| Error::from_reason(format!("upsert_entities_batch failed: {e}")))?;
        Ok(applied.min(u32::MAX as usize) as u32)
    }

    #[napi]
    pub fn remove_entity(&mut self, entity_id: f64) -> bool {
        let Some(id) = exact_u32(entity_id) else {
            return false;
        };
        self.inner.remove_entity(id)
    }

    #[napi]
    pub fn get_entity(&self, entity_id: f64) -> Option<Vec<f64>> {
        let id = exact_u32(entity_id)?;
        let s = self.inner.get_entity(id)?;
        Some(vec![
            s.entity_id as f64,
            s.flags as f64,
            s.hp as f64,
            s.max_hp as f64,
            s.mp as f64,
            s.max_mp as f64,
            s.cp as f64,
            s.max_cp as f64,
            s.x as f64,
            s.y as f64,
            s.z as f64,
            s.dest_x as f64,
            s.dest_y as f64,
            s.dest_z as f64,
            s.move_speed as f64,
            s.aggro_radius as f64,
            s.lod_tier as f64,
        ])
    }

    #[napi]
    pub fn set_position(&mut self, entity_id: f64, x: f64, y: f64, z: f64) -> bool {
        let (Some(id), Some(x), Some(y), Some(z)) = (
            exact_u32(entity_id),
            checked_f32(x),
            checked_f32(y),
            checked_f32(z),
        ) else {
            return false;
        };
        self.inner.set_position(id, x, y, z)
    }

    #[napi]
    pub fn set_destination(
        &mut self,
        entity_id: f64,
        dest_x: f64,
        dest_y: f64,
        dest_z: f64,
        speed: f64,
    ) -> bool {
        let (Some(id), Some(dx), Some(dy), Some(dz), Some(spd)) = (
            exact_u32(entity_id),
            checked_f32(dest_x),
            checked_f32(dest_y),
            checked_f32(dest_z),
            checked_f32(speed),
        ) else {
            return false;
        };
        self.inner.set_destination(id, dx, dy, dz, spd)
    }

    #[napi]
    pub fn stop_movement(&mut self, entity_id: f64) -> bool {
        let Some(id) = exact_u32(entity_id) else {
            return false;
        };
        self.inner.stop_movement(id)
    }

    #[napi]
    pub fn set_flags(&mut self, entity_id: f64, flags: f64) -> bool {
        let (Some(id), Some(f)) = (exact_u32(entity_id), exact_u32(flags)) else {
            return false;
        };
        self.inner.set_flags(id, f)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn set_vitals(
        &mut self,
        entity_id: f64,
        hp: f64,
        max_hp: f64,
        mp: f64,
        max_mp: f64,
        cp: f64,
        max_cp: f64,
    ) -> bool {
        let (Some(id), Some(hp), Some(mhp), Some(mp), Some(mmp), Some(cp), Some(mcp)) = (
            exact_u32(entity_id),
            checked_f32(hp),
            checked_f32(max_hp),
            checked_f32(mp),
            checked_f32(max_mp),
            checked_f32(cp),
            checked_f32(max_cp),
        ) else {
            return false;
        };
        self.inner.set_vitals(id, hp, mhp, mp, mmp, cp, mcp)
    }

    #[napi]
    pub fn set_regen(
        &mut self,
        entity_id: f64,
        hp_regen: f64,
        mp_regen: f64,
        cp_regen: f64,
    ) -> bool {
        let (Some(id), Some(hr), Some(mr), Some(cr)) = (
            exact_u32(entity_id),
            checked_f32(hp_regen),
            checked_f32(mp_regen),
            checked_f32(cp_regen),
        ) else {
            return false;
        };
        self.inner.set_regen(id, hr, mr, cr)
    }

    #[napi]
    pub fn set_aggro_state(
        &mut self,
        entity_id: f64,
        aggro_radius: f64,
        aggro_eligible_at_ms: f64,
    ) -> bool {
        let (Some(id), Some(r), Some(elig)) = (
            exact_u32(entity_id),
            checked_f32(aggro_radius),
            exact_u64(aggro_eligible_at_ms),
        ) else {
            return false;
        };
        self.inner.set_aggro_state(id, r, elig)
    }

    #[napi]
    pub fn step_vitals(&mut self, dt_sec: f64, respect_multi_rate: bool) -> Result<Vec<u32>> {
        let Some(dt) = checked_f32(dt_sec) else {
            return Err(Error::from_reason("dt_sec must be a finite f32"));
        };
        if dt < 0.0 {
            return Err(Error::from_reason("dt_sec must be non-negative"));
        }
        Ok(self.inner.step_vitals(dt, respect_multi_rate))
    }

    #[napi]
    pub fn step_movement(&mut self, dt_sec: f64, respect_multi_rate: bool) -> Result<Vec<u32>> {
        let Some(dt) = checked_f32(dt_sec) else {
            return Err(Error::from_reason("dt_sec must be a finite f32"));
        };
        if dt < 0.0 {
            return Err(Error::from_reason("dt_sec must be non-negative"));
        }
        Ok(self.inner.step_movement(dt, respect_multi_rate))
    }

    #[napi]
    pub fn sweep_aggro(
        &mut self,
        now_ms: f64,
        scan_radius: f64,
        max_z_diff: f64,
        silent_guard_radius: f64,
    ) -> Result<Vec<u32>> {
        let Some(now) = exact_u64(now_ms) else {
            return Err(Error::from_reason(
                "now_ms must be a safe non-negative integer",
            ));
        };
        let (Some(scan), Some(mz), Some(sg)) = (
            checked_f32(scan_radius),
            checked_f32(max_z_diff),
            checked_f32(silent_guard_radius),
        ) else {
            return Err(Error::from_reason("aggro radii must be finite f32 values"));
        };
        if scan < 0.0 || mz < 0.0 || sg < 0.0 {
            return Err(Error::from_reason("aggro radii must be non-negative"));
        }
        let pairs = self.inner.sweep_aggro(now, scan, mz, sg);
        let mut flat = Vec::with_capacity(pairs.len() * 2);
        for (a, n) in pairs {
            flat.push(a);
            flat.push(n);
        }
        Ok(flat)
    }

    #[napi]
    pub fn evaluate_lod(
        &mut self,
        full_enter: f64,
        full_exit: f64,
        mid_radius: f64,
        vis_radius: f64,
        keep_hot_radius: f64,
    ) -> Result<Vec<f64>> {
        let (Some(fe), Some(fx), Some(mr), Some(vr), Some(kr)) = (
            checked_f32(full_enter),
            checked_f32(full_exit),
            checked_f32(mid_radius),
            checked_f32(vis_radius),
            checked_f32(keep_hot_radius),
        ) else {
            return Err(Error::from_reason("LOD radii must be finite f32 values"));
        };
        let rows = self
            .inner
            .evaluate_lod(fe, fx, mr, vr, kr)
            .map_err(|e| Error::from_reason(format!("evaluate_lod failed: {e}")))?;
        let mut flat = Vec::with_capacity(rows.len() * 3);
        for (id, tier, dist) in rows {
            flat.push(id as f64);
            flat.push(tier as f64);
            flat.push(if dist.is_finite() { dist } else { -1.0 });
        }
        Ok(flat)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn steer_from_flow_field(
        &mut self,
        flow: &NativeFlowField25D,
        origin_x: f64,
        origin_y: f64,
        cell_size: f64,
        layer_zs: Float64Array,
        entity_ids: Uint32Array,
        speed_override: Option<f64>,
    ) -> Result<Vec<f64>> {
        let (Some(ox), Some(oy), Some(cs)) = (
            checked_f32(origin_x),
            checked_f32(origin_y),
            checked_f32(cell_size),
        ) else {
            return Err(Error::from_reason(
                "origin_x, origin_y, and cell_size must be finite f32 values",
            ));
        };
        if layer_zs.len() != flow.inner.layers() {
            return Err(Error::from_reason(
                "layer_zs length must match flow layers",
            ));
        }
        let mut zs = Vec::with_capacity(layer_zs.len());
        for &z in layer_zs.as_ref() {
            let Some(zf) = checked_f32(z) else {
                return Err(Error::from_reason("layer_zs must contain finite f32 values"));
            };
            zs.push(zf);
        }
        let spd = match speed_override {
            Some(v) => {
                let Some(f) = checked_f32(v) else {
                    return Err(Error::from_reason("speed_override must be a finite f32"));
                };
                Some(f)
            }
            None => None,
        };
        let rows = self
            .inner
            .steer_from_flow_field(&flow.inner, ox, oy, cs, &zs, entity_ids.as_ref(), spd)
            .map_err(|e| Error::from_reason(format!("steer_from_flow_field failed: {e}")))?;
        let mut flat = Vec::with_capacity(rows.len() * 5);
        for (id, nx, ny, nz, d) in rows {
            flat.push(id as f64);
            flat.push(nx as f64);
            flat.push(ny as f64);
            flat.push(nz as f64);
            flat.push(d as f64);
        }
        Ok(flat)
    }

    #[napi]
    pub fn query_npcs_in_radius(&mut self, x: f64, y: f64, radius: f64) -> Result<Vec<u32>> {
        if !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius < 0.0 {
            return Err(Error::from_reason(
                "query_npcs_in_radius requires finite x, y and non-negative radius",
            ));
        }
        Ok(self.inner.query_npcs_in_radius(x, y, radius))
    }

    #[napi]
    pub fn query_actors_in_radius(&mut self, x: f64, y: f64, radius: f64) -> Result<Vec<u32>> {
        if !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius < 0.0 {
            return Err(Error::from_reason(
                "query_actors_in_radius requires finite x, y and non-negative radius",
            ));
        }
        Ok(self.inner.query_actors_in_radius(x, y, radius))
    }
}

#[napi]
pub struct NativeMultiRateClock {
    inner: l2_hot_world_core::MultiRateClock,
}

#[napi]
impl NativeMultiRateClock {
    #[napi(constructor)]
    pub fn new(start_ms: f64) -> Result<Self> {
        let Some(ms) = exact_u64(start_ms) else {
            return Err(Error::from_reason(
                "start_ms must be a safe non-negative integer",
            ));
        };
        if ms > MAX_SAFE_INT / 1000 {
            return Err(Error::from_reason(
                "start_ms exceeds safe microsecond range",
            ));
        }
        Ok(Self {
            inner: l2_hot_world_core::MultiRateClock::new(ms),
        })
    }

    #[napi]
    pub fn tick(&self) -> f64 {
        self.inner.tick() as f64
    }

    #[napi]
    pub fn now_us(&self) -> f64 {
        self.inner.now_us() as f64
    }

    #[napi]
    pub fn now_ms(&self) -> f64 {
        self.inner.now_ms() as f64
    }

    #[napi]
    pub fn advance_steps(&mut self, steps: f64) -> Result<f64> {
        let Some(n) = exact_u32(steps) else {
            return Err(Error::from_reason("steps must be an exact u32"));
        };
        if n > 1_000_000 {
            return Err(Error::from_reason("steps cap is 1_000_000 per call"));
        }
        let add_us = (n as u64).saturating_mul(l2_hot_world_core::BASE_DT_US);
        let Some(next_us) = self.inner.now_us().checked_add(add_us) else {
            return Err(Error::from_reason("clock microseconds overflow"));
        };
        if next_us > MAX_SAFE_INT {
            return Err(Error::from_reason(
                "advance_steps would exceed JS safe microsecond range",
            ));
        }
        Ok(self.inner.advance_steps(n) as f64)
    }
}

#[napi]
pub fn hot_world_is_tier_due(tick: f64, tier: f64, phase: f64) -> Result<bool> {
    let (Some(t), Some(tr), Some(ph)) = (exact_u64(tick), exact_u8(tier), exact_u8(phase)) else {
        return Err(Error::from_reason(
            "tick (safe u64), tier (u8), and phase (u8) must be exact integers",
        ));
    };
    if (tr as usize) >= l2_hot_world_core::NUM_TIERS {
        return Err(Error::from_reason("tier out of range (0..=5)"));
    }
    Ok(l2_hot_world_core::is_tier_due(t, tr, ph))
}

#[napi]
pub fn hot_world_period_from_target_ms(base_hz: f64, target_ms: f64) -> Result<u32> {
    let (Some(hz), Some(ms)) = (exact_u32(base_hz), exact_u32(target_ms)) else {
        return Err(Error::from_reason(
            "base_hz and target_ms must be exact u32 integers",
        ));
    };
    Ok(l2_hot_world_core::period_from_target_ms(hz, ms))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn hot_world_assign_lod_tier(
    nearest_dist: f64,
    prev_tier: f64,
    in_combat: bool,
    promoted: bool,
    full_enter: f64,
    full_exit: f64,
    mid_radius: f64,
    vis_radius: f64,
    keep_hot_radius: f64,
) -> Result<u32> {
    let Some(prev) = exact_u8(prev_tier) else {
        return Err(Error::from_reason("prev_tier must be an exact u8"));
    };
    if !full_enter.is_finite()
        || !full_exit.is_finite()
        || !mid_radius.is_finite()
        || !vis_radius.is_finite()
        || keep_hot_radius.is_nan()
        || full_enter < 0.0
        || full_exit < 0.0
        || mid_radius < 0.0
        || vis_radius < 0.0
        || keep_hot_radius < 0.0
    {
        return Err(Error::from_reason(
            "LOD radii must be finite and non-negative (keep_hot_radius may be +Infinity)",
        ));
    }
    Ok(l2_hot_world_core::assign_lod_tier(
        nearest_dist,
        prev,
        in_combat,
        promoted,
        full_enter,
        full_exit,
        mid_radius,
        vis_radius,
        keep_hot_radius,
    ) as u32)
}

#[napi]
pub struct NativeCombatSkillSet {
    inner: Arc<CompiledCombatSkillSet>,
}

impl NativeCombatSkillSet {
    #[inline]
    pub(crate) fn inner_arc(&self) -> Arc<CompiledCombatSkillSet> {
        Arc::clone(&self.inner)
    }
}

#[napi]
impl NativeCombatSkillSet {
    #[napi(constructor)]
    pub fn new(skill_i32: Int32Array, skill_f64: Float64Array, count: u32) -> Result<Self> {
        let n = count as usize;
        if n > MAX_COMBAT_SKILLS {
            return Err(Error::new(
                Status::InvalidArg,
                "skill count exceeds MAX_COMBAT_SKILLS",
            ));
        }
        let inner = Arc::new(
            CompiledCombatSkillSet::compile(&skill_i32, &skill_f64, n)
                .map_err(|msg| Error::new(Status::InvalidArg, msg))?,
        );
        Ok(Self { inner })
    }

    #[napi(getter)]
    pub fn len(&self) -> u32 {
        self.inner.len() as u32
    }

    #[napi(getter)]
    pub fn has_charge_prep(&self) -> bool {
        self.inner.has_charge_prep()
    }

    #[napi(getter)]
    pub fn has_rear_required(&self) -> bool {
        self.inner.has_rear_required()
    }

    #[napi(getter)]
    pub fn has_item_consume(&self) -> bool {
        self.inner.has_item_consume()
    }

    #[napi(getter)]
    pub fn has_aura(&self) -> bool {
        self.inner.has_aura()
    }

    #[napi]
    pub fn needed_vulns_mask(&self, weapon_vuln_idx: u32) -> u32 {
        let wv = if weapon_vuln_idx <= 3 {
            weapon_vuln_idx as u8
        } else {
            0
        };
        self.inner.needed_vulns_mask(wv) as u32
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn select_turn(
        &self,
        ctx_i32: Int32Array,
        ctx_f64: Float64Array,
        target_vulns: Float64Array,
        dyn_flags: Uint8Array,
        priority_adj: Float64Array,
        mut out_i32: Int32Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        self.inner
            .select_turn(
                &ctx_i32,
                &ctx_f64,
                &target_vulns,
                &dyn_flags,
                &priority_adj,
                &mut out_i32,
                &mut out_f64,
            )
            .map_err(|msg| Error::new(Status::InvalidArg, msg))
    }

    #[napi]
    pub fn solo_attack_scores(
        &self,
        ctx_i32: Int32Array,
        ctx_f64: Float64Array,
        mut out_scores: Float64Array,
    ) -> Result<()> {
        self.inner
            .solo_attack_scores(&ctx_i32, &ctx_f64, &mut out_scores)
            .map_err(|msg| Error::new(Status::InvalidArg, msg))
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn select_combat_skills_ephemeral(
    skill_i32: Int32Array,
    skill_f64: Float64Array,
    count: u32,
    ctx_i32: Int32Array,
    ctx_f64: Float64Array,
    target_vulns: Float64Array,
    dyn_flags: Uint8Array,
    priority_adj: Float64Array,
    mut out_i32: Int32Array,
    mut out_f64: Float64Array,
) -> Result<()> {
    let n = count as usize;
    if n > MAX_COMBAT_SKILLS {
        return Err(Error::new(
            Status::InvalidArg,
            "skill count exceeds MAX_COMBAT_SKILLS",
        ));
    }
    select_turn_ephemeral(
        &skill_i32,
        &skill_f64,
        n,
        &ctx_i32,
        &ctx_f64,
        &target_vulns,
        &dyn_flags,
        &priority_adj,
        &mut out_i32,
        &mut out_f64,
    )
    .map_err(|msg| Error::new(Status::InvalidArg, msg))
}

#[napi]
pub fn combat_policy_adjustment(
    base_power: f64,
    range: f64,
    cost: f64,
    max_mp: f64,
    priority: f64,
    stance_code: i32,
    defensive_reserve_ratio: f64,
) -> i32 {
    calc_policy_adjustment(
        base_power,
        range,
        cost,
        max_mp,
        priority,
        stance_code,
        defensive_reserve_ratio,
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn combat_mana_price_rate(
    spell: bool,
    is_blow: bool,
    hits_area: bool,
    hit_time_ms: f64,
    power: f64,
    effectiveness: f64,
    total_mp: f64,
    extra_ms: f64,
    p_atk: f64,
    p_def: f64,
    m_atk: f64,
    m_def: f64,
    target_hp: f64,
    atk_spd: f64,
    cast_spd: f64,
    hunt_targets: f64,
    rest_ms_per_mp: f64,
) -> f64 {
    calc_mana_price_rate(
        spell,
        is_blow,
        hits_area,
        hit_time_ms,
        power,
        effectiveness,
        total_mp,
        extra_ms,
        p_atk,
        p_def,
        m_atk,
        m_def,
        target_hp,
        atk_spd,
        cast_spd,
        hunt_targets,
        rest_ms_per_mp,
    )
}

#[napi]
pub fn native_abi_version() -> u32 {
    30
}
