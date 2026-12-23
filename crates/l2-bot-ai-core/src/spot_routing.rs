//! Pure-safe, zero-dependency spot routing, spot search, outing spot selection,
//! and deterministic tendency roll kernels.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};

// ============================================================================
// 1. TendencyRoll
// ============================================================================

pub const TENDENCY_MIN: f64 = 0.02;
pub const TENDENCY_MAX: f64 = 0.98;
pub const FNV_OFFSET: u32 = 2_166_136_261;
const FNV_PRIME: u32 = 16_777_619;
pub const MULBERRY_STEP: u32 = 0x6D2B_79F5;

#[inline]
pub fn tendency_chance(p: f64) -> f64 {
    let v = if p.is_nan() || p == 0.0 { 0.0 } else { p };
    v.clamp(TENDENCY_MIN, TENDENCY_MAX)
}

#[inline]
pub fn tendency_hash_str(mut h: u32, text: &str) -> u32 {
    let mut units = text.encode_utf16().peekable();
    while let Some(unit) = units.next() {
        h = (h ^ u32::from(unit)).wrapping_mul(FNV_PRIME);
        if (0xD800..=0xDBFF).contains(&unit) {
            if let Some(&next) = units.peek() {
                if (0xDC00..=0xDFFF).contains(&next) {
                    units.next();
                }
            }
        }
    }
    h
}

#[inline]
pub fn tendency_hash_raw_units(mut h: u32, units: &[u16]) -> u32 {
    for &unit in units {
        h = (h ^ u32::from(unit)).wrapping_mul(FNV_PRIME);
    }
    h
}

#[inline]
pub fn tendency_mulberry(h: u32) -> f64 {
    let mut t = (h ^ (h >> 15)).wrapping_mul(1 | h);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
    f64::from(t ^ (t >> 14)) / 4_294_967_296.0
}

pub fn tendency_roll_parts(parts: &[Option<&str>]) -> f64 {
    let mut h = FNV_OFFSET;
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            h = (h ^ 0x3A).wrapping_mul(FNV_PRIME);
        }
        if let Some(s) = part {
            h = tendency_hash_str(h, s);
        }
    }
    tendency_mulberry(h.wrapping_add(MULBERRY_STEP))
}

// ============================================================================
// 2. Shared Numeric Helpers
// ============================================================================

#[inline]
fn js_num_diff_cmp(lhs: f64, rhs: f64) -> Ordering {
    if lhs == rhs {
        Ordering::Equal
    } else {
        lhs.total_cmp(&rhs)
    }
}

#[inline]
fn compare_value_desc(a: f64, b: f64) -> Ordering {
    if a == b {
        Ordering::Equal
    } else {
        b.total_cmp(&a)
    }
}

#[inline]
fn js_math_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a >= b {
        a
    } else {
        b
    }
}

// ============================================================================
// 3. OutingSpot
// ============================================================================

pub const OUTING_MAX_FIT_GAP: f64 = 7.0;
pub const OUTING_MIN_MAX_AMBITION: f64 = 0.85;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutingUnfitReason {
    NoRow,
    LevelGap,
    Unsafe,
}

impl OutingUnfitReason {
    #[inline]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoRow => "no_row",
            Self::LevelGap => "level_gap",
            Self::Unsafe => "unsafe",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutingChooseOutcome {
    pub spot_id: Option<String>,
    pub reason: String,
    pub refused_unsafe: u32,
}

#[inline]
pub fn mob_exp_gap_factor(gap: f64) -> f64 {
    if gap > 5.0 {
        (5.0_f64 / 6.0_f64).powf(gap - 5.0)
    } else {
        1.0
    }
}

#[inline]
pub fn checked_outing_bound(bound: f64) -> Result<f64, String> {
    if !bound.is_finite() || bound < 0.0 {
        Err(format!("no safe outing deaths bound (got {bound})"))
    } else {
        Ok(bound)
    }
}

#[inline]
pub fn outing_min_maxer(primary_drive: Option<&str>, ambition: f64) -> bool {
    primary_drive == Some("progression") && ambition >= OUTING_MIN_MAX_AMBITION
}

pub fn outing_deaths_with<F>(
    level: f64,
    reach_level: f64,
    outing_hours: f64,
    mut get_death: F,
) -> f64
where
    F: FnMut(i64) -> f64,
{
    if !level.is_finite() || !reach_level.is_finite() {
        return 0.0;
    }
    let mut worst = 0.0_f64;
    let mut at = level;
    let mut steps = 0usize;
    while at <= reach_level && steps < 10_000 {
        let d = if at.fract() == 0.0 && at >= i64::MIN as f64 && at <= i64::MAX as f64 {
            get_death(at as i64)
        } else {
            0.0
        };
        let d_clean = if d.is_nan() || d == 0.0 { 0.0 } else { d };
        if d_clean > worst {
            worst = d_clean;
        }
        at += 1.0;
        steps += 1;
    }
    if worst > 0.0 {
        worst * outing_hours
    } else {
        0.0
    }
}

pub fn outing_check_fit(
    avg_level: f64,
    member_levels: &[f64],
    member_deaths: &[f64],
    bound: f64,
) -> Option<OutingUnfitReason> {
    let min_factor = mob_exp_gap_factor(OUTING_MAX_FIT_GAP);
    if member_levels
        .iter()
        .any(|&lvl| mob_exp_gap_factor(lvl - avg_level) < min_factor)
    {
        return Some(OutingUnfitReason::LevelGap);
    }
    if member_deaths.iter().any(|&d| d > bound) {
        return Some(OutingUnfitReason::Unsafe);
    }
    None
}

pub fn outing_choose_with<E, FUnfit, FDeaths>(
    held: Option<&str>,
    spot_ids: &[String],
    values: &[f64],
    min_max: bool,
    bound: f64,
    mut eval_unfit: FUnfit,
    mut eval_max_deaths: FDeaths,
) -> Result<OutingChooseOutcome, E>
where
    FUnfit: FnMut(Option<usize>) -> Result<Option<OutingUnfitReason>, E>,
    FDeaths: FnMut(usize) -> Result<f64, E>,
{
    let n = spot_ids.len();
    let held_why = match held {
        Some(h) => {
            let own_idx = spot_ids.iter().position(|id| id == h);
            let why = eval_unfit(own_idx)?;
            if why.is_none() && !min_max {
                return Ok(OutingChooseOutcome {
                    spot_id: Some(h.to_string()),
                    reason: "kept".to_string(),
                    refused_unsafe: 0,
                });
            }
            why
        }
        None => None,
    };

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| compare_value_desc(values[a], values[b]));

    let mut best_idx: Option<usize> = None;
    let mut refused_unsafe = 0u32;
    for &idx in &order {
        let why = eval_unfit(Some(idx))?;
        if why == Some(OutingUnfitReason::Unsafe) {
            refused_unsafe += 1;
        }
        if why.is_none() {
            best_idx = Some(idx);
            break;
        }
    }

    let Some(chosen) = best_idx else {
        if n == 0 {
            return Ok(OutingChooseOutcome {
                spot_id: None,
                reason: "none".to_string(),
                refused_unsafe,
            });
        }
        let mut deaths = Vec::with_capacity(n);
        for i in 0..n {
            deaths.push(eval_max_deaths(i)?);
        }
        let mut best: Option<usize> = None;
        for i in 0..n {
            if deaths[i] <= bound && best.is_none_or(|b| values[i] > values[b]) {
                best = Some(i);
            }
        }
        if let Some(b) = best {
            return Ok(OutingChooseOutcome {
                spot_id: Some(spot_ids[b].clone()),
                reason: "fallback:outleveled".to_string(),
                refused_unsafe,
            });
        }
        for i in 0..n {
            if best.is_none_or(|b| {
                deaths[i] < deaths[b] || (deaths[i] == deaths[b] && values[i] > values[b])
            }) {
                best = Some(i);
            }
        }
        let b = best.unwrap_or(0);
        return Ok(OutingChooseOutcome {
            spot_id: Some(spot_ids[b].clone()),
            reason: "fallback:least_risk".to_string(),
            refused_unsafe,
        });
    };

    let reason = if held.is_none() {
        "first".to_string()
    } else if let Some(why) = held_why {
        format!("unfit:{}", why.as_str())
    } else {
        "minmax".to_string()
    };
    Ok(OutingChooseOutcome {
        spot_id: Some(spot_ids[chosen].clone()),
        reason,
        refused_unsafe,
    })
}

// ============================================================================
// 4. SpotSearch
// ============================================================================

pub const HABIT_BAND: f64 = 0.12;
pub const CRYSTAL_BAND: f64 = 0.03;
pub const EASIER_CHECKS: usize = 128;
pub const EASIER_LINEAR_CHECKS: usize = 48;
pub const EASIER_REFINE_CHECKS: usize = 24;
pub const EASIER_HABIT_PEERS: usize = 32;

#[inline]
pub fn is_solo_mode(mode: &str) -> bool {
    mode != "party" && mode != "duo"
}

pub fn explicit_clan_raid_spot<F>(
    spot_id: &str,
    obj_source_kind: Option<&str>,
    obj_clan_op: Option<&str>,
    obj_spot_id: Option<&str>,
    plan_source_kind: Option<&str>,
    plan_spot_id: Option<&str>,
    is_clan_owned: F,
) -> bool
where
    F: FnOnce() -> bool,
{
    if obj_source_kind == Some("raid")
        && obj_clan_op == Some("equipment")
        && obj_spot_id.unwrap_or("") == spot_id
    {
        return true;
    }
    plan_source_kind == Some("raid")
        && is_clan_owned()
        && plan_spot_id.unwrap_or("") == spot_id
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankSelectOutcome {
    pub pick_idx: Option<usize>,
    pub best_idx: Option<usize>,
    pub capped: bool,
    pub checked_limit: usize,
    pub used_habit: bool,
}

#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `RankCallbacks`",
    label = "expected a spot-ranking callback provider (`RankCallbacks`)",
    note = "Implement `RankCallbacks` to provide spot verdicts, values, RNG rolls, and preference checks for `rank_select`."
)]
pub trait RankCallbacks {
    fn verdict(&mut self, idx: usize) -> bool;
    fn cached_verdict_is_false(&mut self, idx: usize) -> bool;
    fn value(&mut self, idx: usize) -> f64;
    fn roll(&mut self, idx: usize) -> f64;
    fn preferred(&mut self, idx: usize) -> bool;
}

pub fn rank_select(
    spot_groups: &[u32],
    values: &[f64],
    sorted: bool,
    max_checks: f64,
    do_habit: bool,
    has_preferred: bool,
    cb: &mut dyn RankCallbacks,
) -> RankSelectOutcome {
    let n = spot_groups.len().min(values.len());
    let limit_f = if max_checks.is_nan() {
        f64::NAN
    } else {
        max_checks.max(1.0)
    };
    let bounded = limit_f.is_finite();
    let limit = if bounded {
        if limit_f >= usize::MAX as f64 {
            usize::MAX
        } else {
            limit_f.ceil() as usize
        }
    } else {
        usize::MAX
    };

    let mut at = 0usize;
    let mut best_idx: Option<usize> = None;
    let mut checked_spots: HashSet<u32> = HashSet::new();
    while at < n {
        if bounded {
            let key = spot_groups[at];
            if !checked_spots.contains(&key) {
                if checked_spots.len() >= limit {
                    break;
                }
                checked_spots.insert(key);
            }
        }
        if cb.verdict(at) {
            best_idx = Some(at);
            break;
        }
        at += 1;
    }

    let capped = best_idx.is_none() && at < n;
    let checked_limit = if best_idx.is_some() { at + 1 } else { at };
    let mut pick_idx = best_idx;
    let mut used_habit = false;

    let Some(best) = best_idx else {
        return RankSelectOutcome {
            pick_idx,
            best_idx,
            capped,
            checked_limit,
            used_habit,
        };
    };

    if !do_habit {
        return RankSelectOutcome {
            pick_idx,
            best_idx,
            capped,
            checked_limit,
            used_habit,
        };
    }

    let top = if sorted { cb.value(best) } else { values[best] };
    if !(top > 0.0) {
        return RankSelectOutcome {
            pick_idx,
            best_idx,
            capped,
            checked_limit,
            used_habit,
        };
    }

    let floor = top * (1.0 - HABIT_BAND);
    let own = cb.roll(best);
    let mut band: Vec<(usize, f64)> = Vec::new();
    let mut seen_band_spots = if bounded {
        Some(checked_spots.clone())
    } else {
        None
    };

    for next in (at + 1)..n {
        let v = if sorted { cb.value(next) } else { values[next] };
        if !(v >= floor) {
            break;
        }
        if let Some(ref mut seen) = seen_band_spots {
            let key = spot_groups[next];
            if !seen.contains(&key) {
                if seen.len() >= limit {
                    break;
                }
                seen.insert(key);
            }
        }
        let r = cb.roll(next);
        if r > own {
            band.push((next, r));
        }
    }

    if band.len() > 1 {
        band.sort_by(|a, b| compare_value_desc(a.1, b.1));
    }

    let mut current_pick = best;
    for (entry_idx, _) in band {
        if !cb.verdict(entry_idx) {
            continue;
        }
        pick_idx = Some(entry_idx);
        current_pick = entry_idx;
        used_habit = true;
        break;
    }

    if has_preferred && !cb.preferred(current_pick) {
        let cur_val = if sorted {
            cb.value(current_pick)
        } else {
            values[current_pick]
        };
        let minimum = js_math_max(floor, cur_val * (1.0 - CRYSTAL_BAND));
        let mut seen_pref_spots = if bounded { Some(checked_spots) } else { None };
        for next in at..n {
            let v = if sorted { cb.value(next) } else { values[next] };
            if !(v >= minimum) {
                break;
            }
            if let Some(ref mut seen) = seen_pref_spots {
                let key = spot_groups[next];
                if !seen.contains(&key) {
                    if seen.len() >= limit {
                        break;
                    }
                    seen.insert(key);
                }
            }
            if !cb.preferred(next) || cb.cached_verdict_is_false(next) {
                continue;
            }
            if cb.verdict(next) {
                pick_idx = Some(next);
            }
            break;
        }
    }

    RankSelectOutcome {
        pick_idx,
        best_idx,
        capped,
        checked_limit,
        used_habit,
    }
}

struct SweepOutcome {
    best_idx: Option<usize>,
    probed: usize,
}

fn band_sweep_and_refine(
    bands: &[i64],
    values: &[f64],
    budget: usize,
    refine_cap: usize,
    ask: &mut dyn FnMut(usize) -> bool,
) -> SweepOutcome {
    let n = bands.len().min(values.len());
    let mut by_band: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (idx, &band) in bands.iter().take(n).enumerate() {
        by_band.entry(band).or_default().push(idx);
    }
    let mut buckets: Vec<(i64, Vec<usize>)> = by_band.into_iter().collect();
    buckets.sort_by(|(band_a, list_a), (band_b, list_b)| {
        compare_value_desc(values[list_a[0]], values[list_b[0]]).then_with(|| band_b.cmp(band_a))
    });
    let bucket_lists: Vec<Vec<usize>> = buckets.into_iter().map(|(_, list)| list).collect();
    let mut cursor = vec![0usize; bucket_lists.len()];
    let mut probed = 0usize;
    let mut best_idx: Option<usize> = None;

    while best_idx.is_none() && probed < budget {
        let mut progressed = false;
        for i in 0..bucket_lists.len() {
            if probed >= budget {
                break;
            }
            let bucket = &bucket_lists[i];
            if cursor[i] >= bucket.len() {
                continue;
            }
            progressed = true;
            let idx = bucket[cursor[i]];
            cursor[i] += 1;
            probed += 1;
            if ask(idx) {
                best_idx = Some(idx);
                break;
            }
        }
        if !progressed {
            break;
        }
    }

    let Some(mut best) = best_idx else {
        return SweepOutcome {
            best_idx: None,
            probed,
        };
    };

    let refine_limit = budget.min(probed.saturating_add(refine_cap));
    while best > 0 && probed < refine_limit {
        let mut progressed = false;
        for i in 0..bucket_lists.len() {
            if probed >= refine_limit {
                break;
            }
            let bucket = &bucket_lists[i];
            if cursor[i] >= bucket.len() {
                continue;
            }
            let idx = bucket[cursor[i]];
            if idx >= best {
                continue;
            }
            cursor[i] += 1;
            progressed = true;
            probed += 1;
            if ask(idx) {
                best = idx;
            }
        }
        if !progressed {
            break;
        }
    }

    SweepOutcome {
        best_idx: Some(best),
        probed,
    }
}

#[inline]
pub fn clean_budget(budget: f64) -> usize {
    let b = if budget.is_nan() || budget == 0.0 {
        1.0
    } else {
        budget
    }
    .max(1.0);
    if !b.is_finite() || b >= usize::MAX as f64 {
        usize::MAX
    } else {
        b.ceil() as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandFallbackOutcome {
    pub pick_idx: Option<usize>,
    pub best_idx: Option<usize>,
    pub capped: bool,
    pub used_habit: bool,
}

#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `BandFallbackCallbacks`",
    label = "expected a band-fallback callback provider (`BandFallbackCallbacks`)",
    note = "Implement `BandFallbackCallbacks` to evaluate candidate hunting bands when the primary spot is unavailable."
)]
pub trait BandFallbackCallbacks {
    fn allowed(&mut self, idx: usize) -> bool;
    fn roll(&mut self, idx: usize) -> f64;
    fn preferred(&mut self, idx: usize) -> bool;
}

pub fn band_fallback_select(
    bands: &[i64],
    values: &[f64],
    budget_raw: f64,
    do_habit: bool,
    has_preferred: bool,
    cb: &mut dyn BandFallbackCallbacks,
) -> BandFallbackOutcome {
    let n = bands.len().min(values.len());
    if n == 0 {
        return BandFallbackOutcome {
            pick_idx: None,
            best_idx: None,
            capped: false,
            used_habit: false,
        };
    }
    let budget = clean_budget(budget_raw);
    let mut checked: Vec<Option<bool>> = vec![None; n];
    let mut probed = 0usize;

    let sweep = {
        let mut ask_sweep = |idx: usize| -> bool {
            if let Some(p) = checked[idx] {
                return p;
            }
            probed += 1;
            let p = cb.allowed(idx);
            checked[idx] = Some(p);
            p
        };
        band_sweep_and_refine(bands, values, budget, budget.min(16), &mut ask_sweep)
    };

    let Some(best) = sweep.best_idx else {
        return BandFallbackOutcome {
            pick_idx: None,
            best_idx: None,
            capped: probed < n,
            used_habit: false,
        };
    };

    let mut pick = best;
    let mut used_habit = false;

    if do_habit && values[best] > 0.0 {
        let floor = values[best] * (1.0 - HABIT_BAND);
        let own = cb.roll(best);
        let mut peers: Vec<(usize, f64)> = Vec::new();
        for idx in (best + 1)..n {
            if !(values[idx] >= floor) {
                break;
            }
            if checked[idx] == Some(false) {
                continue;
            }
            let rolled = cb.roll(idx);
            if rolled > own {
                peers.push((idx, rolled));
            }
        }
        peers.sort_by(|a, b| compare_value_desc(a.1, b.1));
        for (idx, _) in peers {
            if checked[idx].is_none() && probed >= budget {
                break;
            }
            let passed = match checked[idx] {
                Some(p) => p,
                None => {
                    probed += 1;
                    let p = cb.allowed(idx);
                    checked[idx] = Some(p);
                    p
                }
            };
            if passed {
                pick = idx;
                used_habit = true;
                break;
            }
        }
        if has_preferred && !cb.preferred(pick) {
            let minimum = js_math_max(floor, values[pick] * (1.0 - CRYSTAL_BAND));
            for idx in best..n {
                if !(values[idx] >= minimum) {
                    break;
                }
                if !cb.preferred(idx) || checked[idx] == Some(false) {
                    continue;
                }
                if checked[idx].is_none() && probed >= budget {
                    break;
                }
                let passed = match checked[idx] {
                    Some(p) => p,
                    None => {
                        let p = cb.allowed(idx);
                        checked[idx] = Some(p);
                        p
                    }
                };
                if passed {
                    pick = idx;
                }
                break;
            }
        }
    }

    BandFallbackOutcome {
        pick_idx: Some(pick),
        best_idx: Some(best),
        capped: false,
        used_habit,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EasierFallbackOutcome {
    pub pick_idx: Option<usize>,
    pub capped: bool,
    pub used_habit: bool,
}

#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `EasierFallbackCallbacks`",
    label = "expected an easier-spot fallback callback provider (`EasierFallbackCallbacks`)",
    note = "Implement `EasierFallbackCallbacks` to fall back to safer hunting spots when current bands fail."
)]
pub trait EasierFallbackCallbacks {
    fn verdict(&mut self, idx: usize) -> bool;
    fn cached_verdict_is_false(&mut self, idx: usize) -> bool;
    fn roll(&mut self, idx: usize) -> f64;
}

struct EasierPeerRankAdapter<'a> {
    peers: &'a [usize],
    values: &'a [f64],
    cb: &'a mut dyn EasierFallbackCallbacks,
}

impl<'a> RankCallbacks for EasierPeerRankAdapter<'a> {
    fn verdict(&mut self, idx: usize) -> bool {
        self.cb.verdict(self.peers[idx])
    }
    fn cached_verdict_is_false(&mut self, idx: usize) -> bool {
        self.cb.cached_verdict_is_false(self.peers[idx])
    }
    fn value(&mut self, idx: usize) -> f64 {
        self.values[self.peers[idx]]
    }
    fn roll(&mut self, idx: usize) -> f64 {
        self.cb.roll(self.peers[idx])
    }
    fn preferred(&mut self, _idx: usize) -> bool {
        false
    }
}

pub fn easier_fallback_select(
    bands: &[i64],
    values: &[f64],
    budget: usize,
    do_habit: bool,
    cb: &mut dyn EasierFallbackCallbacks,
) -> EasierFallbackOutcome {
    let n = bands.len().min(values.len());
    if n == 0 {
        return EasierFallbackOutcome {
            pick_idx: None,
            capped: false,
            used_habit: false,
        };
    }
    let sweep = {
        let mut ask = |idx: usize| -> bool { cb.verdict(idx) };
        band_sweep_and_refine(bands, values, budget, EASIER_REFINE_CHECKS, &mut ask)
    };
    let Some(best) = sweep.best_idx else {
        return EasierFallbackOutcome {
            pick_idx: None,
            capped: sweep.probed < n,
            used_habit: false,
        };
    };

    let remaining = budget.saturating_sub(sweep.probed);
    if !(values[best] > 0.0) || remaining == 0 {
        return EasierFallbackOutcome {
            pick_idx: Some(best),
            capped: false,
            used_habit: false,
        };
    }

    let floor = values[best] * (1.0 - HABIT_BAND);
    let peer_limit = EASIER_HABIT_PEERS.min(1usize.saturating_add(remaining));
    let mut peers: Vec<usize> = Vec::with_capacity(peer_limit);
    peers.push(best);
    for idx in (best + 1)..n {
        if peers.len() >= peer_limit || !(values[idx] >= floor) {
            break;
        }
        if cb.cached_verdict_is_false(idx) {
            continue;
        }
        peers.push(idx);
    }

    if peers.len() <= 1 {
        return EasierFallbackOutcome {
            pick_idx: Some(best),
            capped: false,
            used_habit: false,
        };
    }

    let peer_groups: Vec<u32> = (0..peers.len() as u32).collect();
    let peer_values = vec![f64::NAN; peers.len()];
    let mut adapter = EasierPeerRankAdapter {
        peers: &peers,
        values,
        cb,
    };
    let res = rank_select(
        &peer_groups,
        &peer_values,
        true,
        peers.len() as f64,
        do_habit,
        false,
        &mut adapter,
    );
    EasierFallbackOutcome {
        pick_idx: res.pick_idx.map(|i| peers[i]),
        capped: false,
        used_habit: res.used_habit,
    }
}

pub fn best_leveling_fallback_idx(
    foreign: &[bool],
    avg_levels: &[f64],
    densities: &[f64],
    target_level: f64,
) -> Option<usize> {
    let n = foreign.len().min(avg_levels.len()).min(densities.len());
    if n == 0 {
        return None;
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        if foreign[a] != foreign[b] {
            return if foreign[a] {
                Ordering::Greater
            } else {
                Ordering::Less
            };
        }
        let a_gap = (avg_levels[a] - target_level).abs();
        let b_gap = (avg_levels[b] - target_level).abs();
        let gap_ord = js_num_diff_cmp(a_gap, b_gap);
        if gap_ord != Ordering::Equal {
            return gap_ord;
        }
        js_num_diff_cmp(densities[b], densities[a])
    });
    order.first().copied()
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn test_tendency_chance_clamping_and_nan() {
        let cases = [
            (-1.0, 0.02),
            (0.0, 0.02),
            (0.01, 0.02),
            (0.5, 0.5),
            (0.99, 0.98),
            (1.0, 0.98),
            (2.0, 0.98),
            (f64::NAN, 0.02),
            (f64::NEG_INFINITY, 0.02),
            (f64::INFINITY, 0.98),
        ];
        for (input, expected) in cases {
            assert_eq!(tendency_chance(input), expected, "input={input}");
        }
    }

    #[test]
    fn test_tendency_roll_determinism_and_spread() {
        let a = tendency_roll_parts(&[Some("defense"), Some("7"), Some("9"), Some("1000")]);
        let b = tendency_roll_parts(&[Some("defense"), Some("7"), Some("9"), Some("1000")]);
        let c = tendency_roll_parts(&[Some("defense"), Some("7"), Some("9"), Some("1001")]);
        assert_eq!(a, b);
        assert_ne!(a, c);

        // roll('a', 'b') == seeded('a:b')()
        let ab = tendency_roll_parts(&[Some("a"), Some("b")]);
        let h_seed = tendency_hash_str(FNV_OFFSET, "a:b");
        assert_eq!(ab, tendency_mulberry(h_seed.wrapping_add(MULBERRY_STEP)));

        // Null/undefined parts behave as empty strings in ':'.join
        let with_none = tendency_roll_parts(&[Some("x"), None, Some("y")]);
        let with_empty = tendency_roll_parts(&[Some("x"), Some(""), Some("y")]);
        assert_eq!(with_none, with_empty);

        // Surrogate pair handling for astral plane matches JS for-of / UTF-16 skip.
        let emoji_roll = tendency_roll_parts(&[Some("😀")]);
        assert!((0.0..1.0).contains(&emoji_roll));

        let mut sum = 0.0;
        let mut low = 0usize;
        let n = 5000;
        for i in 0..n {
            let s = i.to_string();
            let r = tendency_roll_parts(&[Some("spread"), Some(&s)]);
            assert!((0.0..1.0).contains(&r));
            sum += r;
            if r < tendency_chance(0.0) {
                low += 1;
            }
        }
        assert!((sum / n as f64 - 0.5).abs() < 0.02);
        assert!(low > 50 && low < 160);
    }

    #[test]
    fn test_outing_spot_fit_and_choose() {
        assert!(checked_outing_bound(0.1).is_ok());
        assert!(checked_outing_bound(0.0).is_ok());
        assert!(checked_outing_bound(-0.01).is_err());
        assert!(checked_outing_bound(f64::NAN).is_err());
        assert!(checked_outing_bound(f64::INFINITY).is_err());

        assert!(outing_min_maxer(Some("progression"), 0.85));
        assert!(!outing_min_maxer(Some("progression"), 0.84));
        assert!(!outing_min_maxer(Some("wealth"), 0.95));
        assert!(!outing_min_maxer(None, 0.99));

        // 7 levels above fits, 8 does not; stronger mobs (10 vs 30) fit.
        assert_eq!(outing_check_fit(20.0, &[27.0], &[0.0], 0.1), None);
        assert_eq!(
            outing_check_fit(20.0, &[28.0], &[0.0], 0.1),
            Some(OutingUnfitReason::LevelGap)
        );
        assert_eq!(outing_check_fit(30.0, &[10.0], &[0.0], 0.1), None);
        assert_eq!(outing_check_fit(20.0, &[20.0], &[0.1], 0.1), None);
        assert_eq!(
            outing_check_fit(20.0, &[20.0], &[0.12], 0.1),
            Some(OutingUnfitReason::Unsafe)
        );

        // Deaths over reached levels
        let d = outing_deaths_with(20.0, 21.0, 1.0, |lvl| if lvl == 21 { 0.5 } else { 0.0 });
        assert_eq!(d, 0.5);
        let d_before = outing_deaths_with(20.0, 20.0, 1.0, |lvl| if lvl == 21 { 0.5 } else { 0.0 });
        assert_eq!(d_before, 0.0);

        // Lazy scan stops before reading poorer candidates.
        let ids = vec!["z".into(), "y".into(), "x".into()];
        let vals = vec![0.5, 1.0, 3.0];
        let avg = vec![20.0, 20.0, 20.0];
        let deaths = vec![0.0, 0.08, 0.12];
        let out = outing_choose_with(
            None,
            &ids,
            &vals,
            false,
            0.1,
            |opt_idx| {
                let i = opt_idx.expect("some");
                if i == 0 {
                    panic!("poorer candidate must never be evaluated");
                }
                Ok::<_, ()>(outing_check_fit(avg[i], &[20.0], &[deaths[i]], 0.1))
            },
            |i| Ok(deaths[i]),
        )
        .unwrap();
        assert_eq!(
            out,
            OutingChooseOutcome {
                spot_id: Some("y".into()),
                reason: "first".into(),
                refused_unsafe: 1
            }
        );

        // Fallback: outleveled before least_risk, none on empty.
        let out_o = outing_choose_with(
            Some("a"),
            &["a".into(), "o".into(), "u".into()],
            &[1.0, 2.0, 5.0],
            false,
            0.1,
            |opt| {
                let i = opt.unwrap();
                let a = [20.0, 19.0, 26.0][i];
                let d = [0.0, 0.0, 0.5][i];
                Ok::<_, ()>(outing_check_fit(a, &[28.0], &[d], 0.1))
            },
            |i| Ok([0.0, 0.0, 0.5][i]),
        )
        .unwrap();
        assert_eq!(
            out_o,
            OutingChooseOutcome {
                spot_id: Some("o".into()),
                reason: "fallback:outleveled".into(),
                refused_unsafe: 1
            }
        );

        let empty = outing_choose_with(
            Some("a"),
            &[],
            &[],
            false,
            0.1,
            |opt| {
                assert!(opt.is_none());
                Ok::<_, ()>(Some(OutingUnfitReason::NoRow))
            },
            |_| Ok(0.0),
        )
        .unwrap();
        assert_eq!(
            empty,
            OutingChooseOutcome {
                spot_id: None,
                reason: "none".into(),
                refused_unsafe: 0
            }
        );
    }

    struct MockRankCb {
        allowed: Vec<bool>,
        values: Vec<f64>,
        rolls: Vec<f64>,
        preferred: Vec<bool>,
        verdicts: HashMap<usize, bool>,
        probes: usize,
    }

    impl RankCallbacks for MockRankCb {
        fn verdict(&mut self, idx: usize) -> bool {
            if let Some(&v) = self.verdicts.get(&idx) {
                return v;
            }
            self.probes += 1;
            let v = self.allowed[idx];
            self.verdicts.insert(idx, v);
            v
        }
        fn cached_verdict_is_false(&mut self, idx: usize) -> bool {
            self.verdicts.get(&idx) == Some(&false)
        }
        fn value(&mut self, idx: usize) -> f64 {
            self.values[idx]
        }
        fn roll(&mut self, idx: usize) -> f64 {
            self.rolls[idx]
        }
        fn preferred(&mut self, idx: usize) -> bool {
            self.preferred[idx]
        }
    }

    #[test]
    fn test_rank_select_unique_spots_and_habit_and_preferred() {
        // 35 unique spots duplicated (70 entries), spot #25 passes under maxChecks=32.
        let mut groups = Vec::new();
        let mut vals = Vec::new();
        let mut allowed = Vec::new();
        for i in 0..35u32 {
            groups.push(i);
            vals.push(1000.0 - i as f64);
            allowed.push(i == 25);
            groups.push(i);
            vals.push(999.9 - i as f64);
            allowed.push(i == 25);
        }
        let mut cb = MockRankCb {
            allowed,
            values: vals.clone(),
            rolls: vec![0.5; 70],
            preferred: vec![false; 70],
            verdicts: HashMap::new(),
            probes: 0,
        };
        let res = rank_select(&groups, &vals, false, 32.0, true, false, &mut cb);
        assert_eq!(res.pick_idx, Some(50));
        assert_eq!(res.best_idx, Some(50));
        assert!(!res.capped);

        // All failing across 35 unique spots with maxChecks=32 -> capped at 32 unique spots (64 entries).
        let mut cb_fail = MockRankCb {
            allowed: vec![false; 70],
            values: vals.clone(),
            rolls: vec![0.5; 70],
            preferred: vec![false; 70],
            verdicts: HashMap::new(),
            probes: 0,
        };
        let res_fail = rank_select(&groups, &vals, false, 32.0, true, false, &mut cb_fail);
        assert_eq!(res_fail.pick_idx, None);
        assert!(res_fail.capped);
        assert_eq!(res_fail.checked_limit, 64);

        // Habit + preferred crystal band
        let g2 = vec![0, 1, 2];
        let v2 = vec![100.0, 98.0, 95.0];
        let mut cb_pref = MockRankCb {
            allowed: vec![true, true, false],
            values: v2.clone(),
            rolls: vec![0.9, 0.2, 0.1],
            preferred: vec![false, true, false],
            verdicts: HashMap::new(),
            probes: 0,
        };
        let res_pref = rank_select(&g2, &v2, false, f64::INFINITY, true, true, &mut cb_pref);
        assert_eq!(res_pref.pick_idx, Some(1));
        assert_eq!(res_pref.best_idx, Some(0));
    }

    struct MockBandCb {
        allowed: Vec<bool>,
        rolls: Vec<f64>,
        preferred: Vec<bool>,
        probes: usize,
    }

    impl BandFallbackCallbacks for MockBandCb {
        fn allowed(&mut self, idx: usize) -> bool {
            self.probes += 1;
            self.allowed[idx]
        }
        fn roll(&mut self, idx: usize) -> f64 {
            self.rolls[idx]
        }
        fn preferred(&mut self, idx: usize) -> bool {
            self.preferred[idx]
        }
    }

    #[test]
    fn test_band_fallback_and_easier_fallback() {
        // 13 unsafe spots in bands 53..59 followed by safe band 48.
        let mut bands = Vec::new();
        let mut vals = Vec::new();
        let mut allowed = Vec::new();
        for i in 0..13 {
            bands.push(53 + (i % 7));
            vals.push(500.0 - i as f64);
            allowed.push(false);
        }
        bands.push(48);
        vals.push(120.0);
        allowed.push(true);

        let mut cb = MockBandCb {
            allowed,
            rolls: vec![0.5; 14],
            preferred: vec![false; 14],
            probes: 0,
        };
        let out = band_fallback_select(&bands, &vals, 32.0, true, false, &mut cb);
        assert_eq!(out.pick_idx, Some(13));
        assert!(!out.capped);
        assert!(cb.probes <= 32);

        // Exhausted smaller than budget -> capped=false; larger than budget -> capped=true.
        let mut cb_ex = MockBandCb {
            allowed: vec![false; 14],
            rolls: vec![0.5; 14],
            preferred: vec![false; 14],
            probes: 0,
        };
        let out_ex = band_fallback_select(&bands, &vals, 32.0, true, false, &mut cb_ex);
        assert_eq!(out_ex.pick_idx, None);
        assert!(!out_ex.capped);

        let mut cb_cap = MockBandCb {
            allowed: vec![false; 14],
            rolls: vec![0.5; 14],
            preferred: vec![false; 14],
            probes: 0,
        };
        let out_cap = band_fallback_select(&bands, &vals, 5.0, true, false, &mut cb_cap);
        assert_eq!(out_cap.pick_idx, None);
        assert!(out_cap.capped);
        assert_eq!(cb_cap.probes, 5);
    }

    struct MockEasierCb {
        allowed: Vec<bool>,
        rolls: Vec<f64>,
        verdicts: HashMap<usize, bool>,
        probes: usize,
    }

    impl EasierFallbackCallbacks for MockEasierCb {
        fn verdict(&mut self, idx: usize) -> bool {
            if let Some(&v) = self.verdicts.get(&idx) {
                return v;
            }
            self.probes += 1;
            let v = self.allowed[idx];
            self.verdicts.insert(idx, v);
            v
        }
        fn cached_verdict_is_false(&mut self, idx: usize) -> bool {
            self.verdicts.get(&idx) == Some(&false)
        }
        fn roll(&mut self, idx: usize) -> f64 {
            self.rolls[idx]
        }
    }

    #[test]
    fn test_easier_fallback_reachability_and_budget() {
        // 70 dense bands Lv 70..2 + 1 safe Lv 1 spot at end, budget 80 -> reaches Lv 1.
        let mut bands = Vec::new();
        let mut vals = Vec::new();
        let mut allowed = Vec::new();
        for lv in (2..=70).rev() {
            for _ in 0..4 {
                bands.push(lv);
                vals.push(f64::NEG_INFINITY);
                allowed.push(false);
            }
        }
        bands.push(1);
        vals.push(f64::NEG_INFINITY);
        allowed.push(true);

        let mut cb = MockEasierCb {
            allowed,
            rolls: vec![0.5; bands.len()],
            verdicts: HashMap::new(),
            probes: 0,
        };
        let out = easier_fallback_select(&bands, &vals, 80, true, &mut cb);
        assert_eq!(out.pick_idx, Some(bands.len() - 1));
        assert!(!out.capped);
        assert!(cb.probes <= 80);
    }

    #[test]
    fn test_leveling_fallback_and_clan_raid() {
        assert!(is_solo_mode("solo"));
        assert!(!is_solo_mode("party"));
        assert!(!is_solo_mode("duo"));

        assert!(explicit_clan_raid_spot(
            "raid_1",
            Some("raid"),
            Some("equipment"),
            Some("raid_1"),
            None,
            None,
            || false
        ));
        assert!(explicit_clan_raid_spot(
            "raid_2",
            None,
            None,
            None,
            Some("raid"),
            Some("raid_2"),
            || true
        ));
        assert!(!explicit_clan_raid_spot(
            "raid_2",
            None,
            None,
            None,
            Some("raid"),
            Some("raid_2"),
            || false
        ));

        let idx = best_leveling_fallback_idx(
            &[true, false, false, false],
            &[30.0, 28.0, 31.0, 29.0],
            &[10.0, 5.0, 20.0, 8.0],
            30.0,
        );
        // Non-foreign closest to 30.0: idx 2 (gap 1, density 20) vs idx 3 (gap 1, density 8) -> idx 2.
        assert_eq!(idx, Some(2));
        assert_eq!(best_leveling_fallback_idx(&[], &[], &[], 30.0), None);
    }
}
