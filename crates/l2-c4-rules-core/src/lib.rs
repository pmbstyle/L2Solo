#![forbid(unsafe_code)]
//! Pure safe Rust Chronicle 4 gameplay rules and combat formula engine (zero `napi-rs` dependency).
//!
//! Single source of truth shared by `l2-stat-core`, `l2-matchup-core`, `l2-spot-eval-core`,
//! `l2-napi`, and the future standalone Rust `l2-server`.

pub use l2_c4_rules_verified::{
    armor_enchant_def_bonus, base_stat_bonus_pct, clamp_base_stat_index, clamp_cast_spd,
    clamp_crit_rate, clamp_patk_spd, clamp_run_spd, death_exp_loss, death_exp_loss_bps,
    default_weapon_enchant_chance_pct, henna_cancel_fee, henna_slots_for_lineage_len,
    npc_buy_price, raid_curse_applies, servitor_exp_penalty_pct, weapon_enchant_matk_bonus,
    weapon_enchant_patk_bonus, weight_penalty_blocks_combat, weight_penalty_blocks_move,
    weight_penalty_grade, weight_penalty_regen_pct, weight_penalty_run_spd_pct,
    ACCESSORY_ENCHANT_CHANCE_PCT, ARMOR_ENCHANT_CHANCE_PCT, DEFAULT_PERFECT_SHIELD_BLOCK_RATE_PCT,
    ENCHANT_CLASS_BOW, ENCHANT_CLASS_ONE_HAND_OR_STAFF, ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE,
    FIGHTER_WEAPON_ENCHANT_CHANCE_PCT, GRADE_A, GRADE_B, GRADE_C, GRADE_D, GRADE_NONE, GRADE_S,
    MAGE_WEAPON_ENCHANT_CHANCE_PCT, MAX_CAST_SPD, MAX_CRIT_RATE, MAX_MAGIC_CRIT_PERMILLE,
    MAX_PATK_SPD, MAX_RUN_SPD, PET_HUNGER_THRESHOLD_PCT, PET_HUNGRY_COMBAT_STAT_PCT,
    RAID_CURSE_MAX_LEVEL_DIFF, STAT_CON, STAT_DEX, STAT_INT, STAT_MEN, STAT_STR, STAT_WIT,
};

pub mod henna;
pub mod pet_rules;
pub mod pvp;
pub mod skills_buffs;

/// Canonical C4 v2.1 Weight Penalty (Skill `4270`) grade `0..=4` using exact
/// cross-multiplied integer arithmetic matching `C4Spec.Stats.weightGrade`:
/// - `< 50%` -> `0`
/// - `>= 50%` and `< 66.6%` (`333/500`) -> `1`
/// - `>= 66.6%` and `< 80%` -> `2`
/// - `>= 80%` and `< 100%` -> `3`
/// - `>= 100%` -> `4`
#[inline]
pub fn canonical_weight_penalty_grade_u64(load: u64, max_load: u64) -> u8 {
    if max_load == 0 || load == 0 {
        return 0;
    }
    let l = u128::from(load);
    let m = u128::from(max_load);
    if l >= m {
        4
    } else if l * 5 >= m * 4 {
        3
    } else if l * 500 >= m * 333 {
        2
    } else if l * 2 >= m {
        1
    } else {
        0
    }
}

/// Floating-point canonical C4 v2.1 Weight Penalty grade `0..=4` matching
/// `C4Spec.Stats.weightGrade` (`50% / 66.6% / 80% / 100%`, with exact integer
/// cross-multiplication for integer inputs and `333/500` ratio semantics).
pub fn canonical_weight_penalty_grade_f64(load: f64, max_load: f64) -> u8 {
    if load.is_nan() || max_load.is_nan() || load <= 0.0 || max_load <= 0.0 {
        return 0;
    }
    if max_load.is_infinite() {
        return 0;
    }
    if load.is_infinite() {
        return 4;
    }
    const MAX_EXACT_INT: f64 = 9_007_199_254_740_991.0;
    if load.fract() == 0.0
        && max_load.fract() == 0.0
        && load <= MAX_EXACT_INT
        && max_load <= MAX_EXACT_INT
    {
        return canonical_weight_penalty_grade_u64(load as u64, max_load as u64);
    }
    let ratio = load / max_load;
    if !ratio.is_finite() || ratio >= 1.0 {
        return 4;
    }
    let l5 = load * 5.0;
    let m4 = max_load * 4.0;
    let l500 = load * 500.0;
    let m333 = max_load * 333.0;
    let l2 = load * 2.0;
    if (l5.is_finite() && m4.is_finite() && l5 >= m4) || (!(l5.is_finite() && m4.is_finite()) && ratio >= 0.8) {
        3
    } else if (l500.is_finite() && m333.is_finite() && l500 >= m333)
        || (!(l500.is_finite() && m333.is_finite()) && ratio >= 0.666)
    {
        2
    } else if (l2.is_finite() && l2 >= max_load) || (!l2.is_finite() && ratio >= 0.5) {
        1
    } else {
        0
    }
}

/// Canonical C4 v2.1 Weight Penalty grade with a `p_weight_penalty` threshold
/// offset bonus (e.g. Decrease Weight `1257` / `4343` and heavy/light/robe set
/// bonuses `3512`/`3521`/`3531`/`3539`/`3555`/`3556`).
///
/// The bonus is added directly to all four inclusive thresholds
/// (`50%`, `floor(66.6%)`, `floor(80%)`, `floor(100%)` of `max_load`) without
/// inflating `max_load` itself. When `bonus <= 0` it delegates to
/// [`canonical_weight_penalty_grade_f64`].
#[inline]
pub fn canonical_weight_penalty_grade_with_bonus(load: f64, max_load: f64, bonus: f64) -> u8 {
    if load.is_nan() || max_load.is_nan() || load <= 0.0 || max_load <= 0.0 {
        return 0;
    }
    if max_load.is_infinite() {
        return 0;
    }
    if load.is_infinite() {
        return 4;
    }
    let b = if bonus.is_finite() { bonus.max(0.0) } else { 0.0 };
    if b == 0.0 {
        return canonical_weight_penalty_grade_f64(load, max_load);
    }
    let t1 = max_load * 0.5 + b;
    let t2 = (max_load * 0.666).trunc() + b;
    let t3 = (max_load * 0.8).trunc() + b;
    let t4 = max_load.trunc() + b;
    if load >= t4 {
        4
    } else if load >= t3 {
        3
    } else if load >= t2 {
        2
    } else if load >= t1 {
        1
    } else {
        0
    }
}

/// Canonical C4 v2.1 Weight Penalty effects with a `p_weight_penalty` bonus
/// added to the four threshold cutoffs.
#[inline]
pub fn canonical_weight_penalty_effects_with_bonus(
    load: f64,
    max_load: f64,
    bonus: f64,
) -> (u8, u32, u32, bool, bool) {
    let grade = canonical_weight_penalty_grade_with_bonus(load, max_load, bonus);
    let (run_spd_pct, regen_pct, blocks_move) = match grade {
        0 => (100, 100, false),
        1 => (100, 50, false),
        2 | 3 => (50, 50, false),
        _ => (0, 10, true),
    };
    (grade, run_spd_pct, regen_pct, false, blocks_move)
}

/// Passive Expertise skill ID (`239`) gating equipment grade usage.
pub const EXPERTISE_SKILL_ID: u32 = 239;

/// Grade Penalty (Skill `4267`) stat multiplier applied when wearing equipment
/// above the learned Expertise level.
pub const GRADE_PENALTY_RATE: f64 = 0.22;

/// Maps an item grade string (`"D"|"C"|"B"|"A"|"S"`, case-insensitive) to its
/// numeric rank `1..=5` (`0` for No-Grade / unknown).
#[inline]
pub fn grade_rank_index(rank: &str) -> i32 {
    match rank.trim().to_ascii_lowercase().as_str() {
        "d" => 1,
        "c" => 2,
        "b" => 3,
        "a" => 4,
        "s" => 5,
        _ => 0,
    }
}

/// Computes the C4 Grade Penalty (Expertise) level from the highest equipped
/// item grade and learned Expertise skill level (`0` = no penalty, `1..=5` = penalty).
#[inline]
pub fn expertise_penalty_level(equipped_grade: &str, expertise_level: i32) -> i32 {
    let equipped_rank = grade_rank_index(equipped_grade);
    (equipped_rank - expertise_level.max(0)).max(0)
}

/// Returns the Grade Penalty stat multiplier (`0.22` when `penalty_level > 0`, else `1.0`).
#[inline]
pub fn grade_penalty_multiplier(penalty_level: i32) -> f64 {
    if penalty_level > 0 {
        GRADE_PENALTY_RATE
    } else {
        1.0
    }
}

/// Sentinel `resist_stat` indicating no base-stat debuff resistance applies.
pub const STAT_NONE: u8 = 255;

/// Weapon kind IDs passed from JS/catalogs for enchant classification.
pub const WEAPON_KIND_OTHER: u8 = 0;
pub const WEAPON_KIND_SWORD: u8 = 1;
pub const WEAPON_KIND_BLUNT: u8 = 2;
pub const WEAPON_KIND_KNIFE: u8 = 3;
pub const WEAPON_KIND_BOW: u8 = 4;
pub const WEAPON_KIND_GREAT_SWORD: u8 = 5;
pub const WEAPON_KIND_DUAL: u8 = 6;
pub const WEAPON_KIND_FIST: u8 = 7;
pub const WEAPON_KIND_DUAL_FIST: u8 = 8;
pub const WEAPON_KIND_POLE: u8 = 9;
pub const WEAPON_KIND_ETC: u8 = 10;

/// Two-handed weapon equipment slot (`lrhand`).
pub const SLOT_TWO_HAND: u32 = 14;

/// Magic level resist outcomes returned by `magic_resist_outcome`.
pub const MAGIC_OUTCOME_FULL: u8 = 0;
pub const MAGIC_OUTCOME_HALF: u8 = 1;
pub const MAGIC_OUTCOME_RESISTED: u8 = 2;

/// Canonical Chronicle 4 magic weapon item IDs, sorted ascending for O(log n) lookup.
pub const MAGIC_WEAPON_IDS: &[u32] = &[
    6, 7, 8, 9, 83, 84, 85, 90, 92, 99, 100, 101, 143, 144, 145, 146,
    147, 148, 149, 150, 151, 174, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185,
    186, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198, 199, 200, 201,
    202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 238, 239, 240,
    241, 242, 243, 308, 309, 310, 311, 312, 313, 314, 315, 316, 317, 318, 319, 320,
    321, 322, 323, 324, 325, 326, 327, 328, 329, 330, 331, 332, 333, 334, 335, 336,
    337, 338, 339, 340, 341, 342, 343, 344, 345, 346, 744, 747, 748, 754, 1142, 2373,
    4786, 4787, 4788, 4864, 4865, 4866, 4867, 4868, 4869, 4870, 4871, 4872, 4873, 4874, 4875, 4876,
    4877, 4878, 4879, 4880, 4881, 4882, 4883, 4884, 4885, 4886, 4887, 4888, 4889, 4890, 4891, 4892,
    4893, 4894, 4895, 4896, 4897, 4898, 4899, 4900, 4901, 4902, 4903, 4904, 4905, 5596, 5597, 5598,
    5605, 5606, 5607, 5638, 5639, 5640, 5641, 5642, 5643, 6310, 6311, 6312, 6313, 6314, 6315, 6355,
    6366, 6579, 6587, 6588, 6589, 6608, 6609, 6610, 6614, 6616, 6716, 6719, 7701, 7702, 7703, 7704,
    7705, 7706, 7707, 7708, 7709, 7710, 7711, 7712, 7713, 7714, 7715, 7716, 7717, 7718, 7722, 7723,
    7724, 7810, 7811, 7812, 7813, 7814, 7815, 7816, 7822, 7825, 7827,
];

/// Canonical Chronicle 4 base stat multiplier (`(100 + pct) / 100.0`).
#[inline]
pub fn base_stat_mod(stat_kind: u8, stat_val: i32) -> f64 {
    (100.0 + base_stat_bonus_pct(stat_kind, stat_val) as f64) / 100.0
}

#[inline]
pub fn base_stat_mod_f64(stat_kind: u8, stat_val: f64) -> f64 {
    let rounded = if !stat_val.is_finite() || stat_val <= 1.0 {
        1
    } else if stat_val >= 99.0 {
        99
    } else {
        stat_val.floor() as i32
    };
    base_stat_mod(stat_kind, rounded)
}

/// Returns `true` if a weapon is a Chronicle 4 magic weapon (40% enchant rate, Staff P.Atk scaling).
/// Uses the canonical sorted C4 magic-weapon ID table when `item_id > 0`; falls back to
/// explicit stat ratio for synthetic test items (`item_id == 0`).
#[inline]
pub fn is_magic_weapon(item_id: u32, kind_id: u8, patk: f64, matk: f64) -> bool {
    if item_id > 0 {
        return MAGIC_WEAPON_IDS.binary_search(&item_id).is_ok();
    }
    if kind_id == WEAPON_KIND_BOW {
        return false;
    }
    if kind_id == WEAPON_KIND_ETC {
        return true;
    }
    patk > 0.0 && matk.is_finite() && matk >= patk * 0.75
}

/// Classify a weapon into its Chronicle 4 P.Atk enchant scaling class.
/// - Bow -> `ENCHANT_CLASS_BOW`
/// - 2H sword / 2H blunt (`slot == SLOT_TWO_HAND`), dual sword, dualfist -> `ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE`
/// - 1H sword/blunt, dagger, polearm, single fist, etc. -> `ENCHANT_CLASS_ONE_HAND_OR_STAFF`
#[inline]
pub fn weapon_enchant_class(
    _item_id: u32,
    kind_id: u8,
    slot: u32,
    _patk: f64,
    _matk: f64,
) -> u8 {
    match kind_id {
        WEAPON_KIND_BOW => ENCHANT_CLASS_BOW,
        WEAPON_KIND_GREAT_SWORD | WEAPON_KIND_DUAL | WEAPON_KIND_DUAL_FIST => {
            ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE
        }
        WEAPON_KIND_SWORD | WEAPON_KIND_BLUNT => {
            if slot == SLOT_TWO_HAND {
                ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE
            } else {
                ENCHANT_CLASS_ONE_HAND_OR_STAFF
            }
        }
        _ => ENCHANT_CLASS_ONE_HAND_OR_STAFF,
    }
}

/// Compute enchant stat bonus for a weapon (`is_weapon = true`, `is_patk = true|false`)
/// or armor/accessory (`is_weapon = false`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn enchant_stat_bonus(
    is_weapon: bool,
    is_patk: bool,
    item_id: u32,
    kind_id: u8,
    slot: u32,
    grade_id: u8,
    enchant_level: i32,
    patk: f64,
    matk: f64,
) -> i32 {
    if enchant_level <= 0 {
        return 0;
    }
    if !is_weapon {
        return armor_enchant_def_bonus(enchant_level);
    }
    if is_patk {
        let cls = weapon_enchant_class(item_id, kind_id, slot, patk, matk);
        weapon_enchant_patk_bonus(grade_id, cls, enchant_level)
    } else {
        weapon_enchant_matk_bonus(grade_id, enchant_level)
    }
}

/// Chronicle 4 skill resurrection EXP recovery percent with caster WIT scaling.
///
/// Scales `base_power` by `base_stat_mod(STAT_WIT, caster_wit)` for both high and
/// low WIT: when `WIT < 20`, restoration drops below `base_power` (including for
/// `100%` scrolls/skills). When `WIT >= 20`, caps at `min(base_power + 20, 100)`.
#[inline]
pub fn calc_resurrect_restore_pct(base_power: f64, caster_wit: i32) -> f64 {
    if !base_power.is_finite() || base_power <= 0.0 {
        return 0.0;
    }
    if base_power >= 100.0 && caster_wit >= 20 {
        return 100.0;
    }
    let scaled = base_power * base_stat_mod(STAT_WIT, caster_wit);
    if caster_wit < 20 {
        scaled.clamp(0.0, 100.0)
    } else {
        let cap = (base_power + 20.0).min(100.0);
        scaled.clamp(base_power, cap)
    }
}

/// C4 debuff base-stat resistance code by trait/effect token
/// (`HitRules.debuffResistStat`): shock/stun/bleed resist via CON,
/// poison/mental/derangement/silence/mute/fear/cancel/curse via MEN,
/// sleep/hold/root/paralyze/petrify via WIT.
#[inline]
pub fn debuff_resist_stat_code(trait_name: &str, effect: &str) -> u8 {
    let t = trait_name.trim().to_ascii_lowercase();
    let e = effect.trim().to_ascii_lowercase();
    let token = if t.is_empty() { e.as_str() } else { t.as_str() };
    match token {
        "shock" | "stun" | "bleed" => STAT_CON,
        "poison" | "mental" | "derangement" | "silence" | "mute" | "fear" | "cancel"
        | "warrior_bane" | "mage_bane" | "curse" => STAT_MEN,
        "sleep" | "hold" | "root" | "paralyze" | "petrify" => STAT_WIT,
        _ => {
            match e.as_str() {
                "shock" | "stun" | "bleed" => STAT_CON,
                "poison" | "mental" | "derangement" | "silence" | "mute" | "fear"
                | "cancel" | "warrior_bane" | "mage_bane" | "curse" => STAT_MEN,
                "sleep" | "hold" | "root" | "paralyze" | "petrify" => STAT_WIT,
                _ => STAT_NONE,
            }
        }
    }
}

/// Effective C4 effect-land `levelDepend` (`HitRules.effectLandChance`):
/// preserve an explicit finite value (including 0, which disables the level
/// difference penalty), otherwise default to 1 for paralyze/fear and 2 for
/// every other effect.
#[inline]
pub fn resolve_effect_level_depend(
    explicit: Option<f64>,
    effect: &str,
    effect_trait: &str,
    trait_name: &str,
) -> f64 {
    if let Some(v) = explicit {
        if v.is_finite() {
            return v;
        }
    }
    let e = effect.trim().to_ascii_lowercase();
    let et = if effect_trait.trim().is_empty() {
        trait_name.trim().to_ascii_lowercase()
    } else {
        effect_trait.trim().to_ascii_lowercase()
    };
    if matches!(e.as_str(), "paralyze" | "fear") || matches!(et.as_str(), "paralyze" | "fear") {
        1.0
    } else {
        2.0
    }
}

/// Base-stat debuff resistance multiplier derived from `base_stat_mod`:
/// `(2.0 - bonus.max(0.0).sqrt()).max(0.0)`.
#[inline]
pub fn stat_resist_multiplier(bonus: f64) -> f64 {
    (2.0 - bonus.max(0.0).sqrt()).max(0.0)
}

/// Canonical Chronicle 4 skill effect activation chance (`[0.0, 95.0]`):
/// - `lv_diff = min(0, eff_magic_level - target_level + 3)`
/// - `base = lv_diff * level_depend + base_chance + 30.0 - target_stat`
/// - `rate = base * resist_modifier`
/// - if `magic`: `rate *= (sqrt(eff_m_atk) / max(1, m_def)) * 11.0`, where
///   spiritshot scales `eff_m_atk` by `2.0x` and blessed spiritshot by `4.0x`
/// - clamped to `[0.0, 95.0]`, preserving `0.0` immunity when `resist_modifier <= 0`.
#[allow(clippy::too_many_arguments)]
pub fn calc_skill_effect_success_rate(
    base_chance: f64,
    magic: bool,
    m_atk: f64,
    m_def: f64,
    _soulshot: bool,
    spiritshot: bool,
    blessed_spiritshot: bool,
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
    resist_modifier: f64,
    resist_stat: u8,
    target_base_stat: i32,
) -> f64 {
    let resist = if resist_modifier.is_finite() {
        resist_modifier.max(0.0)
    } else {
        0.0
    };
    if resist <= 0.0 {
        return 0.0;
    }

    let activate_rate = if base_chance.is_finite() {
        base_chance
    } else {
        0.0
    };
    let resolved_level_depend = if level_depend.is_finite() {
        level_depend
    } else {
        2.0
    };
    let eff_magic_lv = if magic_level.is_finite() && magic_level > 0.0 {
        magic_level
    } else if attacker_level.is_finite() && attacker_level > 0.0 {
        attacker_level
    } else {
        1.0
    };
    let tgt_lv = if target_level.is_finite() && target_level > 0.0 {
        target_level
    } else {
        1.0
    };
    let lv_diff = (eff_magic_lv - tgt_lv + 3.0).min(0.0);
    let tgt_stat = match resist_stat {
        STAT_STR | STAT_DEX | STAT_CON | STAT_INT | STAT_MEN | STAT_WIT => {
            f64::from(target_base_stat)
        }
        // Keep unmapped/unknown STAT_NONE neutral (30.0 - 30.0 = 0.0) so callers
        // without a save stat do not receive an unmitigated +30% activation boost.
        _ => 30.0,
    };
    let base = lv_diff * resolved_level_depend + activate_rate + 30.0 - tgt_stat;
    let mut rate = base * resist;

    if magic {
        if m_def.is_infinite() && m_def.is_sign_positive() {
            return 0.0;
        }
        let mut eff_atk = if m_atk.is_finite() {
            m_atk.max(1.0)
        } else {
            1.0
        };
        if blessed_spiritshot {
            eff_atk *= 4.0;
        } else if spiritshot {
            eff_atk *= 2.0;
        }
        let def = if m_def.is_finite() {
            m_def.max(1.0)
        } else {
            1.0
        };
        rate *= (eff_atk.sqrt() / def) * 11.0;
    }

    if !rate.is_finite() {
        return 0.0;
    }
    rate.clamp(0.0, 95.0)
}

/// Chronicle 4 magic level success rate in percent (`1.0..=99.0`).
#[inline]
pub fn calc_magic_success_rate(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
) -> f64 {
    let atk = if attacker_level.is_finite() && attacker_level != 0.0 {
        attacker_level
    } else {
        1.0
    };
    let tgt = if target_level.is_finite() && target_level != 0.0 {
        target_level
    } else {
        1.0
    };
    let eff_magic = if magic_level.is_finite() && magic_level > 0.0 {
        magic_level
    } else {
        atk
    };
    let dep = if level_depend.is_finite() {
        level_depend
    } else {
        0.0
    };
    let diff = tgt - (eff_magic + dep);
    let mut fail_rate = 100.0;
    if diff > 0.0 {
        fail_rate = 1.3_f64.powf(diff) * 100.0;
    }
    fail_rate = fail_rate.min(9900.0);
    (100.0 - (fail_rate / 100.0)).clamp(1.0, 99.0)
}

/// Chronicle 4 magic level resist outcome (`MAGIC_OUTCOME_FULL`, `MAGIC_OUTCOME_HALF`, `MAGIC_OUTCOME_RESISTED`).
/// When the first roll fails against a target at most 9 levels above the caster, a second roll
/// determines whether the spell lands for half damage (`MAGIC_OUTCOME_HALF`) or fails completely.
#[inline]
pub fn magic_resist_outcome(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    level_depend: f64,
    roll1_unit: f64,
    roll2_unit: f64,
) -> u8 {
    let chance = calc_magic_success_rate(attacker_level, target_level, magic_level, level_depend);
    let r1 = if roll1_unit.is_finite() {
        roll1_unit
    } else {
        0.5
    };
    if chance >= r1 * 100.0 {
        return MAGIC_OUTCOME_FULL;
    }
    let atk = if attacker_level.is_finite() && attacker_level != 0.0 {
        attacker_level
    } else {
        1.0
    };
    let tgt = if target_level.is_finite() && target_level != 0.0 {
        target_level
    } else {
        1.0
    };
    if (tgt - atk) <= 9.0 {
        let r2 = if roll2_unit.is_finite() {
            roll2_unit
        } else {
            0.5
        };
        if chance >= r2 * 100.0 {
            return MAGIC_OUTCOME_HALF;
        }
    }
    MAGIC_OUTCOME_RESISTED
}

/// Condition bitmask flags (`req.condition_flags`).
pub const COND_ALWAYS_FALSE: u32 = 1;
pub const COND_SEATED: u32 = 2;
pub const COND_NOT_SEATED: u32 = 4;
pub const COND_NIGHT: u32 = 8;
pub const COND_NOT_NIGHT: u32 = 16;
pub const COND_MOVING: u32 = 32;
pub const COND_NOT_MOVING: u32 = 64;
pub const COND_WALKING: u32 = 128;
pub const COND_NOT_WALKING: u32 = 256;
pub const COND_HP_PCT_AT_MOST: u32 = 512;

/// Pure HP-percent threshold check (non-finite inputs coerce to `0.0`, requires `max_hp > 0.0`).
#[inline]
pub fn hp_percent_condition_holds(hp: f64, max_hp: f64, threshold: f64) -> bool {
    let max_hp = if max_hp.is_finite() { max_hp } else { 0.0 };
    let hp = if hp.is_finite() { hp } else { 0.0 };
    max_hp > 0.0 && hp * 100.0 / max_hp <= threshold
}

/// Evaluates `req.condition_flags` bitmask predicates.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn condition_flags_hold(
    flags: u32,
    seated: bool,
    is_night: bool,
    moving: bool,
    walking: bool,
    hp: f64,
    max_hp: f64,
    hp_pct_at_most: Option<f64>,
) -> bool {
    if flags == 0 {
        return true;
    }
    if (flags & COND_ALWAYS_FALSE) != 0 {
        return false;
    }
    if (flags & COND_SEATED) != 0 && !seated {
        return false;
    }
    if (flags & COND_NOT_SEATED) != 0 && seated {
        return false;
    }
    if (flags & COND_NIGHT) != 0 && !is_night {
        return false;
    }
    if (flags & COND_NOT_NIGHT) != 0 && is_night {
        return false;
    }
    if (flags & COND_MOVING) != 0 && !moving {
        return false;
    }
    if (flags & COND_NOT_MOVING) != 0 && moving {
        return false;
    }
    if (flags & COND_WALKING) != 0 && !walking {
        return false;
    }
    if (flags & COND_NOT_WALKING) != 0 && walking {
        return false;
    }
    if (flags & COND_HP_PCT_AT_MOST) != 0 {
        let Some(threshold) = hp_pct_at_most.filter(|v| v.is_finite()) else {
            return false;
        };
        if !hp_percent_condition_holds(hp, max_hp, threshold) {
            return false;
        }
    }
    true
}

/// Per-tick toggle MP drain matching `EffectTicker` (`skill.toggle_lifecycle`).
#[inline]
pub fn toggle_mp_drain(level: i32, consume: f64, per_level: bool, interval_ms: f64) -> f64 {
    if !consume.is_finite() || consume <= 0.0 {
        return 0.0;
    }
    if per_level {
        if !interval_ms.is_finite() || interval_ms <= 0.0 {
            return 0.0;
        }
        (f64::from(level.saturating_sub(1).max(0)) / 7.5) * consume * (interval_ms / 1000.0)
    } else {
        consume
    }
}

/// Returns `true` when an active toggle should stop on the current upkeep tick.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn should_stop_toggle(
    requires_seated: bool,
    seated: bool,
    hp: f64,
    max_hp: f64,
    mp: f64,
    mp_drain: f64,
    hp_drain: f64,
    stop_at_full_hp: bool,
) -> bool {
    (requires_seated && !seated)
        || (stop_at_full_hp && hp >= max_hp)
        || (mp_drain > 0.0 && mp_drain > mp)
        || (hp_drain > 0.0 && hp_drain >= hp - 1.0)
}

/// Strict 3D kill-reward eligibility radius squared (`1500^2`).
pub const KILL_REWARD_3D_RANGE_SQ: f64 = 1500.0 * 1500.0;

/// Actor entry for `exp.kill_reward_eligibility`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KillRewardCandidate {
    pub level: i64,
    pub alive: bool,
    pub in_world: bool,
    pub dx: f64,
    pub dy: f64,
    pub dz: f64,
}

impl KillRewardCandidate {
    #[inline]
    pub fn is_eligible(self) -> bool {
        if !self.alive || !self.in_world {
            return false;
        }
        let d2 = self.dx * self.dx + self.dy * self.dy + self.dz * self.dz;
        d2.is_finite() && d2 < KILL_REWARD_3D_RANGE_SQ
    }
}

/// Evaluates solo/party kill-reward eligibility (`exp.kill_reward_eligibility`).
/// Returns `(eligible, killer_eligible, eligible_party_indexes, reward_level)`.
pub fn evaluate_kill_reward_eligibility(
    attackable: bool,
    killer: KillRewardCandidate,
    party: &[KillRewardCandidate],
) -> (bool, bool, Vec<usize>, Option<i64>) {
    let killer_eligible = attackable && killer.is_eligible();
    if !killer_eligible {
        return (false, false, Vec::new(), None);
    }
    let mut idxs = Vec::new();
    let mut reward_level = killer.level;
    for (idx, &member) in party.iter().enumerate() {
        if member.is_eligible() {
            idxs.push(idx);
            if member.level > reward_level {
                reward_level = member.level;
            }
        }
    }
    (true, true, idxs, Some(reward_level))
}

/// Default unequipped item drop chance percent when an NPC-kill drop triggers.
pub const NPC_DEATH_DROP_ITEM_PCT: i64 = 70;
/// Default equipped non-weapon drop chance percent when an NPC-kill drop triggers.
pub const NPC_DEATH_DROP_EQUIP_PCT: i64 = 25;
/// Default equipped weapon drop chance percent when an NPC-kill drop triggers.
pub const NPC_DEATH_DROP_EQUIP_WEAPON_PCT: i64 = 5;
/// Maximum protected player level (`level <= 4` is exempt from non-karma NPC-kill drop).
pub const NPC_DEATH_DROP_MIN_LEVEL_EXCLUSIVE: i64 = 4;

/// Candidate item for non-karma NPC-killer death drop (`death.npc_kill_item_drop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcDeathDropCandidate {
    pub item_id: i64,
    pub eligible: bool,
    pub equipped: bool,
    pub is_weapon: bool,
}

/// Input parameters for `plan_npc_death_drop`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NpcDeathDropInput<'a> {
    pub killer_kind: &'a str,
    pub level: i64,
    pub gm: bool,
    pub mutual_clan_war: bool,
    pub pvp_zone_playable_killer: bool,
    pub festival: bool,
    pub lucky_vs_raid: bool,
    pub player_rate_drop_pct: f64,
    pub player_drop_limit: usize,
    pub candidates: &'a [NpcDeathDropCandidate],
    pub rolls: &'a [f64],
}

/// Result of `plan_npc_death_drop`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcDeathDropOutcome {
    pub branch: &'static str,
    pub drop_roll_hit: bool,
    pub dropped: Vec<i64>,
    pub rng_draws: usize,
    pub player_drop_limit: usize,
}

/// Canonical C4 default chance (%) for non-karma NPC-killer item drops (`PlayerRateDrop`).
pub const DEFAULT_PLAYER_RATE_DROP_PCT: f64 = 1.0;

/// Canonical C4 default max items dropped on a non-karma NPC death (`PlayerDropLimit`).
pub const DEFAULT_PLAYER_DROP_LIMIT: usize = 5;

/// Pure planner for non-karma NPC-killer death drops (`death.npc_kill_item_drop`).
/// Defaults: 1% overall drop chance, 70% unequipped, 25% equipped armor, 5% equipped weapon,
/// max 5 items, level `<= 4` exempt.
pub fn plan_npc_death_drop(input: &NpcDeathDropInput<'_>) -> NpcDeathDropOutcome {
    let base = NpcDeathDropOutcome {
        branch: "none",
        drop_roll_hit: false,
        dropped: Vec::new(),
        rng_draws: 0,
        player_drop_limit: input.player_drop_limit,
    };
    if input.gm || input.mutual_clan_war || input.pvp_zone_playable_killer {
        return base;
    }
    if input.killer_kind == "none" {
        return base;
    }
    if input.killer_kind == "player" {
        return NpcDeathDropOutcome {
            branch: "karma",
            ..base
        };
    }
    if input.killer_kind != "npc" {
        return base;
    }
    if i64::from(input.level) <= NPC_DEATH_DROP_MIN_LEVEL_EXCLUSIVE
        || input.festival
        || input.lucky_vs_raid
    {
        return base;
    }
    if !input.player_rate_drop_pct.is_finite()
        || input.rolls.iter().any(|r| !r.is_finite())
    {
        return base;
    }
    let mut cursor = 0usize;
    let mut draw = || -> f64 {
        let v = input.rolls.get(cursor).copied().unwrap_or(0.0);
        cursor += 1;
        v
    };
    let hit = draw() < input.player_rate_drop_pct / 100.0;
    let mut rng_draws = 1usize;
    if !hit {
        return NpcDeathDropOutcome {
            branch: "npc_non_karma",
            drop_roll_hit: false,
            rng_draws,
            ..base
        };
    }
    let mut dropped = Vec::new();
    for cand in input.candidates {
        if dropped.len() >= input.player_drop_limit {
            break;
        }
        if !cand.eligible {
            continue;
        }
        let chance_pct = if cand.equipped {
            if cand.is_weapon {
                NPC_DEATH_DROP_EQUIP_WEAPON_PCT as f64
            } else {
                NPC_DEATH_DROP_EQUIP_PCT as f64
            }
        } else {
            NPC_DEATH_DROP_ITEM_PCT as f64
        };
        let roll = draw();
        rng_draws += 1;
        if roll < chance_pct / 100.0 {
            dropped.push(cand.item_id);
        }
    }
    NpcDeathDropOutcome {
        branch: "npc_non_karma",
        drop_roll_hit: true,
        dropped,
        rng_draws,
        player_drop_limit: input.player_drop_limit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_weapon_ids_are_strictly_sorted() {
        assert_eq!(MAGIC_WEAPON_IDS.len(), 219);
        for pair in MAGIC_WEAPON_IDS.windows(2) {
            assert!(pair[0] < pair[1], "MAGIC_WEAPON_IDS not sorted at {:?}", pair);
        }
        // Known C4 mage vs fighter weapons
        assert!(is_magic_weapon(6579, WEAPON_KIND_BLUNT, 225.0, 175.0)); // Arcana Mace
        assert!(is_magic_weapon(6366, WEAPON_KIND_BLUNT, 274.0, 175.0)); // Imperial Staff
        assert!(is_magic_weapon(84, WEAPON_KIND_SWORD, 111.0, 101.0)); // Homunkulus's Sword
        assert!(!is_magic_weapon(6364, WEAPON_KIND_SWORD, 281.0, 132.0)); // Forgotten Blade
        assert!(!is_magic_weapon(6369, WEAPON_KIND_BLUNT, 342.0, 132.0)); // Dragon Hunter Axe (2H fighter blunt)
        assert!(!is_magic_weapon(5286, WEAPON_KIND_GREAT_SWORD, 190.0, 83.0)); // Berserker Blade
        // 2H swords and blunts (slot 14) use 2H scaling; polearms and single fists use 1H scaling.
        assert_eq!(
            weapon_enchant_class(6369, WEAPON_KIND_BLUNT, SLOT_TWO_HAND, 342.0, 132.0),
            ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE
        );
        assert_eq!(
            weapon_enchant_class(6366, WEAPON_KIND_BLUNT, SLOT_TWO_HAND, 274.0, 175.0),
            ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE
        );
        assert_eq!(
            weapon_enchant_class(0, WEAPON_KIND_SWORD, SLOT_TWO_HAND, 200.0, 100.0),
            ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE
        );
        assert_eq!(
            weapon_enchant_class(0, WEAPON_KIND_POLE, SLOT_TWO_HAND, 200.0, 100.0),
            ENCHANT_CLASS_ONE_HAND_OR_STAFF
        );
        assert_eq!(
            weapon_enchant_class(0, WEAPON_KIND_FIST, SLOT_TWO_HAND, 200.0, 100.0),
            ENCHANT_CLASS_ONE_HAND_OR_STAFF
        );
    }

    #[test]
    fn condition_flags_toggle_and_kill_eligibility_match_c4() {
        assert!(condition_flags_hold(0, false, false, false, false, 0.0, 0.0, None));
        assert!(!condition_flags_hold(1, true, true, true, true, 1.0, 100.0, Some(50.0)));
        assert!(condition_flags_hold(42, true, true, true, false, 50.0, 100.0, None));
        assert!(!condition_flags_hold(512, false, false, false, false, 50.1, 100.0, Some(50.0)));
        assert!(!condition_flags_hold(512, false, false, false, false, 50.0, 0.0, Some(50.0)));
        assert!(condition_flags_hold(COND_NOT_MOVING, false, false, false, false, 0.0, 0.0, None));
        assert!(!condition_flags_hold(COND_NOT_MOVING, false, false, true, false, 0.0, 0.0, None));
        assert!(condition_flags_hold(COND_NOT_WALKING, false, false, false, false, 0.0, 0.0, None));
        assert!(!condition_flags_hold(COND_NOT_WALKING, false, false, false, true, 0.0, 0.0, None));

        assert_eq!(toggle_mp_drain(1, 2.0, true, 3000.0), 0.0);
        assert_eq!(toggle_mp_drain(i32::MIN, 2.0, true, 3000.0), 0.0);
        assert!((toggle_mp_drain(8, 2.0, true, 3000.0) - 5.6).abs() < 1e-12);
        assert_eq!(toggle_mp_drain(20, 5.0, false, 3000.0), 5.0);
        assert_eq!(toggle_mp_drain(20, 5.0, false, 0.0), 5.0);
        assert!(should_stop_toggle(false, false, 2.0, 100.0, 100.0, 2.0, 1.0, false));
        assert!(!should_stop_toggle(false, false, 50.0, 100.0, 100.0, 2.0, 1.0, false));

        let k_in = KillRewardCandidate { level: 40, alive: true, in_world: true, dx: 1499.0, dy: 0.0, dz: 0.0 };
        let k_edge = KillRewardCandidate { dx: 1500.0, ..k_in };
        assert_eq!(evaluate_kill_reward_eligibility(true, k_in, &[]), (true, true, vec![], Some(40)));
        assert_eq!(evaluate_kill_reward_eligibility(true, k_edge, &[]), (false, false, vec![], None));
    }

    #[test]
    fn base_stat_mod_exact_c4_values() {
        assert!((base_stat_mod(STAT_WIT, 20) - 1.00).abs() < 1e-12);
        assert!((base_stat_mod(STAT_WIT, 30) - 1.63).abs() < 1e-12);
        assert!((base_stat_mod(STAT_WIT, 40) - 2.65).abs() < 1e-12);
        assert!((base_stat_mod(STAT_MEN, 20) - 1.22).abs() < 1e-12);
        assert!((base_stat_mod(STAT_MEN, 10) - 1.11).abs() < 1e-12);
        assert!((base_stat_mod(STAT_DEX, 10) - 0.92).abs() < 1e-12);
    }

    #[test]
    fn resurrect_wit_scaling_matches_c4() {
        // Resurrection Lv 9 (base 70): WIT=20 (1.00) -> 70%, WIT=25 (1.28) -> 89.6%, WIT=30 (1.63) -> capped at 90%
        assert!((calc_resurrect_restore_pct(70.0, 20) - 70.0).abs() < 1e-9);
        assert!((calc_resurrect_restore_pct(70.0, 25) - 89.6).abs() < 1e-9);
        assert!((calc_resurrect_restore_pct(70.0, 30) - 90.0).abs() < 1e-9);
        // Scroll of Resurrection (0%) stays 0%, Blessed (100%) stays 100%
        assert_eq!(calc_resurrect_restore_pct(0.0, 30), 0.0);
        assert_eq!(calc_resurrect_restore_pct(100.0, 20), 100.0);
        // WIT < 20 scales below base power (including 100% skills/scrolls).
        // WIT 10 -> 0.61x, WIT 11 -> 0.65x, WIT 12 -> 0.69x, WIT 19 -> 0.95x.
        assert!((calc_resurrect_restore_pct(70.0, 10) - 70.0 * base_stat_mod(STAT_WIT, 10)).abs() < 1e-9);
        assert!((calc_resurrect_restore_pct(70.0, 11) - 70.0 * base_stat_mod(STAT_WIT, 11)).abs() < 1e-9);
        assert!(calc_resurrect_restore_pct(70.0, 11) < 70.0);
        assert!((calc_resurrect_restore_pct(100.0, 11) - 100.0 * base_stat_mod(STAT_WIT, 11)).abs() < 1e-9);
        assert!(calc_resurrect_restore_pct(100.0, 11) < 100.0);
        assert!((calc_resurrect_restore_pct(70.0, 19) - 70.0 * base_stat_mod(STAT_WIT, 19)).abs() < 1e-9);
        assert!((calc_resurrect_restore_pct(60.0, 12) - 60.0 * base_stat_mod(STAT_WIT, 12)).abs() < 1e-9);
        assert!((calc_resurrect_restore_pct(20.0, 10) - 20.0 * base_stat_mod(STAT_WIT, 10)).abs() < 1e-9);
        // Positive control: above WIT 20 the WIT gain still applies
        // (WIT 21 = 1.05x -> base 60 becomes 63, inside the base+20 cap).
        assert!((calc_resurrect_restore_pct(60.0, 21) - 63.0).abs() < 1e-9);
        // WIT 20 (1.00x) is the regression control for the old clamp result.
        assert!((calc_resurrect_restore_pct(70.0, 20) - 70.0).abs() < 1e-9);
    }

    #[test]
    fn debuff_con_resist_and_post_clamp() {
        // Linear stat subtraction: 50 + 30 - 43 = 37 (lvDiff = min(0, 40 - 40 + 3) = 0).
        let rate = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_CON, 43,
        );
        assert!((rate - 37.0).abs() < 1e-9, "got {rate}");

        // Vulnerability 1.2x on high base chance must still clamp to 95.0 (C4 [0%, 95%] range).
        let clamped = calc_skill_effect_success_rate(
            95.0, false, 0.0, 1.0, false, false, false, 60.0, 40.0, 60.0, 2.0, 1.2, STAT_NONE, 20,
        );
        assert_eq!(clamped, 95.0);

        // Extreme level gap clamps to 0.0 (no artificial 1% floor).
        let too_low = calc_skill_effect_success_rate(
            80.0, true, 100.0, 100.0, false, false, false, 10.0, 80.0, 10.0, 2.0, 1.0, STAT_MEN, 20,
        );
        assert_eq!(too_low, 0.0);

        // Magic mAtk/mDef curve: (base + 30 - MEN) * sqrt(mAtk) / mDef * 11.0.
        // base=60, mAtk=400, mDef=200, mlv=50, tlv=50, MEN=25 -> 65 * (20 / 200) * 11 = 71.5%.
        let m_exact = calc_skill_effect_success_rate(
            60.0, true, 400.0, 200.0, false, false, false, 50.0, 50.0, 50.0, 2.0, 1.0, STAT_MEN, 25,
        );
        assert!((m_exact - 71.5).abs() < 1e-9, "m_exact={m_exact}");
        let m_base = calc_skill_effect_success_rate(
            50.0, true, 400.0, 400.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_MEN, 20,
        );
        // (50 + 30 - 20) * (20 / 400) * 11 = 33.0
        assert!((m_base - 33.0).abs() < 1e-9, "m_base={m_base}");
        let m_double = calc_skill_effect_success_rate(
            50.0, true, 400.0, 800.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_MEN, 20,
        );
        assert!((m_double / m_base - 0.5).abs() < 1e-9);

        // Spiritshot doubles effective mAtk (sqrt(2)x), blessed quadruples (2x).
        let m_sps = calc_skill_effect_success_rate(
            50.0, true, 400.0, 400.0, false, true, false, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_MEN, 20,
        );
        assert!((m_sps - 33.0 * 2.0_f64.sqrt()).abs() < 1e-9, "m_sps={m_sps}");
        let m_bss = calc_skill_effect_success_rate(
            50.0, true, 400.0, 400.0, false, false, true, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_MEN, 20,
        );
        assert!((m_bss - 66.0).abs() < 1e-9, "m_bss={m_bss}");

        // Full immunity (resist = 0.0) stays 0.0; partial resist (0.5) halves rate.
        let immune = calc_skill_effect_success_rate(
            80.0, false, 0.0, 1.0, false, false, false, 60.0, 40.0, 60.0, 2.0, 0.0, STAT_CON, 20,
        );
        assert_eq!(immune, 0.0);
        let half_resist = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 0.5, STAT_NONE, 20,
        );
        // STAT_NONE is neutral (30 - 30 = 0): 50 * 0.5 = 25.0
        assert!((half_resist - 25.0).abs() < 1e-9, "half_resist={half_resist}");

        // Infinite M.Def returns 0.0 while finite M.Def yields a positive chance.
        assert_eq!(
            calc_skill_effect_success_rate(
                60.0, true, 400.0, f64::INFINITY, false, false, false, 50.0, 50.0, 50.0, 2.0, 1.0, STAT_MEN, 25,
            ),
            0.0
        );
        assert!(
            calc_skill_effect_success_rate(
                60.0, true, 400.0, 200.0, false, false, false, 50.0, 50.0, 50.0, 2.0, 1.0, STAT_MEN, 25,
            ) > 0.0
        );

        // Non-finite base_power in resurrect_restore_pct returns 0.0.
        assert_eq!(calc_resurrect_restore_pct(f64::NAN, 20), 0.0);
        // Low WIT (< 20) drops below base_power; WIT == 20 stays exact; high WIT caps at +20.
        assert!(calc_resurrect_restore_pct(70.0, 19) < 70.0);
        assert_eq!(calc_resurrect_restore_pct(70.0, 20), 70.0);
        assert!(calc_resurrect_restore_pct(70.0, 25) > 70.0);

        // Soulshot on physical skill does not scale activate rate.
        let p_ss = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, true, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_NONE, 20,
        );
        assert!((p_ss - 50.0).abs() < 1e-9, "p_ss={p_ss}");

        // Negative level difference starts below -3 (mlv - tlv + 3 < 0).
        let neg_m3 = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, false, false, false, 37.0, 40.0, 0.0, 2.0, 1.0, STAT_NONE, 20,
        );
        assert!((neg_m3 - 50.0).abs() < 1e-9, "neg_m3={neg_m3}");
        let neg_m4 = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, false, false, false, 36.0, 40.0, 0.0, 2.0, 1.0, STAT_NONE, 20,
        );
        // lv_diff = -1, lv_bonus_rate = 2 -> -2 + 50 = 48
        assert!((neg_m4 - 48.0).abs() < 1e-9, "neg_m4={neg_m4}");
        let lv_zero = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, false, false, false, 0.0, 0.0, 0.0, 2.0, 1.0, STAT_NONE, 20,
        );
        assert!((lv_zero - 50.0).abs() < 1e-9, "lv_zero={lv_zero}");
        assert_eq!(
            calc_skill_effect_success_rate(
                f64::NAN, false, 0.0, 1.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_NONE, 20,
            ),
            0.0
        );
    }

    #[test]
    fn magic_half_damage_partial_resist() {
        // Level diff 5 (<= 9): fail roll1, pass roll2 -> HALF
        assert_eq!(magic_resist_outcome(50.0, 55.0, 50.0, 0.0, 0.99, 0.10), MAGIC_OUTCOME_HALF);
        // Level diff 5 (<= 9): fail roll1, fail roll2 -> RESISTED
        assert_eq!(magic_resist_outcome(50.0, 55.0, 50.0, 0.0, 0.99, 0.99), MAGIC_OUTCOME_RESISTED);
        // Level diff 10 (> 9): fail roll1 -> RESISTED even if roll2 would pass
        assert_eq!(magic_resist_outcome(50.0, 60.0, 50.0, 0.0, 0.99, 0.01), MAGIC_OUTCOME_RESISTED);
        // Pass roll1 -> FULL
        assert_eq!(magic_resist_outcome(50.0, 55.0, 50.0, 0.0, 0.10, 0.99), MAGIC_OUTCOME_FULL);
    }

    #[test]
    fn explicit_zero_level_depend_is_not_replaced_by_default_two() {
        // Explicit levelDepend=0 disables the level penalty; STAT_NONE is neutral (30 - 30 = 0):
        // lv_diff = -7, base = (-7 * 0) + 50 = 50%.
        let zero = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, false, false, false, 40.0, 50.0, 0.0, 0.0, 1.0, STAT_NONE, 20,
        );
        assert!((zero - 50.0).abs() < 1e-9, "explicit levelDepend=0 must keep 50%, got {zero}");

        // Positive control: explicit levelDepend=2 applies lv_diff * 2 = -14 -> 36%.
        let two = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, false, false, false, 40.0, 50.0, 0.0, 2.0, 1.0, STAT_NONE, 20,
        );
        assert!((two - 36.0).abs() < 1e-9, "got {two}");

        // Negative/default control: a non-finite levelDepend still falls back to 2.
        let fallback = calc_skill_effect_success_rate(
            50.0, false, 0.0, 1.0, false, false, false, 40.0, 50.0, 0.0, f64::NAN, 1.0,
            STAT_NONE, 20,
        );
        assert!((fallback - two).abs() < 1e-9, "got {fallback}");
    }

    #[test]
    fn debuff_resist_stat_and_effect_level_depend_match_c4_defaults() {
        // Trait tokens map to the C4 base stat that resists them.
        assert_eq!(debuff_resist_stat_code("shock", "stun"), STAT_CON);
        assert_eq!(debuff_resist_stat_code("bleed", "bleed"), STAT_CON);
        assert_eq!(debuff_resist_stat_code("poison", "poison"), STAT_MEN);
        assert_eq!(debuff_resist_stat_code("derangement", "slow"), STAT_MEN);
        assert_eq!(debuff_resist_stat_code("fear", "fear"), STAT_MEN);
        assert_eq!(debuff_resist_stat_code("sleep", "sleep"), STAT_WIT);
        assert_eq!(debuff_resist_stat_code("root", "root"), STAT_WIT);
        assert_eq!(debuff_resist_stat_code("paralyze", "paralyze"), STAT_WIT);
        // Effect token is the fallback when the trait is empty/unknown.
        assert_eq!(debuff_resist_stat_code("", "stun"), STAT_CON);
        assert_eq!(debuff_resist_stat_code("refresh", "sleep"), STAT_WIT);
        assert_eq!(debuff_resist_stat_code("buff", "might"), STAT_NONE);

        // Missing levelDepend defaults to 1 for paralyze/fear and 2 otherwise.
        assert_eq!(resolve_effect_level_depend(None, "paralyze", "", "paralyze"), 1.0);
        assert_eq!(resolve_effect_level_depend(None, "fear", "fear", ""), 1.0);
        assert_eq!(resolve_effect_level_depend(None, "", "paralyze", ""), 1.0);
        assert_eq!(resolve_effect_level_depend(None, "stun", "shock", ""), 2.0);
        // Explicit finite values (including 0) win over the default.
        assert_eq!(resolve_effect_level_depend(Some(0.0), "stun", "shock", ""), 0.0);
        assert_eq!(resolve_effect_level_depend(Some(3.0), "stun", "shock", ""), 3.0);
        assert_eq!(resolve_effect_level_depend(Some(f64::NAN), "paralyze", "", ""), 1.0);
    }

    #[test]
    fn npc_death_drop_planner_matches_c4() {
        let base = NpcDeathDropInput {
            killer_kind: "npc",
            level: 20,
            gm: false,
            mutual_clan_war: false,
            pvp_zone_playable_killer: false,
            festival: false,
            lucky_vs_raid: false,
            player_rate_drop_pct: 5.0,
            player_drop_limit: 3,
            candidates: &[],
            rolls: &[0.01],
        };
        let hit = plan_npc_death_drop(&base);
        assert_eq!(hit.branch, "npc_non_karma");
        assert!(hit.drop_roll_hit && hit.rng_draws == 1 && hit.dropped.is_empty());

        let lv4 = plan_npc_death_drop(&NpcDeathDropInput { level: 4, ..base });
        assert_eq!(lv4.branch, "none");
        assert!(!lv4.drop_roll_hit && lv4.rng_draws == 0);

        let player = plan_npc_death_drop(&NpcDeathDropInput { killer_kind: "player", ..base });
        assert_eq!(player.branch, "karma");

        let cands = [
            NpcDeathDropCandidate { item_id: 57, eligible: false, equipped: false, is_weapon: false },
            NpcDeathDropCandidate { item_id: 100, eligible: true, equipped: false, is_weapon: false },
            NpcDeathDropCandidate { item_id: 101, eligible: true, equipped: true, is_weapon: false },
            NpcDeathDropCandidate { item_id: 102, eligible: true, equipped: true, is_weapon: true },
        ];
        let drops = plan_npc_death_drop(&NpcDeathDropInput {
            candidates: &cands,
            rolls: &[0.01, 0.1, 0.2, 0.04],
            ..base
        });
        assert_eq!(drops.dropped, vec![100, 101, 102]);
        assert_eq!(drops.rng_draws, 4);
    }

    #[test]
    fn canonical_weight_penalty_matches_c4_333_500_thresholds_and_effects() {
        assert_eq!(weight_penalty_grade(0, 1000), 0);
        assert_eq!(weight_penalty_grade(499, 1000), 0);
        assert_eq!(weight_penalty_grade(500, 1000), 1);
        assert_eq!(weight_penalty_grade(665, 1000), 1);
        assert_eq!(weight_penalty_grade(666, 1000), 2);
        assert_eq!(weight_penalty_grade(45_953, 69_000), 1);
        assert_eq!(weight_penalty_grade(45_954, 69_000), 2);
        assert_eq!(weight_penalty_grade(2, 3), 2);
        assert_eq!(weight_penalty_grade(799, 1000), 2);
        assert_eq!(weight_penalty_grade(800, 1000), 3);
        assert_eq!(weight_penalty_grade(999, 1000), 3);
        assert_eq!(weight_penalty_grade(1000, 1000), 4);
        assert_eq!(weight_penalty_grade(1500, 1000), 4);
        assert_eq!(weight_penalty_grade(500, 0), 0);
        assert_eq!(canonical_weight_penalty_grade_u64(0, 1000), 0);
        assert_eq!(canonical_weight_penalty_grade_u64(499, 1000), 0);
        assert_eq!(canonical_weight_penalty_grade_u64(500, 1000), 1);
        assert_eq!(canonical_weight_penalty_grade_u64(665, 1000), 1);
        assert_eq!(canonical_weight_penalty_grade_u64(666, 1000), 2);
        assert_eq!(canonical_weight_penalty_grade_u64(799, 1000), 2);
        assert_eq!(canonical_weight_penalty_grade_u64(800, 1000), 3);
        assert_eq!(canonical_weight_penalty_grade_u64(999, 1000), 3);
        assert_eq!(canonical_weight_penalty_grade_u64(1000, 1000), 4);
        assert_eq!(canonical_weight_penalty_grade_u64(7505 * 6, 67620), 1);
        assert_eq!(canonical_weight_penalty_grade_u64(7506 * 6, 67620), 2);
        assert_eq!(canonical_weight_penalty_grade_f64(0.0, 100.0), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(49.6, 100.0), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(50.0, 100.0), 1);
        assert_eq!(canonical_weight_penalty_grade_f64(665.9, 1000.0), 1);
        assert_eq!(canonical_weight_penalty_grade_f64(666.0, 1000.0), 2);
        assert_eq!(canonical_weight_penalty_grade_f64(66.5, 100.0), 1);
        assert_eq!(canonical_weight_penalty_grade_f64(66.6, 100.0), 2);
        assert_eq!(canonical_weight_penalty_grade_f64(66.7, 100.0), 2);
        assert_eq!(canonical_weight_penalty_grade_f64(79.9, 100.0), 2);
        assert_eq!(canonical_weight_penalty_grade_f64(80.0, 100.0), 3);
        assert_eq!(canonical_weight_penalty_grade_f64(99.6, 100.0), 3);
        assert_eq!(canonical_weight_penalty_grade_f64(100.0, 100.0), 4);
        assert_eq!(canonical_weight_penalty_grade_f64(150.0, 100.0), 4);
        assert_eq!(canonical_weight_penalty_grade_f64(500.0, 0.0), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(0.0, 0.0), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(-10.0, 100.0), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(f64::NAN, 100.0), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(50.0, f64::NAN), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(f64::INFINITY, f64::INFINITY), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(50.0, f64::INFINITY), 0);
        assert_eq!(canonical_weight_penalty_grade_f64(f64::INFINITY, 100.0), 4);
        assert_eq!(canonical_weight_penalty_grade_f64(0.665_999, 1.0), 1);
        assert_eq!(canonical_weight_penalty_grade_f64(0.666_000, 1.0), 2);
        assert_eq!(canonical_weight_penalty_grade_f64(1e300, 1e-300), 4);
        assert_eq!(canonical_weight_penalty_effects_with_bonus(10.0, 100.0, 0.0), (0, 100, 100, false, false));
        assert_eq!(canonical_weight_penalty_effects_with_bonus(50.0, 100.0, 0.0), (1, 100, 50, false, false));
        assert_eq!(canonical_weight_penalty_effects_with_bonus(666.0, 1000.0, 0.0), (2, 50, 50, false, false));
        assert_eq!(canonical_weight_penalty_effects_with_bonus(80.0, 100.0, 0.0), (3, 50, 50, false, false));
        assert_eq!(canonical_weight_penalty_effects_with_bonus(100.0, 100.0, 0.0), (4, 0, 10, false, true));
    }

    #[test]
    fn weight_penalty_bonus_shifts_thresholds_without_scaling_ratios() {
        // With max_load = 10000 and Decrease Weight Lv1 bonus = 3000:
        // cutoffs are 8000 / 9660 / 11000 / 13000 (not 6500 / 8658 / 10400 / 13000).
        assert_eq!(canonical_weight_penalty_grade_with_bonus(7999.0, 10000.0, 3000.0), 0);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(8000.0, 10000.0, 3000.0), 1);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(9659.0, 10000.0, 3000.0), 1);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(9660.0, 10000.0, 3000.0), 2);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(10999.0, 10000.0, 3000.0), 2);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(11000.0, 10000.0, 3000.0), 3);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(12999.0, 10000.0, 3000.0), 3);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(13000.0, 10000.0, 3000.0), 4);
        assert_eq!(
            canonical_weight_penalty_effects_with_bonus(9660.0, 10000.0, 3000.0),
            (2, 50, 50, false, false)
        );
        // Truncated grade 2-4 cutoffs on fractional max_load.
        assert_eq!(canonical_weight_penalty_grade_with_bonus(3665.0, 1001.0, 3000.0), 1);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(3666.0, 1001.0, 3000.0), 2);
        // Negative controls: zero, negative, or NaN bonus fall back safely.
        assert_eq!(canonical_weight_penalty_grade_with_bonus(5000.0, 10000.0, 0.0), 1);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(5000.0, 10000.0, -500.0), 1);
        assert_eq!(canonical_weight_penalty_grade_with_bonus(5000.0, 10000.0, f64::NAN), 1);
    }

    #[test]
    fn grade_expertise_penalty_matches_c4() {
        assert_eq!(grade_rank_index("none"), 0);
        assert_eq!(grade_rank_index("D"), 1);
        assert_eq!(grade_rank_index("s"), 5);
        assert_eq!(expertise_penalty_level("S", 5), 0);
        assert_eq!(expertise_penalty_level("A", 2), 2);
        assert_eq!(expertise_penalty_level("D", -3), 1);
        assert_eq!(grade_penalty_multiplier(0), 1.0);
        assert_eq!(grade_penalty_multiplier(1), GRADE_PENALTY_RATE);
    }
}
