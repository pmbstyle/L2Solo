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

use l2_c4_rules_core::{
    base_stat_mod_f64, calc_magic_success_rate as c4_calc_magic_success_rate,
    DEFAULT_PERFECT_SHIELD_BLOCK_RATE_PCT, STAT_DEX,
};
use l2_combat_verified::{clamp_hit_chance_permille, whole_pull};
pub use l2_world_data::{
    NpcDamageSkill as MobDamageSkill, NpcEntry, NpcMatchupRecord as NpcRecord, NpcSpotMeta,
    StaticWorldData,
};
use std::collections::HashMap;
use std::sync::{Arc, RwLockReadGuard};

pub mod skill_selector;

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

/// Canonical C4 `Formulas.calcBaseMod.DEX(dex)` backed by `l2-c4-rules-core`.
#[inline]
pub fn calc_dex_mod(dex: f64) -> f64 {
    let rounded = if dex.is_finite() {
        js_round(dex).clamp(0.0, 99.0)
    } else {
        0.0
    };
    base_stat_mod_f64(STAT_DEX, rounded)
}

/// Expected C4 neutral-context hit probability in `[0.30, 0.98]`
/// (front facing, flat elevation; non-finite inputs yield `1.0`).
#[inline]
pub fn expected_hit_chance(accuracy: f64, evasion: f64) -> f64 {
    if !accuracy.is_finite() || !evasion.is_finite() {
        return 1.0;
    }
    let d = ((evasion - 23.595812471552115 - accuracy) * -26811.9).max(0.0);
    let raw_permille = (d.cbrt() + 5.0) * 10.0;
    if raw_permille <= 0.0 || raw_permille.is_nan() {
        return (clamp_hit_chance_permille(0) as f64) / 1000.0;
    }
    if raw_permille <= (u64::MAX as f64) && raw_permille.fract() == 0.0 {
        return (clamp_hit_chance_permille(raw_permille as u64) as f64) / 1000.0;
    }
    js_max(300.0, js_min(980.0, raw_permille)) / 1000.0
}

/// Exact `Formulas.calcMagicSuccessRate`, returning percent in `[1, 99]`.
#[inline]
pub fn calc_magic_success_rate(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
) -> f64 {
    c4_calc_magic_success_rate(attacker_level, target_level, magic_level, level_depend)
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
fn shield_chances(defender: &CombatView, bow: bool) -> (f64, f64) {
    if !(defender.shield_rate > 0.0) {
        return (0.0, 0.0);
    }
    let mut rate = defender.shield_rate * calc_dex_mod(defender.dex);
    if bow {
        rate *= 1.3;
    }
    if !(rate > 0.0) {
        return (0.0, 0.0);
    }
    let perfect = (DEFAULT_PERFECT_SHIELD_BLOCK_RATE_PCT as f64 / 100.0).clamp(0.0, 1.0);
    let succeed = (1.0 - perfect) * (rate / 100.0).min(1.0);
    (perfect, succeed)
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
pub fn expected_melee(
    attacker: &CombatView,
    defender: &CombatView,
    soulshot: bool,
    bow: bool,
    modifier: f64,
    hit_chance: f64,
) -> f64 {
    let critical = (attacker.crit_rate.max(0.0) / 1000.0).min(1.0);
    let (perfect, succeed) = shield_chances(defender, bow);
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
    let damage = if perfect > 0.0 || succeed > 0.0 {
        perfect * 1.0
            + succeed * hit_at(defender.p_def + defender.shield_p_def)
            + (1.0 - perfect - succeed) * hit_at(defender.p_def)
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
    let (perfect, succeed) = shield_chances(defender, bow);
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
    let damage = if perfect > 0.0 || succeed > 0.0 {
        perfect * 1.0
            + succeed * hit_at(defender.p_def + defender.shield_p_def)
            + (1.0 - perfect - succeed) * hit_at(defender.p_def)
    } else {
        hit_at(defender.p_def)
    };
    damage * modifier
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub fn expected_physical_skill(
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
    let (perfect, succeed) = shield_chances(defender, bow);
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
    let damage = if perfect > 0.0 || succeed > 0.0 {
        perfect * 1.0
            + succeed * hit_at(defender.p_def + defender.shield_p_def)
            + (1.0 - perfect - succeed) * hit_at(defender.p_def)
    } else {
        hit_at(defender.p_def)
    };
    damage * modifier * land_chance
}

#[inline]
pub fn expected_magic_skill(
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
pub fn melee_reflection_damage(damage: f64, percent: f64, bow: bool) -> f64 {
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
    pub mp_cost: f64,   // number(skill.mp, 0)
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
    pub max_mp: f64,
    pub mp_reserve: f64,
    pub default_spendable_mp: f64,
    pub potion_line_hp: f64,
    pub skills: Vec<BotAttackSkill>,
}

/// Public attack channel specification used both internally and for custom channel evaluation.
#[derive(Debug, Clone, Copy)]
pub struct AttackChannel {
    pub weight: f64,
    pub hit: f64,
    pub struck: f64,
    pub modifier: f64,
    pub survival_weight: f64,
    pub damage_budget: f64,
    pub solo_score: f64,
    pub magic: bool,
    pub normal: bool,
    pub area: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum PetOverride {
    /// Use compiled servitors as-is (respecting `in_whole_bar` when `use_whole_bar` is set).
    UseCompiled,
    /// Exclude all servitors and disable solo pet-tank pairing (`ownersAtVitals` / no live pet).
    NoPet,
    /// Include only the first compiled servitor with dynamic runtime vitals.
    OverrideFirst {
        hp: f64,
        owner_mp: f64,
        summon_cast_sec: f64,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct VitalsOverride {
    pub use_whole_bar: bool,
    pub check_potion_line: bool,
    pub deduct_potion_line: bool,
    pub has_owner_vitals: bool,
    pub owner_hp: f64,
    pub owner_mp: f64,
    pub pet: PetOverride,
}

impl VitalsOverride {
    pub const fn full() -> Self {
        Self {
            use_whole_bar: false,
            check_potion_line: false,
            deduct_potion_line: false,
            has_owner_vitals: false,
            owner_hp: f64::INFINITY,
            owner_mp: f64::INFINITY,
            pet: PetOverride::UseCompiled,
        }
    }

    pub const fn whole_bar() -> Self {
        Self {
            use_whole_bar: true,
            check_potion_line: true,
            deduct_potion_line: false,
            has_owner_vitals: false,
            owner_hp: f64::INFINITY,
            owner_mp: f64::INFINITY,
            pet: PetOverride::UseCompiled,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SoloSurvivalOut {
    pub potion_line_fail: bool,
    pub survival_ratio_null: bool,
    pub eligible: bool,
    pub ready: bool,
    pub survival_ratio: f64,
    pub area_share: f64,
    pub seconds: f64,
    pub fight_seconds: f64,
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

/// Static NPC registry backed zero-copy by process-shared `Arc<StaticWorldData>`
/// with optional per-instance overrides for standalone tests.
#[derive(Default)]
pub struct NpcCatalog {
    world: Option<Arc<StaticWorldData>>,
    overrides: HashMap<u32, NpcRecord>,
}

/// Read-locked zero-copy view over `NpcCatalog` acquired once per FFI/batch call.
pub struct NpcCatalogView<'a> {
    overrides: &'a HashMap<u32, NpcRecord>,
    world_npcs: Option<RwLockReadGuard<'a, HashMap<u32, NpcEntry>>>,
}

impl<'a> NpcCatalogView<'a> {
    #[inline]
    pub fn get(&self, self_id: u32) -> Option<&NpcRecord> {
        if let Some(rec) = self.overrides.get(&self_id) {
            return Some(rec);
        }
        self.world_npcs
            .as_ref()
            .and_then(|map| map.get(&self_id).map(|e| &e.matchup))
    }

    #[inline]
    pub fn get_entry(&self, self_id: u32) -> Option<&NpcEntry> {
        if self.overrides.contains_key(&self_id) {
            return None;
        }
        self.world_npcs
            .as_ref()
            .and_then(|map| map.get(&self_id))
    }
}

impl NpcCatalog {
    pub fn new() -> Self {
        Self {
            world: None,
            overrides: HashMap::with_capacity(64),
        }
    }

    pub fn from_world(world: Arc<StaticWorldData>) -> Self {
        Self {
            world: Some(world),
            overrides: HashMap::new(),
        }
    }

    #[inline]
    pub fn world(&self) -> Option<&Arc<StaticWorldData>> {
        self.world.as_ref()
    }

    #[inline]
    pub fn read_view(&self) -> NpcCatalogView<'_> {
        NpcCatalogView {
            overrides: &self.overrides,
            world_npcs: self.world.as_ref().map(|w| w.read_npcs()),
        }
    }

    pub fn register(&mut self, self_id: u32, record: NpcRecord) {
        self.overrides.insert(self_id, record);
    }

    pub fn len(&self) -> usize {
        if let Some(world) = &self.world {
            let npcs = world.read_npcs();
            if self.overrides.is_empty() {
                return npcs.len();
            }
            let mut extra = 0usize;
            for k in self.overrides.keys() {
                if !npcs.contains_key(k) {
                    extra += 1;
                }
            }
            npcs.len() + extra
        } else {
            self.overrides.len()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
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
    pub first_pet_idx: Option<usize>,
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
        let mut first_pet_idx = None;
        let mut upper_bounds_valid = true;

        for (i, p) in profiles.iter().enumerate() {
            if p.servitor {
                if first_pet_idx.is_none() {
                    first_pet_idx = Some(i);
                }
            } else {
                owners_count += 1;
                if p.solo_damage_receiver {
                    if first_receiver_idx.is_none() {
                        first_receiver_idx = Some(i);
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
        }
        if first_receiver_idx.is_none() {
            upper_bounds_valid = false;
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
                crit_damage_mul: 1.0,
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
                compute_channels_with_mp(p, &neutral, 1.0, p.default_spendable_mp, &mut ch_buf);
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
            first_pet_idx,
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
        let view = catalog.read_view();
        self.npc_verdict_with_view(&view, self_id, pull, solo_safety, max_target_level)
    }

    /// Zero-lock inner `npc_verdict` reusing a caller-held `NpcCatalogView`.
    pub fn npc_verdict_with_view(
        &mut self,
        view: &NpcCatalogView<'_>,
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

        let Some(npc) = view.get(self_id) else {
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
            compute_channels_with_mp(p, npc, size_f, p.default_spendable_mp, &mut list);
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

    #[inline]
    fn is_profile_active(&self, idx: usize, vitals: &VitalsOverride) -> bool {
        let p = &self.profiles[idx];
        if !p.servitor {
            return true;
        }
        match vitals.pet {
            PetOverride::NoPet => false,
            PetOverride::UseCompiled => !vitals.use_whole_bar || p.in_whole_bar,
            PetOverride::OverrideFirst { .. } => self.first_pet_idx == Some(idx),
        }
    }

    #[inline]
    fn effective_owner_hp(&self, p: &AttackerProfile, vitals: &VitalsOverride) -> f64 {
        if vitals.use_whole_bar && self.owners_count == 1 && !p.servitor && p.solo_damage_receiver {
            return p.whole_bar_max_hp;
        }
        if vitals.has_owner_vitals && !p.servitor && p.solo_damage_receiver {
            let raw = js_min(p.max_hp, vitals.owner_hp);
            if vitals.deduct_potion_line && p.max_hp > 0.0 && raw.is_finite() {
                return raw - p.potion_line_hp;
            }
            return raw;
        }
        p.max_hp
    }

    #[inline]
    fn effective_spendable_mp(&self, p: &AttackerProfile, vitals: &VitalsOverride) -> f64 {
        if vitals.has_owner_vitals && !p.servitor && p.solo_damage_receiver {
            if !(p.max_mp > 0.0) {
                return 0.0;
            }
            let clamped = js_min(p.max_mp, vitals.owner_mp);
            let mp_val = if clamped.is_finite() {
                clamped
            } else {
                p.max_mp
            };
            return (mp_val - p.mp_reserve).max(0.0);
        }
        p.default_spendable_mp
    }

    fn eval_solo_can_hunt(
        &self,
        npc: &NpcRecord,
        size_f: f64,
        all_channels: &[Vec<AttackChannel>],
        match_eligible: bool,
    ) -> bool {
        let single_owner = self.owners_count == 1;
        let vitals = if single_owner {
            VitalsOverride::whole_bar()
        } else {
            VitalsOverride::full()
        };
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
        let pass1_p_atk = if size_f > 1.0 {
            npc.p_atk * init_pack
        } else {
            npc.p_atk
        };
        let out = self.eval_solo_survival_npc(
            npc,
            size_f,
            init_pack,
            pass1_p_atk,
            npc.p_atk,
            size_f > 1.0,
            target_max_hp,
            false,
            SOLO_GATE_MARGIN,
            &vitals,
            Some(all_channels),
        );
        if out.potion_line_fail {
            return false;
        }
        if out.survival_ratio_null {
            return match_eligible;
        }
        if single_owner {
            out.ready
        } else {
            out.eligible
        }
    }

    /// Evaluates `BotTargetMatchup.soloSurvival` / `BotEncounterReadiness.evaluate` against
    /// a catalog NPC at arbitrary pull size, damaged HP, engaged flag, and runtime vitals.
    #[allow(clippy::too_many_arguments)]
    pub fn eval_solo_survival_catalog(
        &self,
        catalog: &NpcCatalog,
        self_id: u32,
        pull_size: f64,
        target_max_hp_override: f64,
        engaged: bool,
        minimum: f64,
        vitals: &VitalsOverride,
    ) -> Option<SoloSurvivalOut> {
        let view = catalog.read_view();
        let npc = view.get(self_id)?;
        if !npc.huntable {
            return None;
        }
        let size_f = if pull_size.is_finite() && pull_size > 1.0 {
            pull_size
        } else {
            1.0
        };
        let init_pack = if size_f > 1.0 {
            pack_factor(size_f, 0.0)
        } else {
            1.0
        };
        let target_max_hp = if target_max_hp_override.is_finite() {
            target_max_hp_override
        } else if size_f > 1.0 {
            npc.max_hp * size_f
        } else {
            npc.max_hp
        };
        let pass1_p_atk = if size_f > 1.0 {
            npc.p_atk * init_pack
        } else {
            npc.p_atk
        };
        Some(self.eval_solo_survival_npc(
            npc,
            size_f,
            init_pack,
            pass1_p_atk,
            npc.p_atk,
            size_f > 1.0,
            target_max_hp,
            engaged,
            minimum,
            vitals,
            None,
        ))
    }

    /// Unified Rust source of truth for `BotTargetMatchup.soloSurvival` and
    /// `BotEncounterReadiness.evaluate` (`covers`).
    #[allow(clippy::too_many_arguments)]
    pub fn eval_solo_survival_npc(
        &self,
        npc: &NpcRecord,
        pull_size: f64,
        init_pack: f64,
        pass1_p_atk: f64,
        unit_p_atk: f64,
        can_repack: bool,
        target_max_hp: f64,
        engaged: bool,
        minimum: f64,
        vitals: &VitalsOverride,
        precomputed_channels: Option<&[Vec<AttackChannel>]>,
    ) -> SoloSurvivalOut {
        let size_f = if pull_size > 1.0 { pull_size } else { 1.0 };
        let eff_init_pack = if init_pack > 0.0 {
            init_pack
        } else if size_f > 1.0 {
            pack_factor(size_f, 0.0)
        } else {
            1.0
        };

        // 1. Optional EncounterReadiness potion-line guard (`BotEncounterReadiness.js:72-75`).
        if vitals.check_potion_line {
            for (i, p) in self.profiles.iter().enumerate() {
                if !self.is_profile_active(i, vitals) {
                    continue;
                }
                if !p.servitor && p.solo_damage_receiver {
                    let hp = self.effective_owner_hp(p, vitals);
                    if hp <= 0.0 {
                        return SoloSurvivalOut {
                            potion_line_fail: true,
                            survival_ratio_null: false,
                            eligible: false,
                            ready: false,
                            survival_ratio: 0.0,
                            area_share: 0.0,
                            seconds: 0.0,
                            fight_seconds: 0.0,
                        };
                    }
                }
            }
        }

        // 2. Survival preconditions (`BotTargetMatchup.js:511-514`).
        // Pass 1 always checks and evaluates `target.pAtk` (`pass1_p_atk`) directly;
        // `unit_p_atk * new_pack` is only applied on Pass 2 repack.
        let mut active_count = 0usize;
        let mut has_receiver = false;
        let mut receivers_ok = true;
        let mut cast_sec = 0.0_f64;
        for (i, p) in self.profiles.iter().enumerate() {
            if !self.is_profile_active(i, vitals) {
                continue;
            }
            active_count += 1;
            if !p.servitor && p.solo_damage_receiver {
                has_receiver = true;
                let hp = self.effective_owner_hp(p, vitals);
                if !p.survival_known || !(hp > 0.0) || !(p.p_def > 0.0) {
                    receivers_ok = false;
                }
            }
            let c_sec = if p.servitor {
                match vitals.pet {
                    PetOverride::OverrideFirst {
                        summon_cast_sec, ..
                    } if summon_cast_sec.is_finite() => summon_cast_sec.max(0.0),
                    _ => p.summon_cast_sec,
                }
            } else {
                p.summon_cast_sec
            };
            if c_sec > cast_sec {
                cast_sec = c_sec;
            }
        }
        if !has_receiver || !receivers_ok || !(target_max_hp > 0.0) || !(pass1_p_atk > 0.0) {
            return SoloSurvivalOut {
                potion_line_fail: false,
                survival_ratio_null: true,
                eligible: true,
                ready: true,
                survival_ratio: f64::NAN,
                area_share: 0.0,
                seconds: f64::NAN,
                fight_seconds: f64::NAN,
            };
        }

        let opening_sec = if engaged {
            0.0
        } else if let Some(rec_idx) = self.first_receiver_idx {
            opening_ms(&self.profiles[rec_idx], npc) / 1000.0
        } else {
            0.0
        };

        let active_pair = if active_count == 2 {
            self.pair.filter(|&(o, pet)| {
                self.is_profile_active(o, vitals) && self.is_profile_active(pet, vitals)
            })
        } else {
            None
        };

        // 3. Build per-profile filtered solo channels once (shared across initial + repack pass).
        let mut solo_lists: Vec<Vec<AttackChannel>> = Vec::with_capacity(self.profiles.len());
        let mut ch_tmp: Vec<AttackChannel> = Vec::new();
        for (i, p) in self.profiles.iter().enumerate() {
            if !self.is_profile_active(i, vitals) {
                solo_lists.push(Vec::new());
                continue;
            }
            if let Some(custom) = precomputed_channels {
                let slice = custom.get(i).map(|v| v.as_slice()).unwrap_or(&[]);
                solo_lists.push(filter_solo_channels(p, slice));
            } else {
                ch_tmp.clear();
                let spendable_mp = self.effective_spendable_mp(p, vitals);
                compute_channels_with_mp(p, npc, size_f, spendable_mp, &mut ch_tmp);
                solo_lists.push(filter_solo_channels(p, &ch_tmp));
            }
        }

        let plan_with_pack = |pack: f64, view_p_atk: f64| -> (f64, f64, Vec<Vec<DamageCurve>>, f64) {
            let (side_total, side_pet) =
                self.side_lifetime_vitals(npc, view_p_atk, pack, opening_sec, vitals);
            let seconds = (side_total - cast_sec).max(0.0);
            let pet_seconds = (side_pet - cast_sec).max(0.0);

            let mut damage = 0.0_f64;
            let mut area = 0.0_f64;
            let mut pet_dealt = 0.0_f64;
            let mut curves: Vec<Vec<DamageCurve>> = Vec::with_capacity(active_count);

            let order_len = if active_pair.is_some() {
                2
            } else {
                self.profiles.len()
            };
            for step in 0..order_len {
                let index = match active_pair {
                    Some((owner_i, pet_i)) => {
                        if step == 0 {
                            pet_i
                        } else {
                            owner_i
                        }
                    }
                    None => step,
                };
                if !self.is_profile_active(index, vitals) {
                    continue;
                }
                let on_pet = matches!(active_pair, Some((_, pet_i)) if pet_i == index);
                let owner_of_pet = matches!(active_pair, Some((owner_i, _)) if owner_i == index);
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

        let (mut damage, mut seconds, mut curves, mut area_share) =
            plan_with_pack(eff_init_pack, pass1_p_atk);
        if area_share > 0.0 && size_f > 1.0 && can_repack {
            let new_pack = pack_factor(size_f, area_share);
            if new_pack != eff_init_pack {
                let res = plan_with_pack(new_pack, unit_p_atk * new_pack);
                damage = res.0;
                seconds = res.1;
                curves = res.2;
                area_share = res.3;
            }
        }

        let survival_ratio = damage / target_max_hp;
        let eligible = survival_ratio >= minimum;
        let fight_seconds = if survival_ratio >= 1.0 {
            deal_seconds(&curves, target_max_hp, seconds)
        } else {
            seconds
        };
        let ready = if !(survival_ratio >= 1.0) {
            false
        } else if !seconds.is_finite() {
            true
        } else {
            let fight = if fight_seconds.is_finite() {
                fight_seconds
            } else {
                seconds / survival_ratio
            };
            seconds >= fight * (1.0 + fight / FIGHT_MARGIN_SECONDS) + SPARE_SECONDS
        };
        SoloSurvivalOut {
            potion_line_fail: false,
            survival_ratio_null: false,
            eligible,
            ready,
            survival_ratio,
            area_share,
            seconds,
            fight_seconds,
        }
    }

    fn side_lifetime_vitals(
        &self,
        npc: &NpcRecord,
        view_p_atk: f64,
        pack: f64,
        opening: f64,
        vitals: &VitalsOverride,
    ) -> (f64, f64) {
        let mut pets = 0.0_f64;
        let mut owner = 0.0_f64;
        for (i, p) in self.profiles.iter().enumerate() {
            if !self.is_profile_active(i, vitals) {
                continue;
            }
            if p.servitor {
                if p.max_hp > 0.0 && p.p_def > 0.0 {
                    let inc = incoming_per_second(npc, view_p_atk, pack, p);
                    let (pet_hp, owner_mp) = match vitals.pet {
                        PetOverride::OverrideFirst {
                            hp,
                            owner_mp,
                            ..
                        } => {
                            let h = if hp.is_finite() {
                                js_min(p.max_hp, hp)
                            } else {
                                p.max_hp
                            };
                            let omp = if !owner_mp.is_nan() {
                                owner_mp
                            } else {
                                p.pet_sustain.as_ref().map(|s| s.owner_mp).unwrap_or(0.0)
                            };
                            (h, omp)
                        }
                        _ => (
                            p.hp_effective,
                            p.pet_sustain.as_ref().map(|s| s.owner_mp).unwrap_or(0.0),
                        ),
                    };
                    pets += healed_lifetime(pet_hp, inc, p.pet_sustain.as_ref(), owner_mp);
                }
            } else if p.solo_damage_receiver {
                let hp = self.effective_owner_hp(p, vitals);
                let inc = incoming_per_second(npc, view_p_atk, pack, p);
                let life = hp / inc;
                owner = js_max(owner, life);
            }
        }
        (pets + owner + opening, pets)
    }

    fn side_lifetime(
        &self,
        npc: &NpcRecord,
        view_p_atk: f64,
        pack: f64,
        opening: f64,
        use_whole_bar_owner_hp: bool,
    ) -> (f64, f64) {
        let vitals = if use_whole_bar_owner_hp {
            VitalsOverride::whole_bar()
        } else {
            VitalsOverride::full()
        };
        self.side_lifetime_vitals(npc, view_p_atk, pack, opening, &vitals)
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
        let view = catalog.read_view();
        let n = pull_sizes.len().min(pull_parts.len()).min(out_allowed.len());
        let mut efficiency = 0.0_f64;
        let mut share = 0.0_f64;
        let mut known = false;
        for i in 0..n {
            let v = self.npc_verdict_with_view(
                &view,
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
        let view = catalog.read_view();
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
                let v = self.npc_verdict_with_view(&view, self_id, size, solo_safety, max_target_level);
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
        let view = catalog.read_view();
        let self_id = rec.entry_self_ids[entry_idx];
        let p_start = rec.entry_pull_starts[entry_idx] as usize;
        let p_len = rec.entry_pull_lens[entry_idx] as usize;
        let mut share = 0.0_f64;
        let mut known = false;
        for p_off in 0..p_len {
            let idx = p_start + p_off;
            let size = rec.pull_sizes[idx] as u64;
            let part = rec.pull_parts[idx];
            let v = self.npc_verdict_with_view(&view, self_id, size, solo_safety, max_target_level);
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
        let view = catalog.read_view();
        let mut total = 0.0_f64;
        let mut safe = 0.0_f64;
        for i in 0..entry_self_ids.len() {
            let self_id = entry_self_ids[i];
            let allowed = self.species_upper_bound(&view, self_id);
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

    fn species_upper_bound(&mut self, view: &NpcCatalogView<'_>, self_id: u32) -> Option<bool> {
        if let Some(&cached) = self.upper_bound_cache.get(&self_id) {
            return cached;
        }
        let Some(npc) = view.get(self_id) else {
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
        crit_damage_mul: npc.crit_damage_mul,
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

/// Exact `BotTargetMatchup.channels(profile, target)` (`BotTargetMatchup.js:268-352`),
/// parameterized by effective spendable MP so compiled profile sets evaluate dynamic vitals
/// without re-compiling.
fn compute_channels_with_mp(
    profile: &AttackerProfile,
    npc: &NpcRecord,
    pull_size: f64,
    spendable_mp: f64,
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
        if profile.max_mp > 0.0 && sk.mp_cost > spendable_mp {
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
        let mp_casts = if sk.mp_cost > 0.0 {
            (spendable_mp / sk.mp_cost).floor()
        } else {
            f64::INFINITY
        };
        let damage_budget = if mp_casts.is_infinite() {
            f64::INFINITY
        } else {
            mp_casts * hit_damage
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
        assert!((calc_dex_mod(10.0) - 0.92).abs() < 1e-12);
        assert!((calc_dex_mod(20.0) - 1.01).abs() < 1e-12);
        assert!((calc_dex_mod(21.0) - 1.01).abs() < 1e-12);
        assert!((calc_dex_mod(30.0) - 1.10).abs() < 1e-12);
        assert!((expected_hit_chance(100.0, 100.0) - 0.9084615384615383).abs() < 1e-12);
        assert!((expected_hit_chance(80.0, 100.0) - 0.5085375171909481).abs() < 1e-12);
        assert_eq!(expected_hit_chance(500.0, 100.0), 0.98);
        assert_eq!(expected_hit_chance(10.0, 500.0), 0.30);
        // Continuity across negative, zero, and fractional inputs near the 0.30 floor.
        assert_eq!(expected_hit_chance(0.0, 23.595812471552115), 0.30);
        assert_eq!(expected_hit_chance(-10.0, 13.5), 0.30);
        assert_eq!(expected_hit_chance(0.0, 23.02), 0.30);
        let just_above = expected_hit_chance(0.0, 23.01);
        assert!(just_above > 0.30 && just_above < 0.301);
        assert!((expected_hit_chance(0.0, 23.013) - expected_hit_chance(0.0, 23.014)).abs() < 0.001);
        assert_eq!(expected_hit_chance(1e308, -1e308), 0.98);
        assert_eq!(expected_hit_chance(-1e308, 1e308), 0.30);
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
                crit_damage_mul: 1.0,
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
            max_mp: 400.0,
            mp_reserve: 0.0,
            default_spendable_mp: 400.0,
            potion_line_hp: 400.0,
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
            crit_damage_mul: 1.0,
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
            max_mp: 400.0,
            mp_reserve: 0.0,
            default_spendable_mp: 400.0,
            potion_line_hp: 0.0,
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

    #[test]
    fn dynamic_vitals_potion_line_mp_budget_pet_override_and_custom_channels() {
        let mut cat = NpcCatalog::new();
        let npc = NpcRecord {
            huntable: true,
            level: 40.0,
            max_hp: 1500.0,
            p_atk: 120.0,
            m_atk: 50.0,
            p_def: 150.0,
            base_p_def: 150.0,
            m_def: 120.0,
            base_m_def: 120.0,
            eff_base_p_def: 150.0,
            eff_base_m_def: 120.0,
            p_def_ratio: 1.0,
            m_def_ratio: 1.0,
            accur: 80.0,
            evasion: 75.0,
            crit_rate: 40.0,
            crit_damage_mul: 1.0,
            m_crit_rate: 5.0,
            dex: 30.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            atk_radius: 40.0,
            run_spd: 120.0,
            melee_ms: 1200.0,
            melee_only: true,
            is_bow: false,
            undead: false,
            race_idx: 0,
            mob_weapon_vuln_idx: 0,
            vuln: [1.0; NUM_VULNS],
            max_vuln: 1.0,
            skills: Vec::new(),
        };
        cat.register(20050, npc.clone());
        let base_view = CombatView {
            p_atk: 100.0,
            p_atk_rnd: 10.0,
            m_atk: 250.0,
            crit_rate: 40.0,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            m_crit_rate: 8.0,
            p_def: 200.0,
            m_def: 200.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            dex: 30.0,
        };
        let nuke = BotAttackSkill {
            magic: true,
            blow: false,
            area: false,
            undead_only: false,
            soulshot: false,
            spiritshot: true,
            blessed_spiritshot: false,
            rolls_magic_level: false,
            vuln_idx: 0,
            power: 65.0,
            skill_crit_rate: 0.0,
            blow_land_chance: 1.0,
            magic_level: 40.0,
            level_depend: 0.0,
            delay_ms: 1500.0,
            reuse_sec: 1.5,
            mp_cost: 40.0,
            solo_score: f64::NAN,
        };
        let mage = AttackerProfile {
            level: 40.0,
            max_hp: 1000.0,
            whole_bar_max_hp: 650.0,
            hp_effective: 1000.0,
            p_def: 200.0,
            m_def: 200.0,
            accur: 80.0,
            evasion: 75.0,
            attacker: base_view,
            defender: base_view,
            normal_swing_ms: 1200.0,
            normal_soulshot: false,
            is_bow: false,
            is_mage: true,
            servitor: false,
            solo_damage_receiver: true,
            survival_known: true,
            sits_for_mana_normal_only: false,
            has_solo_attack_scores: false,
            in_whole_bar: true,
            weapon_vuln_idx: 0,
            attack_reach: 600.0,
            summon_cast_sec: 0.0,
            reflect_dam: 0.0,
            pet_sustain: None,
            attacker_bonus: [1.0; NUM_BONUSES],
            defender_vuln: [1.0; NUM_VULNS],
            max_mp: 600.0,
            mp_reserve: 100.0,
            default_spendable_mp: 500.0,
            potion_line_hp: 350.0,
            skills: vec![nuke],
        };
        let pet = AttackerProfile {
            level: 40.0,
            max_hp: 2000.0,
            whole_bar_max_hp: 2000.0,
            hp_effective: 2000.0,
            p_def: 220.0,
            m_def: 200.0,
            accur: 85.0,
            evasion: 80.0,
            attacker: CombatView { p_atk: 260.0, ..base_view },
            defender: CombatView { p_def: 220.0, ..base_view },
            normal_swing_ms: 1000.0,
            normal_soulshot: false,
            is_bow: false,
            is_mage: false,
            servitor: true,
            solo_damage_receiver: false,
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
            max_mp: 0.0,
            mp_reserve: 0.0,
            default_spendable_mp: 0.0,
            potion_line_hp: 0.0,
            skills: Vec::new(),
        };
        let pset = CompiledProfileSet::new(vec![mage, pet], Some((0, 1))).expect("valid");

        // 1. Below potion line (350 HP) fails readiness immediately.
        let v_low_hp = VitalsOverride {
            use_whole_bar: false,
            check_potion_line: true,
            deduct_potion_line: true,
            has_owner_vitals: true,
            owner_hp: 350.0,
            owner_mp: 600.0,
            pet: PetOverride::NoPet,
        };
        let r_low = pset
            .eval_solo_survival_catalog(&cat, 20050, 1.0, f64::NAN, false, 1.0, &v_low_hp)
            .expect("known");
        assert!(r_low.potion_line_fail && !r_low.ready && r_low.survival_ratio == 0.0);

        // 2. Full HP + MP with NoPet succeeds; draining MP below mp_reserve + mp_cost (139 MP)
        // removes the nuke so the mage deals 0 damage and fails (positive + negative control).
        let v_full = VitalsOverride {
            owner_hp: 1000.0,
            owner_mp: 600.0,
            ..v_low_hp
        };
        let r_full = pset
            .eval_solo_survival_catalog(&cat, 20050, 1.0, f64::NAN, false, 1.0, &v_full)
            .expect("known");
        assert!(!r_full.potion_line_fail && r_full.eligible && r_full.survival_ratio > 1.0);

        let v_oom = VitalsOverride {
            owner_mp: 139.0,
            ..v_full
        };
        let r_oom = pset
            .eval_solo_survival_catalog(&cat, 20050, 1.0, f64::NAN, false, 1.0, &v_oom)
            .expect("known");
        assert_eq!(r_oom.survival_ratio, 0.0);
        assert!(!r_oom.ready);

        // 3. Engaged removes ranged opening time -> strictly shorter seconds.
        let r_eng = pset
            .eval_solo_survival_catalog(&cat, 20050, 1.0, f64::NAN, true, 1.0, &v_full)
            .expect("known");
        assert!(r_eng.seconds < r_full.seconds);

        // 4. Damaged target (target_max_hp_override = 300) raises survival_ratio 5x.
        let r_dmg = pset
            .eval_solo_survival_catalog(&cat, 20050, 1.0, 300.0, true, 1.0, &v_full)
            .expect("known");
        assert!((r_dmg.survival_ratio / r_eng.survival_ratio - 5.0).abs() < 1e-9);

        // 5. Pet OverrideFirst increases seconds over NoPet, and wounded pet lowers seconds vs full pet.
        let v_pet_full = VitalsOverride {
            pet: PetOverride::OverrideFirst {
                hp: 2000.0,
                owner_mp: 600.0,
                summon_cast_sec: 0.0,
            },
            ..v_full
        };
        let v_pet_hurt = VitalsOverride {
            pet: PetOverride::OverrideFirst {
                hp: 400.0,
                owner_mp: 600.0,
                summon_cast_sec: 0.0,
            },
            ..v_full
        };
        let r_pf = pset
            .eval_solo_survival_catalog(&cat, 20050, 1.0, f64::NAN, false, 1.0, &v_pet_full)
            .expect("known");
        let r_ph = pset
            .eval_solo_survival_catalog(&cat, 20050, 1.0, f64::NAN, false, 1.0, &v_pet_hurt)
            .expect("known");
        assert!(r_pf.seconds > r_ph.seconds && r_ph.seconds > r_full.seconds);

        // 6. Custom channels override works with positive & negative controls.
        let custom = vec![
            vec![AttackChannel {
                weight: 500.0,
                hit: 500.0,
                struck: 1.0,
                modifier: 1.0,
                survival_weight: 500.0,
                damage_budget: 2000.0,
                solo_score: f64::NAN,
                magic: true,
                normal: false,
                area: false,
            }],
            vec![],
        ];
        let r_custom = pset.eval_solo_survival_npc(
            &npc,
            1.0,
            1.0,
            npc.p_atk,
            npc.p_atk,
            false,
            npc.max_hp,
            false,
            1.0,
            &v_oom,
            Some(&custom),
        );
        assert!(r_custom.eligible && r_custom.survival_ratio > 1.0);
    }
}
