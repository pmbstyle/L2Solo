import C4Spec.Effects

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Effects

open C4Spec.Effects
open C4Spec.Rewards
open C4Spec.Rounding

/-! Clean-room proofs for the C4 effect state model: impairment gates and masks,
stack displacement and order resolution, buff slot limits and eviction, periodic
tick schedule/floor/clamp, and expiry persistence. Every theorem is audited in
`C4Spec/CheckAxioms.lean`. -/

/-! ### Impairment flags -/

theorem mergeImpairments_assoc (a b c : Impairments) :
    mergeImpairments (mergeImpairments a b) c = mergeImpairments a (mergeImpairments b c) := by
  cases a; cases b; cases c
  simp [mergeImpairments, Bool.or_assoc]

theorem mergeImpairments_default_left (a : Impairments) :
    mergeImpairments defaultImpairments a = a := by
  cases a; simp [mergeImpairments, defaultImpairments]

theorem mergeImpairments_default_right (a : Impairments) :
    mergeImpairments a defaultImpairments = a := by
  cases a; simp [mergeImpairments, defaultImpairments]

theorem mergeImpairments_comm (a b : Impairments) :
    mergeImpairments a b = mergeImpairments b a := by
  cases a; cases b; simp [mergeImpairments, Bool.or_comm]

theorem foldl_absorb_eq_merge (init : Impairments) (es : List Effect) :
    es.foldl absorb init = mergeImpairments init (es.foldl absorb defaultImpairments) := by
  induction es generalizing init with
  | nil => simp [List.foldl, mergeImpairments_default_right]
  | cons e es ih =>
      simp only [List.foldl_cons]
      rw [ih (absorb init e), ih (absorb defaultImpairments e)]
      unfold absorb
      rw [mergeImpairments_default_left, ← mergeImpairments_assoc]

theorem impairmentsOf_nil : impairmentsOf [] = defaultImpairments := rfl

theorem impairmentsOf_cons (e : Effect) (es : List Effect) :
    impairmentsOf (e :: es) = mergeImpairments (impairmentOf e) (impairmentsOf es) := by
  unfold impairmentsOf
  simp only [List.foldl_cons]
  rw [foldl_absorb_eq_merge]
  unfold absorb
  rw [mergeImpairments_default_left]

theorem impairmentsOf_singleton (e : Effect) :
    impairmentsOf [e] = impairmentOf e := by
  rw [impairmentsOf_cons, impairmentsOf_nil, mergeImpairments_default_right]

theorem impairmentsOf_append (xs ys : List Effect) :
    impairmentsOf (xs ++ ys) = mergeImpairments (impairmentsOf xs) (impairmentsOf ys) := by
  induction xs with
  | nil => simp [impairmentsOf, mergeImpairments_default_left]
  | cons e xs ih =>
      rw [List.cons_append, impairmentsOf_cons, impairmentsOf_cons, ih, mergeImpairments_assoc]

theorem impairmentsOf_order_independent (xs ys : List Effect) :
    impairmentsOf (xs ++ ys) = impairmentsOf (ys ++ xs) := by
  rw [impairmentsOf_append, impairmentsOf_append, mergeImpairments_comm]

theorem canAttack_iff (fakeDeath : Bool) (i : Impairments) :
    canAttack fakeDeath i = true ↔ fakeDeath = false ∧ i.disabled = false := by
  unfold canAttack
  cases fakeDeath <;> cases i.disabled <;> simp

theorem canMove_iff (fakeDeath : Bool) (es : List Effect) (i : Impairments) :
    canMove fakeDeath es i = true ↔
      fakeDeath = false ∧ activeImmobile es = false ∧ i.disabled = false ∧ i.rooted = false := by
  unfold canMove
  cases fakeDeath <;> cases h : activeImmobile es <;> cases i.disabled <;> cases i.rooted <;> simp

theorem canCast_iff (fakeDeath magicSkill : Bool) (i : Impairments) :
    canCast fakeDeath magicSkill i = true ↔
      fakeDeath = false ∧ i.disabled = false ∧ i.silenced = false ∧
        (if magicSkill then i.magicMuted = false else i.physicalMuted = false) := by
  unfold canCast
  cases magicSkill <;> cases fakeDeath <;> cases i.disabled <;> cases i.silenced <;>
    cases i.magicMuted <;> cases i.physicalMuted <;> simp

theorem canBasic_iff (fakeDeath : Bool) (i : Impairments) :
    canBasic fakeDeath i = true ↔ fakeDeath = false ∧ i.disabled = false := by
  unfold canBasic
  cases fakeDeath <;> cases i.disabled <;> simp

theorem disabled_blocks_all (fakeDeath : Bool) (es : List Effect) (i : Impairments)
    (h : i.disabled = true) :
    canAttack fakeDeath i = false ∧ canMove fakeDeath es i = false ∧
      canCast fakeDeath false i = false ∧ canCast fakeDeath true i = false ∧
      canBasic fakeDeath i = false := by
  simp [canAttack, canMove, canCast, canBasic, h]

theorem fakeDeath_blocks_all (es : List Effect) (i : Impairments) :
    canAttack true i = false ∧ canMove true es i = false ∧
      canCast true false i = false ∧ canCast true true i = false ∧
      canBasic true i = false := by
  simp [canAttack, canMove, canCast, canBasic]

theorem rooted_blocks_move_only (fakeDeath : Bool) (es : List Effect) (i : Impairments) :
    canAttack fakeDeath { i with rooted := true } = canAttack fakeDeath i ∧
      canBasic fakeDeath { i with rooted := true } = canBasic fakeDeath i ∧
      canCast fakeDeath false { i with rooted := true } = canCast fakeDeath false i ∧
      canCast fakeDeath true { i with rooted := true } = canCast fakeDeath true i ∧
      canMove fakeDeath es { i with rooted := true } = false := by
  simp [canAttack, canBasic, canCast, canMove]

theorem silence_blocks_cast_only (fakeDeath : Bool) (es : List Effect) (i : Impairments) :
    canAttack fakeDeath { i with silenced := true } = canAttack fakeDeath i ∧
      canMove fakeDeath es { i with silenced := true } = canMove fakeDeath es i ∧
      canBasic fakeDeath { i with silenced := true } = canBasic fakeDeath i ∧
      canCast fakeDeath false { i with silenced := true } = false ∧
      canCast fakeDeath true { i with silenced := true } = false := by
  simp [canAttack, canMove, canBasic, canCast]

theorem physicalMute_blocks_physical_cast_only (fakeDeath : Bool) (es : List Effect) (i : Impairments) :
    canAttack fakeDeath { i with physicalMuted := true } = canAttack fakeDeath i ∧
      canCast fakeDeath true { i with physicalMuted := true } = canCast fakeDeath true i ∧
      canCast fakeDeath false { i with physicalMuted := true } = false ∧
      canMove fakeDeath es { i with physicalMuted := true } = canMove fakeDeath es i ∧
      canBasic fakeDeath { i with physicalMuted := true } = canBasic fakeDeath i := by
  simp [canAttack, canMove, canBasic, canCast]

theorem magicMute_blocks_magic_cast_only (fakeDeath : Bool) (es : List Effect) (i : Impairments) :
    canAttack fakeDeath { i with magicMuted := true } = canAttack fakeDeath i ∧
      canCast fakeDeath false { i with magicMuted := true } = canCast fakeDeath false i ∧
      canCast fakeDeath true { i with magicMuted := true } = false ∧
      canMove fakeDeath es { i with magicMuted := true } = canMove fakeDeath es i ∧
      canBasic fakeDeath { i with magicMuted := true } = canBasic fakeDeath i := by
  simp [canAttack, canMove, canBasic, canCast]

theorem slow_debuff_has_no_impairment_flags :
    impairmentOf ({ key := "slow" } : Effect) = defaultImpairments ∧
      gatesOf false [{ key := "slow" }] =
        { canAttack := true, canMove := true, canCastPhysical := true,
          canCastMagic := true, canBasic := true } := by
  decide

theorem activeImmobile_blocks_move_only (fakeDeath : Bool) (es : List Effect) (i : Impairments)
    (e : Effect) (he : e ∈ es) (himm : boolStat e "immobile" = true) :
    activeImmobile es = true ∧ canMove fakeDeath es i = false := by
  have hany : activeImmobile es = true := by
    unfold activeImmobile
    exact List.any_eq_true.mpr ⟨e, he, himm⟩
  simp [canMove, hany]

/-! ### Abnormal masks -/

def mkEffect (key : String) : Effect := { key := key }

def boolEffect (key : String) (name : String) (value : Bool) : Effect :=
  { key := key, boolStats := [(name, value)] }

theorem abnormalMask_single (e : Effect) :
    abnormalMask [e] = abnormalMaskFor e.key ||| abnormalMaskFor e.category := by
  simp [abnormalMask, Nat.or_assoc]

theorem abnormalMask_nil : abnormalMask [] = 0 := rfl

theorem abnormalMask_foldr_init (es : List Effect) (b : Nat) :
    es.foldr (fun e acc => abnormalMaskFor e.key ||| abnormalMaskFor e.category ||| acc) b =
      abnormalMask es ||| b := by
  induction es with
  | nil => simp [abnormalMask, Nat.zero_or]
  | cons e es ih =>
      simp only [List.foldr_cons, abnormalMask, ih]
      simp only [Nat.or_assoc]

theorem abnormalMask_append (xs ys : List Effect) :
    abnormalMask (xs ++ ys) = abnormalMask xs ||| abnormalMask ys := by
  unfold abnormalMask
  rw [List.foldr_append]
  rw [abnormalMask_foldr_init xs 0]
  rw [abnormalMask_foldr_init ys 0]
  rw [abnormalMask_foldr_init xs (abnormalMask ys ||| 0)]
  simp [Nat.or_assoc, Nat.or_zero]

theorem abnormalMask_category_bit :
    abnormalMask [{ key := "unknown", category := "stun" }] = maskStun := by
  decide

theorem abnormalMask_known_values :
    abnormalMaskFor "bleed" = 1 ∧
      abnormalMaskFor "poison" = 2 ∧
      abnormalMaskFor "stun" = 64 ∧
      abnormalMaskFor "sleep" = 128 ∧
      abnormalMaskFor "silence" = 256 ∧
      abnormalMaskFor "root" = 512 ∧
      abnormalMaskFor "paralyze" = 1024 ∧
      abnormalMaskFor "petrification" = 2048 ∧
      abnormalMaskFor "unknown" = 0 ∧
      abnormalMaskFor "" = 0 := by
  decide

theorem abnormalMask_all_known :
    abnormalMask [mkEffect "bleed"] = 1 ∧
      abnormalMask [mkEffect "poison"] = 2 ∧
      abnormalMask [mkEffect "stun"] = 64 ∧
      abnormalMask [mkEffect "sleep"] = 128 ∧
      abnormalMask [mkEffect "silence"] = 256 ∧
      abnormalMask [mkEffect "root"] = 512 ∧
      abnormalMask [mkEffect "paralyze"] = 1024 ∧
      abnormalMask [mkEffect "petrification"] = 2048 ∧
      abnormalMask [mkEffect "unknown"] = 0 := by
  decide

/-! ### Impairment known values (oracle-vectors/effects.json) -/

def buffEffect (key : String) : Effect := { key := key, debuff := false }

theorem impairment_control_known :
    gatesOf false [mkEffect "stun"] =
        { canAttack := false, canMove := false, canCastPhysical := false,
          canCastMagic := false, canBasic := false } ∧
      gatesOf false [mkEffect "sleep"] =
        { canAttack := false, canMove := false, canCastPhysical := false,
          canCastMagic := false, canBasic := false } ∧
      gatesOf false [mkEffect "paralyze"] =
        { canAttack := false, canMove := false, canCastPhysical := false,
          canCastMagic := false, canBasic := false } ∧
      gatesOf false [mkEffect "fear"] =
        { canAttack := false, canMove := false, canCastPhysical := false,
          canCastMagic := false, canBasic := false } ∧
      gatesOf false [mkEffect "root"] =
        { canAttack := true, canMove := false, canCastPhysical := true,
          canCastMagic := true, canBasic := true } ∧
      gatesOf false [mkEffect "silence"] =
        { canAttack := true, canMove := true, canCastPhysical := false,
          canCastMagic := false, canBasic := true } := by
  decide

theorem impairment_mute_immobile_known :
    (impairmentsOf (activeDebuffs [boolEffect "physicalMute" "physicalMute" true])).physicalMuted = true ∧
      gatesOf false [boolEffect "physicalMute" "physicalMute" true] =
        { canAttack := true, canMove := true, canCastPhysical := false,
          canCastMagic := true, canBasic := true } ∧
      gatesOf false [boolEffect "magicMute" "magicMute" true] =
        { canAttack := true, canMove := true, canCastPhysical := true,
          canCastMagic := false, canBasic := true } ∧
      gatesOf false [mkEffect "confusion"] =
        { canAttack := true, canMove := true, canCastPhysical := true,
          canCastMagic := true, canBasic := true } ∧
      gatesOf false [mkEffect "slow"] =
        { canAttack := true, canMove := true, canCastPhysical := true,
          canCastMagic := true, canBasic := true } ∧
      gatesOf false [mkEffect "stun", mkEffect "root"] =
        { canAttack := false, canMove := false, canCastPhysical := false,
          canCastMagic := false, canBasic := false } := by
  decide

theorem impairment_flags_known :
    (impairmentsOf (activeDebuffs [boolEffect "physicalMute" "physicalMute" true])).physicalMuted = true ∧
      (impairmentsOf (activeDebuffs [boolEffect "magicMute" "magicMute" true])).magicMuted = true ∧
      (impairmentsOf (activeDebuffs [mkEffect "stun"])).disabled = true ∧
      (impairmentsOf (activeDebuffs [mkEffect "fear"])).afraid = true ∧
      (impairmentsOf (activeDebuffs [mkEffect "root"])).rooted = true ∧
      (impairmentsOf (activeDebuffs [mkEffect "silence"])).silenced = true := by
  decide

theorem impairment_stunned_stat_ignored :
    gatesOf false [boolEffect "curse" "stunned" true] =
      { canAttack := true, canMove := true, canCastPhysical := true,
        canCastMagic := true, canBasic := true } := by
  decide

theorem impairment_bool_immobile_disables_move :
    gatesOf false [buffEffect "snipe", boolEffect "bind" "immobile" true] =
      { canAttack := true, canMove := false, canCastPhysical := true,
        canCastMagic := true, canBasic := true } ∧
      gatesOf false [buffEffect "snipe"] =
      { canAttack := true, canMove := true, canCastPhysical := true,
        canCastMagic := true, canBasic := true } := by
  decide

theorem impairment_numeric_immobile_ignored :
    gatesOf false [mkEffect "immobile"] =
      { canAttack := true, canMove := true, canCastPhysical := true,
        canCastMagic := true, canBasic := true } := by
  decide

theorem impairment_fake_death_known :
    gatesOf true [mkEffect "stun"] =
        { canAttack := false, canMove := false, canCastPhysical := false,
          canCastMagic := false, canBasic := false } ∧
      gatesOf true [] =
        { canAttack := false, canMove := false, canCastPhysical := false,
          canCastMagic := false, canBasic := false } ∧
      gatesOf false [] =
        { canAttack := true, canMove := true, canCastPhysical := true,
          canCastMagic := true, canBasic := true } := by
  decide

theorem impairment_buff_control_key_ignored :
    gatesOf false [buffEffect "stun"] =
      { canAttack := true, canMove := true, canCastPhysical := true,
        canCastMagic := true, canBasic := true } := by
  decide

theorem impairment_append_singleton (e : Effect) (es : List Effect) :
    impairmentsOf (es ++ [e]) = mergeImpairments (impairmentsOf es) (impairmentOf e) := by
  rw [impairmentsOf_append, impairmentsOf_singleton]

/-! ### Stack displacement -/

def sf (key : String) (family : Option String) (order : Int) (debuff : Bool) (level : Int) :
    StackEffect :=
  { key := key, family := family, order := some order, debuff := debuff, level := level }

def sfo (key : String) (family : Option String) (order : Option Int) (debuff : Bool) (level : Int) :
    StackEffect :=
  { key := key, family := family, order := order, debuff := debuff, level := level }

theorem stack_higher_existing_blocks :
    stackOutcome [sf "a" (some "atk") 5 false 1] (sf "b" (some "atk") 3 false 1) =
      { blocked := true, removedKeys := [], keptKeys := ["a"] } := by decide

theorem stack_lower_existing_displaced :
    stackOutcome [sf "a" (some "atk") 3 false 1] (sf "b" (some "atk") 5 false 1) =
      { blocked := false, removedKeys := ["a"], keptKeys := [] } := by decide

theorem stack_equal_debuff_blocked :
    stackOutcome [sf "a" (some "mental") 2 true 1] (sf "b" (some "mental") 2 true 1) =
      { blocked := true, removedKeys := [], keptKeys := ["a"] } := by decide

theorem stack_equal_buff_displaces :
    stackOutcome [sf "a" (some "atk") 2 false 1] (sf "b" (some "atk") 2 false 1) =
      { blocked := false, removedKeys := ["a"], keptKeys := [] } := by decide

theorem stack_same_key_debuff_same_level_blocked :
    stackOutcome [sf "k" none 2 true 2] (sf "k" none 2 true 2) =
      { blocked := true, removedKeys := [], keptKeys := ["k"] } := by decide

theorem stack_same_key_debuff_higher_replaces :
    stackOutcome [sf "k" none 2 true 2] (sf "k" none 3 true 3) =
      { blocked := false, removedKeys := ["k"], keptKeys := [] } := by decide

theorem stack_same_key_buff_same_level_replaces :
    stackOutcome [sf "k" none 2 false 2] (sf "k" none 2 false 2) =
      { blocked := false, removedKeys := ["k"], keptKeys := [] } := by decide

theorem stack_same_key_buff_higher_replaces :
    stackOutcome [sf "k" none 2 false 2] (sf "k" none 3 false 3) =
      { blocked := false, removedKeys := ["k"], keptKeys := [] } := by decide

theorem stack_no_family_debuff_higher_blocks :
    stackOutcome [sfo "k" none none true 3] (sfo "k" none none true 2) =
      { blocked := true, removedKeys := [], keptKeys := ["k"] } := by decide

theorem stack_no_family_buff_higher_blocks :
    stackOutcome [sfo "k" none none false 3] (sfo "k" none none false 2) =
      { blocked := true, removedKeys := [], keptKeys := ["k"] } := by decide

theorem stack_no_family_buff_equal_replaces :
    stackOutcome [sfo "k" none none false 2] (sfo "k" none none false 2) =
      { blocked := false, removedKeys := ["k"], keptKeys := [] } := by decide

theorem stack_no_family_debuff_equal_blocks :
    stackOutcome [sfo "k" none none true 2] (sfo "k" none none true 2) =
      { blocked := true, removedKeys := [], keptKeys := ["k"] } := by decide

theorem stack_no_family_level_zero_equal_blocks :
    stackOutcome [sfo "k" none none true 0] (sfo "k" none none true 0) =
      { blocked := true, removedKeys := [], keptKeys := ["k"] } := by decide

theorem stack_no_family_multiple_same_key :
    stackOutcome [sfo "k" none none true 1, sfo "k" none none true 3]
      (sfo "k" none none true 3) =
      { blocked := false, removedKeys := ["k"], keptKeys := ["k"] } := by decide

theorem stack_family_level_fallback :
    stackOutcome [sfo "a" (some "atk") none false 5] (sfo "b" (some "atk") none false 3) =
        { blocked := true, removedKeys := [], keptKeys := ["a"] } ∧
      stackOutcome [sfo "a" (some "atk") none false 5] (sfo "b" (some "atk") none false 7) =
        { blocked := false, removedKeys := ["a"], keptKeys := [] } := by decide

theorem stack_family_order_overrides_level :
    stackOutcome [sfo "a" (some "atk") (some 3) false 9] (sfo "b" (some "atk") (some 5) false 1) =
      { blocked := false, removedKeys := ["a"], keptKeys := [] } := by decide

theorem stack_blocked_keeps_all (existing : List StackEffect) (next : StackEffect)
    (h : (stackOutcome existing next).blocked = true) :
    (stackOutcome existing next).removedKeys = [] ∧
      (stackOutcome existing next).keptKeys = existing.map (fun e => e.key) := by
  unfold stackOutcome at h ⊢
  cases hd : displacedBy existing next with
  | none => simp [hd]
  | some removed => simp [hd] at h

theorem stack_applied_removes_only_existing (existing : List StackEffect) (next : StackEffect)
    (h : (stackOutcome existing next).blocked = false) :
    (stackOutcome existing next).removedKeys =
        ((displacedBy existing next).getD []).map (fun e => e.key) ∧
      (stackOutcome existing next).keptKeys =
        (removeEach ((displacedBy existing next).getD []) existing).map (fun e => e.key) := by
  unfold stackOutcome at h ⊢
  cases hd : displacedBy existing next with
  | none => simp [hd] at h
  | some removed => simp [hd]

theorem displacedBy_family_higher_blocks (existing : List StackEffect) (next : StackEffect)
    (fam : String) (e : StackEffect) (hnext : next.family = some fam)
    (he : e ∈ existing) (hefam : e.family = some fam)
    (horder : resolvedOrder e > resolvedOrder next) :
    displacedBy existing next = none := by
  simp only [displacedBy]
  rw [hnext]
  dsimp only
  unfold displacedByFamily
  have hmem : e ∈ existing.filter (fun x => decide (x.family = some fam)) := by
    rw [List.mem_filter]
    exact ⟨he, by simp [hefam]⟩
  have hany : (existing.filter (fun x => decide (x.family = some fam))).any
      (fun x => decide (resolvedOrder x > resolvedOrder next)) = true :=
    List.any_eq_true.mpr ⟨e, hmem, by simp [horder]⟩
  simp [hany]

theorem displacedBy_family_equal_debuff_blocks (existing : List StackEffect) (next : StackEffect)
    (fam : String) (e : StackEffect) (hnext : next.family = some fam) (hdeb : next.debuff = true)
    (he : e ∈ existing) (hefam : e.family = some fam) (hedeb : e.debuff = true)
    (heorder : resolvedOrder e = resolvedOrder next)
    (hnohigher : ∀ x ∈ existing, x.family = some fam → ¬ resolvedOrder x > resolvedOrder next) :
    displacedBy existing next = none := by
  simp only [displacedBy]
  rw [hnext]
  dsimp only
  unfold displacedByFamily
  have hmem : e ∈ existing.filter (fun x => decide (x.family = some fam)) := by
    rw [List.mem_filter]
    exact ⟨he, by simp [hefam]⟩
  have hhigh : (existing.filter (fun x => decide (x.family = some fam))).any
      (fun x => decide (resolvedOrder x > resolvedOrder next)) = false := by
    cases h : (existing.filter (fun x => decide (x.family = some fam))).any
        (fun x => decide (resolvedOrder x > resolvedOrder next)) with
    | false => rfl
    | true =>
        exfalso
        rcases List.any_eq_true.mp h with ⟨x, hx, hxo⟩
        exact hnohigher x (List.mem_filter.mp hx).1 (by simpa using (List.mem_filter.mp hx).2)
          (by simpa using hxo)
  have heq : (existing.filter (fun x => decide (x.family = some fam))).any
      (fun x => x.debuff && decide (resolvedOrder x = resolvedOrder next)) = true :=
    List.any_eq_true.mpr ⟨e, hmem, by simp [hedeb, heorder]⟩
  simp [hhigh, hdeb, heq]

theorem displacedBy_family_displaces_all (existing : List StackEffect) (next : StackEffect)
    (fam : String) (hnext : next.family = some fam)
    (hnohigher : ∀ x ∈ existing, x.family = some fam → ¬ resolvedOrder x > resolvedOrder next)
    (hnoequal : next.debuff = true → ∀ x ∈ existing, x.family = some fam → x.debuff = true →
      resolvedOrder x ≠ resolvedOrder next) :
    displacedBy existing next = some (existing.filter (fun x => decide (x.family = some fam))) := by
  simp only [displacedBy]
  rw [hnext]
  dsimp only
  unfold displacedByFamily
  have hhigh : (existing.filter (fun x => decide (x.family = some fam))).any
      (fun x => decide (resolvedOrder x > resolvedOrder next)) = false := by
    cases h : (existing.filter (fun x => decide (x.family = some fam))).any
        (fun x => decide (resolvedOrder x > resolvedOrder next)) with
    | false => rfl
    | true =>
        exfalso
        rcases List.any_eq_true.mp h with ⟨x, hx, hxo⟩
        exact hnohigher x (List.mem_filter.mp hx).1 (by simpa using (List.mem_filter.mp hx).2)
          (by simpa using hxo)
  have heq : (next.debuff && (existing.filter (fun x => decide (x.family = some fam))).any
      (fun x => x.debuff && decide (resolvedOrder x = resolvedOrder next))) = false := by
    cases hd : next.debuff
    · simp
    · simp only [hd, Bool.true_and]
      cases h : (existing.filter (fun x => decide (x.family = some fam))).any
          (fun x => x.debuff && decide (resolvedOrder x = resolvedOrder next)) with
      | false => rfl
      | true =>
          exfalso
          rcases List.any_eq_true.mp h with ⟨x, hx, hxcond⟩
          have hx' := List.mem_filter.mp hx
          have hpair := Bool.and_eq_true_iff.mp hxcond
          have hxdeb : x.debuff = true := hpair.1
          have hxorder : resolvedOrder x = resolvedOrder next := by
            have : decide (resolvedOrder x = resolvedOrder next) = true := hpair.2
            simpa using this
          exact hnoequal hd x hx'.1 (by simpa using hx'.2) hxdeb hxorder
  have hA : ¬ ((existing.filter (fun e => decide (e.family = some fam))).any
      (fun e => decide (resolvedOrder e > resolvedOrder next))) = true := by simp [hhigh]
  rw [if_neg hA]
  have hB : ¬ (next.debuff && (existing.filter (fun e => decide (e.family = some fam))).any
      (fun e => e.debuff && decide (resolvedOrder e = resolvedOrder next))) = true := by
    rw [heq]; decide
  rw [if_neg hB]

theorem displacedBy_family_removed_same_family (existing : List StackEffect) (next : StackEffect)
    (fam : String) (removed : List StackEffect) (hnext : next.family = some fam)
    (h : displacedBy existing next = some removed) (d : StackEffect) (hd : d ∈ removed) :
    d.family = some fam := by
  simp only [displacedBy] at h
  rw [hnext] at h
  dsimp only at h
  unfold displacedByFamily at h
  by_cases hA : ((existing.filter (fun e => decide (e.family = some fam))).any
      (fun e => decide (resolvedOrder e > resolvedOrder next))) = true
  · simp [hA] at h
  · rw [if_neg (by simp [hA])] at h
    cases hd' : next.debuff
    · simp only [hd', Bool.false_and, Bool.false_eq_true, ite_false] at h
      simp only [Option.some.injEq] at h
      subst h
      exact (by simpa using (List.mem_filter.mp hd).2 : d.family = some fam)
    · simp only [hd', Bool.true_and] at h
      by_cases hB : ((existing.filter (fun e => decide (e.family = some fam))).any
          (fun e => e.debuff && decide (resolvedOrder e = resolvedOrder next))) = true
      · simp [hB] at h
      · rw [if_neg (by simp [hB])] at h
        simp only [Option.some.injEq] at h
        subst h
        exact (by simpa using (List.mem_filter.mp hd).2 : d.family = some fam)

theorem displacedBy_no_family_removed_same_key (existing : List StackEffect) (next : StackEffect)
    (removed : List StackEffect) (hnext : next.family = none)
    (h : displacedBy existing next = some removed) (d : StackEffect) (hd : d ∈ removed) :
    d.key = next.key := by
  simp only [displacedBy] at h
  rw [hnext] at h
  dsimp only at h
  unfold displacedByNoFamily at h
  cases hs : existing.filter (fun e => decide (e.key = next.key)) with
  | nil =>
      rw [hs] at h
      simp only [Option.some.injEq] at h
      have hrem : removed = [] := h.symm
      rw [hrem] at hd
      simp at hd
  | cons first rest =>
      rw [hs] at h
      dsimp only at h
      split at h
      · simp at h
      · split at h
        · simp at h
        · simp only [Option.some.injEq] at h
          have hrem : removed = [first] := h.symm
          rw [hrem] at hd
          simp only [List.mem_singleton] at hd
          rw [hd]
          have hfirst : first ∈ existing.filter (fun e => decide (e.key = next.key)) := by
            rw [hs]; exact List.mem_cons_self
          have := (List.mem_filter.mp hfirst).2
          simpa using this

theorem displacedBy_no_family_other_key_empty (existing : List StackEffect) (next : StackEffect)
    (hnext : next.family = none)
    (hfind : existing.filter (fun e => decide (e.key = next.key)) = []) :
    displacedBy existing next = some [] := by
  simp only [displacedBy]
  rw [hnext]
  dsimp only
  unfold displacedByNoFamily
  rw [hfind]

theorem displacedBy_no_family_debuff_higher_blocks (existing : List StackEffect) (next : StackEffect)
    (first : StackEffect) (rest : List StackEffect) (hnext : next.family = none)
    (hsame : existing.filter (fun e => decide (e.key = next.key)) = first :: rest)
    (hdeb : next.debuff = true)
    (hle : first.level ≥ next.level) :
    displacedBy existing next = none := by
  simp only [displacedBy, hnext]
  unfold displacedByNoFamily
  rw [hsame]
  have hc : (next.debuff && decide (first.level ≥ next.level)) = true := by
    simp [hdeb, hle]
  simp [hc]

theorem displacedBy_no_family_buff_higher_blocks (existing : List StackEffect) (next : StackEffect)
    (first : StackEffect) (rest : List StackEffect) (hnext : next.family = none)
    (hsame : existing.filter (fun e => decide (e.key = next.key)) = first :: rest)
    (hdeb : next.debuff = false)
    (hgt : first.level > next.level) :
    displacedBy existing next = none := by
  simp only [displacedBy, hnext]
  unfold displacedByNoFamily
  rw [hsame]
  have h1 : ¬ (next.debuff && decide (first.level ≥ next.level)) = true := by
    simp [hdeb]
  have h2 : (!next.debuff && decide (first.level > next.level)) = true := by
    simp [hdeb, hgt]
  simp [h1, h2]

theorem displacedBy_no_family_debuff_lower_replaces (existing : List StackEffect) (next : StackEffect)
    (first : StackEffect) (rest : List StackEffect) (hnext : next.family = none)
    (hsame : existing.filter (fun e => decide (e.key = next.key)) = first :: rest)
    (hdeb : next.debuff = true)
    (hlt : first.level < next.level) :
    displacedBy existing next = some [first] := by
  simp only [displacedBy, hnext]
  unfold displacedByNoFamily
  rw [hsame]
  have h1 : ¬ (next.debuff && decide (first.level ≥ next.level)) = true := by
    simp [hdeb]; omega
  have h2 : ¬ (!next.debuff && decide (first.level > next.level)) = true := by
    simp [hdeb]
  simp [h1, h2]

theorem displacedBy_no_family_buff_equal_replaces (existing : List StackEffect) (next : StackEffect)
    (first : StackEffect) (rest : List StackEffect) (hnext : next.family = none)
    (hsame : existing.filter (fun e => decide (e.key = next.key)) = first :: rest)
    (hdeb : next.debuff = false)
    (hle : first.level ≤ next.level) :
    displacedBy existing next = some [first] := by
  simp only [displacedBy, hnext]
  unfold displacedByNoFamily
  rw [hsame]
  have h1 : ¬ (next.debuff && decide (first.level ≥ next.level)) = true := by
    simp [hdeb]
  have h2 : ¬ (!next.debuff && decide (first.level > next.level)) = true := by
    simp [hdeb]; omega
  simp [h1, h2]

theorem stackOrder_hpRegen_ignores_explicit (explicit : Option Int)
    (stats : List (String × Int)) (level : Int) :
    stackOrderFor (some "HP_REGEN_UP") explicit stats level = findStat stats "regHp" := by
  simp [stackOrderFor]

theorem stackOrder_explicit_priority (fam : Option String) (o : Int)
    (stats : List (String × Int)) (level : Int) (h : fam ≠ some "HP_REGEN_UP") :
    stackOrderFor fam (some o) stats level = o := by
  cases fam with
  | none => simp [stackOrderFor]
  | some s =>
      by_cases hs : s = "HP_REGEN_UP"
      · exact absurd (by rw [hs]) h
      · simp [stackOrderFor, hs]

theorem stackOrder_family_known :
    stackOrderFor none none [] 5 = 5 ∧
      stackOrderFor none none [] 0 = 1 ∧
      stackOrderFor none (some 99) [("regHp", 11)] 5 = 99 ∧
      stackOrderFor (some "HP_REGEN_UP") (some 99) [("regHp", 11)] 5 = 11 ∧
      stackOrderFor (some "SpeedUp") none [("runSpdAdd", 7)] 5 = 7 ∧
      stackOrderFor (some "pAtk") none [("pAtkMul", 3)] 5 = 3 ∧
      stackOrderFor (some "pDef") none [("pDefMul", 4)] 5 = 4 ∧
      stackOrderFor (some "pAtkSpeedUp") none [("pAtkSpdMul", 6)] 5 = 6 ∧
      stackOrderFor (some "mAtkSpeedUp") none [("castSpdMul", 8)] 5 = 8 ∧
      stackOrderFor (some "mAtk") none [("mAtkMul", 9)] 5 = 9 ∧
      stackOrderFor (some "unknown") none [("x", 1)] 5 = 5 := by
  decide

theorem hpRegenUpIds_membership :
    familyForSkill 1044 none = some "HP_REGEN_UP" ∧
      familyForSkill 2139 none = some "HP_REGEN_UP" ∧
      familyForSkill 4326 none = some "HP_REGEN_UP" ∧
      familyForSkill 1044 (some "pAtk") = some "HP_REGEN_UP" ∧
      familyForSkill 1045 none = none ∧
      familyForSkill 1045 (some "pAtk") = some "pAtk" := by
  decide

/-! ### Buff slot limits and eviction -/

theorem insertBySeq_mem (x : SlotEffect) (l : List SlotEffect) (y : SlotEffect) :
    y ∈ insertBySeq x l ↔ y = x ∨ y ∈ l := by
  induction l with
  | nil => simp [insertBySeq]
  | cons z zs ih =>
      unfold insertBySeq
      by_cases h : x.sequence ≤ z.sequence
      · simp [h, ih, List.mem_cons, or_assoc, or_left_comm, or_comm]
      · simp [h, ih, List.mem_cons, or_assoc, or_left_comm, or_comm]

theorem sortBySeq_mem (l : List SlotEffect) (y : SlotEffect) :
    y ∈ sortBySeq l ↔ y ∈ l := by
  induction l with
  | nil => simp [sortBySeq]
  | cons x xs ih =>
      simp only [sortBySeq, insertBySeq_mem, ih, List.mem_cons]

theorem insertBySeq_length (x : SlotEffect) (l : List SlotEffect) :
    (insertBySeq x l).length = l.length + 1 := by
  induction l with
  | nil => simp [insertBySeq]
  | cons z zs ih =>
      unfold insertBySeq
      by_cases h : x.sequence ≤ z.sequence
      · simp [h, ih]
      · simp [h, ih]

theorem sortBySeq_length (l : List SlotEffect) :
    (sortBySeq l).length = l.length := by
  induction l with
  | nil => simp [sortBySeq]
  | cons x xs ih =>
      simp only [sortBySeq, insertBySeq_length, ih, List.length_cons]

theorem insertBySeq_perm (x : SlotEffect) (l : List SlotEffect) :
    (insertBySeq x l).Perm (x :: l) := by
  induction l with
  | nil => simp [insertBySeq]
  | cons z zs ih =>
      unfold insertBySeq
      by_cases h : x.sequence ≤ z.sequence
      · simp [h]
      · simp only [h, Bool.false_eq_true, ite_false]
        exact List.Perm.trans (List.Perm.cons z ih) (List.Perm.swap x z zs)

theorem sortBySeq_perm (l : List SlotEffect) : (sortBySeq l).Perm l := by
  induction l with
  | nil => exact List.Perm.refl []
  | cons x xs ih =>
      simp only [sortBySeq]
      exact List.Perm.trans (insertBySeq_perm x (sortBySeq xs))
        (List.Perm.cons x ih)

theorem insertBySeq_pairwise (x : SlotEffect) (l : List SlotEffect)
    (h : List.Pairwise (fun a b : SlotEffect => a.sequence ≤ b.sequence) l) :
    List.Pairwise (fun a b : SlotEffect => a.sequence ≤ b.sequence) (insertBySeq x l) := by
  induction l with
  | nil => simp [insertBySeq]
  | cons z zs ih =>
      rw [List.pairwise_cons] at h
      have htail : List.Pairwise (fun a b : SlotEffect => a.sequence ≤ b.sequence) zs := h.2
      unfold insertBySeq
      by_cases hx : x.sequence ≤ z.sequence
      · simp only [hx, ite_true]
        apply List.Pairwise.cons
        · intro y hy
          rcases List.mem_cons.mp hy with rfl | hys
          · exact hx
          · exact Nat.le_trans hx (h.1 y hys)
        · exact List.pairwise_cons.mpr h
      · simp only [hx, Bool.false_eq_true, ite_false]
        have hzx : z.sequence ≤ x.sequence := by omega
        apply List.Pairwise.cons
        · intro y hy
          rcases (insertBySeq_mem x zs y).mp hy with rfl | hyz
          · exact hzx
          · exact h.1 y hyz
        · exact ih htail

theorem sortBySeq_pairwise (l : List SlotEffect) :
    List.Pairwise (fun a b : SlotEffect => a.sequence ≤ b.sequence) (sortBySeq l) := by
  induction l with
  | nil => simp [sortBySeq]
  | cons x xs ih =>
      simp only [sortBySeq]
      exact insertBySeq_pairwise x (sortBySeq xs) ih

theorem decide_range_true (e : SlotEffect) (h : e.id > 4360 ∧ e.id < 4367) :
    (e.id > 4360 && e.id < 4367) = true := by
  simp [h.1, h.2]

theorem decide_range_false (e : SlotEffect) (h : ¬ (e.id > 4360 ∧ e.id < 4367)) :
    (e.id > 4360 && e.id < 4367) = false := by
  by_cases h1 : e.id > 4360
  · have h2 : ¬ e.id < 4367 := fun h2 => h ⟨h1, h2⟩
    simp [h1, h2]
  · simp [h1]

theorem isCommon_or_isSpecial_or_debuff (e : SlotEffect) :
    isCommonBuff e = true ∨ isSpecialBuff e = true ∨ e.debuff = true := by
  unfold isCommonBuff isSpecialBuff
  cases hd : e.debuff
  · cases ht : e.toggle
    · by_cases hid : e.id > 4360 ∧ e.id < 4367
      · right; left; simp [hd, ht, decide_range_true e hid]
      · left; simp [hd, ht, decide_range_false e hid]
    · right; left; simp [hd, ht]
  · right; right; rfl

theorem exclusive_common (e : SlotEffect) (h : isCommonBuff e = true) :
    isSpecialBuff e = false ∧ e.debuff = false := by
  unfold isCommonBuff at h
  unfold isSpecialBuff
  cases hd : e.debuff
  · cases ht : e.toggle
    · by_cases hrange : e.id > 4360 ∧ e.id < 4367
      · simp [hd, ht, decide_range_true e hrange] at h
      · simp [hd, ht, decide_range_false e hrange]
    · simp [hd, ht] at h
  · simp [hd] at h

theorem exclusive_special (e : SlotEffect) (h : isSpecialBuff e = true) :
    isCommonBuff e = false ∧ e.debuff = false := by
  unfold isSpecialBuff at h
  unfold isCommonBuff
  cases hd : e.debuff
  · cases ht : e.toggle
    · by_cases hrange : e.id > 4360 ∧ e.id < 4367
      · simp [hd, ht, decide_range_true e hrange]
      · simp [hd, ht, decide_range_false e hrange] at h
    · simp [hd, ht]
  · simp [hd] at h

theorem exclusive_debuff (e : SlotEffect) (h : e.debuff = true) :
    isCommonBuff e = false ∧ isSpecialBuff e = false := by
  simp [isCommonBuff, isSpecialBuff, h]

theorem filter_three_length (p : SlotEffect → Bool) (es : List SlotEffect) :
    (es.filter p).length =
      ((es.filter isCommonBuff).filter p).length +
      ((es.filter isSpecialBuff).filter p).length +
      ((es.filter (fun e => e.debuff)).filter p).length := by
  induction es with
  | nil => simp
  | cons e es ih =>
      rcases isCommon_or_isSpecial_or_debuff e with hc | hs | hd
      · rcases exclusive_common e hc with ⟨hsp, hdb⟩
        cases hp : p e
        · simp [List.filter_cons, hc, hsp, hdb, hp, ih]
        · simp [List.filter_cons, hc, hsp, hdb, hp, ih]; omega
      · rcases exclusive_special e hs with ⟨hcm, hdb⟩
        cases hp : p e
        · simp [List.filter_cons, hs, hcm, hdb, hp, ih]
        · simp [List.filter_cons, hs, hcm, hdb, hp, ih]; omega
      · rcases exclusive_debuff e hd with ⟨hcm, hsp⟩
        cases hp : p e
        · simp [List.filter_cons, hd, hcm, hsp, hp, ih]
        · simp [List.filter_cons, hd, hcm, hsp, hp, ih]; omega

theorem filter_sortBySeq_length (p : SlotEffect → Bool) (l : List SlotEffect) :
    (List.filter p (sortBySeq l)).length = (l.filter p).length :=
  ((sortBySeq_perm l).filter p).length_eq

theorem filter_common_ordered (es : List SlotEffect) :
    (orderedEffects es).filter isCommonBuff = sortBySeq (es.filter isCommonBuff) := by
  unfold orderedEffects
  simp only [List.filter_append]
  have hC : (sortBySeq (es.filter isCommonBuff)).filter isCommonBuff =
      sortBySeq (es.filter isCommonBuff) := by
    rw [List.filter_eq_self]
    intro x hx
    exact (List.mem_filter.mp ((sortBySeq_mem _ x).mp hx)).2
  have hS : (sortBySeq (es.filter isSpecialBuff)).filter isCommonBuff = [] := by
    rw [List.filter_eq_nil_iff]
    intro x hx hxc
    have hsp := (List.mem_filter.mp ((sortBySeq_mem _ x).mp hx)).2
    have hcm := (exclusive_special x hsp).1
    simp [hcm] at hxc
  have hD : (sortBySeq (es.filter (fun e => e.debuff))).filter isCommonBuff = [] := by
    rw [List.filter_eq_nil_iff]
    intro x hx hxc
    have hd := (List.mem_filter.mp ((sortBySeq_mem _ x).mp hx)).2
    have hcm := (exclusive_debuff x hd).1
    simp [hcm] at hxc
  rw [hC, hS, hD]
  simp

theorem filter_special_ordered (es : List SlotEffect) :
    (orderedEffects es).filter isSpecialBuff = sortBySeq (es.filter isSpecialBuff) := by
  unfold orderedEffects
  simp only [List.filter_append]
  have hC : (sortBySeq (es.filter isCommonBuff)).filter isSpecialBuff = [] := by
    rw [List.filter_eq_nil_iff]
    intro x hx hxs
    have hcm := (List.mem_filter.mp ((sortBySeq_mem _ x).mp hx)).2
    have hsp := (exclusive_common x hcm).1
    simp [hsp] at hxs
  have hS : (sortBySeq (es.filter isSpecialBuff)).filter isSpecialBuff =
      sortBySeq (es.filter isSpecialBuff) := by
    rw [List.filter_eq_self]
    intro x hx
    exact (List.mem_filter.mp ((sortBySeq_mem _ x).mp hx)).2
  have hD : (sortBySeq (es.filter (fun e => e.debuff))).filter isSpecialBuff = [] := by
    rw [List.filter_eq_nil_iff]
    intro x hx hxs
    have hd := (List.mem_filter.mp ((sortBySeq_mem _ x).mp hx)).2
    have hsp := (exclusive_debuff x hd).2
    simp [hsp] at hxs
  rw [hC, hS, hD]
  simp

theorem filter_common_debuff_nil (es : List SlotEffect) :
    (es.filter isCommonBuff).filter (fun e => e.debuff) = [] := by
  rw [List.filter_eq_nil_iff]
  intro x hx hxd
  have hcm := (List.mem_filter.mp hx).2
  have hdb := (exclusive_common x hcm).2
  simp [hxd] at hdb

theorem filter_special_debuff_nil (es : List SlotEffect) :
    (es.filter isSpecialBuff).filter (fun e => e.debuff) = [] := by
  rw [List.filter_eq_nil_iff]
  intro x hx hxd
  have hsp := (List.mem_filter.mp hx).2
  have hdb := (exclusive_special x hsp).2
  simp [hxd] at hdb

theorem filter_debuff_self (es : List SlotEffect) :
    (es.filter (fun e => e.debuff)).filter (fun e => e.debuff) = es.filter (fun e => e.debuff) := by
  rw [List.filter_eq_self]
  intro x hx
  exact (List.mem_filter.mp hx).2

theorem filter_debuff_included_nil (es : List SlotEffect) :
    (es.filter (fun e => e.debuff)).filter includedInBuffCount = [] := by
  rw [List.filter_eq_nil_iff]
  intro x hx hxi
  have hd := (List.mem_filter.mp hx).2
  unfold includedInBuffCount at hxi
  simp [hd] at hxi

theorem mem_orderedEffects (e : SlotEffect) (es : List SlotEffect) :
    e ∈ orderedEffects es ↔ e ∈ es := by
  unfold orderedEffects
  rw [List.mem_append, List.mem_append, sortBySeq_mem, sortBySeq_mem, sortBySeq_mem,
    List.mem_filter, List.mem_filter, List.mem_filter]
  constructor
  · rintro ((h | h) | h) <;> exact h.1
  · intro h
    rcases isCommon_or_isSpecial_or_debuff e with hc | hs | hd
    · exact Or.inl (Or.inl ⟨h, hc⟩)
    · exact Or.inl (Or.inr ⟨h, hs⟩)
    · exact Or.inr ⟨h, hd⟩

theorem countedBuffs_length (es : List SlotEffect) :
    (countedBuffs es).length = (es.filter includedInBuffCount).length := by
  unfold countedBuffs orderedEffects
  simp only [List.filter_append, List.length_append]
  rw [filter_sortBySeq_length, filter_sortBySeq_length, filter_sortBySeq_length]
  have htot := filter_three_length includedInBuffCount es
  have hnil := filter_debuff_included_nil es
  rw [hnil, List.length_nil] at htot ⊢
  omega

theorem debuffCountOf_eq (es : List SlotEffect) :
    (orderedEffects es |>.filter (fun e => e.debuff)).length = debuffCountOf es := by
  unfold orderedEffects debuffCountOf
  simp only [List.filter_append, List.length_append]
  rw [filter_sortBySeq_length, filter_sortBySeq_length, filter_sortBySeq_length]
  rw [filter_common_debuff_nil, filter_special_debuff_nil, filter_debuff_self]
  simp

theorem remainingCount_eq (es : List SlotEffect) :
    remainingCount es = es.length - (evicted es).length := rfl

theorem evicted_length_take (es : List SlotEffect) :
    (evicted es).length = (countedBuffs es).length - allowedBuffs (debuffCountOf es) := by
  unfold evicted
  dsimp only
  rw [List.length_take]
  exact Nat.min_eq_left (Nat.sub_le _ _)

theorem evicted_length_eq (es : List SlotEffect) :
    (evicted es).length = (es.filter includedInBuffCount).length - allowedBuffs (debuffCountOf es) := by
  rw [evicted_length_take, countedBuffs_length]

theorem evicted_prefix_drop (es : List SlotEffect) :
    evicted es ++ (countedBuffs es).drop (evicted es).length = countedBuffs es := by
  rw [evicted_length_take]
  have h : evicted es =
      (countedBuffs es).take ((countedBuffs es).length - allowedBuffs (debuffCountOf es)) := rfl
  rw [h]
  exact List.take_append_drop _ _

theorem ordered_common_pairwise (es : List SlotEffect) :
    List.Pairwise (fun a b : SlotEffect => a.sequence ≤ b.sequence)
      ((orderedEffects es).filter isCommonBuff) := by
  rw [filter_common_ordered]
  exact sortBySeq_pairwise _

theorem ordered_special_pairwise (es : List SlotEffect) :
    List.Pairwise (fun a b : SlotEffect => a.sequence ≤ b.sequence)
      ((orderedEffects es).filter isSpecialBuff) := by
  rw [filter_special_ordered]
  exact sortBySeq_pairwise _

theorem countedBuffs_mem_ordered (es : List SlotEffect) (e : SlotEffect)
    (h : e ∈ countedBuffs es) : e ∈ orderedEffects es ∧ includedInBuffCount e = true := by
  exact List.mem_filter.mp h

/-! ### Packet limits -/

theorem foldl_set_length {α : Type} (f : List α → Nat → List α)
    (hf : ∀ v i, (f v i).length = v.length) :
    ∀ (r : List Nat) (v : List α), (r.foldl f v).length = v.length
  | [], v => rfl
  | i :: r, v => by
      simp only [List.foldl_cons]
      rw [foldl_set_length f hf r (f v i), hf v i]

theorem limitPacketEffects_length {α : Type} (effects : List α) (capacity : Nat) :
    (limitPacketEffects effects capacity).length = min capacity effects.length := by
  unfold limitPacketEffects
  by_cases hc : capacity = 0
  · simp [hc]
  · simp only [hc, if_false]
    by_cases hle : effects.length ≤ capacity
    · simp only [hle, if_true]
      exact (Nat.min_eq_right hle).symm
    · have hlt : capacity < effects.length := Nat.lt_of_not_le hle
      simp only [hle, if_false]
      have hvis : (effects.take capacity).length = capacity := by
        rw [List.length_take]
        exact Nat.min_eq_left (Nat.le_of_lt hlt)
      have hlen := foldl_set_length (fun vis i => match (effects.drop capacity)[i]? with
        | some x => vis.set (i % capacity) x
        | none => vis)
        (by intro v i; cases h : (effects.drop capacity)[i]? with
            | none => rfl
            | some x => exact List.length_set)
        (List.range (effects.drop capacity).length) (List.take capacity effects)
      calc (List.foldl (fun vis i => match (effects.drop capacity)[i]? with
            | some x => vis.set (i % capacity) x
            | none => vis) (List.take capacity effects)
            (List.range (effects.drop capacity).length)).length
          = (List.take capacity effects).length := hlen
        _ = capacity := hvis
        _ = min capacity effects.length := (Nat.min_eq_left (Nat.le_of_lt hlt)).symm

theorem limitPacketEffects_le_capacity {α : Type} (effects : List α) (capacity : Nat) :
    (limitPacketEffects effects capacity).length ≤ capacity := by
  rw [limitPacketEffects_length]
  exact Nat.min_le_left _ _

theorem limitPacketEffects_identity {α : Type} (effects : List α) (capacity : Nat)
    (h : effects.length ≤ capacity) :
    limitPacketEffects effects capacity = effects := by
  unfold limitPacketEffects
  by_cases hc : capacity = 0
  · cases effects with
    | nil => simp [limitPacketEffects, hc]
    | cons x xs => simp at h; omega
  · simp [hc, h]

theorem limitPacketEffects_zero {α : Type} (effects : List α) :
    limitPacketEffects effects 0 = [] := by
  simp [limitPacketEffects]

theorem limitPacketEffects_known :
    limitPacketEffects [1, 2, 3, 4, 5] 3 = [4, 5, 3] ∧
      limitPacketEffects [1, 2, 3] 3 = [1, 2, 3] ∧
      limitPacketEffects [1, 2, 3] 0 = [] := by
  decide

/-! ### Periodic ticks -/

theorem tickInterval_pos (i : Nat) : 1 ≤ tickInterval i := by
  unfold tickInterval
  by_cases h : i = 0
  · simp [h]
  · simp [h]; omega

theorem tickInterval_known : tickInterval 0 = 1000 ∧ tickInterval 3000 = 3000 := by decide

theorem dueTicks_eq (count intervalMs elapsedMs : Nat) :
    dueTicks count intervalMs elapsedMs = min count (elapsedMs / tickInterval intervalMs) := rfl

theorem dueTicks_le_count (count intervalMs elapsedMs : Nat) :
    dueTicks count intervalMs elapsedMs ≤ count := Nat.min_le_left _ _

theorem dueTicks_le_elapsed (count intervalMs elapsedMs : Nat) :
    dueTicks count intervalMs elapsedMs ≤ elapsedMs := by
  unfold dueTicks
  exact Nat.le_trans (Nat.min_le_right _ _) (Nat.div_le_self _ _)

theorem dueTicks_mono_elapsed (count intervalMs e1 e2 : Nat) (h : e1 ≤ e2) :
    dueTicks count intervalMs e1 ≤ dueTicks count intervalMs e2 := by
  unfold dueTicks
  apply Nat.le_min.mpr
  constructor
  · exact Nat.min_le_left _ _
  · exact Nat.le_trans (Nat.min_le_right _ _) (Nat.div_le_div_right h)

theorem dueTicks_elapsed_lt (count intervalMs elapsedMs : Nat)
    (h : elapsedMs < tickInterval intervalMs) :
    dueTicks count intervalMs elapsedMs = 0 := by
  unfold dueTicks
  rw [Nat.div_eq_of_lt h]
  simp

theorem dueTicks_full (count intervalMs elapsedMs : Nat)
    (h : count * tickInterval intervalMs ≤ elapsedMs) :
    dueTicks count intervalMs elapsedMs = count := by
  unfold dueTicks
  have hpos : 0 < tickInterval intervalMs := tickInterval_pos intervalMs
  have hdiv : count ≤ elapsedMs / tickInterval intervalMs := by
    rw [Nat.le_div_iff_mul_le hpos]
    exact h
  exact Nat.min_eq_left hdiv

theorem dueTicks_stalled (count intervalMs elapsedMs : Nat)
    (h : count * tickInterval intervalMs ≤ elapsedMs) :
    dueTicks count intervalMs elapsedMs = count := dueTicks_full count intervalMs elapsedMs h

theorem dueTicks_known :
    dueTicks 10 3000 30000 = 10 ∧
      dueTicks 10 3000 6500 = 2 ∧
      dueTicks 3 3000 100000 = 3 ∧
      dueTicks 15 1000 15000 = 15 ∧
      dueTicks 4 3000 9000 = 3 ∧
      dueTicks 7 2000 2500 = 1 ∧
      dueTicks 5 1000 0 = 0 := by
  decide

theorem dotTickTaken_zero_of_nonpos_damage (hp damage : Rat) (kills : Bool)
    (h : damage ≤ 0) : dotTickTaken hp damage kills = 0 := by
  unfold dotTickTaken
  cases kills
  · simp only [Bool.false_eq_true, ite_false]
    have hmax : max 0 damage = 0 := by grind
    rw [hmax]
    have hmin : min 0 (hp - 1) ≤ 0 := by grind
    have : max 0 (min 0 (hp - 1)) = 0 := by grind
    exact this
  · simp only [ite_true]
    have hmax : max 0 damage = 0 := by grind
    exact hmax

theorem dotTickTaken_nonneg (hp damage : Rat) (kills : Bool) :
    0 ≤ dotTickTaken hp damage kills := by
  unfold dotTickTaken
  cases kills <;> grind

theorem dotTickTaken_le_max_zero (hp damage : Rat) (kills : Bool) :
    dotTickTaken hp damage kills ≤ max 0 damage := by
  unfold dotTickTaken
  cases kills
  · simp only [Bool.false_eq_true, ite_false]
    grind
  · simp only [ite_true]
    exact Rat.le_refl

theorem dotHpAfter_floor (hp damage : Rat) (h : 1 ≤ hp) :
    1 ≤ dotHpAfter hp damage false := by
  unfold dotHpAfter dotTickTaken
  simp only [Bool.false_eq_true, ite_false]
  grind

theorem dotHpAfter_at_one (hp damage : Rat) (h : hp ≤ 1) :
    dotHpAfter hp damage false = hp := by
  unfold dotHpAfter dotTickTaken
  simp only [Bool.false_eq_true, ite_false]
  grind

theorem dotHpAfter_zero_damage (hp damage : Rat) (h : damage ≤ 0) :
    dotHpAfter hp damage false = hp := by
  unfold dotHpAfter
  rw [dotTickTaken_zero_of_nonpos_damage hp damage false h]
  grind

theorem dotHpAfter_kills (hp damage : Rat) (ha : 0 ≤ damage) :
    dotHpAfter hp damage true = hp - damage := by
  unfold dotHpAfter dotTickTaken
  simp only [ite_true]
  have hmax : max 0 damage = damage := by grind
  rw [hmax]

theorem dotHpAfter_eq (hp damage : Rat) (h : 1 ≤ hp) (ha : 0 ≤ damage) :
    dotHpAfter hp damage false = max 1 (hp - damage) := by
  unfold dotHpAfter dotTickTaken
  simp only [Bool.false_eq_true, ite_false]
  by_cases hd : damage ≤ hp - 1
  · have hm : min (max 0 damage) (hp - 1) = damage := by grind
    rw [hm]; grind
  · have hm : min (max 0 damage) (hp - 1) = hp - 1 := by grind
    rw [hm]; grind

theorem max_one_sub (x y : Rat) (hy : 0 ≤ y) : max 1 (max 1 x - y) = max 1 (x - y) := by
  by_cases hx : 1 ≤ x
  · have h1 : max 1 x = x := by grind
    rw [h1]
  · have h1 : max 1 x = 1 := by grind
    rw [h1]
    have h3 : max 1 (1 - y) = 1 := by grind
    rw [h3]
    have h5 : max 1 (x - y) = 1 := by grind
    rw [h5]

theorem applyDot_noKills (damage : Rat) (ha : 0 ≤ damage) :
    ∀ (n : Nat) (hp : Rat), 1 ≤ hp → applyDot damage false n hp = max 1 (hp - (n : Rat) * damage)
  | 0, hp, h => by simp [applyDot]; grind
  | n + 1, hp, h => by
      simp only [applyDot]
      rw [dotHpAfter_eq hp damage h ha, applyDot_noKills damage ha n (max 1 (hp - damage)) (by grind)]
      have hn : 0 ≤ (n : Rat) * damage := Rat.mul_nonneg (Rat.natCast_nonneg) ha
      rw [max_one_sub (hp - damage) ((n : Rat) * damage) hn]
      have hcast : ((n + 1 : Nat) : Rat) = (n : Rat) + 1 := by simp
      rw [hcast]; grind

theorem applyDot_kills (damage : Rat) (ha : 0 ≤ damage) :
    ∀ (n : Nat) (hp : Rat), applyDot damage true n hp = hp - (n : Rat) * damage
  | 0, hp => by simp [applyDot]; grind
  | n + 1, hp => by
      simp only [applyDot]
      rw [dotHpAfter_kills hp damage ha, applyDot_kills damage ha n (hp - damage)]
      have hcast : ((n + 1 : Nat) : Rat) = (n : Rat) + 1 := by simp
      rw [hcast]; grind

theorem applyDot_floor (damage : Rat) (ha : 0 ≤ damage) (n : Nat) (hp : Rat) (h : 1 ≤ hp) :
    1 ≤ applyDot damage false n hp := by
  rw [applyDot_noKills damage ha n hp h]
  grind

theorem min_max_add (a b m : Rat) (hb : 0 ≤ b) : min m (min m a + b) = min m (a + b) := by
  by_cases ha : m ≤ a
  · have h1 : min m a = m := by grind
    rw [h1]
    have h3 : min m (m + b) = m := by grind
    rw [h3]
    have h5 : min m (a + b) = m := by grind
    rw [h5]
  · have h1 : min m a = a := by grind
    rw [h1]

theorem max_zero_sub (a b : Rat) (hb : 0 ≤ b) : max 0 (max 0 a - b) = max 0 (a - b) := by
  by_cases ha : 0 ≤ a
  · have h1 : max 0 a = a := by grind
    rw [h1]
  · have h1 : max 0 a = 0 := by grind
    rw [h1]
    have h3 : max 0 (0 - b) = 0 := by grind
    rw [h3]
    have h5 : max 0 (a - b) = 0 := by grind
    rw [h5]

theorem applyHot_eq (amount maxHp : Rat) (ha : 0 ≤ amount) :
    ∀ (n : Nat) (hp : Rat), hp ≤ maxHp →
      applyHot amount maxHp n hp = min maxHp (hp + (n : Rat) * amount)
  | 0, hp, h => by simp [applyHot]; grind
  | n + 1, hp, h => by
      simp only [applyHot, hotHpAfter]
      rw [applyHot_eq amount maxHp ha n (min maxHp (hp + amount)) (by grind)]
      have hn : 0 ≤ (n : Rat) * amount := Rat.mul_nonneg (Rat.natCast_nonneg) ha
      rw [min_max_add (hp + amount) ((n : Rat) * amount) maxHp hn]
      have hcast : ((n + 1 : Nat) : Rat) = (n : Rat) + 1 := by simp
      rw [hcast]; grind

theorem applyManaHot_eq (amount maxMp : Rat) (ha : 0 ≤ amount) :
    ∀ (n : Nat) (mp : Rat), mp ≤ maxMp →
      applyManaHot amount maxMp n mp = min maxMp (mp + (n : Rat) * amount)
  | 0, mp, h => by simp [applyManaHot]; grind
  | n + 1, mp, h => by
      simp only [applyManaHot, manaHotMpAfter]
      rw [applyManaHot_eq amount maxMp ha n (min maxMp (mp + amount)) (by grind)]
      have hn : 0 ≤ (n : Rat) * amount := Rat.mul_nonneg (Rat.natCast_nonneg) ha
      rw [min_max_add (mp + amount) ((n : Rat) * amount) maxMp hn]
      have hcast : ((n + 1 : Nat) : Rat) = (n : Rat) + 1 := by simp
      rw [hcast]; grind

theorem applyManaDot_eq (amount : Rat) (ha : 0 ≤ amount) :
    ∀ (n : Nat) (mp : Rat), 0 ≤ mp →
      applyManaDot amount n mp = max 0 (mp - (n : Rat) * amount)
  | 0, mp, h => by simp [applyManaDot]; grind
  | n + 1, mp, h => by
      simp only [applyManaDot, manaDotMpAfter]
      rw [applyManaDot_eq amount ha n (max 0 (mp - amount)) (by grind)]
      have hn : 0 ≤ (n : Rat) * amount := Rat.mul_nonneg (Rat.natCast_nonneg) ha
      rw [max_zero_sub (mp - amount) ((n : Rat) * amount) hn]
      have hcast : ((n + 1 : Nat) : Rat) = (n : Rat) + 1 := by simp
      rw [hcast]; grind

theorem applyHot_le_max (amount maxHp : Rat) (ha : 0 ≤ amount) (n : Nat) (hp : Rat)
    (h : hp ≤ maxHp) : applyHot amount maxHp n hp ≤ maxHp := by
  rw [applyHot_eq amount maxHp ha n hp h]
  grind

theorem applyHot_ge (amount maxHp : Rat) (ha : 0 ≤ amount) (n : Nat) (hp : Rat)
    (h : hp ≤ maxHp) : hp ≤ applyHot amount maxHp n hp := by
  rw [applyHot_eq amount maxHp ha n hp h]
  have hn : 0 ≤ (n : Rat) * amount := Rat.mul_nonneg (Rat.natCast_nonneg) ha
  grind

theorem applyManaHot_le_max (amount maxMp : Rat) (ha : 0 ≤ amount) (n : Nat) (mp : Rat)
    (h : mp ≤ maxMp) : applyManaHot amount maxMp n mp ≤ maxMp := by
  rw [applyManaHot_eq amount maxMp ha n mp h]
  grind

theorem applyManaHot_ge (amount maxMp : Rat) (ha : 0 ≤ amount) (n : Nat) (mp : Rat)
    (h : mp ≤ maxMp) : mp ≤ applyManaHot amount maxMp n mp := by
  rw [applyManaHot_eq amount maxMp ha n mp h]
  have hn : 0 ≤ (n : Rat) * amount := Rat.mul_nonneg (Rat.natCast_nonneg) ha
  grind

theorem applyManaDot_nonneg (amount : Rat) (ha : 0 ≤ amount) (n : Nat) (mp : Rat)
    (h : 0 ≤ mp) : 0 ≤ applyManaDot amount n mp := by
  rw [applyManaDot_eq amount ha n mp h]
  grind

theorem applyManaDot_le_self (amount : Rat) (ha : 0 ≤ amount) (n : Nat) (mp : Rat)
    (h : 0 ≤ mp) : applyManaDot amount n mp ≤ mp := by
  rw [applyManaDot_eq amount ha n mp h]
  have hn : 0 ≤ (n : Rat) * amount := Rat.mul_nonneg (Rat.natCast_nonneg) ha
  grind

theorem ticksFired_eq (kind : TickKind) (count intervalMs elapsedMs : Nat) (amount : Rat)
    (hp maxHp mp maxMp : Rat) (kills : Bool) :
    (tickOutcome kind count intervalMs elapsedMs amount hp maxHp mp maxMp kills).ticksFired =
      dueTicks count intervalMs elapsedMs := by
  unfold tickOutcome
  cases kind <;> rfl

theorem tickOutcome_dot_count_10 :
    tickOutcome .dot 10 3000 30000 18 500 500 0 0 false =
      { ticksFired := 10, hp := 320, mp := 0 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 10 3000 30000 = 10 := by decide
  rw [hd, applyDot_noKills 18 (by decide) 10 500 (by decide)]
  grind

theorem tickOutcome_dot_partial :
    tickOutcome .dot 10 3000 6500 18 500 500 0 0 false =
      { ticksFired := 2, hp := 464, mp := 0 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 10 3000 6500 = 2 := by decide
  rw [hd, applyDot_noKills 18 (by decide) 2 500 (by decide)]
  grind

theorem tickOutcome_dot_floor :
    tickOutcome .dot 10 3000 30000 18 50 500 0 0 false =
      { ticksFired := 10, hp := 1, mp := 0 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 10 3000 30000 = 10 := by decide
  rw [hd, applyDot_noKills 18 (by decide) 10 50 (by decide)]
  grind

theorem tickOutcome_dot_kills :
    tickOutcome .dot 10 3000 3000 30 20 500 0 0 true =
      { ticksFired := 1, hp := -10, mp := 0 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 10 3000 3000 = 1 := by decide
  rw [hd, applyDot_kills 30 (by decide) 1 20]
  grind

theorem tickOutcome_stalled_once :
    tickOutcome .dot 3 3000 100000 10 100 500 0 0 false =
      { ticksFired := 3, hp := 70, mp := 0 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 3 3000 100000 = 3 := by decide
  rw [hd, applyDot_noKills 10 (by decide) 3 100 (by decide)]
  grind

theorem tickOutcome_hot_final_tick :
    tickOutcome .hot 15 1000 15000 20 100 500 0 0 false =
      { ticksFired := 15, hp := 400, mp := 0 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 15 1000 15000 = 15 := by decide
  rw [hd, applyHot_eq 20 500 (by decide) 15 100 (by decide)]
  grind

theorem tickOutcome_manadot :
    tickOutcome .manaDot 4 3000 9000 15 100 100 100 100 false =
      { ticksFired := 3, hp := 100, mp := 55 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 4 3000 9000 = 3 := by decide
  rw [hd, applyManaDot_eq 15 (by decide) 3 100 (by decide)]
  grind

theorem tickOutcome_manahot :
    tickOutcome .manaHot 4 5000 20000 15 100 100 10 100 false =
      { ticksFired := 4, hp := 100, mp := 70 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 4 5000 20000 = 4 := by decide
  rw [hd, applyManaHot_eq 15 100 (by decide) 4 10 (by decide)]
  grind

theorem tickOutcome_hot_cap :
    tickOutcome .hot 10 1000 10000 20 90 100 0 0 false =
      { ticksFired := 10, hp := 100, mp := 0 } := by
  unfold tickOutcome
  dsimp only
  have hd : dueTicks 10 1000 10000 = 10 := by decide
  rw [hd, applyHot_eq 20 100 (by decide) 10 90 (by decide)]
  grind

theorem resolveTickAmount_fixed (byLevel : List Rat) (a power : Rat) (level : Nat) :
    resolveTickAmount byLevel (some a) power level = a := by
  simp [resolveTickAmount]

theorem resolveTickAmount_level_array_known :
    resolveTickAmount [12, 15, 18] none 99 1 = 12 ∧
      resolveTickAmount [12, 15, 18] none 99 2 = 15 ∧
      resolveTickAmount [12, 15, 18] none 99 3 = 18 := by
  decide

theorem resolveTickAmount_power (power : Rat) (level : Nat) :
    resolveTickAmount [] none power level = power := by
  unfold resolveTickAmount
  simp

theorem resolveTickAmount_known :
    resolveTickAmount [12, 15, 18] (some 2) 1 1 = 2 ∧
      resolveTickAmount [12, 15, 18] none 1 1 = 12 ∧
      resolveTickAmount [0] none 5 1 = 0 ∧
      resolveTickAmount [] none 7 2 = 7 := by
  decide

/-! ### Expiry and logout persistence -/

theorem activeAt_iff (e : PersistEffect) (now : Int) :
    activeAt e now = true ↔
      e.expiresAt = none ∨ ∃ t, e.expiresAt = some t ∧ now < t := by
  unfold activeAt
  cases h : e.expiresAt with
  | none => simp
  | some t =>
      simp only [decide_eq_true_eq]
      constructor
      · intro hlt; exact Or.inr ⟨t, rfl, hlt⟩
      · rintro (h0 | ⟨t', ht', hlt⟩)
        · simp at h0
        · simp only [Option.some.injEq] at ht'; subst ht'; exact hlt

theorem shouldPersist_iff (e : PersistEffect) (now : Int) :
    shouldPersist e now = true ↔
      e.kind = "buff" ∧ e.toggle = false ∧ activeAt e now = true := by
  unfold shouldPersist
  simp only [Bool.and_eq_true, beq_iff_eq]
  constructor
  · rintro ⟨⟨hk, ht⟩, ha⟩
    refine ⟨hk, ?_, ha⟩
    cases h : e.toggle <;> simp_all
  · rintro ⟨hk, ht, ha⟩
    exact ⟨⟨hk, by simp [ht]⟩, ha⟩

theorem pruneEffects_mem_iff (es : List PersistEffect) (now : Int) (e : PersistEffect) :
    e ∈ pruneEffects es now ↔ e ∈ es ∧ activeAt e now = true := by
  unfold pruneEffects activeAt
  rw [List.mem_filter]

theorem pruneEffects_removes_expired (es : List PersistEffect) (now : Int) (e : PersistEffect)
    (he : e ∈ es) (hexp : ∃ t, e.expiresAt = some t ∧ t ≤ now) :
    e ∉ pruneEffects es now := by
  rw [pruneEffects_mem_iff]
  rintro ⟨_, ha⟩
  rcases hexp with ⟨t, ht, hle⟩
  unfold activeAt at ha
  rw [ht] at ha
  simp only [decide_eq_true_eq] at ha
  omega

theorem pruneEffects_keeps_active (es : List PersistEffect) (now : Int) (e : PersistEffect)
    (he : e ∈ es) (ha : activeAt e now = true) :
    e ∈ pruneEffects es now :=
  (pruneEffects_mem_iff es now e).mpr ⟨he, ha⟩

theorem serializedActiveAt_serializeOne (e : PersistEffect) (now : Int) :
    serializedActiveAt (serializeOne e) now = activeAt e now := by
  unfold serializedActiveAt activeAt serializeOne
  rfl

theorem restoreEffects_mem_iff (es : List SerializedEffect) (now : Int) (e : SerializedEffect) :
    e ∈ restoreEffects es now ↔ e ∈ es ∧ serializedActiveAt e now = true := by
  unfold restoreEffects
  rw [List.mem_filter]

theorem persistEffects_mem_iff (es : List PersistEffect) (now : Int) (s : SerializedEffect) :
    s ∈ persistEffects es now ↔
      ∃ e ∈ es, shouldPersist e now = true ∧ serializeOne e = s := by
  unfold persistEffects
  simp only [List.mem_map, List.mem_filter]
  constructor
  · rintro ⟨e, ⟨he, hp⟩, hs⟩
    exact ⟨e, he, hp, hs⟩
  · rintro ⟨e, he, hp, hs⟩
    exact ⟨e, ⟨he, hp⟩, hs⟩

/-! Note: `persistEffects_only_buffs` / `persistEffects_not_toggle` characterize the **buffs-only persistence kernel**; the final L2Solo policy is persist-all active effects with remaining expiry/phase across logout/relogin, and persist-all is a Goal v14 clean-core runtime-equivalence obligation (#293), not claimed proven here. -/

theorem persistEffects_only_buffs (es : List PersistEffect) (now : Int) (s : SerializedEffect)
    (h : s ∈ persistEffects es now) :
    ∃ e ∈ es, e.kind = "buff" ∧ e.toggle = false ∧ activeAt e now = true ∧
      serializeOne e = s := by
  rw [persistEffects_mem_iff] at h
  rcases h with ⟨e, he, hp, rfl⟩
  rw [shouldPersist_iff] at hp
  exact ⟨e, he, hp.1, hp.2.1, hp.2.2, rfl⟩

theorem persistEffects_not_toggle (es : List PersistEffect) (now : Int)
    (s : SerializedEffect) (h : s ∈ persistEffects es now) : s.toggle = false := by
  rcases persistEffects_only_buffs es now s h with ⟨e, _, _, _, _, rfl⟩
  rfl

theorem persistEffects_preserves_fields (es : List PersistEffect) (now : Int)
    (s : SerializedEffect) (h : s ∈ persistEffects es now) :
    ∃ e ∈ es, s.key = e.key ∧ s.id = e.id ∧ s.level = e.level ∧
      s.expiresAt = e.expiresAt ∧ s.sequence = e.sequence := by
  rw [persistEffects_mem_iff] at h
  rcases h with ⟨e, he, _, rfl⟩
  exact ⟨e, he, rfl, rfl, rfl, rfl, rfl⟩

theorem restore_persisted_mem (es : List PersistEffect) (now : Int) (s : SerializedEffect)
    (h : s ∈ persistEffects es now) : s ∈ restoreEffects (persistEffects es now) now := by
  rw [restoreEffects_mem_iff]
  refine ⟨h, ?_⟩
  rcases persistEffects_only_buffs es now s h with ⟨e, _, _, _, ha, rfl⟩
  rw [serializedActiveAt_serializeOne]
  exact ha

theorem restore_after_persist_complete (es : List PersistEffect) (now : Int) :
    restoreEffects (persistEffects es now) now = persistEffects es now := by
  apply List.filter_eq_self.mpr
  intro s hs
  rcases persistEffects_only_buffs es now s hs with ⟨e, _, _, _, ha, rfl⟩
  rw [serializedActiveAt_serializeOne]
  exact ha

theorem persist_known_values :
    (persistEffects
      [{ key := "buff1", kind := "buff", expiresAt := some 2000, sequence := 1 },
       { key := "buff2", kind := "buff", expiresAt := some 500, sequence := 2 },
       { key := "debuff1", kind := "debuff", expiresAt := some 5000, sequence := 3 },
       { key := "toggle1", kind := "buff", toggle := true, expiresAt := none, sequence := 4 },
       { key := "dot1", kind := "debuff", expiresAt := some 9000, sequence := 5 }] 1000).map
        (fun s => s.key) = ["buff1"] ∧
      (persistEffects
        [{ key := "buff1", kind := "buff", expiresAt := some 2000, sequence := 1 },
         { key := "buff2", kind := "buff", expiresAt := some 500, sequence := 2 },
         { key := "debuff1", kind := "debuff", expiresAt := some 5000, sequence := 3 },
         { key := "toggle1", kind := "buff", toggle := true, expiresAt := none, sequence := 4 },
         { key := "dot1", kind := "debuff", expiresAt := some 9000, sequence := 5 }] 0).map
          (fun s => s.key) = ["buff1", "buff2"] ∧
      (persistEffects
        [{ key := "buff1", kind := "buff", expiresAt := some 2000, sequence := 1 },
         { key := "buff2", kind := "buff", expiresAt := some 500, sequence := 2 },
         { key := "debuff1", kind := "debuff", expiresAt := some 5000, sequence := 3 },
         { key := "toggle1", kind := "buff", toggle := true, expiresAt := none, sequence := 4 },
         { key := "dot1", kind := "debuff", expiresAt := some 9000, sequence := 5 }] 0 |> fun l =>
          restoreEffects l 1000 |>.map (fun s => s.key)) = ["buff1"] := by
  decide

theorem prune_known_values :
    (pruneEffects [{ key := "a", expiresAt := some 999 },
      { key := "b", expiresAt := some 1000 }, { key := "c", expiresAt := some 1001 },
      { key := "d", expiresAt := none }] 1000).map (fun e => e.key) = ["c", "d"] ∧
      activeAt { key := "x", expiresAt := some 999 } 1000 = false ∧
      activeAt { key := "x", expiresAt := some 1000 } 1000 = false ∧
      activeAt { key := "x", expiresAt := some 1001 } 1000 = true ∧
      activeAt { key := "x", expiresAt := none } 1000 = true := by
  decide

theorem prune_expiry_boundary :
    (activeAt { key := "x", expiresAt := some 1000 } 1000 = false) ∧
      (activeAt { key := "x", expiresAt := some 1000 } 999 = true) := by
  decide

end C4Spec.Proofs.Effects
