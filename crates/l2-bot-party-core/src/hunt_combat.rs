#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo bot hunt cycle economics,
//! hunt efficiency tracking, mob pull-size estimation, and target scoring.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max, js_min, js_round};
use std::collections::HashMap;

#[inline]
fn f64_key(v: f64) -> u64 {
    if v.is_nan() {
        f64::NAN.to_bits()
    } else if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn js_to_fixed_2(x: f64) -> String {
    if !x.is_finite() {
        if x.is_nan() {
            return "NaN".to_string();
        }
        return if x.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    format!("{:.2}", if x == 0.0 { 0.0 } else { x })
}

#[inline]
fn js_num_str(x: f64) -> String {
    if !x.is_finite() {
        if x.is_nan() {
            return "NaN".to_string();
        }
        return if x.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    if x == 0.0 {
        return "0".to_string();
    }
    if x.fract() == 0.0 && x.abs() < 1e15 {
        return format!("{}", x as i64);
    }
    format!("{x}")
}

// ============================================================================
// 1. BotTargetScorer
// ============================================================================

pub const MAX_LEVEL_ADVANTAGE: f64 = 8.0;
pub const MIN_LEVEL_GAP: f64 = -7.0;
pub const MAX_VERTICAL_GAP: f64 = 1200.0;
pub const MIN_SOLO_POWER_RATIO: f64 = 0.72;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetRole {
    EmptyOrUnknown,
    Mage,
    Other,
}

impl TargetRole {
    #[inline]
    pub fn from_code(code: u32) -> Self {
        match code {
            0 => Self::EmptyOrUnknown,
            1 => Self::Mage,
            _ => Self::Other,
        }
    }
}

#[inline]
fn ts_number(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

#[inline]
fn ts_positive(value: f64) -> Option<f64> {
    let result = ts_number(value, 0.0);
    if result > 0.0 {
        Some(result)
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct PowerRatioInput {
    pub role: TargetRole,
    pub bot_p_atk: f64,
    pub bot_m_atk: f64,
    pub bot_p_def: f64,
    pub bot_max_hp: f64,
    pub npc_p_atk: f64,
    pub npc_p_def: f64,
    pub npc_m_def: f64,
    pub npc_max_hp: f64,
    pub bot_offense_ratio: f64,
}

pub fn target_power_ratio(inp: &PowerRatioInput) -> Option<f64> {
    let bot_p_atk = ts_positive(inp.bot_p_atk);
    let bot_m_atk = ts_positive(inp.bot_m_atk);
    let bot_p_def = ts_positive(inp.bot_p_def);
    let bot_max_hp = ts_positive(inp.bot_max_hp);
    let npc_p_atk = ts_positive(inp.npc_p_atk);
    let npc_p_def = ts_positive(inp.npc_p_def);
    let npc_m_def = ts_positive(inp.npc_m_def);
    let npc_max_hp = ts_positive(inp.npc_max_hp);

    let mut offense_ratios = [0.0_f64; 2];
    let mut offense_count = 0usize;
    if !matches!(inp.role, TargetRole::Mage) {
        if let (Some(bp), Some(npd)) = (bot_p_atk, npc_p_def) {
            offense_ratios[offense_count] = bp / npd;
            offense_count += 1;
        }
    }
    if matches!(inp.role, TargetRole::EmptyOrUnknown | TargetRole::Mage) {
        if let (Some(bm), Some(nmd)) = (bot_m_atk, npc_m_def) {
            offense_ratios[offense_count] = bm / nmd;
            offense_count += 1;
        }
    }
    let combined_offense = ts_positive(inp.bot_offense_ratio);
    if (combined_offense.is_none() && offense_count == 0)
        || bot_p_def.is_none()
        || npc_p_atk.is_none()
        || bot_max_hp.is_none()
        || npc_max_hp.is_none()
    {
        return None;
    }

    let offense = combined_offense.unwrap_or_else(|| {
        let mut best = offense_ratios[0];
        if offense_count > 1 {
            best = js_max(best, offense_ratios[1]);
        }
        best
    });
    let resilience = bot_p_def.unwrap_or(0.0) / npc_p_atk.unwrap_or(1.0);
    let health = bot_max_hp.unwrap_or(0.0) / npc_max_hp.unwrap_or(1.0);
    Some(js_max(0.001, offense * resilience * health).cbrt())
}

#[derive(Clone, Debug)]
pub struct TargetScoreInput<'a> {
    pub dead: bool,
    pub attackable: bool,
    pub raid_entity: bool,
    pub retry_cooldown: bool,
    pub incoming_threat: bool,
    pub has_target_matchup: bool,
    pub target_matchup_eligible: bool,
    pub target_matchup_reason: Option<&'a str>,
    pub target_matchup_penalty: f64,
    pub target_matchup_efficiency: f64,
    pub target_matchup_survival_ratio: f64,
    pub bot_level: f64,
    pub npc_level: f64,
    pub distance: f64,
    pub vertical_gap: f64,
    pub allow_trivial_targets: bool,
    pub min_level_gap: f64,
    pub solo: bool,
    pub power: PowerRatioInput,
    pub spot_match: i32,
    pub claimed: bool,
    pub social_allies: f64,
    pub direct_path: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetScoreOutput {
    pub eligible: bool,
    pub score: f64,
    pub reason: String,
    pub reasons: Vec<String>,
    pub has_metrics: bool,
    pub level_gap: f64,
    pub distance: f64,
    pub vertical_gap: f64,
    pub power_ratio: Option<f64>,
}

fn reject_early(reason: &str) -> TargetScoreOutput {
    TargetScoreOutput {
        eligible: false,
        score: f64::NEG_INFINITY,
        reason: reason.to_string(),
        reasons: vec![reason.to_string()],
        has_metrics: false,
        level_gap: 0.0,
        distance: 0.0,
        vertical_gap: 0.0,
        power_ratio: None,
    }
}

pub fn target_score(inp: &TargetScoreInput<'_>) -> TargetScoreOutput {
    if inp.dead || !inp.attackable {
        return reject_early("not_attackable");
    }
    if inp.raid_entity {
        return reject_early("raid_entity_protected");
    }
    if inp.retry_cooldown {
        return reject_early("retry_cooldown");
    }
    if !inp.incoming_threat && inp.has_target_matchup && !inp.target_matchup_eligible {
        let reason = inp
            .target_matchup_reason
            .filter(|s| !s.is_empty())
            .unwrap_or("target_resistance");
        return reject_early(reason);
    }

    let bot_level = js_max(1.0, ts_number(inp.bot_level, 1.0));
    let npc_level = js_max(1.0, ts_number(inp.npc_level, bot_level));
    let level_gap = npc_level - bot_level;
    let distance = js_max(0.0, ts_number(inp.distance, 0.0));
    let vertical_gap = js_max(0.0, ts_number(inp.vertical_gap, 0.0));
    let survival_known = inp.has_target_matchup && inp.target_matchup_survival_ratio.is_finite();

    if !inp.incoming_threat && level_gap > MAX_LEVEL_ADVANTAGE {
        return reject_early("level_too_high");
    }
    let min_level_gap = if inp.allow_trivial_targets && survival_known {
        1.0 - bot_level
    } else {
        js_max(-15.0, ts_number(inp.min_level_gap, MIN_LEVEL_GAP))
    };
    if !inp.incoming_threat && level_gap < min_level_gap {
        return reject_early("level_too_low");
    }
    if vertical_gap > MAX_VERTICAL_GAP {
        return reject_early("vertical_gap");
    }

    let matchup = if inp.solo {
        target_power_ratio(&inp.power)
    } else {
        None
    };
    if !inp.incoming_threat && !survival_known {
        if let Some(m) = matchup {
            if m < MIN_SOLO_POWER_RATIO {
                return TargetScoreOutput {
                    eligible: false,
                    score: f64::NEG_INFINITY,
                    reason: "overmatched_stats".to_string(),
                    reasons: vec![
                        "overmatched_stats".to_string(),
                        format!("power_ratio:{}", js_to_fixed_2(m)),
                    ],
                    has_metrics: true,
                    power_ratio: Some(m),
                    level_gap,
                    distance: js_round(distance),
                    vertical_gap: js_round(vertical_gap),
                };
            }
        }
    }

    let mut reasons = Vec::with_capacity(8);
    let mut value = 1000.0_f64;

    if !inp.incoming_threat && inp.has_target_matchup {
        value -= inp.target_matchup_penalty;
        reasons.push(format!(
            "target_efficiency:{}",
            js_to_fixed_2(inp.target_matchup_efficiency)
        ));
    }

    value -= distance / 10.0;
    let rounded_dist = js_round(distance);
    reasons.push(format!("distance:{}", js_num_str(rounded_dist)));

    value -= level_gap.abs() * 55.0;
    if level_gap > 3.0 {
        value -= (level_gap - 3.0) * 110.0;
        reasons.push(format!("dangerous_level:+{}", js_num_str(level_gap)));
    } else if level_gap < -7.0 {
        value -= (level_gap.abs() - 7.0) * 35.0;
        reasons.push(format!("trivial_level:{}", js_num_str(level_gap)));
    } else {
        reasons.push(format!("level_gap:{}", js_num_str(level_gap)));
    }

    value -= vertical_gap / 4.0;
    let rounded_vert = js_round(vertical_gap);
    if vertical_gap > 250.0 {
        reasons.push(format!("vertical:{}", js_num_str(rounded_vert)));
    }

    if let Some(m) = matchup {
        value -= js_max(0.0, 1.0 - m) * 500.0;
        reasons.push(format!("power_ratio:{}", js_to_fixed_2(m)));
    }

    if inp.spot_match == 1 {
        value += 180.0;
        reasons.push("same_spot".to_string());
    } else if inp.spot_match == -1 {
        value -= 140.0;
        reasons.push("outside_spot".to_string());
    }

    if inp.claimed {
        value -= 450.0;
        reasons.push("claimed".to_string());
    }

    let social_allies = js_max(0.0, ts_number(inp.social_allies, 0.0));
    if social_allies > 0.0 {
        value -= social_allies * 75.0;
        reasons.push(format!("social_allies:{}", js_num_str(social_allies)));
    }

    if inp.incoming_threat {
        value += 1000.0;
        reasons.push("incoming_threat".to_string());
    }

    if inp.direct_path == 1 {
        value += 40.0;
        reasons.push("direct_path".to_string());
    } else if inp.direct_path == -1 {
        value -= 300.0;
        reasons.push("blocked_direct_path".to_string());
    }

    let reason = reasons
        .first()
        .cloned()
        .unwrap_or_else(|| "eligible".to_string());
    TargetScoreOutput {
        eligible: true,
        score: js_round(value),
        reason,
        reasons,
        has_metrics: true,
        level_gap,
        distance: rounded_dist,
        vertical_gap: rounded_vert,
        power_ratio: matchup,
    }
}

pub fn target_rank_indices(eligibles: &[bool], scores: &[f64]) -> Vec<u32> {
    let n = eligibles.len().min(scores.len());
    let mut kept: Vec<(u32, f64)> = Vec::with_capacity(n);
    for i in 0..n {
        if eligibles[i] && scores[i] > 0.0 {
            kept.push((i as u32, scores[i]));
        }
    }
    kept.sort_by(|a, b| f64_cmp_desc(a.1, b.1));
    kept.into_iter().map(|(idx, _)| idx).collect()
}

// ============================================================================
// 2. BotPullEstimate
// ============================================================================

#[derive(Clone, Debug)]
pub struct PullRecord {
    pub id_key: Option<String>,
    pub leader_key: Option<String>,
    pub group_key: Option<String>,
    pub self_id: f64,
    pub clan: String,
    pub help_radius: f64,
    pub hostile: bool,
    pub minion: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub aggro_range: f64,
}

/// Geometry shared by the static spawn table, the JS-compatible pack
/// index and live scans of numeric entity IDs. The target provides the
/// clan help range. A hostile neighbour provides its own aggro range.
#[derive(Clone, Copy)]
pub struct PullArea<'a> {
    pub clan: &'a str,
    pub help_radius: f64,
    pub assist_z: f64,
    pub aggro_z: f64,
}

impl PullArea<'_> {
    #[inline]
    pub fn attracts(&self, distance_sq: f64, dz: f64, clan: &str, aggro: Option<f64>) -> bool {
        (dz.abs() <= self.aggro_z
            && aggro.is_some_and(|r| distance_sq <= r * r))
            || (self.help_radius > 0.0
                && distance_sq <= self.help_radius * self.help_radius
                && dz.abs() <= self.assist_z
                && !self.clan.is_empty()
                && self.clan == clan)
    }
}

pub fn pull_size(
    target: &PullRecord,
    neighbours: &[PullRecord],
    skip_index: Option<usize>,
    assist_z: f64,
    aggro_z: f64,
    minions: f64,
) -> f64 {
    let help_radius = if target.help_radius.is_finite() {
        target.help_radius
    } else {
        0.0
    };
    let area = PullArea {
        clan: &target.clan,
        help_radius,
        assist_z,
        aggro_z,
    };
    let mut joiners = 0usize;
    for (idx, npc) in neighbours.iter().enumerate() {
        if skip_index == Some(idx) || npc.minion {
            continue;
        }
        if let Some(ref npc_id) = npc.id_key {
            if target.id_key.as_deref() == Some(npc_id.as_str())
                || target.leader_key.as_deref() == Some(npc_id.as_str())
            {
                continue;
            }
        }
        let dx = npc.x - target.x;
        let dy = npc.y - target.y;
        let dz = (npc.z - target.z).abs();
        let distance_sq = dx * dx + dy * dy;
        if area.attracts(
            distance_sq,
            dz,
            &npc.clan,
            npc.hostile.then_some(npc.aggro_range),
        ) {
            joiners += 1;
        }
    }
    let clean_minions = if minions.is_finite() && minions != 0.0 {
        js_max(0.0, minions)
    } else {
        0.0
    };
    1.0 + (joiners as f64) + clean_minions
}

pub fn live_minions(
    target_id_key: Option<&str>,
    target_group_key: Option<&str>,
    records: &[PullRecord],
) -> u32 {
    let mut count = 0u32;
    for npc in records {
        if npc.id_key.as_deref() != target_id_key
            && (npc.leader_key.as_deref() == target_group_key
                || npc.id_key.as_deref() == target_group_key)
        {
            count += 1;
        }
    }
    count
}

#[derive(Clone, Debug)]
pub struct PullPack {
    pub records: Vec<PullRecord>,
    pub assist_z: f64,
    pub aggro_z: f64,
    pub reach: f64,
    cells: HashMap<(u64, u64), Vec<usize>>,
    groups: HashMap<Option<String>, Vec<usize>>,
}

#[inline]
fn cell_coords(x: f64, y: f64, reach: f64) -> (u64, u64) {
    (f64_key((x / reach).floor()), f64_key((y / reach).floor()))
}

impl PullPack {
    pub fn new(records: Vec<PullRecord>, assist_z: f64, aggro_z: f64) -> Self {
        let mut reach = 1.0_f64;
        for npc in &records {
            reach = js_max(js_max(reach, npc.help_radius), npc.aggro_range);
        }
        let mut cells: HashMap<(u64, u64), Vec<usize>> = HashMap::new();
        let mut groups: HashMap<Option<String>, Vec<usize>> = HashMap::new();
        for (idx, npc) in records.iter().enumerate() {
            let ckey = cell_coords(npc.x, npc.y, reach);
            cells.entry(ckey).or_default().push(idx);
            groups.entry(npc.group_key.clone()).or_default().push(idx);
        }
        Self {
            records,
            assist_z,
            aggro_z,
            reach,
            cells,
            groups,
        }
    }

    pub fn cells_count(&self) -> usize {
        self.cells.len()
    }

    pub fn pack_pull(&self, target: &PullRecord, skip_index: Option<usize>) -> f64 {
        let minions = match self.groups.get(&target.group_key) {
            Some(group_indices) => {
                let mut count = 0u32;
                for &idx in group_indices {
                    if skip_index == Some(idx) {
                        continue;
                    }
                    let npc = &self.records[idx];
                    if npc.id_key != target.id_key
                        && (npc.leader_key == target.group_key || npc.id_key == target.group_key)
                    {
                        count += 1;
                    }
                }
                count as f64
            }
            None => 0.0,
        };

        if target.help_radius <= self.reach {
            let help_radius = if target.help_radius.is_finite() {
                target.help_radius
            } else {
                0.0
            };
            let mut seen_cells = [(0u64, 0u64); 9];
            let mut seen_len = 0usize;
            let area = PullArea {
                clan: &target.clan,
                help_radius,
                assist_z: self.assist_z,
                aggro_z: self.aggro_z,
            };
            let mut joiners = 0usize;
            for ox in [-self.reach, 0.0, self.reach] {
                for oy in [-self.reach, 0.0, self.reach] {
                    let ckey = cell_coords(target.x + ox, target.y + oy, self.reach);
                    if seen_cells[..seen_len].contains(&ckey) {
                        continue;
                    }
                    seen_cells[seen_len] = ckey;
                    seen_len += 1;
                    if let Some(indices) = self.cells.get(&ckey) {
                        for &idx in indices {
                            if skip_index == Some(idx) {
                                continue;
                            }
                            let npc = &self.records[idx];
                            if npc.minion {
                                continue;
                            }
                            if let Some(ref npc_id) = npc.id_key {
                                if target.id_key.as_deref() == Some(npc_id.as_str())
                                    || target.leader_key.as_deref() == Some(npc_id.as_str())
                                {
                                    continue;
                                }
                            }
                            let dx = npc.x - target.x;
                            let dy = npc.y - target.y;
                            let dz = (npc.z - target.z).abs();
                            let distance_sq = dx * dx + dy * dy;
                            if area.attracts(
                                distance_sq,
                                dz,
                                &npc.clan,
                                npc.hostile.then_some(npc.aggro_range),
                            ) {
                                joiners += 1;
                            }
                        }
                    }
                }
            }
            1.0 + (joiners as f64) + minions
        } else {
            pull_size(
                target,
                &self.records,
                skip_index,
                self.assist_z,
                self.aggro_z,
                minions,
            )
        }
    }
}

#[derive(Clone, Debug)]
pub struct MinionGroupSpec {
    pub minion_id: f64,
    pub min: f64,
    pub max: f64,
}

pub fn minion_joiners(groups_by_boss: &[(f64, Vec<MinionGroupSpec>)]) -> Vec<(f64, f64)> {
    let mut order: Vec<f64> = Vec::new();
    let mut map: HashMap<u64, f64> = HashMap::new();
    for &(boss_id, ref groups) in groups_by_boss {
        let total: f64 = groups.iter().map(|g| (g.min + g.max) / 2.0).sum();
        let bkey = f64_key(boss_id);
        if !map.contains_key(&bkey) {
            order.push(boss_id);
        }
        map.insert(bkey, total);
        for g in groups {
            let mkey = f64_key(g.minion_id);
            if !map.contains_key(&mkey) {
                order.push(g.minion_id);
                map.insert(mkey, total);
            }
        }
    }
    order
        .into_iter()
        .map(|id| (id, map[&f64_key(id)]))
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnnotatedEntry {
    pub entry_index: u32,
    pub pulls: Vec<(f64, f64)>,
    pub pull: f64,
}

pub fn annotate_spot(
    records: &[PullRecord],
    entry_self_ids: &[f64],
    assist_z: f64,
    aggro_z: f64,
    joiners: &HashMap<u64, f64>,
) -> Vec<AnnotatedEntry> {
    let mut sizes: HashMap<u64, HashMap<u64, (f64, u32)>> = HashMap::new();
    for (idx, record) in records.iter().enumerate() {
        let minions = joiners
            .get(&f64_key(record.self_id))
            .copied()
            .unwrap_or(0.0);
        let size = pull_size(record, records, Some(idx), assist_z, aggro_z, minions);
        let by_size = sizes.entry(f64_key(record.self_id)).or_default();
        let entry = by_size.entry(f64_key(size)).or_insert((size, 0));
        entry.1 += 1;
    }

    let mut out = Vec::new();
    for (entry_index, &self_id) in entry_self_ids.iter().enumerate() {
        let Some(by_size) = sizes.get(&f64_key(self_id)) else {
            continue;
        };
        if !by_size.values().any(|&(size, _)| size > 1.0) {
            continue;
        }
        let mut pairs: Vec<(f64, u32)> = by_size.values().copied().collect();
        pairs.sort_by(|a, b| f64_cmp_asc(a.0, b.0));
        let count: u32 = pairs.iter().map(|&(_, n)| n).sum();
        let count_f = count as f64;
        let pulls: Vec<(f64, f64)> = pairs
            .iter()
            .map(|&(size, n)| (size, js_round((n as f64) / count_f * 1000.0) / 1000.0))
            .collect();
        let weighted_sum: f64 = pairs.iter().map(|&(size, n)| size * (n as f64)).sum();
        let pull = js_round(weighted_sum / count_f * 10.0) / 10.0;
        out.push(AnnotatedEntry {
            entry_index: entry_index as u32,
            pulls,
            pull,
        });
    }
    out
}

#[inline]
pub fn pack_factor(k: f64, area_share: f64) -> f64 {
    let share = clamp(
        if area_share.is_finite() {
            area_share
        } else {
            0.0
        },
        0.0,
        1.0,
    );
    (k + 1.0) / 2.0 * (1.0 - share) + k * share
}

#[inline]
pub fn pack_of(pack: f64, pull: f64) -> f64 {
    if pack > 0.0 {
        pack
    } else if pull > 1.0 {
        pack_factor(pull, 0.0)
    } else {
        1.0
    }
}

pub fn pulls_of_mean(raw_mean: f64) -> Vec<(f64, f64)> {
    let mean = if raw_mean.is_finite() && raw_mean != 0.0 {
        raw_mean
    } else {
        1.0
    };
    if !(mean > 1.0) {
        return vec![(1.0, 1.0)];
    }
    let whole = mean.floor();
    let part = mean - whole;
    if part > 0.0 {
        vec![(whole, 1.0 - part), (whole + 1.0, part)]
    } else {
        vec![(whole, 1.0)]
    }
}

pub fn roll_pulls(pulls: &[(f64, f64)], needle_unit: f64) -> f64 {
    if pulls.is_empty() {
        return 1.0;
    }
    let total: f64 = pulls.iter().map(|&(_, share)| share).sum();
    if pulls.len() == 1 || !(total > 0.0) {
        let first = pulls[0].0;
        return if first.is_finite() && first != 0.0 {
            first
        } else {
            1.0
        };
    }
    let mut needle = needle_unit * total;
    for &(size, share) in pulls {
        needle -= share;
        if needle < 0.0 {
            return size;
        }
    }
    pulls[pulls.len() - 1].0
}

// ============================================================================
// 3. BotHuntEfficiency
// ============================================================================

pub const MAX_SPOTS: usize = 8;
pub const MAX_AGE_MS: f64 = 6.0 * 60.0 * 60.0 * 1000.0;
pub const HOUR_MS: f64 = 60.0 * 60.0 * 1000.0;
pub const STAY_KILLS: f64 = 50.0;
pub const NOISE_Z: f64 = 2.0;

pub fn situation_of(
    mode: Option<&str>,
    has_party_id: bool,
    route_mode: Option<&str>,
    activity: Option<&str>,
) -> &'static str {
    let grouped = if let Some(m) = mode.filter(|s| !s.is_empty()) {
        matches!(m, "party" | "duo" | "party_pve")
    } else {
        has_party_id || matches!(route_mode, Some("party" | "duo")) || activity == Some("grouped")
    };
    if grouped {
        "party"
    } else {
        "solo"
    }
}

pub fn efficiency_signature(
    class_id: &str,
    level: f64,
    situation: &str,
    rate_exp: f64,
    rate_adena: f64,
    rate_drop: f64,
    rate_spoil: f64,
    equipped: &mut [String],
) -> String {
    equipped.sort();
    let mut parts = Vec::with_capacity(8 + equipped.len());
    parts.push("net-income-v3".to_string());
    parts.push(class_id.to_string());
    parts.push(js_num_str(level));
    parts.push(situation.to_string());
    parts.push(js_num_str(rate_exp));
    parts.push(js_num_str(rate_adena));
    parts.push(js_num_str(rate_drop));
    parts.push(js_num_str(rate_spoil));
    parts.extend(equipped.iter().cloned());
    parts.join(":")
}

pub fn loot_value(amounts: &[f64], unit_prices: &[f64]) -> f64 {
    let n = amounts.len().min(unit_prices.len());
    let mut value = 0.0_f64;
    for i in 0..n {
        value += js_max(0.0, amounts[i]) * unit_prices[i];
    }
    value
}

#[inline]
pub fn net_income(
    adena: f64,
    loot: f64,
    shots: f64,
    potions: f64,
    cost_shots: f64,
    cost_potions: f64,
) -> f64 {
    adena + loot - shots * cost_shots - potions * cost_potions
}

pub fn consumed_cost(before: &[f64], after: &[f64], prices: &[f64]) -> f64 {
    let n = before.len().min(after.len()).min(prices.len());
    let mut total = 0.0_f64;
    for i in 0..n {
        total += js_max(0.0, before[i] - after[i]) * prices[i];
    }
    total
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct EffRowIn {
    pub spot_id: String,
    pub signature: String,
    pub at: f64,
    pub samples: f64,
    pub exp: f64,
    pub cycle_ms: f64,
    pub adena: f64,
    pub loot: f64,
    pub costs: f64,
    pub kills: f64,
    pub party_roster: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffRowOut {
    pub spot_id: String,
    pub signature: String,
    pub at: f64,
    pub samples: u32,
    pub exp: f64,
    pub cycle_ms: f64,
    pub adena: f64,
    pub loot: f64,
    pub costs: f64,
    pub kills: f64,
    pub party_roster: Option<String>,
    pub source: &'static str,
}

pub struct RecordOutcome {
    pub next: Option<EffRowOut>,
    pub kept_indices: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
pub fn record_efficiency(
    prior: &[EffRowIn],
    key: &str,
    opposite: &str,
    spot_id: &str,
    cycle_ms_raw: f64,
    exp: f64,
    adena_raw: f64,
    loot_raw: f64,
    costs_raw: f64,
    kills_raw: f64,
    party_roster: Option<&str>,
    timestamp: f64,
) -> RecordOutcome {
    let mut kept_indices: Vec<u32> = Vec::with_capacity(prior.len());
    for (idx, row) in prior.iter().enumerate() {
        if (row.signature == key || row.signature == opposite)
            && timestamp >= row.at
            && (timestamp - row.at) < MAX_AGE_MS
        {
            kept_indices.push(idx as u32);
        }
    }

    let cycle_ms = js_max(0.0, cycle_ms_raw);
    if spot_id.is_empty() || !cycle_ms.is_finite() || cycle_ms <= 0.0 || !exp.is_finite() {
        return RecordOutcome {
            next: None,
            kept_indices,
        };
    }

    let old = kept_indices
        .iter()
        .map(|&idx| &prior[idx as usize])
        .find(|row| {
            row.spot_id == spot_id
                && row.signature == key
                && row.party_roster.as_deref() == party_roster
        });

    let mix = |old_val: Option<f64>, value: f64| -> f64 {
        match old_val {
            Some(ov) if ov.is_finite() => ov * 0.75 + value * 0.25,
            _ => value,
        }
    };
    let clean_nonneg = |v: f64| -> f64 {
        if v.is_finite() && v > 0.0 {
            v
        } else {
            0.0
        }
    };

    let adena = clean_nonneg(adena_raw);
    let loot = clean_nonneg(loot_raw);
    let costs = clean_nonneg(costs_raw);
    let kills = clean_nonneg(kills_raw);

    let prior_samples = old
        .map(|o| {
            if o.samples.is_finite() && o.samples > 0.0 {
                o.samples as u32
            } else {
                0
            }
        })
        .unwrap_or(0);
    let samples = 32_u32.min(prior_samples.saturating_add(1));

    let next = EffRowOut {
        spot_id: spot_id.to_string(),
        signature: key.to_string(),
        at: timestamp,
        samples,
        exp: mix(old.map(|o| o.exp), exp),
        cycle_ms: mix(old.map(|o| o.cycle_ms), cycle_ms),
        adena: mix(old.map(|o| o.adena), adena),
        loot: mix(old.map(|o| o.loot), loot),
        costs: mix(old.map(|o| o.costs), costs),
        kills: mix(old.map(|o| o.kills), kills),
        party_roster: party_roster.map(str::to_string),
        source: "cold_round",
    };

    let filtered_kept: Vec<u32> = kept_indices
        .into_iter()
        .filter(|&idx| {
            let row = &prior[idx as usize];
            row.spot_id != spot_id || row.signature != key
        })
        .take(MAX_SPOTS - 1)
        .collect();

    RecordOutcome {
        next: Some(next),
        kept_indices: filtered_kept,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct HuntClockOut {
    pub at: f64,
    pub cycle_ms: f64,
    pub on_spot: f64,
    pub total: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn next_clock(
    clock_at: f64,
    clock_cycle_ms: f64,
    clock_on_spot: f64,
    clock_total: f64,
    hot_at: f64,
    timestamp: f64,
    cycle_ms: f64,
    started_at: f64,
) -> HuntClockOut {
    let at = if clock_at.is_finite() { clock_at } else { 0.0 };
    let mut on_spot = if clock_on_spot.is_finite() {
        clock_on_spot
    } else {
        0.0
    };
    let mut total = if clock_total.is_finite() {
        clock_total
    } else {
        0.0
    };
    let hot = if hot_at.is_finite() { hot_at } else { 0.0 };

    if at > 0.0 && at >= started_at && hot <= at && timestamp > at {
        let elapsed = timestamp - at;
        let keep = (-elapsed / MAX_AGE_MS).exp();
        let prev_cycle = if clock_cycle_ms.is_finite() {
            js_max(0.0, clock_cycle_ms)
        } else {
            0.0
        };
        on_spot = on_spot * keep + js_min(elapsed, prev_cycle);
        total = total * keep + elapsed;
    }

    HuntClockOut {
        at: timestamp,
        cycle_ms: js_round(cycle_ms),
        on_spot: js_round(on_spot),
        total: js_round(total),
    }
}

#[inline]
pub fn on_spot_share(clock_on_spot: f64, clock_total: f64) -> f64 {
    let total = if clock_total.is_finite() {
        clock_total
    } else {
        0.0
    };
    if !(total > 0.0) {
        return 1.0;
    }
    let on_spot = if clock_on_spot.is_finite() {
        clock_on_spot
    } else {
        0.0
    };
    js_max(0.0, js_min(1.0, on_spot / total))
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct StayOut {
    pub spot_id: Option<String>,
    pub kills: f64,
    pub net: f64,
    pub ms: f64,
    pub judged: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn stay_of(
    in_party: bool,
    round_spot_id: Option<&str>,
    round_kills: f64,
    round_adena: f64,
    round_loot: f64,
    round_costs: f64,
    round_cycle_ms: f64,
    prev_spot_id: Option<&str>,
    prev_kills: f64,
    prev_net: f64,
    prev_ms: f64,
    prev_judged: bool,
    has_prev_stay: bool,
) -> Option<StayOut> {
    if in_party {
        return None;
    }
    let same = has_prev_stay && prev_spot_id == round_spot_id;
    Some(StayOut {
        spot_id: round_spot_id.map(str::to_string),
        kills: (if same { prev_kills } else { 0.0 }) + round_kills,
        net: (if same { prev_net } else { 0.0 }) + round_adena + round_loot - round_costs,
        ms: (if same { prev_ms } else { 0.0 }) + round_cycle_ms,
        judged: same && prev_judged,
    })
}

pub fn disappoints(
    has_stay: bool,
    stay_judged: bool,
    stay_kills: f64,
    stay_ms: f64,
    stay_net: f64,
    stay_spot_id: Option<&str>,
    earning_spot_id: Option<&str>,
    earning_expected: f64,
) -> bool {
    if !has_stay || stay_judged || !(stay_kills >= STAY_KILLS) || !(stay_ms > 0.0) {
        return false;
    }
    let Some(e_spot) = earning_spot_id.filter(|s| !s.is_empty()) else {
        return false;
    };
    if stay_spot_id != Some(e_spot) || !(earning_expected > 0.0) {
        return false;
    }
    stay_net / stay_ms * HOUR_MS < earning_expected * (1.0 - NOISE_Z / stay_kills.sqrt())
}

#[inline]
pub fn buff_purchase_cost(
    purchase_at: f64,
    purchase_price: f64,
    clock_at: f64,
    timestamp: f64,
) -> f64 {
    let at = if purchase_at.is_finite() {
        purchase_at
    } else {
        0.0
    };
    let c_at = if clock_at.is_finite() { clock_at } else { 0.0 };
    if at > c_at && at <= timestamp {
        if purchase_price.is_finite() && purchase_price > 0.0 {
            purchase_price
        } else {
            0.0
        }
    } else {
        0.0
    }
}

pub fn sampled_rows_indices(rows: &[EffRowIn], key: &str, timestamp: f64) -> Vec<u32> {
    let mut out = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        if row.signature == key
            && row.samples >= 3.0
            && timestamp >= row.at
            && (timestamp - row.at) < MAX_AGE_MS
            && row.exp.is_finite()
            && row.cycle_ms.is_finite()
            && row.cycle_ms > 0.0
        {
            out.push(idx as u32);
        }
    }
    out
}

pub fn efficiency_scores(rows: &[EffRowIn], key: &str, timestamp: f64) -> Vec<(String, f64)> {
    let indices = sampled_rows_indices(rows, key, timestamp);
    let mut best = 0.0_f64;
    for &idx in &indices {
        let row = &rows[idx as usize];
        best = js_max(best, row.exp / row.cycle_ms);
    }
    if !(best > 0.0) {
        return indices
            .into_iter()
            .map(|idx| (rows[idx as usize].spot_id.clone(), -40.0))
            .collect();
    }
    indices
        .into_iter()
        .map(|idx| {
            let row = &rows[idx as usize];
            let raw = 55.0 * row.exp / row.cycle_ms / best - 40.0;
            let score = js_round(js_max(-40.0, js_min(15.0, raw)));
            (row.spot_id.clone(), score)
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct RecordRoundInput<'a> {
    pub prior: &'a [EffRowIn],
    pub class_id: &'a str,
    pub level: f64,
    pub has_party_id: bool,
    pub route_mode: Option<&'a str>,
    pub activity: Option<&'a str>,
    pub rate_exp: f64,
    pub rate_adena: f64,
    pub rate_drop: f64,
    pub rate_spoil: f64,
    pub equipped: Vec<String>,
    pub spot_id: Option<&'a str>,
    pub cycle_ms: f64,
    pub exp: f64,
    pub adena: f64,
    pub kills: f64,
    pub party_roster: Option<&'a str>,
    pub loot_amounts: &'a [f64],
    pub loot_prices: &'a [f64],
    pub before_amounts: &'a [f64],
    pub after_amounts: &'a [f64],
    pub consumable_prices: &'a [f64],
    pub purchase_at: f64,
    pub purchase_price: f64,
    pub clock_at: f64,
    pub clock_cycle_ms: f64,
    pub clock_on_spot: f64,
    pub clock_total: f64,
    pub hot_at: f64,
    pub started_at: f64,
    pub timestamp: f64,
    pub in_party: bool,
    pub has_prev_stay: bool,
    pub prev_stay_spot_id: Option<&'a str>,
    pub prev_stay_kills: f64,
    pub prev_stay_net: f64,
    pub prev_stay_ms: f64,
    pub prev_stay_judged: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordRoundOutput {
    pub hunt_clock: HuntClockOut,
    pub next: Option<EffRowOut>,
    pub kept_indices: Vec<u32>,
    pub stay: Option<StayOut>,
}

pub fn record_round(mut input: RecordRoundInput<'_>) -> RecordRoundOutput {
    let hunt_clock = next_clock(
        input.clock_at,
        input.clock_cycle_ms,
        input.clock_on_spot,
        input.clock_total,
        input.hot_at,
        input.timestamp,
        input.cycle_ms,
        input.started_at,
    );
    let loot = loot_value(input.loot_amounts, input.loot_prices);
    let costs = consumed_cost(
        input.before_amounts,
        input.after_amounts,
        input.consumable_prices,
    ) + buff_purchase_cost(
        input.purchase_at,
        input.purchase_price,
        input.clock_at,
        input.timestamp,
    );
    let situation = situation_of(None, input.has_party_id, input.route_mode, input.activity);
    let opposite_situation = if situation == "solo" { "party" } else { "solo" };
    let key = efficiency_signature(
        input.class_id,
        input.level,
        situation,
        input.rate_exp,
        input.rate_adena,
        input.rate_drop,
        input.rate_spoil,
        &mut input.equipped,
    );
    let opposite = efficiency_signature(
        input.class_id,
        input.level,
        opposite_situation,
        input.rate_exp,
        input.rate_adena,
        input.rate_drop,
        input.rate_spoil,
        &mut input.equipped,
    );
    let record_out = record_efficiency(
        input.prior,
        &key,
        &opposite,
        input.spot_id.unwrap_or(""),
        input.cycle_ms,
        input.exp,
        input.adena,
        loot,
        costs,
        input.kills,
        input.party_roster,
        input.timestamp,
    );
    let stay = stay_of(
        input.in_party,
        input.spot_id,
        input.kills,
        input.adena,
        loot,
        costs,
        input.cycle_ms,
        input.prev_stay_spot_id,
        input.prev_stay_kills,
        input.prev_stay_net,
        input.prev_stay_ms,
        input.prev_stay_judged,
        input.has_prev_stay,
    );
    RecordRoundOutput {
        hunt_clock,
        next: record_out.next,
        kept_indices: record_out.kept_indices,
        stay,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BestIncomeOut {
    pub spot_id: String,
    pub per_hour: f64,
    pub per_kill: f64,
    pub exp_per_hour: f64,
    pub money_per_hour: f64,
}

pub fn best_income(rows: &[EffRowIn], share: f64) -> Option<BestIncomeOut> {
    best_income_of(rows, share)
}

/// Price a filtered set of personal samples without cloning their spot,
/// party and equipment strings to form a second contiguous slice.
pub fn best_income_of<'a>(
    rows: impl IntoIterator<Item = &'a EffRowIn>,
    share: f64,
) -> Option<BestIncomeOut> {
    let mut best: Option<BestIncomeOut> = None;
    for row in rows {
        if !row.adena.is_finite() || !row.loot.is_finite() || !row.kills.is_finite() {
            continue;
        }
        let costs = if row.costs.is_finite() && row.costs > 0.0 {
            row.costs
        } else {
            0.0
        };
        let income = row.adena + row.loot - costs;
        let per_hour = income / row.cycle_ms * HOUR_MS * share;
        if let Some(ref b) = best {
            if per_hour <= b.per_hour {
                continue;
            }
        }
        best = Some(BestIncomeOut {
            spot_id: row.spot_id.clone(),
            per_hour,
            per_kill: if row.kills > 0.0 {
                income / row.kills
            } else {
                0.0
            },
            exp_per_hour: row.exp / row.cycle_ms * HOUR_MS * share,
            money_per_hour: (row.adena + row.loot) / row.cycle_ms * HOUR_MS,
        });
    }
    best
}

// ============================================================================
// 4. HuntCycle
// ============================================================================

pub const KIT_FEATURES: [&str; 4] = ["offence", "pDefence", "mDefence", "hp"];
pub const KIT_PRIOR_FIGHT: [f64; 4] = [-1.0, 0.0, 0.0, 0.0];
pub const KIT_PRIOR_TAKEN: [f64; 4] = [-1.0, -1.0, -1.0, 0.0];

#[derive(Clone, Debug)]
pub struct KitNumbers {
    pub p_atk: f64,
    pub atk_spd: f64,
    pub accur: f64,
    pub critical: f64,
    pub m_atk: f64,
    pub cast_spd: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub evasion: f64,
    pub max_hp: f64,
    pub bow_atk_ms: f64,
}

#[derive(Clone, Debug)]
pub struct CycleRowIn {
    pub spot_id: String,
    pub fight: f64,
    pub rest: f64,
    pub taken: f64,
    pub spell_taken: f64,
    pub hp_lost: f64,
    pub mp_lost: f64,
    pub potions: f64,
    pub deaths: f64,
    pub kph: f64,
    pub cap: f64,
    pub pull: f64,
    pub money: f64,
    pub shots: f64,
    pub mob_accur: f64,
    pub mob_evasion: f64,
}

#[derive(Clone, Debug)]
struct PrecomputedRow {
    row: CycleRowIn,
    ref_rate: f64,
    ref_hits: f64,
    ref_need: f64,
    spell_share: f64,
}

#[derive(Clone, Debug)]
pub struct KitSurface {
    pub fight: Option<[f64; 4]>,
    pub taken: Option<[f64; 4]>,
}

#[inline]
fn hit_chance_flat(accuracy: f64, evasion: f64) -> f64 {
    let acc = if accuracy.is_finite() { accuracy } else { 0.0 };
    let ev = if evasion.is_finite() { evasion } else { 0.0 };
    let chance = (80.0 + 2.0 * (acc - ev)) * 10.0;
    js_max(js_min(chance, 980.0), 200.0) / 1000.0
}

#[inline]
fn calc_melee_atk_ms(atk_spd: f64) -> f64 {
    let rate = if atk_spd.is_finite() { atk_spd } else { 0.0 };
    let raw = if rate < 2.0 { 2700.0 } else { 470000.0 / rate };
    js_max(250.0, raw)
}

#[inline]
pub fn damage_rate(n: &KitNumbers, magic: bool, mob_evasion: f64) -> f64 {
    if magic {
        let m_atk = js_max(1.0, if n.m_atk.is_finite() { n.m_atk } else { 1.0 });
        let cast_raw = if n.cast_spd.is_finite() && n.cast_spd != 0.0 {
            n.cast_spd
        } else {
            333.0
        };
        let cast_spd = js_max(1.0, cast_raw);
        let spell_damage = 91.0 * m_atk.sqrt();
        let cast_sec = js_max(0.5, 3.0 * 333.0 / cast_spd);
        return spell_damage / cast_sec;
    }
    let atk_ms = if n.bow_atk_ms > 0.0 {
        n.bow_atk_ms
    } else {
        let spd = if n.atk_spd.is_finite() && n.atk_spd != 0.0 {
            n.atk_spd
        } else {
            300.0
        };
        calc_melee_atk_ms(spd)
    };
    let per_second = 1000.0 / atk_ms;
    let p_atk = js_max(1.0, if n.p_atk.is_finite() { n.p_atk } else { 1.0 });
    let attack_rate = 70.0 * p_atk * per_second;
    let crit_factor = 1.0 + js_min(1.0, js_max(0.0, n.critical) / 1000.0);
    attack_rate * hit_chance_flat(n.accur, mob_evasion) * crit_factor
}

#[inline]
pub fn hits_on(n: &KitNumbers, mob_accur: f64) -> f64 {
    let p_def = js_max(1.0, n.p_def);
    70.0 / p_def * 253.0 / 500.0 * hit_chance_flat(mob_accur, n.evasion)
}

#[inline]
fn damage_scale(
    n: &KitNumbers,
    ref_m_def: f64,
    row: &CycleRowIn,
    spells: bool,
    ref_hits: f64,
) -> f64 {
    let magic = js_max(1.0, ref_m_def) / js_max(1.0, n.m_def);
    if spells {
        return magic;
    }
    let spell_share = if row.taken > 0.0 {
        let st = if row.spell_taken.is_finite() && row.spell_taken > 0.0 {
            row.spell_taken
        } else {
            0.0
        };
        js_min(1.0, st / row.taken)
    } else {
        0.0
    };
    (1.0 - spell_share) * hits_on(n, row.mob_accur) / ref_hits + spell_share * magic
}

pub fn kit_features(
    n: &KitNumbers,
    r: &KitNumbers,
    mob_accur: f64,
    mob_evasion: f64,
    magic: bool,
) -> [f64; 4] {
    let ratio =
        |own: f64, reference: f64| -> f64 { (js_max(1e-9, own) / js_max(1e-9, reference)).ln() };
    [
        ratio(
            damage_rate(n, magic, mob_evasion),
            damage_rate(r, magic, mob_evasion),
        ),
        ratio(hits_on(r, mob_accur), hits_on(n, mob_accur)),
        ratio(js_max(1.0, n.m_def), js_max(1.0, r.m_def)),
        ratio(js_max(1.0, n.max_hp), js_max(1.0, r.max_hp)),
    ]
}

pub fn weigh_features(features: &[f64], spell_share: f64) -> [f64; 4] {
    let clean_share = if spell_share.is_finite() {
        spell_share
    } else {
        0.0
    };
    let spells = js_min(1.0, js_max(0.0, clean_share));
    let f0 = features.first().copied().unwrap_or(f64::NAN);
    let f1 = features.get(1).copied().unwrap_or(f64::NAN);
    let f2 = features.get(2).copied().unwrap_or(f64::NAN);
    let f3 = features.get(3).copied().unwrap_or(f64::NAN);
    [f0, f1 * (1.0 - spells), f2 * spells, f3]
}

#[inline]
fn surface_ratio(coeffs: &[f64; 4], features: &[f64; 4]) -> f64 {
    let mut sum = 0.0_f64;
    for i in 0..4 {
        let c = if coeffs[i].is_finite() {
            coeffs[i]
        } else {
            0.0
        };
        sum += c * features[i];
    }
    sum.exp()
}

#[inline]
fn rest_seconds_with_regen(
    missing_hp: f64,
    missing_mp: f64,
    regen_hp: f64,
    regen_mp: f64,
    require_mana: bool,
) -> f64 {
    let hp_sec = js_max(0.0, missing_hp) / js_max(0.01, regen_hp / 3.0);
    let mp_sec = if require_mana {
        js_max(0.0, missing_mp) / js_max(0.01, regen_mp / 3.0)
    } else {
        0.0
    };
    js_max(hp_sec, mp_sec)
}

#[derive(Clone, Debug, PartialEq)]
pub struct HuntHourOut {
    pub fight: f64,
    pub rest: f64,
    pub share: f64,
    pub taken_share: f64,
    pub deaths: f64,
    pub own: f64,
    pub kills: f64,
    pub income: f64,
}

#[derive(Clone, Debug)]
pub struct HuntCycleModel {
    rows: Vec<PrecomputedRow>,
    ref_numbers: KitNumbers,
    surface: Option<KitSurface>,
    magic: bool,
    require_mana: bool,
    may_cast: bool,
    hour_adena: f64,
    death_adena: f64,
    costs_shots: f64,
    costs_potions: f64,
}

impl HuntCycleModel {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rows_in: Vec<CycleRowIn>,
        ref_numbers: KitNumbers,
        ref_regen_hp: f64,
        ref_regen_mp: f64,
        surface: Option<KitSurface>,
        magic: bool,
        require_mana: bool,
        may_cast: bool,
        hour_adena: f64,
        death_adena: f64,
        costs_shots: f64,
        costs_potions: f64,
    ) -> Self {
        let rows = rows_in
            .into_iter()
            .map(|row| {
                let ref_rate = damage_rate(&ref_numbers, magic, row.mob_evasion);
                let ref_hits = hits_on(&ref_numbers, row.mob_accur);
                let ref_need = rest_seconds_with_regen(
                    row.hp_lost,
                    row.mp_lost,
                    ref_regen_hp,
                    ref_regen_mp,
                    require_mana,
                );
                let spell_share = if row.taken > 0.0 {
                    row.spell_taken / row.taken
                } else {
                    0.0
                };
                PrecomputedRow {
                    row,
                    ref_rate,
                    ref_hits,
                    ref_need,
                    spell_share,
                }
            })
            .collect();
        Self {
            rows,
            ref_numbers,
            surface,
            magic,
            require_mana,
            may_cast,
            hour_adena,
            death_adena,
            costs_shots,
            costs_potions,
        }
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn hour_at(
        &self,
        n: &KitNumbers,
        regen_hp: f64,
        regen_mp: f64,
        index: usize,
        spells: bool,
        potion_heal: f64,
        potion_cost: bool,
    ) -> Option<HuntHourOut> {
        let pre = self.rows.get(index)?;
        let row = &pre.row;
        let features = self.surface.as_ref().map(|_| {
            weigh_features(
                &kit_features(
                    n,
                    &self.ref_numbers,
                    row.mob_accur,
                    row.mob_evasion,
                    self.magic,
                ),
                pre.spell_share,
            )
        });

        let fight = match (&features, &self.surface) {
            (
                Some(feat),
                Some(KitSurface {
                    fight: Some(coeffs),
                    ..
                }),
            ) => row.fight * surface_ratio(coeffs, feat),
            _ => row.fight * pre.ref_rate / damage_rate(n, self.magic, row.mob_evasion),
        };
        let share = if row.fight > 0.0 {
            fight / row.fight
        } else {
            1.0
        };

        let taken = match (&features, &self.surface) {
            (
                Some(feat),
                Some(KitSurface {
                    taken: Some(coeffs),
                    ..
                }),
            ) if !spells => row.taken * surface_ratio(coeffs, feat),
            _ => {
                row.taken
                    * share
                    * damage_scale(n, self.ref_numbers.m_def, row, spells, pre.ref_hits)
            }
        };
        let taken_share = if row.taken > 0.0 {
            taken / row.taken
        } else {
            1.0
        };
        let hp_need = row.hp_lost + taken - row.taken + potion_heal * row.potions * taken_share;
        let own_rest = rest_seconds_with_regen(
            hp_need,
            row.mp_lost * share,
            regen_hp,
            regen_mp,
            self.require_mana,
        );
        let seated = js_max(0.0, row.rest + own_rest - pre.ref_need);
        let load = taken / js_max(1.0, n.max_hp);
        let ref_load = row.taken / js_max(1.0, self.ref_numbers.max_hp);
        let deaths = if ref_load > 0.0 {
            row.deaths * load / ref_load
        } else {
            row.deaths
        };

        let idle = js_max(0.0, 3600.0 / row.kph - row.fight - row.rest);
        let own = 3600.0 / js_max(1.0, fight + seated + idle);
        let kills = js_min(own, row.cap) * row.pull;
        let potions = if potion_heal > 0.0 || !potion_cost {
            0.0
        } else {
            row.potions * taken_share * self.costs_potions
        };
        let income = kills
            * (row.money
                - row.shots * share * self.costs_shots
                - potions
                - deaths * self.death_adena);

        Some(HuntHourOut {
            fight,
            rest: seated,
            share,
            taken_share,
            deaths,
            own,
            kills,
            income,
        })
    }

    pub fn income(
        &self,
        n: &KitNumbers,
        regen_hp: f64,
        regen_mp: f64,
        spells: bool,
        potion_heal: f64,
        potion_cost: bool,
    ) -> f64 {
        if self.rows.is_empty() {
            return 0.0;
        }
        let mut best = f64::NEG_INFINITY;
        for idx in 0..self.rows.len() {
            if let Some(one) =
                self.hour_at(n, regen_hp, regen_mp, idx, spells, potion_heal, potion_cost)
            {
                best = js_max(best, one.income);
            }
        }
        best
    }

    #[inline]
    fn share_ratio(&self, was: f64, now: f64) -> f64 {
        (now - was) / (if was > 0.0 { was } else { self.hour_adena })
    }

    pub fn gain_from_baseline(
        &self,
        before_hits: f64,
        before_spells: f64,
        after: &KitNumbers,
        after_regen_hp: f64,
        after_regen_mp: f64,
    ) -> f64 {
        if self.rows.is_empty() {
            return 0.0;
        }
        let after_hits = self.income(after, after_regen_hp, after_regen_mp, false, 0.0, true);
        let physical = self.share_ratio(before_hits, after_hits);
        if self.may_cast {
            let after_spells = self.income(after, after_regen_hp, after_regen_mp, true, 0.0, true);
            js_max(physical, self.share_ratio(before_spells, after_spells))
        } else {
            physical
        }
    }

    pub fn potion_gain(&self, n: &KitNumbers, regen_hp: f64, regen_mp: f64, heal: f64) -> f64 {
        if self.rows.is_empty() || !(heal > 0.0) {
            return 0.0;
        }
        let with_heal = self.income(n, regen_hp, regen_mp, false, heal, true);
        let without_cost = self.income(n, regen_hp, regen_mp, false, 0.0, false);
        js_max(0.0, self.share_ratio(with_heal, without_cost))
    }

    pub fn kept_from_baseline(
        &self,
        was: f64,
        after: &KitNumbers,
        after_regen_hp: f64,
        after_regen_mp: f64,
    ) -> f64 {
        if !(was > 0.0) {
            return 1.0;
        }
        let now = self.income(after, after_regen_hp, after_regen_mp, false, 0.0, true);
        js_min(1.0, js_max(0.0, now) / was)
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_power() -> PowerRatioInput {
        PowerRatioInput {
            role: TargetRole::Other,
            bot_p_atk: 79.0,
            bot_m_atk: 41.0,
            bot_p_def: 247.0,
            bot_max_hp: 853.0,
            npc_p_atk: 250.0,
            npc_p_def: 145.0,
            npc_m_def: 120.0,
            npc_max_hp: 1279.0,
            bot_offense_ratio: f64::NAN,
        }
    }

    #[test]
    fn test_target_scorer_power_ratio_and_gates() {
        let p = sample_power();
        let ratio = target_power_ratio(&p).unwrap();
        assert!(ratio < MIN_SOLO_POWER_RATIO);

        let score_in = TargetScoreInput {
            dead: false,
            attackable: true,
            raid_entity: false,
            retry_cooldown: false,
            incoming_threat: false,
            has_target_matchup: false,
            target_matchup_eligible: true,
            target_matchup_reason: None,
            target_matchup_penalty: 0.0,
            target_matchup_efficiency: 1.0,
            target_matchup_survival_ratio: f64::NAN,
            bot_level: 55.0,
            npc_level: 55.0,
            distance: 100.0,
            vertical_gap: 0.0,
            allow_trivial_targets: false,
            min_level_gap: f64::NAN,
            solo: true,
            power: p,
            spot_match: 1,
            claimed: false,
            social_allies: 0.0,
            direct_path: 1,
        };
        let res = target_score(&score_in);
        assert!(!res.eligible);
        assert_eq!(res.reason, "overmatched_stats");
        assert!(res.has_metrics);
        assert!(res.power_ratio.is_some());

        // Party target bypasses solo power gate
        let mut party_in = score_in.clone();
        party_in.solo = false;
        let party_res = target_score(&party_in);
        assert!(party_res.eligible);
        assert!(party_res.score > 1000.0);

        // Survival known bypasses overmatched_stats and allow_trivial_targets relaxes min gap
        let mut healer_in = score_in;
        healer_in.bot_level = 70.0;
        healer_in.npc_level = 52.0;
        healer_in.allow_trivial_targets = true;
        healer_in.has_target_matchup = true;
        healer_in.target_matchup_survival_ratio = 2.0;
        let healer_res = target_score(&healer_in);
        assert!(healer_res.eligible);
        assert!(healer_res.reasons.iter().any(|r| r == "trivial_level:-18"));
    }

    #[test]
    fn test_target_scorer_rank_nan_safe() {
        let eligibles = [true, true, false, true, true];
        let scores = [100.0, f64::NAN, 500.0, 250.0, -10.0];
        let ranked = target_rank_indices(&eligibles, &scores);
        assert_eq!(ranked, vec![3, 0]);
    }

    fn pull_mob(x: f64, self_id: f64, clan: &str, help_radius: f64, hostile: bool) -> PullRecord {
        PullRecord {
            id_key: None,
            leader_key: None,
            group_key: None,
            self_id,
            clan: clan.to_string(),
            help_radius,
            hostile,
            minion: false,
            x,
            y: 0.0,
            z: 0.0,
            aggro_range: 500.0,
        }
    }

    #[test]
    fn test_pull_estimate_graph_and_pack() {
        let mut ant = pull_mob(0.0, 10.0, "ant", 300.0, false);
        ant.id_key = Some("n:1".to_string());
        ant.group_key = Some("n:1".to_string());
        let mut helper = pull_mob(100.0, 10.0, "ant", 300.0, true);
        helper.id_key = Some("n:2".to_string());
        helper.group_key = Some("n:2".to_string());
        let mut far_hostile = pull_mob(5000.0, 20.0, "", 0.0, true);
        far_hostile.id_key = Some("n:3".to_string());
        far_hostile.group_key = Some("n:3".to_string());

        let records = vec![ant.clone(), helper, far_hostile];
        assert_eq!(pull_size(&ant, &records, Some(0), 600.0, 400.0, 0.0), 2.0);

        let pack = PullPack::new(records.clone(), 600.0, 400.0);
        assert_eq!(pack.cells_count(), 2);
        assert_eq!(pack.pack_pull(&ant, Some(0)), 2.0);
        assert_eq!(pack.pack_pull(&ant, None), 2.0);

        let mut joiners = HashMap::new();
        joiners.insert(f64_key(20.0), 2.0);
        let annotated = annotate_spot(&records, &[10.0, 20.0], 600.0, 400.0, &joiners);
        assert_eq!(annotated.len(), 2);
        // Both ant and helper share clan "ant" within help_radius=300, so each pulls the other (pull=2.0).
        assert_eq!(annotated[0].pull, 2.0);
        assert_eq!(annotated[0].pulls, vec![(2.0, 1.0)]);
        assert_eq!(annotated[1].pull, 3.0);
        assert_eq!(annotated[1].pulls, vec![(3.0, 1.0)]);

        // packFactor(Infinity, 0) must yield NaN (Infinity * 0 = NaN)
        assert!(pack_factor(f64::INFINITY, 0.0).is_nan());
        assert_eq!(pack_factor(3.0, 0.0), 2.0);
        assert_eq!(pack_factor(3.0, 1.0), 3.0);
        assert_eq!(pulls_of_mean(2.5), vec![(2.0, 0.5), (3.0, 0.5)]);
        assert_eq!(
            roll_pulls(&[(1.0, 0.7), (2.0, 0.25), (4.0, 0.05)], 0.7),
            2.0
        );
    }

    #[test]
    fn test_hunt_efficiency_record_clock_and_scores() {
        let mut eq = vec!["1:0".to_string(), "10:3".to_string()];
        let sig = efficiency_signature("9", 40.0, "solo", 1.0, 1.0, 1.0, 1.0, &mut eq);
        assert_eq!(sig, "net-income-v3:9:40:solo:1:1:1:1:10:3:1:0");

        let mut rows: Vec<EffRowIn> = Vec::new();
        for i in 0..10 {
            let out = record_efficiency(
                &rows,
                &sig,
                "other",
                &format!("spot-{i}"),
                1000.0,
                100.0,
                500.0,
                100.0,
                50.0,
                2.0,
                None,
                1000.0,
            );
            let next = out.next.unwrap();
            let mut next_rows = vec![EffRowIn {
                spot_id: next.spot_id,
                signature: next.signature,
                at: next.at,
                samples: next.samples as f64,
                exp: next.exp,
                cycle_ms: next.cycle_ms,
                adena: next.adena,
                loot: next.loot,
                costs: next.costs,
                kills: next.kills,
                party_roster: next.party_roster,
            }];
            for k in out.kept_indices {
                next_rows.push(rows[k as usize].clone());
            }
            rows = next_rows;
        }
        assert_eq!(rows.len(), MAX_SPOTS);

        let clock = next_clock(1000.0, 60000.0, 0.0, 0.0, 0.0, 61000.0, 60000.0, 0.0);
        assert!(on_spot_share(clock.on_spot, clock.total) > 0.99);

        assert!(disappoints(
            true,
            false,
            50.0,
            3_600_000.0,
            600.0,
            Some("rich"),
            Some("rich"),
            1000.0
        ));
        assert!(!disappoints(
            true,
            false,
            50.0,
            3_600_000.0,
            750.0,
            Some("rich"),
            Some("rich"),
            1000.0
        ));
    }

    #[test]
    fn test_hunt_cycle_features_and_model() {
        let ref_num = KitNumbers {
            p_atk: 100.0,
            atk_spd: 300.0,
            accur: 40.0,
            critical: 40.0,
            m_atk: 50.0,
            cast_spd: 300.0,
            p_def: 200.0,
            m_def: 150.0,
            evasion: 35.0,
            max_hp: 1000.0,
            bow_atk_ms: 0.0,
        };
        assert_eq!(
            kit_features(&ref_num, &ref_num, 40.0, 30.0, false),
            [0.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(
            weigh_features(&[1.0, 2.0, 3.0, 4.0], 0.0),
            [1.0, 2.0, 0.0, 4.0]
        );
        assert_eq!(
            weigh_features(&[1.0, 2.0, 3.0, 4.0], 1.0),
            [1.0, 0.0, 3.0, 4.0]
        );

        let row = CycleRowIn {
            spot_id: "s1".to_string(),
            fight: 10.0,
            rest: 5.0,
            taken: 100.0,
            spell_taken: 0.0,
            hp_lost: 100.0,
            mp_lost: 0.0,
            potions: 0.1,
            deaths: 0.0,
            kph: 180.0,
            cap: 300.0,
            pull: 1.0,
            money: 1000.0,
            shots: 10.0,
            mob_accur: 40.0,
            mob_evasion: 30.0,
        };
        let model = HuntCycleModel::new(
            vec![row],
            ref_num.clone(),
            15.0,
            10.0,
            None,
            false,
            false,
            true,
            10000.0,
            5000.0,
            10.0,
            50.0,
        );
        let base_income = model.income(&ref_num, 15.0, 10.0, false, 0.0, true);
        let mut stronger = ref_num.clone();
        stronger.p_atk = 150.0;
        assert!(model.gain_from_baseline(base_income, base_income, &stronger, 15.0, 10.0) > 0.0);
        assert!(model.potion_gain(&ref_num, 15.0, 10.0, 300.0) > 0.0);
        assert_eq!(
            model.kept_from_baseline(base_income, &ref_num, 15.0, 10.0),
            1.0
        );
    }

    #[test]
    fn test_pull_pack_without_id_skips_skip_index() {
        let a = pull_mob(0.0, 10.0, "ant", 300.0, true);
        let b = pull_mob(100.0, 10.0, "ant", 300.0, true);
        let records = vec![a.clone(), b];
        let pack = PullPack::new(records, 600.0, 400.0);
        // Without id_key, passing skip_index = Some(0) must skip index 0 itself.
        assert_eq!(pack.pack_pull(&a, Some(0)), 2.0);
        // Fallback path when target.help_radius > pack.reach must also skip index 0.
        let mut far_reach_a = a;
        far_reach_a.help_radius = 1000.0;
        assert_eq!(pack.pack_pull(&far_reach_a, Some(0)), 2.0);
    }

    #[test]
    fn test_hunt_efficiency_nan_null_costs_and_record_round() {
        let mut eq = vec!["1:0".to_string()];
        let sig = efficiency_signature("9", 35.0, "solo", 1.0, 1.0, 1.0, 1.0, &mut eq);
        let legacy_row = EffRowIn {
            spot_id: "field".to_string(),
            signature: sig,
            at: 1000.0,
            samples: 1.0,
            exp: 100.0,
            cycle_ms: 60000.0,
            adena: 500.0,
            loot: 0.0,
            costs: f64::NAN,
            kills: 2.0,
            party_roster: Some("\0null".to_string()),
        };
        let out = record_round(RecordRoundInput {
            prior: &[legacy_row],
            class_id: "9",
            level: 35.0,
            has_party_id: false,
            route_mode: None,
            activity: None,
            rate_exp: 1.0,
            rate_adena: 1.0,
            rate_drop: 1.0,
            rate_spoil: 1.0,
            equipped: vec!["1:0".to_string()],
            spot_id: Some("field"),
            cycle_ms: 60000.0,
            exp: 100.0,
            adena: 600.0,
            kills: 2.0,
            party_roster: Some("\0null"),
            loot_amounts: &[10.0],
            loot_prices: &[5.0],
            before_amounts: &[20.0],
            after_amounts: &[10.0],
            consumable_prices: &[4.0],
            purchase_at: 1500.0,
            purchase_price: 10.0,
            clock_at: 1000.0,
            clock_cycle_ms: 60000.0,
            clock_on_spot: 0.0,
            clock_total: 0.0,
            hot_at: 0.0,
            started_at: 0.0,
            timestamp: 61000.0,
            in_party: false,
            has_prev_stay: false,
            prev_stay_spot_id: None,
            prev_stay_kills: 0.0,
            prev_stay_net: 0.0,
            prev_stay_ms: 0.0,
            prev_stay_judged: false,
        });
        let next = out.next.unwrap();
        // costs = 10 * 4 + 10 = 50; prior costs was NaN (null), so mix must take 50.0 directly, NOT 12.5!
        assert_eq!(next.costs, 50.0);
        assert_eq!(next.samples, 2);
        let stay = out.stay.unwrap();
        assert_eq!(stay.spot_id.as_deref(), Some("field"));
        assert_eq!(stay.net, 600.0 + 50.0 - 50.0);
        assert!(on_spot_share(out.hunt_clock.on_spot, out.hunt_clock.total) > 0.99);
    }

    #[test]
    fn test_js_to_fixed_2_v8_tie_rounding() {
        assert_eq!(js_to_fixed_2(0.615), "0.61");
        assert_eq!(js_to_fixed_2(-0.0), "0.00");
        assert_eq!(js_to_fixed_2(0.005), "0.01");
        assert_eq!(js_to_fixed_2(1.005), "1.00");
        assert_eq!(js_to_fixed_2(1.255), "1.25");
        assert_eq!(js_to_fixed_2(f64::NAN), "NaN");
    }
}
