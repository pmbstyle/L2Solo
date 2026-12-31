#![forbid(unsafe_code)]
//! Verification-ready pure safe Rust Chronicle 4 integer rules, stat bonus tables,
//! hard caps, enchant scaling, weight penalties, death EXP brackets, servitor EXP
//! penalties, henna rules, raid curse thresholds, and NPC sell floors.
//!
//! Designed with pure integer arithmetic (zero floats, zero allocations, zero FFI)
//! so every function in this crate is directly amenable to formal verification
//! (Charon -> Aeneas -> Lean 4).

/// Base stat selector IDs for `base_stat_bonus_pct`.
pub const STAT_STR: u8 = 0;
pub const STAT_DEX: u8 = 1;
pub const STAT_CON: u8 = 2;
pub const STAT_INT: u8 = 3;
pub const STAT_WIT: u8 = 4;
pub const STAT_MEN: u8 = 5;

/// Chronicle 4 hard stat caps.
pub const MAX_CRIT_RATE: i32 = 500;
pub const MAX_PATK_SPD: i32 = 1500;
pub const MAX_CAST_SPD: i32 = 1999;
pub const MAX_RUN_SPD: i32 = 250;
pub const MAX_MAGIC_CRIT_PERMILLE: i32 = 300;

/// Chronicle 4 shield perfect block chance (percent).
pub const DEFAULT_PERFECT_SHIELD_BLOCK_RATE_PCT: u32 = 5;

/// Chronicle 4 weapon enchant success rates (percent).
pub const FIGHTER_WEAPON_ENCHANT_CHANCE_PCT: u32 = 70;
pub const MAGE_WEAPON_ENCHANT_CHANCE_PCT: u32 = 40;

/// Chronicle 4 armor & accessory enchant success rates (percent at the first unsafe step,
/// rounded from `200 / 3`). Per-level C4 armor decay lives in `l2-items-core`.
pub const ARMOR_ENCHANT_CHANCE_PCT: u32 = 67;
pub const ACCESSORY_ENCHANT_CHANCE_PCT: u32 = 67;

/// Chronicle 4 Raid Curse max attacker level above boss level before penalty triggers.
pub const RAID_CURSE_MAX_LEVEL_DIFF: i32 = 8;

/// Chronicle 4 Pet hunger threshold (percent of max feed) and hungry combat stat multiplier (percent).
pub const PET_HUNGER_THRESHOLD_PCT: u32 = 55;
pub const PET_HUNGRY_COMBAT_STAT_PCT: u32 = 50;

/// Item crystal grade IDs for enchant scaling.
pub const GRADE_NONE: u8 = 0;
pub const GRADE_D: u8 = 1;
pub const GRADE_C: u8 = 2;
pub const GRADE_B: u8 = 3;
pub const GRADE_A: u8 = 4;
pub const GRADE_S: u8 = 5;

/// Weapon enchant P.Atk scaling classes.
/// Class 0 covers 1H sword/blunt, dagger, polearm, and single fist.
/// Class 1 (constant name retained for API compatibility) covers 2H sword/blunt, dual, and dualfist.
pub const ENCHANT_CLASS_ONE_HAND_OR_STAFF: u8 = 0;
pub const ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE: u8 = 1;
pub const ENCHANT_CLASS_BOW: u8 = 2;

/// Canonical Chronicle 4 base stat bonus tables (indices 1..=99; index 0 mirrors 1).
/// Each entry is the signed percentage offset `pct` such that `multiplier = (100 + pct) / 100`.
pub const STR_BONUS_PCT: [i16; 100] = [
    -70, -70, -69, -68, -66, -65, -64, -63, -61, -60, -58, -57, -55, -54, -52, -50, -49, -47, -45,
    -43, -41, -39, -37, -34, -32, -29, -27, -24, -22, -19, -16, -13, -10, -6, -3, 1, 4, 8, 12, 16,
    20, 24, 29, 33, 38, 43, 48, 54, 59, 65, 71, 77, 83, 90, 97, 104, 111, 119, 127, 135, 143, 152,
    161, 171, 180, 191, 201, 212, 223, 235, 247, 259, 272, 286, 299, 314, 329, 344, 360, 377, 394,
    412, 430, 449, 469, 489, 511, 533, 555, 579, 603, 629, 655, 682, 710, 739, 770, 801, 833, 867,
];

pub const DEX_BONUS_PCT: [i16; 100] = [
    -15, -15, -14, -14, -13, -12, -11, -10, -10, -9, -8, -7, -6, -6, -5, -4, -3, -2, -1, 0, 1, 1,
    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 24, 25, 26, 27, 28,
    29, 30, 32, 33, 34, 35, 36, 38, 39, 40, 41, 43, 44, 45, 47, 48, 49, 51, 52, 53, 55, 56, 57, 59,
    60, 62, 63, 65, 66, 68, 69, 71, 72, 74, 75, 77, 78, 80, 82, 83, 85, 87, 88, 90, 92, 93, 95, 97,
    99, 100, 102, 104,
];

pub const CON_BONUS_PCT: [i16; 100] = [
    -54, -54, -53, -52, -50, -49, -47, -46, -44, -42, -41, -39, -37, -35, -33, -31, -29, -27, -25,
    -23, -20, -18, -15, -13, -10, -7, -5, -2, 1, 4, 7, 10, 14, 17, 21, 24, 28, 32, 36, 40, 44, 48,
    53, 58, 62, 67, 72, 77, 83, 88, 94, 100, 106, 112, 118, 125, 131, 138, 145, 153, 160, 168, 176,
    184, 193, 202, 211, 220, 230, 240, 250, 260, 271, 282, 294, 306, 318, 330, 343, 356, 370, 384,
    399, 414, 429, 445, 461, 478, 496, 513, 532, 551, 570, 590, 611, 633, 654, 677, 700, 724,
];

pub const INT_BONUS_PCT: [i16; 100] = [
    -45, -45, -44, -43, -42, -41, -39, -38, -37, -36, -35, -33, -32, -31, -29, -28, -26, -25, -23,
    -22, -20, -19, -17, -15, -14, -12, -10, -8, -6, -5, -3, -1, 1, 3, 5, 7, 10, 12, 14, 16, 19, 21,
    23, 26, 28, 31, 34, 36, 39, 42, 45, 47, 50, 53, 57, 60, 63, 66, 69, 73, 76, 80, 83, 87, 91, 95,
    99, 102, 107, 111, 115, 119, 124, 128, 133, 137, 142, 147, 152, 157, 162, 167, 173, 178, 184,
    189, 195, 201, 207, 213, 219, 226, 232, 239, 246, 253, 260, 267, 274, 282,
];

pub const WIT_BONUS_PCT: [i16; 100] = [
    -60, -60, -58, -56, -54, -52, -49, -47, -44, -42, -39, -36, -32, -29, -25, -22, -18, -14, -9,
    -5, 0, 5, 10, 16, 22, 28, 34, 41, 48, 55, 63, 71, 80, 89, 98, 108, 118, 129, 141, 153, 165,
    179, 193, 207, 223, 239, 256, 273, 292, 312, 332, 354, 376, 400, 425, 452, 479, 508, 539, 570,
    604, 639, 676, 715, 756, 799, 843, 891, 940, 992, 1047, 1104, 1164, 1227, 1294, 1364, 1437,
    1514, 1594, 1679, 1768, 1861, 1959, 2062, 2170, 2284, 2403, 2528, 2660, 2798, 2943, 3095, 3255,
    3422, 3598, 3783, 3977, 4181, 4395, 4620,
];

pub const MEN_BONUS_PCT: [i16; 100] = [
    1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 19, 20, 21, 22, 23, 25, 26, 27, 28,
    30, 31, 32, 34, 35, 36, 38, 39, 40, 42, 43, 45, 46, 48, 49, 50, 52, 53, 55, 57, 58, 60, 61, 63,
    65, 66, 68, 70, 71, 73, 75, 76, 78, 80, 82, 84, 85, 87, 89, 91, 93, 95, 97, 99, 101, 103, 105,
    107, 109, 111, 113, 115, 117, 120, 122, 124, 126, 129, 131, 133, 135, 138, 140, 143, 145, 147,
    150, 152, 155, 158, 160, 163, 165, 168,
];

/// Clamp a raw base stat value into the canonical C4 table index `[1, 99]`.
#[inline]
pub fn clamp_base_stat_index(stat_val: i32) -> usize {
    if stat_val <= 1 {
        1
    } else if stat_val >= 99 {
        99
    } else {
        stat_val as usize
    }
}

/// Return the canonical Chronicle 4 signed percent offset for `(stat_kind, stat_val)`.
/// Unknown `stat_kind` returns `0` (`1.00x`).
#[inline]
pub fn base_stat_bonus_pct(stat_kind: u8, stat_val: i32) -> i16 {
    let idx = clamp_base_stat_index(stat_val);
    match stat_kind {
        STAT_STR => STR_BONUS_PCT[idx],
        STAT_DEX => DEX_BONUS_PCT[idx],
        STAT_CON => CON_BONUS_PCT[idx],
        STAT_INT => INT_BONUS_PCT[idx],
        STAT_WIT => WIT_BONUS_PCT[idx],
        STAT_MEN => MEN_BONUS_PCT[idx],
        _ => 0,
    }
}

#[inline]
pub fn clamp_crit_rate(val: i32) -> i32 {
    val.clamp(0, MAX_CRIT_RATE)
}

#[inline]
pub fn clamp_patk_spd(val: i32) -> i32 {
    val.clamp(1, MAX_PATK_SPD)
}

#[inline]
pub fn clamp_cast_spd(val: i32) -> i32 {
    val.clamp(1, MAX_CAST_SPD)
}

#[inline]
pub fn clamp_run_spd(val: i32) -> i32 {
    val.clamp(0, MAX_RUN_SPD)
}

/// Enchant bonus steps for a raw enchant level, widened to `i64` so the arithmetic
/// is overflow-free and can be clamped to `i32::MAX` explicitly. `over_multiplier` is
/// `2` for weapon P.Atk/M.Atk (over-enchant steps count double) and `3` for armor
/// (over-enchant steps give +3 each). This is behavior-identical to the previous
/// `i32` saturating chain but uses only operations supported by the Aeneas Lean
/// backend (no `i32::saturating_mul` external).
#[inline]
fn enchant_bonus_steps(enchant_level: i32, over_multiplier: i64) -> i64 {
    if enchant_level <= 0 {
        0
    } else if enchant_level < 3 {
        enchant_level as i64
    } else {
        3 + (enchant_level as i64 - 3) * over_multiplier
    }
}

/// Clamp a non-negative `i64` enchant bonus to the `i32` saturated range.
#[inline]
fn clamp_enchant_bonus_i32(value: i64) -> i32 {
    if value > i32::MAX as i64 {
        i32::MAX
    } else {
        value as i32
    }
}

/// Canonical Chronicle 4 weapon P.Atk bonus per enchant level.
/// Over-enchant steps above `+3` double the step value.
/// - 1H Sword / 1H Blunt / Dagger / Polearm / Fist: NG 0, D +2, C/B +3, A +4, S +5
/// - 2H Sword / 2H Blunt / Dual / Dualfist: NG 0, D +2, C/B +4, A +5, S +6
/// - Bow: NG 0, D +4, C/B +6, A +8, S +10
#[inline]
pub fn weapon_enchant_patk_bonus(grade_id: u8, weapon_class: u8, enchant_level: i32) -> i32 {
    if enchant_level <= 0 {
        return 0;
    }
    let per_step: i64 = match weapon_class {
        ENCHANT_CLASS_BOW => match grade_id {
            GRADE_S => 10,
            GRADE_A => 8,
            GRADE_B | GRADE_C => 6,
            GRADE_D => 4,
            _ => 0,
        },
        ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE => match grade_id {
            GRADE_S => 6,
            GRADE_A => 5,
            GRADE_B | GRADE_C => 4,
            GRADE_D => 2,
            _ => 0,
        },
        _ => match grade_id {
            GRADE_S => 5,
            GRADE_A => 4,
            GRADE_B | GRADE_C => 3,
            GRADE_D => 2,
            _ => 0,
        },
    };
    clamp_enchant_bonus_i32(enchant_bonus_steps(enchant_level, 2) * per_step)
}

/// Canonical Chronicle 4 weapon M.Atk bonus per enchant level (NG 0, D +2, C/B/A +3, S +4).
#[inline]
pub fn weapon_enchant_matk_bonus(grade_id: u8, enchant_level: i32) -> i32 {
    if enchant_level <= 0 {
        return 0;
    }
    let per_step: i64 = match grade_id {
        GRADE_S => 4,
        GRADE_A | GRADE_B | GRADE_C => 3,
        GRADE_D => 2,
        _ => 0,
    };
    clamp_enchant_bonus_i32(enchant_bonus_steps(enchant_level, 2) * per_step)
}

/// Canonical Chronicle 4 armor/accessory P.Def/M.Def bonus per enchant level (+1 up to +3, +3 above +3).
#[inline]
pub fn armor_enchant_def_bonus(enchant_level: i32) -> i32 {
    if enchant_level <= 0 {
        return 0;
    }
    clamp_enchant_bonus_i32(enchant_bonus_steps(enchant_level, 3))
}

/// Canonical Chronicle 4 weapon enchant success chance in percent (`40%` C+ mage, `70%` fighter).
#[inline]
pub fn default_weapon_enchant_chance_pct(is_magic_weapon: bool) -> u32 {
    if is_magic_weapon {
        MAGE_WEAPON_ENCHANT_CHANCE_PCT
    } else {
        FIGHTER_WEAPON_ENCHANT_CHANCE_PCT
    }
}

/// Chronicle 4 level-bracketed Death EXP loss in basis points (`100` = `1.00%`).
/// - Lv 1..=19: `10.00%` (`1000` bps) — Lv 1..=4 protected by Lucky (`194`) in caller
/// - Lv 20..=39: `7.00%` (`700` bps)
/// - Lv 40+: `4.00%` (`400` bps)
///
/// Clan war / Seven Signs festival deaths divide loss by 4 (`250` / `175` / `100` bps).
#[inline]
pub fn death_exp_loss_bps(level: u32, quarter_penalty: bool) -> u32 {
    let base_bps = if level <= 19 {
        1000
    } else if level <= 39 {
        700
    } else {
        400
    };
    if quarter_penalty {
        base_bps / 4
    } else {
        base_bps
    }
}

/// Exact Chronicle 4 death EXP loss for a level EXP interval and a loss rate in
/// basis points: `floor((2 * interval * bps + 10000) / 20000)`, i.e.
/// `Math.round(interval * bps / 10000)` with exact half-up ties (for example the
/// level-2 interval 295 at 10% gives 29.5 -> 30), matching the latest pre-cutover
/// `DeathExperience.calculateLoss` ordering with
/// `bps = death_exp_loss_bps(level, quarter_penalty)`:
/// `Math.round(levelInterval * (bps / 100) / 100)`.
///
/// Returns `None` when `bps > 10000` or when `interval > 900_000_000_000_000`
/// (the intermediate `2 * interval * bps + 10000` would not fit in `u64`; the
/// largest Chronicle 4 level interval is 360,000,000).
#[inline]
pub fn death_exp_loss(interval: u64, bps: u32) -> Option<u64> {
    if bps > 10000 || interval > 900_000_000_000_000 {
        return None;
    }
    let scaled = interval * 2 * u64::from(bps);
    Some((scaled + 10000) / 20000)
}

/// Chronicle 4 Weight Penalty (Skill `4270`) grade `0..=4` using exact cross-multiplied integer arithmetic.
/// - `< 50%` -> `0`
/// - `>= 50%` and `< 66.6%` (`333/500`) -> `1`
/// - `>= 66.6%` and `< 80%` -> `2`
/// - `>= 80%` and `< 100%` -> `3`
/// - `>= 100%` -> `4`
#[inline]
pub fn weight_penalty_grade(load: u64, max_load: u64) -> u8 {
    if max_load == 0 || load == 0 {
        return 0;
    }
    let l = load as u128;
    let m = max_load as u128;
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

/// Weight penalty movement speed multiplier in percent (`100`, `50`, or `0`).
#[inline]
pub fn weight_penalty_run_spd_pct(grade: u8) -> u32 {
    match grade {
        0 | 1 => 100,
        2 | 3 => 50,
        _ => 0,
    }
}

/// Weight penalty HP/MP/CP regeneration multiplier in percent (`100`, `50`, or `10`).
#[inline]
pub fn weight_penalty_regen_pct(grade: u8) -> u32 {
    match grade {
        0 => 100,
        1 | 2 | 3 => 50,
        _ => 10,
    }
}

/// Whether the given Weight Penalty grade blocks attacks and skills (`grade >= 3`).
#[inline]
pub fn weight_penalty_blocks_combat(grade: u8) -> bool {
    grade >= 3
}

/// Whether the given Weight Penalty grade blocks movement (`grade >= 4`).
#[inline]
pub fn weight_penalty_blocks_move(grade: u8) -> bool {
    grade >= 4
}

/// Chronicle 4 servitor kill EXP penalty (percent of owner's kill EXP consumed by active servitor).
/// Siege summons (`13`, `299`) and unknown IDs return `0`.
#[inline]
pub fn servitor_exp_penalty_pct(skill_id: u32) -> u8 {
    match skill_id {
        1331..=1333 => 5,
        1276..=1278 => 10,
        25 | 283 | 1129 | 1334 => 15,
        301 | 1111 | 1128 | 1226 => 30,
        1154 | 1225 | 1227 | 1228 => 90,
        _ => 0,
    }
}

/// Chronicle 4 Henna slot count by class lineage length:
/// - 0th-class starter (`lineage_len <= 1`): `0` slots
/// - 1st class transfer (`lineage_len == 2`): `2` slots
/// - 2nd/3rd class transfer (`lineage_len >= 3`): `3` slots
#[inline]
pub fn henna_slots_for_lineage_len(lineage_len: u32) -> u8 {
    if lineage_len <= 1 {
        0
    } else if lineage_len == 2 {
        2
    } else {
        3
    }
}

/// Chronicle 4 Henna removal fee (`20%` of draw `wear_fee`).
#[inline]
pub fn henna_cancel_fee(wear_fee: u64) -> u64 {
    wear_fee / 5
}

/// Chronicle 4 Raid Curse threshold: applies to ALL Raid Bosses (including Grand Bosses)
/// when `attacker_level > boss_level + 8`.
#[inline]
pub fn raid_curse_applies(attacker_level: i32, boss_level: i32) -> bool {
    attacker_level > boss_level.saturating_add(RAID_CURSE_MAX_LEVEL_DIFF)
}

/// Chronicle 4 NPC liquidation price: `0` for zero/negative base price, else `max(1, base_price / 2)`.
#[inline]
pub fn npc_buy_price(base_price: i64) -> i64 {
    if base_price <= 0 {
        0
    } else {
        let half = base_price / 2;
        if half < 1 {
            1
        } else {
            half
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_base_stat_tables_match_c4_landmarks() {
        assert_eq!(base_stat_bonus_pct(STAT_WIT, 20), 0);
        assert_eq!(base_stat_bonus_pct(STAT_WIT, 30), 63);
        assert_eq!(base_stat_bonus_pct(STAT_WIT, 40), 165);
        assert_eq!(base_stat_bonus_pct(STAT_MEN, 10), 11);
        assert_eq!(base_stat_bonus_pct(STAT_MEN, 20), 22);
        assert_eq!(base_stat_bonus_pct(STAT_DEX, 10), -8);
        assert_eq!(base_stat_bonus_pct(STAT_DEX, 20), 1);
        assert_eq!(base_stat_bonus_pct(STAT_CON, 43), 58);
        assert_eq!(base_stat_bonus_pct(STAT_STR, 40), 20);
        assert_eq!(base_stat_bonus_pct(STAT_INT, 40), 19);
        // Bounds clamp safely to 1..=99
        assert_eq!(base_stat_bonus_pct(STAT_STR, -5), STR_BONUS_PCT[1]);
        assert_eq!(base_stat_bonus_pct(STAT_WIT, 250), WIT_BONUS_PCT[99]);
    }

    #[test]
    fn hard_stat_caps_enforce_c4_bounds() {
        assert_eq!(clamp_crit_rate(650), 500);
        assert_eq!(clamp_crit_rate(-10), 0);
        assert_eq!(clamp_patk_spd(2200), 1500);
        assert_eq!(clamp_patk_spd(0), 1);
        assert_eq!(clamp_cast_spd(2500), 1999);
        assert_eq!(clamp_run_spd(310), 250);
    }

    #[test]
    fn enchant_scaling_handles_1h_2h_and_bow() {
        // +10 S-grade: weaponValue = 3 + 7*2 = 17
        assert_eq!(weapon_enchant_patk_bonus(GRADE_S, ENCHANT_CLASS_ONE_HAND_OR_STAFF, 10), 85);
        assert_eq!(weapon_enchant_patk_bonus(GRADE_S, ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE, 10), 102);
        assert_eq!(weapon_enchant_patk_bonus(GRADE_S, ENCHANT_CLASS_BOW, 10), 170);
        // +3 D-grade (D 2H uses 2 per step, matching 1H)
        assert_eq!(weapon_enchant_patk_bonus(GRADE_D, ENCHANT_CLASS_ONE_HAND_OR_STAFF, 3), 6);
        assert_eq!(weapon_enchant_patk_bonus(GRADE_D, ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE, 3), 6);
        assert_eq!(weapon_enchant_patk_bonus(GRADE_D, ENCHANT_CLASS_BOW, 3), 12);
        // No-grade returns 0
        assert_eq!(weapon_enchant_patk_bonus(GRADE_NONE, ENCHANT_CLASS_ONE_HAND_OR_STAFF, 3), 0);
        assert_eq!(weapon_enchant_matk_bonus(GRADE_NONE, 3), 0);
        // M.Atk and armor
        assert_eq!(weapon_enchant_matk_bonus(GRADE_S, 4), 20);
        assert_eq!(armor_enchant_def_bonus(4), 6);
        // Chances
        assert_eq!(default_weapon_enchant_chance_pct(false), 70);
        assert_eq!(default_weapon_enchant_chance_pct(true), 40);
    }

    #[test]
    fn death_exp_brackets_and_clan_war_quartering() {
        assert_eq!(death_exp_loss_bps(10, false), 1000);
        assert_eq!(death_exp_loss_bps(25, false), 700);
        assert_eq!(death_exp_loss_bps(40, false), 400);
        assert_eq!(death_exp_loss_bps(60, false), 400);
        assert_eq!(death_exp_loss_bps(76, false), 400);
        assert_eq!(death_exp_loss_bps(76, true), 100);
        assert_eq!(death_exp_loss_bps(25, true), 175);
    }

    #[test]
    fn weight_penalty_exact_boundaries() {
        assert_eq!(weight_penalty_grade(499, 1000), 0);
        assert_eq!(weight_penalty_grade(500, 1000), 1);
        assert_eq!(weight_penalty_grade(665, 1000), 1);
        assert_eq!(weight_penalty_grade(666, 1000), 2);
        assert_eq!(weight_penalty_grade(45_953, 69_000), 1);
        assert_eq!(weight_penalty_grade(45_954, 69_000), 2); // exact 333/500
        assert_eq!(weight_penalty_grade(2, 3), 2); // above 333/500
        assert_eq!(weight_penalty_grade(799, 1000), 2);
        assert_eq!(weight_penalty_grade(800, 1000), 3);
        assert_eq!(weight_penalty_grade(999, 1000), 3);
        assert_eq!(weight_penalty_grade(1000, 1000), 4);
        assert_eq!(weight_penalty_grade(1500, 1000), 4);
        assert_eq!(weight_penalty_grade(500, 0), 0);
        assert_eq!(weight_penalty_regen_pct(3), 50);
        assert_eq!(weight_penalty_regen_pct(4), 10);
        assert!(!weight_penalty_blocks_combat(2));
        assert!(weight_penalty_blocks_combat(3));
        assert!(!weight_penalty_blocks_move(3));
        assert!(weight_penalty_blocks_move(4));
    }

    #[test]
    fn servitor_henna_raid_curse_and_sell_rules() {
        assert_eq!(servitor_exp_penalty_pct(1331), 5);
        assert_eq!(servitor_exp_penalty_pct(1276), 10);
        assert_eq!(servitor_exp_penalty_pct(25), 15);
        assert_eq!(servitor_exp_penalty_pct(1111), 30);
        assert_eq!(servitor_exp_penalty_pct(1225), 90);
        assert_eq!(servitor_exp_penalty_pct(13), 0);

        assert_eq!(henna_slots_for_lineage_len(1), 0);
        assert_eq!(henna_slots_for_lineage_len(2), 2);
        assert_eq!(henna_slots_for_lineage_len(3), 3);
        assert_eq!(henna_slots_for_lineage_len(4), 3);
        assert_eq!(henna_cancel_fee(37_000), 7_400);

        assert!(!raid_curse_applies(48, 40));
        assert!(raid_curse_applies(49, 40));

        assert_eq!(npc_buy_price(0), 0);
        assert_eq!(npc_buy_price(-10), 0);
        assert_eq!(npc_buy_price(1), 1);
        assert_eq!(npc_buy_price(100), 50);
    }

    /// Reference implementation of the original i32 saturating enchant formula. The
    /// production helpers were widened to i64 + explicit clamp for Aeneas extraction;
    /// this test proves the refactor is behavior-identical, including overflow edges.
    fn reference_patk_bonus(grade_id: u8, weapon_class: u8, enchant_level: i32) -> i32 {
        if enchant_level <= 0 {
            return 0;
        }
        let safe_steps = if enchant_level < 3 { enchant_level } else { 3 };
        let over_steps = if enchant_level > 3 { enchant_level - 3 } else { 0 };
        let steps = safe_steps.saturating_add(over_steps.saturating_mul(2));
        let per_step = match weapon_class {
            ENCHANT_CLASS_BOW => match grade_id {
                GRADE_S => 10,
                GRADE_A => 8,
                GRADE_B | GRADE_C => 6,
                GRADE_D => 4,
                _ => 0,
            },
            ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE => match grade_id {
                GRADE_S => 6,
                GRADE_A => 5,
                GRADE_B | GRADE_C => 4,
                GRADE_D => 2,
                _ => 0,
            },
            _ => match grade_id {
                GRADE_S => 5,
                GRADE_A => 4,
                GRADE_B | GRADE_C => 3,
                GRADE_D => 2,
                _ => 0,
            },
        };
        steps.saturating_mul(per_step)
    }

    fn reference_matk_bonus(grade_id: u8, enchant_level: i32) -> i32 {
        if enchant_level <= 0 {
            return 0;
        }
        let safe_steps = if enchant_level < 3 { enchant_level } else { 3 };
        let over_steps = if enchant_level > 3 { enchant_level - 3 } else { 0 };
        let steps = safe_steps.saturating_add(over_steps.saturating_mul(2));
        let per_step = match grade_id {
            GRADE_S => 4,
            GRADE_A | GRADE_B | GRADE_C => 3,
            GRADE_D => 2,
            _ => 0,
        };
        steps.saturating_mul(per_step)
    }

    fn reference_armor_bonus(enchant_level: i32) -> i32 {
        if enchant_level <= 0 {
            return 0;
        }
        let safe_steps = if enchant_level < 3 { enchant_level } else { 3 };
        let over_steps = if enchant_level > 3 { enchant_level - 3 } else { 0 };
        safe_steps.saturating_add(over_steps.saturating_mul(3))
    }

    #[test]
    fn enchant_scaling_matches_original_saturating_semantics() {
        let levels = [
            i32::MIN,
            i32::MIN + 1,
            -1,
            0,
            1,
            2,
            3,
            4,
            5,
            7,
            10,
            16,
            100,
            1_000_000,
            100_000_000,
            107_374_182,
            107_374_183,
            1_073_741_823,
            1_073_741_824,
            i32::MAX - 3,
            i32::MAX - 1,
            i32::MAX,
        ];
        for level in levels {
            assert_eq!(armor_enchant_def_bonus(level), reference_armor_bonus(level), "armor level {level}");
            for grade in 0..=6u8 {
                assert_eq!(
                    weapon_enchant_matk_bonus(grade, level),
                    reference_matk_bonus(grade, level),
                    "matk grade {grade} level {level}"
                );
                for class in 0..=3u8 {
                    assert_eq!(
                        weapon_enchant_patk_bonus(grade, class, level),
                        reference_patk_bonus(grade, class, level),
                        "patk grade {grade} class {class} level {level}"
                    );
                }
            }
        }
    }

    #[test]
    fn death_exp_loss_rounds_half_up_and_bounds() {
        // Canonical C4 experience-table intervals: level 1 is 68, level 10 is
        // 22972, level 20 is 187921, level 40 is 1714151 and level 78 is 360000000.
        assert_eq!(death_exp_loss(68, 1000), Some(7)); // floor((68 + 5) / 10)
        assert_eq!(death_exp_loss(68, 250), Some(2));
        assert_eq!(death_exp_loss(22972, 1000), Some(2297));
        assert_eq!(death_exp_loss(22972, 250), Some(574));
        assert_eq!(death_exp_loss(187921, 700), Some(13154));
        assert_eq!(death_exp_loss(187921, 175), Some(3289));
        assert_eq!(death_exp_loss(1714151, 400), Some(68566));
        assert_eq!(death_exp_loss(1714151, 100), Some(17142));
        assert_eq!(death_exp_loss(360_000_000, 400), Some(14_400_000));
        assert_eq!(death_exp_loss(360_000_000, 100), Some(3_600_000));
        // Round-half-up edges (JavaScript Math.round for non-negative values).
        assert_eq!(death_exp_loss(5, 1000), Some(1));
        assert_eq!(death_exp_loss(15, 1000), Some(2));
        assert_eq!(death_exp_loss(25, 1000), Some(3));
        assert_eq!(death_exp_loss(4, 1000), Some(0));
        // Exact .5 tie at the canonical level-2 interval (295 * 10% = 29.5 -> 30).
        assert_eq!(death_exp_loss(295, 1000), Some(30));
        // Zero rate and guard rails.
        assert_eq!(death_exp_loss(123_456, 0), Some(0));
        assert_eq!(death_exp_loss(123_456, 10000), Some(123_456));
        assert_eq!(death_exp_loss(123_456, 10001), None);
        assert_eq!(death_exp_loss(900_000_000_000_001, 1000), None);
    }
}
