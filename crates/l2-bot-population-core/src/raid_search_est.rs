#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for raid roster priority, party spot risk
//! memory, conservative raid healing capacity estimation, and raid roster
//! combination coverage.

use std::collections::{HashMap, HashSet};

/// Normalizes `f64` bit patterns so `-0.0 == +0.0` and all `NaN`s share a key.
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

/// JS `Number(v) || 0` semantics: converts `NaN`, `-0.0`, `+0.0` to `0.0`.
#[inline]
fn num_or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

/// JS `Number(v) || fallback` semantics.
#[inline]
fn num_or_default(v: f64, fallback: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        fallback
    } else {
        v
    }
}

/// JS truthiness for an `f64` (`v != 0.0 && !v.is_nan()`).
#[inline]
fn js_truthy(v: f64) -> bool {
    v != 0.0 && !v.is_nan()
}

#[inline]
fn format_js_number(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_string()
    } else if v == 0.0 {
        "0".to_string()
    } else if v == f64::INFINITY {
        "Infinity".to_string()
    } else if v == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

// ---------------------------------------------------------------------------
// 1. RaidRosterPriority kernels
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageWindow {
    pub cycle: f64,
    pub required: f64,
    pub missing: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NpcCombatRow {
    pub max_hp: f64,
    pub p_def: f64,
    pub p_atk: f64,
    pub atk_spd: f64,
    pub count: f64,
}

#[inline]
pub fn raid_prio_tank_score(armor: f64, max_hp: f64) -> f64 {
    armor * crate::js_max(1.0, num_or_zero(max_hp))
}

#[inline]
pub fn normal_attack_ms(speed: f64, is_bow: bool, reuse_delay: f64) -> f64 {
    let rate = num_or_zero(speed);
    if is_bow {
        if rate < 2.0 {
            5400.0
        } else {
            let draw_ms = (1500.0 * 345.0) / rate;
            let base_reuse = crate::js_max(0.0, num_or_zero(reuse_delay));
            let reuse_ms = (base_reuse * 345.0) / rate;
            draw_ms + reuse_ms
        }
    } else if rate < 2.0 {
        2700.0
    } else {
        470_000.0 / rate
    }
}

#[inline]
pub fn raid_prio_damage_window(
    speed: f64,
    is_bow: bool,
    reuse_delay: f64,
    stock: f64,
    per_action: f64,
) -> DamageWindow {
    let eff_reuse = num_or_default(reuse_delay, 1500.0);
    let cycle = normal_attack_ms(speed, is_bow, eff_reuse);
    let per = crate::js_max(1.0, per_action);
    let required = (720.0 * 1000.0 / cycle * per * 1.3).ceil();
    let missing = crate::js_max(0.0, required - stock);
    DamageWindow {
        cycle,
        required,
        missing,
    }
}

#[inline]
pub fn raid_prio_damage_score(
    attack: f64,
    cycle: f64,
    stock: f64,
    purchasable: f64,
    per_action: f64,
) -> f64 {
    let per = crate::js_max(1.0, per_action);
    let seconds = (stock + purchasable) * cycle / (1000.0 * per * 1.3);
    attack * 1000.0 / cycle * (0.5 + 0.5 * crate::js_min(1.0, seconds / 720.0))
}

#[inline]
pub fn raid_prio_buff_benefit(
    p_atk_mul: f64,
    p_def_mul: f64,
    max_hp_mul: f64,
    p_atk_spd_mul: f64,
    p_crit_damage_mul: f64,
    p_crit_rate_mul: f64,
    p_crit_rate_add: f64,
) -> f64 {
    let muls = [p_atk_mul, p_def_mul, max_hp_mul, p_atk_spd_mul];
    let mut benefit = 0.0;
    for &m in &muls {
        benefit += crate::js_max(0.0, num_or_default(m, 1.0) - 1.0) * 4.0;
    }
    benefit += crate::js_max(0.0, num_or_default(p_crit_damage_mul, 1.0) - 1.0);
    benefit += crate::js_max(0.0, num_or_default(p_crit_rate_mul, 1.0) - 1.0);
    benefit += crate::js_max(0.0, num_or_zero(p_crit_rate_add)) / 100.0;
    benefit
}

#[inline]
pub fn raid_prio_healer_score(efficiency: f64, max_mp: f64) -> f64 {
    efficiency * crate::js_max(0.0, num_or_zero(max_mp)) / 5000.0
}

pub fn raid_prio_target_score(boss: &NpcCombatRow, guards: &[NpcCombatRow]) -> f64 {
    let mut durability = boss.max_hp * boss.p_def;
    let mut pressure = boss.p_atk * boss.atk_spd;
    for g in guards {
        let count = num_or_zero(g.count);
        if !js_truthy(count) {
            continue;
        }
        durability += g.max_hp * g.p_def * count;
        pressure += g.p_atk * g.atk_spd * count;
    }
    durability * pressure
}

// ---------------------------------------------------------------------------
// 2. PartySpotRiskPolicy kernels
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartyRecordInputs {
    pub fights: f64,
    pub deaths: f64,
    pub step_count: f64,
    pub should_record: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartyHotInputs {
    pub fights: f64,
    pub wins: f64,
    pub deaths: f64,
    pub total_deaths: f64,
    pub total_fights: f64,
}

pub fn party_risk_roster_key(member_ids: &[f64]) -> String {
    let mut seen = HashSet::with_capacity(member_ids.len());
    let mut unique = Vec::with_capacity(member_ids.len());
    for &id in member_ids {
        let k = f64_key(id);
        if seen.insert(k) {
            unique.push(if id == 0.0 { 0.0 } else { id });
        }
    }
    unique.sort_by(|&a, &b| crate::f64_cmp_asc(a, b));
    let mut out = String::new();
    for (idx, val) in unique.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&format_js_number(*val));
    }
    out
}

#[inline]
pub fn party_risk_record_inputs(
    result_fights: f64,
    result_deaths: f64,
    party_deaths: f64,
    prev_step_count: f64,
) -> PartyRecordInputs {
    let fights = num_or_zero(result_fights);
    let deaths = crate::js_max(0.0, num_or_zero(result_deaths) - num_or_zero(party_deaths));
    let step_count = prev_step_count + 1.0;
    let should_record = js_truthy(fights) || js_truthy(deaths);
    PartyRecordInputs {
        fights,
        deaths,
        step_count,
        should_record,
    }
}

#[inline]
pub fn party_risk_hot_inputs(
    fights_raw: f64,
    wins_raw: f64,
    deaths_raw: f64,
    prev_deaths: f64,
    prev_fights: f64,
) -> Option<PartyHotInputs> {
    let fights = crate::js_max(0.0, fights_raw);
    let wins = crate::js_max(0.0, num_or_zero(wins_raw));
    let deaths = crate::js_max(0.0, num_or_zero(deaths_raw));
    if !js_truthy(fights) && !js_truthy(deaths) {
        return None;
    }
    let total_deaths = num_or_zero(prev_deaths) + deaths;
    let total_fights = num_or_zero(prev_fights) + fights;
    Some(PartyHotInputs {
        fights,
        wins,
        deaths,
        total_deaths,
        total_fights,
    })
}

// ---------------------------------------------------------------------------
// 3. RaidHealingEstimate kernels
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct HealSpellInput {
    pub self_id: String,
    pub mp: f64,
    pub is_hot: bool,
    pub is_heal_percent: bool,
    pub power: f64,
    pub max_hp: f64,
    pub has_hot: bool,
    pub hot_heal: f64,
    pub hot_count: f64,
    pub hot_interval_ms: f64,
    pub stack_family: Option<String>,
    pub effect: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HealSpellPlan {
    pub burst: f64,
    pub heal: f64,
    pub ticks: f64,
    pub interval: f64,
    pub family: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HealerSkillInput {
    pub spell: HealSpellInput,
    pub target: String,
    pub source_target: String,
    pub actor_hp_percent_at_most: Option<f64>,
    pub hit_time: f64,
    pub static_hit_time: bool,
    pub is_spell: bool,
    pub reuse_time: f64,
    pub static_reuse: bool,
    pub reuse_mul: f64,
    pub reuse_div: f64,
}

#[derive(Debug, Clone)]
pub struct HealerInput {
    pub same_char_id: bool,
    pub clan_id: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub cast_spd: f64,
    pub atk_spd: f64,
    pub skills: Vec<HealerSkillInput>,
}

#[inline]
fn non_empty_str(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|v| !v.is_empty())
}

pub fn raid_heal_spell(input: &HealSpellInput) -> Option<HealSpellPlan> {
    if !(input.mp > 0.0) {
        return None;
    }
    let burst_raw = if input.is_hot {
        0.0
    } else if input.is_heal_percent {
        input.max_hp * input.power / 100.0
    } else {
        crate::js_max(0.0, num_or_zero(input.power))
    };
    let burst = crate::js_min(input.max_hp, crate::js_max(0.0, burst_raw));
    let heal = crate::js_max(0.0, num_or_zero(input.hot_heal));
    let ticks = crate::js_max(0.0, num_or_zero(input.hot_count).floor());
    let interval = crate::js_max(1.0, num_or_default(input.hot_interval_ms, 1000.0));
    let family = if input.has_hot {
        Some(
            non_empty_str(&input.stack_family)
                .or_else(|| non_empty_str(&input.effect))
                .unwrap_or(&input.self_id)
                .to_string(),
        )
    } else {
        None
    };
    Some(HealSpellPlan {
        burst,
        heal,
        ticks,
        interval,
        family,
    })
}

#[inline]
pub fn raid_heal_efficiency(input: &HealSpellInput) -> f64 {
    match raid_heal_spell(input) {
        Some(plan) => (plan.burst + plan.heal * plan.ticks) / input.mp,
        None => 0.0,
    }
}

#[inline]
fn can_heal(
    same_char_id: bool,
    caster_clan_id: f64,
    target_clan_id: f64,
    target_kind: &str,
    source_target: &str,
) -> bool {
    if target_kind != "ally" && source_target != "clan" {
        return target_kind == "friendly" || target_kind == "party";
    }
    if same_char_id {
        return true;
    }
    let clan = num_or_zero(caster_clan_id);
    clan > 0.0 && clan == num_or_zero(target_clan_id)
}

#[inline]
fn calc_skill_hit_time(base_hit_time: f64, speed: f64, static_hit_time: bool) -> f64 {
    let base = crate::js_max(0.0, num_or_zero(base_hit_time));
    if static_hit_time {
        return base;
    }
    let hit_time = (base / speed) * 333.0;
    if base >= 500.0 {
        crate::js_max(500.0, hit_time)
    } else {
        hit_time
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum FamilyMask {
    Small(u128),
    Big(Vec<u64>),
}

impl FamilyMask {
    #[inline]
    fn empty() -> Self {
        Self::Small(0)
    }

    #[inline]
    fn single(bit: usize) -> Self {
        if bit < 128 {
            Self::Small(1_u128 << bit)
        } else {
            let word = bit / 64;
            let mut words = vec![0_u64; word + 1];
            words[word] = 1_u64 << (bit % 64);
            Self::Big(words)
        }
    }

    #[inline]
    fn intersects(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => (a & b) != 0,
            (Self::Small(a), Self::Big(b)) | (Self::Big(b), Self::Small(a)) => {
                let lo = *a as u64;
                let hi = (*a >> 64) as u64;
                (lo & b.first().copied().unwrap_or(0)) != 0
                    || (hi & b.get(1).copied().unwrap_or(0)) != 0
            }
            (Self::Big(a), Self::Big(b)) => a.iter().zip(b.iter()).any(|(&x, &y)| (x & y) != 0),
        }
    }

    #[inline]
    fn union(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => Self::Small(a | b),
            (Self::Small(a), Self::Big(b)) | (Self::Big(b), Self::Small(a)) => {
                let mut out = b.clone();
                if out.len() < 2 {
                    out.resize(2, 0);
                }
                out[0] |= *a as u64;
                out[1] |= (*a >> 64) as u64;
                Self::Big(out)
            }
            (Self::Big(a), Self::Big(b)) => {
                let len = a.len().max(b.len());
                let mut out = Vec::with_capacity(len);
                for i in 0..len {
                    out.push(a.get(i).copied().unwrap_or(0) | b.get(i).copied().unwrap_or(0));
                }
                Self::Big(out)
            }
        }
    }
}

pub fn raid_heal_capacity(
    healers: &[HealerInput],
    target_max_hp: f64,
    target_clan_id: f64,
    seconds: f64,
) -> f64 {
    if !(seconds > 0.0) || !seconds.is_finite() || !(target_max_hp > 0.0) {
        return 0.0;
    }
    let horizon = crate::js_max(0.0, seconds * 1000.0);
    let mut families: HashMap<String, usize> = HashMap::new();
    let mut states: HashMap<FamilyMask, f64> = HashMap::new();
    states.insert(FamilyMask::empty(), 0.0);

    for healer in healers {
        let mana = crate::js_max(0.0, num_or_zero(healer.mp))
            + crate::js_max(0.0, num_or_zero(healer.max_mp)) * seconds / 600.0;
        let mut best: HashMap<Option<String>, f64> = HashMap::new();
        best.insert(None, 0.0);

        for sk in &healer.skills {
            let Some(plan) = raid_heal_spell(&sk.spell) else {
                continue;
            };
            if !can_heal(
                healer.same_char_id,
                healer.clan_id,
                target_clan_id,
                &sk.target,
                &sk.source_target,
            ) {
                continue;
            }
            if let Some(hp_limit) = sk.actor_hp_percent_at_most {
                if !(healer.hp * 100.0 <= healer.max_hp * hp_limit) {
                    continue;
                }
            }
            let speed = if sk.is_spell {
                healer.cast_spd
            } else {
                healer.atk_spd
            };
            let cast_ms = crate::js_max(1.0, calc_skill_hit_time(sk.hit_time, speed, sk.static_hit_time));
            let mut reuse = crate::js_max(0.0, num_or_zero(sk.reuse_time));
            if !sk.static_reuse {
                reuse *= sk.reuse_mul;
                reuse /= sk.reuse_div;
                let spd = num_or_default(speed, 333.0);
                reuse *= 333.0 / spd;
            }
            reuse = crate::js_max(0.0, crate::js_round(reuse));
            let max_casts = if sk.actor_hp_percent_at_most.is_none() {
                f64::INFINITY
            } else {
                1.0
            };
            let affordable = crate::js_min((mana / sk.spell.mp).floor(), max_casts);
            let casts_within = |gap: f64| -> f64 {
                if horizon < cast_ms {
                    0.0
                } else {
                    crate::js_min(affordable, 1.0 + ((horizon - cast_ms) / gap).floor())
                }
            };

            if plan.burst > 0.0 {
                let healing = casts_within(crate::js_max(cast_ms, reuse)) * plan.burst;
                let entry = best.entry(plan.family.clone()).or_insert(0.0);
                let prev = if *entry == 0.0 { 0.0 } else { *entry };
                *entry = crate::js_max(prev, healing);
            }
            if !js_truthy(plan.heal) || !js_truthy(plan.ticks) {
                continue;
            }
            let duration = plan.ticks * plan.interval;
            let gap = crate::js_max(reuse, duration + cast_ms);
            let casts = casts_within(gap);
            let full = crate::js_min(
                casts,
                crate::js_max(0.0, 1.0 + ((horizon - cast_ms - duration) / gap).floor()),
            );
            let tail = if casts > full {
                crate::js_max(
                    0.0,
                    crate::js_min(
                        plan.ticks,
                        ((horizon - cast_ms - full * gap) / plan.interval).floor(),
                    ),
                )
            } else {
                0.0
            };
            let healing = casts * plan.burst + (full * plan.ticks + tail) * plan.heal;
            let entry = best.entry(plan.family).or_insert(0.0);
            let prev = if *entry == 0.0 { 0.0 } else { *entry };
            *entry = crate::js_max(prev, healing);
        }

        let mut next: HashMap<FamilyMask, f64> = HashMap::new();
        for (family, healing) in best {
            let flag = match family {
                Some(ref name) if !name.is_empty() => {
                    let next_idx = families.len();
                    let bit = *families.entry(name.clone()).or_insert(next_idx);
                    FamilyMask::single(bit)
                }
                _ => FamilyMask::empty(),
            };
            for (used, &value) in &states {
                if used.intersects(&flag) {
                    continue;
                }
                let mask = used.union(&flag);
                let cand = value + healing;
                let entry = next.entry(mask).or_insert(0.0);
                let prev = if *entry == 0.0 { 0.0 } else { *entry };
                *entry = crate::js_max(prev, cand);
            }
        }
        states = next;
    }

    states
        .into_values()
        .fold(0.0_f64, |acc, v| crate::js_max(acc, v))
}

// ---------------------------------------------------------------------------
// 4. RaidRosterCoverage kernels
// ---------------------------------------------------------------------------

pub const COVERAGE_WINDOWS: [u32; 8] = [0, 3, 7, 1, 2, 4, 5, 6];

#[inline]
fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

pub fn raid_cov_choose(n: i64, k: i64) -> u128 {
    if n < k || k < 0 {
        return 0;
    }
    let n = n as u128;
    let mut k = k as u128;
    if k > n - k {
        k = n - k;
    }
    let mut value = 1_u128;
    for i in 1..=k {
        let num = n - i + 1;
        let g = gcd_u128(value, i);
        value = (value / g).saturating_mul(num / (i / g));
    }
    value
}

pub fn raid_cov_combination(n: i64, k: i64, mut rank: u128) -> Vec<u32> {
    if k <= 0 || n < k {
        return Vec::new();
    }
    let mut result = vec![0_u32; k as usize];
    let mut upper = n - 1;
    for width in (1..=k).rev() {
        let mut low = width - 1;
        let mut high = upper;
        while low < high {
            let middle = low + (high - low + 1) / 2;
            if raid_cov_choose(middle, width) <= rank {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        result[(width - 1) as usize] = low as u32;
        rank = rank.saturating_sub(raid_cov_choose(low, width));
        upper = low - 1;
    }
    result
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageStepOut {
    pub healer_indices: Vec<u32>,
    pub damage_indices: Vec<u32>,
    pub diagonal: u128,
    pub within: u128,
    pub turn: u64,
    pub sample: u64,
}

pub fn raid_cov_step(
    mut diagonal: u128,
    mut within: u128,
    mut turn: u64,
    mut sample: u64,
    healers_len: u32,
    damage_len: u32,
) -> Option<CoverageStepOut> {
    let h = raid_cov_choose(i64::from(healers_len), 2);
    let d = raid_cov_choose(i64::from(damage_len), 6);
    if h == 0 || d == 0 {
        return None;
    }
    let old_turn = turn;
    turn = turn.wrapping_add(1);
    if old_turn % 2 == 1 {
        let cur_sample = sample;
        sample = sample.wrapping_add(1);
        let hl = u64::from(healers_len);
        let dl = u64::from(damage_len);
        let healer_indices = (0_u64..2).map(|i| ((cur_sample * 2 + i) % hl) as u32).collect();
        let damage_indices = (0_u64..6).map(|i| ((cur_sample * 6 + i) % dl) as u32).collect();
        return Some(CoverageStepOut {
            healer_indices,
            damage_indices,
            diagonal,
            within,
            turn,
            sample,
        });
    }
    if diagonal > h + d - 2 {
        diagonal = 0;
    }
    let first = if diagonal >= d { diagonal - d + 1 } else { 0 };
    let last = if diagonal < h { diagonal } else { h - 1 };
    if within < first || within > last {
        within = first;
    }
    let hr = within;
    let dr = diagonal - hr;
    within += 1;
    if within > last {
        diagonal += 1;
        within = 0;
    }
    Some(CoverageStepOut {
        healer_indices: raid_cov_combination(i64::from(healers_len), 2, hr),
        damage_indices: raid_cov_combination(i64::from(damage_len), 6, dr),
        diagonal,
        within,
        turn,
        sample,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tank_and_damage_scoring_parity() {
        assert_eq!(raid_prio_tank_score(400.0, 0.0), 400.0);
        assert_eq!(raid_prio_tank_score(400.0, f64::NAN), 400.0);
        assert_eq!(raid_prio_tank_score(400.0, 2500.0), 1_000_000.0);

        let w = raid_prio_damage_window(450.0, false, 1500.0, 100.0, 2.0);
        assert!((w.cycle - (470_000.0 / 450.0)).abs() < 1e-9);
        assert!(w.required > 0.0 && w.missing == w.required - 100.0);

        let bow = raid_prio_damage_window(345.0, true, 1500.0, 5000.0, 1.0);
        assert!((bow.cycle - 3000.0).abs() < 1e-9);

        let low = raid_prio_damage_score(500.0, 1000.0, 0.0, 0.0, 1.0);
        let high = raid_prio_damage_score(500.0, 1000.0, 1000.0, 0.0, 1.0);
        assert!(low > 0.0 && high > low);
    }

    #[test]
    fn buff_benefit_and_target_score_parity() {
        let b = raid_prio_buff_benefit(1.15, 1.0, 0.0, f64::NAN, 1.35, 1.3, 20.0);
        let expected = 0.15 * 4.0 + 0.35 + 0.30 + 0.20;
        assert!((b - expected).abs() < 1e-12);

        let boss = NpcCombatRow {
            max_hp: 10000.0,
            p_def: 500.0,
            p_atk: 300.0,
            atk_spd: 250.0,
            count: 1.0,
        };
        let guard = NpcCombatRow {
            max_hp: 2000.0,
            p_def: 200.0,
            p_atk: 100.0,
            atk_spd: 250.0,
            count: 2.0,
        };
        let s = raid_prio_target_score(&boss, &[guard]);
        let dur = 10000.0 * 500.0 + 2000.0 * 200.0 * 2.0;
        let pres = 300.0 * 250.0 + 100.0 * 250.0 * 2.0;
        assert!((s - dur * pres).abs() < 1e-6);
    }

    #[test]
    fn party_risk_roster_key_and_deltas() {
        assert_eq!(party_risk_roster_key(&[3.0, 1.0, 2.0, 1.0]), "1,2,3");
        assert_eq!(party_risk_roster_key(&[-0.0, 0.0, 5.0]), "0,5");
        assert_eq!(party_risk_roster_key(&[f64::NAN, 2.0, f64::NAN]), "2,NaN");

        let rec = party_risk_record_inputs(3.0, 27.0, 25.0, 4.0);
        assert_eq!(rec.fights, 3.0);
        assert_eq!(rec.deaths, 2.0);
        assert_eq!(rec.step_count, 5.0);
        assert!(rec.should_record);

        let no_work = party_risk_record_inputs(0.0, 10.0, 10.0, 0.0);
        assert!(!no_work.should_record);
        assert_eq!(no_work.step_count, 1.0);

        assert!(party_risk_hot_inputs(0.0, 0.0, 0.0, 1.0, 2.0).is_none());
        let hot = party_risk_hot_inputs(1.0, 1.0, 0.0, 2.0, 10.0).unwrap();
        assert_eq!(hot.total_deaths, 2.0);
        assert_eq!(hot.total_fights, 11.0);
    }

    #[test]
    fn heal_efficiency_and_capacity_parity() {
        let chant = HealSpellInput {
            self_id: "1229".to_string(),
            mp: 103.0,
            is_hot: true,
            is_heal_percent: false,
            power: 1.0,
            max_hp: 2000.0,
            has_hot: true,
            hot_heal: 23.0,
            hot_count: 15.0,
            hot_interval_ms: 1000.0,
            stack_family: Some("chant_of_life".to_string()),
            effect: None,
        };
        assert!((raid_heal_efficiency(&chant) - (345.0 / 103.0)).abs() < 1e-12);

        let percent = HealSpellInput {
            self_id: "1258".to_string(),
            mp: 50.0,
            is_hot: false,
            is_heal_percent: true,
            power: 20.0,
            max_hp: 2000.0,
            has_hot: false,
            hot_heal: 0.0,
            hot_count: 0.0,
            hot_interval_ms: 1000.0,
            stack_family: None,
            effect: None,
        };
        assert!((raid_heal_efficiency(&percent) - 8.0).abs() < 1e-12);

        let healer = |mp: f64, clan_id: f64, spell: HealSpellInput, target: &str| HealerInput {
            same_char_id: false,
            clan_id,
            mp,
            max_mp: 0.0,
            hp: 1000.0,
            max_hp: 1000.0,
            cast_spd: 333.0,
            atk_spd: 300.0,
            skills: vec![HealerSkillInput {
                spell,
                target: target.to_string(),
                source_target: target.to_string(),
                actor_hp_percent_at_most: None,
                hit_time: 1500.0,
                static_hit_time: false,
                is_spell: true,
                reuse_time: 1000.0,
                static_reuse: false,
                reuse_mul: 1.0,
                reuse_div: 1.0,
            }],
        };

        assert_eq!(
            raid_heal_capacity(&[healer(103.0, 7.0, chant.clone(), "party")], 2000.0, 7.0, 60.0),
            345.0
        );
        assert_eq!(
            raid_heal_capacity(&[healer(0.0, 7.0, chant.clone(), "party")], 2000.0, 7.0, 60.0),
            0.0
        );
        // Foreign clan ally heal rejected
        assert_eq!(
            raid_heal_capacity(&[healer(200.0, 8.0, chant.clone(), "ally")], 2000.0, 7.0, 60.0),
            0.0
        );
        // Same HoT family across two wealthy healers collapses to the stronger single family
        let wealthy_a = healer(1_000_000.0, 7.0, chant.clone(), "party");
        let mut heart = chant.clone();
        heart.hot_heal = 31.0;
        let wealthy_b = healer(1_000_000.0, 7.0, heart, "party");
        let cap_both = raid_heal_capacity(&[wealthy_a, wealthy_b.clone()], 2000.0, 7.0, 60.0);
        let cap_b = raid_heal_capacity(&[wealthy_b], 2000.0, 7.0, 60.0);
        assert_eq!(cap_both, cap_b);
    }

    #[test]
    fn coverage_choose_combination_and_diagonal_step() {
        for n in 1..=10_i64 {
            for k in 1..=n.min(6) {
                let count = raid_cov_choose(n, k);
                let mut seen = HashSet::new();
                for rank in 0..count {
                    let c = raid_cov_combination(n, k, rank);
                    assert_eq!(c.len(), k as usize);
                    assert!(c.windows(2).all(|w| w[0] < w[1]));
                    assert!(c.iter().all(|&x| (x as i64) < n));
                    seen.insert(c);
                }
                assert_eq!(seen.len() as u128, count);
            }
        }
        // Full-world DD count exceeds Number.MAX_SAFE_INTEGER
        assert!(raid_cov_choose(1781, 6) > 9_007_199_254_740_991_u128);

        // Diagonal + exploratory alternation covers all 42 combos
        let mut combos = HashSet::new();
        let (mut diag, mut within, mut turn, mut sample) = (0_u128, 0_u128, 0_u64, 1_u64);
        for _ in 0..(2 * 6 * 7) {
            let out = raid_cov_step(diag, within, turn, sample, 4, 7).unwrap();
            diag = out.diagonal;
            within = out.within;
            turn = out.turn;
            sample = out.sample;
            let mut key = out.healer_indices;
            key.extend(out.damage_indices.into_iter().map(|d| d + 100));
            key.sort_unstable();
            combos.insert(key);
        }
        assert_eq!(combos.len(), 42);
    }
}
