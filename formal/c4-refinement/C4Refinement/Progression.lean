import Aeneas
import C4Spec
import ProgressionLean.L2ProgressionVerified
import ProgressionLean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Progression

/-- View a runtime `u64` threshold slice as the total `Nat → Nat` threshold
function used by `C4Spec.Progression`. -/
def thresholdsFn (thresholds : Slice Std.U64) : Nat → Nat :=
  fun i => (thresholds.val[i]!).val

theorem thresholdsFn_eq_getElem {thresholds : Slice Std.U64} {i : Nat}
    (hi : i < thresholds.length) :
    thresholdsFn thresholds i = (thresholds.val[i]'hi).val := by
  unfold thresholdsFn
  rw [List.getElem!_eq_getElem?_getD, List.getElem?_eq_getElem hi]
  rfl

theorem effective_level_cap_refines (max_level content_cap : Std.U32) :
    ∀ r, l2_progression_verified.effective_level_cap max_level content_cap = ok r →
      r.val = C4Spec.Progression.effectiveLevelCap max_level.val content_cap.val := by
  intro r hr
  have s := ProgressionLean.Proofs.effective_level_cap_spec max_level content_cap
  rw [hr] at s
  simp only [WP.spec_ok] at s
  exact s.2.2

theorem clamp_level_wp (level cap : Std.U32) (hcap : 1 ≤ cap.val) :
    l2_progression_verified.clamp_level level cap ⦃ r =>
      r.val = C4Spec.Progression.clampLevel level.val cap.val ⦄ := by
  unfold l2_progression_verified.clamp_level C4Spec.Progression.clampLevel
  split_ifs <;> step* <;> (simp only [Nat.min_def, Nat.max_def]; split_ifs <;> scalar_tac)

theorem clamp_level_refines (level cap : Std.U32) (hcap : 1 ≤ cap.val) :
    ∀ r, l2_progression_verified.clamp_level level cap = ok r →
      r.val = C4Spec.Progression.clampLevel level.val cap.val := by
  intro r hr
  have s := clamp_level_wp level cap hcap
  rw [hr] at s
  simpa [WP.spec_ok] using s

theorem maximum_allowed_experience_refines (cap_level : Std.U32)
    (thresholds : Slice Std.U64) (opt : Option Std.U64)
    (h : l2_progression_verified.maximum_allowed_experience cap_level thresholds = ok opt) :
    match opt with
    | none => thresholds.length ≤ cap_level.val
    | some m => cap_level.val < thresholds.length ∧
        m.val = C4Spec.Progression.maximumAllowedExperience cap_level.val
          (thresholdsFn thresholds) := by
  have s := ProgressionLean.Proofs.maximum_allowed_experience_spec cap_level thresholds
  rw [h] at s
  simp only [WP.spec_ok] at s
  cases opt with
  | none => exact s
  | some m =>
      have hfun : thresholdsFn thresholds cap_level.val =
          (thresholds.val[cap_level.val]!).val := rfl
      have hm : m.val = (thresholds.val[cap_level.val]!).val - 1 := s.2.1
      have hval : m.val = C4Spec.Progression.maximumAllowedExperience cap_level.val
          (thresholdsFn thresholds) := by
        unfold C4Spec.Progression.maximumAllowedExperience
        dsimp only
        rw [hfun]
        by_cases hu : (thresholds.val[cap_level.val]!).val = 0
        · rw [if_pos hu]; omega
        · rw [if_neg hu]; omega
      exact ⟨s.1, hval⟩

theorem apply_exp_award_refines (current_exp requested_exp max_allowed_exp : Std.U64)
    (a : l2_progression_verified.ExpAward)
    (h : l2_progression_verified.apply_exp_award current_exp requested_exp max_allowed_exp
      = ok a) :
    a.requested = requested_exp ∧
    a.accepted.val = (C4Spec.Progression.applyAward current_exp.val requested_exp.val
      max_allowed_exp.val).accepted ∧
    a.discarded.val = (C4Spec.Progression.applyAward current_exp.val requested_exp.val
      max_allowed_exp.val).discarded ∧
    a.total_exp.val = (C4Spec.Progression.applyAward current_exp.val requested_exp.val
      max_allowed_exp.val).totalExp := by
  have s := ProgressionLean.Proofs.apply_exp_award_spec current_exp requested_exp max_allowed_exp
  rw [h] at s
  simp only [WP.spec_ok] at s
  rcases s with ⟨hreq, haccle, hconserve, htotle, htotge, hdisj, hcur, hfit, hover⟩
  refine ⟨hreq, ?_, ?_, ?_⟩
  · unfold C4Spec.Progression.applyAward
    dsimp only
    simp only [Nat.min_def]
    split_ifs <;> omega
  · unfold C4Spec.Progression.applyAward
    dsimp only
    simp only [Nat.min_def]
    split_ifs <;> omega
  · unfold C4Spec.Progression.applyAward
    dsimp only
    simp only [Nat.min_def]
    split_ifs <;> omega

theorem level_for_experience_refines (total_exp : Std.U64) (fallback cap_level : Std.U32)
    (thresholds : Slice Std.U64)
    (hcap1 : 1 ≤ cap_level.val) (hcap_len : cap_level.val < thresholds.length)
    (hzero : (thresholds.val[0]!).val = 0) :
    ∀ r, l2_progression_verified.level_for_experience total_exp fallback cap_level thresholds
        = ok r →
      r.val = C4Spec.Progression.levelForExperience total_exp.val fallback.val
        cap_level.val (thresholdsFn thresholds) := by
  intro r hr
  have s := ProgressionLean.Proofs.level_for_experience_spec total_exp fallback cap_level
    thresholds hcap1 hcap_len hzero
  rw [hr] at s
  simp only [WP.spec_ok] at s
  obtain ⟨hlo, hhi, hge, hno, hcap⟩ := s
  have hzero' : thresholdsFn thresholds 0 = 0 := hzero
  have hspec := C4Spec.Proofs.Progression.levelForExperience_spec
    (thresholds := thresholdsFn thresholds)
    hzero' total_exp.val fallback.val cap_level.val hcap1
  let L := C4Spec.Progression.levelForExperience total_exp.val fallback.val
    cap_level.val (thresholdsFn thresholds)
  have hLlo : 1 ≤ L := hspec.1
  have hLhi : L ≤ cap_level.val := hspec.2.1
  have hspecThr : thresholdsFn thresholds (L - 1) ≤
      Nat.min total_exp.val
        (C4Spec.Progression.maximumAllowedExperience cap_level.val (thresholdsFn thresholds)) :=
    hspec.2.2.1
  have hnoSpec : ∀ k, L < k → k ≤ cap_level.val →
      Nat.min total_exp.val
          (C4Spec.Progression.maximumAllowedExperience cap_level.val
            (thresholdsFn thresholds))
        < thresholdsFn thresholds (k - 1) := hspec.2.2.2
  have hupper : thresholdsFn thresholds cap_level.val =
      (thresholds.val[cap_level.val]'hcap_len).val := thresholdsFn_eq_getElem hcap_len
  have hvalue : Nat.min total_exp.val
        ((thresholds.val[cap_level.val]'hcap_len).val - 1) =
      Nat.min total_exp.val
        (C4Spec.Progression.maximumAllowedExperience cap_level.val
          (thresholdsFn thresholds)) := by
    have hmax : C4Spec.Progression.maximumAllowedExperience cap_level.val
          (thresholdsFn thresholds) =
        (thresholds.val[cap_level.val]'hcap_len).val - 1 := by
      unfold C4Spec.Progression.maximumAllowedExperience
      dsimp only
      rw [hupper]
      by_cases hu : (thresholds.val[cap_level.val]'hcap_len).val = 0
      · simp [hu]
      · simp [hu]
    rw [hmax]
  have hge' : thresholdsFn thresholds (r.val - 1) ≤
      Nat.min total_exp.val
        (C4Spec.Progression.maximumAllowedExperience cap_level.val
          (thresholdsFn thresholds)) := by
    rw [← hvalue]
    have hidx : r.val - 1 < thresholds.length := by omega
    have hdef : ProgressionLean.Proofs.thr thresholds (r.val - 1) =
        thresholdsFn thresholds (r.val - 1) := by
      unfold ProgressionLean.Proofs.thr
      rw [dif_pos hidx]
      exact (thresholdsFn_eq_getElem hidx).symm
    rw [hdef] at hge
    exact hge
  have hno' : ∀ k, r.val < k → k ≤ cap_level.val →
      Nat.min total_exp.val
          (C4Spec.Progression.maximumAllowedExperience cap_level.val
            (thresholdsFn thresholds))
        < thresholdsFn thresholds (k - 1) := by
    intro k hlt hle
    rw [← hvalue]
    have hidx : k - 1 < thresholds.length := by omega
    have hdef : ProgressionLean.Proofs.thr thresholds (k - 1) =
        thresholdsFn thresholds (k - 1) := by
      unfold ProgressionLean.Proofs.thr
      rw [dif_pos hidx]
      exact (thresholdsFn_eq_getElem hidx).symm
    rw [← hdef]
    exact hno k hlt hle
  by_cases hlt : r.val < L
  · exfalso
    have hleL : L ≤ cap_level.val := hLhi
    have hnoL := hno L hlt hleL
    have hidxL : L - 1 < thresholds.length := by omega
    have hdefL : ProgressionLean.Proofs.thr thresholds (L - 1) =
        thresholdsFn thresholds (L - 1) := by
      unfold ProgressionLean.Proofs.thr
      rw [dif_pos hidxL]
      exact (thresholdsFn_eq_getElem hidxL).symm
    rw [hdefL] at hnoL
    have hspecThr' := hspecThr
    rw [← hvalue] at hspecThr'
    omega
  · by_cases hlt2 : L < r.val
    · exfalso
      have hnoS := hnoSpec r.val hlt2 hhi
      omega
    · omega

end C4Refinement.Progression
