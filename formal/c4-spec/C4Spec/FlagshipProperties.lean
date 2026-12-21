import Init
import C4Spec.DeathPenalty
import C4Spec.Resurrect
import C4Spec.Economy
import C4Spec.Trade

/-! # North Star §4.D Flagship Properties

Formal end-to-end compositions over the real `C4Spec` definitions (zero
admitted placeholders, standard axioms only):

1. **Death/EXP non-exploit invariant**: composing
   `C4Spec.DeathPenalty.deathPenaltyLoss` with
   `C4Spec.Resurrect.deathRestoreCredit` / `deathRestoreTotal`, dying and
   resurrecting at any recovery percentage can never yield more EXP than
   `expBefore`.
2. **NPC economy no-arbitrage**: for any positive base price `base > 0`,
   canonical NPC liquidation price `max 1 (base / 2)` never exceeds
   `C4Spec.Economy.displayPrice base taxPct taxLimitPct` (and is strictly
   less for all `base ≥ 2`).
3. **Two-sided trade conservation**: `C4Spec.Trade.settleSideA` and
   `C4Spec.Trade.settleSideB` conserve the exact total count of every item id
   when both offers are held by their respective bags.

(Wallet transfer, stack split/merge, and warehouse deposit/withdraw
conservation over the Aeneas-extracted `l2_economy_verified` implementation
are already proved in `formal/aeneas/economy/EconomyLean/Proofs.lean` and
`formal/c4-refinement/C4Refinement/Economy.lean`.) -/

namespace C4Spec.FlagshipProperties

/-- Flagship Property 1a: Death penalty loss never exceeds `expBefore`. -/
theorem deathPenaltyLoss_le_expBefore
    (expBefore level maxLevel : Nat)
    (thresholds : Nat → Nat)
    (ctx : C4Spec.DeathPenalty.DeathPenaltyContext) :
    C4Spec.DeathPenalty.deathPenaltyLoss expBefore level maxLevel thresholds ctx ≤ expBefore := by
  unfold C4Spec.DeathPenalty.deathPenaltyLoss
  split
  · omega
  · exact Nat.min_le_left expBefore _

/-- Flagship Property 1b: Composing `deathPenaltyLoss` with
`C4Spec.Resurrect.deathRestoreTotal` never increases total EXP above
`expBefore`, for any recovery percentage `pct : Rat`. -/
theorem death_resurrect_non_exploit
    (expBefore level maxLevel : Nat)
    (thresholds : Nat → Nat)
    (ctx : C4Spec.DeathPenalty.DeathPenaltyContext)
    (pct : Rat) :
    let lost := C4Spec.DeathPenalty.deathPenaltyLoss expBefore level maxLevel thresholds ctx
    C4Spec.Resurrect.deathRestoreTotal lost (expBefore - lost) expBefore pct ≤ expBefore := by
  intro lost
  unfold C4Spec.Resurrect.deathRestoreTotal
  exact Nat.min_le_left expBefore _

/-- Flagship Property 1c: The raw `deathRestoreCredit` never exceeds `lost`, so
`(expBefore - lost) + deathRestoreCredit lost pct ≤ expBefore` even without the
outer `min expBefore` cap. -/
theorem deathPenaltyLoss_non_exploit
    (expBefore level maxLevel : Nat)
    (thresholds : Nat → Nat)
    (ctx : C4Spec.DeathPenalty.DeathPenaltyContext)
    (pct : Rat) :
    let lost := C4Spec.DeathPenalty.deathPenaltyLoss expBefore level maxLevel thresholds ctx
    (expBefore - lost) + C4Spec.Resurrect.deathRestoreCredit lost pct ≤ expBefore := by
  intro lost
  have hLost : lost ≤ expBefore :=
    deathPenaltyLoss_le_expBefore expBefore level maxLevel thresholds ctx
  have hCredit : C4Spec.Resurrect.deathRestoreCredit lost pct ≤ lost := by
    unfold C4Spec.Resurrect.deathRestoreCredit
    exact Nat.min_le_left lost _
  omega

/-- Flagship Property 2a: For any positive base price `base > 0`, tax rate, and
Strife tax ceiling, the canonical NPC buy-back price `max 1 (base / 2)` never
exceeds `C4Spec.Economy.displayPrice base taxPct taxLimitPct`. -/
theorem npc_roundtrip_no_arbitrage (base taxPct taxLimitPct : Nat) (hBase : 0 < base) :
    Nat.max 1 (base / 2) ≤ C4Spec.Economy.displayPrice base taxPct taxLimitPct := by
  unfold C4Spec.Economy.displayPrice
  have hHalf : base / 2 ≤ base := Nat.div_le_self base 2
  unfold Nat.max
  rw [Nat.max_def]
  split <;> omega

/-- Flagship Property 2b: Strict profit-free property for every item with
`base ≥ 2`, at any tax rate and Strife tax ceiling. -/
theorem npc_roundtrip_strict_sink (base taxPct taxLimitPct : Nat) (hBase : 2 ≤ base) :
    Nat.max 1 (base / 2) < C4Spec.Economy.displayPrice base taxPct taxLimitPct := by
  unfold C4Spec.Economy.displayPrice
  have hHalf : base / 2 < base := Nat.div_lt_self (by omega) (by omega)
  unfold Nat.max
  rw [Nat.max_def]
  split <;> omega

/-- Flagship Property 3: Two-sided settlement via `C4Spec.Trade.settleSideA` and
`C4Spec.Trade.settleSideB` conserves the exact count of every item id `x` when
both offers are held by their respective bags. -/
theorem trade_settlement_conserves
    (a b : C4Spec.Trade.TradeBag)
    (offerA offerB : C4Spec.Trade.Offer)
    (hA : C4Spec.Trade.offerHeldBy a offerA)
    (hB : C4Spec.Trade.offerHeldBy b offerB)
    (x : Nat) :
    (C4Spec.Trade.settleSideA a b offerA offerB).count x +
    (C4Spec.Trade.settleSideB a b offerA offerB).count x =
    a.count x + b.count x := by
  have hax : offerA x ≤ a.count x := hA x
  have hbx : offerB x ≤ b.count x := hB x
  unfold C4Spec.Trade.settleSideA C4Spec.Trade.settleSideB
  dsimp only
  omega

end C4Spec.FlagshipProperties
