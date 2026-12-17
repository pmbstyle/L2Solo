import C4Spec.WorldRules

/-! # Chronicle 4 aggro, hate-table, target-validity and targeting model

Clean-room model of the D4 NPC aggro / targeting rules derived from the
pre-cutover JS (`SocialAggro.js`, `NpcHate.js`, `Npc.js`, `Select.js`,
`AttackRequest.js`):

* social aggro (`SocialAggro.canAssist` / `notifyClan`): same clan, help
  radius (2-D), `|dz| <= 600`, attackable/alive, idle except the 12173 script
  call, not the attacked/attacker, not already targeting the attacker and LOS;
* the hate table (`NpcHate`/`Npc`): `fromDamage` clamp, `add` with the
  one-point engage registration, earliest-tie `mostHated`, `addDamageHate`,
  `reduceAggro`, `removeAggroTarget`, `enterCombatState` and
  `fetchCombatTarget` (confusion > most hated > current valid target);
* the target-validity matrix (`isValidAggroTarget`/`canEngageCombat` /
  `fetchCombatTarget`);
* the player selection / attack-request interaction decision table.

The runtime keeps f64 distances and session lookups outside these predicates;
the 2-D radius/Z bounds are modelled as exact integer comparisons over squared
values, with the oracle vectors pinning the f64/runtime behaviour. -/

namespace C4Spec.Aggro

open C4Spec.WorldRules

/-! ## Social aggro -/

/-- `SocialAggro.MAX_ASSIST_Z_DIFFERENCE`. -/
def maxAssistZDifference : Int := 600

/-- `SocialAggro.canAssist`: helper admission for a same-clan social assist.
`dx dy dz` are the helper-minus-attacked coordinate deltas; the 2-D radius is
the squared comparison `dx^2 + dy^2 <= radius^2`. -/
def socialAssist (helperId attackedId : Int) (helperAttackable helperAlive
    helperInCombat scriptCall : Bool) (helperClan attackedClan : String)
    (helperDest attackerId : Int) (dx dy dz radius : Int) (los : Bool) : Bool :=
  decide (helperId ≠ attackedId) && helperAttackable && helperAlive &&
    (scriptCall || !helperInCombat) && decide (helperClan = attackedClan) &&
    (scriptCall || decide (attackerId = 0) || decide (helperDest ≠ attackerId)) &&
    decide (dx * dx + dy * dy ≤ radius * radius) &&
    decide (Int.natAbs dz ≤ maxAssistZDifference) && los

/-- `SocialAggro.notifyClan` gate: the attacked NPC must have a non-empty
clan name and a positive help radius, and the attacker must not be dead. -/
def notifyClanGate (attackedClan : String) (radius : Int) (attackerDead : Bool) : Bool :=
  decide (attackedClan ≠ "") && decide (0 < radius) && !attackerDead

/-! ## Hate table -/

/-- One hate-table entry: target object id and accumulated hate. The JS entry
also carries a `damage` accumulator (`entry.damage`) that this model does not
track; only the hate value is modelled (hate-only abstraction, see
`aggro.hate_table` model/gapNotes). -/
structure HateEntry where
  target : Nat
  hate : Rat
  deriving DecidableEq, Repr

/-- `NpcHate.ENGAGE_HATE`. -/
def engageHate : Rat := 1

/-- `NpcHate.fromDamage`: `max(0, Number(damage) || 0)`; `none` models a
non-numeric/NaN input. -/
def fromDamage : Option Rat → Rat
  | none => 0
  | some d => if d ≤ 0 then 0 else d

/-- Numeric aggro argument: non-finite/missing becomes `0`. -/
def aggroValue : Option Rat → Rat
  | none => 0
  | some a => a

/-- `NpcHate.add`: `hate + aggro + (aggro == 0 ? 1 : 0)`; an event that carries
no hate still registers its actor with one point. -/
def addHate (hate aggro : Rat) : Rat :=
  hate + aggro + (if aggro = 0 then engageHate else 0)

/-- `NpcHate.mostHated`: the entry with the greatest positive hate, earliest
entry on ties; `none` when no entry has positive hate. -/
def mostHated : List HateEntry → Option HateEntry
  | [] => none
  | e :: rest =>
    match mostHated rest with
    | none => if 0 < e.hate then some e else none
    | some b => if b.hate ≤ e.hate then some e else some b

/-- Hate held against `target` (first matching entry, else `0`). -/
def hateOf : List HateEntry → Nat → Rat
  | [], _ => 0
  | e :: rest, target => if e.target = target then e.hate else hateOf rest target

/-- Update the first entry for `target` with `f`, or append a new entry
initialised from `f 0` (`ensureAggroEntry` + update). -/
def upsert : List HateEntry → Nat → (Rat → Rat) → List HateEntry
  | [], target, f => [{ target := target, hate := f 0 }]
  | e :: rest, target, f =>
    if e.target = target then { e with hate := f e.hate } :: rest
    else e :: upsert rest target f

/-- `Npc.addDamageHate`: add the aggro value to the target's hate with the
engage registration (`add`), creating the entry when absent. The JS function
also increments the entry's `damage` accumulator; this hate-only model omits
that field (recorded in `aggro.hate_table` model/gapNotes). -/
def addDamageHate (t : List HateEntry) (target : Nat) (aggro : Option Rat) :
    List HateEntry :=
  upsert t target (fun old => addHate old (aggroValue aggro))

/-- `reduceAggro` reduction clamp: `max(0, amount)`; non-numeric is `0`. -/
def reduceAmount : Option Rat → Rat
  | none => 0
  | some a => if a ≤ 0 then 0 else a

/-- `max(0, hate - reduction)`. -/
def subClamp (hate red : Rat) : Rat := if hate - red ≤ 0 then 0 else hate - red

/-- `Npc.reduceAggro`: positive reduction is subtracted (clamped at zero)
from one target or from every entry; a non-positive amount is a no-op. -/
def reduceAggro (t : List HateEntry) (target : Option Nat) (amount : Option Rat) :
    List HateEntry :=
  let red := reduceAmount amount
  if red = 0 then t
  else
    match target with
    | some x => upsert t x (fun old => subClamp old red)
    | none => t.map (fun e => { e with hate := subClamp e.hate red })

/-- `Npc.removeAggroTarget`: drop the target's entry. -/
def removeAggroTarget (t : List HateEntry) (target : Nat) : List HateEntry :=
  t.filter (fun e => e.target ≠ target)

/-- `enterCombatState(skipAggro)`: unless skipping, ensure the entry and raise
a non-positive hate to `ENGAGE_HATE` (`1`). -/
def enterCombatHate (t : List HateEntry) (target : Nat) (skipAggro : Bool) :
    List HateEntry :=
  if skipAggro then t
  else upsert t target (fun old => if old ≤ 0 then engageHate else old)

/-- `fetchMostHated` purges entries whose target is no longer valid before
selecting the most-hated valid entry. -/
def purgeInvalid (t : List HateEntry) (valid : Nat → Bool) : List HateEntry :=
  t.filter (fun e => valid e.target)

/-! ## Target validity matrix -/

/-- Target classes of the aggro/combat target matrix. -/
inductive TargetKind
  | player
  | hotBot
  | summon
  | npc
  | confusionNpc
  | flag
  deriving DecidableEq, Repr

/-- Target session state. -/
inductive TargetState
  | alive
  | dead
  | fakeDead
  | offline
  | stale
  deriving DecidableEq, Repr

/-- Playable-like targets (player, hot bot, player-owned summon/pet). -/
def TargetKind.playableLike : TargetKind → Bool
  | .player | .hotBot | .summon => true
  | _ => false

/-- Confusion target exception. -/
def TargetKind.isConfusion : TargetKind → Bool
  | .confusionNpc => true
  | _ => false

/-- Target admission for an attackable NPC: positive id, not self, not a
passive Grand Boss (`12002`), not a non-guard siege type, alive, and either a
playable-like target, the active confusion target, or a siege-flag target of a
siege guard that may guard-attack. -/
def targetValid (targetId : Nat) (self : Bool) (kind : TargetKind) (state : TargetState)
    (siegeGuard canGuardAttack passiveGrandBoss nonGuardSiegeType : Bool) : Bool :=
  decide (0 < targetId) && (!siegeGuard || canGuardAttack) && !self &&
    !passiveGrandBoss && !nonGuardSiegeType && decide (state = .alive) &&
    (kind.isConfusion || kind.playableLike ||
      (siegeGuard && decide (kind = .flag)))

/-- `canEngageCombat` gate of the NPC itself (siege type other than guard,
passive Grand Boss and non-attackable/non-guard/non-summon NPCs cannot
engage). -/
def canEngageCombat (nonGuardSiegeType passiveGrandBoss attackable townGuard summon : Bool) :
    Bool :=
  !nonGuardSiegeType && !passiveGrandBoss && (attackable || townGuard || summon)

/-- Full target admission + engage check: valid and not the confusion NPC
(whose damage path is the NPC-to-NPC path, not the player pipeline). -/
def targetCanEngage (targetId : Nat) (self : Bool) (kind : TargetKind) (state : TargetState)
    (siegeGuard canGuardAttack passiveGrandBoss nonGuardSiegeType : Bool) : Bool :=
  targetValid targetId self kind state siegeGuard canGuardAttack passiveGrandBoss
    nonGuardSiegeType && !kind.isConfusion

/-- `fetchCombatTarget`: the active confusion target wins; otherwise the most
hated valid entry; otherwise the current target if still valid; otherwise
`none`. The `confusion` parameter is an explicit caller-supplied active
confusion target; JS `isConfusionTarget` additionally requires the confusion
debuff and that both actors are attackable, preconditions abstracted here (see
`aggro.hate_table` model/gapNotes). -/
def fetchCombatTarget (t : List HateEntry) (valid : Nat → Bool)
    (confusion current : Option Nat) : Option Nat :=
  match confusion with
  | some c => some c
  | none =>
    match mostHated (purgeInvalid t valid) with
    | some e => some e.target
    | none =>
      match current with
      | some c => if valid c = true then some c else none
      | none => none

/-! ## Player selection and attack-request interaction -/

/-- Object classes a player can click. -/
inductive ClickKind
  | npc
  | player
  | bot
  | peddler
  | item
  | merchant
  | unknown
  deriving DecidableEq, Repr

/-- Selection interaction outcome of a click. -/
inductive ClickAction
  | select
  | attackRequest
  | pickup
  | openStore
  | approachOrRefuse
  | openMerchant
  | failedAndDelete
  deriving DecidableEq, Repr

/-- `Select.js` interaction decision: unknown objects fail and delete;
first click (or a click on a different target) selects; a second click on the
same target attacks for NPCs/players/bots, picks up items, opens a merchant or
enters/approaches a private store within the 150-unit interact range. -/
def clickAction (clicks : Nat) (kind : ClickKind) (sameTarget : Bool)
    (distance : Nat) : ClickAction :=
  if kind = .unknown then .failedAndDelete
  else if clicks ≤ 1 then .select
  else if !sameTarget then .select
  else
    match kind with
    | .npc | .player | .bot => .attackRequest
    | .peddler => if distance ≤ 150 then .openStore else .approachOrRefuse
    | .item => .pickup
    | .merchant => .openMerchant
    | .unknown => .failedAndDelete

/-- `AttackRequest.js` decision outcome. -/
inductive AttackAction
  | ignore
  | reject
  | queueAttack
  | attackFromAuthoritative
  | actionFailed
  | stopAutomationAndAttack
  deriving DecidableEq, Repr

/-- `AttackRequest.js` decision order: dead target ignored; effect
restriction rejection; blocked actor queues; a rooted actor attacks from its
authoritative position (range still gated); an unchanged melee intention
returns `ActionFailed`; otherwise stop automation and attack. -/
def attackRequestAction (dead canAttack blocked rooted sameMeleeTarget : Bool) :
    AttackAction :=
  if dead then .ignore
  else if !canAttack then .reject
  else if blocked then .queueAttack
  else if rooted then .attackFromAuthoritative
  else if sameMeleeTarget then .actionFailed
  else .stopAutomationAndAttack

end C4Spec.Aggro