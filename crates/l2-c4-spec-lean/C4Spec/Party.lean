import C4Spec.Rewards

/-! # Chronicle 4 party reward specification (reference model v2.1)

Clean-room exact-rational/integer model of the internal provisional canonical C4
party EXP/SP rules established by the internal reference review (four-build cross-check; entries 2-9 publicly corroborated by the C3.06 patch note and the High Five pre-change table) and lead v2.1 decision:

* 10-entry bonus table index 0..9 = [1.0, 1.0, 1.3, 1.39, 1.5, 1.54, 1.58,
  1.63, 1.67, 1.72]; bonus index = max(0, eligibleCount - lowLevelCount), where
  lowLevelCount counts eligible members with maxLevel - level >= 20; low-level
  members remain in sum(level^2) and receive shares/remainder units;
* eligibleCount in 1..9 -> bonus = partyExprate * table[idx]; empty eligible
  list or eligibleCount > 9 -> bonus exactly 1.0 (no partyExprate factor);
* poolExp = (partyDamage/totalDamage) * baseExp (bonus NOT included in pool);
  same for SP; raw share = pool * bonus * (level^2 / sum(level^2)); member
  share = trunc(raw); remainder target = trunc(pool) (before bonus); remainder
  units = max(0, target - sum(trunc)) distributed one unit at a time to
  rand() % eligibleCount (EXP and SP independently, explicit deterministic
  rolls in vectors); with bonus > 1 truncated shares can exceed target, so
  remainder is 0;
* strict 3-D reward eligibility is distance^2 < 1500^2 (in Eligibility.lean);
  quest kill-credit 2500/400 and pet reward radius remain separate policy;
* post-share per-member order: gap divisor 1.2^(clamp(memberLevel-killedLevel,
  0,78)-5) for gaps > 5, overhit multiplier min(1.25, 1+overkill/maxHp)
  EXP-only, expRate/spRate and the shared EXP/EXPSP expMul on EXP and SP,
  nested truncations (overhit never applies to SP).

Public C4 supports the 1500 range, level^2 shares and the >=20 exclusion
concept; the official C3.06 patch note corroborates entries 2-8
(30/39/50/54/58/63/67%) and the High Five pre-change table corroborates entries
2-9 including 1.72 (72%). L2 Classic (+10..+100% -> 1.1..2.0) and High Five
(+10..+120% -> 1.1..1.5, 2.0, 2.1, 2.2) use different tables. No-cutoff and
truncation+random-remainder remain internal-only and pin the canonical model;
Lisvus/pre-cutover JS 1.71 and Mobius 1.67 are recorded emulator divergences
(see knownDivergences). The frozen runtime remains on the 1.71/2500/cutoff
model until the clean-core follow-up. -/

namespace C4Spec.Party

/-- Party bonus table in percent, index 0..9:
1.0, 1.0, 1.3, 1.39, 1.5, 1.54, 1.58, 1.63, 1.67, 1.72. -/
def partyBonusPct : Nat → Nat
  | 0 => 100
  | 1 => 100
  | 2 => 130
  | 3 => 139
  | 4 => 150
  | 5 => 154
  | 6 => 158
  | 7 => 163
  | 8 => 167
  | _ => 172

/-- Count-based bonus without partyexprate (lowLevelCount = 0, count 0..9).
Counts above 9 fall back to exactly 1.0; count 0 also 1.0. -/
def partyBonus (count : Nat) : Rat :=
  if count = 0 ∨ 9 < count then 1 else (partyBonusPct count : Rat) / 100

/-- Count-based bonus with partyexprate: only counts 1..9 apply the table and
partyexprate; empty/above-9 fall back to exactly 1.0 without partyexprate. -/
def partyBonusWithRate (count : Nat) (partyExprate : Rat) : Rat :=
  if count = 0 ∨ 9 < count then 1 else partyExprate * ((partyBonusPct count : Rat) / 100)

/-- `normalizedLevel`: levels below 1 behave as 1. -/
def normalizedLevel (level : Nat) : Nat := Nat.max 1 level

/-- Squared-level share weight. -/
def levelWeight (level : Nat) : Nat :=
  normalizedLevel level * normalizedLevel level

/-- Level at a list index, defaulting to 0 (normalized to 1) past the end. -/
def levelAt (levels : List Nat) (index : Nat) : Nat := levels.getD index 0

def levelWeightAt (levels : List Nat) (index : Nat) : Nat :=
  levelWeight (levelAt levels index)

/-- Sum of squared-level weights over all participant positions (low-level
members are NOT removed from the denominator). -/
def weightTotal (levels : List Nat) : Nat :=
  ((List.range levels.length).map (levelWeightAt levels)).sum

/-- Highest normalized level in the roster (0 for an empty roster). -/
def maxLevelIn (levels : List Nat) : Nat :=
  levels.foldr (fun l acc => Nat.max (normalizedLevel l) acc) 0

/-- Number of eligible members at least 20 levels below the highest member.
These members are excluded from the bonus count only and still receive shares
and remainder units. -/
def lowLevelCount (levels : List Nat) : Nat :=
  (levels.filter (fun l => decide (20 ≤ maxLevelIn levels - normalizedLevel l))).length

/-- Bonus table index: max(0, eligibleCount - lowLevelCount). -/
def bonusIndex (levels : List Nat) : Nat :=
  Nat.max 0 (levels.length - lowLevelCount levels)

/-- Roster-level party bonus with partyexprate: empty or >9 eligible members
fall back to exactly 1.0 (no partyexprate); otherwise partyexprate * table[idx]. -/
def partyBonusForLevels (levels : List Nat) (partyExprate : Rat) : Rat :=
  if levels.length = 0 ∨ 9 < levels.length then 1
  else partyExprate * ((partyBonusPct (bonusIndex levels) : Rat) / 100)

/-- Truncation toward zero for nonnegative rationals: `floor(x)`. -/
def truncRat (x : Rat) : Nat := Int.toNat (Rat.floor x)

/-- Pool before bonus: `(partyDamage / totalDamage) * base` (0 if totalDamage 0). -/
def rewardPool (base : Rat) (partyDamage totalDamage : Nat) : Rat :=
  if totalDamage = 0 then 0 else base * (partyDamage : Rat) / (totalDamage : Rat)

/-- One member's raw share: pool * bonus * (level^2 / sum(level^2)). -/
def rawShare (levels : List Nat) (pool : Rat) (partyExprate : Rat) (index : Nat) : Rat :=
  pool * partyBonusForLevels levels partyExprate *
    ((levelWeightAt levels index : Rat) / (weightTotal levels : Rat))

/-- Per-member truncated raw shares. -/
def truncShares (levels : List Nat) (pool : Rat) (partyExprate : Rat) : List Nat :=
  (List.range levels.length).map (fun i => truncRat (rawShare levels pool partyExprate i))

/-- Remainder units: max(0, trunc(pool) - sum(truncShares)) (pool BEFORE bonus).
With bonus > 1 truncated shares can already exceed the target, yielding 0. -/
def remainderCount (pool : Rat) (shares : List Nat) : Nat :=
  let target := truncRat pool
  let total := shares.sum
  if target > total then target - total else 0

/-- Add one unit at list index `idx` (no-op past the end). -/
def addOneAt (idx : Nat) : List Nat → List Nat
  | [] => []
  | x :: xs => if idx = 0 then (x + 1) :: xs else x :: addOneAt (idx - 1) xs

/-- Apply an ordered list of one-unit picks (each pick is an index). -/
def applyPicks (picks : List Nat) : List Nat → List Nat
  | acc => picks.foldl (fun a idx => addOneAt idx a) acc

/-- Deterministic remainder distribution: step k picks index `rolls[k] % members`. -/
def distributeRemainder (members rem : Nat) (rolls : List Nat) (base : List Nat) : List Nat :=
  if members = 0 then base
  else
    let picks := (List.range rem).map (fun k => (rolls.getD k 0) % members)
    applyPicks picks base

/-- Full deterministic share allocation: truncated shares plus remainder units. -/
def allocateShares (levels : List Nat) (pool : Rat) (partyExprate : Rat)
    (rolls : List Nat) : List Nat :=
  let base := truncShares levels pool partyExprate
  let rem := remainderCount pool base
  distributeRemainder levels.length rem rolls base

/-- Post-share gap divisor: `1.2^(clamp(memberLevel-killedLevel,0,78)-5)` for
gaps above 5, otherwise 1. -/
def gapDivisor (memberLevel killedLevel : Nat) : Rat :=
  let gap := Nat.min 78 (if killedLevel ≤ memberLevel then memberLevel - killedLevel else 0)
  if gap ≤ 5 then 1 else (6 / 5 : Rat) ^ (gap - 5)

/-- Overhit multiplier for EXP: `min(1.25, 1 + overkill/maxHp)` when eligible
and inputs are positive, otherwise 1. -/
def overhitMultiplier (eligible : Bool) (overkill maxHp : Rat) : Rat :=
  if eligible && (0 : Rat) < maxHp && (0 : Rat) < overkill then
    min (1 + overkill / maxHp) (5 / 4)
  else 1

/-- Nested-truncation post-share EXP: gap divisor, overhit (EXP-only), expRate,
per-member expMul. -/
def postShareExp (share : Nat) (memberLevel killedLevel : Nat) (overhitEligible : Bool)
    (overkill maxHp expRate expMul : Rat) : Nat :=
  let gapped := truncRat ((share : Rat) / gapDivisor memberLevel killedLevel)
  let overhit := truncRat ((gapped : Rat) * overhitMultiplier overhitEligible overkill maxHp)
  let rated := truncRat ((overhit : Rat) * expRate)
  truncRat ((rated : Rat) * expMul)

/-- Nested-truncation post-share SP: gap divisor, no overhit, spRate, then the
shared EXP/EXPSP expMul (canonical EXP+SP; overhit never applies to SP). -/
def postShareSp (share : Nat) (memberLevel killedLevel : Nat) (spRate expMul : Rat) : Nat :=
  let gapped := truncRat ((share : Rat) / gapDivisor memberLevel killedLevel)
  let rated := truncRat ((gapped : Rat) * spRate)
  truncRat ((rated : Rat) * expMul)

-- ## Party reward scope (`party.group_scope`)

/-- C4 EXP/SP reward sharing scope: the attacker party roster only. Command
channel members never enter the bonus table, low-level count or shares. -/
def rewardScopeLevels (partyLevels _channelLevels : List Nat) : List Nat := partyLevels

def scopeBonus (partyLevels channelLevels : List Nat) (partyExprate : Rat) : Rat :=
  partyBonusForLevels (rewardScopeLevels partyLevels channelLevels) partyExprate

def scopeLowLevelCount (partyLevels channelLevels : List Nat) : Nat :=
  lowLevelCount (rewardScopeLevels partyLevels channelLevels)

def scopeBonusIndex (partyLevels channelLevels : List Nat) : Nat :=
  bonusIndex (rewardScopeLevels partyLevels channelLevels)

def scopeWeightTotal (partyLevels channelLevels : List Nat) : Nat :=
  weightTotal (rewardScopeLevels partyLevels channelLevels)

def scopeRawShare (partyLevels channelLevels : List Nat) (pool : Rat) (partyExprate : Rat)
    (index : Nat) : Rat :=
  rawShare (rewardScopeLevels partyLevels channelLevels) pool partyExprate index

def scopeAllocateShares (partyLevels channelLevels : List Nat) (pool : Rat)
    (partyExprate : Rat) (rolls : List Nat) : List Nat :=
  allocateShares (rewardScopeLevels partyLevels channelLevels) pool partyExprate rolls

/-- Kill kind for the reward-scope model: raid-boss kills use the ordinary
attackable-kill party pipeline. -/
inductive RewardNpcKind where
  | ordinary
  | raidBoss
  deriving Repr, DecidableEq

/-- Levels participating in a kill's party pipeline: the attacker party roster
only, for both ordinary NPCs and raid bosses. -/
def rewardPipelineLevels (_kind : RewardNpcKind) (partyLevels channelLevels : List Nat) :
    List Nat :=
  rewardScopeLevels partyLevels channelLevels

/-- Weight assigned to command-channel entries: zero (they neither reach the
party bonus table, low-level count nor share weights). -/
def commandChannelWeight (channelLevels : List Nat) : Nat :=
  (channelLevels.map (fun _ => 0)).sum

end C4Spec.Party
