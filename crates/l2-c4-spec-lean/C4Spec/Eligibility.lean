import C4Spec.Rewards

/-! # Chronicle 4 kill-reward and quest-credit eligibility specification

Clean-room model of the deterministic eligibility filters shared by kill
rewards and quest kill credit (pre-cutover `NpcDied.js`, `QuestService.js`):

* kill rewards require an attackable NPC, a living in-world killer and party
  members within the 2-D `PARTY_REWARD_RADIUS` (2500) of the corpse;
* `rewardLevel` is `max(participant levels, killer/owner level)`;
* party quest credit requires an eligible in-world, living, non-leaving,
  non-bot member within 2500 and within the C4 party-kill height difference
  (`|z - npc.z| <= 400`);
* the rewarded set (`exp > 0 || sp > 0`) gates quests that declare
  `partyKillCredit`: non-rewarded party members receive only quests without
  that flag;
* a quest-spawned NPC (`ownerId > 0`) credits the eligible owner participant
  on the same floor, otherwise only the killer when the killer is the owner.

The squared-distance comparison, bot-session/leaving flags, party roster order
and the runtime `QuestService` call graph are pinned by oracle vectors and
runtime tests; no floating-point distance proof is claimed. -/

namespace C4Spec.Eligibility

/-- `NpcDied.PARTY_REWARD_RADIUS`: 2-D kill-reward and quest-credit radius. -/
def partyRewardRadius : Rat := 2500

/-- `NpcDied.PARTY_QUEST_MAX_HEIGHT_DIFFERENCE`: party quest-credit height gap. -/
def partyQuestHeight : Rat := 400

/-- A kill contributes EXP/SP only when the NPC is attackable and the killer is
    living in-world inside the reward radius. -/
def killRewardEligible (attackable alive inWorld inRange : Bool) : Bool :=
  attackable && alive && inWorld && inRange

/-- 2-D distance admission (`Math.hypot(dx, dy) <= 2500`). -/
def withinKillRange (dx dy : Rat) : Bool :=
  decide (dx * dx + dy * dy ≤ partyRewardRadius * partyRewardRadius)

/-- `rewardLevel = max(participant levels..., killer level)`. -/
def rewardLevel (participantLevels : List Nat) (killerLevel : Nat) : Nat :=
  participantLevels.foldr max killerLevel

/-- Party quest-credit floor check: `|actorZ - npcZ| <= 400`. -/
def withinQuestHeight (actorZ npcZ : Int) : Bool :=
  decide ((actorZ - npcZ).natAbs ≤ 400)

/-- `QuestService.isEligiblePartyMember`: in-world, alive, not leaving,
    within reward range, within the kill height and not a bot session. -/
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
