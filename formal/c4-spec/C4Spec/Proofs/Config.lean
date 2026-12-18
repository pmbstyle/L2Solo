import C4Spec.Config
import C4Spec.Karma

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Config

open C4Spec.Config
open C4Spec.PvpParty
open C4Spec.Karma

/-! Clean-room proofs for the pinned PvP/karma/party configuration default
schema and its coherence with the rule models. Every public theorem is
audited in `C4Spec/CheckAxioms.lean`. -/

theorem defaultPvpConfig_integrity : pvpConfigIntegrity defaultPvpConfig = true := by
  decide

theorem defaultPvpConfig_fields :
    defaultPvpConfig.minKarma = 240 ∧ defaultPvpConfig.maxKarma = 10000 ∧
      defaultPvpConfig.xpDivider = 260 ∧ defaultPvpConfig.baseKarmaLost = 0 ∧
      defaultPvpConfig.awardPkKillPvpPoint = true ∧
      defaultPvpConfig.pvpVsNormalMs = 40000 ∧ defaultPvpConfig.pvpVsPvpMs = 20000 ∧
      defaultPvpConfig.minPkRequiredToDrop = 5 ∧
      defaultPvpConfig.karmaDropLimit = 10 ∧ defaultPvpConfig.karmaRateDrop = 70 ∧
      defaultPvpConfig.karmaRateDropItem = 50 ∧
      defaultPvpConfig.karmaRateDropEquip = 40 ∧
      defaultPvpConfig.karmaRateDropEquipWeapon = 10 ∧
      defaultPvpConfig.altPartyRange = 1600 ∧ defaultPvpConfig.altPartyRange2 = 1400 ∧
      defaultPvpConfig.altChannelActivationCount = 5 ∧
      defaultPvpConfig.altKarmaPlayerCanUseGk = false ∧
      defaultPvpConfig.altKarmaPlayerCanBeKilledInPeaceZone = false ∧
      defaultPvpConfig.altKarmaPlayerCanShop = true ∧
      defaultPvpConfig.altKarmaPlayerCanTeleport = true ∧
      defaultPvpConfig.altKarmaPlayerCanTrade = true ∧
      defaultPvpConfig.altKarmaPlayerCanUseWarehouse = true ∧
      defaultPvpConfig.partyXpCutoffMethod = "auto" ∧
      defaultPvpConfig.partyXpCutoffPercent = 3 ∧
      defaultPvpConfig.partyXpCutoffLevel = 30 ∧
      defaultPvpConfig.requestTimeoutSeconds = 15 ∧
      defaultPvpConfig.nativeFlagMs = 15000 ∧
      defaultPvpConfig.nativePartyRewardRadius = 2500 ∧
      defaultPvpConfig.canonicalPartyRewardRadius = 1500 ∧
      defaultPvpConfig.nativePkDeathDropChanceTenths = 7 := by
  decide

theorem config_matches_karma_constants :
    defaultPvpConfig.minKarma = minKarma ∧
      defaultPvpConfig.maxKarma = maxKarma ∧
      defaultPvpConfig.xpDivider = xpDivider := by
  decide

theorem config_matches_pvp_party_constants :
    defaultPvpConfig.pvpVsNormalMs = c4NormalFlagMs ∧
      defaultPvpConfig.pvpVsPvpMs = c4PvpFlagMs ∧
      defaultPvpConfig.nativeFlagMs = l2soloFlagMs ∧
      defaultPvpConfig.canonicalPartyRewardRadius = partyRewardRadius ∧
      partyRewardRadius = 1500 ∧
      defaultPvpConfig.nativePartyRewardRadius = 2500 ∧
      defaultPvpConfig.altChannelActivationCount = defaultChannelActivation ∧
      effectiveActivation defaultPvpConfig.altChannelActivationCount = 5 := by
  decide

theorem defaultPvpConfig_karma_invariants :
    0 < defaultPvpConfig.minKarma ∧
      defaultPvpConfig.minKarma ≤ defaultPvpConfig.maxKarma ∧
      0 < defaultPvpConfig.xpDivider := by
  decide

theorem defaultPvpConfig_divergence_relations :
    defaultPvpConfig.nativeFlagMs < defaultPvpConfig.pvpVsNormalMs ∧
      defaultPvpConfig.nativeFlagMs < defaultPvpConfig.pvpVsPvpMs ∧
      defaultPvpConfig.altPartyRange ≤ defaultPvpConfig.nativePartyRewardRadius ∧
      defaultPvpConfig.altPartyRange2 ≤ defaultPvpConfig.altPartyRange ∧
      defaultPvpConfig.altPartyRange2 < defaultPvpConfig.nativePartyRewardRadius ∧
      defaultPvpConfig.canonicalPartyRewardRadius = partyRewardRadius ∧
      defaultPvpConfig.canonicalPartyRewardRadius < defaultPvpConfig.altPartyRange ∧
      defaultPvpConfig.nativePartyRewardRadius = 2500 := by
  decide

theorem defaultPvpConfig_rates_in_range :
    defaultPvpConfig.karmaRateDrop ≤ 100 ∧
      defaultPvpConfig.karmaRateDropItem ≤ 100 ∧
      defaultPvpConfig.karmaRateDropEquip ≤ 100 ∧
      defaultPvpConfig.karmaRateDropEquipWeapon ≤ 100 := by
  decide

theorem defaultPvpConfig_altkarma_flags :
    defaultPvpConfig.altKarmaPlayerCanUseGk = false ∧
      defaultPvpConfig.altKarmaPlayerCanBeKilledInPeaceZone = false ∧
      defaultPvpConfig.altKarmaPlayerCanShop = true ∧
      defaultPvpConfig.altKarmaPlayerCanTeleport = true ∧
      defaultPvpConfig.altKarmaPlayerCanTrade = true ∧
      defaultPvpConfig.altKarmaPlayerCanUseWarehouse = true := by
  decide

theorem defaultPvpConfig_cutoff_and_timeout :
    defaultPvpConfig.partyXpCutoffMethod = "auto" ∧
      defaultPvpConfig.partyXpCutoffPercent = 3 ∧
      defaultPvpConfig.partyXpCutoffLevel = 30 ∧
      defaultPvpConfig.requestTimeoutSeconds = 15 := by
  decide

theorem defaultPvpConfig_pk_chance_fraction :
    defaultPvpConfig.nativePkDeathDropChanceTenths = 7 ∧
      0 < defaultPvpConfig.nativePkDeathDropChanceTenths ∧
      defaultPvpConfig.nativePkDeathDropChanceTenths ≤ 10 := by
  decide

end C4Spec.Proofs.Config
