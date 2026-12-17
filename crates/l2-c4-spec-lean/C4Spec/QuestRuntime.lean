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
  variables while unequipped held quest items are taken; repeatable finish
  returns to `created`, non-repeatable to `completed`;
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

/-- Finish status: repeatable quests return to `created`; otherwise completed. -/
def finishStatus (repeatable : Bool) : QStatus :=
  if repeatable then .created else .completed

/-- Once-reward receipt gate: a reward is granted only when its receipt is absent. -/
def rewardGranted (receiptPresent : Bool) : Bool := !receiptPresent

/-- Dynamic quest spawn ownership: only the owning actor's matching quest sees it. -/
def questSpawnOwnedBy (ownerActor questActor : Nat) (ownerQuest questId : Nat) : Bool :=
  ownerActor = questActor && ownerQuest = questId

/-- Declarative reward Adena floor from D1: `floor(authored * rate)` (non-negative). -/
def rewardAdena (authored : Nat) (rate : Rat) : Nat := questAdenaReward authored rate

end C4Spec.QuestRuntime
