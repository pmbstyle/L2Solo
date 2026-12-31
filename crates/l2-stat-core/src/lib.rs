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
    clamp_vital_index,
};
pub use l2_stat_verified::{
    requirements_bitmask_holds, REQ_FLAG_ARMOR_ALL, REQ_FLAG_ARMOR_ANY, REQ_FLAG_EXCL_ARMOR,
    REQ_FLAG_EXCL_SET, REQ_FLAG_SET, REQ_FLAG_SHIELD, REQ_FLAG_WEAPON,
};
pub use l2_world_data::ClassVitals;
use l2_world_data::StaticWorldData;
use std::collections::HashMap;
use std::sync::Arc;

pub const NUM_STATS: usize = 68;
pub const MAX_DYNAMIC_STATS: usize = 2048;
pub const MAX_PASSIVES_PER_CALL: usize = 1024;
pub const MAX_EFFECT_BLOCKS_PER_CALL: usize = 1024;
pub const MAX_SITUATIONAL_BLOCKS_PER_CALL: usize = 1024;
pub const MAX_DELTAS_PER_BLOCK: usize = 128;
pub const NUMBERS_PASS_OUT_LEN: usize = 20;
pub const NUMBERS_PASS_TERMS_LEN: usize = 31;
pub const COMBAT_STATS_OFFSET: usize = 40;
pub const COMBAT_STATS_LEN: usize = 24;
pub const FORMULA_POWER_TERMS_LEN: usize = 29;
pub const FORMULA_POWER_OUT_LEN: usize = 12;
pub const REST_DECISION_OUT_LEN: usize = 7;

pub const REST_POSTURE_SEATED: u8 = 0;
pub const REST_POSTURE_STANDING: u8 = 1;
pub const REST_POSTURE_MOVING: u8 = 2;
pub const REST_POSTURE_WALKING: u8 = 3;
pub const REGEN_TICK_SECONDS: f64 = 3.0;

/// Canonical C4 regeneration posture multiplier (`https://l2hub.info/c4/basics`):
/// seated x1.5, standing still x1.1, walking x1.0, running x0.7.
#[inline]
pub fn regen_posture_multiplier(seated: bool, moving: bool, walking: bool) -> f64 {
    if seated {
        1.5
    } else if moving {
        if walking {
            1.0
        } else {
            0.7
        }
    } else {
        1.1
    }
}

/// C4 regeneration posture multiplier for seated / running / standing states
/// (delegates to [`regen_posture_multiplier`] with `walking = false`).
#[inline]
pub fn regen_state_multiplier(seated: bool, moving: bool) -> f64 {
    regen_posture_multiplier(seated, moving, false)
}

/// Per-tick (3 s) HP, MP, and CP regeneration amounts before the posture state
/// multiplier. Mirrors `Automation.fetchRevHpAmount` / `fetchRevMpAmount` /
/// `fetchRevCpAmount`: the revitalize base is scaled by `calcLevelMod(level)`
/// and the effective CON (HP/CP) or MEN (MP) base-stat modifier, then the
/// `regHp`/`regMp`/`regCp` multiplier and `regHpAdd`/`regMpAdd` effect adds
/// are applied. CP reuses the HP base and CON (`fetchRevCpAmount`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn player_regen_tick_amounts(
    rev_hp: f64,
    rev_mp: f64,
    level: f64,
    eff_con: f64,
    eff_men: f64,
    reg_hp_mul: f64,
    reg_hp_add: f64,
    reg_mp_mul: f64,
    reg_mp_add: f64,
    reg_cp_mul: f64,
) -> (f64, f64, f64) {
    let rev_hp = if rev_hp.is_finite() { rev_hp } else { 0.0 };
    let rev_mp = if rev_mp.is_finite() { rev_mp } else { 0.0 };
    let level = if level.is_finite() && level != 0.0 {
        level
    } else {
        1.0
    };
    let con = if eff_con.is_finite() && eff_con != 0.0 {
        eff_con
    } else {
        1.0
    };
    let men = if eff_men.is_finite() && eff_men != 0.0 {
        eff_men
    } else {
        1.0
    };
    let hp_mul = if reg_hp_mul.is_finite() { reg_hp_mul } else { 1.0 };
    let hp_add = if reg_hp_add.is_finite() { reg_hp_add } else { 0.0 };
    let mp_mul = if reg_mp_mul.is_finite() { reg_mp_mul } else { 1.0 };
    let mp_add = if reg_mp_add.is_finite() { reg_mp_add } else { 0.0 };
    let cp_mul = if reg_cp_mul.is_finite() { reg_cp_mul } else { 1.0 };

    let level_mod = (level + 89.0) / 100.0;
    let con_mod = base_stat_mod_f64(C4_STAT_CON, con);
    let men_mod = base_stat_mod_f64(C4_STAT_MEN, men);
    let hp = (rev_hp * level_mod * con_mod * hp_mul) + hp_add;
    let mp = (rev_mp * level_mod * men_mod * mp_mul) + mp_add;
    let cp = rev_hp * level_mod * con_mod * cp_mul;
    (js_max(0.0, hp), js_max(0.0, mp), js_max(0.0, cp))
}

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

// Stat IDs 64..68: Cold & Hot HP/MP regeneration terms
pub const STAT_REG_HP: usize = 64;
pub const STAT_REG_HP_ADD: usize = 65;
pub const STAT_REG_MP: usize = 66;
pub const STAT_REG_MP_ADD: usize = 67;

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
    true, false, true, false, // 64..68: regHp, regHpAdd, regMp, regMpAdd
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
/// When constructed via `from_world(Arc<StaticWorldData>)`, shares immutable class vitals,
/// revitalize curves, class templates, and skill trees zero-copy across all worker threads.
pub struct StatCatalog {
    world: Option<Arc<StaticWorldData>>,
    class_vitals: HashMap<u32, ClassVitals>,
    revitalize_hp: Option<Vec<f64>>,
    revitalize_mp: Option<Vec<f64>>,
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
        Self::build(None)
    }

    pub fn from_world(world: Arc<StaticWorldData>) -> Self {
        Self::build(Some(world))
    }

    fn build(world: Option<Arc<StaticWorldData>>) -> Self {
        let vitals_cap = if world.is_some() { 0 } else { 128 };
        Self {
            world,
            class_vitals: HashMap::with_capacity(vitals_cap),
            revitalize_hp: None,
            revitalize_mp: None,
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
        self.revitalize_hp = Some(values);
    }

    pub fn set_revitalize_mp(&mut self, values: Vec<f64>) {
        self.revitalize_mp = Some(values);
    }

    #[inline]
    fn lookup_class_vitals(&self, class_id: u32) -> Option<&ClassVitals> {
        if let Some(v) = self.class_vitals.get(&class_id) {
            return Some(v);
        }
        if let Some(world) = self.world.as_ref() {
            if let Some(v) = world.get_class_vitals(class_id) {
                return Some(v);
            }
        }
        if let Some(v) = self.class_vitals.get(&0) {
            return Some(v);
        }
        self.world.as_ref().and_then(|w| w.get_class_vitals(0))
    }

    #[inline]
    fn revitalize_hp_at(&self, level: f64) -> f64 {
        if let Some(local) = self.revitalize_hp.as_ref() {
            if level.is_finite() && level >= 0.0 && level.fract() == 0.0 {
                let v = local.get(level as usize).copied().unwrap_or(0.0);
                if v.is_finite() { v } else { 0.0 }
            } else {
                0.0
            }
        } else if let Some(world) = self.world.as_ref() {
            world.revitalize().hp_at(level)
        } else {
            0.0
        }
    }

    #[inline]
    fn revitalize_mp_at(&self, level: f64) -> f64 {
        if let Some(local) = self.revitalize_mp.as_ref() {
            if level.is_finite() && level >= 0.0 && level.fract() == 0.0 {
                let v = local.get(level as usize).copied().unwrap_or(0.0);
                if v.is_finite() { v } else { 0.0 }
            } else {
                0.0
            }
        } else if let Some(world) = self.world.as_ref() {
            world.revitalize().mp_at(level)
        } else {
            0.0
        }
    }

    #[inline]
    fn class_run_speed(&self, class_id: u32) -> f64 {
        self.world
            .as_ref()
            .and_then(|w| w.get_class_template(class_id))
            .map(|t| t.run_spd)
            .unwrap_or(0.0)
    }

    #[inline]
    fn class_base_con_men(&self, class_id: u32) -> (f64, f64) {
        self.world
            .as_ref()
            .and_then(|w| w.get_class_template(class_id))
            .map(|t| (t.base_con, t.base_men))
            .unwrap_or((0.0, 0.0))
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
        let v = match self.lookup_class_vitals(class_id) {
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
            .lookup_class_vitals(input.class_id)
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

        let rev_hp = self.revitalize_hp_at(level);
        let cp_regen = js_max(0.0, rev_hp * level_mod * con_mod * acc[STAT_REG_CP]);

        let wit_bonus = if input.has_weapon { wit_mod } else { 1.0 };
        let m_crit_rate = clamp_magic_crit_f64(
            (8.0 * wit_bonus * acc[STAT_MCRIT_MUL]) + acc[STAT_MCRIT_ADD],
        );

        let max_load = js_max(
            0.0,
            (con_mod * 69000.0) * acc[STAT_MAXLOAD_MUL] + acc[STAT_MAXLOAD_ADD],
        );

        let class_run_spd = if input.raw_combat[9].is_nan() {
            self.class_run_speed(input.class_id)
        } else {
            input.raw_combat[9]
        };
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

    /// Evaluates `ColdCombatProfile.formulaPower` (and optionally `effectiveStats` when
    /// `compute_effective_stats` is true, matching `hennaCandidate`) directly in Rust atop
    /// `StaticWorldData` class vitals and `l2-c4-rules-core`.
    ///
    /// `terms` layout (`len >= 29`):
    /// - `[0..6]`   `baseAdd` (STR..MEN)
    /// - `[6..12]`  `baseMul` (STRMul..MENMul)
    /// - `[12..22]` `pAtkMul, pAtkAdd, mAtkMul, mAtkAdd, pDefMul, pDefAdd, mDefMul, mDefAdd, maxHpMul, maxHpAdd`
    /// - `[22..29]` `pAtkSpdMul, castSpdMul, accurAdd, evasionAdd, evasionMul, critMul, critAdd`
    ///
    /// `raw_equip` layout (`len >= 8`): `[pAtk, mAtk, pDef, mDef, atkSpd, accur, evasion, critical]`.
    /// `out` layout (`len >= 12`): `[maxHp, pAtk, mAtk, pDef, mDef, atkSpd, castSpd, accur, evasion, critical, con, men]`.
    #[allow(clippy::too_many_arguments)]
    pub fn eval_formula_power(
        &self,
        class_id: u32,
        level: f64,
        compute_effective_stats: bool,
        base_or_eff_stats: &[f64; 6],
        raw_equip: &[f64; 8],
        terms: &[f64],
        out: &mut [f64],
    ) -> Result<(), &'static str> {
        if terms.len() < FORMULA_POWER_TERMS_LEN {
            return Err("terms buffer too small");
        }
        if out.len() < FORMULA_POWER_OUT_LEN {
            return Err("out buffer too small");
        }
        let default_v = self
            .lookup_class_vitals(class_id)
            .ok_or("class vitals not initialized")?;
        if default_v.hp.is_empty() || default_v.mp.is_empty() || default_v.cp.is_empty() {
            return Err("empty class vital table");
        }

        let eff = if compute_effective_stats {
            let mut e = [1.0_f64; 6];
            for i in 0..6 {
                let raw = js_round((base_or_eff_stats[i] + terms[i]) * terms[6 + i]);
                e[i] = if raw.is_finite() && raw >= (i64::MIN as f64) && raw < (i64::MAX as f64) {
                    clamp_effective_base_stat(raw as i64) as f64
                } else {
                    js_max(1.0, raw)
                };
            }
            e
        } else {
            *base_or_eff_stats
        };

        let str_mod = base_stat_mod_f64(C4_STAT_STR, eff[0]);
        let dex_mod = base_stat_mod_f64(C4_STAT_DEX, eff[1]);
        let con_mod = base_stat_mod_f64(C4_STAT_CON, eff[2]);
        let int_mod = base_stat_mod_f64(C4_STAT_INT, eff[3]);
        let wit_mod = base_stat_mod_f64(C4_STAT_WIT, eff[4]);
        let men_mod = base_stat_mod_f64(C4_STAT_MEN, eff[5]);

        let level_mod = (level + 89.0) / 100.0;
        let (vitals, hp_i, _, _) = self.class_vital(class_id, level);
        let sqrt_dex_6 = sqrt_or_0(eff[1]) * 6.0;

        out[0] = js_max(1.0, (vitals.hp[hp_i] * con_mod) * terms[20] + terms[21]);
        out[1] = js_max(
            1.0,
            js_round((level_mod * str_mod * raw_equip[0]) * terms[12]) + terms[13],
        );
        out[2] = js_max(
            1.0,
            js_round(((level_mod * level_mod) * (int_mod * int_mod) * raw_equip[1]) * terms[14])
                + terms[15],
        );
        out[3] = js_max(
            1.0,
            js_round((level_mod * (raw_equip[2] + 4.0)) * terms[16]) + terms[17],
        );
        out[4] = js_max(
            1.0,
            js_round((level_mod * men_mod * raw_equip[3]) * terms[18]) + terms[19],
        );
        out[5] = js_max(1.0, js_round((dex_mod * raw_equip[4]) * terms[22]));
        out[6] = js_max(1.0, js_round((333.0 * wit_mod) * terms[23]));
        out[7] = js_max(1.0, (sqrt_dex_6 + level + raw_equip[5]) + terms[24]);
        out[8] = js_max(
            0.0,
            js_round(((sqrt_dex_6 + level + raw_equip[6]) + terms[25]) * terms[26]),
        );
        out[9] = js_max(0.0, (dex_mod * raw_equip[7]) * terms[27] + terms[28]);
        out[10] = eff[2];
        out[11] = eff[5];
        Ok(())
    }

    #[inline]
    fn rest_regen_from_acc(
        &self,
        class_id: u32,
        level: f64,
        con_opt: f64,
        men_opt: f64,
        posture: u8,
        hp_mul: f64,
        mp_mul: f64,
        acc: &[f64; NUM_STATS],
    ) -> (f64, f64) {
        let (tpl_con, tpl_men) = if con_opt.is_nan() || men_opt.is_nan() {
            self.class_base_con_men(class_id)
        } else {
            (0.0, 0.0)
        };
        let raw_con = if con_opt.is_nan() { tpl_con } else { con_opt };
        let raw_men = if men_opt.is_nan() { tpl_men } else { men_opt };
        let con = if raw_con.is_finite() && raw_con != 0.0 {
            raw_con
        } else {
            1.0
        };
        let men = if raw_men.is_finite() && raw_men != 0.0 {
            raw_men
        } else {
            1.0
        };
        let hp_base = self.revitalize_hp_at(level);
        let mp_base = self.revitalize_mp_at(level);
        let state_mul = match posture {
            REST_POSTURE_SEATED => 1.5,
            REST_POSTURE_MOVING => 0.7,
            REST_POSTURE_WALKING => 1.0,
            _ => 1.1,
        };
        let (hp, mp, _) = player_regen_tick_amounts(
            hp_base,
            mp_base,
            level,
            con,
            men,
            acc[STAT_REG_HP],
            acc[STAT_REG_HP_ADD],
            acc[STAT_REG_MP],
            acc[STAT_REG_MP_ADD],
            acc[STAT_REG_CP],
        );
        let hm = if hp_mul.is_finite() && hp_mul != 0.0 {
            hp_mul
        } else {
            1.0
        };
        let mm = if mp_mul.is_finite() && mp_mul != 0.0 {
            mp_mul
        } else {
            1.0
        };
        (hp * state_mul * hm, mp * state_mul * mm)
    }

    /// Evaluates `ColdRest.coldRestRegenPerTick` in one pure-Rust pass using shared
    /// `StaticWorldData.revitalize`, `class_templates`, and fixed `regHp`/`regMp` stats.
    #[allow(clippy::too_many_arguments)]
    pub fn eval_rest_regen(
        &self,
        class_id: u32,
        level: f64,
        con_opt: f64,
        men_opt: f64,
        posture: u8,
        hp_mul: f64,
        mp_mul: f64,
        gear: &GearSituation,
        effect_blocks: &[EffectBlockSlice],
        effect_delta_ids: &[u16],
        effect_delta_vals: &[f64],
        passive_ids: &[u32],
        passive_levels: &[u32],
    ) -> Result<(f64, f64), &'static str> {
        let mut g = *gear;
        g.seated = posture == REST_POSTURE_SEATED;
        let acc = self.accumulate(
            &g,
            effect_blocks,
            effect_delta_ids,
            effect_delta_vals,
            passive_ids,
            passive_levels,
        )?;
        Ok(self.rest_regen_from_acc(
            class_id, level, con_opt, men_opt, posture, hp_mul, mp_mul, &acc,
        ))
    }

    /// Evaluates BOTH seated and standing ticks plus `RestPolicy.sitsToRest`, `restSeconds`,
    /// and `estimateRestMs` in ONE single Rust pass (`out[0..7]`):
    /// `[0] seated_hp, [1] seated_mp, [2] standing_hp, [3] standing_mp,
    ///  [4] is_standing (0/1), [5] rest_seconds, [6] estimate_rest_ms`.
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
        gear: &GearSituation,
        effect_blocks: &[EffectBlockSlice],
        effect_delta_ids: &[u16],
        effect_delta_vals: &[f64],
        passive_ids: &[u32],
        passive_levels: &[u32],
        out: &mut [f64],
    ) -> Result<(), &'static str> {
        if out.len() < REST_DECISION_OUT_LEN {
            return Err("out buffer too small");
        }
        let mut g_seated = *gear;
        g_seated.seated = true;
        let acc_seated = self.accumulate(
            &g_seated,
            effect_blocks,
            effect_delta_ids,
            effect_delta_vals,
            passive_ids,
            passive_levels,
        )?;
        let (seated_hp, seated_mp) = self.rest_regen_from_acc(
            class_id,
            level,
            con_opt,
            men_opt,
            REST_POSTURE_SEATED,
            hp_mul,
            mp_mul,
            &acc_seated,
        );

        let mut g_standing = *gear;
        g_standing.seated = false;
        let acc_standing = self.accumulate(
            &g_standing,
            effect_blocks,
            effect_delta_ids,
            effect_delta_vals,
            passive_ids,
            passive_levels,
        )?;
        let (standing_hp, standing_mp) = self.rest_regen_from_acc(
            class_id,
            level,
            con_opt,
            men_opt,
            REST_POSTURE_STANDING,
            hp_mul,
            mp_mul,
            &acc_standing,
        );

        let m_hp = js_max(0.0, missing_hp);
        let m_mp = js_max(0.0, missing_mp);
        let ticks = |hp: f64, mp: f64| -> f64 {
            let hp_t = m_hp / js_max(0.01, if hp.is_finite() { hp } else { 0.0 });
            let mp_t = if require_mana {
                m_mp / js_max(0.01, if mp.is_finite() { mp } else { 0.0 })
            } else {
                0.0
            };
            js_max(hp_t, mp_t)
        };
        let sits = ticks(seated_hp, seated_mp) <= ticks(standing_hp, standing_mp);
        let (chosen_hp, chosen_mp) = if sits {
            (seated_hp, seated_mp)
        } else {
            (standing_hp, standing_mp)
        };
        let hp_sec = m_hp / js_max(0.01, chosen_hp / REGEN_TICK_SECONDS);
        let mp_sec = if require_mana {
            m_mp / js_max(0.01, chosen_mp / REGEN_TICK_SECONDS)
        } else {
            0.0
        };
        let rest_sec = js_max(hp_sec, mp_sec);
        let est_ms = (js_max(rest_sec, 8.0) * 1000.0).ceil();

        out[0] = seated_hp;
        out[1] = seated_mp;
        out[2] = standing_hp;
        out[3] = standing_mp;
        out[4] = if sits { 0.0 } else { 1.0 };
        out[5] = rest_sec;
        out[6] = est_ms;
        Ok(())
    }

    #[inline]
    fn apply_dynamic_delta(
        generation: u32,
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
        if touched_gen[idx] != generation {
            let slot = touched_ids.len() as u16;
            touched_gen[idx] = generation;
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
        let generation = self.scratch_gen;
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
                    generation,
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
                    generation,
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
                            generation,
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
        const TEST_REG_HP: u16 = STAT_REG_HP as u16;
        const STAT_ABSORB_DAM: u16 = 68;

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
                    deltas: vec![StatDelta { stat_id: TEST_REG_HP, value: 1.3 }],
                }],
            ),
        );

        // Effect block: unconditional regHp = 1.2 + pAtkAdd = 15
        let eff_blocks = [EffectBlockSlice {
            guard: RuleGuard::default(),
            delta_start: 0,
            delta_len: 2,
        }];
        let eff_ids = [TEST_REG_HP, STAT_PATK_ADD as u16];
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
        let reg_pos = out_ids[..meta.normal_count].iter().position(|&id| id == TEST_REG_HP).unwrap();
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
        let reg_pos2 = out_ids[..meta2.normal_count].iter().position(|&id| id == TEST_REG_HP).unwrap();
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

    #[test]
    fn from_world_shares_character_tables_and_evaluates_cold_rest_and_formula_power() {
        use l2_world_data::{ClassTemplate, ExperienceTable, RevitalizeTable};

        let mut class_vitals = HashMap::new();
        class_vitals.insert(
            12,
            ClassVitals {
                hp: vec![100.0; 80],
                mp: vec![50.0; 80],
                cp: vec![40.0; 80],
            },
        );
        let mut rev_hp = vec![0.0; 81];
        let mut rev_mp = vec![0.0; 81];
        rev_hp[50] = 6.5;
        rev_mp[50] = 2.4;
        let mut class_templates = HashMap::new();
        class_templates.insert(
            12,
            ClassTemplate {
                class_id: 12,
                race: 0,
                base_str: 22.0,
                base_dex: 21.0,
                base_con: 27.0,
                base_int: 41.0,
                base_wit: 20.0,
                base_men: 39.0,
                p_atk: 3.0,
                m_atk: 6.0,
                p_def: 54.0,
                m_def: 41.0,
                crit: 40.0,
                atk_spd: 300.0,
                cast_spd: 333.0,
                run_spd: 120.0,
            },
        );
        let world = Arc::new(StaticWorldData::with_character_data(
            1234,
            HashMap::new(),
            vec![],
            ExperienceTable::default(),
            class_vitals,
            RevitalizeTable::new(rev_hp, rev_mp),
            class_templates,
            HashMap::new(),
        ));

        let mut cat = StatCatalog::from_world(Arc::clone(&world));
        // Clear Mind-like standing-only MP regen bonus (+5.0 regMpAdd when standing)
        let stand_guard = RuleGuard {
            cond_flags: COND_REQ_SEATED_FALSE,
            ..RuleGuard::default()
        };
        cat.register_passive(
            1297,
            2,
            PassiveSpec::new(
                RuleGuard::default(),
                Vec::new(),
                vec![ConditionalBlock {
                    guard: stand_guard,
                    deltas: vec![StatDelta {
                        stat_id: STAT_REG_MP_ADD as u16,
                        value: 5.0,
                    }],
                }],
            ),
        );

        let gear = GearSituation::cold(0, 0, 0, false, true, false);
        let (seated_hp, seated_mp) = cat
            .eval_rest_regen(12, 50.0, f64::NAN, f64::NAN, REST_POSTURE_SEATED, 1.0, 1.0, &gear, &[], &[], &[], &[1297], &[2])
            .expect("seated regen");
        let (stand_hp, stand_mp) = cat
            .eval_rest_regen(12, 50.0, f64::NAN, f64::NAN, REST_POSTURE_STANDING, 1.0, 1.0, &gear, &[], &[], &[], &[1297], &[2])
            .expect("standing regen");
        assert!(seated_hp > stand_hp, "seated HP regen beats standing");
        assert!(stand_mp > seated_mp, "Clear Mind makes standing MP regen beat seated");

        // When only MP is missing, eval_rest_decision selects standing posture (is_standing == 1.0).
        let mut dec = [0.0; REST_DECISION_OUT_LEN];
        cat.eval_rest_decision(
            12, 50.0, f64::NAN, f64::NAN, 1.0, 1.0, 0.0, 100.0, true,
            &gear, &[], &[], &[], &[1297], &[2], &mut dec,
        )
        .expect("rest decision");
        assert_eq!(dec[0], seated_hp);
        assert_eq!(dec[1], seated_mp);
        assert_eq!(dec[2], stand_hp);
        assert_eq!(dec[3], stand_mp);
        assert_eq!(dec[4], 1.0, "standing wins when only MP is short");
        assert!(dec[5] > 0.0 && dec[6] >= 8000.0);

        // When HP is short too, sitting wins.
        cat.eval_rest_decision(
            12, 50.0, f64::NAN, f64::NAN, 1.0, 1.0, 500.0, 50.0, true,
            &gear, &[], &[], &[], &[1297], &[2], &mut dec,
        )
        .expect("rest decision hp short");
        assert_eq!(dec[4], 0.0, "sitting wins when HP is bottleneck");

        // eval_numbers_pass with NaN run_spd pulls 120.0 directly from StaticWorldData.class_templates.
        let mut np_out = [0.0; NUMBERS_PASS_OUT_LEN + NUMBERS_PASS_TERMS_LEN];
        let input = NumbersPassInput {
            class_id: 12,
            level: 50.0,
            has_weapon: true,
            gear,
            base_stats: [22.0, 21.0, 27.0, 41.0, 20.0, 39.0],
            raw_combat: [3.0, 6.0, 54.0, 41.0, 300.0, 0.0, 0.0, 40.0, 0.0, f64::NAN],
            effect_blocks: &[],
            effect_delta_ids: &[],
            effect_delta_vals: &[],
            passive_ids: &[],
            passive_levels: &[],
        };
        cat.eval_numbers_pass(&input, &mut np_out).expect("numbersPass from world");
        assert!(np_out[19] > 100.0, "runSpd resolved from StaticWorldData class template");

        // eval_formula_power matches eval_numbers_pass outputs when below hard caps.
        let mut fp_out = [0.0; FORMULA_POWER_OUT_LEN];
        let mut fp_terms = [0.0; FORMULA_POWER_TERMS_LEN];
        fp_terms.copy_from_slice(&np_out[20..49]);
        cat.eval_formula_power(
            12,
            50.0,
            true,
            &[22.0, 21.0, 27.0, 41.0, 20.0, 39.0],
            &[3.0, 6.0, 54.0, 41.0, 300.0, 0.0, 0.0, 40.0],
            &fp_terms,
            &mut fp_out,
        )
        .expect("formulaPower");
        assert_eq!(fp_out[0], np_out[3]); // maxHp
        assert_eq!(fp_out[1], np_out[5]); // pAtk
        assert_eq!(fp_out[2], np_out[6]); // mAtk
        assert_eq!(fp_out[3], np_out[7]); // pDef
        assert_eq!(fp_out[4], np_out[8]); // mDef
        assert_eq!(fp_out[5], np_out[13]); // atkSpd
        assert_eq!(fp_out[6], np_out[14]); // castSpd
        assert_eq!(fp_out[7], np_out[9]); // accur
        assert_eq!(fp_out[8], np_out[10]); // evasion
        assert_eq!(fp_out[9], np_out[11]); // critical
        assert_eq!(fp_out[10], np_out[15]); // con
        assert_eq!(fp_out[11], np_out[16]); // men

        // Explicit empty set_revitalize_hp/mp overrides must clear world fallback to 0.
        cat.set_revitalize_hp(Vec::new());
        cat.set_revitalize_mp(Vec::new());
        let (clr_hp, clr_mp) = cat
            .eval_rest_regen(12, 50.0, f64::NAN, f64::NAN, REST_POSTURE_SEATED, 1.0, 1.0, &gear, &[], &[], &[], &[], &[])
            .expect("cleared revitalize regen");
        assert_eq!(clr_hp, 0.0, "empty set_revitalize_hp must override shared world hp");
        assert_eq!(clr_mp, 0.0, "empty set_revitalize_mp must override shared world mp");
    }

    #[test]
    fn regen_posture_multiplier_distinguishes_sit_stand_walk_and_run() {
        assert_eq!(regen_posture_multiplier(true, false, false), 1.5);
        assert_eq!(regen_posture_multiplier(true, true, true), 1.5);
        assert_eq!(regen_posture_multiplier(false, false, false), 1.1);
        assert_eq!(regen_posture_multiplier(false, false, true), 1.1);
        assert_eq!(regen_posture_multiplier(false, true, true), 1.0);
        assert_eq!(regen_posture_multiplier(false, true, false), 0.7);
        assert_eq!(regen_state_multiplier(true, false), 1.5);
        assert_eq!(regen_state_multiplier(false, false), 1.1);
        assert_eq!(regen_state_multiplier(false, true), 0.7);
    }
}
