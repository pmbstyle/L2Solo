//! Pure-safe, zero-dependency spot table math, memo/income caching, fixture table
//! evaluation, spot cutting/joining geometry, and suitability scoring.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

pub const ALL_SPECIES_MASK: u32 = 255;
pub const MAX_VALUE_MEMO: usize = 32_768;
pub const MAX_INCOME_BASE_CELLS: usize = 524_288;
pub const PROD_CACHE_BITS: usize = 15;
pub const PROD_CACHE_SIZE: usize = 1 << PROD_CACHE_BITS;
pub const PROD_CACHE_SHIFT: u32 = 32 - (PROD_CACHE_BITS as u32);
pub const SPECIES_FAST_LIMIT: usize = 16_384;
pub const DEFAULT_MIN_HUNT_LEVEL_GAP: f64 = -7.0;
pub const DEFAULT_MAX_HUNT_LEVEL_GAP: f64 = 3.0;
pub const MIN_ELIGIBLE_DENSITY: usize = 3;

#[inline]
pub fn cmp_f64_asc(a: f64, b: f64) -> Ordering {
    if a == b {
        Ordering::Equal
    } else {
        a.total_cmp(&b)
    }
}

#[inline]
pub fn cmp_f64_desc(a: f64, b: f64) -> Ordering {
    if a == b {
        Ordering::Equal
    } else {
        b.total_cmp(&a)
    }
}

#[inline]
pub fn js_round(x: f64) -> f64 {
    if x.is_finite() {
        (x + 0.5).floor()
    } else {
        x
    }
}

#[inline]
pub fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

// ============================================================================
// Part A: SpotValueTable Math, Memo, Fixture Evaluation, Income Ranking
// ============================================================================

#[inline]
pub fn exp_gap_factor(gap: f64) -> f64 {
    if gap > 5.0 {
        (5.0_f64 / 6.0).powf(gap - 5.0)
    } else {
        1.0
    }
}

#[inline]
pub fn hunt_share(production: f64, hunters: f64, kills: f64) -> f64 {
    if production > 0.0 && kills > 0.0 && hunters > 0.0 {
        (production / hunters / kills).min(1.0)
    } else {
        1.0
    }
}

#[inline]
pub fn loot_rate_factor(at10: f64, at50: f64, drop_rate: f64) -> f64 {
    if !(drop_rate > 1.0) {
        1.0
    } else if drop_rate <= 10.0 {
        1.0 + (at10 - 1.0) * drop_rate.log10()
    } else if drop_rate <= 50.0 {
        at10 + (at50 - at10) * (drop_rate / 10.0).ln() / 5.0_f64.ln()
    } else {
        at50
    }
}

#[inline]
pub fn walked(kph: f64, ref_walk: f64, gap_walk: f64, measured: f64) -> f64 {
    if !(measured > 0.0) {
        return measured;
    }
    let rest = (3600.0 / kph - ref_walk).max(0.0) * kph / measured;
    3600.0 / (rest + gap_walk)
}

#[inline]
pub fn outleveled(spot_level: f64, max_level: f64, level: f64, deep_blue_gap: f64) -> i32 {
    if level.is_nan() || max_level.is_nan() {
        return 0;
    }
    if level.min(max_level) - spot_level > deep_blue_gap {
        1
    } else {
        0
    }
}

pub fn filled_curve(values: &[Option<f64>], neutral: f64) -> Vec<f64> {
    let len = values.len();
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        if let Some(v) = values[i] {
            out.push(v);
            continue;
        }
        let mut found = None;
        for v in values.iter().skip(i + 1).flatten() {
            found = Some(*v);
            break;
        }
        if found.is_none() {
            for v in values[..i].iter().rev().flatten() {
                found = Some(*v);
                break;
            }
        }
        out.push(found.unwrap_or(neutral));
    }
    out
}

#[inline]
pub fn interp(values: &[f64], idx: usize, frac: f64) -> f64 {
    if idx >= values.len() {
        return 0.0;
    }
    if frac == f64::NEG_INFINITY || idx + 1 >= values.len() {
        values[idx]
    } else {
        values[idx] + (values[idx + 1] - values[idx]) * frac
    }
}

#[inline]
pub fn ratio_interp(values: &[f64], r_idx: usize, r_frac: f64, g_idx: usize, g_frac: f64) -> f64 {
    let reference = interp(values, r_idx, r_frac);
    if reference > 0.0 {
        interp(values, g_idx, g_frac) / reference
    } else {
        1.0
    }
}

pub fn exp_scan_level_order(bot_level: i32, min_spot_lvl: i32, max_spot_lvl: i32) -> Vec<i32> {
    if max_spot_lvl < min_spot_lvl {
        return Vec::new();
    }
    let span = (max_spot_lvl - min_spot_lvl).saturating_add(4).clamp(0, 512);
    let mut levels = Vec::with_capacity((max_spot_lvl - min_spot_lvl + 1).max(0) as usize);
    let mut seen = HashSet::new();
    let mut push = |lvl: i32| {
        if lvl >= min_spot_lvl && lvl <= max_spot_lvl && seen.insert(lvl) {
            levels.push(lvl);
        }
    };
    push(bot_level);
    for d in 1..=span {
        push(bot_level.saturating_add(d));
        push(bot_level.saturating_sub(d));
    }
    levels
}

pub fn kit_surface_band(
    by_band: &[Option<(f64, f64)>],
    want: i32,
    max_band: i32,
) -> Option<(f64, f64)> {
    let limit = max_band.max(0) + 1;
    for distance in 0..=limit {
        let lo = want.checked_sub(distance);
        if let Some(idx) = lo {
            if idx >= 0 {
                if let Some(Some(pair)) = by_band.get(idx as usize) {
                    return Some(*pair);
                }
            }
        }
        let hi = want.checked_add(distance);
        if let Some(idx) = hi {
            if idx >= 0 {
                if let Some(Some(pair)) = by_band.get(idx as usize) {
                    return Some(*pair);
                }
            }
        }
    }
    None
}

// --- ValueMemo (bounded 32,768-slot ring + slab) ---

#[derive(Clone, Debug, PartialEq)]
pub struct SpotValueRow {
    pub kills: f64,
    pub deaths: f64,
    pub exp: f64,
    pub sp: f64,
    pub adena: f64,
    pub drop_loot: f64,
    pub spoil_loot: f64,
    pub loot: f64,
    pub reward_is_npc: bool,
    pub shots: f64,
    pub potions: f64,
    pub stacks: Option<f64>,
    pub load: f64,
    pub busy_share: f64,
    pub production: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum MemoKey {
    Int(i64),
    Str(String),
}

#[derive(Clone, Copy)]
struct MemoSlot {
    has_row: bool,
    no_stacks: bool,
    no_rewards: bool,
    nums: [f64; 14],
}

impl Default for MemoSlot {
    fn default() -> Self {
        Self {
            has_row: false,
            no_stacks: false,
            no_rewards: false,
            nums: [0.0; 14],
        }
    }
}

impl MemoSlot {
    fn from_row(row: Option<&SpotValueRow>) -> Self {
        let Some(r) = row else {
            return Self::default();
        };
        let mut nums = [0.0; 14];
        nums[0] = r.kills;
        nums[1] = r.deaths;
        nums[2] = r.exp;
        nums[3] = r.sp;
        nums[4] = r.adena;
        nums[5] = r.drop_loot;
        nums[6] = r.spoil_loot;
        nums[7] = r.loot;
        nums[8] = r.shots;
        nums[9] = r.potions;
        nums[10] = r.stacks.unwrap_or(0.0);
        nums[11] = r.busy_share;
        nums[12] = r.production.unwrap_or(f64::NAN);
        nums[13] = r.load;
        Self {
            has_row: true,
            no_stacks: r.stacks.is_none(),
            no_rewards: !r.reward_is_npc,
            nums,
        }
    }

    fn to_row(&self) -> Option<SpotValueRow> {
        if !self.has_row {
            return None;
        }
        Some(SpotValueRow {
            kills: self.nums[0],
            deaths: self.nums[1],
            exp: self.nums[2],
            sp: self.nums[3],
            adena: self.nums[4],
            drop_loot: self.nums[5],
            spoil_loot: self.nums[6],
            loot: self.nums[7],
            reward_is_npc: !self.no_rewards,
            shots: self.nums[8],
            potions: self.nums[9],
            stacks: if self.no_stacks {
                None
            } else {
                Some(self.nums[10])
            },
            busy_share: self.nums[11],
            production: if self.nums[12].is_nan() {
                None
            } else {
                Some(self.nums[12])
            },
            load: self.nums[13],
        })
    }
}

pub struct ValueMemo {
    cap: usize,
    map: HashMap<MemoKey, usize>,
    order: Vec<Option<MemoKey>>,
    slots: Vec<MemoSlot>,
    tail: usize,
}

impl Default for ValueMemo {
    fn default() -> Self {
        Self::new(MAX_VALUE_MEMO)
    }
}

impl ValueMemo {
    pub fn new(cap: usize) -> Self {
        let cap = cap.max(1);
        Self {
            cap,
            map: HashMap::new(),
            order: Vec::new(),
            slots: Vec::new(),
            tail: 0,
        }
    }

    fn make_key(key_int: Option<i64>, key_str: Option<&str>) -> MemoKey {
        if let Some(i) = key_int {
            MemoKey::Int(i)
        } else {
            MemoKey::Str(key_str.unwrap_or("").to_owned())
        }
    }

    pub fn size(&self) -> usize {
        self.map.len()
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.slots.clear();
        self.tail = 0;
    }

    pub fn get_slot(&self, key_int: Option<i64>, key_str: Option<&str>) -> Option<usize> {
        let key = Self::make_key(key_int, key_str);
        self.map.get(&key).copied()
    }

    pub fn store(
        &mut self,
        key_int: Option<i64>,
        key_str: Option<&str>,
        row: Option<&SpotValueRow>,
    ) -> (usize, bool) {
        let key = Self::make_key(key_int, key_str);
        if let Some(&existing) = self.map.get(&key) {
            if existing < self.slots.len() {
                self.slots[existing] = MemoSlot::from_row(row);
                return (existing, false);
            }
        }
        let slot = self.tail;
        self.tail = (self.tail + 1) % self.cap;
        if slot >= self.slots.len() {
            let new_len = (slot + 1).min(self.cap);
            self.slots.resize(new_len, MemoSlot::default());
            self.order.resize(new_len, None);
        }
        let mut evicted = false;
        if let Some(dropped) = self.order[slot].take() {
            if self.map.remove(&dropped).is_some() {
                evicted = true;
            }
        }
        self.order[slot] = Some(key.clone());
        self.slots[slot] = MemoSlot::from_row(row);
        self.map.insert(key, slot);
        (slot, evicted)
    }

    pub fn row_at(&self, slot: usize) -> Option<SpotValueRow> {
        self.slots.get(slot).and_then(|s| s.to_row())
    }

    pub fn production_at(&self, slot: usize) -> Option<f64> {
        let s = self.slots.get(slot)?;
        if !s.has_row || s.nums[12].is_nan() {
            None
        } else {
            Some(s.nums[12])
        }
    }
}

// --- IncomeBasis LRU Cache & Ranking ---

pub struct IncomeBasis {
    pub indexes: Vec<u32>,
    pub spot_levels: Vec<f64>,
    pub locale_ranks: Vec<u32>,
    pub moneys: Vec<f64>,
    pub shots: Vec<f64>,
    pub potions: Vec<f64>,
    pub shares: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RankedIncomeEntry {
    pub index: u32,
    pub income: f64,
    pub held: f64,
}

struct LruBasisNode {
    key: String,
    basis: IncomeBasis,
    prev: Option<usize>,
    next: Option<usize>,
}

pub struct IncomeBaseCache {
    max_cells: usize,
    total_cells: usize,
    nodes: Vec<Option<LruBasisNode>>,
    free: Vec<usize>,
    map: HashMap<String, usize>,
    head: Option<usize>, // oldest
    tail: Option<usize>, // newest (MRU)
}

impl Default for IncomeBaseCache {
    fn default() -> Self {
        Self::new(MAX_INCOME_BASE_CELLS)
    }
}

impl IncomeBaseCache {
    pub fn new(max_cells: usize) -> Self {
        Self {
            max_cells,
            total_cells: 0,
            nodes: Vec::new(),
            free: Vec::new(),
            map: HashMap::new(),
            head: None,
            tail: None,
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn total_cells(&self) -> usize {
        self.total_cells
    }

    pub fn clear(&mut self) {
        self.total_cells = 0;
        self.nodes.clear();
        self.free.clear();
        self.map.clear();
        self.head = None;
        self.tail = None;
    }

    fn detach(&mut self, idx: usize) {
        let (prev, next) = match self.nodes.get(idx).and_then(|n| n.as_ref()) {
            Some(node) => (node.prev, node.next),
            None => return,
        };
        if let Some(p) = prev {
            if let Some(pn) = self.nodes.get_mut(p).and_then(|n| n.as_mut()) {
                pn.next = next;
            }
        } else {
            self.head = next;
        }
        if let Some(n) = next {
            if let Some(nn) = self.nodes.get_mut(n).and_then(|n| n.as_mut()) {
                nn.prev = prev;
            }
        } else {
            self.tail = prev;
        }
        if let Some(node) = self.nodes.get_mut(idx).and_then(|n| n.as_mut()) {
            node.prev = None;
            node.next = None;
        }
    }

    fn push_tail(&mut self, idx: usize) {
        let old_tail = self.tail;
        if let Some(node) = self.nodes.get_mut(idx).and_then(|n| n.as_mut()) {
            node.prev = old_tail;
            node.next = None;
        }
        if let Some(t) = old_tail {
            if let Some(tn) = self.nodes.get_mut(t).and_then(|n| n.as_mut()) {
                tn.next = Some(idx);
            }
        } else {
            self.head = Some(idx);
        }
        self.tail = Some(idx);
    }

    fn touch(&mut self, idx: usize) {
        if self.tail == Some(idx) {
            return;
        }
        self.detach(idx);
        self.push_tail(idx);
    }

    pub fn has(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    pub fn insert(&mut self, key: String, basis: IncomeBasis) -> u32 {
        let count = basis.indexes.len();
        if let Some(&existing_idx) = self.map.get(&key) {
            self.detach(existing_idx);
            if let Some(Some(old_node)) = self.nodes.get_mut(existing_idx) {
                self.total_cells = self.total_cells.saturating_sub(old_node.basis.indexes.len());
                old_node.basis = basis;
            }
            self.total_cells = self.total_cells.saturating_add(count);
            self.push_tail(existing_idx);
            return 0;
        }

        let mut evictions: u32 = 0;
        while let Some(oldest_idx) = self.head {
            if self.total_cells + count <= self.max_cells {
                break;
            }
            self.detach(oldest_idx);
            if let Some(Some(removed)) = self.nodes.get_mut(oldest_idx).map(|slot| slot.take()) {
                self.map.remove(&removed.key);
                self.total_cells = self.total_cells.saturating_sub(removed.basis.indexes.len());
                self.free.push(oldest_idx);
                evictions += 1;
            }
        }

        if count > self.max_cells {
            return evictions;
        }

        let slot_idx = if let Some(reused) = self.free.pop() {
            self.nodes[reused] = Some(LruBasisNode {
                key: key.clone(),
                basis,
                prev: None,
                next: None,
            });
            reused
        } else {
            let idx = self.nodes.len();
            self.nodes.push(Some(LruBasisNode {
                key: key.clone(),
                basis,
                prev: None,
                next: None,
            }));
            idx
        };
        self.map.insert(key, slot_idx);
        self.total_cells += count;
        self.push_tail(slot_idx);
        evictions
    }

    pub fn rank(
        &mut self,
        key: &str,
        lvl_num: f64,
        min_gap: f64,
        cost_shots: f64,
        cost_potions: f64,
    ) -> Option<Vec<RankedIncomeEntry>> {
        let idx = *self.map.get(key)?;
        self.touch(idx);
        let node = self.nodes.get(idx)?.as_ref()?;
        let basis = &node.basis;
        let len = basis.indexes.len();
        struct SortItem {
            index: u32,
            income: f64,
            held: f64,
            level_diff: f64,
            locale_rank: u32,
        }
        let mut items = Vec::with_capacity(len.min(128));
        for i in 0..len {
            let spot_lvl = basis.spot_levels[i];
            if spot_lvl - lvl_num < min_gap {
                continue;
            }
            let income =
                basis.moneys[i] - basis.shots[i] * cost_shots - basis.potions[i] * cost_potions;
            if income > 0.0 {
                items.push(SortItem {
                    index: basis.indexes[i],
                    income,
                    held: income * basis.shares[i],
                    level_diff: (spot_lvl - lvl_num).abs(),
                    locale_rank: basis.locale_ranks[i],
                });
            }
        }
        items.sort_by(|a, b| {
            cmp_f64_desc(a.held, b.held)
                .then_with(|| cmp_f64_asc(a.level_diff, b.level_diff))
                .then_with(|| a.locale_rank.cmp(&b.locale_rank))
        });
        items.truncate(64);
        Some(
            items
                .into_iter()
                .map(|x| RankedIncomeEntry {
                    index: x.index,
                    income: x.income,
                    held: x.held,
                })
                .collect(),
        )
    }
}

// --- FixtureTable (non-native packed table evaluation) ---

#[derive(Clone, Debug)]
pub struct FixtureFieldLayout {
    pub width: usize,
    pub fields: usize,
    pub num_gaps: usize,
    pub has_gates: bool,
    pub has_gate_shares: bool,
    pub min_gap: usize,
    pub ref_gap: usize,
    pub kph: usize,
    pub busy: usize,
    pub deaths: usize,
    pub exp: usize,
    pub sp: usize,
    pub shots: usize,
    pub potions: usize,
    pub stacks: isize,
    pub fight: isize,
    pub rest: isize,
    pub taken: isize,
    pub spell_taken: isize,
    pub cap: isize,
    pub mix: isize,
    pub gate: isize,
    pub hp_lost: isize,
    pub mp_lost: isize,
}

#[derive(Clone, Debug)]
pub struct RoleBandCurves {
    pub kph: Vec<f64>,
    pub fight: Vec<f64>,
    pub exp: Vec<f64>,
    pub busy: Vec<f64>,
    pub deaths: Vec<f64>,
    pub taken: Vec<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct SpotProdSummary {
    pub id: u32,
    pub total_cap: f64,
    pub ids: Vec<f64>,
    pub prods: Vec<f64>,
}

#[derive(Clone, Debug)]
pub struct FixtureCombatOut {
    pub row_idx: usize,
    pub num_base: usize,
    pub curve_idx: usize,
    pub gap: f64,
    pub ref_gap: f64,
    pub g_idx: usize,
    pub g_frac: f64,
    pub r_idx: usize,
    pub r_frac: f64,
    pub kills: f64,
    pub cap: f64,
    pub production: f64,
    pub mask: u32,
    pub fight: f64,
    pub rest: f64,
    pub busy: f64,
    pub fight_ratio: f64,
    pub exp_ratio: f64,
    pub busy_ratio: f64,
    pub taken_ratio: f64,
    pub deaths_delta: f64,
    pub gap_factor: f64,
    pub row_exp: f64,
    pub row_sp: f64,
    pub row_deaths: f64,
    pub row_shots: f64,
    pub row_potions: f64,
    pub row_stacks: Option<f64>,
    pub row_busy: f64,
    pub row_taken: f64,
    pub row_spell_taken: f64,
    pub row_hp_lost: f64,
    pub row_mp_lost: f64,
    pub spot_at10: f64,
    pub spot_at50: f64,
    pub mob_accur: f64,
    pub mob_evasion: f64,
}

#[derive(Clone, Debug)]
pub struct FixtureCycleOut {
    pub kph: f64,
    pub cap: f64,
    pub fight: f64,
    pub rest: f64,
    pub taken: f64,
    pub spell_taken: f64,
    pub hp_lost: f64,
    pub mp_lost: f64,
    pub deaths: f64,
    pub money: f64,
    pub shots: f64,
    pub potions: f64,
    pub mob_accur: f64,
    pub mob_evasion: f64,
}

pub struct FixtureTable {
    pub spot_count: usize,
    pub role_count: usize,
    pub max_band: usize,
    pub band_levels: f64,
    pub max_level: f64,
    pub deep_blue_gap: f64,
    pub spot_levels: Vec<f64>,
    pub spot_min_gaps: Vec<f64>,
    pub spot_at10: Vec<f64>,
    pub spot_at50: Vec<f64>,
    pub spot_fallback_cap: Vec<f64>,
    pub spot_accur: Vec<f64>,
    pub spot_evasion: Vec<f64>,
    pub gaps: Vec<f64>,
    pub gap_first: f64,
    pub gap_last_idx: isize,
    pub gap_last: f64,
    pub gap_step: f64,
    pub gap_uniform: bool,
    pub layout: FixtureFieldLayout,
    pub cells: Vec<i32>,
    pub numbers: Vec<f64>,
    pub gates: Vec<f64>,
    pub gate_shares: Vec<f64>,
    pub has_gate: Vec<u8>,
    pub mix: Vec<f64>,
    pub mix_start: Vec<i32>,
    pub curves: Vec<RoleBandCurves>, // indexed by r * (max_band + 1) + band
    pub species_fast: Vec<i32>,
    pub species_map: HashMap<i64, f64>,
    pub prod_summaries: Vec<Option<SpotProdSummary>>,
    pub prod_cache_keys: Vec<i32>,
    pub prod_cache_ids: Vec<u32>,
    pub prod_cache_vals: Vec<f64>,
}

impl FixtureTable {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        spot_count: usize,
        role_count: usize,
        max_band: usize,
        band_levels: f64,
        max_level: f64,
        deep_blue_gap: f64,
        spot_levels: Vec<f64>,
        spot_at10: Vec<f64>,
        spot_at50: Vec<f64>,
        spot_fallback_cap: Vec<f64>,
        spot_accur: Vec<f64>,
        spot_evasion: Vec<f64>,
        gaps: Vec<f64>,
        layout: FixtureFieldLayout,
        cells: Vec<i32>,
        numbers: Vec<f64>,
        gates: Vec<f64>,
        gate_shares: Vec<f64>,
        has_gate: Vec<u8>,
        mix: Vec<f64>,
        mix_start: Vec<i32>,
        curves: Vec<RoleBandCurves>,
    ) -> Result<Self, String> {
        if spot_levels.len() < spot_count
            || spot_at10.len() < spot_count
            || spot_at50.len() < spot_count
            || spot_fallback_cap.len() < spot_count
            || spot_accur.len() < spot_count
            || spot_evasion.len() < spot_count
        {
            return Err("spot arrays shorter than spot_count".to_string());
        }
        if cells.len() < spot_count.saturating_mul(layout.width) {
            return Err("cells buffer too small".to_string());
        }
        let expected_curves = role_count.saturating_mul(max_band + 1);
        if curves.len() < expected_curves {
            return Err("curves buffer smaller than role_count * (max_band + 1)".to_string());
        }

        let mut spot_min_gaps = Vec::with_capacity(spot_count);
        for s in 0..spot_count {
            let mut min_g = f64::INFINITY;
            let base = s * layout.width;
            for c in 0..layout.width {
                let idx = cells[base + c];
                if idx >= 0 {
                    let pos = (idx as usize)
                        .saturating_mul(layout.fields)
                        .saturating_add(layout.min_gap);
                    if let Some(&mg) = numbers.get(pos) {
                        if mg < min_g {
                            min_g = mg;
                        }
                    }
                }
            }
            spot_min_gaps.push(min_g);
        }

        let gap_last_idx = (gaps.len() as isize) - 1;
        let gap_first = if gap_last_idx >= 0 { gaps[0] } else { 0.0 };
        let gap_last = if gap_last_idx >= 0 {
            gaps[gap_last_idx as usize]
        } else {
            0.0
        };
        let gap_step = if gap_last_idx >= 1 {
            gaps[1] - gap_first
        } else {
            0.0
        };
        let mut gap_uniform =
            gap_step.is_finite() && gap_step > 0.0 && (gap_last - gap_first).is_finite();
        if gap_uniform {
            for i in 2..=(gap_last_idx as usize) {
                if gaps[i] - gaps[i - 1] != gap_step {
                    gap_uniform = false;
                    break;
                }
            }
        }

        Ok(Self {
            spot_count,
            role_count,
            max_band,
            band_levels: if band_levels > 0.0 { band_levels } else { 1.0 },
            max_level,
            deep_blue_gap,
            spot_levels,
            spot_min_gaps,
            spot_at10,
            spot_at50,
            spot_fallback_cap,
            spot_accur,
            spot_evasion,
            gaps,
            gap_first,
            gap_last_idx,
            gap_last,
            gap_step,
            gap_uniform,
            layout,
            cells,
            numbers,
            gates,
            gate_shares,
            has_gate,
            mix,
            mix_start,
            curves,
            species_fast: vec![-1; SPECIES_FAST_LIMIT],
            species_map: HashMap::new(),
            prod_summaries: vec![None; spot_count],
            prod_cache_keys: vec![-1; PROD_CACHE_SIZE],
            prod_cache_ids: vec![0; PROD_CACHE_SIZE],
            prod_cache_vals: vec![f64::NAN; PROD_CACHE_SIZE],
        })
    }

    pub fn clear_spot_caches(&mut self) {
        self.prod_summaries.fill(None);
        self.prod_cache_ids.fill(0);
    }

    pub fn set_spot_prod(&mut self, s: usize, prod_id: u32, ids: Vec<f64>, prods: Vec<f64>) {
        if s >= self.spot_count {
            return;
        }
        if prod_id == 0 {
            self.prod_summaries[s] = None;
            return;
        }
        let mut total = 0.0;
        let len = ids.len().min(prods.len());
        for &p in &prods[..len] {
            total += p;
        }
        self.prod_summaries[s] = Some(SpotProdSummary {
            id: prod_id,
            total_cap: if total > 0.0 { total } else { f64::NAN },
            ids: ids[..len].to_vec(),
            prods: prods[..len].to_vec(),
        });
    }

    pub fn set_species_levels(&mut self, ids: &[i64], levels: &[f64]) {
        self.species_fast.fill(-1);
        self.species_map.clear();
        let len = ids.len().min(levels.len());
        for i in 0..len {
            let id = ids[i];
            let lvl = levels[i];
            if id >= 0
                && (id as usize) < SPECIES_FAST_LIMIT
                && lvl.is_finite()
                && lvl.fract() == 0.0
                && lvl >= 0.0
                && lvl <= 32767.0
            {
                self.species_fast[id as usize] = lvl as i32;
            } else {
                self.species_map.insert(id, lvl);
            }
        }
    }

    #[inline]
    fn species_level(&self, self_id_f: f64, spot_level: f64) -> f64 {
        if self_id_f.is_finite()
            && self_id_f.fract() == 0.0
            && self_id_f >= 0.0
            && self_id_f < SPECIES_FAST_LIMIT as f64
        {
            let held = self.species_fast[self_id_f as usize];
            if held > 0 {
                return held as f64;
            }
            if held == 0 {
                return spot_level;
            }
        }
        if self_id_f.is_finite() && self_id_f.fract() == 0.0 {
            if let Some(&lvl) = self.species_map.get(&(self_id_f as i64)) {
                return if lvl != 0.0 && lvl.is_finite() {
                    lvl
                } else {
                    spot_level
                };
            }
        }
        spot_level
    }

    pub fn gate_gap_index(&self, gate_base: usize, gap: f64) -> Option<usize> {
        if self.gap_last_idx < 0 || !self.layout.has_gates {
            return None;
        }
        let mut i = self.gap_last_idx as usize;
        if self.gap_uniform {
            if gap <= self.gap_first {
                i = 0;
            } else if gap < self.gap_last {
                let raw = ((gap - self.gap_first) / self.gap_step).floor();
                i = if raw.is_finite() && raw >= 0.0 {
                    (raw as usize).min(self.gap_last_idx as usize)
                } else {
                    0
                };
                while i > 0 && self.gaps[i] > gap {
                    i -= 1;
                }
                while i < (self.gap_last_idx as usize) && self.gaps[i + 1] <= gap {
                    i += 1;
                }
            }
        } else {
            while i > 0 && self.gaps[i] > gap {
                i -= 1;
            }
        }
        let mut value = *self.gates.get(gate_base + i)?;
        if (value == 0.0 || value.is_nan())
            && gap > self.gaps[i]
            && i < (self.gap_last_idx as usize)
        {
            i += 1;
            value = *self.gates.get(gate_base + i)?;
        }
        if value > 0.0 {
            Some(i)
        } else {
            None
        }
    }

    pub fn production_cap_at(&mut self, row_idx: usize, s: usize, mask: u32) -> f64 {
        let Some(prod) = self.prod_summaries.get(s).and_then(|p| p.as_ref()) else {
            return f64::NAN;
        };
        if prod.ids.is_empty() {
            return f64::NAN;
        }
        if self.layout.mix < 0 {
            return prod.total_cap;
        }
        let mix_start = *self.mix_start.get(row_idx).unwrap_or(&0) as usize;
        let mix_end = *self.mix_start.get(row_idx + 1).unwrap_or(&0) as usize;
        if mix_end <= mix_start || mix_end > self.mix.len() {
            return prod.total_cap;
        }
        if mask == 0 {
            return f64::NAN;
        }
        let cacheable = (mask & 255) == mask && row_idx < 0x7f_ffff;
        let mut key: i32 = 0;
        let mut slot: usize = 0;
        if cacheable {
            key = ((row_idx << 8) | (mask as usize)) as i32;
            slot = ((key as u32).wrapping_mul(2_654_435_761) >> PROD_CACHE_SHIFT) as usize;
            if self.prod_cache_keys[slot] == key && self.prod_cache_ids[slot] == prod.id {
                return self.prod_cache_vals[slot];
            }
        }

        let mut cap = 0.0;
        for i in 0..prod.ids.len() {
            let id = prod.ids[i];
            let id_nan = id.is_nan();
            let mut at = mix_start;
            while at < mix_end {
                let bit = 1u32.wrapping_shl(((at - mix_start) >> 1) as u32);
                if (mask & bit) != 0 {
                    let mid = self.mix[at];
                    if mid == id || (id_nan && mid.is_nan()) {
                        cap += prod.prods[i];
                        break;
                    }
                }
                at += 2;
            }
        }
        let result = if cap > 0.0 { cap } else { f64::NAN };
        if cacheable {
            self.prod_cache_keys[slot] = key;
            self.prod_cache_ids[slot] = prod.id;
            self.prod_cache_vals[slot] = result;
        }
        result
    }

    pub fn kill_gap_factor_at(
        &self,
        row_idx: usize,
        level: f64,
        spot_level: f64,
        mask: u32,
    ) -> f64 {
        if self.layout.mix < 0 {
            return exp_gap_factor(level - spot_level);
        }
        let mix_start = *self.mix_start.get(row_idx).unwrap_or(&0) as usize;
        let mix_end = *self.mix_start.get(row_idx + 1).unwrap_or(&0) as usize;
        if mix_end <= mix_start || mix_end > self.mix.len() {
            return exp_gap_factor(level - spot_level);
        }
        let mut factor = 0.0;
        let mut weight = 0.0;
        let mut at = mix_start;
        while at < mix_end {
            let bit = 1u32.wrapping_shl(((at - mix_start) >> 1) as u32);
            if (mask & bit) != 0 {
                let share = if at + 1 < mix_end {
                    self.mix[at + 1]
                } else {
                    f64::NAN
                };
                let sp_lvl = self.species_level(self.mix[at], spot_level);
                factor += share * exp_gap_factor(level - sp_lvl);
                weight += share;
            }
            at += 2;
        }
        if weight > 0.0 {
            factor / weight
        } else {
            exp_gap_factor(level - spot_level)
        }
    }

    pub fn masked_mix_key(&self, row_idx: usize, mask: u32) -> String {
        if self.layout.mix < 0 {
            return String::new();
        }
        let mix_start = *self.mix_start.get(row_idx).unwrap_or(&0) as usize;
        let mix_end = *self.mix_start.get(row_idx + 1).unwrap_or(&0) as usize;
        if mix_end <= mix_start || mix_end > self.mix.len() {
            return String::new();
        }
        let mut out = String::new();
        let mut at = mix_start;
        while at < mix_end {
            let bit = 1u32.wrapping_shl(((at - mix_start) >> 1) as u32);
            if (mask & bit) != 0 {
                if at + 1 < mix_end {
                    out.push_str(&format!("{}:{},", self.mix[at], self.mix[at + 1]));
                } else {
                    out.push_str(&format!("{}:undefined,", self.mix[at]));
                }
            }
            at += 2;
        }
        out
    }

    #[inline]
    fn gap_coord(&self, gap: f64) -> (usize, f64) {
        if self.gap_last_idx < 0 {
            return (0, f64::NEG_INFINITY);
        }
        let g_last = self.gap_last_idx as usize;
        if gap <= self.gap_first {
            (0, f64::NEG_INFINITY)
        } else if gap >= self.gap_last {
            (g_last, f64::NEG_INFINITY)
        } else if self.gap_step > 0.0 {
            let idx = (((gap - self.gap_first) / self.gap_step).floor() as usize).min(g_last);
            let diff = gap - self.gaps[idx];
            if diff == 0.0 {
                (idx, f64::NEG_INFINITY)
            } else {
                (idx, diff / self.gap_step)
            }
        } else {
            (0, f64::NEG_INFINITY)
        }
    }

    pub fn combat(
        &mut self,
        s: usize,
        r: usize,
        cell_base: usize,
        bot_level: f64,
    ) -> Option<FixtureCombatOut> {
        if s >= self.spot_count || r >= self.role_count {
            return None;
        }
        let spot_level = self.spot_levels[s];
        let gap = bot_level - spot_level;
        if gap > self.deep_blue_gap {
            return None;
        }
        let row_idx_i = *self.cells.get(s * self.layout.width + cell_base)?;
        if row_idx_i < 0 {
            return None;
        }
        let row_idx = row_idx_i as usize;
        let num_base = row_idx * self.layout.fields;
        if num_base + self.layout.fields > self.numbers.len() {
            return None;
        }
        let min_gap = self.numbers[num_base + self.layout.min_gap];
        if !(gap >= min_gap) {
            return None;
        }

        let has_gate = self.layout.gate >= 0
            && *self.has_gate.get(row_idx).unwrap_or(&0) != 0
            && self.layout.has_gates;
        let mut gate_base = 0usize;
        let mut gate_cap = 0.0;
        let mut mask = ALL_SPECIES_MASK;
        let mut gate_share = 1.0;
        if has_gate {
            gate_base = row_idx * self.layout.num_gaps;
            let gi = self.gate_gap_index(gate_base, gap)?;
            let gate_val = self.gates[gate_base + gi];
            gate_cap = (gate_val / 256.0).floor();
            mask = (gate_val % 256.0) as u32;
            if self.layout.has_gate_shares {
                if let Some(&held_share) = self.gate_shares.get(gate_base + gi) {
                    if held_share > 0.0 {
                        gate_share = held_share.min(1.0);
                    }
                }
            }
        }

        let band = if spot_level.is_finite() {
            ((spot_level / self.band_levels).floor() as isize).clamp(0, self.max_band as isize)
                as usize
        } else {
            0
        };
        let curve_idx = r * (self.max_band + 1) + band;
        let ref_gap = self.numbers[num_base + self.layout.ref_gap];
        let (g_idx, g_frac) = self.gap_coord(gap);
        let (r_idx, r_frac) = self.gap_coord(ref_gap);

        let kph = self.numbers[num_base + self.layout.kph];
        let kph_ratio = ratio_interp(&self.curves[curve_idx].kph, r_idx, r_frac, g_idx, g_frac);
        let measured = kph * kph_ratio;
        let production = self.production_cap_at(row_idx, s, mask) * gate_share;
        let raw_cap = if has_gate {
            gate_cap
        } else if self.layout.cap >= 0 {
            self.numbers[num_base + (self.layout.cap as usize)]
        } else {
            self.spot_fallback_cap[s]
        };
        let cap = if production.is_nan() {
            raw_cap
        } else {
            raw_cap.min(production)
        };

        let mut ref_walk = 0.0;
        let mut gap_walk = 0.0;
        if has_gate && gate_cap > 0.0 {
            if let Some(ref_gi) = self.gate_gap_index(gate_base, ref_gap) {
                let ref_cap = (self.gates[gate_base + ref_gi] / 256.0).floor();
                if ref_cap > 0.0 {
                    ref_walk = 3600.0 / ref_cap;
                    gap_walk = 3600.0 / gate_cap;
                }
            }
        }

        let mut fight_ratio = 1.0;
        let mut fight = 0.0;
        let mut idle = 0.0;
        if self.layout.fight >= 0 {
            let f_col = self.layout.fight as usize;
            let r_col = self.layout.rest as usize;
            fight_ratio = ratio_interp(&self.curves[curve_idx].fight, r_idx, r_frac, g_idx, g_frac);
            let row_fight = self.numbers[num_base + f_col];
            fight = (row_fight - ref_walk).max(0.0) * fight_ratio + gap_walk;
            idle = (3600.0 / kph - row_fight - self.numbers[num_base + r_col]).max(0.0);
        }
        let busy = fight.max(3600.0 / walked(kph, ref_walk, gap_walk, measured) - idle);
        let kills = (3600.0 / (busy + idle)).min(cap);
        if !(kills > 0.0) {
            return None;
        }

        let curve = &self.curves[curve_idx];
        let exp_ratio = ratio_interp(&curve.exp, r_idx, r_frac, g_idx, g_frac);
        let busy_ratio = ratio_interp(&curve.busy, r_idx, r_frac, g_idx, g_frac);
        let taken_ratio = ratio_interp(&curve.taken, r_idx, r_frac, g_idx, g_frac);
        let deaths_delta =
            interp(&curve.deaths, g_idx, g_frac) - interp(&curve.deaths, r_idx, r_frac);
        let gap_factor = self.kill_gap_factor_at(row_idx, bot_level, spot_level, mask);

        let read_opt = |col: isize| -> f64 {
            if col >= 0 {
                self.numbers[num_base + (col as usize)]
            } else {
                0.0
            }
        };
        let row_stacks = if self.layout.stacks < 0 {
            None
        } else {
            let v = self.numbers[num_base + (self.layout.stacks as usize)];
            if v.is_nan() {
                None
            } else {
                Some(v)
            }
        };

        Some(FixtureCombatOut {
            row_idx,
            num_base,
            curve_idx,
            gap,
            ref_gap,
            g_idx,
            g_frac,
            r_idx,
            r_frac,
            kills,
            cap,
            production,
            mask,
            fight,
            rest: busy - fight,
            busy,
            fight_ratio,
            exp_ratio,
            busy_ratio,
            taken_ratio,
            deaths_delta,
            gap_factor,
            row_exp: self.numbers[num_base + self.layout.exp],
            row_sp: self.numbers[num_base + self.layout.sp],
            row_deaths: self.numbers[num_base + self.layout.deaths],
            row_shots: self.numbers[num_base + self.layout.shots],
            row_potions: self.numbers[num_base + self.layout.potions],
            row_stacks,
            row_busy: self.numbers[num_base + self.layout.busy],
            row_taken: read_opt(self.layout.taken),
            row_spell_taken: read_opt(self.layout.spell_taken),
            row_hp_lost: read_opt(self.layout.hp_lost),
            row_mp_lost: read_opt(self.layout.mp_lost),
            spot_at10: self.spot_at10[s],
            spot_at50: self.spot_at50[s],
            mob_accur: self.spot_accur[s],
            mob_evasion: self.spot_evasion[s],
        })
    }

    pub fn value_from_combat(
        &self,
        c: &FixtureCombatOut,
        exp_rate: f64,
        sp_rate: f64,
        drop_rate: f64,
        has_rewards: bool,
        r_adena: f64,
        r_drop: f64,
        r_spoil: f64,
        r_load: f64,
    ) -> SpotValueRow {
        let loot_factor = loot_rate_factor(c.spot_at10, c.spot_at50, drop_rate);
        let busy = if self.layout.fight < 0 {
            c.row_busy * c.busy_ratio
        } else {
            c.busy
        };
        SpotValueRow {
            kills: c.kills,
            deaths: c.kills * (c.row_deaths + c.deaths_delta).max(0.0),
            exp: c.kills * (c.row_exp * c.exp_ratio * c.gap_factor) * exp_rate,
            sp: c.kills * c.row_sp * c.exp_ratio * c.gap_factor * sp_rate,
            adena: c.kills * r_adena,
            drop_loot: c.kills * r_drop,
            spoil_loot: c.kills * r_spoil,
            loot: c.kills * (r_drop + r_spoil),
            reward_is_npc: has_rewards,
            shots: c.kills * c.row_shots * c.busy_ratio,
            potions: c.kills * c.row_potions * c.busy_ratio,
            stacks: c.row_stacks.map(|st| c.kills * st * loot_factor),
            load: c.kills * r_load,
            busy_share: (c.kills * busy / 3600.0).min(1.0),
            production: if c.production.is_nan() {
                None
            } else {
                Some(c.production)
            },
        }
    }

    pub fn cycle_from_combat(
        &self,
        c: &FixtureCombatOut,
        row: &SpotValueRow,
    ) -> Option<FixtureCycleOut> {
        if self.layout.fight < 0 {
            return None;
        }
        let kph = row.kills;
        Some(FixtureCycleOut {
            kph,
            cap: c.cap,
            fight: c.fight,
            rest: c.rest,
            taken: c.row_taken * c.taken_ratio,
            spell_taken: if self.layout.spell_taken < 0 {
                0.0
            } else {
                c.row_spell_taken * c.taken_ratio
            },
            hp_lost: c.row_hp_lost * c.taken_ratio,
            mp_lost: c.row_mp_lost * c.fight_ratio,
            deaths: row.deaths / kph,
            money: (row.adena + row.loot) / kph,
            shots: row.shots / kph,
            potions: row.potions / kph,
            mob_accur: c.mob_accur,
            mob_evasion: c.mob_evasion,
        })
    }

    pub fn kills(&mut self, s: usize, r: usize, cell_base: usize, bot_level: f64) -> Option<f64> {
        self.combat(s, r, cell_base, bot_level).map(|c| c.kills)
    }

    pub fn reference_level(&self, s: usize, r: usize, cell_base: usize) -> Option<f64> {
        if s >= self.spot_count || r >= self.role_count {
            return None;
        }
        let row_idx = *self.cells.get(s * self.layout.width + cell_base)?;
        if row_idx < 0 {
            return None;
        }
        let pos = (row_idx as usize) * self.layout.fields + self.layout.ref_gap;
        let ref_gap = *self.numbers.get(pos)?;
        Some(self.spot_levels[s] + ref_gap)
    }

    pub fn best_exp_index(
        &mut self,
        r: usize,
        cell_base: usize,
        bot_level: f64,
        exp_rate: f64,
        spot_rooms: &[f64],
    ) -> Option<usize> {
        let mut best_index: Option<usize> = None;
        let mut best_held = 0.0;
        for s in 0..self.spot_count {
            let gap = bot_level - self.spot_levels[s];
            if gap > self.deep_blue_gap || !(gap >= self.spot_min_gaps[s]) {
                continue;
            }
            let Some(c) = self.combat(s, r, cell_base, bot_level) else {
                continue;
            };
            let exp = c.kills * (c.row_exp * c.exp_ratio * c.gap_factor) * exp_rate;
            let room = *spot_rooms.get(s).unwrap_or(&1.0);
            let share = if c.production > 0.0 && c.kills > 0.0 {
                hunt_share(c.production, room, c.kills)
            } else {
                1.0
            };
            let held = exp * share;
            if best_index.is_none() || held > best_held {
                best_index = Some(s);
                best_held = held;
            }
        }
        best_index
    }
}

// ============================================================================
// Part B: SpotService Geometry, Cutting, Joining, Suitability, Arrival
// ============================================================================

#[inline]
pub fn distance2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    (dx * dx + dy * dy).sqrt()
}

pub fn stable_hash_utf16(text: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for unit in text.encode_utf16() {
        hash ^= unit as u32;
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

pub fn is_grid_spot_id(spot_id: &str) -> bool {
    let (main, _rest) = match spot_id.split_once(':') {
        Some((m, r)) => {
            if r.is_empty() {
                return false;
            }
            (m, Some(r))
        }
        None => (spot_id, None),
    };
    let Some((x_part, y_part)) = main.split_once('_') else {
        return false;
    };
    is_signed_digits(x_part) && is_signed_digits(y_part)
}

fn is_signed_digits(part: &str) -> bool {
    let rest = part.strip_prefix('-').unwrap_or(part);
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}

pub fn constrain_to_spot_grid(
    spot_id: &str,
    anchor_x: f64,
    anchor_y: f64,
    loc_x: f64,
    loc_y: f64,
    cell_size: f64,
) -> (f64, f64) {
    if !is_grid_spot_id(spot_id) || !(cell_size > 0.0) {
        return (loc_x, loc_y);
    }
    let gx = (anchor_x / cell_size).floor();
    let gy = (anchor_y / cell_size).floor();
    let min_x = gx * cell_size;
    let max_x = (gx + 1.0) * cell_size - 1.0;
    let min_y = gy * cell_size;
    let max_y = (gy + 1.0) * cell_size - 1.0;
    (
        loc_x.min(max_x).max(min_x),
        loc_y.min(max_y).max(min_y),
    )
}

pub fn spawn_area(coords_xy: &[f64], cells: u32, cell_size: f64) -> Option<f64> {
    let n = coords_xy.len() / 2;
    if n == 0 {
        return None;
    }
    let nf = n as f64;
    let mut sx = 0.0;
    let mut sy = 0.0;
    let mut sxx = 0.0;
    let mut syy = 0.0;
    for i in 0..n {
        let x = coords_xy[i * 2];
        let y = coords_xy[i * 2 + 1];
        sx += x;
        sy += y;
        sxx += x * x;
        syy += y * y;
    }
    let mx = sx / nf;
    let my = sy / nf;
    let vx = (sxx / nf - mx * mx).max(0.0);
    let vy = (syy / nf - my * my).max(0.0);

    let mut nearest = 0.0;
    if n > 1 {
        for at in 0..n {
            let ax = coords_xy[at * 2];
            let ay = coords_xy[at * 2 + 1];
            let mut best = f64::INFINITY;
            for other in 0..n {
                if other == at {
                    continue;
                }
                let dx = coords_xy[other * 2] - ax;
                let dy = coords_xy[other * 2 + 1] - ay;
                let d2 = dx * dx + dy * dy;
                if d2 < best {
                    best = d2;
                }
            }
            nearest += best.sqrt() / nf;
        }
    }
    let max_area = (cells as f64) * cell_size * cell_size;
    let spread_area = 12.0 * (vx * vy).sqrt();
    let walk_area = 4.0 * nf * nearest * nearest;
    Some(js_round(max_area.min(spread_area.max(walk_area))))
}

pub fn level_mix(
    levels: &[f64],
    counts: &[f64],
    fallback_min: f64,
    fallback_max: f64,
) -> (f64, f64) {
    let len = levels.len().min(counts.len());
    let mut n = 0.0;
    let mut sum = 0.0;
    let mut squares = 0.0;
    for i in 0..len {
        let count = if counts[i].is_finite() {
            counts[i]
        } else {
            0.0
        };
        let lvl = levels[i];
        n += count;
        sum += lvl * count;
        squares += lvl * lvl * count;
    }
    if n > 0.0 {
        let mean = sum / n;
        let sd = (squares / n - mean * mean).max(0.0).sqrt();
        (mean - sd, mean + sd)
    } else {
        (fallback_min, fallback_max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HuntBandOut {
    pub min: f64,
    pub max: f64,
}

#[inline]
pub fn hunt_band(target_level: f64, min_gap: Option<f64>, max_gap: Option<f64>) -> HuntBandOut {
    let level = finite_or(target_level, 1.0).max(1.0);
    let min_g = finite_or(
        min_gap.unwrap_or(DEFAULT_MIN_HUNT_LEVEL_GAP),
        DEFAULT_MIN_HUNT_LEVEL_GAP,
    );
    let max_g = finite_or(
        max_gap.unwrap_or(DEFAULT_MAX_HUNT_LEVEL_GAP),
        DEFAULT_MAX_HUNT_LEVEL_GAP,
    );
    HuntBandOut {
        min: (level + min_g).max(1.0),
        max: (level + max_g).max(1.0),
    }
}

pub fn eligible_density(
    has_counts: bool,
    levels: &[f64],
    counts: &[f64],
    min_level: f64,
    max_level: f64,
    density: f64,
    target_level: f64,
    min_gap: Option<f64>,
    max_gap: Option<f64>,
) -> f64 {
    let band = hunt_band(target_level, min_gap, max_gap);
    if has_counts {
        let len = levels.len().min(counts.len());
        let mut total = 0.0;
        let span = band.max - band.min;
        if span >= 0.0 && span <= 512.0 {
            let mut lvl = band.min;
            while lvl <= band.max {
                for i in 0..len {
                    if levels[i] == lvl {
                        let c = counts[i];
                        if c.is_finite() {
                            total += c;
                        }
                    }
                }
                lvl += 1.0;
            }
        } else {
            for i in 0..len {
                let l = levels[i];
                if l >= band.min && l <= band.max && (l - band.min).fract() == 0.0 {
                    let c = counts[i];
                    if c.is_finite() {
                        total += c;
                    }
                }
            }
        }
        return total;
    }
    if max_level < band.min || min_level > band.max {
        0.0
    } else {
        density.min((density * 0.5).max(1.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelFitOut {
    pub band: HuntBandOut,
    pub eligible_density: f64,
    pub eligible_ratio: f64,
    pub average_gap: f64,
    pub dangerous_level_span: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn level_fit(
    has_counts: bool,
    levels: &[f64],
    counts: &[f64],
    min_level: f64,
    max_level: f64,
    avg_level: f64,
    density: f64,
    target_level: f64,
    min_gap: Option<f64>,
    max_gap: Option<f64>,
) -> LevelFitOut {
    let band = hunt_band(target_level, min_gap, max_gap);
    let eligible = eligible_density(
        has_counts,
        levels,
        counts,
        min_level,
        max_level,
        density,
        target_level,
        min_gap,
        max_gap,
    );
    let safe_density = if density.is_nan() || density == 0.0 {
        1.0
    } else {
        density.max(1.0)
    };
    let ratio = eligible / safe_density;
    let eff_avg = if avg_level != 0.0 && !avg_level.is_nan() {
        avg_level
    } else if min_level != 0.0 && !min_level.is_nan() {
        min_level
    } else {
        1.0
    };
    let target = if target_level != 0.0 && !target_level.is_nan() {
        target_level.max(1.0)
    } else {
        1.0
    };
    let eff_max = if max_level != 0.0 && !max_level.is_nan() {
        max_level
    } else {
        eff_avg
    };
    let raw_max_gap = max_gap.unwrap_or(DEFAULT_MAX_HUNT_LEVEL_GAP);
    let diff = eff_max - (target + raw_max_gap);
    let dangerous = if diff.is_nan() { f64::NAN } else { diff.max(0.0) };
    LevelFitOut {
        band,
        eligible_density: eligible,
        eligible_ratio: ratio,
        average_gap: (eff_avg - target).abs(),
        dangerous_level_span: dangerous,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn is_suitable(
    has_counts: bool,
    levels: &[f64],
    counts: &[f64],
    min_level: f64,
    max_level: f64,
    avg_level: f64,
    density: f64,
    target_level: f64,
    min_gap: Option<f64>,
    max_gap: Option<f64>,
    min_eligible_density: Option<f64>,
    min_eligible_ratio: Option<f64>,
) -> bool {
    let fit = level_fit(
        has_counts,
        levels,
        counts,
        min_level,
        max_level,
        avg_level,
        density,
        target_level,
        min_gap,
        max_gap,
    );
    let min_d = min_eligible_density
        .unwrap_or(MIN_ELIGIBLE_DENSITY as f64)
        .max(1.0);
    let min_r = min_eligible_ratio.unwrap_or(0.25).clamp(0.0, 1.0);
    fit.eligible_density >= min_d && fit.eligible_ratio >= min_r
}

// --- Spot Cutting, Fragment Joining, Aggregation ---

#[derive(Clone, Debug)]
pub struct SpawnBuildItem {
    pub cell_key: String,
    pub gx: i32,
    pub gy: i32,
    pub suffix: String,
    pub area_id: Option<String>,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub level: i32,
    pub name: String,
    pub self_id: i64,
    pub npc_key: String,
    pub production: f64,
    pub record_idx: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PieceFloor {
    pub cell: String,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpotJoinEntry {
    pub id: String,
    pub cell: String,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpotNpcEntry {
    pub self_id: i64,
    pub name: String,
    pub level: i32,
    pub count: u32,
    pub production: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpotLevelCount {
    pub level: i32,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct BuiltSpot {
    pub id: String,
    pub name: String,
    pub center_x: f64,
    pub center_y: f64,
    pub center_z: f64,
    pub min_level: i32,
    pub max_level: i32,
    pub avg_level: f64,
    pub density: u32,
    pub npc_names: Vec<String>,
    pub npc_self_ids: Vec<i64>,
    pub npc_entries: Vec<SpotNpcEntry>,
    pub arrival_xyz: Vec<f64>,
    pub level_counts: Vec<SpotLevelCount>,
    pub dominant_levels: Vec<SpotLevelCount>,
    pub partitioned_area_id: Option<String>,
    pub floor: Option<PieceFloor>,
    pub joins: Option<Vec<SpotJoinEntry>>,
    pub spawn_area: Option<f64>,
    pub record_indices: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct BuiltSpotsResult {
    pub spots: Vec<BuiltSpot>,
    pub cell_count: u32,
    pub split_floors: u32,
    pub joined_fragments: u32,
}

struct CellBucket {
    key: String,
    gx: i32,
    gy: i32,
    suffix: String,
    area_id: Option<String>,
    items: Vec<usize>, // indices into spawns
}

struct CellPiece {
    id: String,
    key: String,
    gx: i32,
    gy: i32,
    suffix: String,
    area_id: Option<String>,
    floor: Option<PieceFloor>,
    items: Vec<usize>, // indices into spawns
}

pub fn build_spots_from_spawns(
    spawns: &[SpawnBuildItem],
    floor_bound: f64,
    reach: f64,
    cell_size: f64,
) -> BuiltSpotsResult {
    let mut cell_map: HashMap<String, usize> = HashMap::new();
    let mut cells: Vec<CellBucket> = Vec::new();
    for (idx, item) in spawns.iter().enumerate() {
        if let Some(&c_idx) = cell_map.get(&item.cell_key) {
            cells[c_idx].items.push(idx);
        } else {
            let c_idx = cells.len();
            cell_map.insert(item.cell_key.clone(), c_idx);
            cells.push(CellBucket {
                key: item.cell_key.clone(),
                gx: item.gx,
                gy: item.gy,
                suffix: item.suffix.clone(),
                area_id: item.area_id.clone(),
                items: vec![idx],
            });
        }
    }

    // 1. Cut each cell by height (floorsOf + cellPieces)
    let mut pieces: Vec<CellPiece> = Vec::new();
    for cell in &cells {
        let mut heights: Vec<f64> = cell.items.iter().map(|&i| spawns[i].z).collect();
        heights.sort_by(|a, b| cmp_f64_asc(*a, *b));
        let mut tops: Vec<f64> = Vec::new();
        for at in 1..heights.len() {
            if heights[at] - heights[at - 1] > floor_bound {
                tops.push(heights[at - 1]);
            }
        }
        let mut floors: Vec<Vec<usize>> = vec![Vec::new(); tops.len() + 1];
        for &item_idx in &cell.items {
            let z = spawns[item_idx].z;
            let mut floor = 0;
            while floor < tops.len() && z > tops[floor] {
                floor += 1;
            }
            floors[floor].push(item_idx);
        }
        let mut main = 0usize;
        for at in 1..floors.len() {
            if floors[at].len() > floors[main].len() {
                main = at;
            }
        }
        let lowest: Vec<f64> = floors
            .iter()
            .map(|fl| {
                fl.iter()
                    .map(|&i| spawns[i].z)
                    .fold(f64::INFINITY, f64::min)
            })
            .collect();
        let highest: Vec<f64> = floors
            .iter()
            .map(|fl| {
                fl.iter()
                    .map(|&i| spawns[i].z)
                    .fold(f64::NEG_INFINITY, f64::max)
            })
            .collect();
        let num_floors = floors.len();
        for (at, floor_items) in floors.into_iter().enumerate() {
            let id = if at == main {
                cell.key.clone()
            } else {
                format!("{}:f{}", cell.key, at + 1)
            };
            let floor_meta = if num_floors < 2 {
                None
            } else {
                Some(PieceFloor {
                    cell: cell.key.clone(),
                    low: if at > 0 {
                        Some((highest[at - 1] + lowest[at]) / 2.0)
                    } else {
                        None
                    },
                    high: if at + 1 < num_floors {
                        Some((highest[at] + lowest[at + 1]) / 2.0)
                    } else {
                        None
                    },
                })
            };
            pieces.push(CellPiece {
                id,
                key: cell.key.clone(),
                gx: cell.gx,
                gy: cell.gy,
                suffix: cell.suffix.clone(),
                area_id: cell.area_id.clone(),
                floor: floor_meta,
                items: floor_items,
            });
        }
    }

    // 2. Join edge fragments (joinedPieces)
    let mut by_cell: HashMap<String, Vec<usize>> = HashMap::new();
    for (p_idx, piece) in pieces.iter().enumerate() {
        by_cell.entry(piece.key.clone()).or_default().push(p_idx);
    }
    let mut target: Vec<Option<usize>> = vec![None; pieces.len()];
    for (p_idx, piece) in pieces.iter().enumerate() {
        if piece.items.len() >= MIN_ELIGIBLE_DENSITY {
            continue;
        }
        let mut best: Option<(usize, usize, f64)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let neighbor_key = format!("{}_{}{}", piece.gx + dx, piece.gy + dy, piece.suffix);
                let Some(others) = by_cell.get(&neighbor_key) else {
                    continue;
                };
                for &other_idx in others {
                    let other = &pieces[other_idx];
                    let mut links = 0usize;
                    let mut nearest = f64::INFINITY;
                    for &i_idx in &piece.items {
                        let item = &spawns[i_idx];
                        let mut distance = f64::INFINITY;
                        for &s_idx in &other.items {
                            let spawn = &spawns[s_idx];
                            if spawn.npc_key != item.npc_key
                                || (spawn.z - item.z).abs() > floor_bound
                            {
                                continue;
                            }
                            let d = (spawn.x - item.x).hypot(spawn.y - item.y);
                            if d < distance {
                                distance = d;
                            }
                        }
                        if distance <= reach {
                            links += 1;
                            if distance < nearest {
                                nearest = distance;
                            }
                        }
                    }
                    if links > 0 {
                        let better = match best {
                            None => true,
                            Some((_, b_links, b_near)) => {
                                links > b_links || (links == b_links && nearest < b_near)
                            }
                        };
                        if better {
                            best = Some((other_idx, links, nearest));
                        }
                    }
                }
            }
        }
        if let Some((other_idx, _, _)) = best {
            target[p_idx] = Some(other_idx);
        }
    }

    let larger_piece = |a: usize, b: usize| -> usize {
        let la = pieces[a].items.len();
        let lb = pieces[b].items.len();
        if lb > la || (lb == la && pieces[b].id < pieces[a].id) {
            b
        } else {
            a
        }
    };

    let mut roots: Vec<usize> = vec![0; pieces.len()];
    let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
    for p_idx in 0..pieces.len() {
        let mut path: Vec<usize> = Vec::new();
        let mut at = p_idx;
        while let Some(next) = target[at] {
            if path.contains(&at) {
                break;
            }
            path.push(at);
            at = next;
        }
        let mut root = at;
        if let Some(mut step) = target[at] {
            while step != at {
                root = larger_piece(root, step);
                let Some(next) = target[step] else {
                    break;
                };
                step = next;
            }
        }
        roots[p_idx] = root;
        members.entry(root).or_default().push(p_idx);
    }

    // 3. Build spot records (spotOfPieces)
    let mut spots = Vec::with_capacity(members.len());
    let mut split_floors: u32 = 0;
    for (p_idx, piece) in pieces.iter().enumerate() {
        if piece.id != piece.key {
            split_floors += 1;
        }
        let Some(member_idxs) = members.get(&p_idx) else {
            continue;
        };
        let mut count: u32 = 0;
        let mut sum_x = 0.0;
        let mut sum_y = 0.0;
        let mut sum_z = 0.0;
        let mut min_level = i32::MAX;
        let mut max_level = 0i32;
        let mut levels_map: HashMap<i32, u32> = HashMap::new();
        let mut names_order: Vec<String> = Vec::new();
        let mut names_map: HashMap<String, usize> = HashMap::new();
        let mut names_counts: Vec<u32> = Vec::new();
        let mut self_ids_order: Vec<i64> = Vec::new();
        let mut self_ids_map: HashMap<i64, usize> = HashMap::new();
        let mut self_ids_counts: Vec<u32> = Vec::new();
        let mut npcs_map: HashMap<String, usize> = HashMap::new();
        let mut npcs: Vec<SpotNpcEntry> = Vec::new();
        let mut arrival_xyz: Vec<f64> = Vec::new();
        let mut coords_xy: Vec<f64> = Vec::new();
        let mut record_indices: Vec<u32> = Vec::new();
        let mut unique_cells: HashSet<&str> = HashSet::new();
        let mut joins: Vec<SpotJoinEntry> = Vec::new();

        for &m_idx in member_idxs {
            let member = &pieces[m_idx];
            unique_cells.insert(member.key.as_str());
            if m_idx != p_idx {
                joins.push(SpotJoinEntry {
                    id: member.id.clone(),
                    cell: member.key.clone(),
                    low: member.floor.as_ref().and_then(|f| f.low),
                    high: member.floor.as_ref().and_then(|f| f.high),
                });
            }
            for &s_idx in &member.items {
                let item = &spawns[s_idx];
                count += 1;
                sum_x += item.x;
                sum_y += item.y;
                sum_z += item.z;
                if item.level < min_level {
                    min_level = item.level;
                }
                if item.level > max_level {
                    max_level = item.level;
                }
                *levels_map.entry(item.level).or_insert(0) += 1;
                if let Some(&ni) = names_map.get(&item.name) {
                    names_counts[ni] += 1;
                } else {
                    let ni = names_order.len();
                    names_map.insert(item.name.clone(), ni);
                    names_order.push(item.name.clone());
                    names_counts.push(1);
                }
                if item.self_id != 0 {
                    if let Some(&si) = self_ids_map.get(&item.self_id) {
                        self_ids_counts[si] += 1;
                    } else {
                        let si = self_ids_order.len();
                        self_ids_map.insert(item.self_id, si);
                        self_ids_order.push(item.self_id);
                        self_ids_counts.push(1);
                    }
                }
                if let Some(&ei) = npcs_map.get(&item.npc_key) {
                    npcs[ei].count += 1;
                    npcs[ei].production += item.production;
                } else {
                    let ei = npcs.len();
                    npcs_map.insert(item.npc_key.clone(), ei);
                    npcs.push(SpotNpcEntry {
                        self_id: item.self_id,
                        name: item.name.clone(),
                        level: item.level,
                        count: 1,
                        production: item.production,
                    });
                }
                arrival_xyz.push(item.x);
                arrival_xyz.push(item.y);
                arrival_xyz.push(item.z);
                coords_xy.push(item.x);
                coords_xy.push(item.y);
                record_indices.push(item.record_idx);
            }
        }

        // Preserve JS numeric-key Object.entries ascending level order before sorting by count desc
        let mut level_entries: Vec<SpotLevelCount> = levels_map
            .into_iter()
            .map(|(level, c)| SpotLevelCount { level, count: c })
            .collect();
        level_entries.sort_by(|a, b| a.level.cmp(&b.level));
        level_entries.sort_by(|a, b| b.count.cmp(&a.count));

        let mut name_pairs: Vec<(String, u32)> =
            names_order.into_iter().zip(names_counts).collect();
        name_pairs.sort_by(|a, b| b.1.cmp(&a.1));

        let mut self_id_pairs: Vec<(i64, u32)> =
            self_ids_order.into_iter().zip(self_ids_counts).collect();
        self_id_pairs.sort_by(|a, b| a.0.cmp(&b.0));
        self_id_pairs.sort_by(|a, b| b.1.cmp(&a.1));

        npcs.sort_by(|a, b| b.count.cmp(&a.count));
        for entry in &mut npcs {
            entry.production = js_round(entry.production * 100.0) / 100.0;
        }

        let avg_level_raw = if count > 0 {
            level_entries
                .iter()
                .map(|e| (e.level as f64) * (e.count as f64))
                .sum::<f64>()
                / (count as f64)
        } else {
            0.0
        };
        let avg_level = js_round(avg_level_raw * 10.0) / 10.0;

        let npc_names: Vec<String> = name_pairs.into_iter().take(3).map(|(n, _)| n).collect();
        let spot_name = if npc_names.is_empty() {
            "Hunting Ground".to_string()
        } else if npc_names.len() == 1 {
            npc_names[0].clone()
        } else {
            format!("{} fields", npc_names[0])
        };

        let area = spawn_area(&coords_xy, unique_cells.len() as u32, cell_size);
        spots.push(BuiltSpot {
            id: piece.id.clone(),
            name: spot_name,
            center_x: js_round(sum_x / (count as f64)),
            center_y: js_round(sum_y / (count as f64)),
            center_z: js_round(sum_z / (count as f64)),
            min_level,
            max_level,
            avg_level,
            density: count,
            npc_names,
            npc_self_ids: self_id_pairs.into_iter().take(8).map(|(id, _)| id).collect(),
            npc_entries: npcs,
            arrival_xyz,
            dominant_levels: level_entries.iter().take(3).cloned().collect(),
            level_counts: level_entries,
            partitioned_area_id: piece.area_id.clone(),
            floor: piece.floor.clone(),
            joins: if joins.is_empty() { None } else { Some(joins) },
            spawn_area: area,
            record_indices,
        });
    }

    let joined_fragments = pieces.len().saturating_sub(spots.len()) as u32;
    BuiltSpotsResult {
        spots,
        cell_count: cells.len() as u32,
        split_floors,
        joined_fragments,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrivalCandidate {
    pub point_x: f64,
    pub point_y: f64,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub anchor_z: f64,
}

pub fn arrival_candidates(
    seed: &str,
    spot_id: &str,
    points_xyz: &[f64],
    cell_size: f64,
) -> Vec<ArrivalCandidate> {
    let n = points_xyz.len() / 3;
    if n == 0 {
        return Vec::new();
    }
    let anchor_hash = stable_hash_utf16(&format!("{seed}:anchor")) as usize;
    let angle_hash = stable_hash_utf16(&format!("{seed}:angle"));
    let radius_hash = stable_hash_utf16(&format!("{seed}:radius"));
    let angle = ((angle_hash % 360) as f64) * PI / 180.0;
    let radius = 96.0 + ((radius_hash % 161) as f64);
    let dx = angle.cos() * radius;
    let dy = angle.sin() * radius;

    let count = n.min(8);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let idx = (anchor_hash + i) % n;
        let ax = points_xyz[idx * 3];
        let ay = points_xyz[idx * 3 + 1];
        let az = points_xyz[idx * 3 + 2];
        let (px, py) = constrain_to_spot_grid(
            spot_id,
            ax,
            ay,
            js_round(ax + dx),
            js_round(ay + dy),
            cell_size,
        );
        out.push(ArrivalCandidate {
            point_x: px,
            point_y: py,
            anchor_x: ax,
            anchor_y: ay,
            anchor_z: az,
        });
    }
    out
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9 * (1.0 + b.abs())
    }

    #[test]
    fn test_scalar_math_functions() {
        assert_eq!(exp_gap_factor(5.0), 1.0);
        assert_eq!(exp_gap_factor(0.0), 1.0);
        assert!(approx(exp_gap_factor(6.0), 5.0 / 6.0));
        assert!(approx(exp_gap_factor(7.0), (5.0 / 6.0) * (5.0 / 6.0)));
        assert_eq!(exp_gap_factor(f64::NAN), 1.0);

        assert_eq!(hunt_share(0.0, 2.0, 10.0), 1.0);
        assert_eq!(hunt_share(100.0, 2.0, 100.0), 0.5);
        assert_eq!(hunt_share(500.0, 1.0, 100.0), 1.0);

        assert_eq!(loot_rate_factor(0.8, 0.6, 1.0), 1.0);
        assert!(approx(loot_rate_factor(0.8, 0.6, 10.0), 0.8));
        assert!(approx(loot_rate_factor(0.8, 0.6, 50.0), 0.6));
        assert!(approx(loot_rate_factor(0.8, 0.6, 100.0), 0.6));

        let besides = (3600.0 / 200.0 - 6.0) / 0.75;
        assert!(approx(
            walked(200.0, 6.0, 12.0, 150.0),
            3600.0 / (besides + 12.0)
        ));
        assert_eq!(walked(200.0, 6.0, 12.0, 0.0), 0.0);
        assert_eq!(outleveled(18.0, 78.0, 28.0, 9.0), 1);
        assert_eq!(outleveled(18.0, 78.0, 27.0, 9.0), 0);
        assert_eq!(outleveled(18.0, 78.0, f64::NAN, 9.0), 0);
    }

    #[test]
    fn test_filled_and_interp() {
        let filled = filled_curve(&[None, Some(0.5), None, Some(1.0), None], 1.0);
        assert_eq!(filled, vec![0.5, 0.5, 1.0, 1.0, 1.0]);
        let all_none = filled_curve(&[None, None], 0.0);
        assert_eq!(all_none, vec![0.0, 0.0]);
        assert_eq!(interp(&[1.0, 2.0], 0, f64::NEG_INFINITY), 1.0);
        assert!(approx(interp(&[1.0, 2.0], 0, 0.25), 1.25));
        assert!(approx(
            ratio_interp(&[0.5, 1.0], 1, f64::NEG_INFINITY, 0, 0.25),
            0.625
        ));
        assert_eq!(ratio_interp(&[0.0, 1.0], 0, f64::NEG_INFINITY, 1, 0.0), 1.0);
    }

    #[test]
    fn test_value_memo_ring_eviction() {
        let mut memo = ValueMemo::new(3);
        let mk = |k: f64| SpotValueRow {
            kills: k,
            deaths: 0.0,
            exp: 10.0,
            sp: 1.0,
            adena: 2.0,
            drop_loot: 3.0,
            spoil_loot: 0.0,
            loot: 3.0,
            reward_is_npc: true,
            shots: 0.0,
            potions: 0.0,
            stacks: None,
            load: 0.0,
            busy_share: 0.5,
            production: Some(100.0),
        };
        assert_eq!(memo.store(Some(1), None, Some(&mk(1.0))), (0, false));
        assert_eq!(memo.store(Some(2), None, Some(&mk(2.0))), (1, false));
        assert_eq!(memo.store(None, Some("str"), None), (2, false));
        assert_eq!(memo.size(), 3);
        assert_eq!(memo.store(Some(4), None, Some(&mk(4.0))), (0, true));
        assert!(memo.get_slot(Some(1), None).is_none());
        assert_eq!(memo.get_slot(Some(4), None), Some(0));
        assert_eq!(memo.row_at(0).map(|r| r.kills), Some(4.0));
        assert_eq!(memo.row_at(2), None);
        assert_eq!(memo.production_at(0), Some(100.0));
    }

    #[test]
    fn test_income_cache_lru_and_nan_safe_ranking() {
        let mut cache = IncomeBaseCache::new(4);
        let ev1 = cache.insert(
            "b1".into(),
            IncomeBasis {
                indexes: vec![0, 1, 2],
                spot_levels: vec![20.0, 22.0, 20.0],
                locale_ranks: vec![1, 0, 0],
                moneys: vec![100.0, 100.0, 100.0],
                shots: vec![10.0, 10.0, 10.0],
                potions: vec![0.0, 0.0, 0.0],
                shares: vec![1.0, 1.0, 1.0],
            },
        );
        assert_eq!(ev1, 0);
        let ranked = cache.rank("b1", 20.0, -7.0, 1.0, 0.0).unwrap();
        // Tie on held (90.0): idx 0 & 2 have diff=0, idx 2 has lower locale_rank=0.
        assert_eq!(
            ranked.iter().map(|r| r.index).collect::<Vec<_>>(),
            vec![2, 0, 1]
        );
        // Insert b2 with 2 cells -> evicts b1 (3 + 2 > 4)
        let ev2 = cache.insert(
            "b2".into(),
            IncomeBasis {
                indexes: vec![0, 1],
                spot_levels: vec![f64::NAN, 25.0],
                locale_ranks: vec![0, 1],
                moneys: vec![f64::NAN, 50.0],
                shots: vec![0.0, 0.0],
                potions: vec![0.0, 0.0],
                shares: vec![1.0, 1.0],
            },
        );
        assert_eq!(ev2, 1);
        assert!(!cache.has("b1"));
        let r2 = cache.rank("b2", 25.0, -7.0, 0.0, 0.0).unwrap();
        assert_eq!(r2.len(), 1);
        assert_eq!(r2[0].index, 1);
    }

    #[test]
    fn test_spot_service_geometry_and_cutting() {
        assert_eq!(stable_hash_utf16("abc"), 0x1a47_e90b);
        assert!(is_grid_spot_id("-10_12"));
        assert!(is_grid_spot_id("10_10:f2"));
        assert!(!is_grid_spot_id("town_spot"));
        assert_eq!(
            constrain_to_spot_grid("0_0", 100.0, 100.0, -50.0, 7000.0, 6000.0),
            (0.0, 5999.0)
        );
        assert_eq!(
            spawn_area(&[1000.0, 3000.0, 1400.0, 3000.0, 1800.0, 3000.0], 1, 6000.0),
            Some(1_920_000.0)
        );
        // Infinity handling in is_suitable / level_fit must never panic or NaN-fail
        assert!(!is_suitable(
            true,
            &[15.0, 16.0],
            &[4.0, 4.0],
            15.0,
            16.0,
            15.5,
            8.0,
            f64::INFINITY,
            None,
            None,
            None,
            None
        ));

        // Cutting + joining
        let mut spawns = Vec::new();
        for i in 0..5 {
            spawns.push(SpawnBuildItem {
                cell_key: "10_10".into(),
                gx: 10,
                gy: 10,
                suffix: String::new(),
                area_id: None,
                x: 61000.0 + (i as f64) * 300.0,
                y: 63000.0,
                z: -3000.0,
                level: 22,
                name: "MobA".into(),
                self_id: 100,
                npc_key: "id:100".into(),
                production: 60.0,
                record_idx: i,
            });
        }
        for i in 0..4 {
            spawns.push(SpawnBuildItem {
                cell_key: "10_10".into(),
                gx: 10,
                gy: 10,
                suffix: String::new(),
                area_id: None,
                x: 61000.0 + (i as f64) * 300.0,
                y: 63000.0,
                z: 2000.0,
                level: 25,
                name: "MobB".into(),
                self_id: 101,
                npc_key: "id:101".into(),
                production: 60.0,
                record_idx: 5 + i,
            });
        }
        // Fragment in 11_10 joining 10_10 lower floor
        spawns.push(SpawnBuildItem {
            cell_key: "11_10".into(),
            gx: 11,
            gy: 10,
            suffix: String::new(),
            area_id: None,
            x: 66100.0,
            y: 63000.0,
            z: -3000.0,
            level: 22,
            name: "MobA".into(),
            self_id: 100,
            npc_key: "id:100".into(),
            production: 60.0,
            record_idx: 9,
        });
        let res = build_spots_from_spawns(&spawns, 500.0, 5000.0, 6000.0);
        assert_eq!(res.spots.len(), 2);
        assert_eq!(res.split_floors, 1);
        assert_eq!(res.joined_fragments, 1);
        assert_eq!(res.spots[0].id, "10_10");
        assert_eq!(res.spots[0].density, 6);
        assert_eq!(res.spots[1].id, "10_10:f2");
        assert_eq!(res.spots[1].density, 4);
    }

    #[test]
    fn test_fixture_table_eval() {
        let layout = FixtureFieldLayout {
            width: 1,
            fields: 14,
            num_gaps: 3,
            has_gates: true,
            has_gate_shares: true,
            min_gap: 0,
            ref_gap: 1,
            kph: 2,
            busy: 3,
            deaths: 4,
            exp: 5,
            sp: 6,
            shots: 7,
            potions: 8,
            stacks: 9,
            fight: 10,
            rest: 11,
            taken: 12,
            spell_taken: -1,
            cap: 13,
            mix: 0,
            gate: 0,
            hp_lost: -1,
            mp_lost: -1,
        };
        let curves = vec![RoleBandCurves {
            kph: vec![0.5, 0.75, 1.0],
            fight: vec![1.5, 1.2, 1.0],
            exp: vec![1.0, 1.0, 1.0],
            busy: vec![1.0, 1.0, 1.0],
            deaths: vec![0.01, 0.0, 0.0],
            taken: vec![1.0, 1.0, 1.0],
        }];
        let mut tbl = FixtureTable::new(
            1,
            1,
            0,
            20.0,
            78.0,
            9.0,
            vec![18.0],
            vec![0.8],
            vec![0.6],
            vec![200.0],
            vec![0.0],
            vec![0.0],
            vec![0.0, 2.0, 6.0],
            layout,
            vec![0],
            vec![
                0.0, 6.0, 200.0, 16.0, 0.001, 100.0, 5.0, 4.0, 0.0, 0.02, 10.0, 6.0, 0.0, 600.0,
            ],
            vec![0.0, 300.0 * 256.0 + 1.0, 600.0 * 256.0 + 1.0],
            vec![1.0, 1.0, 1.0],
            vec![1],
            vec![380.0, 1.0],
            vec![0, 2],
            curves,
        )
        .unwrap();
        tbl.set_species_levels(&[380], &[18.0]);
        tbl.set_spot_prod(0, 1, vec![380.0], vec![500.0]);
        let c24 = tbl.combat(0, 0, 0, 24.0).unwrap();
        assert!(approx(c24.kills, 200.0));
        let c20 = tbl.combat(0, 0, 0, 20.0).unwrap();
        let besides = (3600.0 / 200.0 - 6.0) / 0.75;
        assert!(approx(c20.kills, 3600.0 / (besides + 12.0)));
        assert!(tbl.combat(0, 0, 0, 28.0).is_none());
    }
}
