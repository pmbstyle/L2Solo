import C4Spec.Rewards
import C4Spec.Rounding

/-! # Chronicle 4 summon, servitor and pet/cubic specification

Clean-room model of the D3b summon rules from pre-cutover SummonItems.js,
PetRuntime.js, CubicControl.js and the item-skill catalog:

* servitor: summon definition catalog (mp/item costs), validation gates
  (template, no active summon, item available, cubic rejected), control action
  opcode map (follow/stop/move/unsummon/attack/summon-skill range), phase
  transitions for follow/stop/move/unsummon and control availability;
* pet/cubic: cubic slot count max(1, mastery + 1), cubic skill id table and buff
  durations, pet item-skill mapping (none) and pet stat row count.

The full summon catalog (35 skill ids), pet stats table (972 rows) and packet/
timer wiring are vector/runtime-pinned (issues 344/331); no native pet/cubic
implementation exists. -/

namespace C4Spec.Summons

structure SummonDef where
  skillId : Nat
  name : String
  mp : Nat
  itemId : Nat
  itemCount : Nat
  power : Nat := 1
  deriving DecidableEq, Repr

/-- Sampled servitor summon rows (the full 35-id catalog is vector-pinned). -/
def summonDefs : List SummonDef :=
  [ { skillId := 1111, name := "Summon Kat the Cat", mp := 39, itemId := 1458, itemCount := 3 },
    { skillId := 1129, name := "Summon Reanimated Man", mp := 78, itemId := 1459, itemCount := 2 },
    { skillId := 1276, name := "Summon Kai the Cat", mp := 70, itemId := 1459, itemCount := 1 },
    { skillId := 1277, name := "Summon Unicorn Merrow", mp := 70, itemId := 1459, itemCount := 1 },
    { skillId := 1278, name := "Summon Soulless", mp := 70, itemId := 1459, itemCount := 1 },
    { skillId := 1334, name := "Summon Cursed Man", mp := 103, itemId := 1459, itemCount := 1 } ]

def lookupSummon (skillId : Nat) : Option SummonDef :=
  summonDefs.find? (fun d => d.skillId == skillId)

/-- Summon validation gate: template exists, no active summon, item cost
    available, and cubic summoning is rejected. -/
def validateSummon (hasTemplate activeSummon itemOk isCubic : Bool) : Bool :=
  hasTemplate && !activeSummon && itemOk && !isCubic

/-- Servitor control opcodes by action name. -/
def controlOpcodes : String → List Nat
  | "follow" => [15, 21]
  | "stop" => [17, 23]
  | "move" => [52]
  | "unsummon" => [53, 54]
  | _ => []

def summonSkillActionRange : List Nat := [32, 48, 1000, 1017]

/-- Attack mode is not portable to the native server. -/
def summonAttackModePortable : Bool := false

inductive ServitorPhase where
  | absent | active | following | stopped
  deriving DecidableEq, Repr

/-- Control action transition; no-op from absent and for unknown actions. -/
def applyAction (phase : ServitorPhase) (action : String) : ServitorPhase :=
  match phase with
  | .absent => .absent
  | _ =>
      match action with
      | "follow" => .following
      | "stop" => .stopped
      | "unsummon" => .absent
      | _ => phase

def actionKnown (action : String) : Bool :=
  action == "follow" || action == "stop" || action == "move" ||
    action == "unsummon" || action == "attack" || action == "summon-skill"

def controlEnabled (phase : ServitorPhase) (action : String) : Bool :=
  phase != .absent && actionKnown action

/-! ## Pet and cubic -/

/-- Cubic slots: max(1, mastery143Level + 1). -/
def cubicSlots (mastery143Level : Nat) : Nat :=
  max 1 (mastery143Level + 1)

/-- Cubic skill ids per cubic type (1..8). -/
def cubicSkillIds : List (Nat × List Nat) :=
  [ (1, [4049]), (2, [4050]), (3, [4051]), (4, [4052]),
    (5, [4053, 4054, 4055]), (6, [4164]), (7, [4165]), (8, [4166]) ]

def cubicSkillsFor (cubicType : Nat) : List Nat :=
  match cubicSkillIds.find? (fun p => p.1 == cubicType) with
  | some p => p.2
  | none => []

/-- Cubic buff duration in ms (0 for damage/instant cubics 1-3). -/
def cubicBuffMs : Nat → Nat
  | 1 => 0 | 2 => 0 | 3 => 0 | 4 => 30000 | 5 => 120000 | 6 => 120000
  | 7 => 15000 | 8 => 9000 | _ => 0

/-- Pet item-skill mapping for the audited pet items (all none in C4 data). -/
def petItemSkill (selfId : Nat) : Option Nat :=
  match selfId with
  | 2046 | 2048 | 2063 | 2101 | 2102 | 2180 | 2188 | 2189 => none
  | _ => none

def petItemSkillIds : List Nat := [2046, 2048, 2063, 2101, 2102, 2180, 2188, 2189]

end C4Spec.Summons
