import C4Spec.Pvp
import C4Spec.Proofs.Karma

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Pvp

open C4Spec.Pvp
open C4Spec.Karma
open C4Spec.Proofs.Karma

theorem flagsAttacker_true_iff (targetKarma : Nat) :
    flagsAttacker targetKarma = true ↔ targetKarma = 0 := by
  unfold flagsAttacker
  simp

theorem killOutcome_flagged_white_pair :
    killOutcome 0 0 true false true = KillOutcome.pvp := by
  simp [killOutcome]

theorem killOutcome_mutual_war :
    killOutcome 240 0 false true true = KillOutcome.pvp := by
  simp [killOutcome]

theorem killOutcome_karma_victim :
    killOutcome 0 240 false false true = KillOutcome.pvp := by
  simp [killOutcome]

theorem killOutcome_flagged_victim_by_karma_killer :
    killOutcome 240 0 true false true = KillOutcome.none := by
  simp [killOutcome]

theorem killOutcome_white_unflagged_player :
    killOutcome 0 0 false false true = KillOutcome.pk := by
  simp [killOutcome]

theorem killOutcome_karma_killer_unflagged_player :
    killOutcome 240 0 false false true = KillOutcome.pk := by
  simp [killOutcome]

theorem killOutcome_summon_white_unflagged :
    killOutcome 0 0 false false false = KillOutcome.karma := by
  simp [killOutcome]

theorem killOutcome_summon_pvp_branches_none :
    killOutcome 0 0 true false false = KillOutcome.none ∧
      killOutcome 0 0 false true false = KillOutcome.none ∧
      killOutcome 0 240 false false false = KillOutcome.none := by
  simp [killOutcome]

theorem killOutcome_not_player (kk vk : Nat) (vf mw : Bool) :
    killOutcome kk vk vf mw false = KillOutcome.none ∨
      killOutcome kk vk vf mw false = KillOutcome.karma := by
  unfold killOutcome
  by_cases h1 : kk = 0 ∧ vk = 0 ∧ vf = true
  · rw [if_pos h1]
    simp
  · rw [if_neg h1]
    by_cases h2 : mw = true
    · rw [if_pos h2]
      simp
    · rw [if_neg h2]
      by_cases h3 : vk ≠ 0
      · rw [if_pos h3]
        simp
      · rw [if_neg h3]
        by_cases h4 : vf = false
        · rw [if_pos h4]
          simp
        · rw [if_neg h4]
          simp

theorem tallyAfterKill_none (pvp pk karma lv vl : Nat) :
    tallyAfterKill pvp pk karma lv vl KillOutcome.none =
      { pvp := pvp, pk := pk, karma := karma } := rfl

theorem tallyAfterKill_pvp (pvp pk karma lv vl : Nat) :
    tallyAfterKill pvp pk karma lv vl KillOutcome.pvp =
      { pvp := pvp + 1, pk := pk, karma := karma } := rfl

theorem tallyAfterKill_pk (pvp pk karma lv vl : Nat) :
    tallyAfterKill pvp pk karma lv vl KillOutcome.pk =
      { pvp := pvp, pk := pk + 1, karma := karma + pkKillKarma pk lv vl } := rfl

theorem tallyAfterKill_karma (pvp pk karma lv vl : Nat) :
    tallyAfterKill pvp pk karma lv vl KillOutcome.karma =
      { pvp := pvp, pk := pk, karma := karma + pkKillKarma pk lv vl } := rfl

theorem tallyAfterKill_karma_reads_before_pk (pvp pk karma lv vl : Nat) :
    (tallyAfterKill pvp pk karma lv vl KillOutcome.pk).karma =
      karma + pkKillKarma pk lv vl := rfl

theorem tallyAfterKill_pvp_only_increments_pvp (pvp pk karma lv vl : Nat) :
    (tallyAfterKill pvp pk karma lv vl KillOutcome.pvp).pvp = pvp + 1 ∧
      (tallyAfterKill pvp pk karma lv vl KillOutcome.pvp).pk = pk ∧
      (tallyAfterKill pvp pk karma lv vl KillOutcome.pvp).karma = karma := by
  rw [tallyAfterKill_pvp]
  exact ⟨rfl, rfl, rfl⟩

theorem tallyAfterKill_karma_only_no_pk_change (pvp pk karma lv vl : Nat) :
    (tallyAfterKill pvp pk karma lv vl KillOutcome.karma).pvp = pvp ∧
      (tallyAfterKill pvp pk karma lv vl KillOutcome.karma).pk = pk ∧
      (tallyAfterKill pvp pk karma lv vl KillOutcome.karma).karma =
        karma + pkKillKarma pk lv vl := by
  rw [tallyAfterKill_karma]
  exact ⟨rfl, rfl, rfl⟩

theorem tallyAfterKill_karma_le_max (pvp pk karma lv vl : Nat)
    (outcome : KillOutcome) :
    (tallyAfterKill pvp pk karma lv vl outcome).karma ≤ karma + maxKarma := by
  cases outcome
  · rw [tallyAfterKill_none]
    exact Nat.le_add_right karma maxKarma
  · rw [tallyAfterKill_pvp]
    exact Nat.le_add_right karma maxKarma
  · rw [tallyAfterKill_pk]
    show karma + pkKillKarma pk lv vl ≤ karma + maxKarma
    exact Nat.add_le_add_left (pkKillKarma_le_max pk lv vl) karma
  · rw [tallyAfterKill_karma]
    show karma + pkKillKarma pk lv vl ≤ karma + maxKarma
    exact Nat.add_le_add_left (pkKillKarma_le_max pk lv vl) karma

-- Exact pkKillKarma awards (delegated from the Karma proof module; claimed
-- by pvp.kill_tally so the exact award formula is part of the rule evidence)
theorem pkKillKarma_known_values :
    pkKillKarma 0 40 20 = 480 ∧
      pkKillKarma 4 10 10 = 480 ∧
      pkKillKarma 20 80 1 = 10000 ∧
      pkKillKarma 0 10 80 = 240 ∧
      pkKillKarma 0 0 0 = 240 ∧
      pkKillKarma 0 40 0 = 9600 := C4Spec.Proofs.Karma.pkKillKarma_known_values

theorem pkKillKarma_le_max (actorPk actorLevel victimLevel : Nat) :
    pkKillKarma actorPk actorLevel victimLevel ≤ maxKarma :=
  C4Spec.Proofs.Karma.pkKillKarma_le_max actorPk actorLevel victimLevel

theorem pkKillKarma_ge_min (actorPk actorLevel victimLevel : Nat) :
    minKarma ≤ pkKillKarma actorPk actorLevel victimLevel :=
  C4Spec.Proofs.Karma.pkKillKarma_ge_min actorPk actorLevel victimLevel

theorem pkKillKarma_eq_min_of_low_pk {actorPk actorLevel victimLevel : Nat}
    (hpk : actorPk ≤ 3) (hlv : actorLevel ≤ victimLevel) :
    pkKillKarma actorPk actorLevel victimLevel = minKarma :=
  C4Spec.Proofs.Karma.pkKillKarma_eq_min_of_low_pk hpk hlv

/-! ## General kill-outcome matrix characterization -/

theorem flagsAttacker_false_iff (targetKarma : Nat) :
    flagsAttacker targetKarma = false ↔ targetKarma ≠ 0 := by
  unfold flagsAttacker
  simp

theorem killOutcome_eq_pvp_iff (killerKarma victimKarma : Nat)
    (victimFlagged mutualWar victimIsPlayer : Bool) :
    killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
        KillOutcome.pvp ↔
      victimIsPlayer = true ∧
        ((killerKarma = 0 ∧ victimKarma = 0 ∧ victimFlagged = true) ∨
          mutualWar = true ∨ victimKarma ≠ 0) := by
  cases victimIsPlayer <;> cases victimFlagged <;> cases mutualWar <;>
    by_cases hk : killerKarma = 0 <;> by_cases hv : victimKarma = 0 <;>
    simp [killOutcome, hk, hv]

theorem killOutcome_eq_pk_iff (killerKarma victimKarma : Nat)
    (victimFlagged mutualWar victimIsPlayer : Bool) :
    killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
        KillOutcome.pk ↔
      victimIsPlayer = true ∧ mutualWar = false ∧ victimKarma = 0 ∧
        victimFlagged = false := by
  cases victimIsPlayer <;> cases victimFlagged <;> cases mutualWar <;>
    by_cases hk : killerKarma = 0 <;> by_cases hv : victimKarma = 0 <;>
    simp [killOutcome, hk, hv]

theorem killOutcome_eq_karma_iff (killerKarma victimKarma : Nat)
    (victimFlagged mutualWar victimIsPlayer : Bool) :
    killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
        KillOutcome.karma ↔
      victimIsPlayer = false ∧ mutualWar = false ∧ victimKarma = 0 ∧
        victimFlagged = false := by
  cases victimIsPlayer <;> cases victimFlagged <;> cases mutualWar <;>
    by_cases hk : killerKarma = 0 <;> by_cases hv : victimKarma = 0 <;>
    simp [killOutcome, hk, hv]

theorem killOutcome_eq_none_iff (killerKarma victimKarma : Nat)
    (victimFlagged mutualWar victimIsPlayer : Bool) :
    killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
        KillOutcome.none ↔
      (victimIsPlayer = true ∧ killerKarma ≠ 0 ∧ victimKarma = 0 ∧
          mutualWar = false ∧ victimFlagged = true) ∨
        (victimIsPlayer = false ∧
          (mutualWar = true ∨ victimKarma ≠ 0 ∨ victimFlagged = true)) := by
  cases victimIsPlayer <;> cases victimFlagged <;> cases mutualWar <;>
    by_cases hk : killerKarma = 0 <;> by_cases hv : victimKarma = 0 <;>
    simp [killOutcome, hk, hv]

theorem killOutcome_pk_or_karma_iff (killerKarma victimKarma : Nat)
    (victimFlagged mutualWar victimIsPlayer : Bool) :
    (killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
          KillOutcome.pk ∨
        killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
          KillOutcome.karma) ↔
      mutualWar = false ∧ victimKarma = 0 ∧ victimFlagged = false := by
  rw [killOutcome_eq_pk_iff, killOutcome_eq_karma_iff]
  cases victimIsPlayer <;> simp

theorem killOutcome_complete_partition (killerKarma victimKarma : Nat)
    (victimFlagged mutualWar victimIsPlayer : Bool) :
    killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
        KillOutcome.pvp ∨
      killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
        KillOutcome.pk ∨
      killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
        KillOutcome.karma ∨
      killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer =
        KillOutcome.none := by
  cases killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer <;> simp

end C4Spec.Proofs.Pvp
