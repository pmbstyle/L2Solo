#!/usr/bin/env node
// Reproducible probe for why the f64 base-EXP / level-gap formulas stay in the runtime
// and are covered by JS parity vectors instead of the Lean-verified integer core.
//
// Compares the pinned JS MobExperience gap factor `(5/6)^k` for k = gap - 5 = 0..77 with:
//   1. the exact rational 5^k / 6^k converted to f64 via BigInt, and
//   2. a 1e12 fixed-point factor with Math.round(exp * factor) on a sampled EXP range.
// Run: node verification/aeneas/f64-parity-probe.mjs

function jsPow(k) {
  return (5 / 6) ** k;
}

function exactRationalF64(k) {
  return Number(5n ** BigInt(k)) / Number(6n ** BigInt(k));
}

function jsRound(x) {
  return Math.floor(x + 0.5);
}

const rationalMismatch = [];
const rationalMatch = [];
for (let k = 0; k <= 77; k += 1) {
  if (jsPow(k) === exactRationalF64(k)) rationalMatch.push(k);
  else rationalMismatch.push(k);
}
console.log("gap factor k = gap - 5, integer gaps k = 0..77");
console.log("  JS (5/6)^k vs exact rational 5^k/6^k converted to f64:");
console.log("    mismatches: " + rationalMismatch.length + " / 78");
console.log("    matching k: " + JSON.stringify(rationalMatch));
const kGe2 = [];
for (let k = 2; k <= 77; k += 1) if (jsPow(k) !== exactRationalF64(k)) kGe2.push(k);
console.log("    over k = 2..77: " + kGe2.length + " / 76 differ (k = 3 is the only k >= 2 match)");
if (rationalMatch.includes(3)) {
  console.log("    k = 3 check: (5/6)^3 = " + jsPow(3) + ", 125/216 = " + exactRationalF64(3));
}

let fixedMismatch = 0;
let fixedTotal = 0;
const examples = [];
for (let k = 0; k <= 30; k += 1) {
  const p = jsPow(k);
  const q = jsRound(p * 1e12) / 1e12;
  for (let exp = 1; exp <= 200000; exp += 7) {
    fixedTotal += 1;
    const exact = jsRound(exp * p);
    const fixed = jsRound(exp * q);
    if (exact !== fixed) {
      fixedMismatch += 1;
      if (examples.length < 5) examples.push({ k, exp, exact, fixed });
    }
  }
}
console.log("  1e12 fixed-point factor + Math.round(exp * factor) vs JS:");
console.log("    mismatches: " + fixedMismatch + " / " + fixedTotal + " sampled (gap, exp) pairs");
console.log("    examples: " + JSON.stringify(examples));
