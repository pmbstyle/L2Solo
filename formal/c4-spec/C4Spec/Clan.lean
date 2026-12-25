import C4Spec.Rewards
import C4Spec.DeathPenalty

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
* `warDeclarationAllowed` is the shared directed declaration predicate (leader/
  privilege, level 3+, not self/ally/dissolving, fewer than 30 outgoing
  declarations; member-count checks live in `warRefusalCheck`);
  `warCanWage` is the 15-member minimum. Internal provisional canonical
  (DEC-14, four-build cross-check): both declarer and target require level 3+
  and 15+ members; the target member minimum is waived only for a return
  declaration (the target already declared war on the declarer); the admin
  member-count switch can disable the 15-member check.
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

/-- Wall-clock clan join cooldown: 5 days (120 real hours) in milliseconds (pre-C5 C4). -/
def joinCooldownMs : Nat := 432000000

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
15-member minimum is applied by `warRefusalCheck` (admin-switch gated) for both
clans, with only a return-declaration target waiver. -/
def warDeclarationAllowed (sameClan sameAllied dissolving hasPrivilege : Bool)
    (declarerLevel targetLevel outgoingCount : Nat) : Bool :=
  !sameClan && !sameAllied && !dissolving && hasPrivilege &&
  (3 ≤ declarerLevel && 3 ≤ targetLevel) && outgoingCount < 30

/-- Declaration roster minimum: at least 15 members (both sides by default). -/
def warCanWage (members : Nat) : Bool := 15 ≤ members

/-- D6 quartering input: a death is quartered on an outgoing declaration from the
killer's clan, whether or not the victim's clan declared back. -/
def outgoingDeclarationQuarters (outgoing : Bool) : Bool := outgoing

/-! ## Clan lifecycle: creation, invitation, exit, dissolve, level-up, title/crest

These exact integer/boolean models transcribe the ordered predicates and state
transitions of the pinned pre-cutover JS reference (`ClanService.js`,
`ClanInviteService.js`, `RequestWithdrawPledge.js`, `RequestOustPledgeMember.js`,
`NpcBypasses/Clan.js`). Host database writes, packet broadcasts and wall-clock
reads are unmodeled side effects; their ordering is reflected by the predicate
order below. -/

/-- Member limit with the host `NaN`/absent sentinel: `none -> 40`, matching the
JS/Rust fall-through while keeping every integer level explicit. -/
def memberLimitOpt : Option Int → Nat
  | none => 40
  | some level => memberLimit level

/-- A clan's member count is below its C4 limit; the leader counts. -/
def underMemberLimit (level : Int) (members : Nat) : Bool :=
  decide (members < memberLimit level)

/-- Wall-clock join-cooldown expiry written when a member is removed at `now`. -/
def joinExpiryAfterRemoval (now : Int) : Int := now + (joinCooldownMs : Int)

/-- A join/create cooldown with expiry `expiry` is active at `now` iff `now < expiry`. -/
def joinCooldownActive (expiry now : Int) : Bool := decide (now < expiry)

/-- Remaining real-time cooldown in milliseconds (clamped at zero). -/
def joinCooldownRemaining (expiry now : Int) : Int := max 0 (expiry - now)

/-- Cooldown expiry after a successful join/create. -/
def joinExpiryAfterSuccess : Int := 0

/-- Ordered clan-creation result codes; the name errors precede every other check,
matching `ClanService.canCreate`. -/
inductive CreateCode
  | ok | nameTooShort | nameTooLong | nameInvalid | levelTooLow | alreadyInClan
  | createCooldown | joinCooldown | nameExists
  deriving DecidableEq, Repr

/-! ## Name normalization (runtime `normalize_name`) -/

/-- Code units trimmed by the runtime `normalize_name` (`l2-clan-core::rules`): Rust
`char::is_whitespace()` / Unicode `White_Space` plus the BOM `U+FEFF`. This is the
ECMAScript `trim()` set plus `U+0085` NEL, which Rust trims but JS `String.prototype.trim`
does not (documented JS/runtime divergence for `clan.name_validation`). The name is
`isRuntimeWhitespace` because the model follows the runtime Rust predicate, not JS trim. -/
def isRuntimeWhitespace (c : Nat) : Bool :=
  c = 0x09 || c = 0x0A || c = 0x0B || c = 0x0C || c = 0x0D || c = 0x20 || c = 0xA0 ||
  c = 0x1680 || c = 0x0085 || (0x2000 ≤ c && c ≤ 0x200A) || c = 0x2028 || c = 0x2029 ||
  c = 0x202F || c = 0x205F || c = 0x3000 || c = 0xFEFF

def trimFront : List Nat → List Nat
  | [] => []
  | c :: rest => if isRuntimeWhitespace c then trimFront rest else c :: rest

def trimBack (units : List Nat) : List Nat := (trimFront units.reverse).reverse

/-- Runtime `normalize_name` over UTF-16 code units (Rust trim set; JS trim differs only
for `U+0085` NEL, see `isRuntimeWhitespace`). -/
def normalizeName (units : List Nat) : List Nat := trimBack (trimFront units)

/-- First failing clan-name check (`name_too_short`, `name_too_long`, `name_invalid`). -/
def nameCheck (units : List Nat) : CreateCode :=
  if units.length < 2 then .nameTooShort
  else if 16 < units.length then .nameTooLong
  else if !nameCharsValid units then .nameInvalid
  else .ok

/-- Full ordered creation predicate: trimmed/validated name, level >= 10, current clan,
create/join cooldowns, case-insensitive uniqueness. The name is normalized first, matching
`ClanService.canCreate` (JS trim / Rust `validate_clan_name`), so padded/BOM names validate
and are stored trimmed. -/
def createCheck (units : List Nat) (level : Int) (clanId : Int) (createExpiry joinExpiry now : Int)
    (nameUnique : Bool) : CreateCode :=
  let normalized := normalizeName units
  if nameCheck normalized ≠ .ok then nameCheck normalized
  else if level < 10 then .levelTooLow
  else if clanId ≠ 0 then .alreadyInClan
  else if now < createExpiry then .createCooldown
  else if now < joinExpiry then .joinCooldown
  else if !nameUnique then .nameExists
  else .ok

/-- Boolean creation admission corresponding to `createCheck = .ok`; validates the
normalized name. -/
def createAllowed (units : List Nat) (level : Int) (clanId : Int) (createExpiry joinExpiry now : Int)
    (nameUnique : Bool) : Bool :=
  nameValid (normalizeName units) && decide (10 ≤ level) && decide (clanId = 0) &&
  decide (createExpiry ≤ now) && decide (joinExpiry ≤ now) && nameUnique

/-- Initial state of a newly created clan: level 0, leader with all privileges and
cleared create/join expiries. -/
structure InitialClanState where
  level : Nat
  leaderPrivileges : Nat
  joinExpiry : Int
  createExpiry : Int
  deriving DecidableEq, Repr

def initialClanState : InitialClanState :=
  { level := 0, leaderPrivileges := cpAll, joinExpiry := 0, createExpiry := 0 }

/-- Ordered privilege-change result codes (`ClanService.setPrivileges`). -/
inductive PrivilegeCode
  | ok | notAuthorized | cannotChangeSelf | notMember | invalidPrivileges
  deriving DecidableEq, Repr

/-- Full privilege-change gate: leader only, not self, same-clan target, non-negative
integer (`raw = none` represents a non-integer/NaN argument) masked with `CP_ALL`.
Encoding note for missing targets: the direct service rejects a missing/offline target as
`not_authorized` before this gate (`!targetActor` path in `ClanService.setPrivileges`), and
the `RequestPledgePower` action-2/3 handler rejects it as `not_authorized` first via
`isSameClanMember`; `targetMember = false` therefore models an existing other-clan target
(`not_member`). Do not map a missing target to `targetMember = false` when encoding
handler/reference outcomes. -/
def setPrivilegesCheck (isLeader targetSelf targetMember : Bool) (raw : Option Int) : PrivilegeCode :=
  if !isLeader then .notAuthorized
  else if targetSelf then .cannotChangeSelf
  else if !targetMember then .notMember
  else match raw with
    | none => .invalidPrivileges
    | some value => if value < 0 then .invalidPrivileges else .ok

/-- Privilege value stored on success: `raw & CP_ALL` = `raw mod 2048`. -/
def setPrivilegesValue (isLeader targetSelf targetMember : Bool) (raw : Option Int) : Option Nat :=
  if setPrivilegesCheck isLeader targetSelf targetMember raw = .ok then
    match raw with
    | none => none
    | some value => some (value.toNat % 2048)
  else none

/-- `RequestPledgePower` protocol actions 1 (show own), 2 (show target), 3 (set). -/
inductive PledgePowerAction | showSelf | showTarget | setPrivileges
  deriving DecidableEq, Repr

def pledgePowerActionOf (action : Nat) : Option PledgePowerAction :=
  if action = 1 then some .showSelf
  else if action = 2 then some .showTarget
  else if action = 3 then some .setPrivileges
  else none

/-- `RequestPledgePower` gate: action 1 needs a clan; actions 2/3 are leader-only and
require a same-clan target member. -/
def pledgePowerAllowed (inClan : Bool) (action : Nat) (isLeader sameClanMember : Bool) : Bool :=
  if !inClan then false
  else match pledgePowerActionOf action with
    | some .showSelf => true
    | some .showTarget => isLeader && sameClanMember
    | some .setPrivileges => isLeader && sameClanMember
    | none => false

/-- Ordered invitation result codes (`ClanService.canInvite`). -/
inductive InviteCode
  | ok | noClan | noPrivilege | invalidTarget | clanInviteCooldown
  | targetHasClan | targetJoinCooldown | clanFull
  deriving DecidableEq, Repr

/-- Full ordered invitation predicate. C4/Lisvus target penalties (clan invite
cooldown, target clan, target join cooldown) precede the capacity check. -/
def inviteCheck (inClan : Bool) (privileges : Nat) (targetExists targetSelf : Bool)
    (clanInvitePenalty : Int) (targetClanId : Int) (targetJoinExpiry : Int)
    (memberCount : Nat) (clanLevel : Int) (now : Int) : InviteCode :=
  if !inClan then .noClan
  else if !bitSet privileges cpJoinClan then .noPrivilege
  else if !targetExists || targetSelf then .invalidTarget
  else if now < clanInvitePenalty then .clanInviteCooldown
  else if targetClanId ≠ 0 then .targetHasClan
  else if now < targetJoinExpiry then .targetJoinCooldown
  else if memberLimit clanLevel ≤ memberCount then .clanFull
  else .ok

/-- Boolean invitation admission corresponding to `inviteCheck = .ok`. -/
def inviteAllowed (inClan : Bool) (privileges : Nat) (targetExists targetSelf : Bool)
    (clanInvitePenalty : Int) (targetClanId : Int) (targetJoinExpiry : Int)
    (memberCount : Nat) (clanLevel : Int) (now : Int) : Bool :=
  inClan && bitSet privileges cpJoinClan && targetExists && !targetSelf &&
  decide (clanInvitePenalty ≤ now) && decide (targetClanId = 0) &&
  decide (targetJoinExpiry ≤ now) && decide (memberCount < memberLimit clanLevel)

/-- Ordered invite-acceptance result codes (`ClanInviteService.accept` revalidating
through `canInvite`). -/
inductive AcceptCode
  | ok | missingInvite | declined | noClan | noPrivilege | invalidTarget
  | clanInviteCooldown | targetHasClan | targetJoinCooldown | clanFull
  deriving DecidableEq, Repr

/-- Acceptance/commit revalidation: pending invite first, then decline, then the
inviter's clan/privilege, target state and capacity. -/
def acceptCheck (inviteValid : Bool) (answer : Nat) (inviterInClan : Bool)
    (inviterPrivileges : Nat) (targetClanless targetSelf : Bool)
    (clanInvitePenalty : Int) (targetJoinExpiry : Int) (memberCount : Nat)
    (clanLevel : Int) (now : Int) : AcceptCode :=
  if !inviteValid then .missingInvite
  else if answer = 0 then .declined
  else if !inviterInClan then .noClan
  else if !bitSet inviterPrivileges cpJoinClan then .noPrivilege
  else if targetSelf then .invalidTarget
  else if now < clanInvitePenalty then .clanInviteCooldown
  else if !targetClanless then .targetHasClan
  else if now < targetJoinExpiry then .targetJoinCooldown
  else if memberLimit clanLevel ≤ memberCount then .clanFull
  else .ok

/-- Boolean acceptance admission corresponding to `acceptCheck = .ok`. -/
def acceptAllowed (inviteValid : Bool) (answer : Nat) (inviterInClan : Bool)
    (inviterPrivileges : Nat) (targetClanless targetSelf : Bool)
    (clanInvitePenalty : Int) (targetJoinExpiry : Int) (memberCount : Nat)
    (clanLevel : Int) (now : Int) : Bool :=
  inviteValid && answer ≠ 0 && inviterInClan && bitSet inviterPrivileges cpJoinClan &&
  !targetSelf && decide (clanInvitePenalty ≤ now) && targetClanless &&
  decide (targetJoinExpiry ≤ now) && decide (memberCount < memberLimit clanLevel)

/-- Member row fields touched by leave, oust, dissolve and title operations. The
title is modelled as its UTF-16 code-unit list (`[]` is empty). -/
structure MemberRecord where
  clanId : Nat
  privileges : Nat
  title : List Nat
  joinExpiry : Int
  createExpiry : Int
  deriving DecidableEq, Repr

/-- Ordered leave/oust result codes. -/
inductive ExitCode
  | ok | noClan | notAuthorized | notMember | leaderCannotLeave
  deriving DecidableEq, Repr

/-- Voluntary leave: any non-leader member may leave; the leader must dissolve. -/
def leaveCheck (inClan isLeader : Bool) : ExitCode :=
  if !inClan then .noClan
  else if isLeader then .leaderCannotLeave
  else .ok

/-- Oust by name: leader only, target must exist, cannot target self; an offline
target is not distinguished (offline members may be ousted). -/
def oustCheck (inClan isLeader targetFound targetSelf : Bool) : ExitCode :=
  if !inClan || !isLeader then .notAuthorized
  else if !targetFound then .notMember
  else if targetSelf then .leaderCannotLeave
  else .ok

/-- State after removing a member at `now`: clan/privileges/title cleared and the
24h join cooldown written. -/
def removedMember (now : Int) (m : MemberRecord) : MemberRecord :=
  { m with clanId := 0, privileges := 0, title := [], joinExpiry := joinExpiryAfterRemoval now }

/-- Member row initialised on a successful invite acceptance/join: privileges 0 and both
expiries cleared. -/
def joinedMember (clanId : Nat) (m : MemberRecord) : MemberRecord :=
  { m with clanId := clanId, privileges := 0, title := [], joinExpiry := 0, createExpiry := 0 }

/-- Autopilot/bot answer selection before revalidation (`ClanInviteService.accept`):
non-autopilot sessions answer yes by default; autopilot sessions auto-accept only when the
`joinClan` permission is granted and the character is not leaving, otherwise auto-decline.
The selected answer still goes through the same `acceptCheck`/`acceptCommit` path.
Scope note: this models the default when `options.answer` is `undefined`; an explicit
`options.answer` supplied by the caller overrides the autopilot default in the pre-cutover
JS (`answer = allowedToJoin && (options.answer === undefined ? 1 : Number(options.answer))`),
so caller-supplied answers must be passed directly to `acceptCheck` rather than through
`autoAnswer`. -/
def autoAnswer (playerAutopilot joinClanAllowed characterLeaving : Bool) : Nat :=
  if !playerAutopilot || (joinClanAllowed && !characterLeaving) then 1 else 0

/-- Commit result carrying the consumed pending-invite state and the joined member row. -/
structure AcceptCommitResult where
  pending : Bool
  member : Option MemberRecord
  deriving DecidableEq, Repr

/-- Accept/commit transition: the pending invite is single-use and consumed on every
outcome; only `answer = 1` while a pending invite exists (`acceptCheck = .ok`) admits the
initialised member row. -/
def acceptCommit (code : AcceptCode) (clanId : Nat) (pending : Bool) (m : MemberRecord) :
    AcceptCommitResult :=
  if pending && code = .ok then
    { pending := false, member := some (joinedMember clanId m) }
  else
    { pending := false, member := none }

/-- Apply a leave/oust decision; rejection leaves the member row unchanged. -/
def applyExit (code : ExitCode) (now : Int) (m : MemberRecord) : Option MemberRecord :=
  if code = .ok then some (removedMember now m) else none

/-- Ordered dissolve result codes. -/
inductive DissolveCode
  | ok | noClan | notLeader | hallOwnedOrBid | alreadyDissolving
  deriving DecidableEq, Repr

/-- C4 pending clan dissolution window: 7 days in milliseconds. -/
def dissolvePendingMs : Nat := 604800000

/-- C4 leader clan-creation cooldown after initiating dissolution: 10 days in milliseconds. -/
def clanCreatePenaltyMs : Nat := 864000000

/-- `(dissolvingExpiry, leaderCreateExpiry) = (now + 7d, now + 10d)` when dissolution starts. -/
def dissolveExpiries (now : Int) : Int × Int :=
  (now + (dissolvePendingMs : Int), now + (clanCreatePenaltyMs : Int))

/-- Only the leader may dissolve, only while the clan neither owns nor bids on a clan hall,
and only when dissolution is not already pending (`dissolvingExpiryTime > 0`). -/
def dissolveCheck (inClan isLeader hallOwnedOrBid alreadyDissolving : Bool) : DissolveCode :=
  if !inClan then .noClan
  else if !isLeader then .notLeader
  else if hallOwnedOrBid then .hallOwnedOrBid
  else if alreadyDissolving then .alreadyDissolving
  else .ok

/-- Member state after finalization of a 7-day pending dissolve: clan/privileges/title/joinExpiry
are cleared while `createExpiry` is preserved so the leader's 10-day create cooldown survives. -/
def dissolvedMember (m : MemberRecord) : MemberRecord :=
  { m with clanId := 0, privileges := 0, title := [], joinExpiry := 0 }

/-- Minimal world state for dissolve invariants. -/
structure ClanWorld where
  clanExists : Bool
  nameTaken : Bool
  members : List MemberRecord
  hallOwnedOrBid : Bool
  deriving DecidableEq, Repr

/-- Apply dissolve to the world: the clan row is removed, the name becomes reusable,
all members are cleared and hall state is dropped; rejected dissolves are no-ops. -/
def dissolveWorld (code : DissolveCode) (w : ClanWorld) : ClanWorld :=
  if code = .ok then
    { clanExists := false, nameTaken := false, members := w.members.map dissolvedMember,
      hallOwnedOrBid := false }
  else w

/-- Ordered clan level-up result codes (`NpcBypasses/Clan.js` `levelUp` and
`spendLevelCost`). -/
inductive LevelUpCode
  | ok | notLeader | clanDissolving | maxLevel | insufficientSp | insufficientAdena
  | missingProofItem
  deriving DecidableEq, Repr

/-- Leader rank/SP/Adena/proof-item state for a level-up attempt. `heldProof` is
the proof item held for the current step (or `none`). -/
structure LevelUpState where
  level : Nat
  sp : Nat
  adena : Nat
  heldProof : Option Nat
  deriving DecidableEq, Repr

/-- Boolean level-up admission: leader, not dissolving, below the level-5 cap,
enough SP/Adena and the required proof item present. -/
def levelUpAllowed (isLeader dissolving : Bool) (st : LevelUpState) : Bool :=
  isLeader && !dissolving && st.level < 5 &&
  decide (levelSp st.level ≤ st.sp) && decide (levelAdena st.level ≤ st.adena) &&
  (match levelProofItem st.level with
   | none => true
   | some item => st.heldProof = some item)

/-- Ordered level-up check: leader, dissolving, cap, SP, Adena, proof item. -/
def levelUpCheck (isLeader dissolving : Bool) (st : LevelUpState) : LevelUpCode :=
  if !isLeader then .notLeader
  else if dissolving then .clanDissolving
  else if 5 ≤ st.level then .maxLevel
  else if st.sp < levelSp st.level then .insufficientSp
  else if st.adena < levelAdena st.level then .insufficientAdena
  else match levelProofItem st.level with
    | none => .ok
    | some item => if st.heldProof = some item then .ok else .missingProofItem

/-- Atomic level-up transition: on success SP/Adena are deducted exactly once and
the proof item is consumed; on failure no partial spend is produced (`none`). -/
def levelUp (isLeader dissolving : Bool) (st : LevelUpState) : Option LevelUpState :=
  if levelUpAllowed isLeader dissolving st then
    some { level := st.level + 1,
           sp := st.sp - levelSp st.level,
           adena := st.adena - levelAdena st.level,
           heldProof := match levelProofItem st.level with
                        | none => st.heldProof
                        | some _ => none }
  else none

/-- Ordered title result codes (`ClanService.setMemberTitle`). -/
inductive TitleCode
  | ok | noClan | noPrivilege | levelTooLow | notMember | titleTooLong
  deriving DecidableEq, Repr

/-- Title gate: `CP_CL_GIVE_TITLE`, clan level >= 3, same-clan target, UTF-16 title
length <= 32. -/
def titleCheck (inClan : Bool) (privileges : Nat) (clanLevel : Nat) (targetInClan : Bool)
    (titleUnits : List Nat) : TitleCode :=
  if !inClan then .noClan
  else if !bitSet privileges cpGiveTitle then .noPrivilege
  else if clanLevel < 3 then .levelTooLow
  else if !targetInClan then .notMember
  else if 32 < titleUnits.length then .titleTooLong
  else .ok

/-- Boolean title admission corresponding to `titleCheck = .ok`. -/
def titleAllowed (inClan : Bool) (privileges : Nat) (clanLevel : Nat) (targetInClan : Bool)
    (titleUnits : List Nat) : Bool :=
  inClan && bitSet privileges cpGiveTitle && decide (3 ≤ clanLevel) && targetInClan &&
  decide (titleUnits.length ≤ 32)

/-- Ordered crest result codes (`ClanService.setSmallCrest`). `deleted` is the
empty-payload clear accepted at any clan level. -/
inductive CrestCode
  | ok | deleted | noClan | noPrivilege | clanDissolving | crestTooLarge | levelTooLow
  deriving DecidableEq, Repr

/-- Crest gate: `CP_CL_MANAGE_CREST`, not dissolving; an empty payload clears the
crest, otherwise the payload is <= 3072 bytes and the clan level is >= 3. -/
def crestCheck (inClan : Bool) (privileges : Nat) (dissolving : Bool) (clanLevel : Nat)
    (byteLen : Nat) : CrestCode :=
  if !inClan then .noClan
  else if !bitSet privileges cpManageCrest then .noPrivilege
  else if dissolving then .clanDissolving
  else if byteLen = 0 then .deleted
  else if 3072 < byteLen then .crestTooLarge
  else if clanLevel < 3 then .levelTooLow
  else .ok

/-- Boolean non-empty crest admission corresponding to `crestCheck = .ok`. -/
def crestAllowed (inClan : Bool) (privileges : Nat) (dissolving : Bool) (clanLevel : Nat)
    (byteLen : Nat) : Bool :=
  inClan && bitSet privileges cpManageCrest && !dissolving && byteLen ≠ 0 &&
  decide (byteLen ≤ 3072) && decide (3 ≤ clanLevel)

/-- Boolean empty-crest clear admission corresponding to `crestCheck = .deleted`. -/
def crestClearAllowed (inClan : Bool) (privileges : Nat) (dissolving : Bool) (byteLen : Nat) : Bool :=
  inClan && bitSet privileges cpManageCrest && !dissolving && byteLen = 0

/-- Stored crest ids live in the high range `0x10000000..=0x7fffffff`. -/
def crestIdMin : Nat := 0x10000000
def crestIdMax : Nat := 0x7fffffff

def crestIdInHighRange (id : Nat) : Bool := decide (crestIdMin ≤ id && id ≤ crestIdMax)

/-- Legacy clan-crest BMP payloads are at least 54 bytes and start with `BM`. -/
def isLegacyBmpPayload (bytes : List Nat) : Bool :=
  decide (54 ≤ bytes.length) &&
  (match bytes with
   | 0x42 :: 0x4d :: _ => true
   | _ => false)

/-- Client crest delivery: legacy BMP payloads are handed to the native DXT1
encoder; every other payload (including an empty clear) passes through byte-exact. -/
def crestClientData (encode : List Nat → List Nat) (bytes : List Nat) : List Nat :=
  if isLegacyBmpPayload bytes then encode bytes else bytes

/-! ## Clan-war declaration order and directed state model -/

def warMinLevel : Nat := 3
def warMinMembers : Nat := 15
def warMaxDeclarations : Nat := 30
def warClanWarPrivilege : Nat := 1024

/-- Clan facts used by the directed war-declaration kernel. -/
structure WarClanRef where
  id : Nat
  level : Nat
  members : Nat
  allyId : Nat
  dissolving : Bool
  deriving DecidableEq, Repr

/-- Ordered war-declaration result codes (Rust `war_declaration` kernel order plus
the requester privilege). -/
inductive WarCode
  | ok | clanNotFound | ownClan | sameAlliance | clanDissolving | clanLevel
  | clanMembers | warLimit
  deriving DecidableEq, Repr

/-- Per-clan refusal conditions shared by the declarer, the target and `canWage`:
dissolving, level < 3, and (when the member-count condition is enabled) fewer
than 15 members. -/
def warRefusalCheck (clan : WarClanRef) (requireMembers : Bool) : Option WarCode :=
  if clan.dissolving then some .clanDissolving
  else if clan.level < warMinLevel then some .clanLevel
  else if requireMembers && clan.members < warMinMembers then some .clanMembers
  else none

/-- Ordered war-declaration kernel under the internal provisional C4 canon
(DEC-14): existence, self, same non-zero alliance, declarer refusal (level < 3,
or members < 15 when the member-count condition is enabled), target refusal
(level < 3, or members < 15 when the member-count condition is enabled and the
target is not replying to a declaration from the declarer), then the
30-outgoing-declaration limit. `memberCountEnabled` models the admin switch
(default enabled); `replying` is the return-declaration exception and waives
only the target member minimum. -/
def warDeclarationCheck (clan target : Option WarClanRef) (outgoingCount : Nat)
    (memberCountEnabled replying : Bool) : WarCode :=
  match clan, target with
  | none, _ => .clanNotFound
  | _, none => .clanNotFound
  | some c, some t =>
    if c.id = t.id then .ownClan
    else if sameAlliance c.allyId t.allyId then .sameAlliance
    else match warRefusalCheck c memberCountEnabled with
      | some code => code
      | none => match warRefusalCheck t (memberCountEnabled && !replying) with
        | some code => code
        | none => if outgoingCount < warMaxDeclarations then .ok else .warLimit

/-- Boolean form of the war-declaration kernel predicate corresponding to
`warDeclarationCheck = .ok`. -/
def warDeclarationAllowedState (clan target : Option WarClanRef) (outgoingCount : Nat)
    (memberCountEnabled replying : Bool) : Bool :=
  match clan, target with
  | some c, some t =>
    c.id ≠ t.id && !sameAlliance c.allyId t.allyId &&
    (warRefusalCheck c memberCountEnabled).isNone &&
    (warRefusalCheck t (memberCountEnabled && !replying)).isNone &&
    outgoingCount < warMaxDeclarations
  | _, _ => false

/-- Requester authorization: clan leader or the `CP_CL_CLAN_WAR` privilege. -/
def warPrivilegeOk (isLeader : Bool) (privileges : Nat) : Bool :=
  isLeader || bitSet privileges warClanWarPrivilege

/-- Full declaration permission (DEC-14 canon): privilege plus kernel `ok`;
`memberCountEnabled` models the admin member-count switch (default true) and
`replying` is the return-declaration target member waiver. -/
def warDeclarePermitted (clan target : Option WarClanRef) (outgoingCount : Nat)
    (isLeader : Bool) (privileges : Nat) (memberCountEnabled replying : Bool) : Bool :=
  warPrivilegeOk isLeader privileges &&
  warDeclarationCheck clan target outgoingCount memberCountEnabled replying = .ok

/-- Directed declaration state: per directed pair `(from, to)` an optional active
revision, plus the append-only declaration history. A `none` entry is neutral; a
declaration is active while the entry is `some revision`. -/
structure WarState where
  decl : Nat → Nat → Option Nat
  history : List (Nat × Nat)

/-- Declarations are valid ids: positive safe integers; 0 is the empty clan id. -/
def warValidId (id : Nat) : Bool := 0 < id

/-- Initial war state: no declarations and empty history. -/
def emptyWarState : WarState := { decl := fun _ _ => none, history := [] }

/-- Latest revision of a directed pair (`0` when neutral). -/
def pairRevision (store : WarState) (src dst : Nat) : Nat :=
  (store.decl src dst).getD 0

/-- Whether an active directed declaration `from -> to` exists. -/
def warDeclActive (store : WarState) (src dst : Nat) : Bool :=
  (store.decl src dst).isSome

/-- Declare `from -> to`: set the directed entry active with revision one above the
previous revision for that pair and append the pair to the history. -/
def warDeclare (store : WarState) (src dst : Nat) : WarState :=
  { decl := fun x y => if x = src ∧ y = dst then some (pairRevision store src dst + 1) else store.decl x y,
    history := store.history ++ [(src, dst)] }

/-- Withdraw/stop one directed side, leaving the opposite direction untouched. -/
def warWithdraw (store : WarState) (src dst : Nat) : WarState :=
  { store with decl := fun x y => if x = src ∧ y = dst then none else store.decl x y }

/-- Dissolving/removing a clan closes every declaration incident to it. -/
def warCloseClan (store : WarState) (clanId : Nat) : WarState :=
  { store with decl := fun x y => if x = clanId ∨ y = clanId then none else store.decl x y }

/-- Viewer-relative relation label from the directed active state (mutual label
requires both directed sides active). -/
def warStateRelation (store : WarState) (viewer other : Nat) : String :=
  warRelationName (warDeclActive store viewer other) (warDeclActive store other viewer)

/-- Viewer-relative relation revision = max of the two directed revisions. -/
def warStateRevision (store : WarState) (viewer other : Nat) : Nat :=
  warRevision (pairRevision store viewer other) (pairRevision store other viewer)

/-- D6 quartering contribution: a death is quartered when the killer and victim
clans are at war in either direction (enemy/war relation), or on a Seven Signs
festival death. Same-clan/alliance friendship is not war; the directive check
is intentionally either-direction (outgoing || incoming). -/
def quarteringInput (outgoing incoming festival : Bool) : Bool :=
  outgoing || incoming || festival

/-- Auto-sale/clan-war timing policy carrier for the parameterized expiry and
redeclaration predicates. Internal provisional canonical (DEC-15, four-build
cross-check): the observed server war timer is 24h (`warTimeoutSec` = 86400 s;
reference DB timeout-end status with 24h comment) with no 5-day server-enforced cooldown;
public C4 client strings 245/247/628 and guides intend a 5-day re-declaration
cooldown (`publicRedeclareCooldownSec` = 432000 s), recorded as a public
divergence. `autoExpiry`, `durationMs` and `redeclareCooldownMs` remain caller
parameters for policy; pre-cutover JS never expires declarations and bot timers
are simulation policy. -/
structure WarTiming where
  autoExpiry : Bool
  durationMs : Nat
  redeclareCooldownMs : Nat
  deriving DecidableEq, Repr

/-- Internal provisional canonical observed war timeout: 24 hours in seconds. -/
def warTimeoutSec : Nat := 86400

/-- Observed war timeout in milliseconds (24h). -/
def warTimeoutMs : Nat := warTimeoutSec * 1000

/-- Public/client-intended re-declaration cooldown: 5 days in seconds
(client strings 245/247/628 and guides; recorded public divergence). -/
def publicRedeclareCooldownSec : Nat := 432000

/-- A finite war started at `start` has expired at `now` only when automatic expiry
is enabled and `start + durationMs <= now`; with `autoExpiry = false` declarations
persist until withdrawn. -/
def warExpired (timing : WarTiming) (start now : Nat) : Bool :=
  timing.autoExpiry && start + timing.durationMs ≤ now

/-- Redeclaration after a withdrawal at `withdrawnAt` is allowed once the policy
cooldown has elapsed (`redeclareCooldownMs = 0` allows immediate redeclaration). -/
def redeclareAllowed (timing : WarTiming) (withdrawnAt now : Nat) : Bool :=
  withdrawnAt + timing.redeclareCooldownMs ≤ now

/-! ## Alliance identity and relation predicates -/

/-- Identity fields carried on the clan record (`allyId/allyName/allyCrestId`). -/
structure ClanIdentity where
  allyId : Nat
  allyName : String
  allyCrestId : Nat
  deriving DecidableEq, Repr

def identityFields : List String := ["allyId", "allyName", "allyCrestId"]

/-- `normalizeClan` preserves the three ally identity fields. -/
def normalizeIdentity (c : ClanIdentity) : ClanIdentity :=
  { allyId := c.allyId, allyName := c.allyName, allyCrestId := c.allyCrestId }

/-- A member clan counts as a castle clan when it owns a castle directly or its
alliance contains a clan that owns a castle. -/
def isCastleClan (allianceClans : List Nat) (castleOwnerClanId memberClanId : Nat) : Bool :=
  memberClanId = castleOwnerClanId ||
  (allianceClans.contains memberClanId && allianceClans.contains castleOwnerClanId)

/-- Seven Signs castle/ally Dawn restriction: with castle rules enabled and rank >= 2,
a castle clan must join Dawn; all other clans may choose either side. -/
def castleClanDawnOnly (castleRules : Bool) (rank : Nat) (castleClan : Bool) (side : Nat) : Bool :=
  if castleRules && 2 ≤ rank && castleClan then side = 2 else true

/-! ## Name normalization (`String.prototype.trim`), level-cost table and quartering bridge -/

/-- Normalize then validate a clan name, returning the stored (trimmed) code units or the
first error code `name_too_short` / `name_too_long` / `name_invalid`. -/
def validateName (units : List Nat) : Except String (List Nat) :=
  let normalized := normalizeName units
  if normalized.length < 2 then .error "name_too_short"
  else if 16 < normalized.length then .error "name_too_long"
  else if !nameCharsValid normalized then .error "name_invalid"
  else .ok normalized

/-- Resolve the attacking clan for a death: summons/pets use their owner's clan. -/
def resolveKillerClan (isSummon : Bool) (killerClan summonerClan : Nat) : Nat :=
  if isSummon then summonerClan else killerClan

/-- D6 quartering predicate: the resolved killer clan and the victim clan are at
war in either direction (enemy/war relation), or the death is a Seven Signs
festival death. A one-sided outgoing or incoming declaration both quarter; the
other threat tests (real-enemy relation or victim flags) are supplied by the D1
death context. -/
def quarteringForDeath (isSummon : Bool) (killerClan summonerClan victimClan : Nat)
    (festival : Bool) (store : WarState) : Bool :=
  let killer := resolveKillerClan isSummon killerClan summonerClan
  quarteringInput (warDeclActive store killer victimClan)
    (warDeclActive store victimClan killer) festival

/-- D6 -> D1 handoff: the `clanWar`/`festival` fields of `DeathPenaltyContext`.
`DeathPenaltyContext.quarterPenalty` is `clanWar || festival` (D1 owns the penalty
formula and no-penalty priority). -/
def deathPenaltyContextOf (isSummon : Bool) (killerClan summonerClan victimClan : Nat)
    (festival : Bool) (store : WarState) : C4Spec.DeathPenalty.DeathPenaltyContext :=
  let killer := resolveKillerClan isSummon killerClan summonerClan
  { clanWar := warDeclActive store killer victimClan || warDeclActive store victimClan killer,
    festival := festival }

/-- ASCII lower-case mapping used for case-insensitive clan-name uniqueness. -/
def asciiLower (c : Nat) : Nat := if 65 ≤ c && c ≤ 90 then c + 32 else c

def lowerUnits (units : List Nat) : List Nat := units.map asciiLower

/-- Case-insensitive clan-name equality (`findByName` lookup): both names are normalized
and ASCII-lowercased, matching `ClanService.findByName` (trim + lower-case compare). -/
def namesEqualCI (a b : List Nat) : Bool :=
  decide (lowerUnits (normalizeName a) = lowerUnits (normalizeName b))

end C4Spec.Clan
