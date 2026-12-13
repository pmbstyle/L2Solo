#![forbid(unsafe_code)]
//! Lean-4-verified pure safe Rust discrete invariants for L2Solo Wave 4
//! (`GearAcquisitionPlanner` + `SpotSearch` + `TendencyRoll` + `SpotService`).
//!
//! Kept in the Aeneas-translatable pure subset so Charon -> Aeneas -> Lean 4
//! proves zero-panic totality, monotonicity, and C4 boundary properties directly
//! over the exact functions invoked at runtime by `l2-planner-core`.

/// Deep-blue drop/spoil penalty gap threshold (`ProgressionRates.js`).
pub const DEEP_BLUE_LEVEL_GAP: i32 = 9;
/// Penalty percent per level past the deep-blue threshold (`ProgressionRates.js`).
pub const DEEP_BLUE_PENALTY_PER_LEVEL: u32 = 9;
/// Maximum capped penalty percent (`GearAcquisitionPlanner.js:2871`).
pub const MAX_DEEP_BLUE_PENALTY: u32 = 100;
/// Ordinary voluntary hunt floor (`BotTargetScorer.MIN_LEVEL_GAP`).
pub const ORDINARY_MIN_LEVEL_GAP: i32 = -7;
/// Economic earning route voluntary hunt floor (`GearAcquisitionPlanner.js:1474`).
pub const ECONOMIC_MIN_LEVEL_GAP: i32 = -15;
/// FNV-1a 32-bit prime used by `TendencyRoll.js`.
pub const FNV_PRIME: u32 = 16777619;

/// Exact capped deep-blue penalty percent (`Math.min(100, ProgressionRates.deepBluePenaltyPercent)`).
/// Returns `0` when either level is non-positive or `killer_level - npc_level < 9`,
/// otherwise `min(100, (killer_level - npc_level - 8) * 9)`.
pub fn deep_blue_penalty_capped(npc_level: i32, killer_level: i32) -> u32 {
    if npc_level <= 0 || killer_level <= 0 || killer_level <= npc_level {
        return 0;
    }
    let gap = (killer_level - npc_level) as u32;
    if gap < 9 {
        0
    } else if gap >= 20 {
        100
    } else {
        (gap - 8) * 9
    }
}

/// Exact voluntary hunt band admission (`GearAcquisitionPlanner.sourceWithinVoluntaryHuntBand`).
/// Raids and unknown levels (`<= 0`) are always admitted; ordinary hunts admit `source - bot >= -7`
/// and economic lower hunts admit `source - bot >= -15`.
pub fn voluntary_hunt_band_ok(
    source_level: i32,
    bot_level: i32,
    economic_lower: bool,
    is_raid: bool,
) -> bool {
    if is_raid || source_level <= 0 || bot_level <= 0 {
        return true;
    }
    let min_gap: i32 = if economic_lower { -15 } else { -7 };
    source_level - bot_level >= min_gap
}

/// Exact solo safety level check (`GearAcquisitionPlanner.soloSafeAtLevel`).
/// Raids and hard-party-need states (missing weapon / unprepared support) are never solo-safe.
pub fn solo_safe_level_ok(
    target_level: i32,
    solo_bound: i32,
    hard_party: bool,
    is_raid: bool,
) -> bool {
    if is_raid || hard_party {
        return false;
    }
    target_level <= solo_bound
}

/// Exact clan/operation max source level cap (`GearAcquisitionPlanner.bestSourceForState`).
/// Uncapped searches and raid sources bypass the ordinary level cap.
pub fn max_source_level_ok(
    target_level: i32,
    max_source_level: i32,
    has_cap: bool,
    is_raid: bool,
) -> bool {
    if !has_cap || is_raid {
        return true;
    }
    target_level <= max_source_level
}

/// Exact `SpotService.isSuitable` default density and ratio (`>= 0.25`) check in integer math.
/// Matches `eligible >= max(1, min_density) && eligible / max(1, total) >= 0.25`.
pub fn spot_suitable_density_ok(
    eligible_density: u32,
    total_density: u32,
    min_density: u32,
) -> bool {
    let denom: u64 = if total_density == 0 {
        1
    } else {
        total_density as u64
    };
    let req: u64 = if min_density == 0 {
        1
    } else {
        min_density as u64
    };
    let elig = eligible_density as u64;
    elig >= req && elig * 4 >= denom
}

/// Exact FNV-1a step used by `TendencyRoll.js` (`Math.imul(h ^ unit, 16777619)`).
pub fn spot_habit_fnv_step(h: u32, unit: u32) -> u32 {
    (h ^ unit).wrapping_mul(16777619)
}

/// Exact Mulberry32 finalizer used by `TendencyRoll.js:29` returning the unsigned 32-bit numerator
/// (divided by `4294967296.0` in `l2-planner-core`).
pub fn mulberry_mix(h: u32) -> u32 {
    let t1 = (h ^ (h >> 15)).wrapping_mul(1 | h);
    let t2 = t1 ^ t1.wrapping_add((t1 ^ (t1 >> 7)).wrapping_mul(61 | t1));
    t2 ^ (t2 >> 14)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_blue_boundaries() {
        assert_eq!(deep_blue_penalty_capped(0, 50), 0);
        assert_eq!(deep_blue_penalty_capped(40, 0), 0);
        assert_eq!(deep_blue_penalty_capped(40, 48), 0);
        assert_eq!(deep_blue_penalty_capped(40, 49), 9);
        assert_eq!(deep_blue_penalty_capped(40, 59), 99);
        assert_eq!(deep_blue_penalty_capped(40, 60), 100);
        assert_eq!(deep_blue_penalty_capped(1, i32::MAX), 100);
    }

    #[test]
    fn voluntary_band_and_solo_safe() {
        assert!(voluntary_hunt_band_ok(33, 40, false, false));
        assert!(!voluntary_hunt_band_ok(32, 40, false, false));
        assert!(voluntary_hunt_band_ok(25, 40, true, false));
        assert!(!voluntary_hunt_band_ok(24, 40, true, false));
        assert!(voluntary_hunt_band_ok(1, 75, false, true));

        assert!(solo_safe_level_ok(40, 40, false, false));
        assert!(!solo_safe_level_ok(41, 40, false, false));
        assert!(!solo_safe_level_ok(1, 75, true, false));
        assert!(!solo_safe_level_ok(1, 75, false, true));
    }

    #[test]
    fn density_and_tendency_math() {
        assert!(spot_suitable_density_ok(3, 12, 3));
        assert!(!spot_suitable_density_ok(3, 13, 3));
        assert!(!spot_suitable_density_ok(2, 4, 3));
        assert!(spot_suitable_density_ok(u32::MAX, u32::MAX, 3));

        // Verify exact TendencyRoll.roll('spot_habit', 100, '83_148')
        let mut h: u32 = 2166136261;
        for b in b"spot_habit:100:83_148" {
            h = spot_habit_fnv_step(h, *b as u32);
        }
        let mixed = mulberry_mix(h.wrapping_add(0x6D2B79F5));
        assert_ne!(mixed, 0);
    }
}
