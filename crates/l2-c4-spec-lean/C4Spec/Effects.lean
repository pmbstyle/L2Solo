import C4Spec.Rewards
import C4Spec.Rounding

/-! # Chronicle 4 effect state specification: impairment gates, stack displacement,
buff slots, periodic ticks and expiry persistence

Clean-room exact model of the D3b effect rules from the pre-cutover
`EffectStore.js`, `EffectRestrictions.js`, `EffectTicker.js` and the hot
`l2-hot-combat-core` effect engine:

* impairment flags folded from active debuffs (control keys, boolean stats) and
  the action gates `canAttack` / `canMove` / `canCast` (physical/magic skill
  split per approved TON14/L2Solo#193) / `canUseBasicAction`, plus the C4
  abnormal-visual mask bits; `physicalMute` blocks physical skill casts only
  (not normal auto-attacks) and `slow` has no runtime impairment flag;
* `displacedBy`: the CancelLesserEffect stack rule (same stack family higher
  order blocks; equal-order debuff blocks; otherwise all same-family members
  are displaced; without a family only the first same-key entry competes by
  level, with levels normalized >= 1 before displacement) and
  `resolveStackOrder` (HP_REGEN_UP -> regHp, explicit order, family stat,
  level fallback) with HP_REGEN_UP skill ids {1044, 2139, 4326};
* the 20-buff / 10-reserved-debuff slot limits, the counted-buff classification
  (debuffs, item passives, toggles and hp_recover/life_force_orc families are
  excluded), sequence-ordered eviction and the circular-overwrite packet
  limit;
* periodic tick scheduling (stalled tick fires once, no catch-up), the DoT
  1-HP floor with the `kills` flag, and HoT/mana clamping;
* expiry pruning (`expiresAt <= now`), the legacy buffs-only persistence
  kernel and the final persist-all policy model (buffs, debuffs, toggles and
  periodic DoT/HoT/mana tick state with exact remaining expiry/phase and
  restore ordering).

Runtime concerns are stated explicitly in each rule's registry entry: JSON /
SQLite persistence, packet refresh ordering, periodic player DoT routing (CP
absorption, receivedHit, Fake Death) and the unported active-effect branches
remain tested-only or open under issues 293/331. Exact integers and rationals
are modelled here; no floating-point bit behaviour is claimed. -/

namespace C4Spec.Effects

/-! ## Impairment flags and action gates -/

/-- One active effect as seen by the impairment and abnormal-mask logic.
    debuff distinguishes active debuffs (the only source of impairment flags)
    from buffs, which still participate in the all-effects boolean-immobile
    movement gate and in abnormal masks. Numeric immobile stats are ignored by
    the reference movement gate. -/
structure Effect where
  key : String := ""
  category : String := ""
  boolStats : List (String × Bool) := []
  debuff : Bool := true
  deriving DecidableEq, Repr

/-- Control/impairment flags derived from active debuffs
(EffectStore.impairments / EffectImpairments); slow is a movement-speed effect
with no impairment flag and no gate. -/
structure Impairments where
  disabled : Bool := false
  afraid : Bool := false
  confused : Bool := false
  rooted : Bool := false
  silenced : Bool := false
  physicalMuted : Bool := false
  magicMuted : Bool := false
  deriving DecidableEq, Repr

def defaultImpairments : Impairments := {}

/-- First matching boolean stat value (missing stat is false). -/
def boolStat (e : Effect) (name : String) : Bool :=
  match e.boolStats.find? (fun p => p.1 == name) with
  | some p => p.2
  | none => false

/-- A key or category matches the named control trait. -/
def isControl (e : Effect) (name : String) : Bool :=
  e.key == name || e.category == name

/-- One active debuff folded into impairment flags. disabled is the reference
control set {stun,sleep,paralyze,fear}; the boolean stunned stat is not part of
the reference impairment flags, and numeric immobile is ignored. -/
def impairmentOf (e : Effect) : Impairments :=
  { disabled := (["stun", "sleep", "paralyze", "fear"] : List String).any (fun n => isControl e n)
    afraid := isControl e "fear"
    confused := isControl e "confusion"
    rooted := isControl e "root"
    silenced := isControl e "silence"
    physicalMuted := boolStat e "physicalMute"
    magicMuted := boolStat e "magicMute" }

/-- Componentwise OR of two impairment flag sets (order-independent merge). -/
def mergeImpairments (a b : Impairments) : Impairments :=
  { disabled := a.disabled || b.disabled
    afraid := a.afraid || b.afraid
    confused := a.confused || b.confused
    rooted := a.rooted || b.rooted
    silenced := a.silenced || b.silenced
    physicalMuted := a.physicalMuted || b.physicalMuted
    magicMuted := a.magicMuted || b.magicMuted }

/-- Fold one effect into an accumulated impairment set. -/
def absorb (a : Impairments) (e : Effect) : Impairments :=
  mergeImpairments a (impairmentOf e)

/-- Impairments of an ordered active-debuff list. -/
def impairmentsOf (es : List Effect) : Impairments :=
  es.foldl absorb defaultImpairments

/-- Active debuffs used by EffectStore.impairments; buffs are excluded. -/
def activeDebuffs (es : List Effect) : List Effect :=
  es.filter (fun e => e.debuff)

/-- Any active effect (buff or debuff) with a boolean immobile stat. -/
def activeImmobile (es : List Effect) : Bool :=
  es.any (fun e => boolStat e "immobile")

/-- Attack permission (EffectRestrictions.canAttack after TON14/L2Solo#193):
fake-death and control block normal auto-attacks; physicalMute, magicMute,
silence and root do not. -/
def canAttack (fakeDeath : Bool) (i : Impairments) : Bool :=
  !fakeDeath && !i.disabled

/-- Movement permission (EffectRestrictions.canMove): fake-death, any active
effect with boolean immobile, control and root block. Numeric immobile does not
block in the reference. -/
def canMove (fakeDeath : Bool) (es : List Effect) (i : Impairments) : Bool :=
  !fakeDeath && !(activeImmobile es) && !(i.disabled || i.rooted)

/-- Skill cast permission (EffectRestrictions.canCast + TON14/L2Solo#193
physical/magic split): fake-death, control and silence block every skill;
physicalMute blocks physical skill casts only and magicMute blocks magic skill
casts only. -/
def canCast (fakeDeath : Bool) (magicSkill : Bool) (i : Impairments) : Bool :=
  !fakeDeath && !(i.disabled || i.silenced || (if magicSkill then i.magicMuted else i.physicalMuted))

/-- Basic social/pickup action permission (EffectRestrictions.canUseBasicAction). -/
def canBasic (fakeDeath : Bool) (i : Impairments) : Bool :=
  !fakeDeath && !i.disabled

/-- The shared gate matrix over all active effects and the active-debuff
impairments. -/
structure Gates where
  canAttack : Bool := false
  canMove : Bool := false
  canCastPhysical : Bool := false
  canCastMagic : Bool := false
  canBasic : Bool := false
  deriving DecidableEq, Repr

def gatesOf (fakeDeath : Bool) (es : List Effect) : Gates :=
  let i := impairmentsOf (activeDebuffs es)
  { canAttack := canAttack fakeDeath i
    canMove := canMove fakeDeath es i
    canCastPhysical := canCast fakeDeath false i
    canCastMagic := canCast fakeDeath true i
    canBasic := canBasic fakeDeath i }

/-! ## Abnormal visual masks -/

def maskBleed : Nat := 1
def maskPoison : Nat := 2
def maskStun : Nat := 64
def maskSleep : Nat := 128
def maskSilence : Nat := 256
def maskRoot : Nat := 512
def maskParalyze : Nat := 1024
def maskPetrification : Nat := 2048

/-- `EffectStore.ABNORMAL_MASKS` lookup by key or category. -/
def abnormalMaskFor (key : String) : Nat :=
  match key with
  | "bleed" => maskBleed
  | "poison" => maskPoison
  | "stun" => maskStun
  | "sleep" => maskSleep
  | "silence" => maskSilence
  | "root" => maskRoot
  | "paralyze" => maskParalyze
  | "petrification" => maskPetrification
  | _ => 0

/-- OR of the visual mask bits of all active debuffs (key and category). -/
def abnormalMask (es : List Effect) : Nat :=
  es.foldr (fun e acc => abnormalMaskFor e.key ||| abnormalMaskFor e.category ||| acc) 0

/-! ## Stack displacement and stack-order resolution -/

/-- Stack metadata of one effect for the CancelLesserEffect rule.
    order is the raw explicit stack order; absent family order falls back to the
    normalized level (level 0 -> 1). Stored and incoming effects are normalized
    to level >= 1 (EffectStore.normalize / build_effect_from_semantic
    `level.max(1)`); raw level-0 vectors are synthetic and compare as level 0 in
    the no-family branch. -/
structure StackEffect where
  key : String
  family : Option String := none
  order : Option Int := none
  debuff : Bool := false
  level : Int := 0
  deriving DecidableEq, Repr

/-- Runtime level fallback: `Number(level || 1)` treats level 0 as 1. -/
def fallbackLevel (level : Int) : Int :=
  if level = 0 then 1 else level

/-- Stack order used by family comparison: explicit order if present, otherwise
normalized level fallback (level || 1, matching resolveStackOrder). -/
def resolvedOrder (e : StackEffect) : Int :=
  match e.order with
  | some o => o
  | none => fallbackLevel e.level

/-- displacedBy family branch: same-family higher order blocks; equal-order
debuff blocks; otherwise all same-family members are displaced. -/
def displacedByFamily (existing : List StackEffect) (next : StackEffect) (fam : String) :
    Option (List StackEffect) :=
  if (existing.filter (fun e => decide (e.family = some fam))).any
      (fun e => decide (resolvedOrder e > resolvedOrder next)) then none
  else if next.debuff && (existing.filter (fun e => decide (e.family = some fam))).any
      (fun e => e.debuff && decide (resolvedOrder e = resolvedOrder next)) then none
  else some (existing.filter (fun e => decide (e.family = some fam)))

/-- displacedBy no-family branch: only the first same-key entry competes
(reference EffectStore.displacedBy `list.find(e => e.key === next.key)` and
l2-hot-combat-core check_effect_displacement). A debuff is blocked when the
existing entry level >= incoming level; a buff is blocked when the existing
entry level > incoming level; otherwise only the first same-key entry is
replaced. Raw levels are compared directly: real stored/incoming effects are
normalized to level >= 1 before displacement, so the level-0 equal-debuff case
is synthetic and blocks. -/
def displacedByNoFamily (existing : List StackEffect) (next : StackEffect) :
    Option (List StackEffect) :=
  match existing.filter (fun e => decide (e.key = next.key)) with
  | [] => some []
  | first :: _ =>
      if next.debuff && decide (first.level ≥ next.level) then none
      else if !next.debuff && decide (first.level > next.level) then none
      else some [first]

def displacedBy (existing : List StackEffect) (next : StackEffect) : Option (List StackEffect) :=
  match next.family with
  | some fam => displacedByFamily existing next fam
  | none => displacedByNoFamily existing next

/-- Observable outcome of one stack application. -/
structure StackOutcome where
  blocked : Bool
  removedKeys : List String
  keptKeys : List String
  deriving DecidableEq, Repr

/-- Remove the first occurrence of `target` from a list (occurrence-based so
duplicate keys keep the surviving entries). -/
def removeOne (target : StackEffect) : List StackEffect → List StackEffect
  | [] => []
  | x :: xs => if x = target then xs else x :: removeOne target xs

/-- Remove each displaced entry once (multiset difference by full StackEffect). -/
def removeEach (targets : List StackEffect) (existing : List StackEffect) : List StackEffect :=
  targets.foldl (fun acc t => removeOne t acc) existing

def stackOutcome (existing : List StackEffect) (next : StackEffect) : StackOutcome :=
  match displacedBy existing next with
  | none =>
      { blocked := true, removedKeys := [], keptKeys := existing.map (fun e => e.key) }
  | some removed =>
      { blocked := false
        removedKeys := removed.map (fun e => e.key)
        keptKeys := (removeEach removed existing).map (fun e => e.key) }

/-- Last value of a named statistic in the stat list (first match for the
clean-room model; runtime stats are unique keys). -/
def findStat (stats : List (String × Int)) (name : String) : Int :=
  match stats.find? (fun p => p.1 == name) with
  | some p => p.2
  | none => 0

/-- `resolveStackOrder`: HP_REGEN_UP uses `regHp`; otherwise explicit order,
then the family stat, then the level fallback (level || 1). -/
def stackOrderFor (family : Option String) (explicit : Option Int)
    (stats : List (String × Int)) (level : Int) : Int :=
  match family with
  | some "HP_REGEN_UP" => findStat stats "regHp"
  | _ =>
      match explicit with
      | some o => o
      | none =>
          match family with
          | some "SpeedUp" => findStat stats "runSpdAdd"
          | some "pAtk" => findStat stats "pAtkMul"
          | some "pDef" => findStat stats "pDefMul"
          | some "pAtkSpeedUp" => findStat stats "pAtkSpdMul"
          | some "mAtkSpeedUp" => findStat stats "castSpdMul"
          | some "mAtk" => findStat stats "mAtkMul"
          | _ => fallbackLevel level

/-- Skills whose effects share the `HP_REGEN_UP` stack family. -/
def hpRegenUpIds : List Nat := [1044, 2139, 4326]

/-- Assigned stack family: HP_REGEN_UP ids override the effect's own family. -/
def familyForSkill (skillId : Nat) (explicit : Option String) : Option String :=
  if hpRegenUpIds.contains skillId then some "HP_REGEN_UP" else explicit

/-! ## Buff/debuff slots and packet limits -/

def buffLimit : Nat := 20
def debuffReservedSlots : Nat := 10
def selfPacketLimit : Nat := 30
def partyPacketLimit : Nat := 20

/-- One stored effect as seen by slot accounting and packet limits. -/
structure SlotEffect where
  key : String
  debuff : Bool := false
  itemPassive : Bool := false
  toggle : Bool := false
  family : Option String := none
  sequence : Nat := 0
  id : Nat := 0
  deriving DecidableEq, Repr

/-- `includedInBuffCount`: counted buffs exclude debuffs, item passives,
toggles and the hp_recover / life_force_orc families. -/
def includedInBuffCount (e : SlotEffect) : Bool :=
  !e.debuff && !e.itemPassive && !e.toggle &&
    e.family != some "hp_recover" && e.family != some "life_force_orc"

/-- `orderedEffects`: common buffs, then special toggles / 4361-4366 buffs,
then debuffs; each group sorted ascending by sequence. -/
def insertBySeq (x : SlotEffect) : List SlotEffect → List SlotEffect
  | [] => [x]
  | y :: ys => if x.sequence ≤ y.sequence then x :: y :: ys else y :: insertBySeq x ys

def sortBySeq : List SlotEffect → List SlotEffect
  | [] => []
  | x :: xs => insertBySeq x (sortBySeq xs)

def isSpecialBuff (e : SlotEffect) : Bool :=
  !e.debuff && (e.toggle || (e.id > 4360 && e.id < 4367))

def isCommonBuff (e : SlotEffect) : Bool :=
  !e.debuff && !e.toggle && !(e.id > 4360 && e.id < 4367)

def orderedEffects (effects : List SlotEffect) : List SlotEffect :=
  sortBySeq (effects.filter isCommonBuff) ++
    sortBySeq (effects.filter isSpecialBuff) ++
    sortBySeq (effects.filter (fun e => e.debuff))

/-- Allowed counted buffs for a debuff count: 20, minus one per debuff
reserved beyond the 10 reserved debuff slots, floored at 0. -/
def allowedBuffs (debuffCount : Nat) : Nat :=
  buffLimit - (debuffCount - debuffReservedSlots)

def debuffCountOf (effects : List SlotEffect) : Nat :=
  (effects.filter (fun e => e.debuff)).length

def countedBuffs (effects : List SlotEffect) : List SlotEffect :=
  (orderedEffects effects).filter includedInBuffCount

/-- Oldest counted buffs evicted to satisfy the slot cap. -/
def evicted (effects : List SlotEffect) : List SlotEffect :=
  let counted := countedBuffs effects
  counted.take (counted.length - allowedBuffs (debuffCountOf effects))

def remainingCount (effects : List SlotEffect) : Nat :=
  effects.length - (evicted effects).length

/-- `limitPacketEffects`: circular overwrite visible list of at most
`capacity` entries. -/
def limitPacketEffects {α : Type} (effects : List α) (capacity : Nat) : List α :=
  if capacity = 0 then []
  else if effects.length ≤ capacity then effects
  else
    let visible := effects.take capacity
    let tail := effects.drop capacity
    (List.range tail.length).foldl
      (fun vis i => match tail[i]? with
        | some x => vis.set (i % capacity) x
        | none => vis)
      visible

/-! ## Periodic ticks -/

/-- Interval normalization: a zero/absent interval falls back to 1000 ms. -/
def tickInterval (intervalMs : Nat) : Nat :=
  if intervalMs = 0 then 1000 else intervalMs

/-- Due ticks after `elapsedMs`: at most `count`, at most
`floor(elapsedMs / interval)`; a stalled timer never bursts past `count`. -/
def dueTicks (count intervalMs elapsedMs : Nat) : Nat :=
  min count (elapsedMs / tickInterval intervalMs)

/-- `HitRules.dotTickDamage`: damage taken by a DoT tick on current HP.
Without the `kills` flag the target keeps at least 1 HP. -/
def dotTickTaken (hp damage : Rat) (kills : Bool) : Rat :=
  if kills then max 0 damage
  else max 0 (min (max 0 damage) (hp - 1))

/-- HP after one DoT tick. -/
def dotHpAfter (hp damage : Rat) (kills : Bool) : Rat :=
  hp - dotTickTaken hp damage kills

/-- One HoT tick, clamped to max HP. -/
def hotHpAfter (hp maxHp amount : Rat) : Rat :=
  min maxHp (hp + amount)

/-- One mana-hot tick, clamped to max MP. -/
def manaHotMpAfter (mp maxMp amount : Rat) : Rat :=
  min maxMp (mp + amount)

/-- One mana-dot tick, floored at 0 MP. -/
def manaDotMpAfter (mp amount : Rat) : Rat :=
  max 0 (mp - amount)

/-- Iterated DoT ticks. -/
def applyDot (damage : Rat) (kills : Bool) : Nat → Rat → Rat
  | 0, hp => hp
  | n + 1, hp => applyDot damage kills n (dotHpAfter hp damage kills)

/-- Iterated HoT ticks. -/
def applyHot (amount maxHp : Rat) : Nat → Rat → Rat
  | 0, hp => hp
  | n + 1, hp => applyHot amount maxHp n (hotHpAfter hp maxHp amount)

/-- Iterated mana-hot ticks. -/
def applyManaHot (amount maxMp : Rat) : Nat → Rat → Rat
  | 0, mp => mp
  | n + 1, mp => applyManaHot amount maxMp n (manaHotMpAfter mp maxMp amount)

/-- Iterated mana-dot ticks. -/
def applyManaDot (amount : Rat) : Nat → Rat → Rat
  | 0, mp => mp
  | n + 1, mp => applyManaDot amount n (manaDotMpAfter mp amount)

/-- Tick amount resolution: fixed amount first, else the per-level array
(clamped to its last index as in `damageByLevel`), else skill power. -/
def resolveTickAmount (amountByLevel : List Rat) (fixed : Option Rat)
    (power : Rat) (level : Nat) : Rat :=
  match fixed with
  | some a => a
  | none =>
      if amountByLevel.isEmpty then power
      else amountByLevel.getD (if level = 0 then 0 else level - 1) (amountByLevel.getD (amountByLevel.length - 1) 0)

/-- Periodic effect tick kind. -/
inductive TickKind where
  | dot
  | hot
  | manaDot
  | manaHot
  deriving DecidableEq, Repr

/-- Observable outcome of a periodic schedule over an elapsed window. -/
structure TickOutcome where
  ticksFired : Nat
  hp : Rat
  mp : Rat
  deriving DecidableEq, Repr

/-- One schedule run: apply the due ticks to HP/MP (only the kind's vitals move). -/
def tickOutcome (kind : TickKind) (count intervalMs elapsedMs : Nat) (amount : Rat)
    (hp maxHp mp maxMp : Rat) (kills : Bool) : TickOutcome :=
  let n := dueTicks count intervalMs elapsedMs
  match kind with
  | .hot => { ticksFired := n, hp := applyHot amount maxHp n hp, mp := mp }
  | .manaHot => { ticksFired := n, hp := hp, mp := applyManaHot amount maxMp n mp }
  | .manaDot => { ticksFired := n, hp := hp, mp := applyManaDot amount n mp }
  | .dot => { ticksFired := n, hp := applyDot amount kills n hp, mp := mp }

/-! ## Expiry and logout persistence -/

/-- One stored effect as seen by expiry pruning and the persistence schema. -/
structure PersistEffect where
  key : String
  id : Nat := 0
  level : Nat := 1
  type_ : String := "buff"
  name : String := ""
  category : String := ""
  stackFamily : Option String := none
  stackOrder : Int := 0
  dispellable : Bool := true
  kind : String := "buff"
  toggle : Bool := false
  stats : List (String × Int) := []
  conditionalStats : List String := []
  expiresAt : Option Int := none
  sequence : Nat := 0
  deriving DecidableEq, Repr

/-- Wall-clock activity: `expiresAt <= now` is expired; toggles have no
expiry (modelled with `expiresAt = none`). -/
def activeAt (e : PersistEffect) (now : Int) : Bool :=
  match e.expiresAt with
  | none => true
  | some t => decide (now < t)

/-! Note: `PersistEffect`, `shouldPersist`, `persistEffects`, `restoreEffects`, `pruneEffects` and the theorems built on them are the **legacy buffs-only persistence kernel**; they are kept unchanged so earlier rule claims stay valid. The final L2Solo policy is persist-all active effects (buffs, debuffs, toggles and periodic DoT/HoT/mana tick state with exact remaining expiry/phase) across logout/relogin. Its clean final model and proofs are in the "Final persist-all policy model" section below; the runtime implementation remains a Goal v15 one-pass clean-core runtime handoff (#293). -/

/-- Logout persistence predicate: non-toggle buffs that are not expired. -/
def shouldPersist (e : PersistEffect) (now : Int) : Bool :=
  (e.kind == "buff") && !e.toggle && activeAt e now

/-- The serialized per-buff JSON schema (field order mirrors the runtime). -/
structure SerializedEffect where
  key : String
  id : Nat
  level : Nat
  type_ : String
  name : String
  category : String
  stackFamily : Option String
  stackOrder : Int
  dispellable : Bool
  toggle : Bool
  stats : List (String × Int)
  conditionalStats : List String
  expiresAt : Option Int
  sequence : Nat
  deriving DecidableEq, Repr

def serializeOne (e : PersistEffect) : SerializedEffect :=
  { key := e.key, id := e.id, level := e.level, type_ := e.type_, name := e.name
    category := e.category, stackFamily := e.stackFamily, stackOrder := e.stackOrder
    dispellable := e.dispellable, toggle := false, stats := e.stats
    conditionalStats := e.conditionalStats, expiresAt := e.expiresAt, sequence := e.sequence }

/-- Serialized effects persisted at logout time. -/
def persistEffects (es : List PersistEffect) (now : Int) : List SerializedEffect :=
  (es.filter (fun e => shouldPersist e now)).map serializeOne

/-- Activity of a serialized effect at wall-clock time `now`. -/
def serializedActiveAt (e : SerializedEffect) (now : Int) : Bool :=
  match e.expiresAt with
  | none => true
  | some t => decide (now < t)

/-- Restore filter: keep serialized effects with no expiry or a future expiry. -/
def restoreEffects (es : List SerializedEffect) (now : Int) : List SerializedEffect :=
  es.filter (fun e => serializedActiveAt e now)

/-- Expiry prune: remove effects whose expiry is due (`expiresAt <= now`). -/
def pruneEffects (es : List PersistEffect) (now : Int) : List PersistEffect :=
  es.filter (fun e => match e.expiresAt with | none => true | some t => decide (now < t))

/-! ## Final persist-all policy model (Goal v14)

The final `effect.expiry_persistence` policy persists **all** active effects
across logout/relogin: buffs, debuffs, toggles (active state and MP-drain
continuation) and periodic DoT/HoT/mana tick state, with exact remaining expiry
and period phase. Buffs, debuffs, toggles and periodic states share one
persistence predicate; only the expiry boundary (`expiresAt <= now`) excludes an
effect. This is the clean final model; the buffs-only kernel above is retained
unchanged. -/

/-- Persisted periodic tick block (`periodic` JSON object): kind, interval and
exact remaining expiry/phase fields. `phaseMs`, `nextTickAt` and
`remainingTicks` are nullable in the schema. -/
structure PeriodicState where
  periodicKind : String
  intervalMs : Nat
  remainingMs : Nat
  phaseMs : Option Nat := none
  nextTickAt : Option Nat := none
  remainingTicks : Option Nat := none
  deriving DecidableEq, Repr

/-- Persisted toggle MP-drain continuation (`toggleMpDrain` JSON object). -/
structure ToggleMpDrain where
  amount : Rat
  intervalMs : Nat
  nextTickAt : Option Nat := none
  remainingTicks : Option Nat := none
  deriving DecidableEq, Repr

/-- HP/posture condition of one persisted conditional stat block. -/
structure ConditionalCondition where
  actorHpPercentAtMost : Option Int := none
  moving : Option Bool := none
  seated : Option Bool := none
  walking : Option Bool := none
  deriving DecidableEq, Repr

/-- Gear requirements of one persisted conditional stat block. -/
structure ConditionalRequires where
  armorKind : Option String := none
  armorKinds : List String := []
  excludedArmorKinds : List String := []
  deriving DecidableEq, Repr

/-- One persisted conditional stat block (condition, gear requirements and
conditional stat payload). -/
structure ConditionalStat where
  condition : ConditionalCondition := {}
  requires : Option ConditionalRequires := none
  stats : List (String × Rat) := []
  deriving DecidableEq, Repr

/-- One active effect under the final persist-all policy. `type_` is the
persisted schema discriminator (`"buff"`, `"debuff"` or `"toggle"`), `kind`
the runtime effect kind, `toggle`/`toggleActive`/`toggleMpDrain` the toggle
state and `periodic` the periodic DoT/HoT/mana tick state. `expiresAt = none`
marks a toggle (no expiry). -/
structure PersistAllEffect where
  key : String
  id : Nat := 0
  level : Nat := 1
  type_ : String := "buff"
  kind : String := "buff"
  name : String := ""
  category : String := ""
  stackFamily : Option String := none
  stackOrder : Int := 0
  dispellable : Bool := true
  toggle : Bool := false
  toggleActive : Bool := false
  toggleMpDrain : Option ToggleMpDrain := none
  stats : List (String × Rat) := []
  conditionalStats : List ConditionalStat := []
  expiresAt : Option Int := none
  periodic : Option PeriodicState := none
  sequence : Nat := 0
  deriving DecidableEq, Repr

/-- Serialized row of the final persist-all schema (field order mirrors the
runtime JSON): `key`, `id`, `level`, `type`, `kind`, `name`, `category`,
`stackFamily`, `stackOrder`, `dispellable`, `toggle`, `toggleActive`,
`toggleMpDrain`, `stats`, `conditionalStats`, `expiresAt`, `periodic`,
`sequence`. -/
structure SerializedAllEffect where
  key : String
  id : Nat
  level : Nat
  type_ : String
  kind : String
  name : String
  category : String
  stackFamily : Option String
  stackOrder : Int
  dispellable : Bool
  toggle : Bool
  toggleActive : Bool
  toggleMpDrain : Option ToggleMpDrain
  stats : List (String × Rat)
  conditionalStats : List ConditionalStat
  expiresAt : Option Int
  periodic : Option PeriodicState
  sequence : Nat
  deriving DecidableEq, Repr

/-- Wall-clock activity under the final policy: `expiresAt <= now` is expired;
no expiry (`none`, toggles) is active at every time. -/
def activeAtAll (e : PersistAllEffect) (now : Int) : Bool :=
  match e.expiresAt with
  | none => true
  | some t => decide (now < t)

/-- Persist-all predicate: every non-expired active effect is persisted; buffs,
debuffs, toggles and periodic states share one rule. -/
def shouldPersistAll (e : PersistAllEffect) (now : Int) : Bool :=
  activeAtAll e now

/-- Expiry prune under the final policy (same active rule as `activeAtAll`). -/
def pruneAllEffects (es : List PersistAllEffect) (now : Int) : List PersistAllEffect :=
  es.filter (fun e => activeAtAll e now)

/-- Serialize one active effect under persist-all. Toggle-only fields are
normalized (`toggleActive = false`, `toggleMpDrain = none`) for non-toggles as
in the reference serializer; every other field is copied verbatim. -/
def serializeAllOne (e : PersistAllEffect) : SerializedAllEffect :=
  { key := e.key, id := e.id, level := e.level, type_ := e.type_, kind := e.kind,
    name := e.name, category := e.category, stackFamily := e.stackFamily,
    stackOrder := e.stackOrder, dispellable := e.dispellable, toggle := e.toggle,
    toggleActive := if e.toggle then e.toggleActive else false,
    toggleMpDrain := if e.toggle then e.toggleMpDrain else none,
    stats := e.stats, conditionalStats := e.conditionalStats,
    expiresAt := e.expiresAt, periodic := e.periodic, sequence := e.sequence }

/-- Deserialize one persisted row back into active effect state. -/
def deserializeAllOne (s : SerializedAllEffect) : PersistAllEffect :=
  { key := s.key, id := s.id, level := s.level, type_ := s.type_, kind := s.kind,
    name := s.name, category := s.category, stackFamily := s.stackFamily,
    stackOrder := s.stackOrder, dispellable := s.dispellable, toggle := s.toggle,
    toggleActive := s.toggleActive, toggleMpDrain := s.toggleMpDrain,
    stats := s.stats, conditionalStats := s.conditionalStats,
    expiresAt := s.expiresAt, periodic := s.periodic, sequence := s.sequence }

/-- Well-formed active effect: non-toggle entries do not carry toggle-only
payloads. -/
def WellFormedAll (e : PersistAllEffect) : Prop :=
  e.toggle = false → e.toggleActive = false ∧ e.toggleMpDrain = none

/-- Well-formed serialized row: non-toggle rows do not carry toggle-only
payloads. -/
def WellFormedSerializedAll (s : SerializedAllEffect) : Prop :=
  s.toggle = false → s.toggleActive = false ∧ s.toggleMpDrain = none

/-- Activity of a serialized row at wall-clock time `now` (same expiry boundary
as `activeAtAll`). -/
def serializedActiveAtAll (s : SerializedAllEffect) (now : Int) : Bool :=
  match s.expiresAt with
  | none => true
  | some t => decide (now < t)

/-- Persist all non-expired active effects at logout time (order-preserving map
over the active sublist; buffs, debuffs, toggles and periodic states are all
included). -/
def persistAllEffects (es : List PersistAllEffect) (now : Int) : List SerializedAllEffect :=
  (es.filter (fun e => shouldPersistAll e now)).map serializeAllOne

/-- Insertion by ascending sequence for the final schema (stable for equal
sequences). -/
def insertAllBySeq (x : SerializedAllEffect) : List SerializedAllEffect → List SerializedAllEffect
  | [] => [x]
  | y :: ys => if x.sequence ≤ y.sequence then x :: y :: ys else y :: insertAllBySeq x ys

def sortAllBySeq : List SerializedAllEffect → List SerializedAllEffect
  | [] => []
  | x :: xs => insertAllBySeq x (sortAllBySeq xs)

/-- Restore stack metadata of one serialized row (effect kind `"debuff"` or
serialized type `"debuff"` selects the debuff branch). -/
def SerializedAllEffect.toStackEffect (s : SerializedAllEffect) : StackEffect :=
  { key := s.key
    family := s.stackFamily
    order := some s.stackOrder
    debuff := decide (s.kind = "debuff") || decide (s.type_ = "debuff")
    level := Int.ofNat s.level }

/-- Remove the first serialized row whose stack metadata equals `target`. -/
def removeOneSerialized (target : StackEffect) :
    List SerializedAllEffect → List SerializedAllEffect
  | [] => []
  | x :: xs => if x.toStackEffect = target then xs else x :: removeOneSerialized target xs

/-- Remove each displaced stack target once (occurrence-based). -/
def removeEachSerialized (targets : List StackEffect) (xs : List SerializedAllEffect) :
    List SerializedAllEffect :=
  targets.foldl (fun acc t => removeOneSerialized t acc) xs

/-- Re-apply stack displacement for one restored row in ascending sequence
order: blocked rows keep the active set unchanged; applied rows remove the
displaced entries and append the row. -/
def applyRestoreAll (active : List SerializedAllEffect) (next : SerializedAllEffect) :
    List SerializedAllEffect :=
  match displacedBy (active.map SerializedAllEffect.toStackEffect) next.toStackEffect with
  | none => active
  | some removed => removeEachSerialized removed active ++ [next]

/-- Login restore phase order: parse -> filterExpired ->
reapplyStackDisplacement -> restorePeriodicPhase -> restoreBeforeUserInfo ->
refreshStatsAndPackets. -/
inductive RestorePhase where
  | parse
  | filterExpired
  | reapplyStackDisplacement
  | restorePeriodicPhase
  | restoreBeforeUserInfo
  | refreshStatsAndPackets
  deriving DecidableEq, Repr

def restorePhaseOrder : List RestorePhase :=
  [.parse, .filterExpired, .reapplyStackDisplacement, .restorePeriodicPhase,
   .restoreBeforeUserInfo, .refreshStatsAndPackets]

/-- Restore step 2: filter expired rows (`expiresAt <= now` excluded) and order
remaining rows by ascending sequence. -/
def restoreAllFiltered (es : List SerializedAllEffect) (now : Int) : List SerializedAllEffect :=
  sortAllBySeq (es.filter (fun s => serializedActiveAtAll s now))

/-- Restore with stack displacement re-applied in ascending sequence order
(period phase fields are carried on each row and preserved). -/
def restoreAllSerialized (es : List SerializedAllEffect) (now : Int) : List SerializedAllEffect :=
  sortAllBySeq ((restoreAllFiltered es now).foldl applyRestoreAll [])

/-- Restore active effect state from persisted rows: filter expired, re-apply
stack displacement in sequence order and deserialize all fields. -/
def restoreAllEffects (es : List SerializedAllEffect) (now : Int) : List PersistAllEffect :=
  (restoreAllSerialized es now).map deserializeAllOne

/-- Guarded login flow: restore completes before the computed UserInfo effect
set is built, and stats/packets refresh after restore. -/
structure LoginEffectFlow where
  restored : List PersistAllEffect := []
  userInfoEffects : List PersistAllEffect := []
  statsRefreshedAfterRestore : Bool := false
  deriving DecidableEq, Repr

def loginEffectFlow (es : List SerializedAllEffect) (now : Int) : LoginEffectFlow :=
  let restored := restoreAllEffects es now
  { restored := restored
    userInfoEffects := restored
    statsRefreshedAfterRestore := true }

end C4Spec.Effects
