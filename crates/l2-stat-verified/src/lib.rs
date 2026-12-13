#![forbid(unsafe_code)]
//! Pure safe integer & bitmask C4 character-stat invariants for L2Solo
//! (`Formulas.js` / `ColdCombatProfile.js` / `SkillRequirements.js`).
//!
//! Written in the Aeneas-supported Rust subset and translated directly via Charon + Aeneas
//! to Lean 4 (`crates/l2-stat-lean`). Every function in this crate is called directly at
//! runtime by `l2-stat-core` (zero dead verified code, zero model drift).

pub const MAX_MAGIC_CRIT_PERMILLE: u64 = 300;
pub const REQ_FLAG_WEAPON: u32 = 1;
pub const REQ_FLAG_ARMOR_ALL: u32 = 2;
pub const REQ_FLAG_ARMOR_ANY: u32 = 4;
pub const REQ_FLAG_EXCL_ARMOR: u32 = 8;
pub const REQ_FLAG_SET: u32 = 16;
pub const REQ_FLAG_EXCL_SET: u32 = 32;
pub const REQ_FLAG_SHIELD: u32 = 64;

/// Clamps a rounded effective base stat (`STR/DEX/CON/INT/WIT/MEN`) to at least `1`
/// (`ColdCombatProfile.effectiveStats`).
pub fn clamp_effective_base_stat(raw: i64) -> u64 {
    if raw < 1 {
        1
    } else {
        raw as u64
    }
}

/// Computes the safe 0-based row index into a non-empty class vital table (`hp`/`mp`/`cp`)
/// matching `Formulas.classVital`: `min(table_len, max(1, level)) - 1`.
/// For `table_len >= 1`, guarantees the returned index is strictly `< table_len`.
pub fn clamp_vital_index(level: i64, table_len: u64) -> u64 {
    if table_len == 0 {
        return 0;
    }
    let lv: u64 = if level < 1 { 1 } else { level as u64 };
    let clamped = if lv > table_len { table_len } else { lv };
    clamped - 1
}

/// Clamps an integer magic critical rate (in per mille) into `[0, 300]`
/// (`Formulas.magicCriticalRate`).
pub fn clamp_magic_crit_permille(raw: i64) -> u64 {
    if raw < 0 {
        0
    } else {
        let v = raw as u64;
        if v > MAX_MAGIC_CRIT_PERMILLE {
            MAX_MAGIC_CRIT_PERMILLE
        } else {
            v
        }
    }
}

/// Clamps an integer positive stat (`pAtk`, `mAtk`, `pDef`, `mDef`, `atkSpd`, `castSpd`) to `>= 1`.
pub fn clamp_positive_stat(raw: i64) -> u64 {
    if raw < 1 {
        1
    } else {
        raw as u64
    }
}

/// Clamps an integer non-negative stat (`evasion`, `maxCp`, `critical`, `runSpd`) to `>= 0`.
pub fn clamp_nonneg_stat(raw: i64) -> u64 {
    if raw < 0 {
        0
    } else {
        raw as u64
    }
}

/// Evaluates bitmask gear requirements matching `SkillRequirements.requirementsMet`.
/// Linear form avoids branch explosion during Aeneas translation.
#[allow(clippy::too_many_arguments)]
pub fn requirements_bitmask_holds(
    req_flags: u32,
    req_weapon: u32,
    req_armor_all: u32,
    req_armor_any: u32,
    excl_armor: u32,
    req_set: u32,
    excl_set: u32,
    gear_weapon: u32,
    gear_armor: u32,
    gear_set: u32,
    gear_shield: bool,
) -> bool {
    if req_flags == 0 {
        return true;
    }
    let w_ok = if (req_flags & REQ_FLAG_WEAPON) == 0 {
        true
    } else if (gear_weapon & req_weapon) != 0 {
        true
    } else {
        false
    };
    let a_all_ok = if (req_flags & REQ_FLAG_ARMOR_ALL) == 0 {
        true
    } else if (gear_armor & req_armor_all) == req_armor_all {
        true
    } else {
        false
    };
    let a_any_ok = if (req_flags & REQ_FLAG_ARMOR_ANY) == 0 {
        true
    } else if (gear_armor & req_armor_any) != 0 {
        true
    } else {
        false
    };
    let a_excl_ok = if (req_flags & REQ_FLAG_EXCL_ARMOR) == 0 {
        true
    } else if (gear_armor & excl_armor) == 0 {
        true
    } else {
        false
    };
    let s_ok = if (req_flags & REQ_FLAG_SET) == 0 {
        true
    } else if (gear_set & req_set) != 0 {
        true
    } else {
        false
    };
    let s_excl_ok = if (req_flags & REQ_FLAG_EXCL_SET) == 0 {
        true
    } else if (gear_set & excl_set) == 0 {
        true
    } else {
        false
    };
    let sh_ok = if (req_flags & REQ_FLAG_SHIELD) == 0 {
        true
    } else {
        gear_shield
    };
    w_ok & a_all_ok & a_any_ok & a_excl_ok & s_ok & s_excl_ok & sh_ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stat_clamps_and_requirements() {
        assert_eq!(clamp_effective_base_stat(-5), 1);
        assert_eq!(clamp_effective_base_stat(0), 1);
        assert_eq!(clamp_effective_base_stat(42), 42);

        assert_eq!(clamp_vital_index(0, 80), 0);
        assert_eq!(clamp_vital_index(1, 80), 0);
        assert_eq!(clamp_vital_index(80, 80), 79);
        assert_eq!(clamp_vital_index(999, 80), 79);
        assert_eq!(clamp_vital_index(5, 0), 0);

        assert_eq!(clamp_magic_crit_permille(-10), 0);
        assert_eq!(clamp_magic_crit_permille(120), 120);
        assert_eq!(clamp_magic_crit_permille(500), 300);

        assert_eq!(clamp_positive_stat(0), 1);
        assert_eq!(clamp_nonneg_stat(-1), 0);

        assert!(requirements_bitmask_holds(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, false));
        assert!(!requirements_bitmask_holds(REQ_FLAG_SHIELD, 0, 0, 0, 0, 0, 0, 0, 0, 0, false));
        assert!(requirements_bitmask_holds(REQ_FLAG_SHIELD, 0, 0, 0, 0, 0, 0, 0, 0, 0, true));
        assert!(requirements_bitmask_holds(
            REQ_FLAG_WEAPON | REQ_FLAG_EXCL_ARMOR,
            0b1010,
            0,
            0,
            0b0100,
            0,
            0,
            0b0010,
            0b0001,
            0,
            false
        ));
    }
}
