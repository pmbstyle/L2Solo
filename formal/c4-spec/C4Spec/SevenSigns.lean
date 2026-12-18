import C4Spec.Rewards
import C4Spec.Economy

/-! # Chronicle 4 Seven Signs specification

Clean-room integer/boolean model of the C4 Seven Signs rules from the pinned
pre-cutover L2Solo JS reference (`Events/SevenSigns/Rules.js`, `Status.js`,
`Festival.js`, `Dialog.js`, `data/World/c4_seven_signs.json`):

* period order `PREPARE -> COMPETE -> RESULTS -> VALIDATE -> PREPARE`, with the
  15-minute (or accelerated `min(15min, phase/20)`) preparation/result pause;
* stone values 3/5/10, contribution limit `credit = contribution + bonus` and
  `contribution + reward <= maxContribution`;
* team stone split `Math.round(500 * raw / (total or 1))`, festival points
  `[60, 70, 100, 120, 150]`, and seal-owner thresholds 10% to retain / 35% to
  change;
* join gates (COMPETE only, first class transfer rank >= 1, castle clan/ally
  Dawn-only, Dawn fee/certificate), VALIDATE winner gates for claim/convert and
  dungeon access, and `results`/`validate` market-open window;
* Strife seal tax ceilings (no owner 15, Dusk 5, Dawn 25) shared with
  `C4Spec.Economy.taxLimitPct`, Strife door-damage rounding, and the 300
  certificate-per-castle competition cap.

Timing/scheduling and host timezone selection remain tested-only vectors; the
persisted native state currently implements only a subset (issue 333). -/

namespace C4Spec.SevenSigns

open C4Spec.Rewards C4Spec.Economy

def NONE : Nat := 0
def DUSK : Nat := 1
def DAWN : Nat := 2
def PREPARE : Nat := 0
def COMPETE : Nat := 1
def RESULTS : Nat := 2
def VALIDATE : Nat := 3
def AVARICE : Nat := 1
def GNOSIS : Nat := 2
def STRIFE : Nat := 3

/-- Seal-stone AA value by item id (6360 blue 3, 6361 green 5, 6362 red 10). -/
def stoneValue (itemId : Nat) : Nat :=
  if itemId = 6360 then 3 else if itemId = 6361 then 5 else if itemId = 6362 then 10 else 0

def contributionReward (itemId count : Nat) : Nat := stoneValue itemId * count

def contributionAllowed (current reward limit : Nat) : Bool := current + reward ≤ limit

/-- `Math.round(500 * raw / total)` for non-negative integers (`total = 0` falls
back to divisor 1, so the result is 0). Exact half-up via `(1000*raw + total)/(2*total)`. -/
def stonesForTeam (raw total : Nat) : Nat :=
  if total = 0 then 0 else (1000 * raw + total) / (2 * total)

def ownerThreshold (oldWasWinner : Bool) : Nat := if oldWasWinner then 10 else 35

/-- Seal owner projected at COMPETE -> RESULTS: the winner owns a seal when its
vote share reaches 10% for a retained seal or 35% for a newly won seal. -/
def ownerForSeal (winner sealOwner oldOwner percent : Nat) : Nat :=
  if winner = 0 then 0
  else if sealOwner = 0 then 0
  else if ownerThreshold (oldOwner = winner) ≤ percent then winner else 0

def controls (period winner sealOwner : Nat) : Bool :=
  period = VALIDATE && winner ≠ 0 && sealOwner = winner

/-- Dungeon/chamber access: registered players only; open outside VALIDATE; in
VALIDATE a draw lets both registered teams in, otherwise the winning side must
control the seal. -/
def accessible (period winner sealOwner side : Nat) : Bool :=
  if side = 0 then false
  else if period ≠ VALIDATE then true
  else if winner = 0 then true
  else side = winner && controls period winner sealOwner

/-- Castle clan (owner or ally containing an owner) restriction by class rank. -/
def joinSideAllowed (side castleClan castleRules rank : Nat) : Bool :=
  if castleRules = 1 && 2 ≤ rank then (if castleClan = 1 then side = DAWN else true) else true

def joinAllowed (period existingSide side sealId rank castleClan castleRules : Nat) : Bool :=
  decide (period = COMPETE ∧ existingSide = 0 ∧ (side = DUSK ∨ side = DAWN) ∧
    (sealId = AVARICE ∨ sealId = GNOSIS ∨ sealId = STRIFE) ∧ 1 ≤ rank ∧
    joinSideAllowed side castleClan castleRules rank = true)

/-- Non-castle players pay the Dawn fee (certificate 6388 or Adena x dawnFee) only
when the configured fee is positive. -/
def dawnFeeApplies (side castleClan castleRules rank fee : Nat) : Bool :=
  side = DAWN && castleClan = 0 && castleRules = 1 && 2 ≤ rank && 0 < fee

/-- Claim gate: VALIDATE only when the requesting side matches the player's registered
side and is the winner. -/
def claimAllowed (period winner side playerSide : Nat) : Bool :=
  period = VALIDATE && winner ≠ 0 && side = winner && playerSide = side

def claimAward (credit bonus : Nat) : Nat := credit + bonus

def marketOpen (period : Nat) : Bool := period = RESULTS || period = VALIDATE

def cashAllowed (period count : Nat) : Bool :=
  marketOpen period && 0 < count && count ≤ 2147483647

/-- Strife seal ownership tax ceiling: no owner 15, Dusk 5, Dawn 25. -/
def strifeTaxLimit (ownerSide : Nat) : Nat :=
  if ownerSide = DAWN then 25 else if ownerSide = DUSK then 5 else 15

/-- Strife siege door damage `max(1, round(damage / 1.1))` for Dawn and
`max(1, round(damage / 0.8))` for Dusk; `strife = 0` leaves damage unchanged.
For natural damage this is exactly the half-up integer quotient `floor((20d + 11) / 22)`
(Dawn) and `floor((10d + 4) / 8)` (Dusk) of the rational formula. -/
def strifeDoorDamage (damage strife : Nat) : Nat :=
  if strife = DAWN then max 1 ((20 * damage + 11) / 22)
  else if strife = DUSK then max 1 ((10 * damage + 4) / 8)
  else max 1 damage

def certificateAllowed (period castleRules siegeActive issued : Nat) : Bool :=
  period = COMPETE && castleRules = 1 && siegeActive = 0 && issued + 10 ≤ 300

def festivalPoints : List Nat := [60, 70, 100, 120, 150]
def festivalFees : List Nat := [2700, 4500, 9000, 13500, 18000]
def bracketMaxLevels : List Nat := [31, 42, 53, 64, 99]

/-- Stone count for a festival fee paid in one stone colour (`fee / value`). -/
def stoneCountForFee (fee value : Nat) : Nat := if value = 0 then 0 else fee / value

/-- Phase pause: 15 minutes normally; in accelerated mode
`min(15min, phaseMinutes / 20)` (phaseMinutes = 0 means normal mode). -/
def pauseMs (phaseMinutes : Nat) : Nat :=
  if phaseMinutes = 0 then 900000 else min 900000 (phaseMinutes * 3000)

def nextPeriod (period : Nat) : Nat :=
  if period = PREPARE then COMPETE
  else if period = COMPETE then RESULTS
  else if period = RESULTS then VALIDATE
  else PREPARE

def potShare (pot members : Nat) : Nat := if members = 0 then 0 else pot / members

/-! ## Seven Signs player state, join, contribution, claim and cycle transitions -/

/-- Registered player state for a cycle (side/seal lock and contribution/credit fields). -/
structure SsPlayer where
  side : Nat
  sealId : Nat
  credit : Nat
  bonus : Nat
  count : Nat
  contribution : Nat
  deriving DecidableEq, Repr

def emptyPlayer : SsPlayer :=
  { side := 0, sealId := 0, credit := 0, bonus := 0, count := 0, contribution := 0 }

/-- Join transition (`Rules.join`): sets side/seal, resets contribution, and preserves
any previously carried credit/bonus/count (`{credit: 0, ...state.players[id], side, seal,
contribution: 0}`). Joining fresh (`emptyPlayer`) yields zeroed credit/bonus/count. -/
def joinedPlayer (existing : SsPlayer) (side sealId : Nat) : SsPlayer :=
  { existing with side := side, sealId := sealId, contribution := 0 }

/-- Ordered join rejection codes (`SevenSigns/Rules.join`). -/
inductive JoinCode
  | ok | wrongPeriod | alreadyJoined | invalidSide | invalidSeal | rankTooLow
  | castleDawnRequired
  deriving DecidableEq, Repr

/-- Ordered join gate: COMPETE only, no existing side, valid side/seal, first class transfer
rank >= 1, and a castle clan (with castleRules and rank >= 2) must join Dawn. -/
def joinCheck (period existingSide side sealId rank castleClan castleRules : Nat) : JoinCode :=
  if period ≠ COMPETE then .wrongPeriod
  else if existingSide ≠ 0 then .alreadyJoined
  else if side ≠ DUSK ∧ side ≠ DAWN then .invalidSide
  else if sealId ≠ AVARICE ∧ sealId ≠ GNOSIS ∧ sealId ≠ STRIFE then .invalidSeal
  else if rank < 1 then .rankTooLow
  else if castleRules = 1 ∧ 2 ≤ rank ∧ castleClan = 1 ∧ side ≠ DAWN then .castleDawnRequired
  else .ok

/-- Dawn fee payment items: non-castle Dawn joiners pay one certificate 6388 when held,
otherwise `57 x dawnFee` Adena; only when the configured fee is positive. -/
def dawnFeeItems (castleClan : Bool) (certificate : Bool) (fee : Nat) : List (Nat × Nat) :=
  if !castleClan && 0 < fee then (if certificate then [(6388, 1)] else [(57, fee)]) else []

/-- `amount()` validation: a positive whole number <= 2,147,483,647. -/
def amountValid (value : Nat) : Bool := decide (0 < value ∧ value ≤ 2147483647)

/-- A Seven Signs seal stone (6360 blue / 6361 green / 6362 red); unknown items have
value 0 and are rejected by the exchange. -/
def stoneValid (itemId : Nat) : Bool := decide (0 < stoneValue itemId)

/-- Contribute gate (`SevenSigns.Rules.exchange`, action contribute): COMPETE only, the
requesting side matches the player's registered non-zero side, the item is a seal stone,
count and reward (`value * count`) are positive safe i32 values, `contribution + reward`
stays within the configured limit, and `credit + reward` remains a positive i32 value
(`amount()` bounds in the reference). -/
def contributeAllowed (period : Nat) (p : SsPlayer) (side itemId count limit : Nat) : Bool :=
  decide (period = COMPETE) && decide (p.side = side ∧ side ≠ 0) &&
  stoneValid itemId && amountValid count && amountValid (contributionReward itemId count) &&
  contributionAllowed p.contribution (contributionReward itemId count) limit &&
  amountValid (p.credit + contributionReward itemId count)

/-- Contribute transition: count and both contribution and credit increase by the stone reward. -/
def applyContribute (itemId count : Nat) (p : SsPlayer) : SsPlayer :=
  { p with count := p.count + count,
           contribution := p.contribution + contributionReward itemId count,
           credit := p.credit + contributionReward itemId count }

/-- Convert reward in Ancient Adena: `value * count` (5575 x reward). -/
def convertReward (itemId count : Nat) : Nat := contributionReward itemId count

/-- Convert gate (`exchange`, action convert): the player's registered side matches the
requesting side and is the VALIDATE winner, the item is a seal stone, and count and reward are
positive safe i32 values; no contribution limit applies. -/
def convertAllowed (period winner : Nat) (p : SsPlayer) (side itemId count : Nat) : Bool :=
  decide (p.side = side ∧ side ≠ 0) && claimAllowed period winner side p.side &&
  stoneValid itemId && amountValid count && amountValid (convertReward itemId count)

/-- Claim payout: `credit + bonus` must be a positive value <= i32 max. -/
def claimPayout (credit bonus : Nat) : Option Nat :=
  let award := credit + bonus
  if 0 < award ∧ award ≤ 2147483647 then some award else none

/-- Claim transition: on success credit/bonus/count reset to 0 and the reward is granted. -/
def applyClaim (p : SsPlayer) : Option (SsPlayer × Nat) :=
  match claimPayout p.credit p.bonus with
  | none => none
  | some award => some ({ p with credit := 0, bonus := 0, count := 0 }, award)

/-- Mammon cash conversion (RESULTS/VALIDATE): take `n` AA 5575 and give `n` Adena 57. -/
def cashTake (n : Nat) : List (Nat × Nat) := [(5575, n)]
def cashGive (n : Nat) : List (Nat × Nat) := [(57, n)]

/-- Cycle carry-over: a player is retained into the next cycle iff credit or bonus is positive;
side/seal/contribution are reset, while credit, bonus and count are kept. -/
def carryPlayer (p : SsPlayer) : Option SsPlayer :=
  if 0 < p.credit ∨ 0 < p.bonus then
    some { side := 0, sealId := 0, credit := p.credit, bonus := p.bonus, count := p.count,
           contribution := 0 }
  else none

/-- VALIDATE -> PREPARE transition: increment cycle, clear winner and seal owners, carry
eligible players and clear records/certificates. -/
def advanceToPrepare (cycle _winner : Nat) (owners : List Nat) (players : List SsPlayer) :
    Nat × Nat × List Nat × List SsPlayer :=
  (cycle + 1, NONE, owners.map (fun _ => 0), players.filterMap carryPlayer)

/-- Minimal cycle state for the VALIDATE -> PREPARE reset. -/
structure CycleState where
  cycle : Nat
  period : Nat
  winner : Nat
  owners : List Nat
  players : List SsPlayer
  records : List (Option Nat)
  certificates : List Nat
  deriving DecidableEq, Repr

/-- VALIDATE -> PREPARE: increment cycle, reset winner/owners, carry players with credit or
bonus (side/seal reset, count kept) and clear records/best/certificates; other periods are
unchanged by this transition. -/
def advanceValidate (st : CycleState) : CycleState :=
  if st.period = VALIDATE then
    { cycle := st.cycle + 1, period := PREPARE, winner := NONE,
      owners := st.owners.map (fun _ => 0),
      players := st.players.filterMap carryPlayer, records := [], certificates := [] }
  else st

/-- Pot amount distributed to a festival team with `members` players (`floor(pot/members)` each). -/
def potDistributed (pot members : Nat) : Nat := potShare pot members * members

/-- Pot residual left after prize distribution (`pot - distributed`; `members = 0` keeps pot). -/
def potResidual (pot members : Nat) : Nat := pot - potDistributed pot members

/-! ## Standings, seals and winner derivation -/

def teamMembers (side : Nat) (players : List SsPlayer) : List SsPlayer :=
  players.filter (fun p => p.side = side)

def teamMembersCount (side : Nat) (players : List SsPlayer) : Nat :=
  (teamMembers side players).length

/-- Raw team contribution points: sum of `contribution` (stone count x value, not count). -/
def teamRaw (side : Nat) (players : List SsPlayer) : Nat :=
  ((teamMembers side players).map (fun p => p.contribution)).sum

def teamVotes (side sealId : Nat) (players : List SsPlayer) : Nat :=
  ((teamMembers side players).filter (fun p => p.sealId = sealId)).length

/-- Festival points for a side over the five bracket records (`none` = no settled record). -/
def festivalFor (side : Nat) (records : List (Option Nat)) : Nat :=
  (List.zip festivalPoints records).foldl
    (fun acc entry => match entry.2 with
      | some s => if s = side then acc + entry.1 else acc
      | none => acc) 0

/-- Percentage of a seal's votes: `round(100 * votes / members)` with `members = 0 -> 0`.
For non-negative integers, half-up rounding is the exact integer quotient
`(200 * votes + members) / (2 * members)` (the same half-up rule as `stonesForTeam`). -/
def percentForSeal (votes members : Nat) : Nat :=
  if members = 0 then 0 else (200 * votes + members) / (2 * members)

def percentFor (side sealId : Nat) (players : List SsPlayer) : Nat :=
  percentForSeal (teamVotes side sealId players) (teamMembersCount side players)

def winnerOf (duskTotal dawnTotal : Nat) : Nat :=
  if duskTotal = dawnTotal then NONE else if dawnTotal < duskTotal then DUSK else DAWN

structure TeamStanding where
  members : Nat
  raw : Nat
  festival : Nat
  stones : Nat
  total : Nat
  deriving DecidableEq, Repr

def standingsFor (side : Nat) (players : List SsPlayer) (records : List (Option Nat)) : TeamStanding :=
  let raw := teamRaw side players
  let totalRaw := teamRaw DUSK players + teamRaw DAWN players
  let festival := festivalFor side records
  let stones := stonesForTeam raw totalRaw
  { members := teamMembersCount side players, raw := raw, festival := festival,
    stones := stones, total := stones + festival }

def winnerFrom (players : List SsPlayer) (records : List (Option Nat)) : Nat :=
  winnerOf (standingsFor DUSK players records).total (standingsFor DAWN players records).total

/-! ## Dungeon access, certificates, strife, record item, priest blessing -/

/-- NPC interaction gate for Seven Signs dungeon/chamber NPCs: 8092/8112/8093/8094 are
always usable; 8111/8113 require the winning side plus Avarice control; 8126 requires
the winning side plus Gnosis control. -/
def dungeonNpcCanUse (npcId winner side : Nat) (controlsAvarice controlsGnosis : Bool) : Bool :=
  npcId = 8092 || npcId = 8112 || npcId = 8093 || npcId = 8094 ||
  ((npcId = 8111 || npcId = 8113) && winner ≠ 0 && side = winner && controlsAvarice) ||
  (npcId = 8126 && winner ≠ 0 && side = winner && controlsGnosis)

/-- `restrictDungeons=false` bypasses the VALIDATE access restriction. -/
def dungeonAccess (restrictDungeons : Bool) (period winner sealOwner side : Nat) : Bool :=
  !restrictDungeons || accessible period winner sealOwner side

/-- Certificate issue state (per-castle issued counter). -/
structure CertState where
  issued : Nat
  deriving DecidableEq, Repr

/-- Issue a certificate batch: +10 certificates for 10,000 Adena while the per-castle
cap (`issued + 10 <= 300`) is not exceeded; refusals leave the counter unchanged. -/
def applyCertificate (period castleRules siegeActive : Nat) (st : CertState) : CertState :=
  if certificateAllowed period castleRules siegeActive st.issued then
    { issued := st.issued + 10 }
  else st

def certificateTake : List (Nat × Nat) := [(57, 10000)]
def certificateGive : List (Nat × Nat) := [(6388, 10)]

/-- Strife ownership predicate: `owners[STRIFE] == winner` during VALIDATE. -/
def strifeActive (period winner strifeOwner : Nat) : Bool :=
  controls period winner strifeOwner

/-- Strife mercenary template ids by owning side (`20` entries: Dawn 12722-12731,
Dusk 12752-12761). -/
def strifeMercenaryIds (side : Nat) : List Nat :=
  if side = DAWN then [12722, 12723, 12724, 12725, 12726, 12727, 12728, 12729, 12730, 12731]
  else if side = DUSK then [12752, 12753, 12754, 12755, 12756, 12757, 12758, 12759, 12760, 12761]
  else []

/-- Black Marketeer of Mammon tables (7.1 data-invariant schema). -/
structure MammonStoreRow where
  product : Nat
  currency : Nat
  price : Nat
  deriving DecidableEq, Repr

structure TravelRow where
  name : String
  posX : Int
  posY : Int
  posZ : Int
  price : Nat
  deriving DecidableEq, Repr

/-- Smith/forge row: [to, from, count, currency, price]; upgrade weapon-exchange rows may
omit price/currency (`hasPrice = false`) and are free. -/
structure SmithRow where
  to : Nat
  fromId : Nat
  hasPrice : Bool
  currency : Nat
  price : Nat
  deriving DecidableEq, Repr

def smithRowValid (r : SmithRow) : Bool :=
  0 < r.to && 0 < r.fromId && r.to ≠ r.fromId &&
  (if r.hasPrice then r.currency = 5575 ∧ 0 < r.price else r.price = 0)

structure MammonTables where
  store : List MammonStoreRow
  merchantCount : Nat
  travel : List TravelRow
  unsealRows : List SmithRow
  upgradeRows : List SmithRow
  mercenaryCount : Nat
  deriving DecidableEq, Repr

def storeRowValid (r : MammonStoreRow) : Bool :=
  0 < r.product && r.currency = 5575 && 0 < r.price

/-- Data-integrity predicate for the Mammon tables: 28 store rows, 73 merchant trades,
14 travel destinations, 68 unseal rows, 3,033 upgrade rows and 20 mercenary templates,
with every row satisfying its schema (currency 5575, positive prices, [to, from] pairs). -/
def mammonTablesValid (t : MammonTables) : Bool :=
  t.store.length = 28 && t.merchantCount = 73 && t.travel.length = 14 &&
  t.unsealRows.length = 68 && t.upgradeRows.length = 3033 && t.mercenaryCount = 20 &&
  t.store.all storeRowValid && t.travel.all (fun r => decide (0 < r.price)) &&
  t.unsealRows.all (fun r => smithRowValid r && r.hasPrice) &&
  t.upgradeRows.all smithRowValid

/-- Mammon NPC usability (`Dialog.menu`/`canUse`): 8092 always, 8112 chamber exit,
8093/8094 bless/curse, 8111/8113 with winning side + Avarice control, 8126 with winning
side + Gnosis control. -/
def mammonNpcUsable (npcId winner side : Nat) (controlsAvarice controlsGnosis : Bool) : Bool :=
  npcId = 8092 || npcId = 8112 || npcId = 8093 || npcId = 8094 ||
  ((npcId = 8111 || npcId = 8113) && winner ≠ 0 && side = winner && controlsAvarice) ||
  (npcId = 8126 && winner ≠ 0 && side = winner && controlsGnosis)

/-- Store purchase count: 1..1000 per purchase. -/
def storePurchaseAllowed (count : Nat) : Bool := decide (0 < count ∧ count ≤ 1000)

/-- Forge held item and load context. -/
structure ForgeHeld where
  selfId : Nat
  enchantLevel : Nat
  equipped : Bool
  petLocked : Bool
  mass : Nat
  deriving DecidableEq, Repr

/-- Load gate: `currentLoad + targetMass - heldMass <= maxLoad`; `none` = unlimited. -/
def forgeLoadOk (currentLoad heldMass targetMass : Nat) (maxLoad : Option Nat) : Bool :=
  match maxLoad with
  | none => true
  | some limit =>
    decide ((currentLoad : Int) + (targetMass : Int) - (heldMass : Int) ≤ (limit : Int))

/-- Forge eligibility: held self id equals the row `from`, item unequipped and not pet-locked,
upgrade rows require enchant 0 (unseal keeps enchantment), and the load gate passes. -/
def forgeAllowed (isUnseal : Bool) (currentLoad targetMass : Nat) (maxLoad : Option Nat)
    (held : ForgeHeld) (row : SmithRow) : Bool :=
  held.selfId = row.fromId && !held.equipped && !held.petLocked &&
  (isUnseal || held.enchantLevel = 0) && forgeLoadOk currentLoad held.mass targetMass maxLoad

structure ForgeResult where
  to : Nat
  priceAA : Nat
  enchantAfter : Nat
  deriving DecidableEq, Repr

/-- Forge transformation: unseal 6674 -> 6373 keeps enchantment; upgrade 156 -> 86 requires
+0 and yields +0; the price is the row's AA price (0 for free weapon exchanges). -/
def applyForge (isUnseal : Bool) (held : ForgeHeld) (row : SmithRow) : ForgeResult :=
  { to := row.to, priceAA := row.price,
    enchantAfter := if isUnseal then held.enchantLevel else 0 }

/-! ## Record of Seven Signs and priest blessing -/

structure RecordInventory where
  adena : Nat
  freeSlots : Nat
  items5707 : Nat
  deriving DecidableEq, Repr

inductive RecordBuyCode | ok | insufficientAdena | noInventorySlot
  deriving DecidableEq, Repr

/-- Record purchase gate: held Adena >= 500 and a free inventory slot, in that order. -/
def recordBuyCode (inv : RecordInventory) : RecordBuyCode :=
  if inv.adena < 500 then .insufficientAdena
  else if inv.freeSlots = 0 then .noInventorySlot
  else .ok

/-- Record purchase transition: success debits 500 Adena, consumes one slot and grants one
item 5707; rejection leaves the inventory byte-for-byte unchanged. -/
def recordBuy (inv : RecordInventory) : Option RecordInventory :=
  if recordBuyCode inv = .ok then
    some { adena := inv.adena - 500, freeSlots := inv.freeSlots - 1, items5707 := inv.items5707 + 1 }
  else none

/-- Using 5707 opens status page 1 and never consumes the item (state unchanged). -/
def recordUse (inv : RecordInventory) : RecordInventory × Nat := (inv, 1)

/-- Priest blessing/curse duration: 20 minutes in milliseconds. -/
def priestEffectDurationMs : Nat := 1200000

/-- Priest effect selection: during VALIDATE while the winner controls Gnosis, registered
players within 500 of the Orator/Preacher receive the winner (4365 mage / 4364 fighter)
or loser (4362 mage / 4361 fighter) effect, once per player. -/
def priestEffect (period : Nat) (controlsGnosis registered isWinnerSide alreadyHas mage : Bool)
    (distance : Nat) : Option Nat :=
  if period ≠ VALIDATE then none
  else if !controlsGnosis || !registered || alreadyHas then none
  else if 500 < distance then none
  else if isWinnerSide then (if mage then some 4365 else some 4364)
  else (if mage then some 4362 else some 4361)

/-- Apply a priest effect given the player's current `seven_signs` effect slot; at most one
effect per player (an existing effect is never replaced). -/
def applyPriestEffect (period : Nat) (controlsGnosis registered isWinnerSide mage : Bool)
    (distance : Nat) (active : Option Nat) : Option Nat :=
  match active with
  | some existing => some existing
  | none => priestEffect period controlsGnosis registered isWinnerSide false mage distance

/-! ## Festival window, registration, admission and prize gates -/

/-- Festival timing unit: 60,000 ms, or `min(60,000, phaseMinutes*60,000/80)` when accelerated. -/
def festivalUnitMs (accelerated : Bool) (phaseMinutes : Nat) : Nat :=
  if accelerated then min 60000 (phaseMinutes * 60000 / 80) else 60000

/-- Festival window start: 38-unit cycle aligned so the window opens 20 units into the cycle
(`opening + ((now - opening) / (38*unit))*(38*unit) + 20*unit`). -/
def festivalWindowStart (opening unit now : Nat) : Nat :=
  opening + ((now - opening) / (38 * unit)) * (38 * unit) + 20 * unit

/-- Festival window end: start + 18 units (an 18-unit opening). -/
def festivalWindowEnd (start unit : Nat) : Nat := start + 18 * unit

/-- Festival registration gate: COMPETE only, window not yet open (`now < start`) and the
window ends within the current cycle (`end <= stateNext`). -/
def festivalRegistrationAllowed (period slotStart slotEnd stateNext now : Nat) : Bool :=
  decide (period = COMPETE ∧ now < slotStart ∧ slotEnd ≤ stateNext)

/-- Admission filter: keep only eligible party members (party size remains bounded by the
caller's party list). -/
def festivalAdmit (members : List Nat) (eligible : Nat → Bool) : List Nat :=
  members.filter eligible

/-- Festival prize share per member (`floor(pot / members)`) and residual (see `potResidual`). -/
def festivalPrizeShare (pot members : Nat) : Nat := potShare pot members


-- ## Seven Signs Festival kill override (`event.seven_signs_festival_kill`)

/-- Festival run NPC category and its offering value (Primary 1, Secondary 2,
Chest 5). -/
inductive FestivalNpcKind where
  | primary
  | secondary
  | chest
  deriving Repr, DecidableEq

def festivalOffering : FestivalNpcKind → Nat
  | .primary => 1
  | .secondary => 2
  | .chest => 5

/-- A festival-run NPC tag (`festivalRun`): one death is counted once, and the
respawn time is set before eligibility checks. -/
structure FestivalTag where
  key : Nat := 0
  start : Nat := 0
  delay : Nat := 0
  offerings : Nat := 0
  counted : Bool := false
  respawn : Option Nat := none
  deriving Repr, DecidableEq

/-- One festival round: admission flag, start/end window, member ids and score. -/
structure FestivalRound where
  admitted : Bool := false
  start : Nat := 0
  endTime : Nat := 0
  members : List Nat := []
  score : Nat := 0
  deriving Repr, DecidableEq

/-- Result of a kill: whether the Festival override handled it (no normal
EXP/SP/drops), whether normal rewards apply, offerings added, tag counted
state, respawn time and score afterwards. -/
structure FestivalOutcome where
  handledByFestival : Bool
  normalRewards : Bool
  offeringsAdded : Nat
  counted : Bool
  respawnMs : Option Nat
  scoreAfter : Option Nat
  deriving Repr, DecidableEq

/-- Eligibility of one tagged kill: round admitted, tag/round start match, `now`
before round end, actor is a round member, and 2-D distance at most 1300. -/
def festivalEligible (t : FestivalTag) (r : FestivalRound) (actorId now distance : Nat) :
    Bool :=
  r.admitted && decide (t.start = r.start) && decide (now < r.endTime) &&
    decide (actorId ∈ r.members) && decide (distance ≤ 1300)

/-- `Festival.kill` override: untagged NPCs use normal rewards. A tagged NPC is
handled by the festival (`normalRewards = false`); it early-returns without
mutation when there is no active run, the tag is already counted, or the
session has no actor. Otherwise the tag is marked counted and its respawn set
to `now + delay` BEFORE eligibility; the round is credited only when admitted,
the tag/round starts match, `now < round.end`, the actor is a round member and
the 2-D distance is at most 1300. Ineligible tagged kills still consume the tag. -/
def festivalKill (tag : Option FestivalTag) (round : Option FestivalRound)
    (actorPresent : Bool) (actorId now distance : Nat) : FestivalOutcome :=
  match tag with
  | none =>
      { handledByFestival := false, normalRewards := true, offeringsAdded := 0,
        counted := false, respawnMs := none, scoreAfter := none }
  | some t =>
      match round with
      | none =>
          { handledByFestival := true, normalRewards := false, offeringsAdded := 0,
            counted := t.counted, respawnMs := t.respawn, scoreAfter := none }
      | some r =>
          if t.counted then
            { handledByFestival := true, normalRewards := false, offeringsAdded := 0,
              counted := true, respawnMs := t.respawn, scoreAfter := some r.score }
          else if !actorPresent then
            { handledByFestival := true, normalRewards := false, offeringsAdded := 0,
              counted := false, respawnMs := t.respawn, scoreAfter := some r.score }
          else
            let added := if festivalEligible t r actorId now distance then t.offerings else 0
            { handledByFestival := true, normalRewards := false,
              offeringsAdded := added, counted := true,
              respawnMs := some (now + t.delay),
              scoreAfter := some (r.score + added) }

end C4Spec.SevenSigns
