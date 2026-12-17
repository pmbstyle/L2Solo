import C4Spec.PvpParty

/-! # Chronicle 4 PvP/karma/party configuration default schema

Data-invariant model of the pinned C4/Lisvus configuration defaults that
parameterize the D5 PvP, karma, party and request rules
(`PVP.properties`, `Rates.properties`, `AltSettings.properties`,
`Other.properties`, `L2Request`) together with the L2Solo native overrides.

The Lean record and its integrity predicate capture the schema and the
coherence relations between the pinned values; the data-audit vector
`pvp-flags.json` records the exact property values, the native-vs-reference
table and the deliberate divergences (15 s flag vs 40/20 s, 2500 party reward
radius vs 1600/1400). -/

namespace C4Spec.Config

open C4Spec.PvpParty

/-- Pinned C4/Lisvus configuration defaults and L2Solo native overrides. -/
structure PvpConfig where
  minKarma : Nat
  maxKarma : Nat
  xpDivider : Nat
  baseKarmaLost : Nat
  awardPkKillPvpPoint : Bool
  pvpVsNormalMs : Nat
  pvpVsPvpMs : Nat
  minPkRequiredToDrop : Nat
  karmaDropLimit : Nat
  karmaRateDrop : Nat
  karmaRateDropItem : Nat
  karmaRateDropEquip : Nat
  karmaRateDropEquipWeapon : Nat
  altPartyRange : Nat
  altPartyRange2 : Nat
  altChannelActivationCount : Nat
  altKarmaPlayerCanUseGk : Bool
  altKarmaPlayerCanBeKilledInPeaceZone : Bool
  altKarmaPlayerCanShop : Bool
  altKarmaPlayerCanTeleport : Bool
  altKarmaPlayerCanTrade : Bool
  altKarmaPlayerCanUseWarehouse : Bool
  partyXpCutoffMethod : String
  partyXpCutoffPercent : Nat
  partyXpCutoffLevel : Nat
  requestTimeoutSeconds : Nat
  nativeFlagMs : Nat
  nativePartyRewardRadius : Nat
  canonicalPartyRewardRadius : Nat
  nativePkDeathDropChanceTenths : Nat
  deriving DecidableEq, Repr

/-- The audited default table: C4/Lisvus property values plus the recorded
L2Solo native overrides. -/
def defaultPvpConfig : PvpConfig :=
  { minKarma := 240, maxKarma := 10000, xpDivider := 260, baseKarmaLost := 0,
    awardPkKillPvpPoint := true, pvpVsNormalMs := 40000, pvpVsPvpMs := 20000,
    minPkRequiredToDrop := 5,
    karmaDropLimit := 10, karmaRateDrop := 70, karmaRateDropItem := 50,
    karmaRateDropEquip := 40, karmaRateDropEquipWeapon := 10,
    altPartyRange := 1600, altPartyRange2 := 1400, altChannelActivationCount := 5,
    altKarmaPlayerCanUseGk := false, altKarmaPlayerCanBeKilledInPeaceZone := false,
    altKarmaPlayerCanShop := true, altKarmaPlayerCanTeleport := true,
    altKarmaPlayerCanTrade := true, altKarmaPlayerCanUseWarehouse := true,
    partyXpCutoffMethod := "auto", partyXpCutoffPercent := 3, partyXpCutoffLevel := 30,
    requestTimeoutSeconds := 15,
    nativeFlagMs := 15000, nativePartyRewardRadius := 2500,
    canonicalPartyRewardRadius := 1500,
    nativePkDeathDropChanceTenths := 7 }

/-- Schema / integrity predicate for the default table: karma thresholds and
caps, rates within 0..100, the PvP-vs-PvP duration not exceeding the normal
duration, party range ordering, the activation-count minimum, cutoff bounds,
a positive request timeout, the documented native-override relations
(15 s flag below both C4 durations, native party reward radius covering the
reference range), the PK-drop chance fraction and the two AltKarma flags that
the gatekeeper/peace rules rely on. -/
def pvpConfigIntegrity (c : PvpConfig) : Bool :=
  decide (
    (0 < c.minKarma ∧ c.minKarma ≤ c.maxKarma) ∧
    (0 < c.xpDivider) ∧
    (c.pvpVsPvpMs ≤ c.pvpVsNormalMs) ∧
    (1 ≤ c.minPkRequiredToDrop) ∧
    (c.karmaRateDrop ≤ 100 ∧ c.karmaRateDropItem ≤ 100 ∧
      c.karmaRateDropEquip ≤ 100 ∧ c.karmaRateDropEquipWeapon ≤ 100) ∧
    (c.altPartyRange2 ≤ c.altPartyRange) ∧
    (2 ≤ c.altChannelActivationCount) ∧
    (c.partyXpCutoffPercent ≤ 100) ∧
    (1 ≤ c.partyXpCutoffLevel) ∧
    (0 < c.requestTimeoutSeconds) ∧
    (c.nativeFlagMs < c.pvpVsNormalMs ∧ c.nativeFlagMs < c.pvpVsPvpMs) ∧
    (c.canonicalPartyRewardRadius = partyRewardRadius) ∧
    (c.canonicalPartyRewardRadius < c.altPartyRange) ∧
    (c.altPartyRange ≤ c.nativePartyRewardRadius) ∧
    (0 < c.nativePkDeathDropChanceTenths ∧ c.nativePkDeathDropChanceTenths ≤ 10) ∧
    (c.altKarmaPlayerCanBeKilledInPeaceZone = false) ∧
    (c.altKarmaPlayerCanUseGk = false))

end C4Spec.Config
