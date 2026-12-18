import C4Spec.Rewards

/-! # JavaScript rounding and integer conversion semantics

Clean-room exact-rational model of the JavaScript numeric rounding operations
used throughout the C4 rule pipeline (`Math.round`, `Math.floor`, `Math.ceil`):

* `Math.round(x)` is `floor(x + 1/2)`: a half-way tie rounds toward `+∞`, so
  `2.5 -> 3`, `-2.5 -> -2`, `-0.5 -> -0` (the rational model returns `0`);
* `Math.floor(x)` is the greatest integer `≤ x`; `Math.ceil(x) = -floor(-x)`.

The exact model matches the ECMAScript `Math.round` rule for finite rationals;
runtime `f64` inputs, finite-range limits, `-0` and `NaN`/`±Infinity` handling
are pinned by oracle vectors and remain tested-only. The C4 rule models use the
same round-half-up primitive as `C4Spec.Rewards.roundHalfUp`. -/

namespace C4Spec.Rounding

open C4Spec.Rewards

/-- `Math.floor`: greatest integer at most `x`. -/
def jsFloor (x : Rat) : Int := Rat.floor x

/-- `Math.ceil`: `-floor(-x)`. -/
def jsCeil (x : Rat) : Int := -Rat.floor (-x)

/-- `Math.round`: floor of `x + 1/2` (ties round toward positive infinity). -/
def jsRound (x : Rat) : Int := Rat.floor (x + 1 / 2)

theorem jsRound_eq_roundHalfUp (x : Rat) : jsRound x = roundHalfUp x := rfl

end C4Spec.Rounding
