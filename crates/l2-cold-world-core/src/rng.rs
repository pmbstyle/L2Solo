#![forbid(unsafe_code)]

//! Deterministic RNG abstraction for `l2-cold-world-core`.
//!
//! - Production runs use `FastRng` (SplitMix64) entirely inside Rust with zero JS callbacks.
//! - Deterministic unit tests pass a custom `ColdRng` implementation (or `SliceRng`)
//!   preserving exact draw count and draw order.

/// Source of uniform `f64` random values in `[0.0, 1.0)`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `ColdRng`",
    label = "expected a deterministic RNG implementing `ColdRng`",
    note = "Pass `l2_cold_world_core::rng::FastRng::from_seed(seed)` in production or `SliceRng` in deterministic replay tests."
)]
pub trait ColdRng {
    fn next_f64(&mut self) -> f64;

    /// Returns `true` if a fallible external RNG (such as a JS callback) has
    /// already errored so callers can avoid triggering further side effects.
    #[inline]
    fn aborted(&self) -> bool {
        false
    }
}

/// Fast zero-allocation SplitMix64 PRNG for production cold-world simulation.
#[derive(Debug, Clone)]
pub struct FastRng {
    state: u64,
}

impl FastRng {
    #[inline]
    pub fn from_seed(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    /// Preserve the exact next draw when a combat job yields or is saved.
    /// Unlike the constructor, a live stream can legally have state zero.
    pub fn checkpoint(&self) -> u64 {
        self.state
    }

    pub fn resume(state: u64) -> Self {
        Self { state }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

impl ColdRng for FastRng {
    #[inline]
    fn next_f64(&mut self) -> f64 {
        // 53 bits of uniform precision in [0.0, 1.0)
        ((self.next_u64() >> 11) as f64) * (1.0 / 9_007_199_254_740_992.0)
    }
}

/// Replay RNG over a fixed slice of pre-drawn `[0.0, 1.0)` floats (used in pure-Rust tests).
#[derive(Debug, Clone)]
pub struct SliceRng<'a> {
    rolls: &'a [f64],
    cursor: usize,
    fallback: f64,
}

impl<'a> SliceRng<'a> {
    #[inline]
    pub fn new(rolls: &'a [f64], fallback: f64) -> Self {
        Self {
            rolls,
            cursor: 0,
            fallback,
        }
    }

    #[inline]
    pub fn used(&self) -> usize {
        self.cursor
    }
}

impl<'a> ColdRng for SliceRng<'a> {
    #[inline]
    fn next_f64(&mut self) -> f64 {
        if self.cursor < self.rolls.len() {
            let v = self.rolls[self.cursor];
            self.cursor += 1;
            v
        } else {
            self.cursor += 1;
            self.fallback
        }
    }
}

/// Closure-backed `ColdRng` adapter for callers supplying a custom draw function.
pub struct FnRng<F: FnMut() -> f64>(pub F);

impl<F: FnMut() -> f64> ColdRng for FnRng<F> {
    #[inline]
    fn next_f64(&mut self) -> f64 {
        (self.0)()
    }
}

/// Exact ECMAScript `Math.round(x)` semantics (ties round toward `+infinity`).
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if x >= -0.5 && x < 0.0 {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}
