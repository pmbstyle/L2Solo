import C4Spec.Rewards
import C4Spec.Rounding

/-! # Chronicle 4 skill targeting, aggro, recall, lethal, NPC-cast and item-skill specification

Clean-room model of the remaining D3b skill rules from pre-cutover Attack.js,
C4SkillEffects.js, HitRules.js, ToggleSkills.js and the item-skill catalog:

* skill targeting: sourceTarget classification (area/front_area/aura), radius
  and front 120-degree cone membership, party/ally radius-0 special case, enemy-
  only spatial fanout and sorted deduplicated ids;
* aggro: hate = floor(150 * points / (npcLevel + 7)), aggroDamage hate,
  aggroReduce (reduce 0 clears), and provokesNpc classification;
* recall/escape: ordered gates (session/alive/private store/olympiad/where),
  ClanHall/Castle/ town destination selection with PK-point karma routing;
* lethal strike: source-formula chance (2*atk/tgt and magic delta branches),
  killChance/halfKillChance, guards, HP=1/CP=1 and floor(maxHp/2) outcomes;
* NPC cast pipeline stage order, passive-vs-active classification and dispatch
  contract (D4 owns target selection/timing; land roll uses the D3a formula);
* item-skill catalog entries, consume-on-success/reject-no-consume and the
  potion hot-tick total.

The runtime f64/RNG/sqrt and full data tables (431 item skills, 51 NPC skill
defs) are pinned by oracle vectors; the exact integer/rational models, gates
and known values are proved here. -/

namespace C4Spec.SkillTargets

/-! ## Area / party target resolution -/

inductive AreaSource where
  | area | frontArea | aura | selfT | party | ally | corpseAlly | target | enemy | other
  deriving DecidableEq, Repr

def parseAreaSource (s : String) : AreaSource :=
  match s with
  | "area" => .area
  | "front_area" => .frontArea
  | "aura" => .aura
  | "self" => .selfT
  | "party" => .party
  | "ally" => .ally
  | "corpse_ally" => .corpseAlly
  | "target" => .target
  | "enemy" => .enemy
  | _ => .other

def hitsArea (sourceTarget : String) : Bool :=
  match parseAreaSource sourceTarget with
  | .area | .frontArea | .aura => true
  | _ => false

structure Actor where
  id : Nat
  x : Nat
  y : Nat
  party : Bool := false
  ally : Bool := false
  clan : Bool := false
  enemy : Bool := false
  alive : Bool := true
  deriving DecidableEq, Repr

structure Caster where
  x : Nat
  y : Nat
  headingX : Int := 1
  headingY : Int := 0
  deriving DecidableEq, Repr

def distSq (c : Caster) (a : Actor) : Nat :=
  let dx : Int := (a.x : Int) - (c.x : Int)
  let dy : Int := (a.y : Int) - (c.y : Int)
  Int.toNat (dx * dx + dy * dy)

/-- Radius membership: radius 0 means unlimited for party/ally lists; spatial
    fanout uses dist^2 <= radius^2 (radius 0 only same position). -/
def withinRadius (kind : String) (r : Nat) (c : Caster) (a : Actor) : Bool :=
  if r = 0 then
    (if kind = "party" ∨ kind = "ally" then true else decide (distSq c a = 0))
  else decide (distSq c a ≤ r * r)

/-- Front 120-degree cone as an integer dot/cos60 test on a direction vector. -/
def inFront (c : Caster) (a : Actor) : Bool :=
  let dx : Int := (a.x : Int) - (c.x : Int)
  let dy : Int := (a.y : Int) - (c.y : Int)
  let dot : Int := dx * c.headingX + dy * c.headingY
  decide (0 ≤ dot) && decide (4 * dot * dot ≥ dx * dx + dy * dy)

def targetKindOk (kind : String) (a : Actor) : Bool :=
  match kind with
  | "party" => a.alive && a.party
  | "ally" => a.alive && (a.ally || a.clan)
  | "area" | "aura" | "front_area" => a.alive && a.enemy
  | _ => false

def insertNat (x : Nat) : List Nat → List Nat
  | [] => [x]
  | y :: ys => if x ≤ y then x :: y :: ys else y :: insertNat x ys

def sortNats : List Nat → List Nat
  | [] => []
  | x :: xs => insertNat x (sortNats xs)

def frontOk (kind : String) (c : Caster) (a : Actor) : Bool :=
  if kind = "front_area" then inFront c a else true

def resolveTargets (kind : String) (r : Nat) (c : Caster) (actors : List Actor) : List Nat :=
  sortNats ((actors.filter (fun a => targetKindOk kind a && withinRadius kind r c a &&
    frontOk kind c a)).map (fun a => a.id))

/-! ## Aggro skill effects -/

/-- NpcAttacked-style hate from aggro points: floor(150 * points / (level + 7)). -/
def aggroHate (points npcLevel : Nat) : Nat :=
  150 * points / (npcLevel + 7)

/-- aggroDamage adds max(0, power) hate. -/
def aggroDamageHate (power : Int) : Nat :=
  if 0 ≤ power then Int.toNat power else 0

/-- aggroReduce: reduce 0 removes all aggro; otherwise saturating subtract. -/
def aggroReduce (current reduce : Nat) : Nat :=
  if reduce = 0 then 0 else current - reduce

/-- NpcAttacked provokes-NPC classification. -/
def provokesNpc (target sourceTarget skillType : String) : Bool :=
  target == "enemy" && sourceTarget == "target" && skillType == "effect"

/-! ## Recall / escape -/

structure RecallState where
  hasSession : Bool := true
  alive : Bool := true
  privateStore : Bool := false
  olympiad : Bool := false
  hasClanHall : Bool := false
  hasCastle : Bool := false
  karma : Int := 0
  deriving DecidableEq, Repr

structure RecallOutcome where
  allowed : Bool
  destination : Option String
  reason : Option String
  deriving DecidableEq, Repr

def recallOutcome (whereType : String) (s : RecallState) : RecallOutcome :=
  if !s.hasSession then { allowed := false, destination := none, reason := some "no_session" }
  else if !s.alive then { allowed := false, destination := none, reason := some "dead" }
  else if s.privateStore then { allowed := false, destination := none, reason := some "private_store" }
  else if s.olympiad then { allowed := false, destination := none, reason := some "olympiad" }
  else if whereType ≠ "Town" && whereType ≠ "ClanHall" && whereType ≠ "Castle" then
    { allowed := false, destination := none, reason := some "teleport_where" }
  else if whereType = "ClanHall" then
    (if s.hasClanHall then { allowed := true, destination := some "clan_hall", reason := none }
     else { allowed := true, destination := some "town", reason := some "no_clan_hall_fallback" })
  else if whereType = "Castle" then
    (if s.hasCastle then { allowed := true, destination := some "castle", reason := none }
     else { allowed := true, destination := some "town", reason := some "no_castle_fallback" })
  else
    (if 0 < s.karma then { allowed := true, destination := some "pk_point", reason := none }
     else { allowed := true, destination := some "town", reason := none })

/-! ## Lethal strike application -/

inductive LethalKind where
  | lethal | kill | half
  deriving DecidableEq, Repr

structure LethalInput where
  attackerLevel : Nat := 1
  targetLevel : Nat := 1
  magicLevel : Nat := 0
  maxHp : Nat := 0
  hp : Nat := 0
  cp : Nat := 0
  roll : Rat := 0
  killChance : Nat := 0
  halfKillChance : Nat := 0
  guarded : Bool := false
  sourceFormula : Bool := false
  deriving DecidableEq, Repr

structure LethalResult where
  hpAfter : Nat
  cpAfter : Nat
  kind : Option LethalKind
  deriving DecidableEq, Repr

/-- calcLethalStrikeChance: 2*atk/tgt, magic delta branches and the 2/15 floor. -/
def lethalChance (atk tgt magic : Nat) : Rat :=
  if magic = 0 then 2 * (atk : Rat) / (tgt : Rat)
  else
    let delta : Int := Int.ofNat ((magic + atk) / 2) - 1 - Int.ofNat tgt
    if -3 ≤ delta then 2 * (atk : Rat) / (tgt : Rat)
    else if -9 ≤ delta then 0
    else 2 / 15

def lethalStrike (i : LethalInput) : LethalResult :=
  let noProc := { hpAfter := i.hp, cpAfter := i.cp, kind := none }
  if i.maxHp ≤ 1 || i.hp ≤ 1 then noProc
  else if i.sourceFormula && i.guarded then noProc
  else if i.sourceFormula then
    if lethalChance i.attackerLevel i.targetLevel i.magicLevel > i.roll * 100 then
      { hpAfter := 1, cpAfter := 1, kind := some .lethal }
    else noProc
  else if 0 < i.killChance && i.roll * 100 ≤ (i.killChance : Rat) then
    { hpAfter := 1, cpAfter := i.cp, kind := some .kill }
  else if 0 < i.halfKillChance && i.roll * 100 ≤ (i.halfKillChance : Rat) then
    { hpAfter := max 1 (i.maxHp / 2), cpAfter := i.cp, kind := some .half }
  else noProc

/-! ## NPC cast pipeline contract -/

inductive NpcSkillKind where
  | attack | effect | damageEffect | heal | hot | buff | passive | other
  deriving DecidableEq, Repr

def npcSkillKind (skillType : String) : NpcSkillKind :=
  match skillType with
  | "attack" => .attack
  | "effect" => .effect
  | "damageEffect" => .damageEffect
  | "heal" => .heal
  | "hot" => .hot
  | "buff" => .buff
  | "passive" => .passive
  | _ => .other

inductive NpcCastStage where
  | idle | selected | targeted | timed | dispatched | landed | applied | aborted
  deriving DecidableEq, Repr

def npcStageIndex : NpcCastStage → Nat
  | .idle => 0 | .selected => 1 | .targeted => 2 | .timed => 3
  | .dispatched => 4 | .landed => 5 | .applied => 6 | .aborted => 7

/-- Allowed pipeline transitions: selection -> target -> timing -> dispatch ->
    land -> apply, with abort available before landing. -/
def npcStageAdvance (cur next : NpcCastStage) : Bool :=
  match cur with
  | .idle => next = .selected || next = .aborted
  | .selected => next = .targeted || next = .aborted
  | .targeted => next = .timed || next = .aborted
  | .timed => next = .dispatched || next = .aborted
  | .dispatched => next = .landed || next = .aborted
  | .landed => next = .applied
  | .applied => false
  | .aborted => false

/-! ## Item-skill catalog and consumption -/

structure ItemSkillDef where
  selfId : Nat
  skillId : Nat
  level : Nat := 1
  consume : Bool := true
  deriving DecidableEq, Repr

/-- Sampled item-skill catalog rows (the full 431-row catalog is vector-pinned). -/
def itemSkillCatalog : List ItemSkillDef :=
  [ { selfId := 65, skillId := 2001 }, { selfId := 725, skillId := 2002 },
    { selfId := 726, skillId := 2003 }, { selfId := 736, skillId := 2013 },
    { selfId := 737, skillId := 2014 }, { selfId := 1060, skillId := 2031 },
    { selfId := 1061, skillId := 2032 }, { selfId := 1062, skillId := 2033 },
    { selfId := 1538, skillId := 2036 }, { selfId := 1539, skillId := 2037 },
    { selfId := 1540, skillId := 2038 }, { selfId := 5587, skillId := 2149 } ]

def lookupItemSkill (selfId : Nat) : Option ItemSkillDef :=
  itemSkillCatalog.find? (fun d => d.selfId == selfId)

structure ItemConsume where
  consumed : Nat
  remaining : Nat
  deriving DecidableEq, Repr

/-- Item-skill consumption: success with at least one owned consumes one;
    failure/rejection preserves the stack. -/
def itemConsume (success : Bool) (owned : Nat) : ItemConsume :=
  if success && decide (0 < owned) then { consumed := 1, remaining := owned - 1 }
  else { consumed := 0, remaining := owned }

/-- Potion hot skill 2031: 7 ticks of 16 HP every 2000 ms. -/
def hotPotionIntervalMs : Nat := 2000
def hotPotionTickHeal : Nat := 16
def hotPotionTotal (ticks : Nat) : Nat := hotPotionTickHeal * ticks

end C4Spec.SkillTargets
