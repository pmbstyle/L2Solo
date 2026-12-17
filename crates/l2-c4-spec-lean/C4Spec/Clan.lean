import C4Spec.Rewards

/-! # Chronicle 4 clan, clan-war and alliance specification

Clean-room integer/boolean model of the C4 clan membership, privilege, level-cost and
clan-war declaration/relation rules, transcribed from the pinned pre-cutover L2Solo
JS reference (`ClanRules.js`, `ClanService.js`, `ClanWarRules.js`, `CLAN_WARS.md`).

* `memberLimit` is the C4 member-limit table by clan level (10/15/20/30/40).
* `levelSp`/`levelAdena`/`levelProofItem` encode the five-step clan level-up cost
  table up to the C4 level-5 cap.
* `nameValid` is the 2..16 ASCII-alphanumeric clan-name rule (UTF-16 code-unit
  length; the JS `trim()` normalization is a host string step).
* `warBits` is the viewer-relative clan-war contribution to `RelationChanged`:
  `0x10000` for a declaration from the viewer's perspective, plus `0x08000` for a
  mutual war; `0x04000` is never set by the war contribution.
* `warDeclarationAllowed` is the directed declaration predicate (leader/privilege,
  level 3+, not self/ally/dissolving, fewer than 30 outgoing declarations);
  `warCanWage` is the autonomous 15-member minimum; manual player declarations
  have no member minimum in the L2Solo reference (recorded authority question).
* `outgoingDeclarationQuarters` exposes the D6 input to the proven D1 quartering
  rule: only an outgoing declaration from the killer's clan is required.

The runtime wiring and the 24h join-cooldown writes are tracked by the D6 gaps;
the pure Rust kernels `l2_clan_core::rules::{member_limit, validate_clan_name}` and
`l2_clan_core::clan_rules_ext::{war_relation, war_declaration, war_can_wage}` are
not Aeneas-refined, so this module is a model without refinement. -/

namespace C4Spec.Clan

/-- C4 member limit by clan level: `<=0 -> 10`, `1 -> 15`, `2 -> 20`, `3 -> 30`,
`>=4 -> 40` (holes/NaN fall through to 40 in the JS/Rust table). -/
def memberLimit (level : Int) : Nat :=
  if level ≤ 0 then 10 else if level = 1 then 15 else if level = 2 then 20
  else if level = 3 then 30 else 40

/-- Wall-clock clan join cooldown: 24 real hours in milliseconds. -/
def joinCooldownMs : Nat := 86400000

/-- C4 clan privilege bits. -/
def cpJoinClan : Nat := 1
def cpGiveTitle : Nat := 2
def cpViewWarehouse : Nat := 4
def cpManageCrest : Nat := 8
def cpChOpenDoor : Nat := 16
def cpCsOpenDoor : Nat := 128
def cpCsOtherRights : Nat := 256
def cpCsDismiss : Nat := 512
def cpClClanWar : Nat := 1024
def cpAll : Nat := 2047

/-- `raw & CP_ALL` for a non-negative privilege value equals `raw % 2048`. -/
def maskPrivileges (raw : Nat) : Nat := raw % 2048

/-- SP cost of raising a clan from `level` to `level + 1`; zero at/after the
level-5 cap. -/
def levelSp (level : Nat) : Nat :=
  match level with
  | 0 => 30000
  | 1 => 150000
  | 2 => 500000
  | 3 => 1400000
  | 4 => 3500000
  | _ => 0

/-- Optional Adena component of the level-up cost. -/
def levelAdena (level : Nat) : Nat :=
  match level with
  | 0 => 650000
  | 1 => 2500000
  | _ => 0

/-- Optional proof-item component of the level-up cost (1419/3874/3870). -/
def levelProofItem (level : Nat) : Option Nat :=
  match level with
  | 2 => some 1419
  | 3 => some 3874
  | 4 => some 3870
  | _ => none

def maxClanLevel : Nat := 5

/-- UTF-16 code-unit length rule for clan names: 2..16. -/
def nameLengthValid (units : Nat) : Bool := 2 ≤ units && units ≤ 16

/-- ASCII alphanumeric code-unit predicate (`A-Z`, `a-z`, `0-9`). -/
def asciiAlnum (c : Nat) : Bool :=
  (48 ≤ c && c ≤ 57) || (65 ≤ c && c ≤ 90) || (97 ≤ c && c ≤ 122)

def nameCharsValid (units : List Nat) : Bool := units.all asciiAlnum

def nameValid (units : List Nat) : Bool := nameLengthValid units.length && nameCharsValid units

/-- `RelationChanged` clan-war contribution bits. -/
def warDeclaredBit : Nat := 65536
def warMutualBit : Nat := 32768
def warNonDeclarationBit : Nat := 16384

/-- True when `bit` is set in `mask` (non-negative integers). -/
def bitSet (mask bit : Nat) : Bool := (mask / bit) % 2 == 1

/-- Viewer-relative war bits: outgoing declaration `0x10000`, mutual `0x18000`;
an incoming-only declaration contributes no bit from this viewer's perspective. -/
def warBits (outgoing incoming : Bool) : Nat :=
  (if outgoing then warDeclaredBit else 0) +
  (if outgoing && incoming then warMutualBit else 0)

/-- Directed declaration relation label. -/
def warRelationName (outgoing incoming : Bool) : String :=
  if outgoing && incoming then "mutual"
  else if outgoing then "outgoing"
  else if incoming then "incoming"
  else "neutral"

def warRevision (outRev inRev : Nat) : Nat := max outRev inRev

/-- Two clans are allied when both carry the same non-zero alliance id. -/
def sameAlliance (allyA allyB : Nat) : Bool := 0 < allyA && allyA = allyB

/-- C4 clan-war declaration predicate for the shared (non-member) checks. The
member minimum is a separate autonomous-only check (`warCanWage`). -/
def warDeclarationAllowed (sameClan sameAllied dissolving hasPrivilege : Bool)
    (declarerLevel targetLevel outgoingCount : Nat) : Bool :=
  !sameClan && !sameAllied && !dissolving && hasPrivilege &&
  (3 ≤ declarerLevel && 3 ≤ targetLevel) && outgoingCount < 30

/-- Autonomous declaration reply/roster minimum: at least 15 members. -/
def warCanWage (members : Nat) : Bool := 15 ≤ members

/-- D6 quartering input: a death is quartered on an outgoing declaration from the
killer's clan, whether or not the victim's clan declared back. -/
def outgoingDeclarationQuarters (outgoing : Bool) : Bool := outgoing

end C4Spec.Clan
