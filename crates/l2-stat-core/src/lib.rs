#![forbid(unsafe_code)]
//! Data-owning pure safe Rust C4 character stat accumulation and `numbersPass` engine.
//!
//! Mirrors `ColdCombatProfile.numbersPass`, `ColdCombatProfile.statSources`,
//! `ColdCombatProfile.add`, `ColdCombatProfile.multiplier`, `SkillRequirements.passiveStats`,
//! and `Formulas.js` with zero `napi-rs` coupling so this exact crate works both inside
//! Node.js (`l2-napi`) and in a future standalone Rust GameServer binary.
//!
//! Calls Lean-4-verified integer and bitmask primitives directly from `l2-stat-verified`:
//! `clamp_effective_base_stat`, `clamp_vital_index`, `clamp_magic_crit_permille`,
//! `clamp_positive_stat`, `clamp_nonneg_stat`, and `requirements_bitmask_holds`.

use l2_c4_rules_core::{
    base_stat_mod_f64, MAX_CAST_SPD, MAX_CRIT_RATE, MAX_PATK_SPD, MAX_RUN_SPD,
    STAT_CON as C4_STAT_CON, STAT_DEX as C4_STAT_DEX, STAT_INT as C4_STAT_INT,
    STAT_MEN as C4_STAT_MEN, STAT_STR as C4_STAT_STR, STAT_WIT as C4_STAT_WIT,
};
use l2_stat_verified::{
    clamp_effective_base_stat, clamp_magic_crit_permille, clamp_nonneg_stat, clamp_positive_stat,
    clamp_vital_index, requirements_bitmask_holds,
};
use std::collections::HashMap;

pub const NUM_STATS: usize = 64;
pub const MAX_DYNAMIC_STATS: usize = 2048;
pub const MAX_PASSIVES_PER_CALL: usize = 1024;
pub const MAX_EFFECT_BLOCKS_PER_CALL: usize = 1024;
pub const MAX_SITUATIONAL_BLOCKS_PER_CALL: usize = 1024;
pub const MAX_DELTAS_PER_BLOCK: usize = 128;
pub const NUMBERS_PASS_OUT_LEN: usize = 20;
pub const NUMBERS_PASS_TERMS_LEN: usize = 31;
pub const COMBAT_STATS_OFFSET: usize = 40;
pub const COMBAT_STATS_LEN: usize = 24;

pub const POS_FRONT: u8 = 1;
pub const POS_SIDE: u8 = 2;
pub const POS_BEHIND: u8 = 3;

// Stat IDs 0..40: `numbersPass` + `powerTerms`
pub const STAT_STR: usize = 0;
pub const STAT_DEX: usize = 1;
pub const STAT_CON: usize = 2;
pub const STAT_INT: usize = 3;
pub const STAT_WIT: usize = 4;
pub const STAT_MEN: usize = 5;
pub const STAT_STR_MUL: usize = 6;
pub const STAT_DEX_MUL: usize = 7;
pub const STAT_CON_MUL: usize = 8;
pub const STAT_INT_MUL: usize = 9;
pub const STAT_WIT_MUL: usize = 10;
pub const STAT_MEN_MUL: usize = 11;
pub const STAT_PATK_MUL: usize = 12;
pub const STAT_PATK_ADD: usize = 13;
pub const STAT_MATK_MUL: usize = 14;
pub const STAT_MATK_ADD: usize = 15;
pub const STAT_PDEF_MUL: usize = 16;
pub const STAT_PDEF_ADD: usize = 17;
pub const STAT_MDEF_MUL: usize = 18;
pub const STAT_MDEF_ADD: usize = 19;
pub const STAT_MAXHP_MUL: usize = 20;
pub const STAT_MAXHP_ADD: usize = 21;
pub const STAT_MAXMP_MUL: usize = 22;
pub const STAT_MAXMP_ADD: usize = 23;
pub const STAT_MAXCP_MUL: usize = 24;
pub const STAT_MAXCP_ADD: usize = 25;
pub const STAT_REG_CP: usize = 26;
pub const STAT_PATK_SPD_MUL: usize = 27;
pub const STAT_CAST_SPD_MUL: usize = 28;
pub const STAT_ACCUR_ADD: usize = 29;
pub const STAT_EVASION_ADD: usize = 30;
pub const STAT_EVASION_MUL: usize = 31;
pub const STAT_CRIT_MUL: usize = 32;
pub const STAT_CRIT_ADD: usize = 33;
pub const STAT_MCRIT_MUL: usize = 34;
pub const STAT_MCRIT_ADD: usize = 35;
pub const STAT_MAXLOAD_MUL: usize = 36;
pub const STAT_MAXLOAD_ADD: usize = 37;
pub const STAT_RUNSPD_ADD: usize = 38;
pub const STAT_RUNSPD_MUL: usize = 39;

// Stat IDs 40..64: Hit / Shield / Matchup / Vulnerability stats
pub const STAT_PCRIT_DMG_MUL: usize = 40;
pub const STAT_PCRIT_DMG_ADD: usize = 41;
pub const STAT_SDEF_MUL: usize = 42;
pub const STAT_SDEF_ADD: usize = 43;
pub const STAT_RSHLD_MUL: usize = 44;
pub const STAT_REFLECT_DAM: usize = 45;
pub const STAT_BLOW_RATE_MUL: usize = 46;
pub const STAT_PATK_UNDEAD_MUL: usize = 47;
// 48..55: race bonuses (`pAtk-animals` .. `pAtk-plants`)
// 55..64: damage vulns (`bowWpnVuln` .. `darkVuln`)

/// `true` iff stat ID is multiplicative (initial value `1.0`), `false` iff additive (`0.0`).
pub const IS_MUL_STAT: [bool; NUM_STATS] = [
    false, false, false, false, false, false, // 0..6: STR..MEN
    true, true, true, true, true, true, // 6..12: STRMul..MENMul
    true, false, // 12..14: pAtkMul, pAtkAdd
    true, false, // 14..16: mAtkMul, mAtkAdd
    true, false, // 16..18: pDefMul, pDefAdd
    true, false, // 18..20: mDefMul, mDefAdd
    true, false, // 20..22: maxHpMul, maxHpAdd
    true, false, // 22..24: maxMpMul, maxMpAdd
    true, false, // 24..26: maxCpMul, maxCpAdd
    true,  // 26: regCp
    true, true, // 27..29: pAtkSpdMul, castSpdMul
    false, false, true, // 29..32: pAccuracyCombatAdd, pEvasionRateAdd, pEvasionMul
    true, false, // 32..34: pCritRateMul, pCritRateAdd
    true, false, // 34..36: mCritRateMul, mCritRateAdd
    true, false, // 36..38: maxLoadMul, maxLoad
    false, true, // 38..40: runSpdAdd, runSpdMul
    true, false, // 40..42: pCritDamageMul, pCritDamageAdd
    true, false, true, // 42..45: sDefMul, sDefAdd, rShldMul
    false, true, // 45..47: reflectDam, blowRateMul
    true, true, true, true, true, true, true, true, // 47..55: undead + 7 races
    true, true, true, true, true, true, true, true, true, // 55..64: 9 vulns
];

// Condition bitflags mirroring `SkillRequirements.conditionMet` across both hot
// `EffectStats` and cold `ColdCombatProfile` (cold uses hp=1, maxHp=1, moving=false, walking=false).
pub const COND_ALWAYS_FALSE: u32 = 1;
pub const COND_REQ_SEATED_TRUE: u32 = 2;
pub const COND_REQ_SEATED_FALSE: u32 = 4;
pub const COND_REQ_NIGHT_TRUE: u32 = 8;
pub const COND_REQ_NIGHT_FALSE: u32 = 16;
pub const COND_REQ_MOVING_TRUE: u32 = 32;
pub const COND_REQ_MOVING_FALSE: u32 = 64;
pub const COND_REQ_WALKING_TRUE: u32 = 128;
pub const COND_REQ_WALKING_FALSE: u32 = 256;
pub const COND_REQ_HP_PCT_AT_MOST: u32 = 512;

// Watched situation bits reported by `eval_actor_stats` so callers know which
// situation fields any effect or passive on the actor inspects.
pub const WATCH_SEATED: u32 = 1;
pub const WATCH_NIGHT: u32 = 2;
pub const WATCH_MOVING: u32 = 4;
pub const WATCH_WALKING: u32 = 8;
pub const WATCH_HP: u32 = 16;

#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4503599627370496.0 {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        let r = f + 1.0;
        if r == 0.0 && x < 0.0 {
            -0.0
        } else {
            r
        }
    } else {
        f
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
fn sqrt_or_0(v: f64) -> f64 {
    let s = v.sqrt();
    if s.is_finite() && s != 0.0 {
        s
    } else {
        0.0
    }
}

#[inline]
fn clamp_i64_pos(v: f64) -> f64 {
    if v.is_finite() && v >= (i64::MIN as f64) && v < (i64::MAX as f64) && v.fract() == 0.0 {
        clamp_positive_stat(v as i64) as f64
    } else {
        js_max(1.0, v)
    }
}

#[inline]
fn clamp_i64_nonneg(v: f64) -> f64 {
    if v.is_finite() && v >= (i64::MIN as f64) && v < (i64::MAX as f64) && v.fract() == 0.0 {
        clamp_nonneg_stat(v as i64) as f64
    } else {
        js_max(0.0, v)
    }
}

#[inline]
fn clamp_magic_crit_f64(v: f64) -> f64 {
    if v.is_finite() && v >= (i64::MIN as f64) && v < (i64::MAX as f64) && v.fract() == 0.0 {
        clamp_magic_crit_permille(v as i64) as f64
    } else {
        js_min(300.0, js_max(0.0, v))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct StatDelta {
    pub stat_id: u16,
    pub value: f64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RuleGuard {
    pub cond_flags: u32,
    pub req_flags: u32,
    pub req_weapon: u32,
    pub req_armor_all: u32,
    pub req_armor_any: u32,
    pub excl_armor: u32,
    pub req_set: u32,
    pub excl_set: u32,
    pub hp_pct_at_most: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct GearSituation {
    pub weapon_bit: u32,
    pub armor_mask: u32,
    pub set_bit: u32,
    pub has_shield: bool,
    pub seated: bool,
    pub is_night: bool,
    pub moving: bool,
    pub walking: bool,
    pub hp: f64,
    pub max_hp: f64,
}

impl GearSituation {
    /// Cold-simulation situation matching `ColdCombatProfile.statSources`
    /// (`hp = 1, maxHp = 1, moving = false, walking = false`).
    #[inline]
    pub fn cold(
        weapon_bit: u32,
        armor_mask: u32,
        set_bit: u32,
        has_shield: bool,
        seated: bool,
        is_night: bool,
    ) -> Self {
        Self {
            weapon_bit,
            armor_mask,
            set_bit,
            has_shield,
            seated,
            is_night,
            moving: false,
            walking: false,
            hp: 1.0,
            max_hp: 1.0,
        }
    }
}

impl RuleGuard {
    #[inline]
    pub fn watched_cond_bits(&self) -> u32 {
        let mut mask = 0u32;
        if (self.cond_flags & (COND_REQ_SEATED_TRUE | COND_REQ_SEATED_FALSE)) != 0 {
            mask |= WATCH_SEATED;
        }
        if (self.cond_flags & (COND_REQ_NIGHT_TRUE | COND_REQ_NIGHT_FALSE)) != 0 {
            mask |= WATCH_NIGHT;
        }
        if (self.cond_flags & (COND_REQ_MOVING_TRUE | COND_REQ_MOVING_FALSE)) != 0 {
            mask |= WATCH_MOVING;
        }
        if (self.cond_flags & (COND_REQ_WALKING_TRUE | COND_REQ_WALKING_FALSE)) != 0 {
            mask |= WATCH_WALKING;
        }
        if (self.cond_flags & COND_REQ_HP_PCT_AT_MOST) != 0 {
            mask |= WATCH_HP;
        }
        mask
    }

    #[inline]
    pub fn watched_gear_bits(&self) -> u32 {
        self.req_flags
    }

    #[inline]
    pub fn holds(&self, g: &GearSituation) -> bool {
        if self.cond_flags != 0 {
            if (self.cond_flags & COND_ALWAYS_FALSE) != 0 {
                return false;
            }
            if (self.cond_flags & COND_REQ_HP_PCT_AT_MOST) != 0
                && (g.max_hp == 0.0
                    || g.max_hp.is_nan()
                    || g.hp > (g.max_hp * self.hp_pct_at_most) / 100.0)
            {
                return false;
            }
            if (self.cond_flags & COND_REQ_MOVING_TRUE) != 0 && !g.moving {
                return false;
            }
            if (self.cond_flags & COND_REQ_MOVING_FALSE) != 0 && g.moving {
                return false;
            }
            if (self.cond_flags & COND_REQ_WALKING_TRUE) != 0 && !g.walking {
                return false;
            }
            if (self.cond_flags & COND_REQ_WALKING_FALSE) != 0 && g.walking {
                return false;
            }
            if (self.cond_flags & COND_REQ_SEATED_TRUE) != 0 && !g.seated {
                return false;
            }
            if (self.cond_flags & COND_REQ_SEATED_FALSE) != 0 && g.seated {
                return false;
            }
            if (self.cond_flags & COND_REQ_NIGHT_TRUE) != 0 && !g.is_night {
                return false;
            }
            if (self.cond_flags & COND_REQ_NIGHT_FALSE) != 0 && g.is_night {
                return false;
            }
        }
        requirements_bitmask_holds(
            self.req_flags,
            self.req_weapon,
            self.req_armor_all,
            self.req_armor_any,
            self.excl_armor,
            self.req_set,
            self.excl_set,
            g.weapon_bit,
            g.armor_mask,
            g.set_bit,
            g.has_shield,
        )
    }
}

#[derive(Debug, Clone)]
pub struct ConditionalBlock {
    pub guard: RuleGuard,
    pub deltas: Vec<StatDelta>,
}

#[derive(Debug, Clone)]
pub struct PassiveSpec {
    pub top_guard: RuleGuard,
    pub base_deltas: Vec<StatDelta>,
    pub conditional_blocks: Vec<ConditionalBlock>,
    pub watched_cond_mask: u32,
    pub watched_gear_mask: u32,
}

impl PassiveSpec {
    pub fn new(
        top_guard: RuleGuard,
        base_deltas: Vec<StatDelta>,
        conditional_blocks: Vec<ConditionalBlock>,
    ) -> Self {
        let mut watched_cond_mask = top_guard.watched_cond_bits();
        let mut watched_gear_mask = top_guard.watched_gear_bits();
        for cb in &conditional_blocks {
            watched_cond_mask |= cb.guard.watched_cond_bits();
            watched_gear_mask |= cb.guard.watched_gear_bits();
        }
        Self {
            top_guard,
            base_deltas,
            conditional_blocks,
            watched_cond_mask,
            watched_gear_mask,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClassVitals {
    pub hp: Vec<f64>,
    pub mp: Vec<f64>,
    pub cp: Vec<f64>,
}

#[derive(Debug, Clone, Copy)]
pub struct EffectBlockSlice {
    pub guard: RuleGuard,
    pub delta_start: usize,
    pub delta_len: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct SituationalBlockSlice {
    pub position: u8,
    pub guard: RuleGuard,
    pub delta_start: usize,
    pub delta_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorStatsOutputMeta {
    pub normal_count: usize,
    pub sit_count: usize,
    pub watched_cond_mask: u32,
    pub watched_gear_mask: u32,
    pub overflow_normal: bool,
    pub overflow_sit: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct NumbersPassInput<'a> {
    pub class_id: u32,
    pub level: f64,
    pub has_weapon: bool,
    pub gear: GearSituation,
    /// `[str, dex, con, int, wit, men]` (already finite/defaulted to 1)
    pub base_stats: [f64; 6],
    /// `[pAtk, mAtk, pDef, mDef, atkSpd, accur, evasion, critical, bonusMp, classRunSpd]`
    /// (already resolved via `number(equipment.x, number(base.x))` and `number(classTemplate.speed?.run)`)
    pub raw_combat: [f64; 10],
    pub effect_blocks: &'a [EffectBlockSlice],
    pub effect_delta_ids: &'a [u16],
    pub effect_delta_vals: &'a [f64],
    /// Flat `(self_id, level)` passive pairs
    pub passive_ids: &'a [u32],
    pub passive_levels: &'a [u32],
}

/// Per-worker static catalog of C4 class vitals, revitalize curves, and resolved passive skills.
pub struct StatCatalog {
    class_vitals: HashMap<u32, ClassVitals>,
    revitalize_hp: Vec<f64>,
    passives: HashMap<u64, PassiveSpec>,
    // Generation-stamped sparse scratch for O(touched) `eval_actor_stats` with zero per-call allocs.
    scratch_gen: u32,
    touched_gen: Vec<u32>,
    touched_slot: Vec<u16>,
    touched_ids: Vec<u16>,
    touched_adds: Vec<f64>,
    touched_muls: Vec<f64>,
    sit_entries: Vec<(u8, u16, f64)>,
}

impl Default for StatCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl StatCatalog {
    pub fn new() -> Self {
        Self {
            class_vitals: HashMap::with_capacity(128),
            revitalize_hp: Vec::new(),
            passives: HashMap::with_capacity(2048),
            scratch_gen: 0,
            touched_gen: vec![0u32; MAX_DYNAMIC_STATS],
            touched_slot: vec![0u16; MAX_DYNAMIC_STATS],
            touched_ids: Vec::with_capacity(64),
            touched_adds: Vec::with_capacity(64),
            touched_muls: Vec::with_capacity(64),
            sit_entries: Vec::with_capacity(8),
        }
    }

    pub fn set_revitalize_hp(&mut self, values: Vec<f64>) {
        self.revitalize_hp = values;
    }

    pub fn register_class(&mut self, class_id: u32, vitals: ClassVitals) {
        self.class_vitals.insert(class_id, vitals);
    }

    #[inline]
    pub fn passive_key(self_id: u32, level: u32) -> u64 {
        ((self_id as u64) << 32) | (level as u64)
    }

    pub fn register_passive(&mut self, self_id: u32, level: u32, spec: PassiveSpec) {
        self.passives.insert(Self::passive_key(self_id, level), spec);
    }

    pub fn has_passive(&self, self_id: u32, level: u32) -> bool {
        self.passives.contains_key(&Self::passive_key(self_id, level))
    }

    pub fn passive_count(&self) -> usize {
        self.passives.len()
    }

    #[inline]
    fn init_acc() -> [f64; NUM_STATS] {
        let mut acc = [0.0_f64; NUM_STATS];
        let mut i = 0;
        while i < NUM_STATS {
            if IS_MUL_STAT[i] {
                acc[i] = 1.0;
            }
            i += 1;
        }
        acc
    }

    #[inline]
    fn apply_delta(acc: &mut [f64; NUM_STATS], stat_id: u16, value: f64) {
        let idx = stat_id as usize;
        if idx < NUM_STATS && value.is_finite() {
            if IS_MUL_STAT[idx] {
                acc[idx] *= value;
            } else {
                acc[idx] += value;
            }
        }
    }

    fn accumulate(
        &self,
        gear: &GearSituation,
        effect_blocks: &[EffectBlockSlice],
        effect_delta_ids: &[u16],
        effect_delta_vals: &[f64],
        passive_ids: &[u32],
        passive_levels: &[u32],
    ) -> Result<[f64; NUM_STATS], &'static str> {
        if effect_blocks.len() > MAX_EFFECT_BLOCKS_PER_CALL {
            return Err("effect_blocks exceeds MAX_EFFECT_BLOCKS_PER_CALL");
        }
        if passive_ids.len() > MAX_PASSIVES_PER_CALL || passive_ids.len() != passive_levels.len() {
            return Err("invalid passive array length");
        }
        let mut acc = Self::init_acc();

        // 1. Active effects first (preserving exact `ColdCombatProfile.statSources` order).
        for blk in effect_blocks {
            if blk.delta_len > MAX_DELTAS_PER_BLOCK {
                return Err("effect block delta_len exceeds MAX_DELTAS_PER_BLOCK");
            }
            if !blk.guard.holds(gear) {
                continue;
            }
            let end = blk
                .delta_start
                .checked_add(blk.delta_len)
                .ok_or("effect delta range overflow")?;
            if end > effect_delta_ids.len() || end > effect_delta_vals.len() {
                return Err("effect delta range out of bounds");
            }
            for i in blk.delta_start..end {
                Self::apply_delta(&mut acc, effect_delta_ids[i], effect_delta_vals[i]);
            }
        }

        // 2. Passive skills second (in exact `profile.skills` order).
        for i in 0..passive_ids.len() {
            let key = Self::passive_key(passive_ids[i], passive_levels[i]);
            let Some(spec) = self.passives.get(&key) else {
                return Err("unregistered passive skill");
            };
            if !spec.top_guard.holds(gear) {
                continue;
            }
            for d in &spec.base_deltas {
                Self::apply_delta(&mut acc, d.stat_id, d.value);
            }
            for cb in &spec.conditional_blocks {
                if cb.guard.holds(gear) {
                    for d in &cb.deltas {
                        Self::apply_delta(&mut acc, d.stat_id, d.value);
                    }
                }
            }
        }
        Ok(acc)
    }

    #[inline]
    fn class_vital(&self, class_id: u32, level: f64) -> (&ClassVitals, usize, usize, usize) {
        let vitals = self
            .class_vitals
            .get(&class_id)
            .or_else(|| self.class_vitals.get(&0));
        let v = match vitals {
            Some(row) => row,
            None => unreachable!("caller checks default class 0 registered"),
        };
        let lv_floor = if level.is_finite() && level != 0.0 {
            level.floor()
        } else {
            1.0
        };
        let lv_i64 = if lv_floor < 1.0 {
            1i64
        } else if lv_floor > (i64::MAX as f64) {
            i64::MAX
        } else {
            lv_floor as i64
        };
        let hp_i = clamp_vital_index(lv_i64, v.hp.len() as u64) as usize;
        let mp_i = clamp_vital_index(lv_i64, v.mp.len() as u64) as usize;
        let cp_i = clamp_vital_index(lv_i64, v.cp.len() as u64) as usize;
        (v, hp_i, mp_i, cp_i)
    }

    /// Evaluates the full `ColdCombatProfile.numbersPass` and writes 20 f64 outputs to `out`:
    /// `[0] maxLoad, [1] maxCp, [2] cpRegen, [3] maxHp, [4] maxMp, [5] pAtk, [6] mAtk,
    ///  [7] pDef, [8] mDef, [9] accur, [10] evasion, [11] critical, [12] mCritRate,
    ///  [13] atkSpd, [14] castSpd, [15] con, [16] men, [17] str, [18] dex, [19] runSpd`.
    pub fn eval_numbers_pass(
        &self,
        input: &NumbersPassInput<'_>,
        out: &mut [f64],
    ) -> Result<(), &'static str> {
        if out.len() < NUMBERS_PASS_OUT_LEN {
            return Err("out buffer too small");
        }
        let default_v = self
            .class_vitals
            .get(&input.class_id)
            .or_else(|| self.class_vitals.get(&0))
            .ok_or("class vitals not initialized")?;
        if default_v.hp.is_empty() || default_v.mp.is_empty() || default_v.cp.is_empty() {
            return Err("empty class vital table");
        }

        let acc = self.accumulate(
            &input.gear,
            input.effect_blocks,
            input.effect_delta_ids,
            input.effect_delta_vals,
            input.passive_ids,
            input.passive_levels,
        )?;

        // Effective base stats (`STR, DEX, CON, INT, WIT, MEN`)
        let mut eff = [1.0_f64; 6];
        for i in 0..6 {
            let raw = js_round((input.base_stats[i] + acc[i]) * acc[6 + i]);
            eff[i] = if raw.is_finite() && raw >= (i64::MIN as f64) && raw < (i64::MAX as f64) {
                clamp_effective_base_stat(raw as i64) as f64
            } else {
                js_max(1.0, raw)
            };
        }
        let eff_str = eff[0];
        let eff_dex = eff[1];
        let eff_con = eff[2];
        let eff_int = eff[3];
        let eff_wit = eff[4];
        let eff_men = eff[5];

        let str_mod = base_stat_mod_f64(C4_STAT_STR, eff_str);
        let dex_mod = base_stat_mod_f64(C4_STAT_DEX, eff_dex);
        let con_mod = base_stat_mod_f64(C4_STAT_CON, eff_con);
        let int_mod = base_stat_mod_f64(C4_STAT_INT, eff_int);
        let wit_mod = base_stat_mod_f64(C4_STAT_WIT, eff_wit);
        let men_mod = base_stat_mod_f64(C4_STAT_MEN, eff_men);

        let level = input.level;
        let level_mod = (level + 89.0) / 100.0;
        let (vitals, hp_i, mp_i, cp_i) = self.class_vital(input.class_id, level);

        let raw_p_atk = input.raw_combat[0];
        let raw_m_atk = input.raw_combat[1];
        let raw_p_def = input.raw_combat[2];
        let raw_m_def = input.raw_combat[3];
        let raw_atk_spd = input.raw_combat[4];
        let raw_accur = input.raw_combat[5];
        let raw_evasion = input.raw_combat[6];
        let raw_critical = input.raw_combat[7];
        let bonus_mp = input.raw_combat[8];

        let max_hp = js_max(
            1.0,
            (vitals.hp[hp_i] * con_mod) * acc[STAT_MAXHP_MUL] + acc[STAT_MAXHP_ADD],
        );
        let p_atk = clamp_i64_pos(
            js_round((level_mod * str_mod * raw_p_atk) * acc[STAT_PATK_MUL]) + acc[STAT_PATK_ADD],
        );
        let m_atk = clamp_i64_pos(
            js_round(((level_mod * level_mod) * (int_mod * int_mod) * raw_m_atk) * acc[STAT_MATK_MUL])
                + acc[STAT_MATK_ADD],
        );
        let p_def = clamp_i64_pos(
            js_round((level_mod * (raw_p_def + 4.0)) * acc[STAT_PDEF_MUL]) + acc[STAT_PDEF_ADD],
        );
        let m_def = clamp_i64_pos(
            js_round((level_mod * men_mod * raw_m_def) * acc[STAT_MDEF_MUL]) + acc[STAT_MDEF_ADD],
        );
        let atk_spd = js_min(
            MAX_PATK_SPD as f64,
            clamp_i64_pos(js_round((dex_mod * raw_atk_spd) * acc[STAT_PATK_SPD_MUL])),
        );
        let cast_spd = js_min(
            MAX_CAST_SPD as f64,
            clamp_i64_pos(js_round((333.0 * wit_mod) * acc[STAT_CAST_SPD_MUL])),
        );

        let sqrt_dex_6 = sqrt_or_0(eff_dex) * 6.0;
        let accur = js_max(1.0, (sqrt_dex_6 + level + raw_accur) + acc[STAT_ACCUR_ADD]);
        let evasion = clamp_i64_nonneg(js_round(
            ((sqrt_dex_6 + level + raw_evasion) + acc[STAT_EVASION_ADD]) * acc[STAT_EVASION_MUL],
        ));
        let critical = js_min(
            MAX_CRIT_RATE as f64,
            js_max(
                0.0,
                (dex_mod * raw_critical) * acc[STAT_CRIT_MUL] + acc[STAT_CRIT_ADD],
            ),
        );

        let max_mp = js_max(
            1.0,
            ((vitals.mp[mp_i] * men_mod + bonus_mp) * acc[STAT_MAXMP_MUL]) + acc[STAT_MAXMP_ADD],
        );
        let max_cp = js_max(
            0.0,
            (vitals.cp[cp_i] * con_mod) * acc[STAT_MAXCP_MUL] + acc[STAT_MAXCP_ADD],
        );

        let rev_hp = if level.is_finite() && level >= 0.0 && level.fract() == 0.0 {
            self.revitalize_hp.get(level as usize).copied().unwrap_or(0.0)
        } else {
            0.0
        };
        let cp_regen = js_max(0.0, rev_hp * level_mod * con_mod * acc[STAT_REG_CP]);

        let wit_bonus = if input.has_weapon { wit_mod } else { 1.0 };
        let m_crit_rate = clamp_magic_crit_f64(
            (8.0 * wit_bonus * acc[STAT_MCRIT_MUL]) + acc[STAT_MCRIT_ADD],
        );

        let max_load = js_max(
            0.0,
            (con_mod * 69000.0) * acc[STAT_MAXLOAD_MUL] + acc[STAT_MAXLOAD_ADD],
        );

        let class_run_spd = input.raw_combat[9];
        let run_spd = if class_run_spd != 0.0 && class_run_spd.is_finite() {
            js_min(
                MAX_RUN_SPD as f64,
                js_max(
                    0.0,
                    ((dex_mod * class_run_spd) + acc[STAT_RUNSPD_ADD]) * acc[STAT_RUNSPD_MUL],
                ),
            )
        } else {
            0.0
        };

        out[0] = max_load;
        out[1] = max_cp;
        out[2] = cp_regen;
        out[3] = max_hp;
        out[4] = max_mp;
        out[5] = p_atk;
        out[6] = m_atk;
        out[7] = p_def;
        out[8] = m_def;
        out[9] = accur;
        out[10] = evasion;
        out[11] = critical;
        out[12] = m_crit_rate;
        out[13] = atk_spd;
        out[14] = cast_spd;
        out[15] = eff_con;
        out[16] = eff_men;
        out[17] = eff_str;
        out[18] = eff_dex;
        out[19] = run_spd;

        // Optional powerTerms output (`ColdCombatProfile.numbersPass` -> `kitSlot` / `candidateProfiles`):
        // when caller supplies `out.len() >= 51`, emit the 31 accumulated term floats at `out[20..51]`:
        //   [20..26] baseAdd (STR..MEN)
        //   [26..32] baseMul (STRMul..MENMul)
        //   [32..42] pAtkMul, pAtkAdd, mAtkMul, mAtkAdd, pDefMul, pDefAdd, mDefMul, mDefAdd, maxHpMul, maxHpAdd
        //   [42..49] pAtkSpdMul, castSpdMul, accurAdd, evasionAdd, evasionMul, critMul, critAdd
        //   [49..51] eff_int, eff_wit
        if out.len() >= NUMBERS_PASS_OUT_LEN + NUMBERS_PASS_TERMS_LEN {
            out[20..32].copy_from_slice(&acc[0..12]);
            out[32..42].copy_from_slice(&acc[12..22]);
            out[42..49].copy_from_slice(&acc[27..34]);
            out[49] = eff_int;
            out[50] = eff_wit;
        }
        Ok(())
    }

    /// Evaluates the 24 hit/shield/matchup/vuln stats (`STAT_ID 40..64`) in one single pass
    /// and writes them into `out[0..24]`.
    #[allow(clippy::too_many_arguments)]
    pub fn eval_combat_stats(
        &self,
        gear: &GearSituation,
        effect_blocks: &[EffectBlockSlice],
        effect_delta_ids: &[u16],
        effect_delta_vals: &[f64],
        passive_ids: &[u32],
        passive_levels: &[u32],
        out: &mut [f64],
    ) -> Result<(), &'static str> {
        if out.len() < COMBAT_STATS_LEN {
            return Err("out buffer too small");
        }
        let acc = self.accumulate(
            gear,
            effect_blocks,
            effect_delta_ids,
            effect_delta_vals,
            passive_ids,
            passive_levels,
        )?;
        out[..COMBAT_STATS_LEN]
            .copy_from_slice(&acc[COMBAT_STATS_OFFSET..COMBAT_STATS_OFFSET + COMBAT_STATS_LEN]);
        Ok(())
    }

    #[inline]
    fn apply_dynamic_delta(
        gen: u32,
        touched_gen: &mut [u32],
        touched_slot: &mut [u16],
        touched_ids: &mut Vec<u16>,
        touched_adds: &mut Vec<f64>,
        touched_muls: &mut Vec<f64>,
        stat_id: u16,
        value: f64,
    ) -> Result<(), &'static str> {
        let idx = stat_id as usize;
        if idx >= MAX_DYNAMIC_STATS {
            return Err("stat_id out of bounds");
        }
        if !value.is_finite() {
            return Ok(());
        }
        if touched_gen[idx] != gen {
            let slot = touched_ids.len() as u16;
            touched_gen[idx] = gen;
            touched_slot[idx] = slot;
            touched_ids.push(stat_id);
            touched_adds.push(value);
            touched_muls.push(value);
        } else {
            let slot = touched_slot[idx] as usize;
            touched_adds[slot] += value;
            touched_muls[slot] *= value;
        }
        Ok(())
    }

    /// Evaluates ALL active effects, conditional blocks, situational positional blocks,
    /// and passive skills for an actor in ONE single coarse-grained Rust pass.
    ///
    /// Writes sparse touched normal stats into `(out_stat_ids, out_adds, out_muls)` and
    /// sparse touched situational multipliers into `(out_sit_pos, out_sit_ids, out_sit_muls)`,
    /// preserving exact left-to-right IEEE-754 order and reporting `watched_cond_mask` /
    /// `watched_gear_mask` across all inspected guards.
    #[allow(clippy::too_many_arguments)]
    pub fn eval_actor_stats(
        &mut self,
        gear: &GearSituation,
        effect_blocks: &[EffectBlockSlice],
        effect_delta_ids: &[u16],
        effect_delta_vals: &[f64],
        sit_blocks: &[SituationalBlockSlice],
        sit_delta_ids: &[u16],
        sit_delta_vals: &[f64],
        passive_ids: &[u32],
        passive_levels: &[u32],
        out_stat_ids: &mut [u16],
        out_adds: &mut [f64],
        out_muls: &mut [f64],
        out_sit_pos: &mut [u8],
        out_sit_ids: &mut [u16],
        out_sit_muls: &mut [f64],
    ) -> Result<ActorStatsOutputMeta, &'static str> {
        if effect_blocks.len() > MAX_EFFECT_BLOCKS_PER_CALL {
            return Err("effect_blocks exceeds MAX_EFFECT_BLOCKS_PER_CALL");
        }
        if sit_blocks.len() > MAX_SITUATIONAL_BLOCKS_PER_CALL {
            return Err("sit_blocks exceeds MAX_SITUATIONAL_BLOCKS_PER_CALL");
        }
        if passive_ids.len() > MAX_PASSIVES_PER_CALL || passive_ids.len() != passive_levels.len() {
            return Err("invalid passive array length");
        }

        self.scratch_gen = self.scratch_gen.wrapping_add(1);
        if self.scratch_gen == 0 {
            self.touched_gen.fill(0);
            self.scratch_gen = 1;
        }
        let gen = self.scratch_gen;
        self.touched_ids.clear();
        self.touched_adds.clear();
        self.touched_muls.clear();
        self.sit_entries.clear();

        let mut watched_cond_mask = 0u32;
        let mut watched_gear_mask = 0u32;

        // 1. Active effects & conditional effect blocks (exact caller order).
        for blk in effect_blocks {
            if blk.delta_len > MAX_DELTAS_PER_BLOCK {
                return Err("effect block delta_len exceeds MAX_DELTAS_PER_BLOCK");
            }
            let end = blk
                .delta_start
                .checked_add(blk.delta_len)
                .ok_or("effect delta range overflow")?;
            if end > effect_delta_ids.len() || end > effect_delta_vals.len() {
                return Err("effect delta range out of bounds");
            }
            watched_cond_mask |= blk.guard.watched_cond_bits();
            watched_gear_mask |= blk.guard.watched_gear_bits();
            if !blk.guard.holds(gear) {
                continue;
            }
            for i in blk.delta_start..end {
                Self::apply_dynamic_delta(
                    gen,
                    &mut self.touched_gen,
                    &mut self.touched_slot,
                    &mut self.touched_ids,
                    &mut self.touched_adds,
                    &mut self.touched_muls,
                    effect_delta_ids[i],
                    effect_delta_vals[i],
                )?;
            }
        }

        // 2. Passive skills (exact caller order).
        for i in 0..passive_ids.len() {
            let key = Self::passive_key(passive_ids[i], passive_levels[i]);
            let Some(spec) = self.passives.get(&key) else {
                return Err("unregistered passive skill");
            };
            watched_cond_mask |= spec.watched_cond_mask;
            watched_gear_mask |= spec.watched_gear_mask;
            if !spec.top_guard.holds(gear) {
                continue;
            }
            for d in &spec.base_deltas {
                Self::apply_dynamic_delta(
                    gen,
                    &mut self.touched_gen,
                    &mut self.touched_slot,
                    &mut self.touched_ids,
                    &mut self.touched_adds,
                    &mut self.touched_muls,
                    d.stat_id,
                    d.value,
                )?;
            }
            for cb in &spec.conditional_blocks {
                if cb.guard.holds(gear) {
                    for d in &cb.deltas {
                        Self::apply_dynamic_delta(
                            gen,
                            &mut self.touched_gen,
                            &mut self.touched_slot,
                            &mut self.touched_ids,
                            &mut self.touched_adds,
                            &mut self.touched_muls,
                            d.stat_id,
                            d.value,
                        )?;
                    }
                }
            }
        }

        // 3. Situational positional stats (`front` / `side` / `behind`).
        for blk in sit_blocks {
            if blk.delta_len > MAX_DELTAS_PER_BLOCK {
                return Err("situational block delta_len exceeds MAX_DELTAS_PER_BLOCK");
            }
            let end = blk
                .delta_start
                .checked_add(blk.delta_len)
                .ok_or("situational delta range overflow")?;
            if end > sit_delta_ids.len() || end > sit_delta_vals.len() {
                return Err("situational delta range out of bounds");
            }
            watched_cond_mask |= blk.guard.watched_cond_bits();
            watched_gear_mask |= blk.guard.watched_gear_bits();
            if blk.position < POS_FRONT || blk.position > POS_BEHIND || !blk.guard.holds(gear) {
                continue;
            }
            for i in blk.delta_start..end {
                let sid = sit_delta_ids[i];
                if (sid as usize) >= MAX_DYNAMIC_STATS {
                    return Err("stat_id out of bounds");
                }
                let val = sit_delta_vals[i];
                if !val.is_finite() {
                    continue;
                }
                if let Some(entry) = self
                    .sit_entries
                    .iter_mut()
                    .find(|e| e.0 == blk.position && e.1 == sid)
                {
                    entry.2 *= val;
                } else {
                    self.sit_entries.push((blk.position, sid, val));
                }
            }
        }

        let normal_count = self.touched_ids.len();
        let sit_count = self.sit_entries.len();
        let overflow_normal =
            out_stat_ids.len() < normal_count || out_adds.len() < normal_count || out_muls.len() < normal_count;
        let overflow_sit =
            out_sit_pos.len() < sit_count || out_sit_ids.len() < sit_count || out_sit_muls.len() < sit_count;

        if !overflow_normal && !overflow_sit {
            out_stat_ids[..normal_count].copy_from_slice(&self.touched_ids);
            out_adds[..normal_count].copy_from_slice(&self.touched_adds);
            out_muls[..normal_count].copy_from_slice(&self.touched_muls);
            for (idx, &(pos, sid, mul)) in self.sit_entries.iter().enumerate() {
                out_sit_pos[idx] = pos;
                out_sit_ids[idx] = sid;
                out_sit_muls[idx] = mul;
            }
        }

        Ok(ActorStatsOutputMeta {
            normal_count,
            sit_count,
            watched_cond_mask,
            watched_gear_mask,
            overflow_normal,
            overflow_sit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_pass_basic_fighter_with_passive_and_buff() {
        let mut cat = StatCatalog::new();
        cat.register_class(
            0,
            ClassVitals {
                hp: vec![100.0; 80],
                mp: vec![50.0; 80],
                cp: vec![40.0; 80],
            },
        );
        cat.set_revitalize_hp(vec![2.0; 81]);
        cat.register_passive(
            212,
            5,
            PassiveSpec::new(
                RuleGuard::default(),
                vec![
                    StatDelta {
                        stat_id: STAT_PATK_MUL as u16,
                        value: 1.1,
                    },
                    StatDelta {
                        stat_id: STAT_PATK_ADD as u16,
                        value: 25.0,
                    },
                ],
                Vec::new(),
            ),
        );
        let eff_blocks = [EffectBlockSlice {
            guard: RuleGuard::default(),
            delta_start: 0,
            delta_len: 1,
        }];
        let eff_ids = [STAT_STR as u16];
        let eff_vals = [2.0];
        let mut out = [0.0; NUMBERS_PASS_OUT_LEN + NUMBERS_PASS_TERMS_LEN];
        let input = NumbersPassInput {
            class_id: 0,
            level: 40.0,
            has_weapon: true,
            gear: GearSituation::cold(1, 1, 1, false, false, false),
            base_stats: [40.0, 30.0, 43.0, 21.0, 11.0, 25.0],
            raw_combat: [150.0, 80.0, 200.0, 150.0, 379.0, 0.0, 0.0, 80.0, 0.0, 115.0],
            effect_blocks: &eff_blocks,
            effect_delta_ids: &eff_ids,
            effect_delta_vals: &eff_vals,
            passive_ids: &[212],
            passive_levels: &[5],
        };
        cat.eval_numbers_pass(&input, &mut out).expect("valid");
        assert_eq!(out[17], 42.0); // STR 40 + 2
        assert!(out[5] > 200.0); // pAtk
        assert!(out[19] > 115.0); // runSpd > base 115 due to DEX 30
        // Power terms output at out[20..51]
        assert_eq!(out[20], 2.0); // baseAdd.STR
        assert_eq!(out[26], 1.0); // baseMul.STR
        assert_eq!(out[32], 1.1); // pAtkMul
        assert_eq!(out[33], 25.0); // pAtkAdd
        assert_eq!(out[49], 21.0); // eff_int
        assert_eq!(out[50], 11.0); // eff_wit
    }

    #[test]
    fn js_round_base_mod_termination_passive_key_and_delta_cap() {
        // Exact ECMAScript Math.round edge cases
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(4503599627370497.0), 4503599627370497.0);
        assert_eq!(js_round(-0.5).to_bits(), (-0.0_f64).to_bits());
        assert_eq!(js_round(-0.5000000000000001), -1.0);

        // Canonical C4 base_stat_mod_f64 clamps extreme values safely to table index 99
        let huge = base_stat_mod_f64(C4_STAT_STR, 1e16);
        assert!(huge.is_finite() && (huge - 9.67).abs() < 1e-12);

        // C4 hard stat caps clamp extreme stacked buffs cleanly
        let mut cap_cat = StatCatalog::new();
        cap_cat.register_class(0, ClassVitals { hp: vec![100.0; 80], mp: vec![50.0; 80], cp: vec![40.0; 80] });
        cap_cat.set_revitalize_hp(vec![2.0; 81]);
        let cap_blks = [EffectBlockSlice { guard: RuleGuard::default(), delta_start: 0, delta_len: 4 }];
        let cap_ids = [STAT_CRIT_ADD as u16, STAT_PATK_SPD_MUL as u16, STAT_CAST_SPD_MUL as u16, STAT_RUNSPD_ADD as u16];
        let cap_vals = [900.0, 10.0, 10.0, 500.0];
        let mut cap_out = [0.0; NUMBERS_PASS_OUT_LEN];
        let cap_in = NumbersPassInput {
            class_id: 0,
            level: 75.0,
            has_weapon: true,
            gear: GearSituation::cold(1, 0, 0, false, false, false),
            base_stats: [40.0, 35.0, 40.0, 40.0, 30.0, 30.0],
            raw_combat: [200.0, 150.0, 200.0, 150.0, 400.0, 0.0, 0.0, 120.0, 0.0, 140.0],
            effect_blocks: &cap_blks,
            effect_delta_ids: &cap_ids,
            effect_delta_vals: &cap_vals,
            passive_ids: &[],
            passive_levels: &[],
        };
        cap_cat.eval_numbers_pass(&cap_in, &mut cap_out).expect("cap eval");
        assert_eq!(cap_out[11], MAX_CRIT_RATE as f64);
        assert_eq!(cap_out[13], MAX_PATK_SPD as f64);
        assert_eq!(cap_out[14], MAX_CAST_SPD as f64);
        assert_eq!(cap_out[19], MAX_RUN_SPD as f64);

        // 32-bit level in passive_key has no 16-bit aliasing
        assert_ne!(StatCatalog::passive_key(100, 0), StatCatalog::passive_key(100, 65536));

        // Oversized effect block delta_len is rejected cleanly
        let mut c2 = StatCatalog::new();
        c2.register_class(0, ClassVitals { hp: vec![100.0], mp: vec![50.0], cp: vec![40.0] });
        let blk = [EffectBlockSlice {
            guard: RuleGuard::default(),
            delta_start: 0,
            delta_len: MAX_DELTAS_PER_BLOCK + 1,
        }];
        let ids = vec![0u16; MAX_DELTAS_PER_BLOCK + 1];
        let vals = vec![1.0f64; MAX_DELTAS_PER_BLOCK + 1];
        let mut out = [0.0; COMBAT_STATS_LEN];
        assert!(c2.eval_combat_stats(
            &GearSituation::cold(0, 0, 0, false, false, false),
            &blk, &ids, &vals, &[], &[], &mut out
        ).is_err());
    }

    #[test]
    fn eval_actor_stats_hot_conditions_dynamic_ids_and_situational() {
        let mut cat = StatCatalog::new();
        const STAT_REG_HP: u16 = 64;
        const STAT_ABSORB_DAM: u16 = 65;

        // Passive 1001: activates when HP <= 30% and adds +50 to pAtkAdd + 8% absorbDam
        let hp_guard = RuleGuard {
            cond_flags: COND_REQ_HP_PCT_AT_MOST,
            hp_pct_at_most: 30.0,
            ..RuleGuard::default()
        };
        cat.register_passive(
            1001,
            1,
            PassiveSpec::new(
                hp_guard,
                vec![
                    StatDelta { stat_id: STAT_PATK_ADD as u16, value: 50.0 },
                    StatDelta { stat_id: STAT_ABSORB_DAM, value: 8.0 },
                ],
                Vec::new(),
            ),
        );

        // Passive 1002: Clear Mind-style moving=false, walking=false, seated=false -> regHp *= 1.3
        let stand_guard = RuleGuard {
            cond_flags: COND_REQ_MOVING_FALSE | COND_REQ_WALKING_FALSE | COND_REQ_SEATED_FALSE,
            ..RuleGuard::default()
        };
        cat.register_passive(
            1002,
            1,
            PassiveSpec::new(
                RuleGuard::default(),
                Vec::new(),
                vec![ConditionalBlock {
                    guard: stand_guard,
                    deltas: vec![StatDelta { stat_id: STAT_REG_HP, value: 1.3 }],
                }],
            ),
        );

        // Effect block: unconditional regHp = 1.2 + pAtkAdd = 15
        let eff_blocks = [EffectBlockSlice {
            guard: RuleGuard::default(),
            delta_start: 0,
            delta_len: 2,
        }];
        let eff_ids = [STAT_REG_HP, STAT_PATK_ADD as u16];
        let eff_vals = [1.2, 15.0];

        // Situational block: behind with dagger (weapon bit 2) -> pCritRateMul *= 1.6
        let sit_blocks = [
            SituationalBlockSlice {
                position: POS_BEHIND,
                guard: RuleGuard { req_flags: 1, req_weapon: 2, ..RuleGuard::default() },
                delta_start: 0,
                delta_len: 1,
            },
            SituationalBlockSlice {
                position: POS_FRONT,
                guard: RuleGuard { req_flags: 1, req_weapon: 2, ..RuleGuard::default() },
                delta_start: 1,
                delta_len: 1,
            },
        ];
        let sit_ids = [STAT_CRIT_MUL as u16, STAT_CRIT_MUL as u16];
        let sit_vals = [1.6, 0.7];

        let mut out_ids = [0u16; 16];
        let mut out_adds = [0.0; 16];
        let mut out_muls = [0.0; 16];
        let mut out_spos = [0u8; 8];
        let mut out_sids = [0u16; 8];
        let mut out_smuls = [0.0; 8];

        // Case 1: Full HP (100/100), standing still, dagger equipped -> HP passive OFF, regHp ON, sit ON
        let full_hp = GearSituation {
            weapon_bit: 2,
            armor_mask: 0,
            set_bit: 0,
            has_shield: false,
            seated: false,
            is_night: false,
            moving: false,
            walking: false,
            hp: 100.0,
            max_hp: 100.0,
        };
        let meta = cat
            .eval_actor_stats(
                &full_hp,
                &eff_blocks, &eff_ids, &eff_vals,
                &sit_blocks, &sit_ids, &sit_vals,
                &[1001, 1002], &[1, 1],
                &mut out_ids, &mut out_adds, &mut out_muls,
                &mut out_spos, &mut out_sids, &mut out_smuls,
            )
            .expect("eval full_hp");
        assert!(!meta.overflow_normal && !meta.overflow_sit);
        // Even though passive 1001 did NOT trigger at 100% HP, WATCH_HP MUST be set!
        assert_ne!(meta.watched_cond_mask & WATCH_HP, 0);
        assert_ne!(meta.watched_cond_mask & (WATCH_MOVING | WATCH_WALKING | WATCH_SEATED), 0);
        assert_eq!(meta.watched_gear_mask, 1);
        assert_eq!(meta.normal_count, 2);
        assert_eq!(meta.sit_count, 2);
        // regHp = 1.2 * 1.3
        let reg_pos = out_ids[..meta.normal_count].iter().position(|&id| id == STAT_REG_HP).unwrap();
        assert!((out_muls[reg_pos] - 1.2 * 1.3).abs() < 1e-12);
        // pAtkAdd = 15 (HP passive off)
        let patk_pos = out_ids[..meta.normal_count].iter().position(|&id| id == STAT_PATK_ADD as u16).unwrap();
        assert_eq!(out_adds[patk_pos], 15.0);

        // Case 2: Low HP (30/100), moving=true, sword (weapon bit 1) -> HP passive ON, stand passive OFF, sit OFF
        let low_hp_moving = GearSituation {
            weapon_bit: 1,
            moving: true,
            hp: 30.0,
            ..full_hp
        };
        let meta2 = cat
            .eval_actor_stats(
                &low_hp_moving,
                &eff_blocks, &eff_ids, &eff_vals,
                &sit_blocks, &sit_ids, &sit_vals,
                &[1001, 1002], &[1, 1],
                &mut out_ids, &mut out_adds, &mut out_muls,
                &mut out_spos, &mut out_sids, &mut out_smuls,
            )
            .expect("eval low_hp_moving");
        assert_eq!(meta2.normal_count, 3);
        assert_eq!(meta2.sit_count, 0);
        let patk_pos2 = out_ids[..meta2.normal_count].iter().position(|&id| id == STAT_PATK_ADD as u16).unwrap();
        assert_eq!(out_adds[patk_pos2], 65.0); // 15 + 50
        let abs_pos2 = out_ids[..meta2.normal_count].iter().position(|&id| id == STAT_ABSORB_DAM).unwrap();
        assert_eq!(out_adds[abs_pos2], 8.0);
        let reg_pos2 = out_ids[..meta2.normal_count].iter().position(|&id| id == STAT_REG_HP).unwrap();
        assert_eq!(out_muls[reg_pos2], 1.2); // stand passive off while moving

        // Case 3: max_hp == 0 -> HP condition fails (matches JS `!maxHp`)
        let zero_max = GearSituation { hp: 0.0, max_hp: 0.0, ..low_hp_moving };
        let meta3 = cat
            .eval_actor_stats(
                &zero_max,
                &[], &[], &[], &[], &[], &[],
                &[1001], &[1],
                &mut out_ids, &mut out_adds, &mut out_muls,
                &mut out_spos, &mut out_sids, &mut out_smuls,
            )
            .expect("eval zero_max");
        assert_eq!(meta3.normal_count, 0);

        // Case 4: Output buffer overflow reports exact required count cleanly
        let mut tiny_ids = [0u16; 1];
        let mut tiny_adds = [0.0; 1];
        let mut tiny_muls = [0.0; 1];
        let meta4 = cat
            .eval_actor_stats(
                &low_hp_moving,
                &eff_blocks, &eff_ids, &eff_vals,
                &[], &[], &[],
                &[1001], &[1],
                &mut tiny_ids, &mut tiny_adds, &mut tiny_muls,
                &mut out_spos, &mut out_sids, &mut out_smuls,
            )
            .expect("eval overflow");
        assert!(meta4.overflow_normal);
        assert_eq!(meta4.normal_count, 3);
    }
}
