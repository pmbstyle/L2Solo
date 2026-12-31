import C4Spec.Geodata
import C4Spec.Proofs.WorldRules

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Geodata

open C4Spec.Geodata
open C4Spec.WorldRules

/-! Clean-room proofs for the geodata codec, indexing, step rule, LOS
branches, A* heuristic, barriers and zone geometry. Every public theorem is
audited in `C4Spec/CheckAxioms.lean`. -/

/-! ### Cell codec and nearest-layer selection -/

theorem signExtend16_bounds (raw : Nat) (h : raw < 65536) :
    -32768 ≤ signExtend16 raw ∧ signExtend16 raw ≤ 32767 := by
  unfold signExtend16
  split <;> omega

theorem decodeFlat_nswe (raw : Nat) : (decodeFlat raw).nswe = 15 := rfl

theorem decodeFlat_known :
    decodeFlat 64302 = { z := -1234, nswe := 15 } ∧
      decodeFlat 0 = { z := 0, nswe := 15 } ∧
      decodeFlat 32767 = { z := 32767, nswe := 15 } ∧
      decodeFlat 32768 = { z := -32768, nswe := 15 } ∧
      decodeFlat 65535 = { z := -1, nswe := 15 } := by
  unfold decodeFlat signExtend16
  decide

theorem decodeFlat_known_z :
    (decodeFlat 64302).z = -1234 ∧ (decodeFlat 0).z = 0 ∧
      (decodeFlat 32767).z = 32767 ∧ (decodeFlat 32768).z = -32768 := by
  unfold decodeFlat signExtend16
  decide

theorem decodeWord_z_bounds (raw : Nat) :
    -16384 ≤ (decodeWord raw).z ∧ (decodeWord raw).z ≤ 16376 :=
  C4Spec.Proofs.WorldRules.decodeCellZ_bounds raw

theorem decodeWord_nswe (raw : Nat) : (decodeWord raw).nswe ≤ 15 :=
  C4Spec.Proofs.WorldRules.decodeCellNswe_bounds raw

theorem decodeWord_known :
    decodeWord 65528 = { z := -8, nswe := 8 } ∧
      decodeWord 32768 = { z := -16384, nswe := 0 } ∧
      decodeWord 32752 = { z := 16376, nswe := 0 } ∧
      decodeWord 0 = { z := 0, nswe := 0 } ∧
      decodeWord 15 = { z := 0, nswe := 15 } ∧
      decodeWord 4661 = { z := 2328, nswe := 5 } := by
  unfold decodeWord decodeCellZ decodeCellNswe signExtend12
  decide

theorem nearestFrom_none_iff (q : Int) (layers : List Layer) :
    nearestFrom q layers = none ↔ layers = [] := by
  cases layers with
  | nil => simp [nearestFrom]
  | cons head rest =>
    cases h : nearestFrom q rest with
    | none => simp [nearestFrom, h]
    | some t =>
      obtain ⟨j, l, d⟩ := t
      have hred : nearestFrom q (head :: rest) =
          (if Int.natAbs (head.z - q) ≤ d then some (0, head, Int.natAbs (head.z - q))
            else some (j + 1, l, d)) := by
        simp [nearestFrom, h]
      rw [hred]
      split <;> simp

theorem nearestFrom_spec (q : Int) (layers : List Layer) {j : Nat} {l : Layer} {d : Nat}
    (h : nearestFrom q layers = some (j, l, d)) :
    layers[j]? = some l ∧ d = Int.natAbs (l.z - q) ∧
      (∀ (k : Nat) (lk : Layer), layers[k]? = some lk → d ≤ Int.natAbs (lk.z - q)) ∧
      (∀ (k : Nat), k < j → ∀ (lk : Layer), layers[k]? = some lk → d < Int.natAbs (lk.z - q)) := by
  induction layers generalizing j l d with
  | nil => simp [nearestFrom] at h
  | cons head rest ih =>
    cases hr : nearestFrom q rest with
    | none =>
      have hrest : rest = [] := (nearestFrom_none_iff q rest).mp hr
      subst hrest
      have hh : nearestFrom q [head] = some (0, head, Int.natAbs (head.z - q)) := by
        simp [nearestFrom]
      rw [hh] at h
      simp only [Prod.mk.injEq, Option.some.injEq] at h
      obtain ⟨rfl, rfl, rfl⟩ := h
      refine ⟨rfl, rfl, ?_, ?_⟩
      · intro k lk hk
        cases k with
        | zero => simp at hk; subst hk; exact Nat.le_refl _
        | succ k => simp at hk
      · intro k hk lk hlk
        cases k with
        | zero => exact absurd hk (Nat.not_lt_zero _)
        | succ k => simp at hlk
    | some t =>
      obtain ⟨j0, l0, d0⟩ := t
      have hspec := ih hr
      have hred : nearestFrom q (head :: rest) =
          (if Int.natAbs (head.z - q) ≤ d0 then some (0, head, Int.natAbs (head.z - q))
            else some (j0 + 1, l0, d0)) := by
        simp [nearestFrom, hr]
      rw [hred] at h
      by_cases hle : Int.natAbs (head.z - q) ≤ d0
      · rw [if_pos hle] at h
        simp only [Prod.mk.injEq, Option.some.injEq] at h
        obtain ⟨rfl, rfl, rfl⟩ := h
        refine ⟨rfl, rfl, ?_, ?_⟩
        · intro k lk hk
          cases k with
          | zero => simp at hk; subst hk; exact Nat.le_refl _
          | succ k =>
            simp at hk
            exact Nat.le_trans hle (hspec.2.2.1 k lk hk)
        · intro k hk lk hlk
          cases k with
          | zero => exact absurd hk (Nat.not_lt_zero _)
          | succ k => omega
      · rw [if_neg hle] at h
        simp only [Prod.mk.injEq, Option.some.injEq] at h
        obtain ⟨rfl, rfl, rfl⟩ := h
        refine ⟨?_, hspec.2.1, ?_, ?_⟩
        · simp [hspec.1]
        · intro k lk hk
          cases k with
          | zero =>
            simp at hk; subst hk
            have hlt : d0 < Int.natAbs (head.z - q) := by omega
            exact Nat.le_of_lt hlt
          | succ k =>
            simp at hk
            exact hspec.2.2.1 k lk hk
        · intro k hk lk hlk
          cases k with
          | zero =>
            simp at hlk; subst hlk
            omega
          | succ k =>
            simp at hlk
            have hk' : k < j0 := by omega
            exact hspec.2.2.2 k hk' lk hlk

theorem nearestFrom_first_on_tie (q : Int) (layers : List Layer) {j : Nat} {l : Layer} {d : Nat}
    (h : nearestFrom q layers = some (j, l, d)) (k : Nat) (lk : Layer)
    (hk : layers[k]? = some lk) (hd : Int.natAbs (lk.z - q) = d) : j ≤ k := by
  by_cases hjk : j ≤ k
  · exact hjk
  · exfalso
    have hklt : k < j := by omega
    have hspec := (nearestFrom_spec q layers h).2.2.2 k hklt lk hk
    rw [hd] at hspec
    omega

theorem nearestZ_mem (q : Int) (layers : List Layer) {z : Int}
    (h : nearestZ layers q = some z) : ∃ l ∈ layers, l.z = z := by
  unfold nearestZ at h
  cases hf : nearestFrom q layers with
  | none => simp [hf] at h
  | some t =>
    obtain ⟨j, l, d⟩ := t
    simp only [hf, Option.map_some, Option.some.injEq] at h
    subst h
    have hs := nearestFrom_spec q layers hf
    exact ⟨l, List.mem_iff_getElem?.mpr ⟨j, hs.1⟩, rfl⟩

theorem nearestZ_minimal (q : Int) (layers : List Layer) {z : Int}
    (h : nearestZ layers q = some z) :
    ∀ l ∈ layers, Int.natAbs (z - q) ≤ Int.natAbs (l.z - q) := by
  unfold nearestZ at h
  cases hf : nearestFrom q layers with
  | none => simp [hf] at h
  | some t =>
    obtain ⟨j, l, d⟩ := t
    simp only [hf, Option.map_some, Option.some.injEq] at h
    subst h
    have hs := nearestFrom_spec q layers hf
    intro lk hlk
    obtain ⟨k, hk⟩ := List.mem_iff_getElem?.mp hlk
    rw [← hs.2.1]
    exact hs.2.2.1 k lk hk

theorem nearestZ_none_iff (q : Int) (layers : List Layer) :
    nearestZ layers q = none ↔ layers = [] := by
  unfold nearestZ
  rw [Option.map_eq_none_iff, nearestFrom_none_iff]

private def mkLayer (z : Int) : Layer := { z := z, nswe := 0 }

theorem nearestZ_known :
    nearestZ [mkLayer (-100), mkLayer 100] 0 = some (-100) ∧
      nearestZ [mkLayer (-100), mkLayer 100] 40 = some 100 ∧
      nearestZ [mkLayer (-100), mkLayer 100] 1000 = some 100 ∧
      nearestZ [mkLayer (-100), mkLayer 100] (-1000) = some (-100) := by
  decide

theorem nearestFrom_tie_first :
    nearestFrom 0 [mkLayer (-100), mkLayer 100] = some (0, mkLayer (-100), 100) := by
  decide

theorem decodeBlock_flat_known :
    decodeBlock .flat [64302] 0 0 = { z := -1234, nswe := 15 } := by
  unfold decodeBlock decodeFlat signExtend16
  decide

theorem decodeBlock_complex_known :
    decodeBlock .complex [65528] 0 0 = decodeWord 65528 ∧
      decodeBlock .complex [32768] 0 0 = decodeWord 32768 ∧
      decodeBlock .complex [4661] 0 0 = decodeWord 4661 := by
  simp [decodeBlock]

theorem decodeBlock_multilayer_tie_first :
    (decodeBlock .multilayer [65344, 192] 0 0).z = -96 := by
  unfold decodeBlock decodeWord decodeCellZ decodeCellNswe signExtend12 nearestFrom
  decide

theorem decodeBlock_multilayer_nearest_high :
    (decodeBlock .multilayer [65344, 192] 40 0).z = 96 ∧
      (decodeBlock .multilayer [65344, 192] 1000 0).z = 96 ∧
      (decodeBlock .multilayer [65344, 192] (-1000) 0).z = -96 := by
  unfold decodeBlock decodeWord decodeCellZ decodeCellNswe signExtend12 nearestFrom
  decide

theorem decodeBlock_complex_empty_fallback (q input : Int) :
    decodeBlock .complex [] q input = { z := input, nswe := 15 } := rfl

theorem decodeBlock_multilayer_empty_fallback (q input : Int) :
    decodeBlock .multilayer [] q input = { z := input, nswe := 15 } := by
  simp [decodeBlock, nearestFrom]

theorem missingCell_known (inputZ : Int) :
    (missingCell inputZ).z = inputZ ∧ (missingCell inputZ).nswe = 15 := by
  simp [missingCell]

theorem blockedCell_known (inputZ : Int) :
    (blockedCell inputZ).z = inputZ ∧ (blockedCell inputZ).nswe = 0 := by
  simp [blockedCell]

theorem decodeRegionBlock_unknown (btype : Nat) (payload : List Nat) (q input : Int)
    (h0 : btype ≠ 0) (h1 : btype ≠ 1) (h2 : btype ≠ 2) :
    decodeRegionBlock btype payload q input = missingCell input := by
  unfold decodeRegionBlock
  split
  · omega
  · omega
  · omega
  · rfl

theorem decodeRegionBlock_flat (payload : List Nat) (q input : Int) :
    decodeRegionBlock 0 payload q input = decodeBlock .flat payload q input := rfl

theorem decodeRegionBlock_complex (payload : List Nat) (q input : Int) :
    decodeRegionBlock 1 payload q input = decodeBlock .complex payload q input := rfl

theorem decodeRegionBlock_multilayer (payload : List Nat) (q input : Int) :
    decodeRegionBlock 2 payload q input = decodeBlock .multilayer payload q input := rfl

/-! ### Region, block and cell indexing -/

theorem localX_eq (x : Int) : localX x = x - (regionX x - 20) * 32768 := by
  unfold localX regionX
  have h1 : 32768 * Int.ediv x 32768 + Int.emod x 32768 = x :=
    Int.mul_ediv_add_emod x 32768
  omega

theorem localY_eq (y : Int) : localY y = y - (regionY y - 18) * 32768 := by
  unfold localY regionY
  have h1 : 32768 * Int.ediv y 32768 + Int.emod y 32768 = y :=
    Int.mul_ediv_add_emod y 32768
  omega

theorem localXFromRegion_eq (x : Int) : localXFromRegion x = localX x := by
  unfold localXFromRegion
  exact (localX_eq x).symm

theorem localYFromRegion_eq (y : Int) : localYFromRegion y = localY y := by
  unfold localYFromRegion
  exact (localY_eq y).symm

theorem regionXY_reconstruct (x y : Int) :
    x = (regionX x - 20) * 32768 + localX x ∧
      y = (regionY y - 18) * 32768 + localY y := by
  constructor
  · rw [localX_eq]; omega
  · rw [localY_eq]; omega

theorem regionCellIndex_known :
    regionCellIndex 0 0 = 0 ∧ regionCellIndex 32767 32767 = 65535 ∧
      regionCellIndex 100000 (-50000) = 27339 ∧ regionCellIndex 83396 147904 = 23580 := by
  unfold regionCellIndex localX localY
  decide

theorem regionX_known :
    regionX 0 = 20 ∧ regionX 32767 = 20 ∧ regionX 32768 = 21 ∧
      regionX (-1) = 19 ∧ regionX (-32768) = 19 ∧ regionX 100000 = 23 ∧
      regionX (-84058) = 17 := by
  unfold regionX
  decide

theorem regionY_known :
    regionY 0 = 18 ∧ regionY 32767 = 18 ∧ regionY 32768 = 19 ∧
      regionY (-1) = 17 ∧ regionY (-32768) = 17 ∧ regionY (-50000) = 16 ∧
      regionY 244604 = 25 := by
  unfold regionY
  decide

theorem localX_known :
    localX 0 = 0 ∧ localX 32767 = 32767 ∧ localX 32768 = 0 ∧
      localX (-1) = 32767 ∧ localX (-32768) = 0 ∧ localX 100000 = 1696 ∧
      localX (-84058) = 14246 := by
  unfold localX
  decide

theorem localY_known :
    localY 0 = 0 ∧ localY 32767 = 32767 ∧ localY 32768 = 0 ∧
      localY (-1) = 32767 ∧ localY (-32768) = 0 ∧ localY (-50000) = 15536 ∧
      localY 244604 = 15228 := by
  unfold localY
  decide

theorem blockIndex_known :
    blockIndex 0 0 = 0 ∧ blockIndex 32767 32767 = 65535 ∧
      blockIndex 100000 (-50000) = 3449 ∧ blockIndex 83396 147904 = 35715 ∧
      blockIndex (-84058) 244604 = 28534 := by
  unfold blockIndex localX localY
  decide

theorem cellInBlock_known :
    cellInBlock 0 0 = 0 ∧ cellInBlock 32767 32767 = 63 ∧
      cellInBlock 100000 (-50000) = 19 ∧ cellInBlock 83396 147904 = 36 ∧
      cellInBlock (-84058) 244604 = 23 := by
  unfold cellInBlock localX localY
  decide

theorem blockIndex_lt (x y : Int) : blockIndex x y < 65536 := by
  unfold blockIndex
  have hx := C4Spec.Proofs.WorldRules.localX_bounds x
  have hy := C4Spec.Proofs.WorldRules.localY_bounds y
  have hx' : (localX x).toNat < 32768 := by omega
  have hy' : (localY y).toNat < 32768 := by omega
  have hxa : ((localX x).toNat / 128 % 256) < 256 := Nat.mod_lt _ (by decide)
  have hya : ((localY y).toNat / 128 % 256) < 256 := Nat.mod_lt _ (by decide)
  omega

theorem cellInBlock_lt (x y : Int) : cellInBlock x y < 64 := by
  unfold cellInBlock
  have hx := C4Spec.Proofs.WorldRules.localX_bounds x
  have hy := C4Spec.Proofs.WorldRules.localY_bounds y
  have hx' : (localX x).toNat < 32768 := by omega
  have hy' : (localY y).toNat < 32768 := by omega
  have hxa : ((localX x).toNat / 16 % 8) < 8 := Nat.mod_lt _ (by decide)
  have hya : ((localY y).toNat / 16 % 8) < 8 := Nat.mod_lt _ (by decide)
  omega

theorem regionCellIndex_lt (x y : Int) : regionCellIndex x y < 65536 := by
  unfold regionCellIndex
  have hx := C4Spec.Proofs.WorldRules.localX_bounds x
  have hy := C4Spec.Proofs.WorldRules.localY_bounds y
  have hx' : (localX x).toNat < 32768 := by omega
  have hy' : (localY y).toNat < 32768 := by omega
  have hxa : ((localX x).toNat / 16 % 256) < 256 := Nat.mod_lt _ (by decide)
  have hya : ((localY y).toNat / 16 % 256) < 256 := Nat.mod_lt _ (by decide)
  omega

/-! ### Step rule and A* heuristic -/

theorem maxLayerStep_eq : maxLayerStep = 64 := rfl

theorem cellStepAllowed_iff (fromNswe toNswe exitBit : Nat) (fromZ toZ : Int) :
    cellStepAllowed fromNswe toNswe exitBit fromZ toZ = true ↔
      hasExitBit fromNswe exitBit = true ∧ toNswe ≠ 0 ∧ toZ - fromZ ≤ 64 := by
  unfold cellStepAllowed hasExitBit
  simp only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq, bne_iff_ne, ne_eq]
  constructor
  · intro h; exact ⟨h.1.1, h.1.2, h.2⟩
  · intro h; exact ⟨⟨h.1, h.2.1⟩, h.2.2⟩

theorem cellStepAllowed_climb_boundary :
    cellStepAllowed 15 15 8 0 64 = true ∧ cellStepAllowed 15 15 8 0 65 = false ∧
      cellStepAllowed 15 15 4 100 0 = true := by
  decide

theorem cellStepAllowed_free_fall (fromNswe toNswe exitBit : Nat) :
    cellStepAllowed fromNswe toNswe exitBit 100 0 = true ↔
      hasExitBit fromNswe exitBit = true ∧ toNswe ≠ 0 := by
  rw [cellStepAllowed_iff]
  constructor
  · intro h; exact ⟨h.1, h.2.1⟩
  · intro h; exact ⟨h.1, h.2, by omega⟩

theorem cellStepAllowed_mono_toZ (fromNswe toNswe exitBit : Nat) (fromZ toZ toZ' : Int)
    (h : cellStepAllowed fromNswe toNswe exitBit fromZ toZ = true) (hle : toZ' ≤ toZ) :
    cellStepAllowed fromNswe toNswe exitBit fromZ toZ' = true := by
  rw [cellStepAllowed_iff] at h ⊢
  exact ⟨h.1, h.2.1, by omega⟩

theorem astarHeuristic_known :
    astarHeuristic 0 0 = 0 ∧ astarHeuristic 0 1 = 16 ∧
      astarHeuristic 0 64 = 16 ∧ astarHeuristic 0 65 = 32 ∧
      astarHeuristic 0 (-65) = 32 ∧ astarHeuristic 100 100 = 0 ∧
      astarHeuristic (-100) 100 = 64 ∧ astarHeuristic 1234 (-5678) = 1728 := by
  decide

theorem astarHeuristic_multiple_of_16 (cz endZ : Int) :
    ∃ k : Nat, astarHeuristic cz endZ = k * 16 := by
  exact ⟨(Int.natAbs (endZ - cz) + 63) / 64, rfl⟩

theorem astarHeuristic_symmetric (a b : Int) : astarHeuristic a b = astarHeuristic b a :=
  C4Spec.Proofs.WorldRules.verticalHeuristic_symmetric a b

theorem div64_mul16_eq_zero_iff (m : Nat) : (m / 64) * 16 = 0 ↔ m < 64 := by
  constructor
  · intro h
    have hd : m / 64 = 0 := by
      cases hq : m / 64 with
      | zero => rfl
      | succ k => rw [hq] at h; simp at h
    have hmod := Nat.div_add_mod m 64
    omega
  · intro h
    rw [Nat.div_eq_of_lt h]

theorem astarHeuristic_zero_iff (cz endZ : Int) :
    astarHeuristic cz endZ = 0 ↔ cz = endZ := by
  unfold astarHeuristic verticalHeuristic
  have hz := div64_mul16_eq_zero_iff (Int.natAbs (endZ - cz) + 63)
  constructor
  · intro h
    have hlt : Int.natAbs (endZ - cz) + 63 < 64 := hz.mp h
    have h0 : Int.natAbs (endZ - cz) = 0 := by omega
    have := Int.natAbs_eq_zero.mp h0
    omega
  · intro h
    subst h
    have : Int.natAbs (cz - cz) + 63 < 64 := by
      rw [Int.sub_self, Int.natAbs_zero]
      decide
    exact hz.mpr this

theorem astarHeuristic_mono_abs (cz endZ endZ' : Int)
    (h : Int.natAbs (endZ - cz) ≤ Int.natAbs (endZ' - cz)) :
    astarHeuristic cz endZ ≤ astarHeuristic cz endZ' := by
  unfold astarHeuristic verticalHeuristic
  have hdiv : (Int.natAbs (endZ - cz) + 63) / 64 ≤ (Int.natAbs (endZ' - cz) + 63) / 64 :=
    Nat.div_le_div_right (by omega)
  exact Nat.mul_le_mul_right 16 hdiv

/-! ### Line-of-sight branches -/

theorem seeOverClear_iff (curZ refZ : Int) : seeOverClear curZ refZ = true ↔ curZ - refZ ≤ 64 := by
  unfold seeOverClear
  simp

theorem losSeeOver_iff (curZ refZ : Int) : losSeeOver curZ refZ = true ↔ curZ - refZ ≤ 64 := by
  unfold losSeeOver
  simp

theorem losNear2d_boundary :
    losNear2d 63 0 = true ∧ losNear2d 64 0 = false ∧
      losNear2d 0 64 = false ∧ losNear2d 45 45 = true ∧ losNear2d 46 45 = false := by
  unfold losNear2d
  decide

theorem losDecision_barriers_false (sb gb cs ce sc n2 bd sch : Bool) (z tz : Int) (w : Bool) :
    losDecision true gb cs ce sc n2 bd sch z tz w = false ∧
      losDecision sb true cs ce sc n2 bd sch z tz w = false ∧
      losDecision sb gb true ce sc n2 bd sch z tz w = false ∧
      losDecision sb gb cs true sc n2 bd sch z tz w = false := by
  simp [losDecision]

theorem losDecision_same_cell_iff (sb gb cs ce sc n2 bd sch : Bool) (z tz : Int) (w : Bool)
    (h1 : sb = false) (h2 : gb = false) (h3 : cs = false) (h4 : ce = false) (h5 : sc = true) :
    losDecision sb gb cs ce sc n2 bd sch z tz w = true ↔ (!sch = true ∨ z = tz) := by
  subst h1; subst h2; subst h3; subst h4; subst h5
  simp [losDecision]

theorem losDecision_near2d_clear (sb gb cs ce sc n2 bd sch : Bool) (z tz : Int) (w : Bool)
    (h1 : sb = false) (h2 : gb = false) (h3 : cs = false) (h4 : ce = false) (h5 : sc = false)
    (h6 : n2 = true) (h7 : bd = true) :
    losDecision sb gb cs ce sc n2 bd sch z tz w = true ↔ Int.natAbs (z - tz) ≤ 64 := by
  subst h1; subst h2; subst h3; subst h4; subst h5; subst h6; subst h7
  simp [losDecision]

theorem losDecision_near2d_steep_false (sb gb cs ce sc n2 bd sch : Bool) (z tz : Int) (w : Bool)
    (h1 : sb = false) (h2 : gb = false) (h3 : cs = false) (h4 : ce = false) (h5 : sc = false)
    (h6 : n2 = true) (h7 : bd = true) (hsteep : 64 < Int.natAbs (z - tz)) :
    losDecision sb gb cs ce sc n2 bd sch z tz w = false := by
  subst h1; subst h2; subst h3; subst h4; subst h5; subst h6; subst h7
  simp [losDecision]
  exact hsteep

theorem losDecision_walk_fallback (sb gb cs ce sc n2 bd sch : Bool) (z tz : Int) (w : Bool)
    (h1 : sb = false) (h2 : gb = false) (h3 : cs = false) (h4 : ce = false) (h5 : sc = false)
    (hskip : n2 = false ∨ bd = false) :
    losDecision sb gb cs ce sc n2 bd sch z tz w = w := by
  subst h1; subst h2; subst h3; subst h4; subst h5
  cases n2 <;> cases bd <;> simp_all [losDecision]

theorem losDecision_missing_data_same_cell (sb gb cs ce n2 bd : Bool) (z tz : Int)
    (w : Bool) (h1 : sb = false) (h2 : gb = false) (h3 : cs = false) (h4 : ce = false) :
    losDecision sb gb cs ce true n2 bd false z tz w = true := by
  subst h1; subst h2; subst h3; subst h4
  simp [losDecision]

/-! ### Siege side and battlefield participant -/

theorem siegeSide_piecewise (owner clan originalOwner : Nat)
    (a d f b : Bool) :
    siegeSide owner clan originalOwner a d f b =
      (if clan = 0 then none
       else if clan = owner then some .defender
       else if a || f then some .attacker
       else if d then (if !b || originalOwner = owner then some .defender else some .attacker)
       else none) := rfl

theorem siegeSide_zero (owner originalOwner : Nat) (a d f b : Bool) :
    siegeSide owner 0 originalOwner a d f b = none := by
  unfold siegeSide
  simp

theorem siegeSide_owner_defender (owner : Nat) (howner : owner ≠ 0)
    (originalOwner : Nat) (a d f b : Bool) :
    siegeSide owner owner originalOwner a d f b = some .defender := by
  unfold siegeSide
  simp [howner]

theorem siegeSide_attacker_reg (owner clan : Nat) (hne0 : clan ≠ 0) (hne : clan ≠ owner)
    (originalOwner : Nat) (d f b : Bool) :
    siegeSide owner clan originalOwner true d f b = some .attacker := by
  unfold siegeSide
  simp [hne0, hne]

theorem siegeSide_former_owner_attacker (owner clan : Nat) (hne0 : clan ≠ 0) (hne : clan ≠ owner)
    (originalOwner : Nat) (d b : Bool) :
    siegeSide owner clan originalOwner false d true b = some .attacker := by
  unfold siegeSide
  simp [hne0, hne]

theorem siegeSide_defender_reg_idle (owner clan originalOwner : Nat) (hne0 : clan ≠ 0)
    (hne : clan ≠ owner) :
    siegeSide owner clan originalOwner false true false false = some .defender := by
  unfold siegeSide
  simp [hne0, hne]

theorem siegeSide_defender_reg_battle_other (owner clan originalOwner : Nat) (hne0 : clan ≠ 0)
    (hne : clan ≠ owner) (hother : originalOwner ≠ owner) :
    siegeSide owner clan originalOwner false true false true = some .attacker := by
  unfold siegeSide
  simp [hne0, hne, hother]

theorem siegeSide_nonparticipant_none (owner clan originalOwner : Nat) (hne0 : clan ≠ 0)
    (hne : clan ≠ owner) (b : Bool) :
    siegeSide owner clan originalOwner false false false b = none := by
  unfold siegeSide
  simp [hne0, hne]

theorem siegeParticipant_none (active inside other : Bool) :
    siegeParticipant active none inside other = false := by
  unfold siegeParticipant
  simp

theorem siegeParticipant_iff (active : Bool) (side : Option SiegeSide) (inside other : Bool) :
    siegeParticipant active side inside other = true ↔
      active = true ∧ side.isSome = true ∧ inside = true ∧
        ¬ (side = some .attacker ∧ other = true) := by
  unfold siegeParticipant
  cases side with
  | none =>
    simp only [Option.isSome_none, Bool.and_false, Bool.false_and, Bool.false_eq_true]
    constructor
    · intro h; cases h
    · rintro ⟨_, h, _⟩; cases h
  | some s =>
    cases s <;> simp [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq, and_assoc]

theorem astarHeuristic_closed_form (cz endZ : Int) :
    astarHeuristic cz endZ = ((Int.natAbs (endZ - cz) + 63) / 64) * 16 := rfl

/-! ### Barrier, polygon, zone, siege-area and water specs -/

theorem overlaps_iff (b : Box3) (p q : Point3) :
    overlaps b p q = true ↔
      b.minX ≤ max p.x q.x ∧ min p.x q.x ≤ b.maxX ∧
        b.minY ≤ max p.y q.y ∧ min p.y q.y ≤ b.maxY ∧
        b.minZ ≤ max p.z q.z ∧ min p.z q.z ≤ b.maxZ := by
  unfold overlaps
  simp only [overlapsProp, decide_eq_true_eq, ge_iff_le]

theorem gardenDoorHit_iff (d : GardenDoor) (p q : Point3) :
    gardenDoorHit d p q = true ↔ gardenDoorHitProp d p q := by
  unfold gardenDoorHit
  simp only [decide_eq_true_eq]

theorem gardenBlocks_iff (state : Nat) (doors : List GardenDoor) (p q : Point3) :
    gardenBlocks state doors p q = true ↔
      state = 1 ∧ ∃ d ∈ doors, gardenDoorHitProp d p q := by
  unfold gardenBlocks
  simp only [gardenBlocksProp, decide_eq_true_eq]

theorem gardenBlocks_inactive (doors : List GardenDoor) (p q : Point3) :
    gardenBlocks 0 doors p q = false := by
  unfold gardenBlocks
  rw [decide_eq_false_iff_not]
  intro h; exact absurd h.1 (by decide)

theorem gardenBlocks_open (doors : List GardenDoor) (p q : Point3) :
    gardenBlocks 2 doors p q = false := by
  unfold gardenBlocks
  rw [decide_eq_false_iff_not]
  intro h; exact absurd h.1 (by decide)

theorem gardenBlocks_closed_hit (doors : List GardenDoor) (p q : Point3)
    (h : ∃ d ∈ doors, gardenDoorHitProp d p q) :
    gardenBlocks 1 doors p q = true := by
  rw [gardenBlocks_iff]
  exact ⟨rfl, h⟩

theorem siegeDoorBlocks_iff (d : SiegeDoor) (closed : Bool) (p q : Point3) (allowTarget : Bool) :
    siegeDoorBlocks d closed p q allowTarget = true ↔
      siegeDoorBlocksProp d closed p q allowTarget := by
  unfold siegeDoorBlocks
  simp only [decide_eq_true_eq]

theorem siegeDoorBlocks_open_false (d : SiegeDoor) (p q : Point3) (allowTarget : Bool) :
    siegeDoorBlocks d false p q allowTarget = false := by
  unfold siegeDoorBlocks
  rw [decide_eq_false_iff_not]
  intro h; exact absurd h.1 (by decide)

theorem siegeBlocks_iff (slotBounds : Box3) (doors : List (SiegeDoor × Bool))
    (p q : Point3) (allowTarget : Bool) :
    siegeBlocks slotBounds doors p q allowTarget = true ↔
      overlapsProp slotBounds p q ∧
        ∃ d ∈ doors, d.2 = true ∧ siegeDoorBlocksProp d.1 true p q allowTarget := by
  unfold siegeBlocks
  simp only [siegeBlocksProp, decide_eq_true_eq]

theorem siegeFootprintAxis_wide_normal (b : Box3) (pad : Rat) (pos : Point3) :
    (siegeFootprintAxis b true pad pos).nx = 0 ∧
      (siegeFootprintAxis b true pad pos).ny = 1 := by
  unfold siegeFootprintAxis
  simp

theorem siegeFootprintAxis_tall_normal (b : Box3) (pad : Rat) (pos : Point3) :
    (siegeFootprintAxis b false pad pos).nx = -1 ∧
      (siegeFootprintAxis b false pad pos).ny = 0 := by
  unfold siegeFootprintAxis
  simp

theorem siegeFootprintAxis_wide_along (b : Box3) (pad : Rat) (pos : Point3) :
    (siegeFootprintAxis b true pad pos).minAlong = b.minX - pad ∧
      (siegeFootprintAxis b true pad pos).maxAlong = b.maxX + pad := by
  unfold siegeFootprintAxis
  simp

theorem siegeFootprintAxis_tall_along (b : Box3) (pad : Rat) (pos : Point3) :
    (siegeFootprintAxis b false pad pos).minAlong = b.minY - pad ∧
      (siegeFootprintAxis b false pad pos).maxAlong = b.maxY + pad := by
  unfold siegeFootprintAxis
  simp

theorem box2Contains_iff (b : Box2) (p : Point2) :
    box2Contains b p = true ↔
      b.minX ≤ p.x ∧ p.x ≤ b.maxX ∧ b.minY ≤ p.y ∧ p.y ≤ b.maxY := by
  unfold box2Contains
  simp

theorem polygonContains_iff (edges : List Edge) (p : Point2) :
    polygonContains edges p = true ↔ crossings edges p % 2 = 1 := by
  unfold polygonContains
  simp [beq_iff_eq]

theorem zonePolyContains_iff (b : Box2) (edges : List Edge) (p : Point2) :
    zonePolyContains b edges p = true ↔
      box2Contains b p = true ∧ polygonContains edges p = true := by
  unfold zonePolyContains
  simp [Bool.and_eq_true]

theorem zoneContains_iff (zn : Zone) (zKnown : Bool) (z : Int) (p : Point2) :
    zoneContains zn zKnown z p = true ↔
      zonePolyContains zn.bbox zn.edges p = true ∧
        zoneContainsZ zn.underground zKnown z zn.minZ zn.maxZ = true := by
  unfold zoneContains
  simp [Bool.and_eq_true]

theorem inPeaceZone_iff (zones : List Zone) (zKnown : Bool) (z : Int) (p : Point2) :
    inPeaceZone zones zKnown z p = true ↔
      ∃ zn ∈ zones, zn.isPeace = true ∧ zoneContains zn zKnown z p = true := by
  unfold inPeaceZone
  rw [List.any_eq_true]
  constructor
  · rintro ⟨zn, hmem, h⟩
    simp only [Bool.and_eq_true] at h
    exact ⟨zn, hmem, h.1, h.2⟩
  · rintro ⟨zn, hmem, h1, h2⟩
    exact ⟨zn, hmem, by simp [h1, h2]⟩

theorem inTownZone_iff (zones : List Zone) (zKnown : Bool) (z : Int) (p : Point2) :
    inTownZone zones zKnown z p = true ↔
      ∃ zn ∈ zones, zn.isTown = true ∧ zoneContains zn zKnown z p = true := by
  unfold inTownZone
  rw [List.any_eq_true]
  constructor
  · rintro ⟨zn, hmem, h⟩
    simp only [Bool.and_eq_true] at h
    exact ⟨zn, hmem, h.1, h.2⟩
  · rintro ⟨zn, hmem, h1, h2⟩
    exact ⟨zn, hmem, by simp [h1, h2]⟩

theorem inPeaceZone_nil (zKnown : Bool) (z : Int) (p : Point2) :
    inPeaceZone [] zKnown z p = false := by
  unfold inPeaceZone
  simp

theorem inTownZone_nil (zKnown : Bool) (z : Int) (p : Point2) :
    inTownZone [] zKnown z p = false := by
  unfold inTownZone
  simp

theorem box3Contains_iff (b : Box3) (p : Point3) :
    box3Contains b p = true ↔
      b.minX ≤ p.x ∧ p.x ≤ b.maxX ∧ b.minY ≤ p.y ∧ p.y ≤ b.maxY ∧
        b.minZ ≤ p.z ∧ p.z ≤ b.maxZ := by
  unfold box3Contains
  simp

theorem siegeAreaContains_iff (b : Box3) (edges : List Edge) (hasPolygon : Bool)
    (p : Point3) :
    siegeAreaContains b edges hasPolygon p = true ↔
      box3Contains b p = true ∧
        (hasPolygon = true → polygonContains edges { x := p.x, y := p.y } = true) := by
  unfold siegeAreaContains
  by_cases h : hasPolygon = true
  · simp [h, Bool.and_eq_true]
  · have h' : hasPolygon = false := by cases hasPolygon <;> simp_all
    simp [h', Bool.and_eq_true]

theorem giranArenaInside_iff (x y z : Rat) :
    giranArenaInside x y z = true ↔
      (72493 ≤ x ∧ x ≤ 73493 ∧ 142263 ≤ y ∧ y ≤ 143261 ∧ -3850 ≤ z ∧ z ≤ -3350) ∧
        polygonContains giranArenaPolyEdges { x := x, y := y } = true := by
  unfold giranArenaInside giranArenaBox
  rw [siegeAreaContains_iff, box3Contains_iff]
  simp only [true_implies]

theorem giranArenaInside_restart_false :
    giranArenaInside 73890 142656 (-3778) = false := by
  by_cases h : giranArenaInside 73890 142656 (-3778) = true
  · rw [giranArenaInside_iff] at h
    have hx : (73890 : Rat) ≤ 73493 := h.1.2.1
    grind
  · cases hv : giranArenaInside 73890 142656 (-3778) with
    | false => rfl
    | true => exact absurd hv h

theorem giranArenaInside_npc_false :
    giranArenaInside 73579 142709 (-3768) = false := by
  by_cases h : giranArenaInside 73579 142709 (-3768) = true
  · rw [giranArenaInside_iff] at h
    have hx : (73579 : Rat) ≤ 73493 := h.1.2.1
    grind
  · cases hv : giranArenaInside 73579 142709 (-3768) with
    | false => rfl
    | true => exact absurd hv h

theorem inWaterZone_iff (gmin gmax : Int) (zones : List WaterZone) (x y z : Int) :
    inWaterZone gmin gmax zones x y z = true ↔
      inZRange z gmin gmax = true ∧
        ∃ w ∈ zones, waterContains w.cuboid x y z w.box = true := by
  unfold inWaterZone
  rw [Bool.and_eq_true, List.any_eq_true]

theorem inWaterZone_nil (gmin gmax : Int) (x y z : Int) :
    inWaterZone gmin gmax [] x y z = false := by
  unfold inWaterZone
  simp

theorem inWaterZone_global_z_false (gmin gmax : Int) (zones : List WaterZone) (x y z : Int)
    (h : ¬ (gmin ≤ z ∧ z ≤ gmax)) :
    inWaterZone gmin gmax zones x y z = false := by
  unfold inWaterZone inZRange
  have hd : decide (gmin ≤ z ∧ z ≤ gmax) = false := decide_eq_false h
  simp [hd]

theorem breathDurationMs_nonneg (m a : Rat) : 0 ≤ breathDurationMs m a := by
  unfold breathDurationMs
  dsimp only
  split
  · simp
  · exact Nat.zero_le _

theorem drownDamage_ge_one (maxHp : Rat) : 1 ≤ drownDamage maxHp := by
  unfold drownDamage
  by_cases h : maxHp / 100 ≤ 1
  · simp [h]
  · rw [if_neg h]
    grind

theorem drownConsole_ge_one (maxHp : Rat) : 1 ≤ drownConsole maxHp := by
  unfold drownConsole
  have h1 := drownDamage_ge_one maxHp
  have hc : (((1 : Int) : Rat)) ≤ drownDamage maxHp := by simpa using h1
  have hf : (1 : Int) ≤ Rat.floor (drownDamage maxHp) := Rat.le_floor_iff.mpr hc
  have h0 : 0 ≤ Rat.floor (drownDamage maxHp) := by omega
  rw [Int.le_toNat h0]
  exact hf

theorem drownTickMs_eq : drownTickMs = 1000 := rfl


end C4Spec.Proofs.Geodata
