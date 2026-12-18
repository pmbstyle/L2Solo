import C4Spec.Rewards

/-! # Chronicle 4 NPC Strong Type max HP specification

Clean-room exact-rational/integer model of the pre-cutover `Npc.fetchMaxHp`
formula for attackable NPCs:

* `effectAdjustedMaxHp base mul add = max(1, roundHalfUp(base * mul + add))`, the
  `Npc.js::effectAdjusted` reader with `EffectStats.multiplier`/`add`;
* Strong Type permanent skills 4303..4311 carry only `maxHpMul`; the C4 NPC
  skill bindings contain no permanent `maxHpAdd` (skill 211 is the only
  `maxHpAdd` passive and is not bound to any NPC), so the C4 rule is
  `strongTypeMaxHp base maxHpMul = max(1, roundHalfUp(base * maxHpMul))`;
* `Math.round` on non-negative values is round-half-up, so `1279 * 1/2`
  becomes `640`; a zero rounded result is floored at `1`.

The runtime multiplies f64 template values, stores the rounded integer in the
hot world's `f32` HP snapshot and reads the permanent multiplier from JSON
skill data; those f64/data-lookup steps remain tested-only through oracle
vectors. -/

namespace C4Spec.Npc

open C4Spec.Rewards

/-- Pre-cutover `Npc.fetchMaxHp` (`effectAdjusted` for `maxHp`):
`max(1, Math.round(baseMaxHp * maxHpMul + maxHpAdd))`. -/
def effectAdjustedMaxHp (base maxHpMul maxHpAdd : Rat) : Nat :=
  max 1 (roundHalfUpClamped (base * maxHpMul + maxHpAdd))

/-- Permanent Strong Type max HP: C4 NPC skill data has no permanent
`maxHpAdd` binding, so the rule reduces to `maxHpAdd = 0`. -/
def strongTypeMaxHp (base maxHpMul : Rat) : Nat :=
  effectAdjustedMaxHp base maxHpMul 0

/-- Exact integer half-multiplier model: round half up of `base / 2`, then the
`max 1` floor. -/
def strongTypeMaxHpHalf (base : Nat) : Nat :=
  max 1 ((base + 1) / 2)

end C4Spec.Npc
