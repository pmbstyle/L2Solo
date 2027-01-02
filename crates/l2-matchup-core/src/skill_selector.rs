//! Pure safe Rust C4 combat skill selector & charge-plan evaluator.
//!
//! Single source of truth for `BotCombatUtility` (Hot Mass Siege / `BotAI` /
//! `BotPvpDefense` / `PartyArcherCombatPolicy` / `PartyPulling`) and
//! `ColdClassPolicy` (`BackgroundResolver` / `soloAttackScores`).
//!
//! Zero `napi-rs` coupling and zero per-turn heap allocations so this module
//! works identically inside Node.js (`l2-napi`) and a future standalone Rust
//! GameServer binary.

use crate::{js_round, NUM_VULNS};

pub const MAX_COMBAT_SKILLS: usize = 256;
pub const MAX_REJECTED: usize = 8;

pub const SKILL_I32_STRIDE: usize = 4;
pub const SKILL_F64_STRIDE: usize = 9;
pub const CTX_I32_LEN: usize = 12;
pub const CTX_F64_LEN: usize = 20;
pub const OUT_I32_LEN: usize = 28;
pub const OUT_F64_LEN: usize = 9;

pub const BOW_WEAPON_MASK: u32 = 32;
pub const MIN_BOW_SKILL_RANGE: f64 = 400.0;
pub const MIN_MAGE_APPROACH_RANGE: f64 = 600.0;

// Skill types matching C4SkillRules.
pub const SKILL_TYPE_OTHER: u8 = 0;
pub const SKILL_TYPE_DAMAGE: u8 = 1;
pub const SKILL_TYPE_DAMAGE_EFFECT: u8 = 2;
pub const SKILL_TYPE_DEATH_LINK: u8 = 3;
pub const SKILL_TYPE_FATAL: u8 = 4;
pub const SKILL_TYPE_DRAIN: u8 = 5;
pub const SKILL_TYPE_BLOW: u8 = 6;
pub const SKILL_TYPE_EFFECT: u8 = 7;
pub const SKILL_TYPE_CHARGE: u8 = 8;

// Static skill flags.
pub const SFLAG_PASSIVE: u32 = 1 << 0;
pub const SFLAG_SPELL: u32 = 1 << 1;
pub const SFLAG_TARGET_ENEMY: u32 = 1 << 2;
pub const SFLAG_NOT_USED_IN_C4: u32 = 1 << 3;
pub const SFLAG_UNDEAD_ONLY: u32 = 1 << 4;
pub const SFLAG_AREA_SOURCE: u32 = 1 << 5;
pub const SFLAG_IS_AURA: u32 = 1 << 6;
pub const SFLAG_HITS_AREA: u32 = 1 << 7;
pub const SFLAG_REQUIRES_REAR: u32 = 1 << 8;
pub const SFLAG_IS_DEBUFF: u32 = 1 << 9;
pub const SFLAG_SEMANTIC_DRAIN: u32 = 1 << 10;
pub const SFLAG_SEMANTIC_CHARGE: u32 = 1 << 11;
pub const SFLAG_HAS_HP_LIMIT: u32 = 1 << 12;
pub const SFLAG_HAS_ITEM_CONSUME: u32 = 1 << 13;

// Dynamic per-skill flags supplied per turn.
pub const DFLAG_BLOCKED_FEEDBACK: u8 = 1 << 0;
pub const DFLAG_REUSE_BLOCKED: u8 = 1 << 1;
pub const DFLAG_PREP_BLOCKED_FEEDBACK: u8 = 1 << 2;
pub const DFLAG_MISSING_ITEMS: u8 = 1 << 3;
pub const DFLAG_AURA_OUT_OF_AREA: u8 = 1 << 4;

// Role codes.
pub const ROLE_OTHER: i32 = 0;
pub const ROLE_MAGE: i32 = 1;
pub const ROLE_ARCHER: i32 = 2;
pub const ROLE_DAGGER: i32 = 3;
pub const ROLE_TANK: i32 = 4;
pub const ROLE_HEALER: i32 = 5;
pub const ROLE_BUFFER: i32 = 6;

// Mode flags.
pub const MODE_PVE: i32 = 1 << 0;
pub const MODE_PVP: i32 = 1 << 1;
pub const MODE_PARTY: i32 = 1 << 2;

// Stance codes.
pub const STANCE_BALANCED: i32 = 0;
pub const STANCE_AGGRESSIVE: i32 = 1;
pub const STANCE_DEFENSIVE: i32 = 2;
pub const STANCE_RANGED: i32 = 3;

// Turn flags.
pub const TFLAG_HAS_LOC: i32 = 1 << 0;
pub const TFLAG_IS_BEHIND_TARGET: i32 = 1 << 1;
pub const TFLAG_AVOID_AREA_DAMAGE: i32 = 1 << 2;
pub const TFLAG_TARGET_DEAD: i32 = 1 << 3;
pub const TFLAG_TARGET_UNDEAD: i32 = 1 << 4;
pub const TFLAG_SERVITOR_ACTIVE: i32 = 1 << 5;
pub const TFLAG_PRICE_ENABLED: i32 = 1 << 6;
pub const TFLAG_WANT_READY: i32 = 1 << 7;
pub const TFLAG_WANT_CHARGE: i32 = 1 << 8;
pub const TFLAG_COLLECT_REJECTED: i32 = 1 << 9;
pub const TFLAG_HAS_PRIORITIES: i32 = 1 << 10;
pub const TFLAG_IS_SINGLE_EVAL: i32 = 1 << 11;

// Winner reason bits (preserving exact BotCombatUtility.js reason order).
pub const RBIT_IN_RANGE: u32 = 1 << 0;
pub const RBIT_MAGE_SPELL: u32 = 1 << 1;
pub const RBIT_RANGED_ATTACK: u32 = 1 << 2;
pub const RBIT_DAGGER_BLOW: u32 = 1 << 3;
pub const RBIT_TANK_CONTROL: u32 = 1 << 4;
pub const RBIT_POLICY_ADJ: u32 = 1 << 5;
pub const RBIT_DRAIN_RECOVERS: u32 = 1 << 6;
pub const RBIT_DRAIN_NO_MISSING: u32 = 1 << 7;
pub const RBIT_RESERVE_SERVITOR: u32 = 1 << 8;
pub const RBIT_TARGET_EFFICIENCY: u32 = 1 << 9;

// Rejection reason codes.
pub const REJ_TARGET_DEAD: i32 = 1;
pub const REJ_NATIVE_BACKOFF: i32 = 2;
pub const REJ_REUSE: i32 = 3;
pub const REJ_WEAPON: i32 = 4;
pub const REJ_REAR_REQUIRED: i32 = 5;
pub const REJ_CHARGES: i32 = 6;
pub const REJ_MISSING_ITEMS: i32 = 7;
pub const REJ_MP_BUDGET: i32 = 8;
pub const REJ_OUT_OF_RANGE: i32 = 9;
pub const REJ_MP_PRICE: i32 = 10;

// Physical trait codes for weaponVulnStat resolution.
pub const PHYS_TRAIT_NONE: u8 = 0;
pub const PHYS_TRAIT_BOW: u8 = 1;
pub const PHYS_TRAIT_DAGGER: u8 = 2;

#[derive(Debug, Clone, Copy)]
pub struct CombatSkillEntry {
    pub flags: u32,
    pub skill_type: u8,
    pub elem_vuln_idx: u8,
    pub phys_trait_kind: u8,
    pub allowed_weapons: u32,
    pub required_charges: i32,
    pub hp_limit_pct: f64,
    pub hp_cost: f64,
    pub mp_cost: f64,
    pub distance: f64,
    pub aura_radius: f64,
    pub base_power: f64,
    pub hit_time_ms: f64,
    pub reuse_ms: f64,
    pub max_charges: f64,
}

impl CombatSkillEntry {
    #[inline]
    pub fn from_packed(i32_row: &[i32], f64_row: &[f64]) -> Self {
        let flags = i32_row[0] as u32;
        let meta = i32_row[1] as u32;
        let skill_type = (meta & 0xFF) as u8;
        let elem_vuln_idx = ((meta >> 8) & 0xFF) as u8;
        let phys_trait_kind = ((meta >> 16) & 0xFF) as u8;
        let allowed_weapons = i32_row[2] as u32;
        let required_charges = i32_row[3].max(0);
        Self {
            flags,
            skill_type,
            elem_vuln_idx: if elem_vuln_idx <= NUM_VULNS as u8 {
                elem_vuln_idx
            } else {
                0
            },
            phys_trait_kind,
            allowed_weapons,
            required_charges,
            hp_limit_pct: f64_row[0],
            hp_cost: nonneg_finite(f64_row[1]),
            mp_cost: nonneg_finite(f64_row[2]),
            distance: f64_row[3],
            aura_radius: f64_row[4],
            base_power: nonneg_finite(f64_row[5]),
            hit_time_ms: nonneg_finite(f64_row[6]),
            reuse_ms: nonneg_finite(f64_row[7]),
            max_charges: nonneg_finite(f64_row[8]),
        }
    }

    #[inline]
    pub fn is_offensive_type(&self) -> bool {
        matches!(
            self.skill_type,
            SKILL_TYPE_DAMAGE
                | SKILL_TYPE_DAMAGE_EFFECT
                | SKILL_TYPE_DEATH_LINK
                | SKILL_TYPE_FATAL
                | SKILL_TYPE_DRAIN
                | SKILL_TYPE_BLOW
                | SKILL_TYPE_EFFECT
        )
    }

    #[inline]
    pub fn vuln_index(&self, weapon_vuln_idx: u8) -> u8 {
        if (self.flags & SFLAG_SPELL) != 0 {
            return self.elem_vuln_idx;
        }
        // Exact HitRules.weaponVulnStat(weaponKind, trait, true):
        //   1) trait === 'bow' || weaponKind === 'Weapon.Bow' -> 1 (bowWpnVuln)
        //   2) weaponKind === 'Weapon.Blunt' || 'Weapon.BigBlunt' -> 2 (bluntWpnVuln)
        //   3) weaponKind === 'Weapon.Knife' || trait === 'dagger' -> 3 (daggerWpnVuln)
        if self.phys_trait_kind == PHYS_TRAIT_BOW || weapon_vuln_idx == 1 {
            1
        } else if weapon_vuln_idx == 2 {
            2
        } else if weapon_vuln_idx == 3 || self.phys_trait_kind == PHYS_TRAIT_DAGGER {
            3
        } else {
            0
        }
    }
}

#[inline]
fn nonneg_finite(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

#[inline]
fn clamp_f64(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

#[inline]
fn skill_power(skill_type: u8, base_power: f64, hp: f64, max_hp: f64) -> f64 {
    let max_h = if max_hp.is_finite() { max_hp } else { 0.0 };
    let cur_h = if hp.is_finite() { hp } else { 0.0 };
    if skill_type == SKILL_TYPE_DEATH_LINK {
        let ratio = if max_h > 0.0 { cur_h / max_h } else { 1.0 };
        let diff = 1.7165 - ratio;
        base_power * (diff * diff) * 0.577
    } else if skill_type == SKILL_TYPE_FATAL {
        let ratio = if max_h > 0.0 {
            clamp_f64(cur_h / max_h, 0.0, 1.0)
        } else {
            1.0
        };
        base_power * 3.5 * (1.0 - ratio)
    } else {
        base_power
    }
}

#[inline]
pub fn calc_skill_hit_ms(hit_time_ms: f64, spell: bool, atk_spd: f64, cast_spd: f64) -> f64 {
    let base = if hit_time_ms > 0.0 {
        hit_time_ms
    } else if spell {
        1000.0
    } else {
        600.0
    };
    let speed = if spell { cast_spd } else { atk_spd };
    let hit_time = (base / speed) * 333.0;
    if base >= 500.0 {
        hit_time.max(500.0)
    } else {
        hit_time
    }
}

/// Shared BotCombatUtility score for a learned offensive action *after*
/// eligibility checks, before personal priorities or target modifiers.
#[inline]
pub fn offensive_base_score(
    power: f64, cost: f64, range: f64, distance: f64, mage_spell: bool,
    role_code: i32, skill_type: u8,
) -> (f64, u32) {
    let mut reason_bits: u32 = 0;
    let mut score = 100.0 + (power + 1.0).log2() * 35.0 - cost * 1.5;

    let in_range = if mage_spell {
        distance <= range
    } else {
        range + 80.0 >= distance
    };
    if in_range {
        score += 100.0;
        reason_bits |= RBIT_IN_RANGE;
    } else {
        score -= ((distance - range) / 5.0).min(220.0);
    }

    if mage_spell {
        score += 170.0;
        reason_bits |= RBIT_MAGE_SPELL;
    }
    if role_code == ROLE_ARCHER && range >= 400.0 {
        score += 150.0;
        reason_bits |= RBIT_RANGED_ATTACK;
    }
    if role_code == ROLE_DAGGER && skill_type == SKILL_TYPE_BLOW {
        score += 220.0;
        reason_bits |= RBIT_DAGGER_BLOW;
    }
    if role_code == ROLE_TANK && skill_type == SKILL_TYPE_EFFECT {
        score += 90.0;
        reason_bits |= RBIT_TANK_CONTROL;
    }

    (score, reason_bits)
}

/// Exact `BotCombatUtility.policyAdjustment(skill, role, range, cost, maxMp, policy)`.
#[inline]
pub fn calc_policy_adjustment(
    base_power: f64,
    range: f64,
    cost: f64,
    max_mp: f64,
    priority: f64,
    stance_code: i32,
    defensive_reserve_ratio: f64,
) -> i32 {
    let mut adj = if priority.is_finite() {
        clamp_f64(priority, -50.0, 50.0)
    } else {
        0.0
    };
    if stance_code == STANCE_AGGRESSIVE {
        adj += (base_power / 40.0).max(0.0).min(18.0);
    } else if stance_code == STANCE_DEFENSIVE {
        let denom = max_mp.max(1.0);
        let affordable_reserve = (max_mp - cost) / denom;
        adj += if affordable_reserve >= defensive_reserve_ratio {
            10.0
        } else {
            -8.0
        };
    } else if stance_code == STANCE_RANGED {
        adj += if range >= 400.0 { 18.0 } else { -18.0 };
    }
    js_round(clamp_f64(adj, -68.0, 68.0)) as i32
}

#[derive(Debug, Clone, Copy)]
pub struct TurnContext {
    pub role_code: i32,
    pub mode_flags: i32,
    pub stance_code: i32,
    pub weapon_mask: u32,
    pub weapon_vuln_idx: u8,
    pub turn_flags: i32,
    pub single_idx: i32,
    pub existing_rejected_len: usize,

    pub bot_hp: f64,
    pub bot_max_hp: f64,
    pub bot_mp: f64,
    pub bot_max_mp: f64,
    pub current_charges: f64,
    pub distance: f64,
    pub reserve_ratio: f64,
    pub defensive_reserve_ratio: f64,
    pub target_phys_def_ratio: f64,
    pub target_mag_def_ratio: f64,

    pub price_p_atk: f64,
    pub price_p_def: f64,
    pub price_m_atk: f64,
    pub price_m_def: f64,
    pub price_target_hp: f64,
    pub price_attack_rate: f64,
    pub price_atk_spd: f64,
    pub price_cast_spd: f64,
    pub price_hunt_targets: f64,
    pub price_rest_ms_per_mp: f64,
}

impl TurnContext {
    pub fn from_slices(ctx_i32: &[i32], ctx_f64: &[f64]) -> Result<Self, &'static str> {
        if ctx_i32.len() < CTX_I32_LEN {
            return Err("ctx_i32 buffer too short");
        }
        if ctx_f64.len() < CTX_F64_LEN {
            return Err("ctx_f64 buffer too short");
        }
        let wv = ctx_i32[4];
        let weapon_vuln_idx = if (0..=3).contains(&wv) { wv as u8 } else { 0 };
        let existing_rej = if ctx_i32[7] > 0 {
            (ctx_i32[7] as usize).min(MAX_REJECTED)
        } else {
            0
        };
        Ok(Self {
            role_code: ctx_i32[0],
            mode_flags: ctx_i32[1],
            stance_code: ctx_i32[2],
            weapon_mask: ctx_i32[3] as u32,
            weapon_vuln_idx,
            turn_flags: ctx_i32[5],
            single_idx: ctx_i32[6],
            existing_rejected_len: existing_rej,

            bot_hp: ctx_f64[0],
            bot_max_hp: ctx_f64[1],
            bot_mp: ctx_f64[2],
            bot_max_mp: ctx_f64[3],
            current_charges: nonneg_finite(ctx_f64[4]),
            distance: nonneg_finite(ctx_f64[5]),
            reserve_ratio: if ctx_f64[6].is_finite() { ctx_f64[6] } else { 0.0 },
            defensive_reserve_ratio: if ctx_f64[7].is_finite() {
                ctx_f64[7]
            } else {
                0.10
            },
            target_phys_def_ratio: if ctx_f64[8].is_finite() && ctx_f64[8] > 0.0 {
                ctx_f64[8]
            } else {
                1.0
            },
            target_mag_def_ratio: if ctx_f64[9].is_finite() && ctx_f64[9] > 0.0 {
                ctx_f64[9]
            } else {
                1.0
            },

            price_p_atk: ctx_f64[10],
            price_p_def: ctx_f64[11],
            price_m_atk: ctx_f64[12],
            price_m_def: ctx_f64[13],
            price_target_hp: ctx_f64[14],
            price_attack_rate: ctx_f64[15],
            price_atk_spd: if ctx_f64[16].is_finite() && ctx_f64[16] > 1.0 {
                ctx_f64[16]
            } else {
                1.0
            },
            price_cast_spd: if ctx_f64[17].is_finite() && ctx_f64[17] > 1.0 {
                ctx_f64[17]
            } else {
                1.0
            },
            price_hunt_targets: if ctx_f64[18].is_finite() {
                ctx_f64[18]
            } else {
                0.0
            },
            price_rest_ms_per_mp: nonneg_finite(ctx_f64[19]),
        })
    }

    #[inline]
    fn flag(&self, bit: i32) -> bool {
        (self.turn_flags & bit) != 0
    }

    #[inline]
    fn has_valid_price_context(&self) -> bool {
        self.flag(TFLAG_PRICE_ENABLED)
            && self.price_p_atk.is_finite()
            && self.price_p_atk > 0.0
            && self.price_p_def.is_finite()
            && self.price_p_def > 0.0
            && self.price_m_def.is_finite()
            && self.price_m_def > 0.0
            && self.price_target_hp.is_finite()
            && self.price_target_hp > 0.0
            && self.price_attack_rate.is_finite()
    }
}

#[derive(Debug, Clone, Copy)]
struct EvalCandidate {
    idx: usize,
    score: f64,
    cost: f64,
    range: f64,
    approach_distance: f64,
    power: f64,
    effectiveness: f64,
    policy_adj: i32,
    class_adj: f64,
    reason_bits: u32,
    drain_intent: u8,
}

#[derive(Debug, Clone, Copy)]
struct ManaPriceVerdict {
    rate: f64,
    pays: bool,
}

/// Standalone mana-price evaluation matching `BotCombatUtility.manaPrice`.
#[allow(clippy::too_many_arguments)]
pub fn calc_mana_price_rate(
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
    let eff = if effectiveness.is_finite() {
        effectiveness
    } else {
        0.0
    };
    let pwr = if power.is_finite() { power } else { 0.0 };
    let raw = if spell {
        if !(m_def.is_finite() && m_def > 0.0) {
            return 0.0;
        }
        let boosted = if m_atk.is_finite() { m_atk } else { 0.0 };
        let root = if boosted > 0.0 { boosted.sqrt() } else { 0.0 };
        (91.0 * root * pwr) / m_def
    } else {
        if !(p_def.is_finite() && p_def > 0.0) {
            return 0.0;
        }
        let pa = if p_atk.is_finite() { p_atk } else { 0.0 };
        if is_blow {
            (70.0 * (pa + pwr)) / p_def.max(1.0)
        } else {
            (70.0 * (pa + pwr)) / p_def
        }
    };
    let mp = if total_mp.is_finite() && total_mp > 0.0 {
        total_mp
    } else {
        0.0
    };
    let extra = if extra_ms.is_finite() { extra_ms } else { 0.0 };
    let rest_ms = nonneg_finite(rest_ms_per_mp) * mp;
    let hits = if hunt_targets.is_finite() && hunt_targets > 1.0 && hits_area {
        hunt_targets
    } else {
        1.0
    };
    let hit_ms = calc_skill_hit_ms(
        nonneg_finite(hit_time_ms),
        spell,
        if atk_spd.is_finite() && atk_spd > 1.0 {
            atk_spd
        } else {
            1.0
        },
        if cast_spd.is_finite() && cast_spd > 1.0 {
            cast_spd
        } else {
            1.0
        },
    );
    let cap_hp = if target_hp.is_finite() { target_hp } else { 0.0 };
    let dmg = (raw * eff * hits).min(cap_hp);
    dmg / (hit_ms + extra + rest_ms).max(1.0)
}

#[inline]
fn eval_mana_price(
    ctx: &TurnContext,
    skill: &CombatSkillEntry,
    power: f64,
    effectiveness: f64,
    total_mp: f64,
    extra_ms: f64,
) -> ManaPriceVerdict {
    let rate = calc_mana_price_rate(
        (skill.flags & SFLAG_SPELL) != 0,
        skill.skill_type == SKILL_TYPE_BLOW,
        (skill.flags & SFLAG_HITS_AREA) != 0,
        skill.hit_time_ms,
        power,
        effectiveness,
        total_mp,
        extra_ms,
        ctx.price_p_atk,
        ctx.price_p_def,
        ctx.price_m_atk,
        ctx.price_m_def,
        ctx.price_target_hp,
        ctx.price_atk_spd,
        ctx.price_cast_spd,
        ctx.price_hunt_targets,
        ctx.price_rest_ms_per_mp,
    );
    ManaPriceVerdict {
        rate,
        pays: rate > ctx.price_attack_rate,
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_candidate(
    idx: usize,
    skill: &CombatSkillEntry,
    ctx: &TurnContext,
    target_vulns: &[f64; NUM_VULNS],
    dflag: u8,
    priority: f64,
    planned_charges: Option<f64>,
    rej_count: &mut usize,
    rej_indices: &mut [i32; MAX_REJECTED],
    rej_codes: &mut [i32; MAX_REJECTED],
    record_rejects: bool,
) -> Option<EvalCandidate> {
    let is_passive = (skill.flags & SFLAG_PASSIVE) != 0;
    let mut reject = |code: i32| -> Option<EvalCandidate> {
        if record_rejects && !is_passive && ctx.existing_rejected_len + *rej_count < MAX_REJECTED {
            rej_indices[*rej_count] = idx as i32;
            rej_codes[*rej_count] = code;
            *rej_count += 1;
        }
        None
    };

    if is_passive {
        return None;
    }
    if ctx.flag(TFLAG_TARGET_DEAD) {
        return reject(REJ_TARGET_DEAD);
    }
    if (dflag & DFLAG_BLOCKED_FEEDBACK) != 0 {
        return reject(REJ_NATIVE_BACKOFF);
    }
    if (dflag & DFLAG_REUSE_BLOCKED) != 0 {
        return reject(REJ_REUSE);
    }
    if (skill.flags & SFLAG_NOT_USED_IN_C4) != 0 {
        return None;
    }
    if (skill.flags & SFLAG_HAS_HP_LIMIT) != 0 && ctx.bot_hp.is_finite() && ctx.bot_max_hp.is_finite() {
        let hp_pct = (ctx.bot_hp / ctx.bot_max_hp.max(1.0)) * 100.0;
        if hp_pct > skill.hp_limit_pct {
            return None;
        }
    }
    let hp_or_zero = if ctx.bot_hp.is_finite() { ctx.bot_hp } else { 0.0 };
    if skill.hp_cost > 0.0 && skill.hp_cost >= hp_or_zero {
        return None;
    }
    if (skill.flags & SFLAG_UNDEAD_ONLY) != 0 && !ctx.flag(TFLAG_TARGET_UNDEAD) {
        return None;
    }
    if ctx.flag(TFLAG_AVOID_AREA_DAMAGE) && (skill.flags & SFLAG_AREA_SOURCE) != 0 {
        return None;
    }
    if skill.allowed_weapons != 0 && (skill.allowed_weapons & ctx.weapon_mask) == 0 {
        return reject(REJ_WEAPON);
    }
    if (skill.flags & SFLAG_REQUIRES_REAR) != 0 && !ctx.flag(TFLAG_IS_BEHIND_TARGET) {
        return reject(REJ_REAR_REQUIRED);
    }
    let required_charges = skill.required_charges as f64;
    let current_charges = planned_charges.unwrap_or(ctx.current_charges);
    if required_charges > current_charges {
        return reject(REJ_CHARGES);
    }
    if !skill.is_offensive_type() {
        return None;
    }
    if (skill.flags & SFLAG_TARGET_ENEMY) == 0 {
        return None;
    }
    if skill.skill_type == SKILL_TYPE_EFFECT && (skill.flags & SFLAG_IS_DEBUFF) != 0 {
        return None;
    }
    if (dflag & DFLAG_MISSING_ITEMS) != 0 {
        return reject(REJ_MISSING_ITEMS);
    }

    let is_spell = (skill.flags & SFLAG_SPELL) != 0;
    let mage_spell = ctx.role_code == ROLE_MAGE && is_spell;
    let caster_aura = mage_spell && (skill.flags & SFLAG_IS_AURA) != 0 && ctx.flag(TFLAG_HAS_LOC);
    let range = if caster_aura {
        skill.aura_radius
    } else {
        skill.distance
    };
    if !range.is_finite() || range < 0.0 {
        return None;
    }
    if (ctx.weapon_mask & BOW_WEAPON_MASK) != 0 && range < MIN_BOW_SKILL_RANGE {
        return None;
    }

    let mp = if ctx.bot_mp.is_finite() { ctx.bot_mp } else { 0.0 };
    let max_mp = if ctx.bot_max_mp.is_finite() && ctx.bot_max_mp > 0.0 {
        ctx.bot_max_mp.max(1.0)
    } else if mp > 0.0 {
        mp.max(1.0)
    } else {
        1.0
    };
    let cost = skill.mp_cost;
    if cost > mp || (mp - cost) / max_mp < ctx.reserve_ratio {
        return reject(REJ_MP_BUDGET);
    }

    let approach_distance = if mage_spell {
        (ctx.distance - range).max(0.0)
    } else {
        0.0
    };
    if caster_aura && (approach_distance > 0.0 || (dflag & DFLAG_AURA_OUT_OF_AREA) != 0) {
        return reject(REJ_OUT_OF_RANGE);
    }
    if approach_distance > 0.0
        && range < MIN_MAGE_APPROACH_RANGE
        && (ctx.mode_flags & MODE_PVE) != 0
    {
        return reject(REJ_OUT_OF_RANGE);
    }

    let mut power = skill_power(skill.skill_type, skill.base_power, ctx.bot_hp, ctx.bot_max_hp);
    if required_charges > 0.0 {
        power *= 0.8 + (0.201 * current_charges);
    }

    let (mut score, mut reason_bits) = offensive_base_score(
        power, cost, range, ctx.distance, mage_spell, ctx.role_code, skill.skill_type,
    );

    let policy_adj = calc_policy_adjustment(
        skill.base_power,
        range,
        cost,
        max_mp,
        priority,
        ctx.stance_code,
        ctx.defensive_reserve_ratio,
    );
    if policy_adj != 0 {
        score += policy_adj as f64;
        reason_bits |= RBIT_POLICY_ADJ;
    }

    let mut class_adj: f64 = 0.0;
    if (skill.flags & SFLAG_SEMANTIC_DRAIN) != 0 || skill.skill_type == SKILL_TYPE_DRAIN {
        let max_hp_or_zero = if ctx.bot_max_hp.is_finite() { ctx.bot_max_hp } else { 0.0 };
        let missing = max_hp_or_zero - hp_or_zero;
        if missing > 0.0 {
            class_adj += 18.0;
            reason_bits |= RBIT_DRAIN_RECOVERS;
        } else {
            class_adj -= 12.0;
            reason_bits |= RBIT_DRAIN_NO_MISSING;
        }
    }
    if ctx.flag(TFLAG_SERVITOR_ACTIVE) {
        let penalty = cost.min(20.0);
        class_adj -= penalty;
        reason_bits |= RBIT_RESERVE_SERVITOR;
    }
    score += class_adj;

    let vuln_idx = skill.vuln_index(ctx.weapon_vuln_idx);
    let vuln = if vuln_idx > 0 {
        target_vulns[(vuln_idx - 1) as usize]
    } else {
        1.0
    };
    let def_ratio = if is_spell {
        ctx.target_mag_def_ratio
    } else {
        ctx.target_phys_def_ratio
    };
    let effectiveness = vuln * def_ratio;
    score += js_round(180.0 * clamp_f64(effectiveness, 0.01, 2.0).log2());
    if effectiveness != 1.0 {
        reason_bits |= RBIT_TARGET_EFFICIENCY;
    }

    let drain_intent =
        if skill.skill_type == SKILL_TYPE_DRAIN && ctx.bot_hp < ctx.bot_max_hp {
            1
        } else {
            0
        };

    Some(EvalCandidate {
        idx,
        score: js_round(score),
        cost,
        range,
        approach_distance,
        power,
        effectiveness,
        policy_adj,
        class_adj,
        reason_bits,
        drain_intent,
    })
}

/// Core selector operating directly on a slice of `CombatSkillEntry` with zero heap allocations.
#[allow(clippy::too_many_arguments)]
pub fn select_turn_slice(
    skills: &[CombatSkillEntry],
    ctx: &TurnContext,
    target_vulns_raw: &[f64],
    dyn_flags: &[u8],
    priority_adj: &[f64],
    out_i32: &mut [i32],
    out_f64: &mut [f64],
) -> Result<(), &'static str> {
    if skills.len() > MAX_COMBAT_SKILLS {
        return Err("skill count exceeds MAX_COMBAT_SKILLS");
    }
    if target_vulns_raw.len() < NUM_VULNS {
        return Err("target_vulns buffer too short");
    }
    if dyn_flags.len() < skills.len() {
        return Err("dyn_flags buffer shorter than skill count");
    }
    if ctx.flag(TFLAG_HAS_PRIORITIES) && priority_adj.len() < skills.len() {
        return Err("priority_adj buffer shorter than skill count");
    }
    if out_i32.len() < OUT_I32_LEN {
        return Err("out_i32 buffer too short");
    }
    if out_f64.len() < OUT_F64_LEN {
        return Err("out_f64 buffer too short");
    }

    let mut target_vulns = [1.0f64; NUM_VULNS];
    for i in 0..NUM_VULNS {
        let v = target_vulns_raw[i];
        target_vulns[i] = if v.is_finite() && v >= 0.0 { v } else { 1.0 };
    }

    // Clear output slots.
    for slot in out_i32.iter_mut().take(OUT_I32_LEN) {
        *slot = 0;
    }
    out_i32[0] = -1; // ready_idx
    out_i32[5] = -1; // charge_prep_idx
    out_i32[6] = -1; // charge_spender_idx
    for slot in out_f64.iter_mut().take(OUT_F64_LEN) {
        *slot = 0.0;
    }

    let has_prios = ctx.flag(TFLAG_HAS_PRIORITIES);
    let record_rejects = ctx.flag(TFLAG_COLLECT_REJECTED);
    let mut rej_count: usize = 0;
    let mut rej_indices = [0i32; MAX_REJECTED];
    let mut rej_codes = [0i32; MAX_REJECTED];
    let mut mana_price_rejected: i32 = 0;

    // Single-skill evaluation fast path (BotCombatUtility.evaluate).
    if ctx.flag(TFLAG_IS_SINGLE_EVAL) {
        if ctx.single_idx >= 0 && (ctx.single_idx as usize) < skills.len() {
            let idx = ctx.single_idx as usize;
            let prio = if has_prios { priority_adj[idx] } else { 0.0 };
            if let Some(cand) = evaluate_candidate(
                idx,
                &skills[idx],
                ctx,
                &target_vulns,
                dyn_flags[idx],
                prio,
                None,
                &mut rej_count,
                &mut rej_indices,
                &mut rej_codes,
                record_rejects,
            ) {
                write_ready(out_i32, out_f64, &cand);
            }
        }
        write_rejects(out_i32, rej_count, &rej_indices, &rej_codes, 0);
        return Ok(());
    }

    let want_ready = ctx.flag(TFLAG_WANT_READY);
    let want_charge = ctx.flag(TFLAG_WANT_CHARGE);

    // Collect valid charge-preparation indices on stack (zero heap allocation).
    let mut prep_indices = [0usize; MAX_COMBAT_SKILLS];
    let mut prep_len: usize = 0;
    if want_charge {
        for (i, sk) in skills.iter().enumerate() {
            if (sk.flags & SFLAG_SEMANTIC_CHARGE) == 0
                || (sk.flags & (SFLAG_PASSIVE | SFLAG_NOT_USED_IN_C4)) != 0
            {
                continue;
            }
            if (dyn_flags[i] & (DFLAG_REUSE_BLOCKED | DFLAG_PREP_BLOCKED_FEEDBACK)) != 0 {
                continue;
            }
            if sk.allowed_weapons != 0 && (sk.allowed_weapons & ctx.weapon_mask) == 0 {
                continue;
            }
            prep_indices[prep_len] = i;
            prep_len += 1;
        }
    }

    // Evaluate `ready` if caller requested it OR if charge plan has preparation skills to compare against.
    let need_ready = want_ready || (want_charge && prep_len > 0);
    let mut best_ready: Option<EvalCandidate> = None;
    let mut best_ready_rate: f64 = -1.0;

    if need_ready {
        let price_enabled = ctx.has_valid_price_context();
        // Pass 1: evaluate all candidates in skills order so non-price rejections precede mp_price.
        let mut passing = [EvalCandidate {
            idx: 0,
            score: 0.0,
            cost: 0.0,
            range: 0.0,
            approach_distance: 0.0,
            power: 0.0,
            effectiveness: 1.0,
            policy_adj: 0,
            class_adj: 0.0,
            reason_bits: 0,
            drain_intent: 0,
        }; MAX_COMBAT_SKILLS];
        let mut pass_len: usize = 0;

        for (i, sk) in skills.iter().enumerate() {
            if ctx.role_code == ROLE_MAGE && (sk.flags & SFLAG_SPELL) == 0 {
                continue;
            }
            let prio = if has_prios { priority_adj[i] } else { 0.0 };
            if let Some(cand) = evaluate_candidate(
                i,
                sk,
                ctx,
                &target_vulns,
                dyn_flags[i],
                prio,
                None,
                &mut rej_count,
                &mut rej_indices,
                &mut rej_codes,
                record_rejects,
            ) {
                passing[pass_len] = cand;
                pass_len += 1;
            }
        }

        // Pass 2: mana pricing filter & stable best-pick reduction.
        for cand in passing.iter().take(pass_len) {
            let rate = if price_enabled {
                let verdict = eval_mana_price(
                    ctx,
                    &skills[cand.idx],
                    cand.power,
                    cand.effectiveness,
                    cand.cost,
                    0.0,
                );
                if !verdict.pays {
                    mana_price_rejected += 1;
                    if record_rejects && ctx.existing_rejected_len + rej_count < MAX_REJECTED {
                        rej_indices[rej_count] = cand.idx as i32;
                        rej_codes[rej_count] = REJ_MP_PRICE;
                        rej_count += 1;
                    }
                    continue;
                }
                verdict.rate
            } else {
                -1.0
            };

            let beats = match best_ready {
                None => true,
                Some(prev) => {
                    if cand.approach_distance != prev.approach_distance {
                        cand.approach_distance < prev.approach_distance
                    } else if price_enabled && rate != best_ready_rate {
                        rate > best_ready_rate
                    } else {
                        cand.score > prev.score
                    }
                }
            };
            if beats {
                best_ready = Some(*cand);
                best_ready_rate = rate;
            }
        }
    }

    if want_ready {
        if let Some(ref ready) = best_ready {
            write_ready(out_i32, out_f64, ready);
        }
    }

    // Charge plan search (only when caller wants charge AND at least one preparation skill exists).
    if want_charge && prep_len > 0 {
        let current = ctx.current_charges;
        let mp = nonneg_finite(ctx.bot_mp);
        let max_mp = if ctx.bot_max_mp.is_finite() && ctx.bot_max_mp > 0.0 {
            ctx.bot_max_mp.max(1.0)
        } else if mp > 0.0 {
            mp.max(1.0)
        } else {
            1.0
        };
        let price_enabled = ctx.has_valid_price_context();
        let mut dummy_rej = 0usize;
        let mut dummy_idx = [0i32; MAX_REJECTED];
        let mut dummy_codes = [0i32; MAX_REJECTED];

        let mut best_charge: Option<(usize, usize, i32, i32, f64, f64)> = None;

        for (si, spender) in skills.iter().enumerate() {
            let needed = spender.required_charges as f64;
            if needed <= current {
                continue;
            }
            let prio = if has_prios { priority_adj[si] } else { 0.0 };
            let Some(decision) = evaluate_candidate(
                si,
                spender,
                ctx,
                &target_vulns,
                dyn_flags[si],
                prio,
                Some(needed),
                &mut dummy_rej,
                &mut dummy_idx,
                &mut dummy_codes,
                false,
            ) else {
                continue;
            };
            let casts = needed - current;
            for &pi in prep_indices.iter().take(prep_len) {
                let prep = &skills[pi];
                let cap = prep.max_charges;
                if cap < needed || cap <= current {
                    continue;
                }
                let prep_cost = prep.mp_cost * casts;
                let total_mp = prep_cost + decision.cost;
                if total_mp > mp || (mp - total_mp) / max_mp < ctx.reserve_ratio {
                    continue;
                }
                if price_enabled {
                    let prep_hit_ms = calc_skill_hit_ms(
                        prep.hit_time_ms,
                        (prep.flags & SFLAG_SPELL) != 0,
                        ctx.price_atk_spd,
                        ctx.price_cast_spd,
                    );
                    let verdict = eval_mana_price(
                        ctx,
                        spender,
                        decision.power,
                        decision.effectiveness,
                        total_mp,
                        casts * prep_hit_ms,
                    );
                    if !verdict.pays {
                        continue;
                    }
                }
                let score = decision.score - casts * 25.0 - prep_cost * 1.5;
                if let Some(ref ready) = best_ready {
                    if ready.score >= score {
                        continue;
                    }
                }
                let better = match best_charge {
                    None => true,
                    Some((_, _, _, _, _, prev_score)) => score > prev_score,
                };
                if better {
                    best_charge = Some((
                        pi,
                        si,
                        spender.required_charges,
                        js_round(casts) as i32,
                        total_mp,
                        score,
                    ));
                }
            }
        }

        if let Some((pi, si, req, casts_i, total_mp, score)) = best_charge {
            out_i32[5] = pi as i32;
            out_i32[6] = si as i32;
            out_i32[7] = req;
            out_i32[8] = casts_i;
            out_f64[6] = total_mp;
            out_f64[7] = score;
        }
    }

    write_rejects(
        out_i32,
        rej_count,
        &rej_indices,
        &rej_codes,
        mana_price_rejected,
    );
    Ok(())
}

#[inline]
fn write_ready(out_i32: &mut [i32], out_f64: &mut [f64], cand: &EvalCandidate) {
    out_i32[0] = cand.idx as i32;
    out_i32[1] = cand.policy_adj;
    out_i32[2] = 0;
    out_i32[3] = cand.reason_bits as i32;
    out_i32[4] = cand.drain_intent as i32;
    out_f64[0] = cand.score;
    out_f64[1] = cand.cost;
    out_f64[2] = cand.range;
    out_f64[3] = cand.approach_distance;
    out_f64[4] = cand.power;
    out_f64[5] = cand.effectiveness;
    out_f64[8] = cand.class_adj;
}

#[inline]
fn write_rejects(
    out_i32: &mut [i32],
    rej_count: usize,
    rej_indices: &[i32; MAX_REJECTED],
    rej_codes: &[i32; MAX_REJECTED],
    mana_price_rejected: i32,
) {
    out_i32[9] = rej_count as i32;
    out_i32[10] = mana_price_rejected;
    for i in 0..rej_count {
        out_i32[12 + i] = rej_indices[i];
        out_i32[20 + i] = rej_codes[i];
    }
}

/// Exact `ColdClassPolicy.soloAttackScores` across all compiled skills against `NEUTRAL_TARGET`.
/// Writes `180 * log2(rate)` into `out_scores[i]` for every valid skill with `rate > 0`, else `NaN`.
pub fn solo_attack_scores_slice(
    skills: &[CombatSkillEntry],
    ctx: &TurnContext,
    out_scores: &mut [f64],
) -> Result<(), &'static str> {
    if skills.len() > MAX_COMBAT_SKILLS {
        return Err("skill count exceeds MAX_COMBAT_SKILLS");
    }
    if out_scores.len() < skills.len() {
        return Err("out_scores buffer shorter than skill count");
    }
    let neutral_vulns = [1.0f64; NUM_VULNS];
    let mut dummy_rej = 0usize;
    let mut dummy_idx = [0i32; MAX_REJECTED];
    let mut dummy_codes = [0i32; MAX_REJECTED];

    let price_enabled = ctx.has_valid_price_context();
    for (i, sk) in skills.iter().enumerate() {
        out_scores[i] = f64::NAN;
        if !price_enabled {
            continue;
        }
        let Some(verdict) = evaluate_candidate(
            i,
            sk,
            ctx,
            &neutral_vulns,
            0,
            0.0,
            None,
            &mut dummy_rej,
            &mut dummy_idx,
            &mut dummy_codes,
            false,
        ) else {
            continue;
        };
        let hit_ms = calc_skill_hit_ms(
            sk.hit_time_ms,
            (sk.flags & SFLAG_SPELL) != 0,
            ctx.price_atk_spd,
            ctx.price_cast_spd,
        );
        let recast = (sk.reuse_ms - hit_ms).max(0.0);
        let priced = eval_mana_price(ctx, sk, verdict.power, verdict.effectiveness, verdict.cost, recast);
        if priced.rate > 0.0 {
            out_scores[i] = 180.0 * priced.rate.log2();
        }
    }
    Ok(())
}

/// Pre-compiled immutable bot skill set cached once per `SkillModel` array / cold profile.
#[derive(Debug, Clone)]
pub struct CompiledCombatSkillSet {
    skills: Vec<CombatSkillEntry>,
    has_charge_prep: bool,
    has_rear_required: bool,
    has_item_consume: bool,
    has_aura: bool,
    elem_vulns_mask: u16,
    has_phys_skill: bool,
    has_phys_bow_trait: bool,
    has_phys_dagger_trait: bool,
}

impl CompiledCombatSkillSet {
    pub fn compile(i32_packed: &[i32], f64_packed: &[f64], count: usize) -> Result<Self, &'static str> {
        if count > MAX_COMBAT_SKILLS {
            return Err("skill count exceeds MAX_COMBAT_SKILLS");
        }
        if i32_packed.len() < count * SKILL_I32_STRIDE {
            return Err("skill i32 buffer too short");
        }
        if f64_packed.len() < count * SKILL_F64_STRIDE {
            return Err("skill f64 buffer too short");
        }
        let mut skills = Vec::with_capacity(count);
        let mut has_charge_prep = false;
        let mut has_rear_required = false;
        let mut has_item_consume = false;
        let mut has_aura = false;
        let mut elem_vulns_mask: u16 = 0;
        let mut has_phys_skill = false;
        let mut has_phys_bow_trait = false;
        let mut has_phys_dagger_trait = false;

        for i in 0..count {
            let entry = CombatSkillEntry::from_packed(
                &i32_packed[i * SKILL_I32_STRIDE..(i + 1) * SKILL_I32_STRIDE],
                &f64_packed[i * SKILL_F64_STRIDE..(i + 1) * SKILL_F64_STRIDE],
            );
            if (entry.flags & SFLAG_SEMANTIC_CHARGE) != 0
                && (entry.flags & (SFLAG_PASSIVE | SFLAG_NOT_USED_IN_C4)) == 0
            {
                has_charge_prep = true;
            }
            if (entry.flags & SFLAG_REQUIRES_REAR) != 0 {
                has_rear_required = true;
            }
            if (entry.flags & SFLAG_HAS_ITEM_CONSUME) != 0 {
                has_item_consume = true;
            }
            if (entry.flags & SFLAG_IS_AURA) != 0 {
                has_aura = true;
            }
            if (entry.flags & SFLAG_SPELL) != 0 {
                if entry.elem_vuln_idx >= 1 && entry.elem_vuln_idx <= NUM_VULNS as u8 {
                    elem_vulns_mask |= 1u16 << (entry.elem_vuln_idx - 1);
                }
            } else {
                has_phys_skill = true;
                if entry.phys_trait_kind == PHYS_TRAIT_BOW {
                    has_phys_bow_trait = true;
                } else if entry.phys_trait_kind == PHYS_TRAIT_DAGGER {
                    has_phys_dagger_trait = true;
                }
            }
            skills.push(entry);
        }

        Ok(Self {
            skills,
            has_charge_prep,
            has_rear_required,
            has_item_consume,
            has_aura,
            elem_vulns_mask,
            has_phys_skill,
            has_phys_bow_trait,
            has_phys_dagger_trait,
        })
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.skills.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    #[inline]
    pub fn has_charge_prep(&self) -> bool {
        self.has_charge_prep
    }

    #[inline]
    pub fn has_rear_required(&self) -> bool {
        self.has_rear_required
    }

    #[inline]
    pub fn has_item_consume(&self) -> bool {
        self.has_item_consume
    }

    #[inline]
    pub fn has_aura(&self) -> bool {
        self.has_aura
    }

    /// Exact 9-bit mask of target vulnerability stats (`bowWpnVuln..darkVuln`) this skillset can read.
    #[inline]
    pub fn needed_vulns_mask(&self, weapon_vuln_idx: u8) -> u16 {
        let mut mask = self.elem_vulns_mask;
        if weapon_vuln_idx >= 1 && weapon_vuln_idx <= 3 {
            mask |= 1u16 << (weapon_vuln_idx - 1);
        }
        if self.has_phys_skill {
            if self.has_phys_bow_trait {
                mask |= 1u16 << 0; // bowWpnVuln
            }
            if self.has_phys_dagger_trait && weapon_vuln_idx != 1 && weapon_vuln_idx != 2 {
                mask |= 1u16 << 2; // daggerWpnVuln
            }
        }
        mask
    }

    #[allow(clippy::too_many_arguments)]
    pub fn select_turn(
        &self,
        ctx_i32: &[i32],
        ctx_f64: &[f64],
        target_vulns: &[f64],
        dyn_flags: &[u8],
        priority_adj: &[f64],
        out_i32: &mut [i32],
        out_f64: &mut [f64],
    ) -> Result<(), &'static str> {
        let ctx = TurnContext::from_slices(ctx_i32, ctx_f64)?;
        select_turn_slice(
            &self.skills,
            &ctx,
            target_vulns,
            dyn_flags,
            priority_adj,
            out_i32,
            out_f64,
        )
    }

    pub fn solo_attack_scores(
        &self,
        ctx_i32: &[i32],
        ctx_f64: &[f64],
        out_scores: &mut [f64],
    ) -> Result<(), &'static str> {
        let ctx = TurnContext::from_slices(ctx_i32, ctx_f64)?;
        solo_attack_scores_slice(&self.skills, &ctx, out_scores)
    }
}

/// Ephemeral one-shot selector for uncached mock/dynamic skill lists (stack-backed, zero heap).
#[allow(clippy::too_many_arguments)]
pub fn select_turn_ephemeral(
    skill_i32: &[i32],
    skill_f64: &[f64],
    count: usize,
    ctx_i32: &[i32],
    ctx_f64: &[f64],
    target_vulns: &[f64],
    dyn_flags: &[u8],
    priority_adj: &[f64],
    out_i32: &mut [i32],
    out_f64: &mut [f64],
) -> Result<(), &'static str> {
    if count > MAX_COMBAT_SKILLS {
        return Err("skill count exceeds MAX_COMBAT_SKILLS");
    }
    if skill_i32.len() < count * SKILL_I32_STRIDE {
        return Err("skill_i32 buffer too short");
    }
    if skill_f64.len() < count * SKILL_F64_STRIDE {
        return Err("skill_f64 buffer too short");
    }
    let ctx = TurnContext::from_slices(ctx_i32, ctx_f64)?;
    let mut stack_skills = [CombatSkillEntry {
        flags: 0,
        skill_type: 0,
        elem_vuln_idx: 0,
        phys_trait_kind: 0,
        allowed_weapons: 0,
        required_charges: 0,
        hp_limit_pct: f64::NAN,
        hp_cost: 0.0,
        mp_cost: 0.0,
        distance: 0.0,
        aura_radius: f64::NAN,
        base_power: 0.0,
        hit_time_ms: 0.0,
        reuse_ms: 0.0,
        max_charges: 0.0,
    }; MAX_COMBAT_SKILLS];
    for i in 0..count {
        stack_skills[i] = CombatSkillEntry::from_packed(
            &skill_i32[i * SKILL_I32_STRIDE..(i + 1) * SKILL_I32_STRIDE],
            &skill_f64[i * SKILL_F64_STRIDE..(i + 1) * SKILL_F64_STRIDE],
        );
    }
    select_turn_slice(
        &stack_skills[..count],
        &ctx,
        target_vulns,
        dyn_flags,
        priority_adj,
        out_i32,
        out_f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_meta(skill_type: u8, elem_vuln: u8, phys_trait: u8) -> i32 {
        ((skill_type as u32) | ((elem_vuln as u32) << 8) | ((phys_trait as u32) << 16)) as i32
    }

    fn default_ctx(role_code: i32) -> ([i32; CTX_I32_LEN], [f64; CTX_F64_LEN]) {
        let mut ci = [0i32; CTX_I32_LEN];
        ci[0] = role_code;
        ci[1] = MODE_PVE;
        ci[2] = STANCE_BALANCED;
        ci[5] = TFLAG_WANT_READY | TFLAG_COLLECT_REJECTED;
        ci[6] = -1;
        let mut cf = [0.0f64; CTX_F64_LEN];
        cf[0] = 1000.0; // hp
        cf[1] = 1000.0; // max_hp
        cf[2] = 1000.0; // mp
        cf[3] = 1000.0; // max_mp
        cf[6] = 0.10; // reserve
        cf[7] = 0.10; // defensive reserve
        cf[8] = 1.0; // phys def ratio
        cf[9] = 1.0; // mag def ratio
        cf[16] = 300.0; // atk_spd
        cf[17] = 333.0; // cast_spd
        (ci, cf)
    }

    #[test]
    fn mana_pricing_picks_cheaper_nuke_as_mp_drops_and_area_on_pack() {
        // Skill 0: fast expensive nuke (power 100, mp 50, hitTime 1500)
        // Skill 1: slower cheap nuke (power 70, mp 15, hitTime 2500)
        // Skill 2: area nuke (power 60, mp 45, hitTime 2500, hitsArea)
        let i32_buf = [
            (SFLAG_SPELL | SFLAG_TARGET_ENEMY) as i32,
            pack_meta(SKILL_TYPE_DAMAGE, 4, 0),
            0,
            0,
            (SFLAG_SPELL | SFLAG_TARGET_ENEMY) as i32,
            pack_meta(SKILL_TYPE_DAMAGE, 0, 0),
            0,
            0,
            (SFLAG_SPELL | SFLAG_TARGET_ENEMY | SFLAG_HITS_AREA) as i32,
            pack_meta(SKILL_TYPE_DAMAGE, 4, 0),
            0,
            0,
        ];
        let f64_buf = [
            f64::NAN, 0.0, 50.0, 900.0, f64::NAN, 100.0, 1500.0, 0.0, 0.0,
            f64::NAN, 0.0, 15.0, 900.0, f64::NAN, 70.0, 2500.0, 0.0, 0.0,
            f64::NAN, 0.0, 45.0, 900.0, f64::NAN, 60.0, 2500.0, 0.0, 0.0,
        ];
        let set = CompiledCombatSkillSet::compile(&i32_buf, &f64_buf, 3).expect("compile");
        assert_eq!(set.needed_vulns_mask(0), 1 << 3); // fireVuln only

        let (mut ci, mut cf) = default_ctx(ROLE_MAGE);
        ci[5] |= TFLAG_PRICE_ENABLED;
        cf[6] = 0.0;
        cf[10] = 200.0;
        cf[11] = 400.0;
        cf[12] = 900.0;
        cf[13] = 300.0;
        cf[14] = 5000.0;
        cf[15] = 0.0; // caster weapon attackRate = 0
        cf[18] = 1.0; // huntTargets = 1
        cf[19] = 0.0; // full MP -> restMsPerMp = 0

        let vulns = [1.0f64; NUM_VULNS];
        let dflags = [0u8; 3];
        let mut oi = [0i32; OUT_I32_LEN];
        let mut of = [0.0f64; OUT_F64_LEN];

        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("full mp");
        assert_eq!(oi[0], 0, "full MP mage picks fast high-power nuke");

        // High rest cost per MP -> cheap nuke wins.
        cf[19] = 300.0;
        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("low mp");
        assert_eq!(oi[0], 1, "expensive rest picks cheaper nuke");

        // Full MP on a 3-mob pack -> area nuke wins.
        cf[19] = 0.0;
        cf[18] = 3.0;
        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("pack");
        assert_eq!(oi[0], 2, "3-mob pack picks area nuke");
    }

    #[test]
    fn charge_plan_prepares_spender_and_respects_cap_and_area_safety() {
        // Skill 0: Focus Force (CHARGE, maxCharges=1, mp=7, allowed=dual_fist)
        // Skill 1: Force Blaster (DAMAGE, reqCharges=1, mp=21, power=200)
        // Skill 2: Area Spender (DAMAGE, reqCharges=2, mp=21, power=400, AREA_SOURCE)
        let i32_buf = [
            SFLAG_SEMANTIC_CHARGE as i32,
            pack_meta(SKILL_TYPE_CHARGE, 0, 0),
            0,
            0,
            SFLAG_TARGET_ENEMY as i32,
            pack_meta(SKILL_TYPE_DAMAGE, 0, 0),
            0,
            1,
            (SFLAG_TARGET_ENEMY | SFLAG_AREA_SOURCE) as i32,
            pack_meta(SKILL_TYPE_DAMAGE, 0, 0),
            0,
            2,
        ];
        let f64_buf = [
            f64::NAN, 0.0, 7.0, 0.0, f64::NAN, 1.0, 1000.0, 0.0, 1.0,
            f64::NAN, 0.0, 21.0, 600.0, f64::NAN, 200.0, 1000.0, 0.0, 0.0,
            f64::NAN, 0.0, 21.0, 600.0, f64::NAN, 400.0, 1000.0, 0.0, 0.0,
        ];
        let set = CompiledCombatSkillSet::compile(&i32_buf, &f64_buf, 3).expect("compile");
        assert!(set.has_charge_prep());

        let (mut ci, mut cf) = default_ctx(ROLE_OTHER);
        ci[5] = TFLAG_WANT_READY | TFLAG_WANT_CHARGE | TFLAG_COLLECT_REJECTED;
        cf[2] = 100.0;
        cf[3] = 100.0;
        cf[4] = 0.0; // 0 charges
        let vulns = [1.0f64; NUM_VULNS];
        let dflags = [0u8; 3];
        let mut oi = [0i32; OUT_I32_LEN];
        let mut of = [0.0f64; OUT_F64_LEN];

        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("charge plan");
        assert_eq!(oi[0], -1, "no ready attack at 0 charges");
        assert_eq!(oi[5], 0, "picks Focus Force to prepare");
        assert_eq!(oi[6], 1, "targets 1-charge Force Blaster (cap=1 blocks 2-charge spender)");
        assert_eq!(oi[7], 1);
        assert_eq!(oi[8], 1);
        assert!((of[6] - 28.0).abs() < 1e-9);

        // With 1 charge already, Force Blaster is ready and no prep is needed.
        cf[4] = 1.0;
        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("ready spender");
        assert_eq!(oi[0], 1, "ready Force Blaster fires");
        assert_eq!(oi[5], -1, "no preparation needed when already ready");

        // Positive & negative control for TFLAG_AVOID_AREA_DAMAGE with cap=2 (so cap allows skill 2).
        let mut f64_cap2 = f64_buf;
        f64_cap2[8] = 2.0; // Focus Force cap = 2
        let set_cap2 = CompiledCombatSkillSet::compile(&i32_buf, &f64_cap2, 3).expect("cap2");
        cf[4] = 0.0;
        let dflags_block_s1 = [0u8, DFLAG_REUSE_BLOCKED, 0u8];
        ci[5] = TFLAG_WANT_READY | TFLAG_WANT_CHARGE;
        set_cap2
            .select_turn(&ci, &cf, &vulns, &dflags_block_s1, &[], &mut oi, &mut of)
            .expect("area allowed");
        assert_eq!(oi[5], 0, "prepares for 2-charge area spender when area damage is allowed");
        assert_eq!(oi[6], 2);
        ci[5] |= TFLAG_AVOID_AREA_DAMAGE;
        set_cap2
            .select_turn(&ci, &cf, &vulns, &dflags_block_s1, &[], &mut oi, &mut of)
            .expect("area forbidden");
        assert_eq!(oi[5], -1, "TFLAG_AVOID_AREA_DAMAGE must block preparing an area spender");
    }

    #[test]
    fn enforces_bounds_and_rejects_bow_melee_and_rear_gate() {
        // Skill 0: short-range power strike (range 40) - rejected for bow!
        // Skill 1: rear-only blow (range 40, rear required) - rejected if not behind!
        let i32_buf = [
            SFLAG_TARGET_ENEMY as i32,
            pack_meta(SKILL_TYPE_DAMAGE, 0, 0),
            0,
            0,
            (SFLAG_TARGET_ENEMY | SFLAG_REQUIRES_REAR) as i32,
            pack_meta(SKILL_TYPE_BLOW, 0, PHYS_TRAIT_DAGGER),
            0,
            0,
        ];
        let f64_buf = [
            f64::NAN, 0.0, 10.0, 40.0, f64::NAN, 100.0, 1000.0, 0.0, 0.0,
            f64::NAN, 0.0, 10.0, 40.0, f64::NAN, 300.0, 1000.0, 0.0, 0.0,
        ];
        let set = CompiledCombatSkillSet::compile(&i32_buf, &f64_buf, 2).expect("compile");
        assert!(set.has_rear_required());

        let (mut ci, cf) = default_ctx(ROLE_ARCHER);
        ci[3] = BOW_WEAPON_MASK as i32;
        let vulns = [1.0f64; NUM_VULNS];
        let dflags = [0u8; 2];
        let mut oi = [0i32; OUT_I32_LEN];
        let mut of = [0.0f64; OUT_F64_LEN];

        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("bow rejects short skill");
        assert_eq!(oi[0], -1);
        assert_eq!(oi[9], 1);
        assert_eq!(oi[20], REJ_REAR_REQUIRED);

        // Switch to dagger behind target -> rear blow wins.
        ci[0] = ROLE_DAGGER;
        ci[3] = 0;
        ci[5] |= TFLAG_IS_BEHIND_TARGET;
        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("dagger behind");
        assert_eq!(oi[0], 1);
        assert!((oi[3] as u32 & RBIT_DAGGER_BLOW) != 0);

        // Overflowing count returns Err cleanly.
        assert!(CompiledCombatSkillSet::compile(&[], &[], MAX_COMBAT_SKILLS + 1).is_err());
    }

    #[test]
    fn handles_hp_limit_nan_max_hp_death_link_fatal_and_stances() {
        // Skill 0: Death Link with hpLimit 30%
        // Skill 1: Fatal Strike (power scales 3.5x as HP -> 0)
        // Skill 2: Drain (prefers missing HP, servitor penalty)
        let i32_buf = [
            (SFLAG_SPELL | SFLAG_TARGET_ENEMY | SFLAG_HAS_HP_LIMIT) as i32,
            pack_meta(SKILL_TYPE_DEATH_LINK, 9, 0),
            0,
            0,
            SFLAG_TARGET_ENEMY as i32,
            pack_meta(SKILL_TYPE_FATAL, 0, 0),
            0,
            0,
            (SFLAG_SPELL | SFLAG_TARGET_ENEMY | SFLAG_SEMANTIC_DRAIN) as i32,
            pack_meta(SKILL_TYPE_DRAIN, 9, 0),
            0,
            0,
        ];
        let f64_buf = [
            30.0, 0.0, 40.0, 900.0, f64::NAN, 100.0, 2000.0, 3000.0, 0.0,
            f64::NAN, 0.0, 30.0, 40.0, f64::NAN, 100.0, 1000.0, 2000.0, 0.0,
            f64::NAN, 0.0, 50.0, 600.0, f64::NAN, 80.0, 3000.0, 10000.0, 0.0,
        ];
        let set = CompiledCombatSkillSet::compile(&i32_buf, &f64_buf, 3).expect("compile");
        let vulns = [1.0f64; NUM_VULNS];
        let dflags = [0u8; 3];
        let mut oi = [0i32; OUT_I32_LEN];
        let mut of = [0.0f64; OUT_F64_LEN];

        // When bot_max_hp is NaN, hpLimit does not reject (matching JS Math.max(1, NaN) === NaN).
        let (mut ci, mut cf) = default_ctx(ROLE_OTHER);
        ci[5] = TFLAG_IS_SINGLE_EVAL;
        ci[6] = 0;
        cf[0] = 500.0;
        cf[1] = f64::NAN;
        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("nan max hp");
        assert_eq!(oi[0], 0, "NaN maxHp must not falsely trip hpLimit");

        // Fatal at 20% HP scales power to 100 * 3.5 * 0.8 = 280.
        ci[6] = 1;
        cf[0] = 200.0;
        cf[1] = 1000.0;
        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("fatal");
        assert_eq!(oi[0], 1);
        assert!((of[4] - 280.0).abs() < 1e-9);

        // Drain with missing HP + active servitor: +18 - min(20, 50) = -2.
        ci[5] = TFLAG_IS_SINGLE_EVAL | TFLAG_SERVITOR_ACTIVE;
        ci[6] = 2;
        set.select_turn(&ci, &cf, &vulns, &dflags, &[], &mut oi, &mut of)
            .expect("drain servitor");
        assert_eq!(oi[0], 2);
        assert_eq!(oi[4], 1, "drain intent must be damage_and_sustain when hp < maxHp");
        assert!((of[8] - (-2.0)).abs() < 1e-9);
        assert!((oi[3] as u32 & RBIT_DRAIN_RECOVERS) != 0);
        assert!((oi[3] as u32 & RBIT_RESERVE_SERVITOR) != 0);

        // Policy adjustment across stances and bounds.
        assert_eq!(calc_policy_adjustment(400.0, 40.0, 10.0, 100.0, 0.0, STANCE_AGGRESSIVE, 0.10), 10);
        assert_eq!(calc_policy_adjustment(100.0, 40.0, 10.0, 100.0, 0.0, STANCE_DEFENSIVE, 0.10), 10);
        assert_eq!(calc_policy_adjustment(100.0, 40.0, 95.0, 100.0, 0.0, STANCE_DEFENSIVE, 0.10), -8);
        assert_eq!(calc_policy_adjustment(100.0, 40.0, 10.0, 100.0, 0.0, STANCE_RANGED, 0.10), -18);
        assert_eq!(calc_policy_adjustment(100.0, 600.0, 10.0, 100.0, 999.0, STANCE_RANGED, 0.10), 68);
    }
}
