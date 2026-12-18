import Aeneas
import ProgressionLean.L2ProgressionVerified

open Aeneas Aeneas.Std Result l2_progression_verified

-- Keep proof scripts quiet: unused tactic/simp/variable linters are noise for the
-- generated-model reasoning style used below (the checked properties are unaffected).
set_option linter.unusedTactic false
set_option linter.unusedSimpArgs false
set_option linter.unusedVariables false

namespace ProgressionLean.Proofs

/-- Helper: the 0-indexed `thresholds[i]` lookup agrees with the total
`getElem!` form used in the theorem statements when `i` is in bounds. -/
theorem thresholds_getElem!_eq (thresholds : Slice Std.U64) (i : Nat)
    (h : i < thresholds.length) :
    (thresholds.val[i]!) = (thresholds.val[i]'h) := by
  simp [List.getElem!_eq_getElem?_getD, List.getElem?_eq_getElem h]

/-- Theorem 1 (`effective_level_cap`):
`ProgressionCap.effectiveLevelCap` = `min(max_level, content_cap)`; total for all
`U32` inputs, never exceeds either bound. -/
@[step]
theorem effective_level_cap_spec (max_level content_cap : Std.U32) :
    effective_level_cap max_level content_cap ⦃ r =>
      r.val ≤ max_level.val ∧ r.val ≤ content_cap.val ∧
      r.val = Nat.min max_level.val content_cap.val ⦄ := by
  unfold effective_level_cap
  split_ifs <;> step*

/-- Theorem 1b (`effective_level_cap` C4 configuration corollary):
For any valid C4 configuration `1 ≤ content_cap ≤ max_level ≤ 78`, the effective
level cap is exactly `content_cap` and stays within the C4 maximum level. -/
theorem effective_level_cap_c4 (max_level content_cap : Std.U32)
    (hpos : 1 ≤ content_cap.val)
    (hle : content_cap.val ≤ max_level.val)
    (hc4 : max_level.val ≤ C4_MAX_LEVEL.val) :
    effective_level_cap max_level content_cap ⦃ r =>
      r.val = content_cap.val ∧ 1 ≤ r.val ∧ r.val ≤ C4_MAX_LEVEL.val ⦄ := by
  step*

/-- Theorem 2 (`clamp_level`):
`ProgressionCap.clampLevel` = `max(1, min(level, cap))`; for every valid cap
(`1 ≤ cap`) the result is in `[1, cap]`, preserves in-range levels unchanged, and
is always either `1`, `level`, or `cap`. -/
@[step]
theorem clamp_level_spec (level cap : Std.U32) (hcap : 1 ≤ cap.val) :
    clamp_level level cap ⦃ r =>
      1 ≤ r.val ∧ r.val ≤ cap.val ∧
      (1 ≤ level.val → level.val ≤ cap.val → r.val = level.val) ∧
      (r.val = 1 ∨ r.val = level.val ∨ r.val = cap.val) ⦄ := by
  unfold clamp_level
  split_ifs <;> step* <;> scalar_tac

/-- Theorem 3 (`maximum_allowed_experience`):
`ProgressionCap.maximumAllowedExperience` = `thresholds[cap] - 1` (saturated at 0)
for `cap < thresholds.length`, and `none` when the table has no upper-bound entry
(where the JavaScript implementation throws). -/
@[step]
theorem maximum_allowed_experience_spec (cap_level : Std.U32) (thresholds : Slice Std.U64) :
    maximum_allowed_experience cap_level thresholds ⦃ opt =>
      match opt with
      | none => thresholds.length ≤ cap_level.val
      | some m =>
        cap_level.val < thresholds.length ∧
        m.val = (thresholds.val[cap_level.val]!).val - 1 ∧
        m.val ≤ (thresholds.val[cap_level.val]!).val ⦄ := by
  unfold maximum_allowed_experience
  step as ⟨ idx, hidx ⟩
  by_cases hlt : idx.val < thresholds.length
  · have hcond : idx < thresholds.len := by simp [Slice.len, hlt]
    rw [ite_eq_left hcond]
    step as ⟨ upper, hupper ⟩
    have hidxval : idx.val = cap_level.val := by rw [hidx]; simp
    have hcl : cap_level.val < thresholds.length := by rw [← hidxval]; exact hlt
    have hget : (thresholds.val[idx.val]!) = thresholds.val[idx.val]'hlt :=
      thresholds_getElem!_eq thresholds idx.val hlt
    have hgeti : (thresholds.val[cap_level.val]!) = thresholds.val[idx.val]'hlt := by
      rw [← hidxval]; exact hget
    by_cases hzero : upper = 0#u64
    · rw [ite_eq_left hzero]
      step*
    · rw [ite_eq_right hzero]
      step as ⟨ allowed, hallowed ⟩
      step*
  · have hcond : ¬ (idx < thresholds.len) := by simp [Slice.len, hlt]
    rw [ite_eq_right hcond]
    step*

/-- Theorem 4 (`clamp_total_experience`):
Total-EXP clamping is `min(total, max_allowed)`, never exceeds either bound, and
returns one of the two inputs. -/
@[step]
theorem clamp_total_experience_spec (total_exp max_allowed_exp : Std.U64) :
    clamp_total_experience total_exp max_allowed_exp ⦃ r =>
      r.val ≤ max_allowed_exp.val ∧ r.val ≤ total_exp.val ∧
      r.val = Nat.min total_exp.val max_allowed_exp.val ∧
      (r.val = total_exp.val ∨ r.val = max_allowed_exp.val) ⦄ := by
  unfold clamp_total_experience
  split_ifs <;> step*

/-- Theorem 5 (`apply_exp_award`):
`ProgressionCap.applyAward` accounting is exact and overflow-free:
`accepted ≤ requested`, `accepted + discarded = requested`, the new total never
exceeds the cap and never drops below `min(current, cap)`, a non-overflowing
grant is fully accepted, and an over-cap grant clamps to the cap. -/
@[step]
theorem apply_exp_award_spec (current_exp requested_exp max_allowed_exp : Std.U64) :
    apply_exp_award current_exp requested_exp max_allowed_exp ⦃ a =>
      a.requested = requested_exp ∧
      a.accepted.val ≤ requested_exp.val ∧
      a.accepted.val + a.discarded.val = requested_exp.val ∧
      a.total_exp.val ≤ max_allowed_exp.val ∧
      a.total_exp.val ≥ Nat.min current_exp.val max_allowed_exp.val ∧
      (a.total_exp.val = current_exp.val + a.accepted.val ∨
        (a.total_exp.val = max_allowed_exp.val ∧ a.accepted.val = 0)) ∧
      (current_exp.val ≤ max_allowed_exp.val →
        a.total_exp.val ≥ current_exp.val ∧
        a.total_exp.val = current_exp.val + a.accepted.val ∧
        a.accepted.val = Nat.min requested_exp.val (max_allowed_exp.val - current_exp.val)) ∧
      (current_exp.val + requested_exp.val ≤ max_allowed_exp.val →
        a.total_exp.val = current_exp.val + requested_exp.val ∧
        a.accepted.val = requested_exp.val ∧ a.discarded.val = 0) ∧
      (max_allowed_exp.val < current_exp.val + requested_exp.val →
        a.total_exp.val = max_allowed_exp.val) ⦄ := by
  unfold apply_exp_award
  step as ⟨ i, hi ⟩
  · simpa [core.num.U64.MAX, UScalar.rMax] using UScalar.hrBounds current_exp
  · have hcur : current_exp.val ≤ U64.rMax := by simpa [UScalar.rMax] using UScalar.hrBounds current_exp
    have hmaxle : max_allowed_exp.val ≤ U64.rMax := by simpa [UScalar.rMax] using UScalar.hrBounds max_allowed_exp
    by_cases hbig : requested_exp > i
    · rw [ite_eq_left hbig]
      simp only [bind_ok]
      step as ⟨ total_exp, htotal ⟩
      have hbig' : current_exp.val + requested_exp.val > U64.rMax := by
        have : requested_exp.val > i.val := hbig
        omega
      by_cases htc : total_exp > current_exp
      · rw [ite_eq_left htc]
        step as ⟨ accepted, haccepted ⟩
        by_cases hreq : requested_exp > accepted
        · rw [ite_eq_left hreq]
          step as ⟨ discarded, hdisc ⟩
          step*
          all_goals grind
        · rw [ite_eq_right hreq]
          step*
      · rw [ite_eq_right htc]
        simp only [bind_ok]
        by_cases hreq : requested_exp > 0#u64
        · rw [ite_eq_left hreq]
          step as ⟨ discarded, hdisc ⟩
          step*
        · rw [ite_eq_right hreq]
          step*
    · rw [ite_eq_right hbig]
      have hbig' : requested_exp.val ≤ i.val := by simpa using le_of_not_gt hbig
      have hadd : current_exp.val + requested_exp.val ≤ U64.rMax := by omega
      step as ⟨ sum, hsum ⟩
      · simpa [U64.max_eq, U64.rMax] using hadd
      · step as ⟨ total_exp, htotal ⟩
        by_cases htc : total_exp > current_exp
        · rw [ite_eq_left htc]
          step as ⟨ accepted, haccepted ⟩
          by_cases hreq : requested_exp > accepted
          · rw [ite_eq_left hreq]
            step as ⟨ discarded, hdisc ⟩
            step*
            all_goals grind
          · rw [ite_eq_right hreq]
            step*
            all_goals grind
        · rw [ite_eq_right htc]
          simp only [bind_ok]
          by_cases hreq : requested_exp > 0#u64
          · rw [ite_eq_left hreq]
            step as ⟨ discarded, hdisc ⟩
            step*
          · rw [ite_eq_right hreq]
            step*

def thr (thresholds : Slice Std.U64) (i : Nat) : Nat :=
  if h : i < thresholds.length then (thresholds.val[i]'h).val else 0

def LevelLoopInv (thresholds : Slice Std.U64) (value : Std.U64) (cap : Std.Usize) (res0 : Std.U32)
    (st : Std.U32 × Std.Usize) : Prop :=
  let res := st.1
  let i := st.2
  i.val ≤ cap.val ∧
  1 ≤ res.val ∧ res.val ≤ cap.val ∧
  ((res.val = res0.val ∧ ∀ l, 1 ≤ l → l ≤ i.val → value.val < thr thresholds (l - 1)) ∨
   (res.val ≤ i.val ∧ value.val ≥ thr thresholds (res.val - 1))) ∧
  (∀ l, 1 ≤ l → l ≤ i.val → value.val ≥ thr thresholds (l - 1) → l ≤ res.val)

def LevelLoopPost (thresholds : Slice Std.U64) (value : Std.U64) (cap : Std.Usize) (res0 : Std.U32)
    (res : Std.U32) : Prop :=
  1 ≤ res.val ∧ res.val ≤ cap.val ∧
  ((res.val = res0.val ∧ ∀ l, 1 ≤ l → l ≤ cap.val → value.val < thr thresholds (l - 1)) ∨
   (value.val ≥ thr thresholds (res.val - 1))) ∧
  (∀ l, 1 ≤ l → l ≤ cap.val → value.val ≥ thr thresholds (l - 1) → l ≤ res.val)

theorem cast_u32_usize_val (i : Std.Usize) (h : i.val < 2^32) :
    (UScalar.cast UScalarTy.U32 i).val = i.val := by
  rw [UScalar.cast_val_eq]
  have hpow : 2^(UScalarTy.U32.numBits) = 2^32 := by simp [UScalarTy.numBits]
  rw [hpow]
  exact Nat.mod_eq_of_lt h

theorem level_for_experience_loop_spec (thresholds : Slice Std.U64) (value : Std.U64)
    (cap : Std.Usize) (res0 : Std.U32)
    (hcap1 : 1 ≤ cap.val) (hcap32 : cap.val ≤ U32.rMax) (hcapus : cap.val ≤ Usize.rMax)
    (hres0 : 1 ≤ res0.val ∧ res0.val ≤ cap.val) :
    level_for_experience_loop thresholds value res0 0#usize cap ⦃ res =>
      LevelLoopPost thresholds value cap res0 res ⦄ := by
  unfold level_for_experience_loop
  apply loop.spec_decr_nat (fun st : Std.U32 × Std.Usize => cap.val - st.2.val)
      (LevelLoopInv thresholds value cap res0) (LevelLoopPost thresholds value cap res0)
  · rintro ⟨res, i⟩ hst
    simp only [LevelLoopInv] at hst
    obtain ⟨hile, hres1, hrescap, hdisj, hmax⟩ := hst
    unfold level_for_experience_loop.body
    dsimp only
    by_cases hlt : i.val < cap.val
    · have hlt' : i < cap := by simpa using hlt
      rw [ite_eq_left hlt']
      by_cases hlen : i.val < thresholds.length
      · have hcond : i < thresholds.len := by simpa [Slice.len] using hlen
        rw [ite_eq_left hcond]
        step as ⟨ th, hth ⟩
        by_cases hval : value ≥ th
        · rw [ite_eq_left (by simp [hval])]
          have hile32 : i.val < 2^32 := by
            have h1 : i.val < cap.val := hlt
            have h2 : cap.val ≤ U32.rMax := hcap32
            have h3 : U32.rMax = 4294967295 := by simp [U32.rMax]
            omega
          step*
          · have hxval : x.val = i.val := by
              rw [x_post]; exact cast_u32_usize_val i hile32
            rw [hxval]
            have h1 : (1#u32).val = 1 := rfl
            have hrmax : U32.max = 4294967295 := U32.max_eq
            have h3 : U32.rMax = 4294967295 := by simp [U32.rMax]
            omega
          · have hxval : x.val = i.val := by
              rw [x_post]; exact cast_u32_usize_val i hile32
            have hres1 : result1.val = i.val + 1 := by omega
            have hge : value.val ≥ thr thresholds (result1.val - 1) := by
              have hsub : result1.val - 1 = i.val := by omega
              rw [hsub]
              simp only [thr, dite_eq_left hlen]
              simpa [hth] using hval
            simp only [LevelLoopInv]
            refine ⟨⟨?_, ?_, ?_, ?_, ?_⟩, ?_⟩
            · omega
            · omega
            · omega
            · right
              exact ⟨by omega, hge⟩
            · intro l hl1 hl2 _
              omega
            · omega
        · rw [ite_eq_right (by simp [hval])]
          simp only [ite_false, bind_ok]
          step as ⟨ i2, hi2 ⟩
          have hltthr : value.val < thr thresholds i.val := by
            simp only [thr, dite_eq_left hlen]
            simpa [hth] using hval
          step*
          simp only [LevelLoopInv]
          refine ⟨⟨?_, hres1, hrescap, ?_, ?_⟩, ?_⟩
          · omega
          · rcases hdisj with ⟨hr, hall⟩ | ⟨hle, hge⟩
            · left
              refine ⟨hr, ?_⟩
              intro l hl1 hli
              by_cases hli' : l ≤ i.val
              · exact hall l hl1 hli'
              · have hleq : l = i.val + 1 := by omega
                rw [hleq]
                have hsub : i.val + 1 - 1 = i.val := by omega
                rw [hsub]
                exact hltthr
            · right
              exact ⟨by omega, hge⟩
          · intro l hl1 hli hge
            by_cases hli' : l ≤ i.val
            · exact hmax l hl1 hli' hge
            · have hleq : l = i.val + 1 := by omega
              rw [hleq] at hge
              have hsub : i.val + 1 - 1 = i.val := by omega
              rw [hsub] at hge
              omega
          · omega
      · have hcond : ¬ (i < thresholds.len) := by simpa [Slice.len] using hlen
        rw [ite_eq_right hcond]
        simp only [bind_ok]
        rw [ite_eq_left trivial]
        have hile32 : i.val < 2^32 := by
          have h1 : i.val < cap.val := hlt
          have h2 : cap.val ≤ U32.rMax := hcap32
          have h3 : U32.rMax = 4294967295 := by simp [U32.rMax]
          omega
        step*
        · have hxval : x.val = i.val := by
            rw [x_post]; exact cast_u32_usize_val i hile32
          rw [hxval]
          have h1 : (1#u32).val = 1 := rfl
          have hrmax : U32.max = 4294967295 := U32.max_eq
          have h3 : U32.rMax = 4294967295 := by simp [U32.rMax]
          omega
        · have hxval : x.val = i.val := by
            rw [x_post]; exact cast_u32_usize_val i hile32
          have hres1 : result1.val = i.val + 1 := by omega
          have hge : value.val ≥ thr thresholds (result1.val - 1) := by
            have hsub : result1.val - 1 = i.val := by omega
            rw [hsub]
            simp [thr, hlen]
          simp only [LevelLoopInv]
          refine ⟨⟨?_, ?_, ?_, ?_, ?_⟩, ?_⟩
          · omega
          · omega
          · omega
          · right
            exact ⟨by omega, hge⟩
          · intro l hl1 hl2 _
            omega
          · omega
    · have hlt' : ¬ (i < cap) := by simpa using hlt
      rw [ite_eq_right hlt']
      have hieq : i.val = cap.val := by omega
      step*
      simp only [LevelLoopPost]
      refine ⟨hres1, hrescap, ?_, ?_⟩
      · rcases hdisj with ⟨hr, hall⟩ | ⟨hle, hge⟩
        · left
          exact ⟨hr, by intro l hl1 hlc; exact hall l hl1 (by omega)⟩
        · right
          exact hge
      · intro l hl1 hlc hge
        exact hmax l hl1 (by omega) hge
  · refine ⟨?_, hres0.1, hres0.2, Or.inl ⟨rfl, ?_⟩, ?_⟩
    · simp
    · intro l hl1 hli; simp at hli; omega
    · intro l hl1 hli; simp at hli; omega

-- Helper: every U32 value fits in Usize on all supported targets. --
theorem u32_le_usize_rMax (x : Std.U32) : x.val ≤ Usize.rMax := by
  have h := UScalar.hrBounds x
  have h2 : UScalar.rMax .U32 ≤ Usize.rMax := by
    rw [UScalar.rMax, Usize.rMax, U32.rMax]
    cases System.Platform.numBits_eq <;> simp [*]
  omega

@[step]
theorem level_for_experience_spec (total_exp : Std.U64) (fallback cap_level : Std.U32)
    (thresholds : Slice Std.U64)
    (hcap1 : 1 ≤ cap_level.val)
    (hcap_len : cap_level.val < thresholds.length)
    (hzero : (thresholds.val[0]!).val = 0) :
    level_for_experience total_exp fallback cap_level thresholds ⦃ res =>
      let upper := (thresholds.val[cap_level.val]'hcap_len).val
      let value := Nat.min total_exp.val (upper - 1)
      1 ≤ res.val ∧ res.val ≤ cap_level.val ∧
      value ≥ thr thresholds (res.val - 1) ∧
      (∀ l, res.val < l → l ≤ cap_level.val → value < thr thresholds (l - 1)) ∧
      (value ≥ thr thresholds (cap_level.val - 1) → res.val = cap_level.val) ⦄ := by
  unfold level_for_experience
  step as ⟨ o, ho ⟩
  cases o with
  | none =>
    dsimp only at ho
    omega
  | some m =>
    dsimp only at ho
    dsimp only
    step*
    have hcapval : cap.val = cap_level.val := by rw [cap_post]; simp
    have hcap1' : 1 ≤ cap.val := by omega
    have hcap32' : cap.val ≤ U32.rMax := by
      rw [hcapval]; simpa [UScalar.rMax] using UScalar.hrBounds cap_level
    have hcapus' : cap.val ≤ Usize.rMax := by
      rw [hcapval]; exact u32_le_usize_rMax cap_level
    have hres0' : 1 ≤ result.val ∧ result.val ≤ cap.val := ⟨result_post, by omega⟩
    apply WP.spec_mono (level_for_experience_loop_spec thresholds value cap result hcap1' hcap32' hcapus' hres0')
    intro res hpost
    simp only [LevelLoopPost] at hpost
    obtain ⟨hres1, hrescap, hdisj, hmax⟩ := hpost
    have hrescap' : res.val ≤ cap_level.val := by omega
    have hvalue_eq : value.val = Nat.min total_exp.val ((thresholds.val[cap_level.val]'hcap_len).val - 1) := by
      rw [value_post2, ho.2.1]
      have hget := thresholds_getElem!_eq thresholds cap_level.val hcap_len
      rw [hget]
    have hlen0 : 0 < thresholds.length := by omega
    have hzero0 : thr thresholds 0 = 0 := by
      have hget := thresholds_getElem!_eq thresholds 0 hlen0
      simp only [thr, dite_eq_left hlen0]
      rw [← hget]
      exact hzero
    have hge : value.val ≥ thr thresholds (res.val - 1) := by
      rcases hdisj with ⟨hr, hall⟩ | hm
      · exfalso
        have h1 : value.val < thr thresholds (0) := by
          have := hall 1 (by omega) (by omega)
          simpa using this
        rw [hzero0] at h1
        omega
      · exact hm
    have hno : ∀ l, res.val < l → l ≤ cap_level.val → value.val < thr thresholds (l - 1) := by
      intro l hlt hle
      by_contra hlt2
      have hge2 : value.val ≥ thr thresholds (l - 1) := by omega
      have := hmax l (by omega) (by omega) hge2
      omega
    have hcapclamp : value.val ≥ thr thresholds (cap_level.val - 1) → res.val = cap_level.val := by
      intro hvc
      have := hmax cap_level.val (by omega) (by omega) hvc
      omega
    refine ⟨hres1, hrescap', ?_, ?_, ?_⟩
    · rw [← hvalue_eq]; exact hge
    · intro l hlt hle; rw [← hvalue_eq]; exact hno l hlt hle
    · intro h; rw [← hvalue_eq] at h; exact hcapclamp h

theorem level_for_experience_monotone (total1 total2 : Std.U64) (fallback cap_level : Std.U32)
    (thresholds : Slice Std.U64)
    (hcap1 : 1 ≤ cap_level.val) (hcap_len : cap_level.val < thresholds.length)
    (hzero : (thresholds.val[0]!).val = 0) (hle : total1.val ≤ total2.val) :
    ∀ r1 r2, level_for_experience total1 fallback cap_level thresholds = ok r1 →
             level_for_experience total2 fallback cap_level thresholds = ok r2 →
             r1.val ≤ r2.val := by
  intro r1 r2 h1 h2
  have s1 := level_for_experience_spec total1 fallback cap_level thresholds hcap1 hcap_len hzero
  have s2 := level_for_experience_spec total2 fallback cap_level thresholds hcap1 hcap_len hzero
  rw [h1] at s1
  rw [h2] at s2
  simp only [WP.spec_ok] at s1 s2
  obtain ⟨h1lo, h1hi, h1ge, h1no, h1cap⟩ := s1
  obtain ⟨h2lo, h2hi, h2ge, h2no, h2cap⟩ := s2
  have hval_le : Nat.min total1.val ((thresholds.val[cap_level.val]'hcap_len).val - 1)
      ≤ Nat.min total2.val ((thresholds.val[cap_level.val]'hcap_len).val - 1) :=
    min_le_min hle (le_refl _)
  by_contra hnot
  have hlt : r2.val < r1.val := by omega
  have hno2 := h2no r1.val hlt h1hi
  omega

@[step]
theorem resolve_exp_progression_spec (current_exp requested_exp : Std.U64) (current_level cap_level : Std.U32)
    (thresholds : Slice Std.U64)
    (hcap1 : 1 ≤ cap_level.val) (hcap_len : cap_level.val < thresholds.length)
    (hzero : (thresholds.val[0]!).val = 0) :
    resolve_exp_progression current_exp requested_exp current_level cap_level thresholds ⦃ p =>
      p.requested = requested_exp ∧
      p.accepted.val ≤ requested_exp.val ∧
      p.accepted.val + p.discarded.val = requested_exp.val ∧
      p.total_exp.val ≤ (thresholds.val[cap_level.val]'hcap_len).val - 1 ∧
      p.total_exp.val ≥ Nat.min current_exp.val ((thresholds.val[cap_level.val]'hcap_len).val - 1) ∧
      (p.total_exp.val = current_exp.val + p.accepted.val ∨
        (p.total_exp.val = (thresholds.val[cap_level.val]'hcap_len).val - 1 ∧ p.accepted.val = 0)) ∧
      1 ≤ p.level.val ∧ p.level.val ≤ cap_level.val ∧
      p.total_exp.val ≥ thr thresholds (p.level.val - 1) ∧
      (∀ l, p.level.val < l → l ≤ cap_level.val → p.total_exp.val < thr thresholds (l - 1)) ∧
      (p.total_exp.val ≥ thr thresholds (cap_level.val - 1) → p.level.val = cap_level.val) ∧
      (current_exp.val ≤ (thresholds.val[cap_level.val]'hcap_len).val - 1 →
        p.total_exp.val ≥ current_exp.val ∧
        p.total_exp.val = current_exp.val + p.accepted.val ∧
        p.accepted.val = Nat.min requested_exp.val (((thresholds.val[cap_level.val]'hcap_len).val - 1) - current_exp.val)) ∧
      (current_exp.val + requested_exp.val ≤ (thresholds.val[cap_level.val]'hcap_len).val - 1 →
        p.total_exp.val = current_exp.val + requested_exp.val ∧
        p.accepted.val = requested_exp.val ∧ p.discarded.val = 0) ∧
      ((thresholds.val[cap_level.val]'hcap_len).val - 1 < current_exp.val + requested_exp.val →
        p.total_exp.val = (thresholds.val[cap_level.val]'hcap_len).val - 1) ⦄ := by
  unfold resolve_exp_progression
  step as ⟨ o, ho ⟩
  cases o with
  | none =>
    dsimp only at ho
    omega
  | some m =>
    dsimp only at ho
    dsimp only
    step*
    have hmv : m.val = (thresholds.val[cap_level.val]'hcap_len).val - 1 := by
      rw [ho.2.1, thresholds_getElem!_eq thresholds cap_level.val hcap_len]
    have htot_le : award.total_exp.val ≤ (thresholds.val[cap_level.val]'hcap_len).val - 1 := by
      rw [← hmv]; exact award_post2
    have hmin_eq : Nat.min award.total_exp.val ((thresholds.val[cap_level.val]'hcap_len).val - 1) = award.total_exp.val :=
      min_eq_left htot_le
    have hmin_ge : Nat.min current_exp.val ((thresholds.val[cap_level.val]'hcap_len).val - 1)
        ≤ award.total_exp.val := by
      have h3 := award_post3
      rw [hmv] at h3
      exact h3
    have hdisj : award.total_exp.val = current_exp.val + award.accepted.val ∨
        (award.total_exp.val = (thresholds.val[cap_level.val]'hcap_len).val - 1 ∧ award.accepted.val = 0) := by
      have h4 := award_post4
      rw [hmv] at h4
      exact h4
    refine ⟨requested_exp_post, award_post, award_post1, htot_le, hmin_ge, hdisj,
      level_post, level_post1, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · rwa [hmin_eq] at level_post2
    · intro l hlt hle
      rw [hmin_eq] at level_post3
      exact level_post3 l hlt hle
    · intro h
      rw [hmin_eq] at level_post4
      exact level_post4 h
    · intro hc
      have hcm : current_exp.val ≤ m.val := by rw [hmv]; exact hc
      have h5 := award_post5 hcm
      refine ⟨h5.1, h5.2.1, ?_⟩
      have h5b := h5.2.2
      rw [hmv] at h5b
      exact h5b
    · intro h
      have hcm : current_exp.val + requested_exp.val ≤ m.val := by rw [hmv]; exact h
      have h6 := award_post6 hcm
      exact ⟨h6.1, h6.2.1, h6.2.2⟩
    · intro h
      have h7 : m.val < current_exp.val + requested_exp.val := by rw [hmv]; exact h
      have h7b := award_post7 h7
      rw [hmv] at h7b
      exact h7b
end ProgressionLean.Proofs
