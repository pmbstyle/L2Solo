import C4Spec.Rewards
import C4Spec.Quest

/-! # Chronicle 4 quest runtime and declarative-engine specification

Clean-room integer/boolean/rational model of the generic quest rules shared by
the pure `l2-quest-core` engines and the pre-cutover L2Solo JS `QuestService`/
`DeclarativeQuest` reference:

* start/talk/journal gating: a quest may start only from `created` when identity
  and prerequisite requirements hold; a talk candidate is a started/completed
  quest at any bound NPC or a non-completed start-NPC candidate; `show_quest`
  requires an existing talk candidate at the request NPC;
* `QuestList` includes registered started quests only when `clientJournal` is
  not false, using `clientCondition` when present (second-profession) and the
  stored `cond` otherwise;
* declarative kill-drop roll (`rng < chance`), clamped amount
  `min(amount, cap - held)`, outcome probability masses subtracted sequentially with
  no-drop when the roll falls outside total mass, and amount masses with last fallback;
* weighted reward choice: one roll `rng * totalWeight`, walk choices subtracting
  each weight until negative, last choice as fallback; `if_owned` branch and
  per-item Adena; Adena floor via `C4Spec.Quest.questAdenaReward`;
* abort/cleanup retains receipt (`reward:*`), `completions` and `cashouts`
  variables while unequipped held quest items are taken; repeatable
  delivery/choice/COMPLETE finish returns to `created`, non-repeatable to
  `completed`, while the cashout/quitPays finish emits `created`; cashout
  increments `cashouts` on every paid sale and has no configured nextCond;
* quest-spawn ownership: a dynamic spawn is visible only to the owning actor's
  quest (`ownerId`/`questId` match).

Full per-quest content (180 definitions, 164 active, 123 unregistered natively)
is audited by data/vector evidence and issue 327; the `RNG` ordering and f64
Adena rate remain tested-only. -/

namespace C4Spec.QuestRuntime

open C4Spec.Quest

inductive QStatus | created | started | completed deriving DecidableEq, Repr

/-- A quest may start only when not started/completed (`created`), and identity
and prerequisite item requirements both hold. -/
def canStart (status : QStatus) (identity prerequisite : Bool) : Bool :=
  status = .created && identity && prerequisite

/-- Talk candidate: the NPC is bound to the quest and the quest is
in-progress/completed, or the NPC is a start NPC for a non-completed quest. -/
def talkCandidate (isStartNpc : Bool) (status : QStatus) : Bool :=
  status = .started || status = .completed || isStartNpc

/-- `show_quest` is accepted only when a talk candidate exists at the NPC. -/
def showQuestAllowed (isStartNpc : Bool) (status : QStatus) (npcBound : Bool) : Bool :=
  npcBound && talkCandidate isStartNpc status

/-- `QuestList` entry: the handler is registered and the quest is not
`clientJournal: false` (forest-watch chapters are hidden). -/
def journalEntry (registered clientJournal : Bool) : Bool :=
  registered && clientJournal

/-- Kill-drop roll: exact `rng < chance`; an equal roll misses. -/
def dropRollHits (rng chance : Rat) : Bool := rng < chance

/-- Drop amount clamped so held + granted never exceeds the goal cap. -/
def dropAmountClamp (amount cap held : Nat) : Nat :=
  if cap ≤ held then 0 else min amount (cap - held)

/-- Outcome selection by probability masses: subtract each outcome chance
sequentially; the first outcome with a negative remainder is selected, otherwise
none (no-drop is possible when the total mass is below 1). -/
def outcomeSelect (roll : Rat) : List Rat → Option Nat
  | [] => none
  | c :: cs => if roll < c then some 0
    else (outcomeSelect (roll - c) cs).map (fun i => i + 1)

/-- Reward-choice roll from a uniform `rng` in [0,1): `rng * totalWeight`. -/
def rewardChoiceRoll (rng totalWeight : Rat) : Rat := rng * totalWeight

/-- Walk weighted choices subtracting each weight until the remainder is
negative; the last choice is the fallback. -/
def rewardChoiceSelect (r : Rat) : List Nat → Nat
  | [] => 0
  | [_] => 0
  | w :: ws => if r < (w : Rat) then 0 else 1 + rewardChoiceSelect (r - (w : Rat)) ws

/-- `if_owned` reward branch: owned count > 0 selects the yes branch. -/
def ifOwnedBranch (ownedCount : Nat) : Bool := 0 < ownedCount

/-- Cashout Adena: unit-price sum plus an optional bonus when the bonus
threshold is met (before the D1 `quest_adena_rate` floor). -/
def cashoutAdena (unitSum bonus : Nat) (bonusEligible : Bool) : Nat :=
  unitSum + (if bonusEligible then bonus else 0)

/-- Abort cleanup keeps reward receipts, completion and cashout counters; item
variables and ordinary state variables are cleared unless re-established. -/
inductive VarKind | receipt | completions | cashouts | other deriving DecidableEq, Repr

def abortKeepsVar : VarKind → Bool
  | .receipt => true
  | .completions => true
  | .cashouts => true
  | .other => false

/-- Finish status for the delivery/choice/COMPLETE paths: repeatable quests
return to `created`; otherwise completed. The cashout/quitPays path uses
`cashoutFinishStatus` (always `created`). -/
def finishStatus (repeatable : Bool) : QStatus :=
  if repeatable then .created else .completed

/-- Cashout/quitPays finish status (pre-cutover DeclarativeQuest cashout:
`status: finish ? 'created' : 'started'`); doesn't depend on repeatability. -/
def cashoutFinishStatus : QStatus := .created

/-- Cashout sale counter: increments on every paid sale, not only on finish
(pre-cutover `cashouts: state.getInt('cashouts') + (paid ? 1 : 0)`). -/
def cashoutCounter (prior : Nat) (paid : Bool) : Nat := prior + (if paid then 1 else 0)

/-- Cashout condition: the cashout path has no nextCond; non-finish keeps the
current cond (an ordered hand-in extra may override it) and finish resets to 0. -/
def cashoutCond (cond : Nat) (finish : Bool) : Nat := if finish then 0 else cond

/-- Once-reward receipt gate: a reward is granted only when its receipt is absent. -/
def rewardGranted (receiptPresent : Bool) : Bool := !receiptPresent

/-- Dynamic quest spawn ownership: only the owning actor's matching quest sees it. -/
def questSpawnOwnedBy (ownerActor questActor : Nat) (ownerQuest questId : Nat) : Bool :=
  ownerActor = questActor && ownerQuest = questId

/-- Declarative reward Adena floor from D1: `floor(authored * rate)` (non-negative). -/
def rewardAdena (authored : Nat) (rate : Rat) : Nat := questAdenaReward authored rate

/-! ## Talk selection (quest.talk_selection) -/

/-- One candidate quest at an NPC talk. -/
structure TalkCand where
  id : Nat
  started : Bool
  completed : Bool
  npcBound : Bool
  startNpc : Bool
  canTalk : Bool
  deriving DecidableEq, Repr

/-- `talkQuests` candidate filter: NPC bound to the quest, state started or
completed or NPC is a start NPC, and the family `canTalk` hook admits it. -/
def talkEligible (c : TalkCand) : Bool :=
  c.npcBound && (c.started || c.completed || c.startNpc) && c.canTalk

def talkCandidates (cands : List TalkCand) : List TalkCand :=
  cands.filter talkEligible

/-- First started talk candidate. -/
def pickStarted : List TalkCand → Option TalkCand
  | [] => none
  | c :: cs => if c.started then some c else pickStarted cs

/-- First non-completed talk candidate. -/
def pickNonCompleted : List TalkCand → Option TalkCand
  | [] => none
  | c :: cs => if !c.completed then some c else pickNonCompleted cs

/-- First candidate in registry order. -/
def pickFirst : List TalkCand → Option TalkCand
  | [] => none
  | c :: _ => some c

/-- `questForNpc` selection: started quest first, else first non-completed
quest, else the first candidate. -/
def selectTalk (cands : List TalkCand) : Option TalkCand :=
  match pickStarted (talkCandidates cands) with
  | some c => some c
  | none =>
    match pickNonCompleted (talkCandidates cands) with
    | some c => some c
    | none => pickFirst (talkCandidates cands)

/-- Number of not-started, not-completed talk candidates (the available-quest
alternatives count). -/
def nonCompletedCount (cands : List TalkCand) : Nat :=
  ((talkCandidates cands).filter (fun c => !c.started && !c.completed)).length

/-- The `Available quests` alternatives page is shown when the selected quest
is not started and more than one non-completed candidate is available. -/
def alternativesShown (cands : List TalkCand) : Bool :=
  match selectTalk cands with
  | none => false
  | some c => !c.started && decide (1 < nonCompletedCount cands)

/-- Observable talk outcome; `stateAdvanced` is always false (talk selection
is read-only and never advances quest state). -/
structure TalkResult where
  selected : Option Nat
  alternativesShown : Bool
  stateAdvanced : Bool
  deriving DecidableEq, Repr

def talkResult (cands : List TalkCand) : TalkResult :=
  { selected := (selectTalk cands).map (fun c => c.id),
    alternativesShown := alternativesShown cands,
    stateAdvanced := false }

/-- `hasTalk` is read-only: true iff at least one candidate exists. -/
def hasTalk (cands : List TalkCand) : Bool :=
  decide (0 < (talkCandidates cands).length)

/-- Convenience constructor for talk test vectors. -/
def mkTalk (id : Nat) (started completed npcBound startNpc canTalk : Bool) : TalkCand :=
  { id := id, started := started, completed := completed, npcBound := npcBound,
    startNpc := startNpc, canTalk := canTalk }

/-! ## Bypass/event gating (quest.bypass_event_gating) -/

/-- Inputs to `QuestService.onEvent` gating for bypass `quest <id> <event>`. -/
structure BypassContext where
  npcInQuest : Bool
  eventPermitted : Bool
  showTalkCandidate : Bool
  personalAllowed : Bool
  spawnOwned : Bool
  deriving DecidableEq, Repr

/-- Full pre-cutover gate: the NPC is bound to the quest, the event is
permitted for that NPC, `show_quest` has a talk candidate at the NPC,
`personalNpcs` allows it, and a quest spawn belongs to the actor/quest. -/
def bypassEventAllowed (c : BypassContext) : Bool :=
  c.npcInQuest && c.eventPermitted && c.showTalkCandidate && c.personalAllowed &&
    c.spawnOwned

/-- Native `handle_bypass_quest` gate (quests.rs:1197-1245): requires an active
NPC talk and the quest handler's npc list to contain the NPC; `show_quest` is
checked with the handler `can_talk` predicate, all other events with
`event_permits_npc`, and the `show_quest` branch is taken before the eventNpc
check. Native checks neither `personalNpcs` nor quest-spawn ownership (the
documented D7-G7 divergence). -/
def nativeBypassAllowed (npcInQuest : Bool) (isShowQuest canTalk eventPermitted : Bool) : Bool :=
  npcInQuest && (if isShowQuest then canTalk else eventPermitted)

/-- Bypass context whose `show_quest` talk candidate is derived from the full
`showQuestAllowed` talk gate (talk candidate set at the NPC). -/
def bypassCtxFromTalk (isStartNpc : Bool) (status : QStatus) (npcBound : Bool)
    (c : BypassContext) : BypassContext :=
  { c with showTalkCandidate := showQuestAllowed isStartNpc status npcBound }

/-- `start` additionally requires the start eligibility predicate. -/
def bypassStartAllowed (c : BypassContext) (identity prerequisite : Bool) : Bool :=
  bypassEventAllowed c && canStart .created identity prerequisite

/-! ## Client journal condition (quest.client_journal_condition) -/

/-- One persisted started quest considered for the `QuestList` packet. -/
structure JournalQuest where
  status : QStatus
  registered : Bool
  clientJournal : Bool
  clientCondition : Option Nat
  condVar : Nat
  deriving DecidableEq, Repr

/-- A quest is listed only when started, with a registered handler and
`clientJournal` not false. -/
def journalVisible (q : JournalQuest) : Bool :=
  decide (q.status = .started) && q.registered && q.clientJournal

/-- Reported condition: the per-family `clientCondition(state)` when present,
else the numeric `cond` variable. -/
def journalCondition (q : JournalQuest) : Nat :=
  q.clientCondition.getD q.condVar

/-! ## Abort cleanup (quest.abort_cleanup) -/

/-- A receipt variable key is `reward:*` (first seven characters). -/
def isRewardKey (k : String) : Bool :=
  k.toList.take 7 == ['r', 'e', 'w', 'a', 'r', 'd', ':']

/-- Non-empty reward receipt variables are retained across abort. -/
def isKeptVar (kv : String × String) : Bool :=
  isRewardKey kv.1 && decide (kv.2 ≠ "")

/-- Abort-relevant quest state. -/
structure AbortState where
  status : QStatus
  heldUnequipped : List (Nat × Nat)
  equippedHeld : List (Nat × Nat)
  vars : List (String × String)
  completions : Nat
  cashouts : Nat
  deriving DecidableEq, Repr

/-- Observable abort result. -/
structure AbortResult where
  ok : Bool
  actionFailed : Bool
  missing : Bool
  taken : List (Nat × Nat)
  state : AbortState
  keptVars : List (String × String)
  keptCompletions : Nat
  keptCashouts : Nat
  questListSent : Bool
  deriving DecidableEq, Repr

/-- `QuestAbort` semantics: missing/not-started quests take nothing; a CAS
failure sends `ActionFailed` and changes nothing; a successful abort takes all
unequipped held quest items, keeps non-empty reward receipts plus counters when
the family has a custom `onAbort` (fallback clears both), resets status to
`created`, retains equipped items and answers with a fresh `QuestList`. -/
def abortStep (present started casOk hasCustomOnAbort : Bool) (s : AbortState) : AbortResult :=
  if present then
    if started then
      if casOk then
        let keptVars := if hasCustomOnAbort then s.vars.filter isKeptVar else []
        let keptCompletions := if hasCustomOnAbort then s.completions else 0
        let keptCashouts := if hasCustomOnAbort then s.cashouts else 0
        { ok := true, actionFailed := false, missing := false,
          taken := s.heldUnequipped,
          state := { status := .created, heldUnequipped := [],
                     equippedHeld := s.equippedHeld, vars := keptVars,
                     completions := keptCompletions, cashouts := keptCashouts },
          keptVars := keptVars, keptCompletions := keptCompletions,
          keptCashouts := keptCashouts, questListSent := true }
      else
        { ok := false, actionFailed := true, missing := false, taken := [],
          state := s, keptVars := s.vars, keptCompletions := s.completions,
          keptCashouts := s.cashouts, questListSent := false }
    else
      { ok := false, actionFailed := false, missing := false, taken := [],
        state := s, keptVars := s.vars, keptCompletions := s.completions,
        keptCashouts := s.cashouts, questListSent := true }
  else
    { ok := false, actionFailed := false, missing := true, taken := [],
      state := s, keptVars := s.vars, keptCompletions := s.completions,
      keptCashouts := s.cashouts, questListSent := true }

/-! ## Quest-spawn ownership lifetime (quest.quest_spawn_ownership) -/

/-- A dynamic quest spawn owned by an actor and quest. -/
structure QuestSpawn where
  ownerActor : Nat
  ownerQuest : Nat
  despawnDelay : Option Nat
  radarArmed : Bool
  persisted : Bool
  deriving DecidableEq, Repr

/-- A quest spawn despawns once its delay elapsed. -/
def spawnDespawned (s : QuestSpawn) (elapsed : Nat) : Bool :=
  match s.despawnDelay with
  | none => false
  | some d => decide (d ≤ elapsed)

/-- Visibility: quest spawns (never static respawns) are visible only to the
owning actor's matching quest and not after despawn. -/
def spawnVisible (s : QuestSpawn) (actor quest : Nat) (staticRespawn : Bool)
    (elapsed : Nat) : Bool :=
  !staticRespawn && questSpawnOwnedBy s.ownerActor actor s.ownerQuest quest &&
    !spawnDespawned s elapsed

/-- Make a non-persisted quest spawn. -/
def makeQuestSpawn (ownerActor ownerQuest : Nat) (delay : Option Nat) : QuestSpawn :=
  { ownerActor := ownerActor, ownerQuest := ownerQuest, despawnDelay := delay,
    radarArmed := false, persisted := false }

/-- Radar arming entry: armed but session-local (never persisted). -/
def radarEntry : QuestSpawn :=
  { ownerActor := 0, ownerQuest := 0, despawnDelay := none,
    radarArmed := true, persisted := false }

/-! ## Declarative requirements (quest.declarative_requirements) -/

/-- Race restriction: no restriction, or the character race matches. -/
def raceAllowed (race : Nat) (allowedRace : Option Nat) : Bool :=
  match allowedRace with
  | none => true
  | some r => decide (race = r)

/-- Class restriction: no restriction, or the class id is in the allowed list. -/
def classAllowed (classId : Nat) (allowedClasses : Option (List Nat)) : Bool :=
  match allowedClasses with
  | none => true
  | some cs => decide (classId ∈ cs)

/-- Optional race list restriction (`races: Vec<i32>`): empty list means no
restriction, otherwise the character race must be listed. -/
def racesAllowed (race : Nat) (allowedRaces : List Nat) : Bool :=
  allowedRaces.isEmpty || decide (race ∈ allowedRaces)

/-- Start identity (Rust `identity`): level gate, optional exact race, optional
race list and optional class list restrictions. -/
def identityOk (level minLevel race classId : Nat) (allowedRace : Option Nat)
    (allowedRaces : List Nat) (allowedClasses : Option (List Nat)) : Bool :=
  decide (minLevel ≤ level) && raceAllowed race allowedRace &&
    racesAllowed race allowedRaces && classAllowed classId allowedClasses

/-- Prerequisite items: no required item, or at least one `required_any` id is
held. -/
def prerequisiteOk (requiredAny heldIds : List Nat) : Bool :=
  decide (requiredAny = []) || requiredAny.any (fun id => decide (id ∈ heldIds))

/-- Declarative start gate (same predicate as `canStart`). -/
def questStartAllowed (status : QStatus) (identity prerequisite : Bool) : Bool :=
  canStart status identity prerequisite

/-- Talk visibility: started or completed, or identity passes (prerequisite
items are not required to open the talk page). -/
def canTalkAt (status : QStatus) (identity : Bool) : Bool :=
  decide (status = .started) || decide (status = .completed) || identity

/-- Talk outcome classification (Rust `on_talk`): NPC not in the quest's npc
list (no page); already-completed page; started-stage page; Accept offer (only
when allowed **and** the NPC is the start NPC); "required items" page (identity
holds, prerequisite missing); or level/race/class refusal page. -/
inductive TalkDecision
  | npcNotInQuest
  | completedPage
  | startedPage
  | accept
  | requiredItems
  | refusal
  deriving DecidableEq, Repr

def talkDecision (npcInQuest npcIsStart : Bool) (status : QStatus)
    (identity prerequisite : Bool) : TalkDecision :=
  if !npcInQuest then .npcNotInQuest
  else if status = .completed then .completedPage
  else if status = .started then .startedPage
  else if identity && prerequisite && npcIsStart then .accept
  else if identity && !prerequisite then .requiredItems
  else .refusal

/-- Observable result of a declarative `start` step. -/
structure StartStep where
  accepted : Bool
  status : QStatus
  cond : Nat
  startItems : List (Nat × Nat)
  sound : String
  deriving Repr, DecidableEq

/-- Start step: accepted only when `canStart` holds; on accept it moves the
quest to started, sets cond=1, gives the authored start items and emits
`ItemSound.quest_accept`; otherwise it leaves status unchanged, gives nothing
and leaves cond 0. -/
def startStep (status : QStatus) (identity prerequisite : Bool)
    (startItems : List (Nat × Nat)) : StartStep :=
  if canStart status identity prerequisite then
    { accepted := true, status := .started, cond := 1, startItems := startItems,
      sound := "ItemSound.quest_accept" }
  else
    { accepted := false, status := status, cond := 0, startItems := [], sound := "" }

/-! ## Declarative cashout/choice helpers (cashout bonus and reward choice) -/

/-- Bonus threshold: at least one unit paid and the qualifying count reaches
`bonusAt`. -/
def bonusThresholdMet (anyHeld : Bool) (totalHeld bonusAt : Nat) : Bool :=
  anyHeld && decide (bonusAt ≤ totalHeld)

/-- Cashout Adena with the bonus threshold applied to the unit-price sum. -/
def cashoutWithBonus (unitSum bonus bonusAt totalHeld : Nat) (anyHeld : Bool) : Nat :=
  unitSum + (if bonusThresholdMet anyHeld totalHeld bonusAt then bonus else 0)

/-- Item bonus condition: primary count and optional `andItem` count thresholds. -/
def itemBonusApplies (count threshold andCount andThreshold : Nat) : Bool :=
  decide (threshold ≤ count ∧ andThreshold ≤ andCount)

/-- Owned-item bonus: paid when the item is present in the starting inventory. -/
def ownedBonus (ownedCount bonus : Nat) : Nat :=
  if 0 < ownedCount then bonus else 0

/-- Hand-in extra: an extra Adena reward per hand-in row that consumes at least
one held item, consuming `min(held, amount)`. -/
def handInExtraCount (heldAmount extraAmount : Nat) : Nat :=
  if heldAmount = 0 then 0 else min heldAmount extraAmount

/-- Authored EXP precedence in reward choice: non-zero authored EXP overrides
the branch EXP; zero authored EXP falls back to the branch value. -/
def authoredExp (authored branch : Nat) : Nat :=
  if authored ≠ 0 then authored else branch

/-- Authored SP precedence in reward choice. -/
def authoredSp (authored branch : Nat) : Nat :=
  if authored ≠ 0 then authored else branch

/-- Look up an owned count by item id. -/
def ownedCountOf (owned : List (Nat × Nat)) (id : Nat) : Nat :=
  owned.foldr (fun p acc => if p.1 = id then p.2 else acc) 0

/-- Per-item Adena: `owned count * unit price` summed over the price list. -/
def perItemAdena (owned : List (Nat × Nat)) : List (Nat × Nat) → Nat
  | [] => 0
  | (id, unit) :: rest => ownedCountOf owned id * unit + perItemAdena owned rest

/-! ## NPC dialog routing (quest.talk_selection extension) -/

/-- Whether an interaction is a normal click on the NPC or an explicit Quest link. -/
inductive NpcClickKind | directTalk | questLink deriving DecidableEq, Repr

/-- Primary non-quest service capabilities that take priority over quest talk. -/
structure PrimaryServiceFlags where
  hasNpcShop : Bool
  hasMultisell : Bool
  isTemplePriest : Bool
  isWarehouse : Bool
  hasServiceHtmlBypass : Bool
  isBlacksmithService : Bool
  deriving DecidableEq, Repr

/-- True iff the NPC exposes any primary non-quest service. -/
def hasPrimaryService (s : PrimaryServiceFlags) : Bool :=
  s.hasNpcShop || s.hasMultisell || s.isTemplePriest || s.isWarehouse ||
    s.hasServiceHtmlBypass || s.isBlacksmithService

/-- Pure routing facts for an NPC click or explicit Quest link.
`hasQuestDialog` carries `has_started_quest_at_npc` on `directTalk` (started quests
only) and `has_talk` on `questLink` (started, completed, or start-NPC candidates). -/
structure NpcDialogFacts where
  click : NpcClickKind
  service : PrimaryServiceFlags
  npcHandlesQuest : Bool
  hasQuestDialog : Bool
  deriving DecidableEq, Repr

/-- Deterministic NPC dialog routing outcome. -/
inductive NpcDialogRoute
  | warehouse (questLink : Bool)
  | defaultGreeting (questLink : Bool)
  | questDirect
  | noQuestRefusal
  deriving DecidableEq, Repr

/-- Canonical NPC dialog router: primary services are never hijacked by quests on
`directTalk`, and `noQuestRefusal` is emitted only on explicit `questLink`. -/
def routeNpcDialog (f : NpcDialogFacts) : NpcDialogRoute :=
  match f.click with
  | .questLink =>
    if f.npcHandlesQuest && f.hasQuestDialog then .questDirect else .noQuestRefusal
  | .directTalk =>
    if f.service.isWarehouse then .warehouse f.npcHandlesQuest
    else if hasPrimaryService f.service then .defaultGreeting f.npcHandlesQuest
    else if f.npcHandlesQuest && f.hasQuestDialog then .questDirect
    else .defaultGreeting f.npcHandlesQuest

end C4Spec.QuestRuntime
