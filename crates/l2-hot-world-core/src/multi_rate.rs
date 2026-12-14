//! Power-of-two Multi-Rate 32 Hz LOD scheduler (`#![forbid(unsafe_code)]`).
//!
//! Base cadence `BASE_HZ = 32` gives `BASE_DT_US = 31_250` (`0.03125 s = 2^-5 s`), which is
//! exact in both integer microseconds and IEEE-754 `f32`/`f64` with zero drift.
//! All power-of-two dividers `[1, 2, 4, 8, 16, 32]` yield `32 / 16 / 8 / 4 / 2 / 1 Hz`
//! with 1-cycle bitmask due tests and zero LCM phase-spike collisions across tiers.

use l2_sim_clock::{SimClock, VirtualClock};

pub const BASE_HZ: u32 = 32;
pub const BASE_DT_US: u64 = 31_250; // 1_000_000 / 32 (exact)
pub const BASE_DT_SEC: f32 = 0.03125; // 2^-5 (exact IEEE-754)
pub const NUM_TIERS: usize = 6;

pub const TIER_FULL_32HZ: u8 = 0; // period 1 (31.25 ms)
pub const TIER_NEAR_16HZ: u8 = 1; // period 2 (62.5 ms)
pub const TIER_MID_8HZ: u8 = 2; // period 4 (125 ms)
pub const TIER_FAR_4HZ: u8 = 3; // period 8 (250 ms)
pub const TIER_OUTER_2HZ: u8 = 4; // period 16 (500 ms)
pub const TIER_IDLE_1HZ: u8 = 5; // period 32 (1000 ms)

pub const TIER_PERIODS: [u32; NUM_TIERS] = [1, 2, 4, 8, 16, 32];

/// Returns the power-of-two tick period (`1..=32`) for `tier`, clamping out-of-range tiers to `32`.
#[inline(always)]
pub const fn period_for_tier(tier: u8) -> u32 {
    let idx = tier as usize;
    if idx < NUM_TIERS {
        TIER_PERIODS[idx]
    } else {
        TIER_PERIODS[NUM_TIERS - 1]
    }
}

/// Returns the exact step `dt` in seconds for one firing of `tier`.
#[inline(always)]
pub const fn dt_sec_for_tier(tier: u8) -> f32 {
    (period_for_tier(tier) as f32) * BASE_DT_SEC
}

/// 1-cycle power-of-two bitmask check: true iff an entity at `(tier, phase)` is due on `tick`.
#[inline(always)]
pub const fn is_tier_due(tick: u64, tier: u8, phase: u8) -> bool {
    let mask = (period_for_tier(tier) as u64) - 1;
    (tick.wrapping_add(phase as u64) & mask) == 0
}

/// Maps a requested `target_ms` interval under `base_hz` (default 32) to the largest power-of-two
/// tier period in `[1, 2, 4, 8, 16, 32]` that does not exceed `target_ms` (minimum `1`).
pub fn period_from_target_ms(base_hz: u32, target_ms: u32) -> u32 {
    if base_hz == 0 || target_ms == 0 {
        return 1;
    }
    let rhs = (target_ms as u128) * (base_hz as u128);
    let mut best = 1u32;
    for &p in &TIER_PERIODS {
        if (p as u128) * 1000 <= rhs {
            best = p;
        }
    }
    best
}

/// Deterministic distance + hysteresis LOD tier assignment matching L2Solo hot-actor rules:
/// - `in_combat` or `promoted` -> `TIER_FULL_32HZ` (0)
/// - `dist <= full_enter` or (`prev_tier == 0 && dist <= full_exit`) -> `TIER_FULL_32HZ` (0)
/// - `dist <= mid_radius` -> `TIER_NEAR_16HZ` (1)
/// - `dist <= vis_radius` -> `TIER_FAR_4HZ` (3)
/// - `dist <= keep_hot_radius` -> `TIER_OUTER_2HZ` (4)
/// - beyond `keep_hot_radius` or no real players -> `TIER_IDLE_1HZ` (5)
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn assign_lod_tier(
    nearest_dist: f64,
    prev_tier: u8,
    in_combat: bool,
    promoted: bool,
    full_enter: f64,
    full_exit: f64,
    mid_radius: f64,
    vis_radius: f64,
    keep_hot_radius: f64,
) -> u8 {
    if in_combat || promoted {
        return TIER_FULL_32HZ;
    }
    if !nearest_dist.is_finite() || nearest_dist < 0.0 {
        return TIER_IDLE_1HZ;
    }
    if nearest_dist <= full_enter || (prev_tier == TIER_FULL_32HZ && nearest_dist <= full_exit) {
        TIER_FULL_32HZ
    } else if nearest_dist <= mid_radius {
        TIER_NEAR_16HZ
    } else if nearest_dist <= vis_radius {
        TIER_FAR_4HZ
    } else if nearest_dist <= keep_hot_radius {
        TIER_OUTER_2HZ
    } else {
        TIER_IDLE_1HZ
    }
}

/// Deterministic 32 Hz tick clock backed by `l2_sim_clock::VirtualClock` with exact microsecond time.
#[derive(Clone, Debug)]
pub struct MultiRateClock {
    inner: VirtualClock,
    now_us: u64,
}

impl MultiRateClock {
    pub const fn new(start_ms: u64) -> Self {
        let now_us = start_ms.saturating_mul(1000);
        Self {
            inner: VirtualClock::new(now_us / 1000),
            now_us,
        }
    }

    #[inline(always)]
    pub fn tick(&self) -> u64 {
        self.inner.current_tick()
    }

    #[inline(always)]
    pub fn now_us(&self) -> u64 {
        self.now_us
    }

    #[inline(always)]
    pub fn now_ms(&self) -> u64 {
        self.now_us / 1000
    }

    /// Advances by exactly `steps` 32 Hz ticks (`31_250 us` each) with zero cumulative drift.
    pub fn advance_steps(&mut self, steps: u32) -> u64 {
        for _ in 0..steps {
            self.now_us = self.now_us.saturating_add(BASE_DT_US);
            let target_ms = self.now_us / 1000;
            let delta_ms = target_ms.saturating_sub(self.inner.now_ms());
            self.inner.advance_tick(delta_ms);
        }
        self.inner.current_tick()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_32hz_step_is_exact_without_drift_over_32000_ticks() {
        let mut clock = MultiRateClock::new(10_000);
        assert_eq!(clock.advance_steps(32_000), 32_000);
        // 32,000 ticks at 32 Hz = exactly 1,000 seconds = 1,000,000 ms.
        assert_eq!(clock.now_ms(), 1_010_000);
        assert_eq!(clock.now_us(), 1_010_000_000);
        assert_eq!(dt_sec_for_tier(TIER_FULL_32HZ) * 32.0, 1.0);
        assert_eq!(dt_sec_for_tier(TIER_IDLE_1HZ), 1.0);
    }

    #[test]
    fn phase_staggering_spreads_work_evenly_and_avoids_spikes() {
        let mut per_tick_counts = [0usize; 32];
        for entity_id in 0..320u32 {
            let phase = (entity_id & 31) as u8;
            for tick in 0..32u64 {
                if is_tier_due(tick, TIER_IDLE_1HZ, phase) {
                    per_tick_counts[tick as usize] += 1;
                }
            }
        }
        assert!(per_tick_counts.iter().all(|&c| c == 10));
    }

    #[test]
    fn assign_lod_tier_respects_combat_hysteresis_and_non_finite() {
        assert_eq!(
            assign_lod_tier(99999.0, TIER_IDLE_1HZ, true, false, 1500.0, 2000.0, 3500.0, 6000.0, 9000.0),
            TIER_FULL_32HZ
        );
        // Hysteresis keeps tier 0 until > full_exit.
        assert_eq!(
            assign_lod_tier(1800.0, TIER_FULL_32HZ, false, false, 1500.0, 2000.0, 3500.0, 6000.0, 9000.0),
            TIER_FULL_32HZ
        );
        assert_eq!(
            assign_lod_tier(1800.0, TIER_FAR_4HZ, false, false, 1500.0, 2000.0, 3500.0, 6000.0, 9000.0),
            TIER_NEAR_16HZ
        );
        assert_eq!(
            assign_lod_tier(f64::INFINITY, TIER_FULL_32HZ, false, false, 1500.0, 2000.0, 3500.0, 6000.0, 9000.0),
            TIER_IDLE_1HZ
        );
        assert_eq!(
            assign_lod_tier(f64::NAN, TIER_FULL_32HZ, false, false, 1500.0, 2000.0, 3500.0, 6000.0, 9000.0),
            TIER_IDLE_1HZ
        );
        assert_eq!(period_from_target_ms(32, 31), 1);
        assert_eq!(period_from_target_ms(32, 62), 1);
        assert_eq!(period_from_target_ms(32, 63), 2);
        assert_eq!(period_from_target_ms(1500, 1), 1);
        assert_eq!(period_from_target_ms(32, 250), 8);
        assert_eq!(period_from_target_ms(32, 1000), 32);

        let sat_clock = MultiRateClock::new(u64::MAX);
        assert_eq!(sat_clock.now_ms(), sat_clock.now_us() / 1000);
    }
}
