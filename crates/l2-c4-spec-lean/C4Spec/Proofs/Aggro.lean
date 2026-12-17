import C4Spec.Aggro
import C4Spec.Proofs.WorldRules

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Aggro

open C4Spec.Aggro
open C4Spec.WorldRules

/-! Clean-room proofs for the D4 aggro, hate-table, target-validity and
targeting models. Every public theorem is audited in
`C4Spec/CheckAxioms.lean`. -/

/-! ### Social aggro -/

theorem socialAssist_false_of_same_id (helperId attackedId : Int) (ha hal hic sc : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool) (h : helperId = attackedId) :
    socialAssist helperId attackedId ha hal hic sc hc ac hd ai dx dy dz r los = false := by
  have hdec : decide (helperId ≠ attackedId) = false := by
    rw [h, decide_eq_false_iff_not]
    exact fun hh => hh rfl
  unfold socialAssist
  simp only [hdec, Bool.false_and]

theorem socialAssist_false_of_not_attackable (helperId attackedId : Int) (hal hic sc : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool) :
    socialAssist helperId attackedId false hal hic sc hc ac hd ai dx dy dz r los = false := by
  unfold socialAssist
  simp only [Bool.and_false, Bool.false_and]

theorem socialAssist_false_of_dead (helperId attackedId : Int) (ha hic sc : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool) :
    socialAssist helperId attackedId ha false hic sc hc ac hd ai dx dy dz r los = false := by
  unfold socialAssist
  simp only [Bool.and_false, Bool.false_and]

theorem socialAssist_false_of_in_combat (helperId attackedId : Int) (ha hal : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool) :
    socialAssist helperId attackedId ha hal true false hc ac hd ai dx dy dz r los = false := by
  unfold socialAssist
  simp only [Bool.not_true, Bool.or_false, Bool.and_false, Bool.false_and]

theorem socialAssist_false_of_clan (helperId attackedId : Int) (ha hal hic sc : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool) (h : hc ≠ ac) :
    socialAssist helperId attackedId ha hal hic sc hc ac hd ai dx dy dz r los = false := by
  have hd' : decide (hc = ac) = false := by rw [decide_eq_false_iff_not]; exact h
  unfold socialAssist
  simp only [hd', Bool.and_false, Bool.false_and]

theorem socialAssist_false_of_targeting_attacker (helperId attackedId : Int) (ha hal hic : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool) (h : hd = ai) (hai : ai ≠ 0) :
    socialAssist helperId attackedId ha hal hic false hc ac hd ai dx dy dz r los = false := by
  have hdest : decide (hd ≠ ai) = false := by rw [decide_eq_false_iff_not]; omega
  have hzero : decide (ai = 0) = false := by rw [decide_eq_false_iff_not]; exact hai
  unfold socialAssist
  simp only [hdest, hzero, Bool.false_or, Bool.and_false, Bool.false_and]

theorem socialAssist_false_of_radius (helperId attackedId : Int) (ha hal hic sc : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool)
    (h : r * r < dx * dx + dy * dy) :
    socialAssist helperId attackedId ha hal hic sc hc ac hd ai dx dy dz r los = false := by
  have hd' : decide (dx * dx + dy * dy ≤ r * r) = false := by
    rw [decide_eq_false_iff_not]; omega
  unfold socialAssist
  simp only [hd', Bool.and_false, Bool.false_and]

theorem socialAssist_false_of_z (helperId attackedId : Int) (ha hal hic sc : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool)
    (h : maxAssistZDifference < Int.natAbs dz) :
    socialAssist helperId attackedId ha hal hic sc hc ac hd ai dx dy dz r los = false := by
  have hd' : decide (Int.natAbs dz ≤ maxAssistZDifference) = false := by
    rw [decide_eq_false_iff_not]; omega
  unfold socialAssist
  simp only [hd', Bool.and_false, Bool.false_and]

theorem socialAssist_false_of_no_los (helperId attackedId : Int) (ha hal hic sc : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) :
    socialAssist helperId attackedId ha hal hic sc hc ac hd ai dx dy dz r false = false := by
  unfold socialAssist
  simp only [Bool.and_false]

theorem socialAssist_true_of (helperId attackedId : Int) (ha hal hic sc : Bool)
    (hc ac : String) (hd ai dx dy dz r : Int) (los : Bool)
    (h1 : helperId ≠ attackedId) (h2 : ha = true) (h3 : hal = true)
    (h4 : sc = true ∨ hic = false) (h5 : hc = ac)
    (h6 : sc = true ∨ ai = 0 ∨ hd ≠ ai)
    (h7 : dx * dx + dy * dy ≤ r * r) (h8 : Int.natAbs dz ≤ maxAssistZDifference)
    (h9 : los = true) :
    socialAssist helperId attackedId ha hal hic sc hc ac hd ai dx dy dz r los = true := by
  have h1' : decide (helperId ≠ attackedId) = true := decide_eq_true h1
  have h4' : (sc || !hic) = true := by
    cases hsc : sc <;> cases hhic : hic <;> simp_all
  have h5' : decide (hc = ac) = true := decide_eq_true h5
  have h6' : (sc || decide (ai = 0) || decide (hd ≠ ai)) = true := by
    cases hsc : sc with
    | true => simp
    | false =>
      cases h6 with
      | inl h => exact absurd h (by simp [hsc])
      | inr h =>
        cases h with
        | inl h => simp [decide_eq_true h]
        | inr h => simp [decide_eq_true h]
  have h7' : decide (dx * dx + dy * dy ≤ r * r) = true := decide_eq_true h7
  have h8' : decide (Int.natAbs dz ≤ maxAssistZDifference) = true := decide_eq_true h8
  unfold socialAssist
  rw [h1', h2, h3, h4', h5', h6', h7', h8', h9]
  simp

theorem socialAssist_known :
    socialAssist 2 1 true true false false "orc" "orc" 0 10 100 0 0 300 true = true ∧
      socialAssist 2 1 true true false false "elf" "orc" 0 10 100 0 0 300 true = false ∧
      socialAssist 2 1 true true false false "orc" "orc" 0 10 300 0 0 300 true = true ∧
      socialAssist 2 1 true true false false "orc" "orc" 0 10 301 0 0 300 true = false ∧
      socialAssist 2 1 true true false false "orc" "orc" 0 10 100 0 600 300 true = true ∧
      socialAssist 2 1 true true false false "orc" "orc" 0 10 100 0 601 300 true = false ∧
      socialAssist 2 1 true true true false "orc" "orc" 0 10 100 0 0 300 true = false ∧
      socialAssist 2 1 true true true true "orc" "orc" 0 10 100 0 0 300 true = true ∧
      socialAssist 2 1 true true false false "orc" "orc" 10 10 100 0 0 300 true = false ∧
      socialAssist 2 1 true true false true "orc" "orc" 10 10 100 0 0 300 true = true ∧
      socialAssist 1 1 true true false false "orc" "orc" 0 10 100 0 0 300 true = false ∧
      socialAssist 2 1 false true false false "orc" "orc" 0 10 100 0 0 300 true = false ∧
      socialAssist 2 1 true false false false "orc" "orc" 0 10 100 0 0 300 true = false ∧
      socialAssist 2 1 true true false false "orc" "orc" 0 10 100 0 0 300 false = false := by
  unfold socialAssist maxAssistZDifference
  decide

theorem notifyClanGate_iff (attackedClan : String) (radius : Int) (attackerDead : Bool) :
    notifyClanGate attackedClan radius attackerDead = true ↔
      attackedClan ≠ "" ∧ 0 < radius ∧ attackerDead = false := by
  unfold notifyClanGate
  simp only [Bool.and_eq_true, decide_eq_true_eq]
  constructor
  · rintro ⟨⟨h1, h2⟩, h3⟩
    refine ⟨h1, h2, ?_⟩
    cases attackerDead <;> simp_all
  · rintro ⟨h1, h2, h3⟩
    exact ⟨⟨h1, h2⟩, by simp [h3]⟩

theorem notifyClanGate_known :
    notifyClanGate "orc" 300 false = true ∧ notifyClanGate "" 300 false = false ∧
      notifyClanGate "orc" 0 false = false ∧ notifyClanGate "orc" 300 true = false := by
  unfold notifyClanGate
  decide


/-! ### Helper equation lemmas (definitional unfolding of the recursive models) -/

private theorem mostHated_cons (e : HateEntry) (rest : List HateEntry) :
    mostHated (e :: rest) =
      (match mostHated rest with
       | none => if 0 < e.hate then some e else none
       | some b => if b.hate ≤ e.hate then some e else some b) := rfl

private theorem hateOf_cons (e : HateEntry) (rest : List HateEntry) (target : Nat) :
    hateOf (e :: rest) target =
      (if e.target = target then e.hate else hateOf rest target) := rfl

private theorem upsert_cons (e : HateEntry) (rest : List HateEntry) (target : Nat)
    (f : Rat → Rat) :
    upsert (e :: rest) target f =
      (if e.target = target then { e with hate := f e.hate } :: rest
       else e :: upsert rest target f) := rfl

private theorem upsert_nil (target : Nat) (f : Rat → Rat) :
    upsert [] target f = [{ target := target, hate := f 0 }] := rfl

/-! ### Hate arithmetic and selection -/

theorem fromDamage_nonneg (raw : Option Rat) : 0 ≤ fromDamage raw := by
  cases raw with
  | none => simp [fromDamage]
  | some d =>
    have hred : fromDamage (some d) = (if d ≤ 0 then 0 else d) := rfl
    rw [hred]
    by_cases h : d ≤ 0
    · rw [if_pos h]; exact Rat.le_refl
    · rw [if_neg h]; exact Rat.le_of_lt (Rat.not_le.mp h)

theorem fromDamage_none : fromDamage none = 0 := rfl

theorem fromDamage_of_nonneg {d : Rat} (h : 0 ≤ d) : fromDamage (some d) = d := by
  have hred : fromDamage (some d) = (if d ≤ 0 then 0 else d) := rfl
  rw [hred]
  by_cases h0 : d ≤ 0
  · have : d = 0 := by grind
    rw [if_pos h0, this]
  · rw [if_neg h0]

theorem fromDamage_of_nonpos {d : Rat} (h : d ≤ 0) : fromDamage (some d) = 0 := by
  have hred : fromDamage (some d) = (if d ≤ 0 then 0 else d) := rfl
  rw [hred, if_pos h]

theorem fromDamage_known :
    fromDamage none = 0 ∧ fromDamage (some 0) = 0 ∧
      fromDamage (some (-50)) = 0 ∧ fromDamage (some 12.5) = 12.5 ∧
      fromDamage (some 100) = 100 := by
  refine ⟨rfl, ?_, ?_, ?_, ?_⟩
  · exact fromDamage_of_nonpos (Rat.le_refl)
  · exact fromDamage_of_nonpos (by grind)
  · exact fromDamage_of_nonneg (by grind)
  · exact fromDamage_of_nonneg (by grind)

theorem aggroValue_none : aggroValue none = 0 := rfl

theorem addHate_zero (hate : Rat) : addHate hate 0 = hate + 1 := by
  unfold addHate engageHate
  rw [if_pos (rfl : (0 : Rat) = 0)]
  grind

theorem addHate_of_ne_zero {hate aggro : Rat} (h : aggro ≠ 0) :
    addHate hate aggro = hate + aggro := by
  unfold addHate
  rw [if_neg h]
  grind

theorem addHate_gt_of_nonneg {hate aggro : Rat} (h : 0 ≤ aggro) :
    hate < addHate hate aggro := by
  unfold addHate engageHate
  by_cases h0 : aggro = 0
  · rw [if_pos h0, h0]; grind
  · rw [if_neg h0]; grind

theorem addHate_known :
    addHate 10 0 = 11 ∧ addHate 10 5 = 15 ∧ addHate 10 (-3) = 7 ∧ addHate 0 0 = 1 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [addHate_zero]; grind
  · rw [addHate_of_ne_zero (by grind)]; grind
  · rw [addHate_of_ne_zero (by grind)]; grind
  · rw [addHate_zero]; grind

theorem mostHated_positive (entries : List HateEntry) {e : HateEntry}
    (h : mostHated entries = some e) : 0 < e.hate := by
  induction entries generalizing e with
  | nil => simp [mostHated] at h
  | cons head rest ih =>
    rw [mostHated_cons] at h
    cases hr : mostHated rest with
    | none =>
      rw [hr] at h
      dsimp only at h
      by_cases hpos : 0 < head.hate
      · rw [if_pos hpos] at h
        simp only [Option.some.injEq] at h
        rw [← h]
        exact hpos
      · rw [if_neg hpos] at h
        simp at h
    | some b =>
      rw [hr] at h
      dsimp only at h
      by_cases hle : b.hate ≤ head.hate
      · rw [if_pos hle] at h
        simp only [Option.some.injEq] at h
        have hb := ih hr
        rw [← h]
        grind
      · rw [if_neg hle] at h
        simp only [Option.some.injEq] at h
        rw [← h]
        exact ih hr

theorem mostHated_mem (entries : List HateEntry) {e : HateEntry}
    (h : mostHated entries = some e) : e ∈ entries := by
  induction entries generalizing e with
  | nil => simp [mostHated] at h
  | cons head rest ih =>
    rw [mostHated_cons] at h
    cases hr : mostHated rest with
    | none =>
      rw [hr] at h
      dsimp only at h
      by_cases hpos : 0 < head.hate
      · rw [if_pos hpos] at h
        simp only [Option.some.injEq] at h
        rw [← h]
        exact List.mem_cons_self
      · rw [if_neg hpos] at h
        simp at h
    | some b =>
      rw [hr] at h
      dsimp only at h
      by_cases hle : b.hate ≤ head.hate
      · rw [if_pos hle] at h
        simp only [Option.some.injEq] at h
        rw [← h]
        exact List.mem_cons_self
      · rw [if_neg hle] at h
        simp only [Option.some.injEq] at h
        rw [← h]
        exact List.mem_cons_of_mem head (ih hr)

theorem mostHated_none_iff (entries : List HateEntry) :
    mostHated entries = none ↔ ∀ x ∈ entries, x.hate ≤ 0 := by
  induction entries with
  | nil => simp [mostHated]
  | cons head rest ih =>
    rw [mostHated_cons]
    cases hr : mostHated rest with
    | none =>
      dsimp only
      have hrest := ih.mp hr
      constructor
      · intro h x hx
        cases hx with
        | head =>
          by_cases hpos : 0 < head.hate
          · rw [if_pos hpos] at h; simp at h
          · grind
        | tail _ hm => exact hrest x hm
      · intro hall
        have hh : ¬ 0 < head.hate := by
          have := hall head List.mem_cons_self
          grind
        rw [if_neg hh]
    | some b =>
      dsimp only
      have hpos := mostHated_positive rest hr
      have hmem := mostHated_mem rest hr
      constructor
      · intro h
        by_cases hle : b.hate ≤ head.hate
        · rw [if_pos hle] at h; simp at h
        · rw [if_neg hle] at h; simp at h
      · intro hall
        exact absurd (hall b (List.mem_cons_of_mem head hmem)) (Rat.not_le.mpr hpos)

theorem mostHated_le_of_mem (entries : List HateEntry) {e : HateEntry}
    (h : mostHated entries = some e) : ∀ x ∈ entries, x.hate ≤ e.hate := by
  induction entries generalizing e with
  | nil => simp [mostHated] at h
  | cons head rest ih =>
    rw [mostHated_cons] at h
    cases hr : mostHated rest with
    | none =>
      rw [hr] at h
      dsimp only at h
      by_cases hpos : 0 < head.hate
      · rw [if_pos hpos] at h
        simp only [Option.some.injEq] at h
        intro x hx
        cases hx with
        | head => rw [← h]; exact Rat.le_refl
        | tail _ hm =>
          have hrest := (mostHated_none_iff rest).mp hr x hm
          rw [← h]
          grind
      · rw [if_neg hpos] at h
        simp at h
    | some b =>
      rw [hr] at h
      dsimp only at h
      by_cases hle : b.hate ≤ head.hate
      · rw [if_pos hle] at h
        simp only [Option.some.injEq] at h
        have hrest := ih hr
        intro x hx
        cases hx with
        | head => rw [← h]; exact Rat.le_refl
        | tail _ hm => rw [← h]; exact Rat.le_trans (hrest x hm) hle
      · rw [if_neg hle] at h
        simp only [Option.some.injEq] at h
        have hrest := ih hr
        intro x hx
        cases hx with
        | head => rw [← h]; grind
        | tail _ hm => rw [← h]; exact hrest x hm

theorem mostHated_none_of_all_nonpos (entries : List HateEntry)
    (h : ∀ x ∈ entries, x.hate ≤ 0) : mostHated entries = none :=
  (mostHated_none_iff entries).mpr h

theorem mostHated_some_of_pos (entries : List HateEntry) {e : HateEntry}
    (hmem : e ∈ entries) (hpos : 0 < e.hate) : mostHated entries ≠ none := by
  intro hnone
  have := (mostHated_none_iff entries).mp hnone e hmem
  exact Rat.not_le.mpr hpos this

theorem mostHated_tie_head (e : HateEntry) (rest : List HateEntry)
    (hpos : 0 < e.hate) {b : HateEntry} (hb : mostHated rest = some b)
    (hle : b.hate ≤ e.hate) : mostHated (e :: rest) = some e := by
  rw [mostHated_cons]
  cases hr : mostHated rest with
  | none => rw [hr] at hb; cases hb
  | some b' =>
    rw [hr] at hb
    simp only [Option.some.injEq] at hb
    subst hb
    dsimp only
    rw [if_pos hle]

theorem mostHated_lower_head (e : HateEntry) (rest : List HateEntry) {b : HateEntry}
    (hb : mostHated rest = some b) (hlt : e.hate < b.hate) :
    mostHated (e :: rest) = some b := by
  rw [mostHated_cons]
  cases hr : mostHated rest with
  | none => rw [hr] at hb; cases hb
  | some b' =>
    rw [hr] at hb
    simp only [Option.some.injEq] at hb
    subst hb
    dsimp only
    rw [if_neg (Rat.not_le.mpr hlt)]

theorem mostHated_tie_earliest (pre : List HateEntry) (e : HateEntry)
    (suffix : List HateEntry)
    (hpos : 0 < e.hate)
    (hpre : ∀ x ∈ pre, x.hate < e.hate)
    (hsuf : ∀ x ∈ suffix, x.hate ≤ e.hate) :
    mostHated (pre ++ e :: suffix) = some e := by
  induction pre with
  | nil =>
    rw [List.nil_append, mostHated_cons]
    cases hms : mostHated suffix with
    | none =>
      dsimp only
      rw [if_pos hpos]
    | some b =>
      dsimp only
      have hb : b.hate ≤ e.hate := hsuf b (mostHated_mem suffix hms)
      rw [if_pos hb]
  | cons head rest ih =>
    have hhead : head.hate < e.hate := hpre head List.mem_cons_self
    have hih := ih (fun x hx => hpre x (List.mem_cons_of_mem head hx))
    rw [List.cons_append, mostHated_cons, hih]
    dsimp only
    rw [if_neg (Rat.not_le.mpr hhead)]

private def mkEntry (target : Nat) (hate : Rat) : HateEntry :=
  { target := target, hate := hate }

theorem mostHated_known :
    mostHated [mkEntry 1 10] = some (mkEntry 1 10) ∧
      mostHated [mkEntry 1 10, mkEntry 2 100] = some (mkEntry 2 100) ∧
      mostHated [mkEntry 1 10, mkEntry 2 10] = some (mkEntry 1 10) ∧
      mostHated [mkEntry 1 0] = none ∧
      mostHated [mkEntry 1 0, mkEntry 2 0] = none := by
  decide

/-! ### Hate-table transitions -/

theorem hateOf_nil (target : Nat) : hateOf [] target = 0 := rfl

theorem hateOf_cons_self (e : HateEntry) (rest : List HateEntry) :
    hateOf (e :: rest) e.target = e.hate := by
  rw [hateOf_cons, if_pos rfl]

theorem hateOf_cons_other (e : HateEntry) (rest : List HateEntry) (target : Nat)
    (h : e.target ≠ target) : hateOf (e :: rest) target = hateOf rest target := by
  rw [hateOf_cons, if_neg h]

theorem hateOf_upsert_self (t : List HateEntry) (target : Nat) (f : Rat → Rat) :
    hateOf (upsert t target f) target = f (hateOf t target) := by
  induction t with
  | nil => rw [upsert_nil, hateOf_cons, if_pos rfl, hateOf_nil]
  | cons e rest ih =>
    by_cases h : e.target = target
    · have hu : upsert (e :: rest) target f = { e with hate := f e.hate } :: rest := by
        rw [upsert_cons, if_pos h]
      rw [hu, hateOf_cons, hateOf_cons]
      simp [h]
    · have hu : upsert (e :: rest) target f = e :: upsert rest target f := by
        rw [upsert_cons, if_neg h]
      rw [hu, hateOf_cons, hateOf_cons]
      simp only [if_neg h]
      exact ih

theorem hateOf_upsert_other (t : List HateEntry) (target other : Nat) (f : Rat → Rat)
    (h : other ≠ target) : hateOf (upsert t target f) other = hateOf t other := by
  induction t with
  | nil =>
    rw [upsert_nil, hateOf_cons, if_neg (fun ht => h ht.symm), hateOf_nil]
  | cons e rest ih =>
    by_cases he : e.target = target
    · have hne : e.target ≠ other := by intro hh; exact h (hh.symm.trans he)
      rw [upsert_cons, if_pos he, hateOf_cons, hateOf_cons]
      simp [hne]
    · rw [upsert_cons, if_neg he, hateOf_cons, hateOf_cons]
      by_cases ho : e.target = other
      · rw [if_pos ho, if_pos ho]
      · rw [if_neg ho, if_neg ho]
        exact ih

theorem hateOf_mapHate (t : List HateEntry) (f : Rat → Rat) (hf0 : f 0 = 0)
    (target : Nat) :
    hateOf (t.map (fun e => { e with hate := f e.hate })) target = f (hateOf t target) := by
  induction t with
  | nil => simp [hateOf_nil, hf0]
  | cons e rest ih =>
    rw [List.map_cons, hateOf_cons]
    by_cases h : e.target = target
    · have h' : ({ e with hate := f e.hate } : HateEntry).target = target := h
      rw [if_pos h', hateOf_cons, if_pos h]
    · have h' : ({ e with hate := f e.hate } : HateEntry).target ≠ target := h
      rw [if_neg h', hateOf_cons, if_neg h]
      exact ih

theorem hateOf_filter_ne (t : List HateEntry) (removed other : Nat) (h : other ≠ removed) :
    hateOf (t.filter (fun e => e.target ≠ removed)) other = hateOf t other := by
  induction t with
  | nil => rfl
  | cons e rest ih =>
    by_cases he : e.target = removed
    · have hne : e.target ≠ other := by omega
      have hf : List.filter (fun x : HateEntry => x.target ≠ removed) (e :: rest) =
          List.filter (fun x : HateEntry => x.target ≠ removed) rest := by
        rw [List.filter_cons]
        have hb : decide (e.target ≠ removed) = false := by
          rw [decide_eq_false_iff_not]; intro hh; exact hh he
        simp [hb]
      rw [hf, hateOf_cons, if_neg hne]
      exact ih
    · have hf : List.filter (fun x : HateEntry => x.target ≠ removed) (e :: rest) =
          e :: List.filter (fun x : HateEntry => x.target ≠ removed) rest := by
        rw [List.filter_cons]
        have hb : decide (e.target ≠ removed) = true := decide_eq_true he
        simp [hb]
      rw [hf, hateOf_cons, hateOf_cons]
      by_cases ho : e.target = other
      · rw [if_pos ho, if_pos ho]
      · rw [if_neg ho, if_neg ho]
        exact ih

theorem hateOf_filter_self (t : List HateEntry) (target : Nat) :
    hateOf (t.filter (fun e => e.target ≠ target)) target = 0 := by
  induction t with
  | nil => rfl
  | cons e rest ih =>
    by_cases he : e.target = target
    · have hf : List.filter (fun x : HateEntry => x.target ≠ target) (e :: rest) =
          List.filter (fun x : HateEntry => x.target ≠ target) rest := by
        rw [List.filter_cons]
        have hb : decide (e.target ≠ target) = false := by
          rw [decide_eq_false_iff_not]; intro hh; exact hh he
        simp [hb]
      rw [hf]; exact ih
    · have hf : List.filter (fun x : HateEntry => x.target ≠ target) (e :: rest) =
          e :: List.filter (fun x : HateEntry => x.target ≠ target) rest := by
        rw [List.filter_cons]
        have hb : decide (e.target ≠ target) = true := decide_eq_true he
        simp [hb]
      rw [hf, hateOf_cons, if_neg he, ih]

theorem addDamageHate_hateOf_self (t : List HateEntry) (target : Nat) (aggro : Option Rat) :
    hateOf (addDamageHate t target aggro) target =
      addHate (hateOf t target) (aggroValue aggro) := by
  unfold addDamageHate
  rw [hateOf_upsert_self]

theorem addDamageHate_hateOf_other (t : List HateEntry) (target other : Nat)
    (aggro : Option Rat) (h : other ≠ target) :
    hateOf (addDamageHate t target aggro) other = hateOf t other := by
  unfold addDamageHate
  exact hateOf_upsert_other t target other _ h

theorem subClamp_self (red : Rat) : subClamp red red = 0 := by
  unfold subClamp
  rw [if_pos (by grind)]

theorem subClamp_zero {red : Rat} (h : 0 ≤ red) : subClamp 0 red = 0 := by
  unfold subClamp
  rw [if_pos (by grind)]

theorem reduceAmount_none : reduceAmount none = 0 := rfl

theorem reduceAmount_nonneg (a : Option Rat) : 0 ≤ reduceAmount a := by
  cases a with
  | none => simp [reduceAmount]
  | some x =>
    have hred : reduceAmount (some x) = (if x ≤ 0 then 0 else x) := rfl
    rw [hred]
    by_cases h : x ≤ 0
    · rw [if_pos h]; exact Rat.le_refl
    · rw [if_neg h]; exact Rat.le_of_lt (Rat.not_le.mp h)

theorem reduceAggro_hateOf_self (t : List HateEntry) (target : Nat) (amount : Option Rat) :
    hateOf (reduceAggro t (some target) amount) target =
      if reduceAmount amount = 0 then hateOf t target
      else subClamp (hateOf t target) (reduceAmount amount) := by
  unfold reduceAggro
  by_cases h : reduceAmount amount = 0
  · simp [h]
  · simp only [h, if_false]
    rw [hateOf_upsert_self]

theorem reduceAggro_hateOf_other (t : List HateEntry) (target other : Nat)
    (amount : Option Rat) (h : other ≠ target) :
    hateOf (reduceAggro t (some target) amount) other = hateOf t other := by
  unfold reduceAggro
  by_cases hred : reduceAmount amount = 0
  · simp [hred]
  · simp only [hred, if_false]
    exact hateOf_upsert_other t target other _ h

theorem reduceAggro_all_hateOf (t : List HateEntry) (other : Nat) (amount : Option Rat) :
    hateOf (reduceAggro t none amount) other =
      if reduceAmount amount = 0 then hateOf t other
      else subClamp (hateOf t other) (reduceAmount amount) := by
  unfold reduceAggro
  by_cases hred : reduceAmount amount = 0
  · simp [hred]
  · simp only [hred, if_false]
    rw [hateOf_mapHate t (fun x => subClamp x (reduceAmount amount))
      (subClamp_zero (reduceAmount_nonneg amount)) other]

theorem removeAggroTarget_hateOf_self (t : List HateEntry) (target : Nat) :
    hateOf (removeAggroTarget t target) target = 0 := by
  unfold removeAggroTarget
  exact hateOf_filter_self t target

theorem removeAggroTarget_hateOf_other (t : List HateEntry) (target other : Nat)
    (h : other ≠ target) :
    hateOf (removeAggroTarget t target) other = hateOf t other := by
  unfold removeAggroTarget
  exact hateOf_filter_ne t target other h

theorem enterCombatHate_hateOf_self (t : List HateEntry) (target : Nat) (skip : Bool) :
    hateOf (enterCombatHate t target skip) target =
      if skip then hateOf t target
      else (if hateOf t target ≤ 0 then engageHate else hateOf t target) := by
  unfold enterCombatHate
  by_cases hs : skip = true
  · simp [hs]
  · rw [if_neg hs, hateOf_upsert_self, if_neg hs]

theorem enterCombatHate_hateOf_other (t : List HateEntry) (target other : Nat)
    (skip : Bool) (h : other ≠ target) :
    hateOf (enterCombatHate t target skip) other = hateOf t other := by
  unfold enterCombatHate
  by_cases hs : skip = true
  · simp [hs]
  · simp only [hs, if_false]
    exact hateOf_upsert_other t target other _ h

theorem enterCombatHate_skip (t : List HateEntry) (target : Nat) :
    enterCombatHate t target true = t := by
  simp [enterCombatHate]

/-! ### Target validity matrix -/

theorem targetValid_false_of_zero_id (self : Bool) (kind : TargetKind) (state : TargetState)
    (sg cga pgb ngs : Bool) :
    targetValid 0 self kind state sg cga pgb ngs = false := by
  unfold targetValid
  simp

theorem targetValid_false_of_self (targetId : Nat) (kind : TargetKind) (state : TargetState)
    (sg cga pgb ngs : Bool) :
    targetValid targetId true kind state sg cga pgb ngs = false := by
  unfold targetValid
  simp

theorem targetValid_false_of_passive (targetId : Nat) (self : Bool) (kind : TargetKind)
    (state : TargetState) (sg cga ngs : Bool) :
    targetValid targetId self kind state sg cga true ngs = false := by
  unfold targetValid
  simp

theorem targetValid_false_of_nonGuardSiege (targetId : Nat) (self : Bool) (kind : TargetKind)
    (state : TargetState) (sg cga pgb : Bool) :
    targetValid targetId self kind state sg cga pgb true = false := by
  unfold targetValid
  simp

theorem targetValid_false_of_dead (targetId : Nat) (self : Bool) (kind : TargetKind)
    (sg cga pgb ngs : Bool) :
    targetValid targetId self kind .dead sg cga pgb ngs = false := by
  unfold targetValid
  simp

theorem targetValid_false_of_fakeDead (targetId : Nat) (self : Bool) (kind : TargetKind)
    (sg cga pgb ngs : Bool) :
    targetValid targetId self kind .fakeDead sg cga pgb ngs = false := by
  unfold targetValid
  simp

theorem targetValid_false_of_offline (targetId : Nat) (self : Bool) (kind : TargetKind)
    (sg cga pgb ngs : Bool) :
    targetValid targetId self kind .offline sg cga pgb ngs = false := by
  unfold targetValid
  simp

theorem targetValid_false_of_stale (targetId : Nat) (self : Bool) (kind : TargetKind)
    (sg cga pgb ngs : Bool) :
    targetValid targetId self kind .stale sg cga pgb ngs = false := by
  unfold targetValid
  simp

theorem targetValid_false_of_npc (targetId : Nat) (self : Bool) (state : TargetState)
    (sg cga pgb ngs : Bool) :
    targetValid targetId self .npc state sg cga pgb ngs = false := by
  unfold targetValid TargetKind.isConfusion TargetKind.playableLike
  simp

theorem targetValid_false_of_siegeGuard_denied (targetId : Nat) (self : Bool)
    (kind : TargetKind) (state : TargetState) (pgb ngs : Bool) :
    targetValid targetId self kind state true false pgb ngs = false := by
  unfold targetValid
  simp

theorem targetValid_true_of_playable (targetId : Nat) (kind : TargetKind) (state : TargetState)
    (cga pgb ngs : Bool)
    (h1 : 0 < targetId) (h2 : kind.playableLike = true)
    (h3 : state = .alive) (h4 : pgb = false) (h5 : ngs = false) :
    targetValid targetId false kind state false cga pgb ngs = true := by
  unfold targetValid
  have h1' : decide (0 < targetId) = true := decide_eq_true h1
  have h3' : decide (state = .alive) = true := decide_eq_true h3
  simp [h1', h2, h3', h4, h5]

theorem targetValid_iff (targetId : Nat) (self : Bool) (kind : TargetKind)
    (state : TargetState) (sg cga pgb ngs : Bool) :
    targetValid targetId self kind state sg cga pgb ngs = true ↔
      0 < targetId ∧ (sg = false ∨ cga = true) ∧ self = false ∧ pgb = false ∧
        ngs = false ∧ state = .alive ∧
        (kind.isConfusion = true ∨ kind.playableLike = true ∨
          (sg = true ∧ kind = .flag)) := by
  unfold targetValid
  simp only [Bool.and_eq_true, Bool.or_eq_true, Bool.not_eq_true', decide_eq_true_eq]
  grind

theorem targetValid_true_of_confusion (targetId : Nat) (kind : TargetKind)
    (state : TargetState) (sg cga pgb ngs : Bool) (h1 : 0 < targetId)
    (h2 : kind.isConfusion = true) (h3 : sg = false ∨ cga = true)
    (h4 : state = .alive) (h5 : pgb = false) (h6 : ngs = false) :
    targetValid targetId false kind state sg cga pgb ngs = true := by
  rw [targetValid_iff]
  exact ⟨h1, h3, rfl, h5, h6, h4, Or.inl h2⟩

theorem targetValid_true_of_flag (targetId : Nat) (cga : Bool) (h1 : 0 < targetId)
    (h2 : cga = true) :
    targetValid targetId false .flag .alive true cga false false = true := by
  rw [targetValid_iff]
  exact ⟨h1, Or.inr h2, rfl, rfl, rfl, rfl, Or.inr (Or.inr ⟨rfl, rfl⟩)⟩

theorem targetValid_true_of_playable_guard (targetId : Nat) (kind : TargetKind)
    (state : TargetState) (cga pgb ngs : Bool) (h1 : 0 < targetId)
    (h2 : kind.playableLike = true) (h3 : cga = true) (h4 : state = .alive)
    (h5 : pgb = false) (h6 : ngs = false) :
    targetValid targetId false kind state true cga pgb ngs = true := by
  rw [targetValid_iff]
  exact ⟨h1, Or.inr h3, rfl, h5, h6, h4, Or.inr (Or.inl h2)⟩

theorem targetValid_known :
    targetValid 5 false .player .alive false false false false = true ∧
      targetValid 5 false .hotBot .alive false false false false = true ∧
      targetValid 5 false .summon .alive false false false false = true ∧
      targetValid 5 false .npc .alive false false false false = false ∧
      targetValid 5 false .confusionNpc .alive false false false false = true ∧
      targetValid 5 false .player .dead false false false false = false ∧
      targetValid 5 false .player .fakeDead false false false false = false ∧
      targetValid 5 false .player .offline false false false false = false ∧
      targetValid 5 false .player .stale false false false false = false ∧
      targetValid 5 true .player .alive false false false false = false ∧
      targetValid 5 false .player .alive false false true false = false ∧
      targetValid 5 false .player .alive false false false true = false ∧
      targetValid 5 false .player .alive true true false false = true ∧
      targetValid 5 false .player .alive true false false false = false ∧
      targetValid 5 false .flag .alive true true false false = true := by
  decide

theorem targetCanEngage_iff (targetId : Nat) (self : Bool) (kind : TargetKind)
    (state : TargetState) (sg cga pgb ngs : Bool) :
    targetCanEngage targetId self kind state sg cga pgb ngs = true ↔
      targetValid targetId self kind state sg cga pgb ngs = true ∧
        kind.isConfusion = false := by
  unfold targetCanEngage
  simp only [Bool.and_eq_true]
  constructor
  · rintro ⟨h1, h2⟩
    refine ⟨h1, ?_⟩
    cases hk : kind.isConfusion with
    | false => rfl
    | true => rw [hk] at h2; simp at h2
  · rintro ⟨h1, h2⟩
    refine ⟨h1, ?_⟩
    simp [h2]

theorem targetCanEngage_confusion_false (targetId : Nat) (self : Bool) (state : TargetState)
    (sg cga pgb ngs : Bool) :
    targetCanEngage targetId self .confusionNpc state sg cga pgb ngs = false := by
  unfold targetCanEngage
  simp [TargetKind.isConfusion]

theorem targetCanEngage_known :
    targetCanEngage 5 false .player .alive false false false false = true ∧
      targetCanEngage 5 false .hotBot .alive false false false false = true ∧
      targetCanEngage 5 false .summon .alive false false false false = true ∧
      targetCanEngage 5 false .npc .alive false false false false = false ∧
      targetCanEngage 5 false .confusionNpc .alive false false false false = false ∧
      targetCanEngage 5 false .flag .alive true true false false = true := by
  decide

theorem canEngageCombat_iff (ngs pgb attackable townGuard summon : Bool) :
    canEngageCombat ngs pgb attackable townGuard summon = true ↔
      ngs = false ∧ pgb = false ∧
        ((attackable = true ∨ townGuard = true) ∨ summon = true) := by
  unfold canEngageCombat
  simp only [Bool.and_eq_true, Bool.or_eq_true]
  constructor
  · rintro ⟨⟨h1, h2⟩, h3⟩
    refine ⟨?_, ?_, h3⟩
    · cases ngs <;> simp_all
    · cases pgb <;> simp_all
  · rintro ⟨h1, h2, h3⟩
    refine ⟨⟨?_, ?_⟩, h3⟩
    · simp [h1]
    · simp [h2]

theorem purgeInvalid_mem (t : List HateEntry) (valid : Nat → Bool) {e : HateEntry}
    (h : e ∈ purgeInvalid t valid) : e ∈ t ∧ valid e.target = true := by
  unfold purgeInvalid at h
  rw [List.mem_filter] at h
  exact ⟨h.1, by simpa using h.2⟩

theorem purgeInvalid_mostHated_valid (t : List HateEntry) (valid : Nat → Bool)
    {e : HateEntry} (h : mostHated (purgeInvalid t valid) = some e) :
    valid e.target = true :=
  (purgeInvalid_mem t valid (mostHated_mem (purgeInvalid t valid) h)).2

theorem fetchCombatTarget_confusion (t : List HateEntry) (valid : Nat → Bool)
    (c : Nat) (current : Option Nat) :
    fetchCombatTarget t valid (some c) current = some c := rfl

theorem fetchCombatTarget_mostHated (t : List HateEntry) (valid : Nat → Bool)
    {e : HateEntry} (current : Option Nat)
    (h : mostHated (purgeInvalid t valid) = some e) :
    fetchCombatTarget t valid none current = some e.target := by
  unfold fetchCombatTarget
  rw [h]

theorem fetchCombatTarget_current_valid (t : List HateEntry) (valid : Nat → Bool)
    (c : Nat) (h : mostHated (purgeInvalid t valid) = none) (hc : valid c = true) :
    fetchCombatTarget t valid none (some c) = some c := by
  unfold fetchCombatTarget
  rw [h]
  simp [hc]

theorem fetchCombatTarget_current_invalid (t : List HateEntry) (valid : Nat → Bool)
    (c : Nat) (h : mostHated (purgeInvalid t valid) = none) (hc : valid c = false) :
    fetchCombatTarget t valid none (some c) = none := by
  unfold fetchCombatTarget
  rw [h]
  simp [hc]

/-! ### Selection and attack-request interaction -/

theorem clickAction_unknown (clicks : Nat) (same : Bool) (dist : Nat) :
    clickAction clicks .unknown same dist = .failedAndDelete := by
  unfold clickAction
  simp

theorem clickAction_first_selects (kind : ClickKind) (hkind : kind ≠ .unknown) (same : Bool)
    (dist : Nat) : clickAction 1 kind same dist = .select := by
  cases kind <;> simp_all [clickAction]

theorem clickAction_known :
    clickAction 1 .npc false 0 = .select ∧
      clickAction 2 .npc true 0 = .attackRequest ∧
      clickAction 2 .player true 0 = .attackRequest ∧
      clickAction 1 .unknown false 0 = .failedAndDelete ∧
      clickAction 2 .peddler true 150 = .openStore ∧
      clickAction 2 .peddler true 151 = .approachOrRefuse ∧
      clickAction 2 .item true 0 = .pickup ∧
      clickAction 2 .npc false 0 = .select ∧
      clickAction 2 .merchant true 0 = .openMerchant := by
  decide

theorem clickAction_second_other_target_selects (kind : ClickKind) (hkind : kind ≠ .unknown)
    (dist : Nat) : clickAction 2 kind false dist = .select := by
  cases kind <;> simp_all [clickAction]

theorem attackRequest_dead_ignored (ca b r s : Bool) :
    attackRequestAction true ca b r s = .ignore := rfl

theorem attackRequest_cannot_attack (b r s : Bool) :
    attackRequestAction false false b r s = .reject := rfl

theorem attackRequest_blocked_queues (r s : Bool) :
    attackRequestAction false true true r s = .queueAttack := rfl

theorem attackRequest_rooted_attacks (s : Bool) :
    attackRequestAction false true false true s = .attackFromAuthoritative := rfl

theorem attackRequest_same_melee_failed :
    attackRequestAction false true false false true = .actionFailed := rfl

theorem attackRequest_default_attacks :
    attackRequestAction false true false false false = .stopAutomationAndAttack := rfl

theorem attackRequest_ignore_iff (dead canAttack blocked rooted same : Bool) :
    attackRequestAction dead canAttack blocked rooted same = .ignore ↔ dead = true := by
  cases dead <;> cases canAttack <;> cases blocked <;> cases rooted <;> cases same <;>
    simp [attackRequestAction]

theorem attackRequest_attack_iff (dead canAttack blocked rooted same : Bool) :
    attackRequestAction dead canAttack blocked rooted same = .stopAutomationAndAttack ↔
      dead = false ∧ canAttack = true ∧ blocked = false ∧ rooted = false ∧ same = false := by
  cases dead <;> cases canAttack <;> cases blocked <;> cases rooted <;> cases same <;>
    simp [attackRequestAction]

end C4Spec.Proofs.Aggro