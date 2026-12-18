import Init

/-! # Chronicle 4 progression specification

Clean-room mathematical model of the pre-cutover C4 progression rules. All values
are exact `Nat` arithmetic, matching `ProgressionCap` for every C4 range (total EXP
stays far below the `2^53` JavaScript integer limit). The floating-point runtime
representation and `u64` saturating-add behaviour above the C4 range are covered
by oracle vectors, not by this model. -/

namespace C4Spec.Progression

/-- Chronicle 4 maximum character level. -/
def c4MaxLevel : Nat := 78

/-- `ProgressionCap.effectiveLevelCap`: the smaller of the configured maximum
level and the content cap. Callers validate `1 ≤ contentCap ≤ maxLevel ≤ 78`. -/
def effectiveLevelCap (maxLevel contentCap : Nat) : Nat :=
  Nat.min maxLevel contentCap

/-- `ProgressionCap.clampLevel`: clamp a level into `[1, cap]`. -/
def clampLevel (level cap : Nat) : Nat :=
  Nat.max 1 (Nat.min level cap)

/-- Upper bound on total EXP at `capLevel`: `thresholds[capLevel] - 1`
(saturating at zero). `thresholds 0 = 0`; `thresholds l` is the total EXP needed
to reach level `l + 1`. -/
def maximumAllowedExperience (capLevel : Nat) (thresholds : Nat → Nat) : Nat :=
  let upper := thresholds capLevel
  if upper = 0 then 0 else upper - 1

/-- A valid C4 experience table: `thresholds 0 = 0` and thresholds strictly
increase with level. -/
def ValidExperienceTable (thresholds : Nat → Nat) : Prop :=
  thresholds 0 = 0 ∧ ∀ l, thresholds l < thresholds (l + 1)

/-- Clamp total EXP to the maximum allowed for the cap. -/
def clampTotalExperience (totalExp maxAllowedExp : Nat) : Nat :=
  Nat.min totalExp maxAllowedExp

/-- Result of one EXP award (`ProgressionCap.applyAward`). -/
structure ExpAward where
  requested : Nat
  accepted : Nat
  discarded : Nat
  totalExp : Nat
  deriving Repr, DecidableEq

/-- Exact integer accounting for granting `requestedExp` on top of `currentExp`
under `maxAllowedExp`: the new total is clamped, `accepted` is what was actually
added, and `discarded` is the remainder of the request. -/
def applyAward (currentExp requestedExp maxAllowedExp : Nat) : ExpAward :=
  let totalExp := Nat.min (currentExp + requestedExp) maxAllowedExp
  let accepted := if totalExp > currentExp then totalExp - currentExp else 0
  let discarded := if requestedExp > accepted then requestedExp - accepted else 0
  { requested := requestedExp, accepted := accepted, discarded := discarded,
    totalExp := totalExp }

/-- Forward scan of the thresholds `0 .. n-1`, starting at index `i`. Each match
sets the result to `i + 1`; the final result is the last matched `i + 1`, or
`res` when no threshold matched. -/
def scanFrom (value : Nat) (thresholds : Nat → Nat) : Nat → Nat → Nat → Nat
  | 0, _, res => res
  | n + 1, i, res =>
      scanFrom value thresholds n (i + 1)
        (if thresholds i ≤ value then i + 1 else res)

/-- `ProgressionCap.levelForExperience`: clamp total EXP to the cap bound and
scan levels `1 .. capLevel` for the last threshold `≤ value`. `fallback` is used
only when no threshold matches; for a valid C4 table `thresholds 0 = 0`, level 1
always matches. -/
def levelForExperience (totalExp fallback capLevel : Nat)
    (thresholds : Nat → Nat) : Nat :=
  let value := Nat.min totalExp (maximumAllowedExperience capLevel thresholds)
  scanFrom value thresholds capLevel 0 (clampLevel fallback capLevel)

-- ## Staged-progression over-cap overlay (`progression.overcap_policy`)

/-- Result of one staged-progression award, including the over-cap overlay
(native) or the pre-cutover JS clamped reference (kill/quest). -/
structure OvercapAward where
  totalExp : Nat
  level : Nat
  acceptedExp : Nat
  discardedExp : Nat
  deriving Repr, DecidableEq

/-- Native staged-progression award overlay: preserve at least the existing
level and EXP, so an existing character above the effective cap never loses
level or EXP when awarded. -/
def overcapAward (currentLevel currentExp requestedExp capLevel : Nat)
    (thresholds : Nat → Nat) : OvercapAward :=
  let award := applyAward currentExp requestedExp
    (maximumAllowedExperience capLevel thresholds)
  let resolved := levelForExperience award.totalExp currentLevel capLevel thresholds
  { totalExp := Nat.max currentExp award.totalExp,
    level := Nat.max currentLevel resolved,
    acceptedExp := award.accepted,
    discardedExp := award.discarded }

/-- Pre-cutover JS kill/quest reference: clamp `totalExp` to the cap bound; the
kill path also lowers an over-cap level to the resolved level. -/
def jsKillAward (currentLevel currentExp requestedExp capLevel : Nat)
    (thresholds : Nat → Nat) : OvercapAward :=
  let award := applyAward currentExp requestedExp
    (maximumAllowedExperience capLevel thresholds)
  let resolved := levelForExperience award.totalExp currentLevel capLevel thresholds
  { totalExp := award.totalExp, level := resolved,
    acceptedExp := award.accepted, discardedExp := award.discarded }

/-- Pre-cutover JS quest reference: keeps the existing level but clamps EXP. -/
def jsQuestAward (currentLevel currentExp requestedExp capLevel : Nat)
    (thresholds : Nat → Nat) : OvercapAward :=
  let award := applyAward currentExp requestedExp
    (maximumAllowedExperience capLevel thresholds)
  { totalExp := award.totalExp, level := currentLevel,
    acceptedExp := award.accepted, discardedExp := award.discarded }

end C4Spec.Progression
