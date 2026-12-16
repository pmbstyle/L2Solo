import Init

/-! # Chronicle 4 resurrection specification

Clean-room exact-rational model of the C4 `Resurrection` (1016) and
`Mass Resurrection` (1254) EXP recovery percent:

`restore = clamp(base * witMod, base, min(base + 20, 100))` for `0 < base < 100`,
with `base >= 100` returning `100` and `base <= 0` returning `0`.

The lower clamp is `base` as fixed by the spec rule: the caster's WIT scaling
never reduces recovery below the spell's base percentage. The runtime `f64`
implementation (`calc_resurrect_restore_pct`) computes the same expression with
`f64` arithmetic; bit-exact `f64` and WIT base-stat table lookup are tested-only
by oracle vectors. -/

namespace C4Spec.Resurrect

/-- Clamp `x` into `[lo, hi]`. -/
def clampBetween (x lo hi : Rat) : Rat :=
  if x < lo then lo else if hi < x then hi else x

/-- Upper recovery cap `min(base + 20, 100)`. -/
def resurrectCap (base : Rat) : Rat :=
  if base + 20 ≤ 100 then base + 20 else 100

/-- Resurrection EXP recovery percent with caster WIT modifier scaling. -/
def resurrectRestorePct (base witMod : Rat) : Rat :=
  if base ≤ 0 then 0
  else if 100 ≤ base then 100
  else clampBetween (base * witMod) base (resurrectCap base)

end C4Spec.Resurrect
