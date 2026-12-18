import C4Spec.Quest
import C4Spec.Rewards

/-! # Chronicle 4 SP grant and clan quest SP specification

Clean-room integer/exact-rational model of the SP sources outside the ordinary
kill/party/quest-EXP bundle:

* Scroll of SP (skill 2167): add the signed delta `round(power)` to the self target
  SP with no rate and no `expMul`; data levels 1/2/3 have powers 500/5000/100000
  and a negative power subtracts;
* player SP has no cap in native (saturating i64); pet SP is capped at
  `2147483647`;
* Q501 clan alliance finish adds `floor(120000 * questSpRate)` SP;
* Q503 clan ambition finish adds `floor(250000 * questSpRate)` SP (DEC-11
  Option A: both clan quest finishes truncate; the frozen pre-cutover Q503
  `round` is a recorded JS parity divergence);
* SP-only rewards never take `expMul`.

`C4ClanCore` already holds the 120000/250000 pure constants; the clan quest
runtime (`Q501`/`Q503`) is not registered in native, which is tracked separately
through issue #292. Runtime `f64` rounding and item/reagent plumbing remain
tested-only through oracle vectors. -/

namespace C4Spec.Sp

open C4Spec.Rewards
open C4Spec.Quest

/-- `PetRules` SP cap: `2147483647` (signed 32-bit maximum). -/
def petSpCap : Nat := 2147483647

/-- Scroll of SP 2167 delta: `Math.round(power)` as a signed integer
    (`Math.round(Number(power) || 0)`); data powers are positive and a negative
    power subtracts. -/
def giveSpAmount (power : Rat) : Int := roundHalfUp power

/-- Apply Scroll of SP over the current SP counter: `(sp : Int) + round(power)`
    with no rate and no player cap (native SP is a saturating i64 counter). -/
def giveSp (sp : Nat) (power : Rat) : Int := (sp : Int) + giveSpAmount power

/-- Pet SP clamp: `min(sp, 2147483647)`. -/
def clampPetSp (sp : Nat) : Nat := min sp petSpCap

/-- `ClanAllianceRules.SP_REWARD` / `ALLIANCE_SP_REWARD` (Q501). -/
def allianceSpReward : Nat := 120000

/-- `ClanAmbitionRules.SP_REWARD` / `AMBITION_SP_REWARD` (Q503). -/
def ambitionSpReward : Nat := 250000

/-- Q501 finish SP: `floor(120000 * questSpRate)` added to the leader SP. -/
def clanAllianceSpReward (questSpRate : Rat) : Nat :=
  floorClamped ((allianceSpReward : Rat) * questSpRate)

/-- Q503 finish SP: `floor(250000 * questSpRate)` added to the leader SP
(DEC-11 Option A: both Q501/Q503 truncate; the frozen pre-cutover Q503 `round`
is a recorded JS parity divergence). -/
def clanAmbitionSpReward (questSpRate : Rat) : Nat :=
  floorClamped ((ambitionSpReward : Rat) * questSpRate)

/-- Additive SP application used by Q501/Q503 (persisted after the award). -/
def addClanQuestSp (sp reward : Nat) : Nat := sp + reward

end C4Spec.Sp
