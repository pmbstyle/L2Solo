#![forbid(unsafe_code)]
//! Data-owning pure safe Rust C4 combat & target matchup engine for L2Solo.
//!
//! Mirrors `BotTargetMatchup.js`, `ColdMobAction.js`, `HitRules.js`, `Formulas.js`,
//! `BotPullEstimate.js`, `BotEncounterReadiness.js`, `PetHealRule.js`, and `PetTankRule.js`
//! with zero `napi-rs` coupling so this exact crate works both inside Node.js (`l2-napi`)
//! and in a future standalone Rust GameServer binary.
//!
//! Static C4 NPC templates (stats + vulnerabilities + combat damage skills) are registered
//! once per worker into `NpcCatalog`, and immutable bot `profiles` arrays are compiled once
//! into `CompiledProfileSet` (with an internal verdict cache keyed by `(solo_safety,
//! max_target_level, self_id, pull_size)`), eliminating per-mob JS object allocations.

use l2_combat_verified::{clamp_hit_chance_permille, whole_pull};
use std::collections::HashMap;

pub const MIN_EFFICIENCY: f64 = 0.15;
pub const SOLO_GATE_MARGIN: f64 = 1.0;
pub const FIGHT_MARGIN_SECONDS: f64 = 60.0;
pub const SPARE_SECONDS: f64 = 3.0;

pub const NUM_VULNS: usize = 9;
pub const NUM_BONUSES: usize = 8; // [0]=pAtkUndeadMul, [1..=7]=race bonuses
pub const MAX_PROFILES_PER_SET: usize = 64;
pub const MAX_SKILLS_PER_PROFILE: usize = 256;
pub const MAX_SKILLS_PER_NPC: usize = 128;

#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    // Exact JS `Math.round(x)`: ties round toward +Infinity.
    let f = (x + 0.5).floor();
    if f == 0.0 && x < 0.0 {
        -0.0
    } else {
        f
    }
}

#[inline]
fn positive(v: f64) -> f64 {
    if v.is_finite() {
        v.max(1.0)
    } else {
        1.0
    }
}

/// Exact `Formulas.calcBaseMod.DEX(dex)` (`Formulas.js:39`).
#[inline]
pub fn calc_dex_mod(dex: f64) -> f64 {
    let clamped = if dex.is_finite() {
        js_round(dex).clamp(0.0, 99.0) as usize
    } else {
        0
    };
    let mut base = 1.01_f64;
    let mut i = 21usize;
    while i < clamped {
        base += base * 0.009553766764;
        i += 1;
    }
    base
}

/// Exact `ColdCombatProfile.expectedHitChance(accuracy, evasion)` (`Formulas.hitChance`).
#[inline]
pub fn expected_hit_chance(accuracy: f64, evasion: f64) -> f64 {
    if !accuracy.is_finite() || !evasion.is_finite() {
        return 1.0;
    }
    let chance = (80.0 + 2.0 * (accuracy - evasion)) * 10.0;
    if chance >= 0.0 && chance <= (u64::MAX as f64) && chance.fract() == 0.0 {
        return (clamp_hit_chance_permille(chance as u64) as f64) / 1000.0;
    }
    js_max(200.0, js_min(980.0, chance)) / 1000.0
}

/// Exact `Formulas.calcMagicSuccessRate` (`Formulas.js:386-395`), returning percent in `[1, 99]`.
#[inline]
pub fn calc_magic_success_rate(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
) -> f64 {
    let atk_lv = if attacker_level.is_finite() && attacker_level != 0.0 {
        attacker_level
    } else {
        1.0
    };
    let tgt_lv = if target_level.is_finite() && target_level != 0.0 {
        target_level
    } else {
        1.0
    };
    let eff_magic_lv = if magic_level.is_finite() && magic_level > 0.0 {
        magic_level
    } else {
        atk_lv
    };
    let ld = if level_depend.is_finite() {
        level_depend
    } else {
        0.0
    };
    let diff = tgt_lv - (eff_magic_lv + ld);
    let mut fail_rate = 100.0_f64;
    if diff > 0.0 {
        fail_rate = 1.3_f64.powf(diff) * 100.0;
    }
    fail_rate = fail_rate.min(9900.0);
    (100.0 - (fail_rate / 100.0)).min(99.0).max(1.0)
}

#[derive(Debug, Clone, Copy)]
pub struct CombatView {
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub m_atk: f64,
    pub crit_rate: f64,
    pub crit_damage_mul: f64,
    pub crit_damage_add: f64,
    pub m_crit_rate: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub shield_p_def: f64,
    pub shield_rate: f64,
    pub dex: f64,
}

#[inline]
fn shield_succeed_chance(defender: &CombatView, bow: bool) -> f64 {
    if !(defender.shield_rate > 0.0) {
        return 0.0;
    }
    let mut rate = defender.shield_rate * calc_dex_mod(defender.dex);
    if bow {
        rate *= 1.3;
    }
    if !(rate > 0.0) {
        return 0.0;
    }
    (rate / 100.0).min(1.0)
}

#[inline]
fn calc_melee_mean(
    p_atk: f64,
    p_atk_rnd: f64,
    p_def: f64,
    critical: bool,
    soulshot: bool,
    skill_power: f64,
    crit_mul: f64,
    crit_add: f64,
) -> f64 {
    let variation = (0.5 * (2.0 * p_atk_rnd + 1.0)).floor() - p_atk_rnd;
    let rnd_mul = 1.0 + variation / 100.0;
    let mut dmg = p_atk * (if soulshot { 2.0 } else { 1.0 }) + skill_power;
    if critical {
        let mul = if crit_mul != 0.0 && crit_mul.is_finite() {
            crit_mul.max(0.0)
        } else {
            1.0
        };
        dmg = 2.0 * mul * (70.0 * dmg / p_def) + (crit_add * 70.0) / p_def;
    } else {
        dmg = 70.0 * dmg / p_def;
    }
    dmg * rnd_mul
}

#[inline]
fn calc_blow_mean(
    p_atk: f64,
    p_atk_rnd: f64,
    p_def: f64,
    power: f64,
    soulshot: bool,
    crit_mul: f64,
    crit_add: f64,
) -> f64 {
    let mul = if crit_mul != 0.0 && crit_mul.is_finite() {
        crit_mul.max(0.0)
    } else {
        1.0
    };
    let base = p_atk * (if soulshot { 2.0 } else { 1.0 }) + power;
    let dmg = mul * base + crit_add * 6.5;
    (70.0 * dmg / p_def.max(1.0)) + p_atk_rnd.max(0.0) * 0.5
}

#[inline]
fn calc_magic_mean(
    m_atk: f64,
    power: f64,
    m_def: f64,
    spiritshot: bool,
    blessed_spiritshot: bool,
    magic_critical: bool,
) -> f64 {
    let mut boosted = if m_atk.is_finite() { m_atk } else { 0.0 };
    if blessed_spiritshot {
        boosted *= 4.0;
    } else if spiritshot {
        boosted *= 2.0;
    }
    let root = if boosted > 0.0 { boosted.sqrt() } else { 0.0 };
    let mut dmg = (91.0 * root * power) / m_def;
    if magic_critical {
        dmg *= 4.0;
    }
    dmg
}

#[inline]
fn expected_melee(
    attacker: &CombatView,
    defender: &CombatView,
    soulshot: bool,
    bow: bool,
    modifier: f64,
    hit_chance: f64,
) -> f64 {
    let critical = (attacker.crit_rate.max(0.0) / 1000.0).min(1.0);
    let succeed = shield_succeed_chance(defender, bow);
    let hit_at = |p_def: f64| -> f64 {
        let non_crit = calc_melee_mean(
            attacker.p_atk,
            attacker.p_atk_rnd,
            p_def,
            false,
            soulshot,
            0.0,
            attacker.crit_damage_mul,
            attacker.crit_damage_add,
        );
        let crit = calc_melee_mean(
            attacker.p_atk,
            attacker.p_atk_rnd,
            p_def,
            true,
            soulshot,
            0.0,
            attacker.crit_damage_mul,
            attacker.crit_damage_add,
        );
        (1.0 - critical) * non_crit + critical * crit
    };
    let damage = if succeed > 0.0 {
        succeed * hit_at(defender.p_def + defender.shield_p_def)
            + (1.0 - succeed) * hit_at(defender.p_def)
    } else {
        hit_at(defender.p_def)
    };
    damage * modifier * hit_chance
}

#[inline]
fn expected_melee_fixed_crit(
    attacker: &CombatView,
    crit_rate: f64,
    defender: &CombatView,
    bow: bool,
    modifier: f64,
) -> f64 {
    let critical = (crit_rate.max(0.0) / 1000.0).min(1.0);
    let succeed = shield_succeed_chance(defender, bow);
    let hit_at = |p_def: f64| -> f64 {
        if critical == 0.0 {
            calc_melee_mean(
                attacker.p_atk,
                attacker.p_atk_rnd,
                p_def,
                false,
                false,
                0.0,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
            )
        } else if critical == 1.0 {
            calc_melee_mean(
                attacker.p_atk,
                attacker.p_atk_rnd,
                p_def,
                true,
                false,
                0.0,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
            )
        } else {
            let nc = calc_melee_mean(
                attacker.p_atk,
                attacker.p_atk_rnd,
                p_def,
                false,
                false,
                0.0,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
            );
            let cr = calc_melee_mean(
                attacker.p_atk,
                attacker.p_atk_rnd,
                p_def,
                true,
                false,
                0.0,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
            );
            (1.0 - critical) * nc + critical * cr
        }
    };
    let damage = if succeed > 0.0 {
        succeed * hit_at(defender.p_def + defender.shield_p_def)
            + (1.0 - succeed) * hit_at(defender.p_def)
    } else {
        hit_at(defender.p_def)
    };
    damage * modifier
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn expected_physical_skill(
    attacker: &CombatView,
    defender: &CombatView,
    power: f64,
    blow: bool,
    bow: bool,
    soulshot: bool,
    skill_crit_rate: f64,
    land_chance: f64,
    modifier: f64,
) -> f64 {
    let critical = (skill_crit_rate.max(0.0) / 1000.0).min(1.0);
    let succeed = shield_succeed_chance(defender, bow);
    let hit_at = |p_def: f64| -> f64 {
        let raw = if blow {
            calc_blow_mean(
                attacker.p_atk,
                attacker.p_atk_rnd,
                p_def,
                power,
                soulshot,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
            )
        } else {
            calc_melee_mean(
                attacker.p_atk,
                attacker.p_atk_rnd,
                p_def,
                false,
                soulshot,
                power,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
            )
        };
        raw * (1.0 + critical)
    };
    let damage = if succeed > 0.0 {
        succeed * hit_at(defender.p_def + defender.shield_p_def)
            + (1.0 - succeed) * hit_at(defender.p_def)
    } else {
        hit_at(defender.p_def)
    };
    damage * modifier * land_chance
}

#[inline]
fn expected_magic_skill(
    attacker: &CombatView,
    defender: &CombatView,
    power: f64,
    spiritshot: bool,
    blessed_spiritshot: bool,
    modifier: f64,
) -> f64 {
    let critical = (attacker.m_crit_rate.max(0.0) / 1000.0).min(1.0);
    let nc = calc_magic_mean(
        attacker.m_atk,
        power,
        defender.m_def,
        spiritshot,
        blessed_spiritshot,
        false,
    );
    let cr = calc_magic_mean(
        attacker.m_atk,
        power,
        defender.m_def,
        spiritshot,
        blessed_spiritshot,
        true,
    );
    ((1.0 - critical) * nc + critical * cr) * modifier
}

/// Exact `HitRules.meleeReflection(damage, percent, maxHp, bow).damage` (`HitRules.js:271-275`).
#[inline]
fn melee_reflection_damage(damage: f64, percent: f64, bow: bool) -> f64 {
    if bow || !(percent > 0.0) || !(damage > 0.0) {
        return damage;
    }
    let redirected = damage.min((damage * percent / 100.0).floor());
    damage - redirected
}

/// Exact `BotPullEstimate.packFactor(k, areaShare)` (`BotPullEstimate.js:146-149`).
#[inline]
pub fn pack_factor(k: f64, area_share: f64) -> f64 {
    let share = if area_share.is_finite() {
        area_share.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (k + 1.0) / 2.0 * (1.0 - share) + k * share
}

/// Exact `PetHealRule.healedLifetime(hp, incoming, sustain, ownerMp)` (`PetHealRule.js:83-90`).
#[inline]
fn healed_lifetime(
    hp: f64,
    incoming: f64,
    sustain: Option<&PetSustain>,
    owner_mp: f64,
) -> f64 {
    if !(incoming > 0.0) {
        return f64::INFINITY;
    }
    let Some(s) = sustain else {
        return hp / incoming;
    };
    let rate = s.amount / (js_max(s.reuse_ms, s.cast_ms) / 1000.0);
    let paid = if s.mp > 0.0 {
        (js_max(0.0, owner_mp) / s.mp).floor()
    } else {
        f64::INFINITY
    };
    let by_rate = if rate < incoming {
        hp / (incoming - rate)
    } else {
        f64::INFINITY
    };
    js_min(by_rate, (hp + paid * s.amount) / incoming)
}

/// Exact `PetTankRule.ownerCap(petDamage, ownerHit)` (`PetTankRule.js:41-43`).
#[inline]
fn owner_cap(pet_damage: f64, owner_hit: f64) -> f64 {
    if owner_hit > 0.0 {
        (pet_damage / owner_hit).floor() * owner_hit
    } else {
        pet_damage
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MobDamageSkill {
    pub spell: bool,
    pub blow: bool,
    pub rolls_magic_level: bool,
    pub vuln_idx: u8, // 0=none, 1..=9 index into defender_vuln
    pub power: f64,
    pub cast_ms: f64,
    pub reuse_ms: f64,
    pub chance_pct: f64,
    pub magic_level: f64,
    pub level_depend: f64,
}

#[derive(Debug, Clone)]
pub struct NpcRecord {
    pub huntable: bool,
    pub level: f64,
    pub max_hp: f64,
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub base_p_def: f64,
    pub m_def: f64,
    pub base_m_def: f64,
    pub eff_base_p_def: f64,
    pub eff_base_m_def: f64,
    pub p_def_ratio: f64,
    pub m_def_ratio: f64,
    pub accur: f64,
    pub evasion: f64,
    pub crit_rate: f64,
    pub m_crit_rate: f64,
    pub dex: f64,
    pub shield_p_def: f64,
    pub shield_rate: f64,
    pub atk_radius: f64,
    pub run_spd: f64,
    pub melee_ms: f64,
    pub melee_only: bool,
    pub is_bow: bool,
    pub undead: bool,
    pub race_idx: u8,
    pub mob_weapon_vuln_idx: u8,
    pub vuln: [f64; NUM_VULNS],
    pub max_vuln: f64,
    pub skills: Vec<MobDamageSkill>,
}

impl NpcRecord {
    pub fn unhuntable() -> Self {
        Self {
            huntable: false,
            level: 1.0,
            max_hp: 0.0,
            p_atk: 0.0,
            m_atk: 0.0,
            p_def: 1.0,
            base_p_def: 1.0,
            m_def: 1.0,
            base_m_def: 1.0,
            eff_base_p_def: 1.0,
            eff_base_m_def: 1.0,
            p_def_ratio: 1.0,
            m_def_ratio: 1.0,
            accur: f64::NAN,
            evasion: f64::NAN,
            crit_rate: 0.0,
            m_crit_rate: 0.0,
            dex: 0.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            atk_radius: 0.0,
            run_spd: 0.0,
            melee_ms: 1000.0,
            melee_only: true,
            is_bow: false,
            undead: false,
            race_idx: 0,
            mob_weapon_vuln_idx: 0,
            vuln: [1.0; NUM_VULNS],
            max_vuln: 1.0,
            skills: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PetSustain {
    pub amount: f64,
    pub mp: f64,
    pub cast_ms: f64,
    pub reuse_ms: f64,
    pub owner_mp: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct BotAttackSkill {
    pub magic: bool,
    pub blow: bool,
    pub area: bool,
    pub undead_only: bool,
    pub soulshot: bool,
    pub spiritshot: bool,
    pub blessed_spiritshot: bool,
    pub rolls_magic_level: bool,
    pub vuln_idx: u8, // 0=none, 1..=9
    pub power: f64,
    pub skill_crit_rate: f64,
    pub blow_land_chance: f64, // 0..1
    pub magic_level: f64,
    pub level_depend: f64,
    pub delay_ms: f64,
    pub reuse_sec: f64, // max(0.25, reuse/1000)
    pub mp_casts: f64,  // mp > 0 ? floor(spendableMp / mp) : Infinity
    pub solo_score: f64, // NaN if none
}

#[derive(Debug, Clone)]
pub struct AttackerProfile {
    pub level: f64,
    pub max_hp: f64,
    pub whole_bar_max_hp: f64,
    pub hp_effective: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub accur: f64,
    pub evasion: f64,
    pub attacker: CombatView,
    pub defender: CombatView,
    pub normal_swing_ms: f64,
    pub normal_soulshot: bool,
    pub is_bow: bool,
    pub is_mage: bool,
    pub servitor: bool,
    pub solo_damage_receiver: bool,
    pub survival_known: bool,
    pub sits_for_mana_normal_only: bool,
    pub has_solo_attack_scores: bool,
    pub in_whole_bar: bool,
    pub weapon_vuln_idx: u8,
    pub attack_reach: f64,
    pub summon_cast_sec: f64,
    pub reflect_dam: f64,
    pub pet_sustain: Option<PetSustain>,
    pub attacker_bonus: [f64; NUM_BONUSES],
    pub defender_vuln: [f64; NUM_VULNS],
    pub skills: Vec<BotAttackSkill>,
}

#[derive(Debug, Clone, Copy)]
struct AttackChannel {
    weight: f64,
    hit: f64,
    struck: f64,
    modifier: f64,
    survival_weight: f64,
    damage_budget: f64,
    solo_score: f64,
    magic: bool,
    normal: bool,
    area: bool,
}

#[derive(Debug, Clone, Copy)]
struct DamageCurve {
    rate: f64,
    budget: f64,
    until: f64,
    hold: f64,
    hold_from: f64,
}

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
fn dealt_by(c: &DamageCurve, t: f64) -> f64 {
    let held = if c.hold.is_infinite() {
        f64::INFINITY
    } else {
        let ratio = if c.hold_from > 0.0 {
            js_min(t, c.hold_from) / c.hold_from
        } else {
            1.0
        };
        let tail = if t > c.hold_from { t - c.hold_from } else { 0.0 };
        c.hold * ratio + c.rate * tail
    };
    js_min(js_min(c.rate * js_min(t, c.until), c.budget), held)
}

#[inline]
fn side_dealt_by(curves: &[Vec<DamageCurve>], t: f64) -> f64 {
    let mut sum = 0.0;
    for own in curves {
        let mut best = 0.0_f64;
        for c in own {
            let d = dealt_by(c, t);
            if d > best {
                best = d;
            }
        }
        sum += best;
    }
    sum
}

#[inline]
fn deal_seconds(curves: &[Vec<DamageCurve>], hp: f64, limit: f64) -> f64 {
    if !(limit > 0.0) || side_dealt_by(curves, limit) < hp {
        return limit;
    }
    let mut low = 0.0_f64;
    let mut high = limit;
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        if side_dealt_by(curves, mid) >= hp {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

#[derive(Debug, Clone, Copy)]
struct UpperBoundEnvelope {
    continuous: f64,
    physical_rate: f64,
    physical_budget: f64,
    magic_rate: f64,
    magic_budget: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct NpcVerdictOut {
    pub known: bool,
    pub efficiency: f64,
    pub can_hunt: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct SpotMatchupOut {
    pub efficiency: f64,
    pub safe_fraction: f64,
    pub eligible: bool,
    pub penalty: f64,
}

/// Static NPC registry shared per worker thread.
#[derive(Default)]
pub struct NpcCatalog {
    npcs: HashMap<u32, NpcRecord>,
}

impl NpcCatalog {
    pub fn new() -> Self {
        Self {
            npcs: HashMap::with_capacity(2048),
        }
    }

    pub fn register(&mut self, self_id: u32, record: NpcRecord) {
        self.npcs.insert(self_id, record);
    }

    #[inline]
    pub fn get(&self, self_id: u32) -> Option<&NpcRecord> {
        self.npcs.get(&self_id)
    }

    pub fn len(&self) -> usize {
        self.npcs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.npcs.is_empty()
    }
}

/// Static packed spot entry descriptor owned per worker thread so hot `spotMatchup`
/// and `soloSpotUpperBound` calls pass a single `u32` handle instead of re-packing
/// `spot.npcEntries` TypedArrays across FFI on every call.
#[derive(Debug, Clone)]
pub struct SpotRecord {
    pub entry_self_ids: Vec<u32>,
    pub entry_weights: Vec<f64>,
    pub entry_pull_starts: Vec<u32>,
    pub entry_pull_lens: Vec<u32>,
    pub pull_sizes: Vec<u32>,
    pub pull_parts: Vec<f64>,
}

/// Per-worker catalog of packed spot descriptors, bounded by active spot catalog size.
#[derive(Default)]
pub struct SpotCatalog {
    spots: Vec<Option<SpotRecord>>,
}

impl SpotCatalog {
    pub fn new() -> Self {
        Self {
            spots: Vec::with_capacity(1024),
        }
    }

    pub fn set(&mut self, handle: u32, record: SpotRecord) -> Result<(), &'static str> {
        let idx = handle as usize;
        if idx >= 65536 {
            return Err("spot handle exceeds 65535");
        }
        let n_entries = record.entry_self_ids.len();
        if record.entry_weights.len() != n_entries
            || record.entry_pull_starts.len() != n_entries
            || record.entry_pull_lens.len() != n_entries
        {
            return Err("spot record entry slice lengths mismatch");
        }
        let n_pulls = record.pull_sizes.len();
        if record.pull_parts.len() != n_pulls {
            return Err("spot record pull slice lengths mismatch");
        }
        for e in 0..n_entries {
            let start = record.entry_pull_starts[e] as usize;
            let len = record.entry_pull_lens[e] as usize;
            if start.checked_add(len).is_none_or(|end| end > n_pulls) {
                return Err("spot record entry pull range out of bounds");
            }
        }
        if idx >= self.spots.len() {
            self.spots.resize(idx + 1, None);
        }
        self.spots[idx] = Some(record);
        Ok(())
    }

    #[inline]
    pub fn get(&self, handle: u32) -> Option<&SpotRecord> {
        self.spots.get(handle as usize).and_then(|s| s.as_ref())
    }

    pub fn clear(&mut self) {
        self.spots.clear();
    }

    pub fn len(&self) -> usize {
        self.spots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spots.is_empty()
    }
}

/// Compiled bot profile set with an internal verdict cache matching `BotTargetMatchup.npcVerdicts`.
pub struct CompiledProfileSet {
    pub profiles: Vec<AttackerProfile>,
    pub owners_count: usize,
    pub pair: Option<(usize, usize)>, // (owner_idx, pet_idx)
    pub first_receiver_idx: Option<usize>,
    pub cast_seconds: f64,
    pub cast_seconds_whole_bar: f64,
    pub receivers_survival_valid: bool,
    pub single_owner_whole_bar_nonpos: bool,
    upper_bounds_valid: bool,
    upper_bounds: Vec<UpperBoundEnvelope>,
    // Cache key: ((solo_safety as u64) << 63) | ((max_target_level as u64 & 0xFFFF) << 47) | ((pull_size & 0x7FFF) << 32) | (self_id as u64)
    verdict_cache: HashMap<u64, Option<(f64, bool)>>,
    upper_bound_cache: HashMap<u32, Option<bool>>,
}

impl CompiledProfileSet {
    pub fn new(
        profiles: Vec<AttackerProfile>,
        pair: Option<(usize, usize)>,
    ) -> Result<Self, &'static str> {
        if profiles.len() > MAX_PROFILES_PER_SET {
            return Err("profiles exceed MAX_PROFILES_PER_SET");
        }
        if let Some((owner_idx, pet_idx)) = pair {
            if owner_idx >= profiles.len() || pet_idx >= profiles.len() || owner_idx == pet_idx {
                return Err("invalid solo pair indices");
            }
        }
        let mut owners_count = 0usize;
        let mut first_receiver_idx = None;
        let mut cast_seconds = 0.0_f64;
        let mut cast_seconds_whole_bar = 0.0_f64;
        let mut receivers_survival_valid = true;
        let mut single_owner_whole_bar_nonpos = false;
        let mut upper_bounds_valid = true;

        for (i, p) in profiles.iter().enumerate() {
            if !p.servitor {
                owners_count += 1;
                if p.solo_damage_receiver {
                    if first_receiver_idx.is_none() {
                        first_receiver_idx = Some(i);
                    }
                    if !p.survival_known || !(p.max_hp > 0.0) || !(p.p_def > 0.0) {
                        receivers_survival_valid = false;
                    }
                    if !p.survival_known
                        || !p.max_hp.is_finite()
                        || !(p.max_hp > 0.0)
                        || !p.p_def.is_finite()
                        || !(p.p_def > 0.0)
                    {
                        upper_bounds_valid = false;
                    }
                }
            }
            if p.summon_cast_sec > cast_seconds {
                cast_seconds = p.summon_cast_sec;
            }
            if p.in_whole_bar && p.summon_cast_sec > cast_seconds_whole_bar {
                cast_seconds_whole_bar = p.summon_cast_sec;
            }
        }
        if first_receiver_idx.is_none() {
            receivers_survival_valid = false;
            upper_bounds_valid = false;
        }
        if owners_count == 1 {
            for p in &profiles {
                if !p.servitor && p.solo_damage_receiver && p.whole_bar_max_hp <= 0.0 {
                    single_owner_whole_bar_nonpos = true;
                }
            }
        }

        // Precompute `soloSpotUpperBound` neutral attack envelopes once per profile set.
        let mut upper_bounds = Vec::new();
        if upper_bounds_valid {
            let neutral = NpcRecord {
                huntable: true,
                level: 1.0,
                max_hp: 1.0,
                p_atk: 1.0,
                m_atk: 1.0,
                p_def: 1.0,
                base_p_def: 1.0,
                m_def: 1.0,
                base_m_def: 1.0,
                eff_base_p_def: 1.0,
                eff_base_m_def: 1.0,
                p_def_ratio: 1.0,
                m_def_ratio: 1.0,
                accur: f64::NAN,
                evasion: f64::NAN,
                crit_rate: 0.0,
                m_crit_rate: 0.0,
                dex: 0.0,
                shield_p_def: 0.0,
                shield_rate: 0.0,
                atk_radius: 0.0,
                run_spd: 0.0,
                melee_ms: 1000.0,
                melee_only: true,
                is_bow: false,
                undead: true,
                race_idx: 0,
                mob_weapon_vuln_idx: 0,
                vuln: [1.0; NUM_VULNS],
                max_vuln: 1.0,
                skills: Vec::new(),
            };
            upper_bounds.reserve(profiles.len());
            let mut ch_buf = Vec::with_capacity(16);
            for p in &profiles {
                ch_buf.clear();
                compute_channels(p, &neutral, 1.0, &mut ch_buf);
                let mut env = UpperBoundEnvelope {
                    continuous: 0.0,
                    physical_rate: 0.0,
                    physical_budget: 0.0,
                    magic_rate: 0.0,
                    magic_budget: 0.0,
                };
                for a in &ch_buf {
                    let rate = a.survival_weight;
                    let budget = a.damage_budget;
                    if !a.magic && budget.is_infinite() {
                        env.continuous = js_max(env.continuous, rate);
                    } else if a.magic {
                        env.magic_rate = js_max(env.magic_rate, rate);
                        env.magic_budget = js_max(env.magic_budget, budget);
                    } else {
                        env.physical_rate = js_max(env.physical_rate, rate);
                        env.physical_budget = js_max(env.physical_budget, budget);
                    }
                }
                upper_bounds.push(env);
            }
        }

        Ok(Self {
            profiles,
            owners_count,
            pair,
            first_receiver_idx,
            cast_seconds,
            cast_seconds_whole_bar,
            receivers_survival_valid,
            single_owner_whole_bar_nonpos,
            upper_bounds_valid,
            upper_bounds,
            verdict_cache: HashMap::with_capacity(64),
            upper_bound_cache: HashMap::with_capacity(64),
        })
    }

    #[inline]
    fn cache_key(solo_safety: bool, max_target_level: u32, self_id: u32, size: u64) -> Option<u64> {
        if max_target_level > 0xFFFF || size > 0x7FFF {
            return None;
        }
        Some(
            ((solo_safety as u64) << 63)
                | ((max_target_level as u64) << 47)
                | (size << 32)
                | (self_id as u64),
        )
    }

    /// Exact `BotTargetMatchup.npcVerdict` (`BotTargetMatchup.js:813-836`).
    pub fn npc_verdict(
        &mut self,
        catalog: &NpcCatalog,
        self_id: u32,
        pull: u64,
        solo_safety: bool,
        max_target_level: u32,
    ) -> NpcVerdictOut {
        let size = whole_pull(pull);
        let ck = Self::cache_key(solo_safety, max_target_level, self_id, size);
        if let Some(k) = ck {
            if let Some(hit) = self.verdict_cache.get(&k) {
                return match *hit {
                    Some((efficiency, can_hunt)) => NpcVerdictOut {
                        known: true,
                        efficiency,
                        can_hunt,
                    },
                    None => NpcVerdictOut {
                        known: false,
                        efficiency: 0.0,
                        can_hunt: false,
                    },
                };
            }
        }

        let Some(npc) = catalog.get(self_id) else {
            return NpcVerdictOut {
                known: false,
                efficiency: 0.0,
                can_hunt: false,
            };
        };
        if !npc.huntable {
            if let Some(k) = ck {
                self.verdict_cache.insert(k, None);
            }
            return NpcVerdictOut {
                known: false,
                efficiency: 0.0,
                can_hunt: false,
            };
        }

        let size_f = size as f64;
        // 1. Compute attack channels once per profile (shared by `evaluate` and `soloSurvival`).
        let mut all_channels: Vec<Vec<AttackChannel>> = Vec::with_capacity(self.profiles.len());
        let mut neutral_sum = 0.0_f64;
        let mut effective_sum = 0.0_f64;
        for p in &self.profiles {
            let mut list = Vec::with_capacity(p.skills.len() + 1);
            compute_channels(p, npc, size_f, &mut list);
            if !list.is_empty() {
                let mut max_n = list[0].weight;
                let mut max_e = list[0].weight * list[0].modifier;
                for a in &list[1..] {
                    max_n = js_max(max_n, a.weight);
                    max_e = js_max(max_e, a.weight * a.modifier);
                }
                neutral_sum += max_n;
                effective_sum += max_e;
            }
            all_channels.push(list);
        }
        let efficiency = if neutral_sum > 0.0 {
            effective_sum / neutral_sum
        } else {
            1.0
        };
        let match_eligible = efficiency > MIN_EFFICIENCY;

        let within_recovery = max_target_level == 0
            || (max_target_level != u32::MAX && npc.level <= (max_target_level as f64));
        let can_hunt = if !solo_safety {
            match_eligible && within_recovery
        } else if !within_recovery {
            false
        } else {
            self.eval_solo_can_hunt(npc, size_f, &all_channels, match_eligible)
        };

        if let Some(k) = ck {
            self.verdict_cache.insert(k, Some((efficiency, can_hunt)));
        }
        NpcVerdictOut {
            known: true,
            efficiency,
            can_hunt,
        }
    }

    fn eval_solo_can_hunt(
        &self,
        npc: &NpcRecord,
        size_f: f64,
        all_channels: &[Vec<AttackChannel>],
        match_eligible: bool,
    ) -> bool {
        let single_owner = self.owners_count == 1;
        if single_owner && self.single_owner_whole_bar_nonpos {
            return false;
        }
        // Check survival preconditions (`soloSurvival` lines 512-514).
        let target_max_hp = if size_f > 1.0 {
            npc.max_hp * size_f
        } else {
            npc.max_hp
        };
        let init_pack = if size_f > 1.0 {
            pack_factor(size_f, 0.0)
        } else {
            1.0
        };
        let init_p_atk = if size_f > 1.0 {
            npc.p_atk * init_pack
        } else {
            npc.p_atk
        };
        let receivers_ok = if single_owner {
            // `atWholeBar` replaced owner's maxHp with whole_bar_max_hp (> 0 since we checked above).
            self.first_receiver_idx.is_some()
                && self.profiles.iter().all(|p| {
                    p.servitor
                        || !p.solo_damage_receiver
                        || (p.survival_known && p.whole_bar_max_hp > 0.0 && p.p_def > 0.0)
                })
        } else {
            self.receivers_survival_valid
        };
        if !receivers_ok || !(target_max_hp > 0.0) || !(init_p_atk > 0.0) {
            // `survivalRatio === null` -> falls back to `evaluate` (`match_eligible`).
            return match_eligible;
        }

        let opening_sec = if let Some(rec_idx) = self.first_receiver_idx {
            opening_ms(&self.profiles[rec_idx], npc) / 1000.0
        } else {
            0.0
        };

        // Filter each profile's channels via `soloChannels` (`BotTargetMatchup.js:593-616`).
        let mut solo_lists: Vec<Vec<AttackChannel>> = Vec::with_capacity(self.profiles.len());
        for (i, p) in self.profiles.iter().enumerate() {
            solo_lists.push(filter_solo_channels(p, &all_channels[i]));
        }

        let plan_with_pack = |pack: f64| -> (f64, f64, Vec<Vec<DamageCurve>>, f64) {
            let view_p_atk = if size_f > 1.0 {
                npc.p_atk * pack
            } else {
                npc.p_atk
            };
            let (side_total, side_pet) = self.side_lifetime(
                npc,
                view_p_atk,
                pack,
                opening_sec,
                single_owner,
            );
            let cast_sec = if single_owner {
                self.cast_seconds_whole_bar
            } else {
                self.cast_seconds
            };
            let seconds = (side_total - cast_sec).max(0.0);
            let pet_seconds = (side_pet - cast_sec).max(0.0);

            let mut damage = 0.0_f64;
            let mut area = 0.0_f64;
            let mut pet_dealt = 0.0_f64;
            let mut curves: Vec<Vec<DamageCurve>> = Vec::with_capacity(self.profiles.len());

            let order_len = if self.pair.is_some() {
                2
            } else {
                self.profiles.len()
            };
            for step in 0..order_len {
                let index = match self.pair {
                    Some((owner_i, pet_i)) => {
                        if step == 0 {
                            pet_i
                        } else {
                            owner_i
                        }
                    }
                    None => step,
                };
                if single_owner && !self.profiles[index].in_whole_bar {
                    continue;
                }
                let on_pet = matches!(self.pair, Some((_, pet_i)) if pet_i == index);
                let owner_of_pet = matches!(self.pair, Some((owner_i, _)) if owner_i == index);
                let time = if on_pet { pet_seconds } else { seconds };

                let mut own = Vec::with_capacity(solo_lists[index].len());
                let mut best = 0.0_f64;
                let mut best_area = false;
                for attack in &solo_lists[index] {
                    let rate = attack.survival_weight * attack.modifier;
                    let budget = attack.damage_budget * attack.modifier;
                    let hold = if owner_of_pet {
                        owner_cap(pet_dealt, attack.hit * attack.modifier) * attack.struck
                    } else {
                        f64::INFINITY
                    };
                    let curve = DamageCurve {
                        rate,
                        budget,
                        until: if on_pet { pet_seconds } else { f64::INFINITY },
                        hold,
                        hold_from: pet_seconds,
                    };
                    own.push(curve);
                    let dealt = dealt_by(&curve, time);
                    if dealt > best {
                        best = dealt;
                        best_area = attack.area;
                    }
                }
                if on_pet {
                    pet_dealt = best;
                }
                damage += best;
                if best_area {
                    area += best;
                }
                if !own.is_empty() {
                    curves.push(own);
                }
            }
            let area_share = if damage > 0.0 { area / damage } else { 0.0 };
            (damage, seconds, curves, area_share)
        };

        let (mut damage, mut seconds, mut curves, area_share) = plan_with_pack(init_pack);
        if area_share > 0.0 && size_f > 1.0 {
            let new_pack = pack_factor(size_f, area_share);
            if new_pack != init_pack {
                let res = plan_with_pack(new_pack);
                damage = res.0;
                seconds = res.1;
                curves = res.2;
            }
        }

        let survival_ratio = damage / target_max_hp;
        if !single_owner {
            return survival_ratio >= SOLO_GATE_MARGIN;
        }
        // `BotEncounterReadiness.covers(survival)` (`BotEncounterReadiness.js:63-69`)
        if !(survival_ratio >= 1.0) {
            return false;
        }
        if !seconds.is_finite() {
            return true;
        }
        let fight = deal_seconds(&curves, target_max_hp, seconds);
        seconds >= fight * (1.0 + fight / FIGHT_MARGIN_SECONDS) + SPARE_SECONDS
    }

    fn side_lifetime(
        &self,
        npc: &NpcRecord,
        view_p_atk: f64,
        pack: f64,
        opening: f64,
        use_whole_bar_owner_hp: bool,
    ) -> (f64, f64) {
        let mut pets = 0.0_f64;
        let mut owner = 0.0_f64;
        for p in &self.profiles {
            if use_whole_bar_owner_hp && !p.in_whole_bar {
                continue;
            }
            if p.servitor {
                if p.max_hp > 0.0 && p.p_def > 0.0 {
                    let inc = incoming_per_second(npc, view_p_atk, pack, p);
                    let owner_mp = p.pet_sustain.as_ref().map(|s| s.owner_mp).unwrap_or(0.0);
                    pets += healed_lifetime(p.hp_effective, inc, p.pet_sustain.as_ref(), owner_mp);
                }
            } else if p.solo_damage_receiver {
                let hp = if use_whole_bar_owner_hp {
                    p.whole_bar_max_hp
                } else {
                    p.max_hp
                };
                let inc = incoming_per_second(npc, view_p_atk, pack, p);
                let life = hp / inc;
                owner = js_max(owner, life);
            }
        }
        (pets + owner + opening, pets)
    }

    /// Exact `BotTargetMatchup.entryVerdict` (`BotTargetMatchup.js:847-861`) over one entry's pulls.
    /// Writes `1` (allowed) or `0` into `out_allowed[0..n_pulls]` and returns `Some((efficiency, share))`
    /// if at least one pull was known, else `None`.
    pub fn entry_verdict(
        &mut self,
        catalog: &NpcCatalog,
        self_id: u32,
        solo_safety: bool,
        max_target_level: u32,
        pull_sizes: &[u32],
        pull_parts: &[f64],
        out_allowed: &mut [u32],
    ) -> Option<(f64, f64)> {
        let n = pull_sizes.len().min(pull_parts.len()).min(out_allowed.len());
        let mut efficiency = 0.0_f64;
        let mut share = 0.0_f64;
        let mut known = false;
        for i in 0..n {
            let v = self.npc_verdict(
                catalog,
                self_id,
                pull_sizes[i] as u64,
                solo_safety,
                max_target_level,
            );
            if !v.known {
                out_allowed[i] = 0;
                continue;
            }
            known = true;
            let part = pull_parts[i];
            efficiency += part * v.efficiency;
            if v.can_hunt {
                out_allowed[i] = 1;
                share += part;
            } else {
                out_allowed[i] = 0;
            }
        }
        if known {
            Some((efficiency, share))
        } else {
            None
        }
    }

    /// Exact `BotTargetMatchup.spotMatchup` over packed entries `(self_id, weight, pull_start, pull_len)`.
    #[allow(clippy::too_many_arguments)]
    pub fn spot_matchup(
        &mut self,
        catalog: &NpcCatalog,
        solo_safety: bool,
        max_target_level: u32,
        entry_self_ids: &[u32],
        entry_weights: &[f64],
        entry_pull_starts: &[u32],
        entry_pull_lens: &[u32],
        pull_sizes: &[u32],
        pull_parts: &[f64],
    ) -> SpotMatchupOut {
        if self.profiles.is_empty() {
            return SpotMatchupOut {
                efficiency: 1.0,
                safe_fraction: 1.0,
                eligible: true,
                penalty: 0.0,
            };
        }
        let mut total = 0.0_f64;
        let mut effective = 0.0_f64;
        let mut eligible = false;
        let mut safe = 0.0_f64;

        for e in 0..entry_self_ids.len() {
            let self_id = entry_self_ids[e];
            let p_start = entry_pull_starts[e] as usize;
            let p_len = entry_pull_lens[e] as usize;
            let mut e_eff = 0.0_f64;
            let mut e_share = 0.0_f64;
            let mut e_known = false;
            for p_off in 0..p_len {
                let idx = p_start + p_off;
                let size = pull_sizes[idx] as u64;
                let part = pull_parts[idx];
                let v = self.npc_verdict(catalog, self_id, size, solo_safety, max_target_level);
                if !v.known {
                    continue;
                }
                e_known = true;
                e_eff += part * v.efficiency;
                if v.can_hunt {
                    e_share += part;
                }
            }
            if !e_known {
                continue;
            }
            let w = entry_weights[e].max(1.0);
            total += w;
            effective += w * js_min(e_eff, 1.0);
            if e_share > 0.0 {
                eligible = true;
            }
            safe += w * e_share;
        }

        let efficiency = if total != 0.0 { effective / total } else { 1.0 };
        let safe_fraction = if total != 0.0 { safe / total } else { 1.0 };
        let spot_eligible =
            total == 0.0 || (eligible && (!solo_safety || safe_fraction >= 0.6));
        let penalty = js_round(
            (1.0 - efficiency) * 250.0 + if solo_safety { (1.0 - safe_fraction) * 250.0 } else { 0.0 },
        );
        SpotMatchupOut {
            efficiency,
            safe_fraction,
            eligible: spot_eligible,
            penalty,
        }
    }

    /// Handle-based `spotMatchup` reading pre-packed spot entries directly from `SpotCatalog`
    /// (zero per-call TypedArray marshaling across FFI).
    pub fn spot_matchup_by_handle(
        &mut self,
        catalog: &NpcCatalog,
        spots: &SpotCatalog,
        handle: u32,
        solo_safety: bool,
        max_target_level: u32,
    ) -> Option<SpotMatchupOut> {
        let rec = spots.get(handle)?;
        Some(self.spot_matchup(
            catalog,
            solo_safety,
            max_target_level,
            &rec.entry_self_ids,
            &rec.entry_weights,
            &rec.entry_pull_starts,
            &rec.entry_pull_lens,
            &rec.pull_sizes,
            &rec.pull_parts,
        ))
    }

    /// Returns `true` when this profile set contains zero attacker profiles.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }

    /// Handle-based `speciesPulls(...).canHunt === true` directly over `SpotCatalog`
    /// with zero heap allocation and zero FFI overhead (used by `l2-planner-core`).
    pub fn species_can_hunt_by_handle(
        &mut self,
        catalog: &NpcCatalog,
        spots: &SpotCatalog,
        spot_handle: u32,
        entry_idx: usize,
        solo_safety: bool,
        max_target_level: u32,
    ) -> Option<bool> {
        if self.profiles.is_empty() {
            return Some(true);
        }
        let rec = spots.get(spot_handle)?;
        if entry_idx >= rec.entry_self_ids.len() {
            return None;
        }
        let self_id = rec.entry_self_ids[entry_idx];
        let p_start = rec.entry_pull_starts[entry_idx] as usize;
        let p_len = rec.entry_pull_lens[entry_idx] as usize;
        let mut share = 0.0_f64;
        let mut known = false;
        for p_off in 0..p_len {
            let idx = p_start + p_off;
            let size = rec.pull_sizes[idx] as u64;
            let part = rec.pull_parts[idx];
            let v = self.npc_verdict(catalog, self_id, size, solo_safety, max_target_level);
            if !v.known {
                continue;
            }
            known = true;
            if v.can_hunt {
                share += part;
            }
        }
        Some(known && share > 0.0)
    }

    /// Handle-based `soloSpotUpperBound` reading pre-packed spot entries directly from `SpotCatalog`.
    pub fn solo_spot_upper_bound_by_handle(
        &mut self,
        catalog: &NpcCatalog,
        spots: &SpotCatalog,
        handle: u32,
    ) -> Option<bool> {
        let rec = spots.get(handle)?;
        Some(self.solo_spot_upper_bound(catalog, &rec.entry_self_ids, &rec.entry_weights))
    }

    /// Exact `BotTargetMatchup.soloSpotUpperBound` (`BotTargetMatchup.js:653-721`).
    pub fn solo_spot_upper_bound(
        &mut self,
        catalog: &NpcCatalog,
        entry_self_ids: &[u32],
        entry_weights: &[f64],
    ) -> bool {
        if !self.upper_bounds_valid {
            return true;
        }
        let mut total = 0.0_f64;
        let mut safe = 0.0_f64;
        for i in 0..entry_self_ids.len() {
            let self_id = entry_self_ids[i];
            let allowed = self.species_upper_bound(catalog, self_id);
            let Some(ok) = allowed else {
                continue;
            };
            let w = entry_weights[i].max(1.0);
            total += w;
            if ok {
                safe += w;
            }
        }
        total == 0.0 || safe / total >= 0.6
    }

    fn species_upper_bound(&mut self, catalog: &NpcCatalog, self_id: u32) -> Option<bool> {
        if let Some(&cached) = self.upper_bound_cache.get(&self_id) {
            return cached;
        }
        let Some(npc) = catalog.get(self_id) else {
            return None;
        };
        if !npc.huntable {
            if self.upper_bound_cache.len() < 4096 {
                self.upper_bound_cache.insert(self_id, None);
            }
            return None;
        }
        let res = if !(npc.max_hp > 0.0)
            || !(npc.p_atk > 0.0)
            || !(npc.base_p_def > 0.0)
            || !(npc.base_m_def > 0.0)
        {
            Some(true)
        } else {
            let single_owner = self.owners_count == 1;
            let opening_sec = if let Some(rec_idx) = self.first_receiver_idx {
                opening_ms(&self.profiles[rec_idx], npc) / 1000.0
            } else {
                0.0
            };
            let (seconds, _) = self.side_lifetime(npc, npc.p_atk, 1.0, opening_sec, single_owner);
            let mut bonus = 1.0_f64;
            for p in &self.profiles {
                let mut m = 1.0_f64;
                if npc.undead {
                    m *= p.attacker_bonus[0];
                }
                if npc.race_idx >= 1 && (npc.race_idx as usize) < NUM_BONUSES {
                    m *= p.attacker_bonus[npc.race_idx as usize];
                }
                if m > bonus {
                    bonus = m;
                }
            }
            let vuln = npc.max_vuln * bonus;
            let p_def = positive(npc.p_def);
            let m_def = positive(npc.m_def);
            let mut damage = 0.0_f64;
            for b in &self.upper_bounds {
                let c_dmg = b.continuous * seconds / p_def;
                let p_dmg = js_min(b.physical_rate * seconds, b.physical_budget) / p_def;
                let m_dmg = js_min(b.magic_rate * seconds, b.magic_budget) / m_def;
                damage += js_max(js_max(c_dmg, p_dmg), m_dmg) * vuln;
            }
            Some(damage / npc.max_hp >= SOLO_GATE_MARGIN)
        };
        if self.upper_bound_cache.len() < 4096 {
            self.upper_bound_cache.insert(self_id, res);
        }
        res
    }
}

#[inline]
fn opening_ms(profile: &AttackerProfile, npc: &NpcRecord) -> f64 {
    if !(npc.run_spd > 0.0) || !npc.melee_only {
        return 0.0;
    }
    (profile.attack_reach - npc.atk_radius).max(0.0) / npc.run_spd * 1000.0
}

#[inline]
fn target_modifier_for_bot(
    magic: bool,
    vuln_idx: u8,
    profile: &AttackerProfile,
    npc: &NpcRecord,
) -> f64 {
    if magic {
        let v = if vuln_idx >= 4 && (vuln_idx as usize) <= NUM_VULNS {
            npc.vuln[(vuln_idx - 1) as usize]
        } else {
            1.0
        };
        return v * npc.m_def_ratio;
    }
    let mut m = if vuln_idx >= 1 && vuln_idx <= 3 {
        npc.vuln[(vuln_idx - 1) as usize]
    } else {
        1.0
    };
    if npc.undead {
        m *= profile.attacker_bonus[0];
    }
    if npc.race_idx >= 1 && (npc.race_idx as usize) < NUM_BONUSES {
        m *= profile.attacker_bonus[npc.race_idx as usize];
    }
    m * npc.p_def_ratio
}

#[inline]
fn mob_hit_modifier(vuln_idx: u8, profile: &AttackerProfile) -> f64 {
    if vuln_idx >= 1 && (vuln_idx as usize) <= NUM_VULNS {
        profile.defender_vuln[(vuln_idx - 1) as usize]
    } else {
        1.0
    }
}

/// Exact `ColdMobAction.actionMix(...).perSecond` (`ColdMobAction.js:209-259`).
#[inline]
fn incoming_per_second(
    npc: &NpcRecord,
    view_p_atk: f64,
    pack: f64,
    profile: &AttackerProfile,
) -> f64 {
    let mob_atk = CombatView {
        p_atk: view_p_atk,
        p_atk_rnd: 0.0,
        m_atk: npc.m_atk,
        crit_rate: npc.crit_rate,
        crit_damage_mul: 1.0,
        crit_damage_add: 0.0,
        m_crit_rate: npc.m_crit_rate,
        p_def: 1.0,
        m_def: 1.0,
        shield_p_def: 0.0,
        shield_rate: 0.0,
        dex: 0.0,
    };
    let hit_chance = expected_hit_chance(npc.accur, profile.evasion);
    let melee_mod = mob_hit_modifier(npc.mob_weapon_vuln_idx, profile);
    let critical = (npc.crit_rate.max(0.0) / 1000.0).min(1.0);
    let reflect = if npc.is_bow { 0.0 } else { profile.reflect_dam };

    let plain = melee_reflection_damage(
        expected_melee_fixed_crit(&mob_atk, 0.0, &profile.defender, npc.is_bow, melee_mod),
        reflect,
        npc.is_bow,
    );
    let crit = melee_reflection_damage(
        expected_melee_fixed_crit(&mob_atk, 1000.0, &profile.defender, npc.is_bow, melee_mod),
        reflect,
        npc.is_bow,
    );

    let mut left = 1.0_f64;
    let mut mean = 0.0_f64;
    let mut ms = 0.0_f64;

    for sk in &npc.skills {
        if sk.spell && !(profile.m_def > 0.0) {
            continue;
        }
        let share = left * (sk.chance_pct / 100.0).min((npc.melee_ms + sk.cast_ms) / sk.reuse_ms);
        let s_mod = mob_hit_modifier(sk.vuln_idx, profile);
        let skill_hit = if sk.spell {
            expected_magic_skill(&mob_atk, &profile.defender, sk.power, false, false, s_mod)
        } else {
            expected_physical_skill(
                &mob_atk,
                &profile.defender,
                sk.power,
                sk.blow,
                npc.is_bow,
                false,
                0.0,
                1.0,
                s_mod,
            )
        };
        let lands = if sk.rolls_magic_level {
            calc_magic_success_rate(npc.level, profile.level, sk.magic_level, sk.level_depend)
                / 100.0
        } else {
            1.0
        };
        let each = pack * skill_hit * lands;
        mean += share * each;
        ms += share * sk.cast_ms;
        left -= share;
    }

    mean += left * hit_chance * ((1.0 - critical) * plain + critical * crit);
    ms += left * npc.melee_ms;
    mean / ms * 1000.0
}

/// Exact `BotTargetMatchup.channels(profile, target)` (`BotTargetMatchup.js:268-352`).
fn compute_channels(
    profile: &AttackerProfile,
    npc: &NpcRecord,
    pull_size: f64,
    out: &mut Vec<AttackChannel>,
) {
    let target_def = CombatView {
        p_atk: 0.0,
        p_atk_rnd: 0.0,
        m_atk: 0.0,
        crit_rate: 0.0,
        crit_damage_mul: 1.0,
        crit_damage_add: 0.0,
        m_crit_rate: 0.0,
        p_def: npc.eff_base_p_def,
        m_def: npc.eff_base_m_def,
        shield_p_def: npc.shield_p_def,
        shield_rate: npc.shield_rate,
        dex: npc.dex,
    };

    if !profile.is_mage {
        let hit_chance = expected_hit_chance(profile.accur, npc.evasion);
        let hit = expected_melee(
            &profile.attacker,
            &target_def,
            profile.normal_soulshot,
            profile.is_bow,
            1.0,
            hit_chance,
        );
        let weight = hit * 1000.0 / profile.normal_swing_ms;
        let modifier = target_modifier_for_bot(false, profile.weapon_vuln_idx, profile, npc);
        out.push(AttackChannel {
            weight,
            hit,
            struck: 1.0,
            modifier,
            survival_weight: weight,
            damage_budget: f64::INFINITY,
            solo_score: f64::NAN,
            magic: false,
            normal: true,
            area: false,
        });
    }

    for sk in &profile.skills {
        if sk.undead_only && !npc.undead {
            continue;
        }
        let area = sk.area && pull_size > 1.0;
        let struck = if area { pull_size } else { 1.0 };
        let hit = if sk.magic {
            let base = expected_magic_skill(
                &profile.attacker,
                &target_def,
                sk.power,
                sk.spiritshot,
                sk.blessed_spiritshot,
                1.0,
            );
            let lvl_mul = if sk.rolls_magic_level {
                calc_magic_success_rate(profile.level, npc.level, sk.magic_level, sk.level_depend)
                    / 100.0
            } else {
                1.0
            };
            base * lvl_mul
        } else {
            expected_physical_skill(
                &profile.attacker,
                &target_def,
                sk.power,
                sk.blow,
                profile.is_bow,
                sk.soulshot,
                sk.skill_crit_rate,
                sk.blow_land_chance,
                1.0,
            )
        };
        let hit_damage = struck * hit;
        let weight = hit_damage * 1000.0 / sk.delay_ms;
        let modifier = target_modifier_for_bot(sk.magic, sk.vuln_idx, profile, npc);
        let survival_weight = js_min(weight, hit_damage / sk.reuse_sec);
        let damage_budget = if sk.mp_casts.is_infinite() {
            f64::INFINITY
        } else {
            sk.mp_casts * hit_damage
        };
        out.push(AttackChannel {
            weight,
            hit,
            struck,
            modifier,
            survival_weight,
            damage_budget,
            solo_score: sk.solo_score,
            magic: sk.magic,
            normal: false,
            area,
        });
    }
}

/// Exact `BotTargetMatchup.soloChannels` (`BotTargetMatchup.js:593-616`).
fn filter_solo_channels(
    profile: &AttackerProfile,
    attacks: &[AttackChannel],
) -> Vec<AttackChannel> {
    if profile.sits_for_mana_normal_only {
        let mut normal = Vec::with_capacity(1);
        for a in attacks {
            if a.normal {
                normal.push(*a);
            }
        }
        if !normal.is_empty() {
            return normal;
        }
    }
    if !profile.has_solo_attack_scores {
        return attacks.to_vec();
    }
    let mut best: Option<AttackChannel> = None;
    let mut best_score = f64::NEG_INFINITY;
    for a in attacks {
        if !a.solo_score.is_finite() {
            continue;
        }
        let clamped_mod = js_max(0.01, js_min(2.0, a.modifier));
        let current = a.solo_score + js_round(180.0 * clamped_mod.log2());
        if current > best_score {
            best_score = current;
            best = Some(*a);
        }
    }
    if let Some(b) = best {
        return vec![b];
    }
    if profile.is_mage {
        Vec::new()
    } else if let Some(&first) = attacks.first() {
        vec![first]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dex_mod_and_hit_chance_match_c4() {
        assert!((calc_dex_mod(20.0) - 1.01).abs() < 1e-12);
        assert!((calc_dex_mod(21.0) - 1.01).abs() < 1e-12);
        assert!(calc_dex_mod(30.0) > 1.09 && calc_dex_mod(30.0) < 1.11);
        assert_eq!(expected_hit_chance(100.0, 100.0), 0.8);
        assert_eq!(expected_hit_chance(500.0, 100.0), 0.98);
        assert_eq!(expected_hit_chance(10.0, 500.0), 0.2);
        assert_eq!(expected_hit_chance(f64::NAN, 100.0), 1.0);
    }

    #[test]
    fn magic_success_rate_clamps_to_1_99() {
        assert_eq!(calc_magic_success_rate(40.0, 40.0, 40.0, 0.0), 99.0);
        assert_eq!(calc_magic_success_rate(40.0, 80.0, 40.0, 0.0), 1.0);
        let mid = calc_magic_success_rate(40.0, 50.0, 40.0, 0.0);
        assert!(mid > 1.0 && mid < 99.0);
    }

    #[test]
    fn melee_fighter_verdict_and_spot_matchup_basic() {
        let mut cat = NpcCatalog::new();
        cat.register(
            20001,
            NpcRecord {
                huntable: true,
                level: 20.0,
                max_hp: 500.0,
                p_atk: 35.0,
                m_atk: 20.0,
                p_def: 100.0,
                base_p_def: 100.0,
                m_def: 80.0,
                base_m_def: 80.0,
                eff_base_p_def: 100.0,
                eff_base_m_def: 80.0,
                p_def_ratio: 1.0,
                m_def_ratio: 1.0,
                accur: 70.0,
                evasion: 65.0,
                crit_rate: 40.0,
                m_crit_rate: 8.0,
                dex: 25.0,
                shield_p_def: 0.0,
                shield_rate: 0.0,
                atk_radius: 40.0,
                run_spd: 120.0,
                melee_ms: 1500.0,
                melee_only: true,
                is_bow: false,
                undead: false,
                race_idx: 0,
                mob_weapon_vuln_idx: 0,
                vuln: [1.0; NUM_VULNS],
                max_vuln: 1.0,
                skills: Vec::new(),
            },
        );
        let fighter = AttackerProfile {
            level: 25.0,
            max_hp: 1000.0,
            whole_bar_max_hp: 600.0,
            hp_effective: 1000.0,
            p_def: 200.0,
            m_def: 150.0,
            accur: 80.0,
            evasion: 75.0,
            attacker: CombatView {
                p_atk: 150.0,
                p_atk_rnd: 10.0,
                m_atk: 50.0,
                crit_rate: 80.0,
                crit_damage_mul: 1.0,
                crit_damage_add: 0.0,
                m_crit_rate: 8.0,
                p_def: 200.0,
                m_def: 150.0,
                shield_p_def: 0.0,
                shield_rate: 0.0,
                dex: 30.0,
            },
            defender: CombatView {
                p_atk: 0.0,
                p_atk_rnd: 0.0,
                m_atk: 0.0,
                crit_rate: 0.0,
                crit_damage_mul: 1.0,
                crit_damage_add: 0.0,
                m_crit_rate: 0.0,
                p_def: 200.0,
                m_def: 150.0,
                shield_p_def: 0.0,
                shield_rate: 0.0,
                dex: 30.0,
            },
            normal_swing_ms: 1000.0,
            normal_soulshot: true,
            is_bow: false,
            is_mage: false,
            servitor: false,
            solo_damage_receiver: true,
            survival_known: true,
            sits_for_mana_normal_only: false,
            has_solo_attack_scores: false,
            in_whole_bar: true,
            weapon_vuln_idx: 0,
            attack_reach: 40.0,
            summon_cast_sec: 0.0,
            reflect_dam: 0.0,
            pet_sustain: None,
            attacker_bonus: [1.0; NUM_BONUSES],
            defender_vuln: [1.0; NUM_VULNS],
            skills: Vec::new(),
        };
        let mut pset = CompiledProfileSet::new(vec![fighter], None).expect("valid");
        let v = pset.npc_verdict(&cat, 20001, 1, true, 0);
        assert!(v.known);
        assert!((v.efficiency - 1.0).abs() < 1e-12);
        assert!(v.can_hunt);

        let sm = pset.spot_matchup(&cat, true, 0, &[20001], &[10.0], &[0], &[1], &[1], &[1.0]);
        assert!(sm.eligible);
        assert_eq!(sm.penalty, 0.0);
        assert!(pset.solo_spot_upper_bound(&cat, &[20001], &[10.0]));

        // Verify max_target_level == u32::MAX rejects all targets while 0 allows unbounded.
        let v_reject = pset.npc_verdict(&cat, 20001, 1, true, u32::MAX);
        assert!(v_reject.known);
        assert!(!v_reject.can_hunt);
        let v_exact = pset.npc_verdict(&cat, 20001, 1, true, 20);
        assert!(v_exact.can_hunt);
        let v_below = pset.npc_verdict(&cat, 20001, 1, true, 19);
        assert!(!v_below.can_hunt);

        // Verify NaN pull-part propagates NaN through spot_matchup (JS Math.min parity).
        let sm_nan = pset.spot_matchup(&cat, true, 0, &[20001], &[10.0], &[0], &[1], &[1], &[f64::NAN]);
        assert!(sm_nan.efficiency.is_nan());
        assert!(sm_nan.safe_fraction.is_nan());
        assert!(!sm_nan.eligible);
        assert!(sm_nan.penalty.is_nan());
    }

    #[test]
    fn single_owner_whole_bar_excludes_non_whole_bar_servitor() {
        let mut cat = NpcCatalog::new();
        let npc = NpcRecord {
            huntable: true,
            level: 40.0,
            max_hp: 5000.0,
            p_atk: 600.0,
            m_atk: 100.0,
            p_def: 150.0,
            base_p_def: 150.0,
            m_def: 150.0,
            base_m_def: 150.0,
            eff_base_p_def: 150.0,
            eff_base_m_def: 150.0,
            p_def_ratio: 1.0,
            m_def_ratio: 1.0,
            accur: 80.0,
            evasion: 80.0,
            crit_rate: 40.0,
            m_crit_rate: 5.0,
            dex: 30.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            atk_radius: 40.0,
            run_spd: 120.0,
            melee_ms: 1000.0,
            melee_only: true,
            is_bow: false,
            undead: false,
            race_idx: 0,
            mob_weapon_vuln_idx: 0,
            vuln: [1.0; NUM_VULNS],
            max_vuln: 1.0,
            skills: Vec::new(),
        };
        cat.register(20002, npc);
        let base_view = CombatView {
            p_atk: 300.0,
            p_atk_rnd: 10.0,
            m_atk: 100.0,
            crit_rate: 40.0,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            m_crit_rate: 5.0,
            p_def: 150.0,
            m_def: 150.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            dex: 30.0,
        };
        let make_profile = |servitor: bool, p_atk: f64, max_hp: f64, in_whole_bar: bool| AttackerProfile {
            level: 40.0,
            max_hp,
            whole_bar_max_hp: max_hp,
            hp_effective: max_hp,
            p_def: 150.0,
            m_def: 150.0,
            accur: 85.0,
            evasion: 80.0,
            attacker: CombatView { p_atk, ..base_view },
            defender: base_view,
            normal_swing_ms: 1000.0,
            normal_soulshot: true,
            is_bow: false,
            is_mage: false,
            servitor,
            solo_damage_receiver: true,
            survival_known: true,
            sits_for_mana_normal_only: false,
            has_solo_attack_scores: false,
            in_whole_bar,
            weapon_vuln_idx: 0,
            attack_reach: 40.0,
            summon_cast_sec: 0.0,
            reflect_dam: 0.0,
            pet_sustain: None,
            attacker_bonus: [1.0; NUM_BONUSES],
            defender_vuln: [1.0; NUM_VULNS],
            skills: Vec::new(),
        };
        // Weak owner + weak first servitor cannot survive alone; a huge second servitor
        // excluded from whole-bar (`in_whole_bar = false`) must NOT rescue the whole-bar gate,
        // whereas marking `in_whole_bar = true` (positive control) DOES rescue it.
        let owner = make_profile(false, 50.0, 200.0, true);
        let pet1 = make_profile(true, 50.0, 200.0, true);
        let pet2_excluded = make_profile(true, 50000.0, 50000.0, false);
        let pet2_included = make_profile(true, 50000.0, 50000.0, true);

        let mut excluded_set =
            CompiledProfileSet::new(vec![owner.clone(), pet1.clone(), pet2_excluded], None).expect("valid");
        let mut included_set =
            CompiledProfileSet::new(vec![owner, pet1, pet2_included], None).expect("valid");
        assert!(!excluded_set.npc_verdict(&cat, 20002, 1, true, 0).can_hunt);
        assert!(included_set.npc_verdict(&cat, 20002, 1, true, 0).can_hunt);
    }

    #[test]
    fn rejects_invalid_pair_and_propagates_zero_sustain_nan() {
        assert!(CompiledProfileSet::new(Vec::new(), Some((0, 1))).is_err());
        let sustain = PetSustain {
            amount: 0.0,
            mp: 0.0,
            cast_ms: 1000.0,
            reuse_ms: 1000.0,
            owner_mp: 100.0,
        };
        assert!(healed_lifetime(500.0, 50.0, Some(&sustain), 100.0).is_nan());
    }

    #[test]
    fn spot_catalog_validates_record_bounds() {
        let mut sc = SpotCatalog::new();
        assert!(sc
            .set(
                0,
                SpotRecord {
                    entry_self_ids: vec![1, 2],
                    entry_weights: vec![1.0],
                    entry_pull_starts: vec![0, 0],
                    entry_pull_lens: vec![0, 0],
                    pull_sizes: vec![],
                    pull_parts: vec![],
                }
            )
            .is_err());
        assert!(sc
            .set(
                0,
                SpotRecord {
                    entry_self_ids: vec![1],
                    entry_weights: vec![1.0],
                    entry_pull_starts: vec![0],
                    entry_pull_lens: vec![2],
                    pull_sizes: vec![1],
                    pull_parts: vec![1.0],
                }
            )
            .is_err());
        assert!(sc
            .set(
                0,
                SpotRecord {
                    entry_self_ids: vec![1],
                    entry_weights: vec![1.0],
                    entry_pull_starts: vec![0],
                    entry_pull_lens: vec![1],
                    pull_sizes: vec![1],
                    pull_parts: vec![1.0],
                }
            )
            .is_ok());
    }
}
