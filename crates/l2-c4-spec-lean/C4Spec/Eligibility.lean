import C4Spec.Rewards

/-! # Chronicle 4 kill-reward and quest-credit eligibility specification

Clean-room model of the deterministic eligibility filters shared by kill
rewards and quest kill credit (pre-cutover `NpcDied.js`, `QuestService.js`):

* v2.1 canonical kill EXP/SP reward range is strict 3-D Euclidean:
  `dx^2 + dy^2 + dz^2 < 1500^2` (constant 1500 squared) for the killer and
  each eligible party member; the frozen runtime still uses the 2-D 2500
  radius (documented divergence, clean-core follow-up);
* party quest kill credit keeps its separate 2-D 2500 radius and 400 height
  gate (`|z - npc.z| <= 400`); quest-credit vectors are unchanged;
* `rewardLevel` remains max(participant levels, killer/owner level) as pool
  metadata; v2.1 gap factors apply per member AFTER the share split
  (`Party.postShareExp/postShareSp`);
* the rewarded set (`exp > 0 || sp > 0`) gates quests that declare
  `partyKillCredit`: non-rewarded party members receive only quests without
  that flag;
* a quest-spawned NPC (`ownerId > 0`) credits the eligible owner participant
  on the same floor, otherwise only the killer when the killer is the owner.

The exact floating-point distance/order and runtime `QuestService` call graph
are pinned by oracle vectors and runtime tests; no floating-point distance
proof is claimed. -/

namespace C4Spec.Eligibility

/-- v2.1 canonical kill-reward radius: strict 3-D `< 1500^2`. -/
def partyRewardRadius : Rat := 1500

/-- Separate party quest-credit radius kept at 2-D 2500 (quest vectors
unchanged; not shared with the v2.1 1500 3-D kill-reward range). -/
def questCreditRadius : Rat := 2500

/-- `NpcDied.PARTY_QUEST_MAX_HEIGHT_DIFFERENCE`: party quest-credit height gap. -/
def partyQuestHeight : Rat := 400

/-- A kill contributes EXP/SP only when the NPC is attackable and the killer is
    living in-world inside the reward radius. -/
def killRewardEligible (attackable alive inWorld inRange : Bool) : Bool :=
  attackable && alive && inWorld && inRange

/-- Strict 3-D distance admission: `dx^2 + dy^2 + dz^2 < 1500^2`. -/
def withinKillRange (dx dy dz : Rat) : Bool :=
  decide (dx * dx + dy * dy + dz * dz < partyRewardRadius * partyRewardRadius)

/-- Separate 2-D quest-credit distance admission: `dx^2 + dy^2 <= 2500^2`
(kept at 2500; quest vectors unchanged). -/
def withinQuestRange (dx dy : Rat) : Bool :=
  decide (dx * dx + dy * dy ≤ questCreditRadius * questCreditRadius)

/-- `rewardLevel = max(participant levels..., killer level)` (pool metadata;
    v2.1 level-gap factors are applied per member after the share split). -/
def rewardLevel (participantLevels : List Nat) (killerLevel : Nat) : Nat :=
  participantLevels.foldr max killerLevel

/-- Party quest-credit floor check: `|actorZ - npcZ| <= 400`. -/
def withinQuestHeight (actorZ npcZ : Int) : Bool :=
  decide ((actorZ - npcZ).natAbs ≤ 400)

/-- `QuestService.isEligiblePartyMember`: in-world, alive, not leaving,
    within quest range, within the kill height and not a bot session. -/
def partyQuestEligible (inWorld alive notLeaving inRange inHeight isBot : Bool) : Bool :=
  inWorld && alive && notLeaving && inRange && inHeight && !isBot

/-- `partyKillCredit` delivery filter: a rewarded member receives all quests;
    an unrewarded member receives only quests without `partyKillCredit`. -/
def partyKillCreditRecipient (rewarded questRequiresPartyCredit : Bool) : Bool :=
  rewarded || !questRequiresPartyCredit

/-- `NpcDied.questRecipient`: quest-spawned NPCs credit an eligible owner
    participant on the same floor, otherwise only the killer when it is the
    owner; an ordinary NPC credits the killer. -/
def questSpawnRecipient (ownerId killerId : Nat) (ownerEligible killerIsOwner : Bool) : Option Nat :=
  if ownerId = 0 then some killerId
  else if ownerEligible then some ownerId
  else if killerIsOwner then some ownerId
  else none

end C4Spec.Eligibility
