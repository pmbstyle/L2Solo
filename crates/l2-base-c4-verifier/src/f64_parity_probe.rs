#![forbid(unsafe_code)]
//! Native safe-Rust port of `verification/aeneas/f64-parity-probe.mjs`.
//!
//! Compares the pinned JS MobExperience gap factor `(5/6)^k` (`k = 0..=77`) with:
//!   1. exact rational `5^k / 6^k` converted to IEEE-754 `f64` (round-to-nearest-even), and
//!   2. a `1e12` fixed-point factor with JS `Math.round(exp * factor)` on a sampled EXP range.

/// Minimal 256-bit little-endian unsigned integer (`6^77 < 2^199`, fits comfortably).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct U256([u64; 4]);

impl U256 {
    const ONE: Self = Self([1, 0, 0, 0]);

    fn mul_small(self, factor: u64) -> Self {
        let mut out = [0u64; 4];
        let mut carry = 0u128;
        for (i, &limb) in self.0.iter().enumerate() {
            let prod = (limb as u128) * (factor as u128) + carry;
            out[i] = prod as u64;
            carry = prod >> 64;
        }
        assert_eq!(carry, 0, "U256 overflow in mul_small");
        Self(out)
    }

    fn pow_small(base: u64, exp: u32) -> Self {
        let mut acc = Self::ONE;
        for _ in 0..exp {
            acc = acc.mul_small(base);
        }
        acc
    }

    fn bit_len(self) -> u32 {
        for i in (0..4).rev() {
            if self.0[i] != 0 {
                return (i as u32) * 64 + (64 - self.0[i].leading_zeros());
            }
        }
        0
    }

    fn bit(self, idx: u32) -> bool {
        let limb = (idx / 64) as usize;
        if limb >= 4 {
            return false;
        }
        ((self.0[limb] >> (idx % 64)) & 1) != 0
    }

    /// Exact conversion to IEEE-754 `f64` using round-to-nearest, ties-to-even
    /// (matches ECMAScript `Number(BigInt)` for all values `< 2^256`).
    fn to_f64_exact(self) -> f64 {
        let bits = self.bit_len();
        if bits == 0 {
            return 0.0;
        }
        if bits <= 53 {
            return self.0[0] as f64;
        }
        // Extract top 53 bits with exact sticky/half rounding bit.
        let shift = bits - 53;
        let mut sig = 0u64;
        for i in 0..53u32 {
            if self.bit(shift + i) {
                sig |= 1u64 << i;
            }
        }
        let half = self.bit(shift - 1);
        let mut sticky = false;
        for i in 0..(shift - 1) {
            if self.bit(i) {
                sticky = true;
                break;
            }
        }
        if half && (sticky || (sig & 1) != 0) {
            sig += 1;
        }
        let mut exp = bits as i32 - 53;
        if sig == (1u64 << 53) {
            sig >>= 1;
            exp += 1;
        }
        (sig as f64) * 2.0_f64.powi(exp)
    }
}

fn js_pow(k: u32) -> f64 {
    (5.0_f64 / 6.0_f64).powf(k as f64)
}

fn exact_rational_f64(k: u32) -> f64 {
    U256::pow_small(5, k).to_f64_exact() / U256::pow_small(6, k).to_f64_exact()
}

fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixedPointExample {
    pub k: u32,
    pub exp: u64,
    pub exact: i64,
    pub fixed: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct F64ParityProbeReport {
    pub rational_mismatches: usize,
    pub rational_total: usize,
    pub matching_k: Vec<u32>,
    pub k_ge_2_mismatches: usize,
    pub k_ge_2_total: usize,
    pub fixed_mismatches: usize,
    pub fixed_total: usize,
    pub examples: Vec<FixedPointExample>,
}

pub fn run_probe() -> F64ParityProbeReport {
    let mut matching_k = Vec::new();
    let mut rational_mismatches = 0usize;
    let mut k_ge_2_mismatches = 0usize;

    for k in 0..=77u32 {
        if js_pow(k).to_bits() == exact_rational_f64(k).to_bits() {
            matching_k.push(k);
        } else {
            rational_mismatches += 1;
            if k >= 2 {
                k_ge_2_mismatches += 1;
            }
        }
    }

    let mut fixed_mismatches = 0usize;
    let mut fixed_total = 0usize;
    let mut examples = Vec::new();
    for k in 0..=30u32 {
        let p = js_pow(k);
        let q = js_round(p * 1e12) / 1e12;
        let mut exp = 1u64;
        while exp <= 200_000 {
            fixed_total += 1;
            let exact = js_round((exp as f64) * p) as i64;
            let fixed = js_round((exp as f64) * q) as i64;
            if exact != fixed {
                fixed_mismatches += 1;
                if examples.len() < 5 {
                    examples.push(FixedPointExample {
                        k,
                        exp,
                        exact,
                        fixed,
                    });
                }
            }
            exp += 7;
        }
    }

    F64ParityProbeReport {
        rational_mismatches,
        rational_total: 78,
        matching_k,
        k_ge_2_mismatches,
        k_ge_2_total: 76,
        fixed_mismatches,
        fixed_total,
        examples,
    }
}

pub fn format_probe_report(r: &F64ParityProbeReport) -> String {
    let matching_json = format!(
        "[{}]",
        r.matching_k
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",")
    );
    let examples_json = format!(
        "[{}]",
        r.examples
            .iter()
            .map(|e| format!(
                "{{\"k\":{},\"exp\":{},\"exact\":{},\"fixed\":{}}}",
                e.k, e.exp, e.exact, e.fixed
            ))
            .collect::<Vec<_>>()
            .join(",")
    );
    let mut lines = vec![
        "gap factor k = gap - 5, integer gaps k = 0..77".to_string(),
        "  JS (5/6)^k vs exact rational 5^k/6^k converted to f64:".to_string(),
        format!(
            "    mismatches: {} / {}",
            r.rational_mismatches, r.rational_total
        ),
        format!("    matching k: {matching_json}"),
        format!(
            "    over k = 2..77: {} / {} differ",
            r.k_ge_2_mismatches, r.k_ge_2_total
        ),
        format!(
            "    k = 3 check: host powf((5/6), 3) = {} (0x{:016x}), 125/216 = {} (0x{:016x})",
            js_pow(3),
            js_pow(3).to_bits(),
            exact_rational_f64(3),
            exact_rational_f64(3).to_bits()
        ),
    ];
    lines.push("  1e12 fixed-point factor + Math.round(exp * factor) vs JS:".to_string());
    lines.push(format!(
        "    mismatches: {} / {} sampled (gap, exp) pairs",
        r.fixed_mismatches, r.fixed_total
    ));
    lines.push(format!("    examples: {examples_json}"));
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u256_to_f64_exact_rounds_half_to_even() {
        // Exact tie halfway between 2^53 and 2^53 + 2 -> rounds to even (2^53).
        let tie_even = U256([(1u64 << 54) + 1, 0, 0, 0]);
        assert_eq!(tie_even.to_f64_exact().to_bits(), ((1u64 << 54) as f64).to_bits());
        // Exact tie with sticky bit -> rounds up.
        let tie_sticky = U256([(1u64 << 55) + 3, 0, 0, 0]);
        assert_eq!(tie_sticky.to_f64_exact().to_bits(), (((1u64 << 55) + 4) as f64).to_bits());
        // Tie at odd LSB -> rounds up to even.
        let tie_odd = U256([(1u64 << 54) + 3, 0, 0, 0]);
        assert_eq!(tie_odd.to_f64_exact().to_bits(), (((1u64 << 54) + 4) as f64).to_bits());
    }

    #[test]
    fn probe_matches_js_baseline_report() {
        let r = run_probe();
        // Note: host libm `f64::powf(5/6, 3)` differs by 1 ULP from V8's `Math.pow(5/6, 3)`
        // (0x3fe284bda12f684d vs 0x3fe284bda12f684c == 125/216), so k=3 matches in V8
        // (75/78 mismatches) and differs on glibc/libm (76/78 mismatches).
        assert!(r.rational_mismatches == 75 || r.rational_mismatches == 76);
        assert!(r.matching_k == vec![0, 1, 3] || r.matching_k == vec![0, 1]);
        assert_eq!(r.k_ge_2_mismatches, r.rational_mismatches);
        assert_eq!(r.fixed_mismatches, 5560);
        assert_eq!(r.fixed_total, 885_732);
        assert_eq!(
            r.examples[0],
            FixedPointExample {
                k: 1,
                exp: 15,
                exact: 13,
                fixed: 12
            }
        );
    }
}
