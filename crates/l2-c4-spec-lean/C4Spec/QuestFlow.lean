import C4Spec.QuestRuntime
import C4Spec.Eligibility

/-! # Chronicle 4 D7 quest-flow and dispatch specification

Clean-room integer/boolean/rational model of the non-declarative quest-flow
rules that are not part of `C4Spec.QuestRuntime`:

* quest registry activation, disabled-reason closure and `handlesNpc`;
* the quest-family host adapter contract (required context fields and mapped
  host actions, with no silent drops);
* kill/party/attack/skill-see/summon-death hook dispatch gates, dispatch order
  and the `partyKillCredit` rewarded-set opt-in;
* the first-profession transfer eligibility and atomic commit/rollback;
* declarative deliver/gather/once-reward/reissue take-give semantics;
* declarative exchange and `convert_all` (bounded factor roll);
* the declarative definition structural validator;
* the five-chapter forest-watch chain gate, kill-array decoding and abandon reset.

Per-quest content and the runtime database/world wiring stay vector/data-pinned
and are tracked in `gapNotes`; this module specifies the deterministic rules. -/

namespace C4Spec.QuestFlow

open C4Spec.QuestRuntime C4Spec.Eligibility

/-! ## quest.registry_activation -/

/-- Quest families in registry order. -/
inductive Family
  | beginner | lowLevel | scripted | mid | secondProf | forest | recipe | thirdProf | clan
  deriving DecidableEq, Repr

/-- One registry entry: definition identity, family, disabled/reason flag,
registered handler and bound NPC ids. -/
structure QuestEntry where
  questId : Nat
  family : Family
  disabled : Bool
  registered : Bool
  npcs : List Nat
  deriving Repr, DecidableEq

def QuestEntry.active (q : QuestEntry) : Bool := !q.disabled

def QuestEntry.dispatchable (q : QuestEntry) : Bool := q.active && q.registered

/-- Active entries are the defined entries without a disabled reason. -/
def activeEntries (entries : List QuestEntry) : List QuestEntry :=
  entries.filter (fun q => q.active)

/-- A registry handles an NPC when some active, registered entry binds it. -/
def handlesNpc (entries : List QuestEntry) (npc : Nat) : Bool :=
  entries.any (fun q => q.dispatchable && decide (npc ∈ q.npcs))

/-- Only the beginner and low-level declarative families have native handlers. -/
def isDeclarativeFamily : Family → Bool
  | .beginner | .lowLevel => true
  | _ => false

/-- Native registration keeps only declarative handlers registered. -/
def nativeRegistry (entries : List QuestEntry) : List QuestEntry :=
  entries.map (fun q => { q with registered := isDeclarativeFamily q.family })

/-- Defined quest counts per family: beginner, lowLevel, scripted, mid,
secondProf, forest, recipe, thirdProf, clan. -/
def familyDefinedCounts : List Nat := [5, 36, 82, 17, 25, 5, 7, 1, 2]

/-- Active quest counts per family (scripted 82 - 16 disabled = 66). -/
def familyActiveCounts : List Nat := [5, 36, 66, 17, 25, 5, 7, 1, 2]

/-- Registry census identity: defined - disabled = active and
active - registered = unregistered. -/
def censusConsistent (defined disabled active registered unregistered : Nat) : Prop :=
  defined - disabled = active ∧ active - registered = unregistered

/-! ## quest.family_runtime_adapters -/

/-- Adapter contract for one non-declarative quest family. -/
structure AdapterSpec where
  family : String
  requiredFields : List String
  suppliedFields : List String
  actions : List String
  mappedActions : List String
  hostAdapterPresent : Bool
  deriving Repr, DecidableEq

/-- Every required context field is supplied by the host. -/
def contextComplete (a : AdapterSpec) : Bool :=
  a.requiredFields.all (fun f => decide (f ∈ a.suppliedFields))

/-- Every host action the family can emit has an explicit executor. -/
def actionComplete (a : AdapterSpec) : Bool :=
  a.actions.all (fun x => decide (x ∈ a.mappedActions))

/-- An adapter is total when context build and action execution are complete;
a non-total adapter must not run (no silent drops). -/
def adapterTotal (a : AdapterSpec) : Bool :=
  contextComplete a && actionComplete a

/-- Host effects emitted by non-declarative families. -/
def hostActions : List String :=
  [ "state", "variables", "items", "exp_sp", "adena", "radar", "spawn", "class_transfer" ]

/-- The six non-declarative families have no native host adapter today. -/
def nonDeclarativeAdapters : List AdapterSpec :=
  [ { family := "scripted", requiredFields := ["equipped_weapon_id", "formal_cond", "npc_is_spoil", "int_vars"],
      suppliedFields := [], actions := hostActions, mappedActions := [], hostAdapterPresent := false },
    { family := "midQuest", requiredFields := ["pk_count", "sin_eater_level", "active_quest_count", "active_npc_talk_id", "kill_npc_level", "owned_spawns", "quest_adena_rate"],
      suppliedFields := [], actions := hostActions, mappedActions := [], hostAdapterPresent := false },
    { family := "secondProf", requiredFields := ["actor_id", "coords", "mounted", "equipped_weapon_id", "active_npc", "target_npc", "has_living_personal_spawn", "has_active_summon", "pet_fields", "quest_adena_rate"],
      suppliedFields := [], actions := hostActions, mappedActions := [], hostAdapterPresent := false },
    { family := "forestWatch", requiredFields := ["kills", "prev_completed", "next_started_or_completed", "unequipped_counts"],
      suppliedFields := [], actions := hostActions, mappedActions := [], hostAdapterPresent := false },
    { family := "thirdProf", requiredFields := ["class", "cond", "kills", "target_class"],
      suppliedFields := [], actions := hostActions, mappedActions := [], hostAdapterPresent := false },
    { family := "recipeContract", requiredFields := ["kills", "reward_choice", "completed_once", "required_contract"],
      suppliedFields := [], actions := hostActions, mappedActions := [], hostAdapterPresent := false } ]

/-! ## quest.hook_dispatch -/

inductive HookKind
  | kill | partyKill | attack | skillSee | summonDeath
  deriving DecidableEq, Repr

/-- Dispatch order for one kill/attack/skill/summon event. -/
def dispatchOrder : List HookKind := [.kill, .partyKill, .attack, .skillSee, .summonDeath]

/-- Position of each hook in the dispatch order. -/
def hookOrder : HookKind → Nat
  | .kill => 0
  | .partyKill => 1
  | .attack => 2
  | .skillSee => 3
  | .summonDeath => 4

/-- Input facts for one hook dispatch (computed by the combat/party layers). -/
structure HookFacts where
  started : Bool
  killerLiving : Bool
  actorIsOwner : Bool
  spawnOwnerMatches : Bool
  partyEligible : Bool
  bot : Bool
  distance : Nat
  zDiff : Int
  resolvedDamageBeforeDeath : Bool
  foreignAttackerRedirected : Bool
  landedSpoil : Bool
  targetAlive : Bool
  sourceIsActor : Bool
  ownerActiveQuest : Bool
  deriving Repr, DecidableEq

/-- Kill gating: living actor, owning the quest/spawn, not a bot, and either
the kill is not a party-credit delivery or the member is within 2500 (2-D)
and |z| <= 400. -/
def killOk (f : HookFacts) : Bool :=
  decide (f.killerLiving = true ∧ f.actorIsOwner = true ∧ f.spawnOwnerMatches = true ∧
    f.bot = false ∧
    (f.partyEligible = false ∨ (f.distance ≤ 2500 ∧ f.zDiff.natAbs ≤ 400)))

/-- Attack hook: delivered with resolved damage before HP/death changes and a
foreign attacker redirected to the summon/quest owner. -/
def attackOk (f : HookFacts) : Bool :=
  decide (f.resolvedDamageBeforeDeath = true ∧ f.foreignAttackerRedirected = true)

/-- Skill-see hook: a landed Spoil/Spoil Festival target that is still alive,
from the actor's own skill. -/
def skillSeeOk (f : HookFacts) : Bool :=
  decide (f.landedSpoil = true ∧ f.targetAlive = true ∧ f.sourceIsActor = true)

/-- Summon-death hook: the owner has an active quest. -/
def summonDeathOk (f : HookFacts) : Bool :=
  decide (f.ownerActiveQuest = true)

/-- Dispatch gate for each hook kind: every hook requires a started quest. -/
def hookEligible : HookKind → HookFacts → Bool
  | .kill, f => f.started && killOk f
  | .partyKill, f => f.started && killOk f && f.partyEligible
  | .attack, f => f.started && attackOk f
  | .skillSee, f => f.started && skillSeeOk f
  | .summonDeath, f => f.started && summonDeathOk f

/-- Convenience constructor for a kill/party hook fact vector. -/
def killFacts (started killerLiving actorIsOwner spawnOwnerMatches partyEligible bot : Bool)
    (distance : Nat) (zDiff : Int) : HookFacts :=
  { started := started, killerLiving := killerLiving, actorIsOwner := actorIsOwner,
    spawnOwnerMatches := spawnOwnerMatches, partyEligible := partyEligible, bot := bot,
    distance := distance, zDiff := zDiff, resolvedDamageBeforeDeath := false,
    foreignAttackerRedirected := false, landedSpoil := false, targetAlive := false,
    sourceIsActor := false, ownerActiveQuest := false }

/-! ## quest.first_profession_transfer -/

/-- First-profession transfer input. -/
structure TransferInput where
  currentClassId : Nat
  targetClassId : Nat
  level : Nat
  targetInFirstProfessionMap : Bool
  persistenceOk : Bool
  deriving Repr, DecidableEq

/-- Observable transfer outcome. -/
structure TransferResult where
  transferred : Bool
  oldClassRestoredOnFailure : Bool
  questCompletionCommitted : Bool
  refreshAfterTransfer : Bool
  finalClassId : Nat
  deriving Repr, DecidableEq

/-- First-profession eligibility: level >= 20 and a valid first-profession
target class path. -/
def firstProfessionEligible (i : TransferInput) : Bool :=
  decide (20 ≤ i.level) && i.targetInFirstProfessionMap

/-- Atomic transfer: commit class change + quest completion + refresh together
only when eligible and persistence succeeds; a failed persistence restores the
old class and never commits the quest; ineligible requests do nothing. -/
def firstProfessionTransfer (i : TransferInput) : TransferResult :=
  let transferred := firstProfessionEligible i && i.persistenceOk
  { transferred := transferred,
    oldClassRestoredOnFailure := !i.persistenceOk,
    questCompletionCommitted := transferred,
    refreshAfterTransfer := transferred,
    finalClassId := if transferred then i.targetClassId else i.currentClassId }

/-! ## quest.declarative_deliver_gather -/

/-- Item held-count reader. -/
def getItem (held : Nat → Nat) (id : Nat) : Nat := held id

/-- Set one item count. -/
def setItem (held : Nat → Nat) (id : Nat) (v : Nat) : Nat → Nat :=
  fun x => if x = id then v else held x

/-- Add to one item count. -/
def addItem (held : Nat → Nat) (id : Nat) (inc : Nat) : Nat → Nat :=
  fun x => if x = id then held x + inc else held x

/-- Sequential take: each `(item, amount)` must be affordable in turn; the
first unaffordable take rejects the whole step. -/
def takeAll : (Nat → Nat) → List (Nat × Nat) → Option (Nat → Nat)
  | held, [] => some held
  | held, (id, amt) :: rest =>
      if held id < amt then none else takeAll (setItem held id (held id - amt)) rest

/-- Grant every `(item, amount)` in order. -/
def giveAll (held : Nat → Nat) : List (Nat × Nat) → Nat → Nat
  | [] => held
  | (id, amt) :: rest => giveAll (addItem held id amt) rest

/-- Deliver hand-in without finishing: takes must be affordable, then gives are
granted. -/
def deliverNonFinish (held : Nat → Nat) (takes gives : List (Nat × Nat)) :
    Option (Nat → Nat) :=
  (takeAll held takes).map (fun h => giveAll h gives)

/-- Finish status: repeatable quests return to `created`; otherwise completed. -/
def questStatusAfterFinish (repeatable : Bool) : QStatus :=
  if repeatable then .created else .completed

/-- Next condition: explicit advance target, else unchanged. -/
def nextCond (cond : Nat) (advanceCond : Option Nat) : Nat :=
  advanceCond.getD cond

/-- Finish result for a deliver/hand-in step. -/
structure FinishResult where
  held : Nat → Nat
  receipt : List String
  status : QStatus
  cond : Nat
  completions : Nat
  rewards : List (Nat × Nat)

/-- Finish a deliver step: apply `givesOnFinish` then `rewards`, grant a
once-reward only when its receipt key is absent, reset cond to 0, bump
completions and set the finish status. -/
def deliverFinish (held : Nat → Nat) (givesOnFinish rewards : List (Nat × Nat))
    (once : Option (String × Nat × Nat)) (receipt : List String)
    (repeatable : Bool) (completions : Nat) : FinishResult :=
  let baseHeld := giveAll (giveAll held givesOnFinish) rewards
  match once with
  | none =>
    { held := baseHeld, receipt := receipt, status := questStatusAfterFinish repeatable,
      cond := 0, completions := completions + 1, rewards := givesOnFinish ++ rewards }
  | some (key, item, amt) =>
    if key ∈ receipt then
      { held := baseHeld, receipt := receipt, status := questStatusAfterFinish repeatable,
        cond := 0, completions := completions + 1, rewards := givesOnFinish ++ rewards }
    else
      { held := giveAll baseHeld [(item, amt)], receipt := key :: receipt,
        status := questStatusAfterFinish repeatable, cond := 0,
        completions := completions + 1,
        rewards := givesOnFinish ++ rewards ++ [(item, amt)] }

/-- All give amounts are already held (the gather already-held guard). -/
def givesAlreadyHeld (held : Nat → Nat) (gives : List (Nat × Nat)) : Bool :=
  gives.all (fun p => decide (p.2 ≤ held p.1))

/-- All take amounts are currently held (reissue / exchange guard). -/
def takesAffordable (held : Nat → Nat) (takes : List (Nat × Nat)) : Bool :=
  takes.all (fun p => decide (p.2 ≤ held p.1))

/-- Gather/exchange-style result: ok flag, error code and resulting inventory. -/
structure ItemStepResult where
  ok : Bool
  code : Option String
  held : Nat → Nat

/-- Gather: reject when the give items are already held (double-grant guard),
reject when takes are unaffordable, otherwise take then give. -/
def gatherStep (held : Nat → Nat) (takes gives : List (Nat × Nat)) : ItemStepResult :=
  if givesAlreadyHeld held gives then
    { ok := false, code := some "already_held", held := held }
  else
    match takeAll held takes with
    | none => { ok := false, code := some "missing_take", held := held }
    | some h => { ok := true, code := none, held := giveAll h gives }

/-- Reissue: if the take items are already held nothing is reissued; otherwise
recovery items are granted. -/
def reissueStep (held : Nat → Nat) (takes recovery : List (Nat × Nat)) : ItemStepResult :=
  if takesAffordable held takes then
    { ok := false, code := some "already_has_takes", held := held }
  else
    { ok := true, code := none, held := giveAll held recovery }

/-! ## quest.declarative_exchange_convert -/

/-- Subtract an amount from one item count, saturating at zero. -/
def subItem (held : Nat → Nat) (id : Nat) (amt : Nat) : Nat → Nat :=
  fun x => if x = id then held x - amt else held x

/-- Apply a list of takes without re-checking affordability (used after the
exchange guard has checked the full take list against the starting inventory). -/
def applyTakesUnchecked (held : Nat → Nat) : List (Nat × Nat) → Nat → Nat
  | [] => held
  | (id, amt) :: rest => applyTakesUnchecked (subItem held id amt) rest

/-- Effective exchange takes (Rust `on_event` exchange branch): the explicit
`exchange.takes` when the definition has a takes field, otherwise the held
quantities of every `consume_all` id (only ids with a positive count). -/
def effectiveExchangeTakes (hasTakesField : Bool) (exTakes : List (Nat × Nat))
    (consumeAllIds : List Nat) (held : Nat → Nat) : List (Nat × Nat) :=
  if hasTakesField then exTakes
  else consumeAllIds.filterMap (fun id => if 0 < held id then some (id, held id) else none)

/-- Exchange result with error code. -/
structure ExchangeResult where
  ok : Bool
  code : Option String
  held : Nat → Nat
  cond : Nat

/-- Exchange step over the effective takes: Rust rejects an empty take list and
unaffordable takes (None outcome); otherwise it applies the takes, grants gives
and advances cond when `next` is defined. The started/cond/event usability gate,
`exchange.reward` vs direct gives, and f64 RNG domain are caller-level (see limit). -/
def exchangeStep (held : Nat → Nat) (cond nextCondValue : Nat)
    (takes gives : List (Nat × Nat)) : ExchangeResult :=
  if !takes.isEmpty && takesAffordable held takes then
    { ok := true, code := none,
      held := giveAll (applyTakesUnchecked held takes) gives,
      cond := nextCondValue }
  else if takes.isEmpty then
    { ok := false, code := some "empty_takes", held := held, cond := cond }
  else
    { ok := false, code := some "missing_take", held := held, cond := cond }

/-- `convert_all` factor: `min + floor(roll * (max - min + 1))` with the exact
rational floor (runtime f64 roll and its finite/NaN boundary are vector-pinned). -/
def convertFactor (roll : Rat) (min max : Nat) : Nat :=
  min + C4Spec.Quest.floorClamped (roll * ((max - min + 1 : Nat) : Rat))

/-- `convert_all` result. -/
structure ConvertResult where
  ok : Bool
  code : Option String
  held : Nat → Nat
  factor : Nat
  consumed : Nat
  cond : Nat

/-- `convert_all`: reject when the source item is absent; otherwise consume the
whole held source stack and grant `held_src * factor` of the destination item
(reference/declarative ConvertAllDef has fields from/to/min/max only; there is
no configured amount). -/
def convertAllStep (held : Nat → Nat) (cond : Nat) (src dst min max : Nat)
    (roll : Rat) : ConvertResult :=
  if held src = 0 then
    { ok := false, code := some "missing_from", held := held, factor := 0,
      consumed := 0, cond := cond }
  else
    let consumed := held src
    let factor := convertFactor roll min max
    { ok := true, code := none,
      held := addItem (setItem held src 0) dst (consumed * factor),
      factor := factor, consumed := consumed, cond := cond }

/-! ## quest.definition_integrity -/

/-- Structural stage kinds modelled by the declarative validator (Rust
`StageType`; unsupported parse-layer kinds are outside this predicate). -/
inductive StageKind
  | killCollect | collect | gather | deliver | choice | other
  deriving DecidableEq, Repr

/-- One choice of a Choice stage (Rust `ChoiceDef`): event name, finish flag and
next stage index (only checked when `finish` is false). -/
structure ChoiceSpec where
  event : String
  finish : Bool
  next : Option Nat
  deriving Repr, DecidableEq

/-- One drop specification (Rust `DropDef`): optional scalar chance plus the
item/cascade chance lists. When either list is non-empty the scalar chance is
not consulted; otherwise the scalar chance is required in (0, 1]. -/
structure DropSpec where
  chance : Option Rat
  itemChances : List Rat
  cascadeChances : List Rat
  deriving Repr, DecidableEq

/-- One declarative stage (validator-relevant fields, mirroring Rust `StageDef`). -/
structure StageSpec where
  kind : StageKind
  drops : List DropSpec
  objectiveCounts : List Nat
  choices : List ChoiceSpec
  prices : List Nat
  npc : Nat
  sources : List (List Nat)
  takes : List (List Nat)
  hasDeliveriesField : Bool
  deliveries : List (List Nat)
  deriving Repr, DecidableEq

/-- A declarative quest definition (validator-relevant fields). -/
structure DefSpec where
  name : String
  stages : List StageSpec
  deriving Repr, DecidableEq

/-- Chance list validity: every listed chance is in (0, 1]. -/
def chancesValid (cs : List Rat) : Bool :=
  cs.all (fun c => decide ((0 : Rat) < c ∧ c ≤ 1))

/-- Rust `validate` drop rule: when `items` or `cascade` is non-empty, only
those lists' chances are checked; otherwise the scalar chance must be present
and in (0, 1]. -/
def dropValid (d : DropSpec) : Bool :=
  if d.itemChances = [] ∧ d.cascadeChances = [] then
    match d.chance with
    | none => false
    | some c => decide ((0 : Rat) < c ∧ c ≤ 1)
  else
    chancesValid d.itemChances && chancesValid d.cascadeChances

/-- Choice validity (Rust): non-empty event; a non-finish choice needs a
1-based next index in `1..=totalStages`; finish choices skip the next check. -/
def choiceValid (totalStages : Nat) (c : ChoiceSpec) : Bool :=
  decide (0 < c.event.length) &&
    (c.finish || match c.next with
      | none => false
      | some n => decide (1 ≤ n ∧ n ≤ totalStages))

/-- Delivery-field rule (Rust): only when `hasDeliveriesField` is set must the
stage be Deliver with non-empty deliveries, objectives and per-delivery takes. -/
def deliveriesValid (st : StageSpec) : Bool :=
  decide (st.hasDeliveriesField = false) ||
    (decide (st.kind = .deliver) && decide (st.deliveries ≠ []) &&
      decide (st.objectiveCounts ≠ []) &&
      st.deliveries.all (fun d => decide (d ≠ [])))

/-- One stage valid under the Rust `validate` rules: structural presence/range
rules per stage kind, the `hasDeliveriesField` rule, and drop-chance range on
every drop. -/
def stageValid (totalStages : Nat) (st : StageSpec) : Bool :=
  let kindOk := match st.kind with
    | .choice => decide (st.choices ≠ []) && st.choices.all (choiceValid totalStages)
    | .killCollect => decide (st.drops ≠ []) && decide (st.objectiveCounts ≠ []) &&
        st.objectiveCounts.all (fun n => decide (0 < n))
    | .collect => decide (st.drops ≠ []) && decide (st.prices ≠ []) && decide (0 < st.npc)
    | .gather => decide (st.sources ≠ []) && decide (st.objectiveCounts ≠ []) &&
        st.sources.all (fun s => decide (s ≠ []))
    | .deliver => true
    | .other => true
  kindOk && deliveriesValid st && st.drops.all dropValid

/-- The declarative definition validator predicate (Rust `validate`): non-empty
name, non-empty stages, every stage valid and every drop chance in (0, 1]. -/
def definitionValid (d : DefSpec) : Bool :=
  decide (0 < d.name.length) && decide (0 < d.stages.length) &&
    d.stages.all (stageValid d.stages.length)
/-! ## quest.forest_watch_chain -/

/-- The five forest-watch chapter quest ids. -/
def forestWatchQuests : List Nat := [1002, 1003, 1004, 1005, 1006]

/-- Forest-watch minimum level. -/
def forestWatchMinLevel : Nat := 65

/-- Chapter gate: level >= 65 and, for chapters after the first, the previous
chapter completed. -/
def forestAllowed (chapter : Nat) (level : Nat) (prevCompleted : Bool) : Bool :=
  decide (forestWatchMinLevel ≤ level) && (chapter == 0 || prevCompleted)

/-- Forest-watch chapters are hidden from the client journal. -/
def forestClientJournal : Bool := false

/-- Decode the stored `kills` JSON array: corrupt/missing input is empty, and
negative entries clamp to zero. -/
def decodeKills : Option (List Int) → List Nat
  | none => []
  | some xs => xs.map (fun n => if 0 ≤ n then n.toNat else 0)

/-- Chapter progress state. -/
structure ForestProgress where
  cond : Nat
  kills : List Nat
  status : QStatus
  deriving Repr, DecidableEq

/-- Abandon resets status to created and clears condition and kill progress. -/
def forestAbandon : ForestProgress :=
  { cond := 0, kills := [], status := .created }

end C4Spec.QuestFlow
