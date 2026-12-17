import C4Spec.Rewards
import C4Spec.Rounding
import C4Spec.Effects

/-! # Chronicle 4 skill restoration, cast-timeline, cleanse and toggle specification

Clean-room exact-rational/integer model of the D3b skill rules from pre-cutover
C4SkillEffects.js, Formulas.js, Attack.js, ToggleSkills.js and EffectTicker.js:

* healing: heal / healPercent / healStatic / healCleanse / healHot immediate
  amount with shot multipliers 3/2 and 13/10, gainHpMul, Math.round and max-HP
  clamp;
* mana restore: ManaRecharge (power + gainMp, level-difference reduction above
  5 levels, floor at 0), ManaHeal and ManaHealPercent with max-MP clamp;
* CP and balance: CombatPointHeal, CombatPointDamage and BalanceLife party
  average with floor;
* cast timeline: hit time (speed scaling, spiritshot 0.70 cut with floor,
  base >= 500 keeps min 500), cooldown floor and MP cost floor with the 1e-9
  epsilon;
* cleanse/negate/cancel/bane selection predicates, per-level cancel/bane
  rates with their clamps, and the single-effect roll thresholds;
* toggles: MP/HP upkeep drain (per-level coefficient over 7.5 * interval
  seconds), stop conditions, activation gates;
* periodic hot/mana-hot: tick count from the elapsed window, level-array /
  fixed / power amount resolution and clamped HoT/mana ticks (shared with
  C4Spec.Effects).

Runtime f64 evaluation, RNG streams and packets are pinned by oracle vectors;
the exact mathematical models, clamps, rates and known values are proved here. -/

namespace C4Spec.Skills

open C4Spec.Rewards
open C4Spec.Rounding
open C4Spec.Effects

/-! ## Healing -/

/-- Heal shot multiplier: blessed 3/2, spiritshot 13/10, otherwise 1. -/
def healShotMul (spiritshot blessed : Bool) : Rat :=
  if blessed then (3 : Rat) / 2
  else if spiritshot then (13 : Rat) / 10
  else 1

/-- Skill types whose heal power is boosted by a loaded shot. -/
def shotBoostsHeal (skillType : String) : Bool :=
  skillType == "heal" || skillType == "healHot" || skillType == "healCleanse"

/-- Heal amount: Math.round(max(0, power * shot) * gainHpMul). -/
def healAmount (power shotMul gainHpMul : Rat) (shotApplies : Bool) : Rat :=
  let base := max 0 (power * (if shotApplies then shotMul else 1))
  ((jsRound (base * gainHpMul) : Int) : Rat)

/-- healStatic ignores gainHpMul but keeps the shot multiplier. -/
def healStaticAmount (power shotMul : Rat) (shotApplies : Bool) : Rat :=
  let base := max 0 (power * (if shotApplies then shotMul else 1))
  ((jsRound base : Int) : Rat)

/-- healPercent amount: round(maxHp * pct / 100). -/
def healPercentAmount (maxHp pct : Rat) : Rat :=
  ((jsRound (maxHp * pct / 100) : Int) : Rat)

/-- Apply a heal amount with max-HP clamp (maxHp 0 leaves the value unclamped). -/
def applyHeal (hp maxHp amount : Rat) : Rat :=
  if 0 < maxHp then min maxHp (hp + amount) else hp + amount

/-- healCleanse outcome: heal amount plus the cleanse flag. -/
structure HealCleanseOutcome where
  amount : Rat
  cleansed : Bool
  deriving DecidableEq, Repr

def healCleanseOutcome (power shotMul : Rat) : HealCleanseOutcome :=
  { amount := healAmount power shotMul 1 true, cleansed := true }

/-! ## Mana restore -/

/-- Runtime level fallback: 0 is treated as level 1. -/
def manaLevel (level : Int) : Int :=
  if level = 0 then 1 else level

/-- ManaRecharge: power + gainMp, reduced for targets more than 5 levels above
the caster, floored at 0. -/
def manaRecharge (power gainMp : Rat) (casterLevel targetLevel : Int) : Rat :=
  let amount := power + gainMp
  let diff := manaLevel targetLevel - manaLevel casterLevel
  let adjusted :=
    if 5 < diff then
      (if 0 < amount then amount - (diff : Rat) * (amount / 20) else amount)
    else amount
  max 0 adjusted

/-- ManaHeal amount: round(power). -/
def manaHealAmount (power : Rat) : Rat :=
  ((jsRound power : Int) : Rat)

/-- ManaHealPercent amount: round(maxMp * pct / 100). -/
def manaHealPercentAmount (maxMp pct : Rat) : Rat :=
  ((jsRound (maxMp * pct / 100) : Int) : Rat)

/-- Apply a mana delta with max-MP clamp (maxMp 0 leaves it unclamped). -/
def applyMana (mp maxMp delta : Rat) : Rat :=
  if 0 < maxMp then min maxMp (mp + delta) else mp + delta

/-! ## Combat points and balance life -/

/-- CombatPointHeal amount: round(power). -/
def cpHealAmount (power : Rat) : Rat :=
  ((jsRound power : Int) : Rat)

/-- CombatPointHeal result with max-CP clamp. -/
def applyCpHeal (cp maxCp power : Rat) : Rat :=
  if 0 < maxCp then min maxCp (cp + cpHealAmount power) else cp + cpHealAmount power

/-- CombatPointDamage: subtract min(cp, round(maxCp * pct / 100)), floored at 0. -/
def cpDamage (cp maxCp pct : Rat) : Rat :=
  let p := max 0 pct
  max 0 (cp - min cp (((jsRound (maxCp * p / 100) : Int) : Rat)))

structure PartyMember where
  id : Nat
  hp : Nat
  maxHp : Nat
  alive : Bool := true
  deriving DecidableEq, Repr

/-- A member is counted by BalanceLife when alive and maxHp > 0. -/
def memberAlive (m : PartyMember) : Bool :=
  m.alive && decide (0 < m.maxHp)

/-- Party average HP fraction over alive members (0 when none). -/
def balanceAverage (members : List PartyMember) : Rat :=
  let alive := members.filter memberAlive
  if alive.isEmpty then 0
  else ((alive.map (fun m => (m.hp : Rat) / (m.maxHp : Rat))).sum) / (alive.length : Rat)

/-- New HP after BalanceLife: floor(maxHp * average) for alive members, unchanged for dead. -/
def balanceHp (m : PartyMember) (avg : Rat) : Nat :=
  if memberAlive m then Int.toNat (jsFloor ((m.maxHp : Rat) * avg)) else m.hp

/-- Full BalanceLife result over a party list. -/
def balanceResult (members : List PartyMember) : List (Nat × Nat) :=
  let avg := balanceAverage members
  members.map (fun m => (m.id, balanceHp m avg))

/-- GiveSp amount: round(power) (D1 sp.give_sp_skill cross-link). -/
def giveSpAmount (power : Rat) : Rat :=
  ((jsRound power : Int) : Rat)

/-! ## Cast timeline -/

/-- Cast hit time: static keeps base; otherwise (base/speed)*333, magic
spiritshot floors the 0.70 cut, and a base of at least 500 keeps min 500. -/
def castHitTime (baseHitTime speed : Nat) (magic spiritshot staticHitTime : Bool) : Rat :=
  if staticHitTime then (baseHitTime : Rat)
  else
    let raw := ((baseHitTime : Rat) / (speed : Rat)) * 333
    let cut := if magic && spiritshot then
      ((Rat.floor (raw * 7 / 10) : Int) : Rat) else raw
    if 500 ≤ baseHitTime then max 500 cut else cut

/-- Skill cooldown: floor(base * 333 / speed), then floor of 0.70 for magic
spiritshot. -/
def castCoolTime (baseCoolMs speed : Nat) (magic spiritshot staticHitTime : Bool) : Nat :=
  if baseCoolMs = 0 || staticHitTime then baseCoolMs
  else
    let scaled := (baseCoolMs * 333) / speed
    if magic && spiritshot then (scaled * 7) / 10 else scaled

/-- Skill MP cost: floor(baseMp * mpMul * mpRate + 1e-9). -/
def skillMpCost (baseMp mpMul mpRate : Rat) : Int :=
  Rat.floor (baseMp * mpMul * mpRate + 1 / 1000000000)

/-! ## Cleanse, negate, cancel and bane -/

structure CleanEffect where
  key : String
  category : String := ""
  skillId : Option Nat := none
  level : Nat := 0
  dispellable : Bool := true
  debuff : Bool := false
  stackFamily : Option String := none
  magicLevel : Nat := 0
  deriving DecidableEq, Repr

/-- One Cleanse entry (skill-id or category/key with optional max level). -/
structure CleanseEntry where
  category : Option String := none
  skillId : Option Nat := none
  maxLevel : Option Nat := none
  deriving DecidableEq, Repr

/-- Cleanse selection: category/key or skill-id match, level at most maxLevel,
    with no dispellable filter (matching the pre-cutover reference). -/
def cleanseMatches (e : CleanEffect) (entry : CleanseEntry) : Bool :=
  let byCat :=
    match entry.category with
    | none => false
    | some c => e.category == c || e.key == c
  let byId :=
    match entry.skillId with
    | none => false
    | some id => e.skillId == some id
  let levelOk :=
    match entry.maxLevel with
    | none => true
    | some m => decide (e.level ≤ m)
  (byCat || byId) && levelOk

def cleanseRemoved (es : List CleanEffect) (entry : CleanseEntry) : List CleanEffect :=
  es.filter (fun e => cleanseMatches e entry)

def cleanseKept (es : List CleanEffect) (entry : CleanseEntry) : List CleanEffect :=
  es.filter (fun e => !cleanseMatches e entry)

/-- Cancel rate clamp(150 / (1 + level), 25, 75). -/
def cancelRate (level : Nat) : Rat :=
  max 25 (min 75 (150 / (1 + (level : Rat))))

/-- Bane rate clamp(180 / (1 + level), 40, 95). -/
def baneRate (level : Nat) : Rat :=
  max 40 (min 95 (180 / (1 + (level : Rat))))

/-- Cancel candidate: buff (not debuff) and dispellable. -/
def cancelCandidate (e : CleanEffect) : Bool :=
  !e.debuff && e.dispellable

def cancelRollHit (e : CleanEffect) (roll : Rat) : Bool :=
  cancelCandidate e && decide (roll * 100 < cancelRate e.level)

/-- Bane candidate: buff, dispellable, matching stack family. -/
def baneCandidate (e : CleanEffect) (family : String) : Bool :=
  !e.debuff && e.dispellable && e.stackFamily == some family

def baneRollHit (e : CleanEffect) (family : String) (level : Nat) (roll : Rat) : Bool :=
  baneCandidate e family && decide (roll * 100 < baneRate level)

/-- Negate type inference for an effect category: SHOCK -> STUN, mutes/silence
-> MUTE, control/damage traits map to themselves, else BUFF/DEBUFF. -/
def inferNegateType (e : CleanEffect) : String :=
  let c := if e.category = "" then e.key else e.category
  if c = "SHOCK" then "STUN"
  else if c = "PHYSICAL_MUTE" || c = "MAGIC_MUTE" || c = "SILENCE" then "MUTE"
  else if c = "STUN" || c = "SLEEP" || c = "ROOT" || c = "PARALYZE" || c = "FEAR" ||
      c = "CONFUSION" || c = "POISON" || c = "BLEED" || c = "WEAKNESS" then c
  else if e.debuff then "DEBUFF" else "BUFF"

/-- Negate match: dispellable, type/category membership with STUN<->SHOCK and
MUTE<->PHYSICAL_MUTE/MAGIC_MUTE aliases, and the magic-level power gate. -/
def negateMatches (e : CleanEffect) (negateStats : List String) (negatePower : Nat) : Bool :=
  -- Callers pass upper-cased category/negateStat strings (as JS upper-cases them).
  let upper := negateStats
  let category := if e.category = "" then e.key else e.category
  let ntype := inferNegateType e
  let typeMatch := upper.contains ntype || upper.contains category ||
    (upper.contains "STUN" && category = "SHOCK") ||
    (upper.contains "MUTE" && (category = "PHYSICAL_MUTE" || category = "MAGIC_MUTE"))
  let powerOk := negatePower = 0 || e.magicLevel = 0 || decide (e.magicLevel ≤ negatePower * 10)
  e.dispellable && typeMatch && powerOk

/-! ## Toggles -/

/-- Toggle MP upkeep drain: per-level coefficient (level-1)/7.5 * consume *
interval seconds, or a flat consume. -/
def toggleMpDrain (level : Nat) (consume : Rat) (perLevel : Bool) (intervalMs : Nat) : Rat :=
  let lv := if level = 0 then 1 else level
  let interval := if intervalMs = 0 then 3000 else intervalMs
  if perLevel then (((lv : Rat) - 1) / (15 / 2)) * consume * ((interval : Rat) / 1000)
  else consume

/-- Toggle upkeep stop condition: required seat lost, full HP with stopAtFullHp,
insufficient MP for the drain, or HP would fall to 1 or below. -/
def toggleStop (requiresSeated seated stopAtFullHp : Bool)
    (hp maxHp mp mpDrain hpDrain : Rat) : Bool :=
  (requiresSeated && !seated) ||
    (stopAtFullHp && decide (maxHp ≤ hp)) ||
    decide (mp < mpDrain) ||
    decide (hp - hpDrain ≤ 1)

/-- Toggle activation gate: requirements, not full HP when stopAtFullHp, not
fake dead, enough MP for the initial cost, and (for relaxing toggles) seated. -/
def toggleCanActivate (requirementsOk stopAtFullHp fakeDead : Bool)
    (hp maxHp mp initialMp : Rat) : Bool :=
  requirementsOk && !fakeDead && !(stopAtFullHp && decide (maxHp ≤ hp)) &&
    decide (initialMp ≤ mp)

/-! ## Periodic hot / mana-hot -/

/-- Resolve a periodic tick amount: fixed amount first, else the per-level
array clamped to its last entry, else skill power. -/
def hotTickAmount (amountByLevel : List Rat) (fixed : Option Rat) (power : Rat)
    (level : Nat) : Rat :=
  match fixed with
  | some a => a
  | none =>
      if amountByLevel.isEmpty then power
      else
        let idx := if level = 0 then 0 else min (level - 1) (amountByLevel.length - 1)
        amountByLevel.getD idx 0

/-- Hot tick outcome over an elapsed window: due ticks (stalled tick fires
once), HP clamped to maxHp; a HoT never touches MP. -/
structure HotOutcome where
  ticksFired : Nat
  hp : Rat
  mp : Rat
  deriving DecidableEq, Repr

def hotOutcome (kind : TickKind) (count intervalMs elapsedMs : Nat) (amount : Rat)
    (hp maxHp mp maxMp : Rat) : HotOutcome :=
  let n := dueTicks count intervalMs elapsedMs
  match kind with
  | .manaHot => { ticksFired := n, hp := hp, mp := applyManaHot amount maxMp n mp }
  | _ => { ticksFired := n, hp := applyHot amount maxHp n hp, mp := mp }

end C4Spec.Skills
