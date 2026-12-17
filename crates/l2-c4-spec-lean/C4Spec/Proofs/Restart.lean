import C4Spec.Restart
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Restart

open C4Spec.Restart

/-! Clean-room proofs for the `TownRespawn` restart-destination selection
    invariants. Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem rat_floor_eq_of_bounds {a : Rat} {k : Int}
    (hlo : (k : Rat) ≤ a) (hhi : a < ((k + 1 : Int) : Rat)) : Rat.floor a = k := by
  have h1 : k ≤ Rat.floor a := (Rat.le_floor_iff).mpr (by simpa using hlo)
  have h2 : Rat.floor a < k + 1 := (Rat.floor_lt_iff).mpr (by simpa using hhi)
  omega

theorem closesTowns_known :
    closesTowns 0 = false ∧
      closesTowns 1 = true ∧
      closesTowns 240 = true ∧
      closesTowns (-5) = false := by
  unfold closesTowns
  decide

theorem usesChaotic_karma_zero (pointCount : Nat) :
    usesChaotic 0 pointCount = false := by
  simp [usesChaotic, closesTowns]

theorem usesChaotic_karma_one (pointCount : Nat) :
    usesChaotic 1 pointCount = decide (0 < pointCount) := by
  simp [usesChaotic, closesTowns]

theorem usesChaotic_karma_240 (pointCount : Nat) :
    usesChaotic 240 pointCount = decide (0 < pointCount) := by
  simp [usesChaotic, closesTowns]

theorem usesChaotic_karma_negative (karma : Int) (hk : karma < 0) (pointCount : Nat) :
    usesChaotic karma pointCount = false := by
  unfold usesChaotic closesTowns
  have h : ¬ (0 < karma) := by omega
  simp [h]

theorem usesChaotic_no_points (karma : Int) :
    usesChaotic karma 0 = false := by
  simp [usesChaotic]

theorem chaoticIndex_lt_count (count : Nat) (roll : Rat) (hc : 0 < count) :
    chaoticIndex count roll < count := by
  unfold chaoticIndex
  rw [if_neg (by omega)]
  change (if Rat.floor (roll * (count : Rat)) < 0 then 0
    else min (count - 1) (Rat.floor (roll * (count : Rat))).toNat) < count
  by_cases hraw : Rat.floor (roll * (count : Rat)) < 0
  · rw [if_pos hraw]
    omega
  · rw [if_neg hraw]
    have hle : min (count - 1) (Rat.floor (roll * (count : Rat))).toNat ≤ count - 1 :=
      Nat.min_le_left _ _
    omega

theorem chaoticIndex_eq_of_floor_nat {count : Nat} {roll : Rat} {k : Nat}
    (hc : 0 < count) (hkcount : k < count)
    (hfloor : Rat.floor (roll * (count : Rat)) = (k : Int)) :
    chaoticIndex count roll = k := by
  unfold chaoticIndex
  rw [if_neg (by omega)]
  change (if Rat.floor (roll * (count : Rat)) < 0 then 0
    else min (count - 1) (Rat.floor (roll * (count : Rat))).toNat) = k
  rw [hfloor]
  have hnot : ¬ ((k : Int) < 0) := by omega
  rw [if_neg hnot]
  rw [Int.toNat_natCast]
  exact Nat.min_eq_right (by omega)

theorem chaoticIndex_known_values :
    chaoticIndex 12 (1 / 2) = 6 ∧
      chaoticIndex 12 (999999 / 1000000) = 11 ∧
      chaoticIndex 11 (1 / 2) = 5 ∧
      chaoticIndex 6 (999999 / 1000000) = 5 ∧
      chaoticIndex 12 0 = 0 ∧
      chaoticIndex 1 (1 / 2) = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · apply chaoticIndex_eq_of_floor_nat (k := 6) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 6) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 11) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 11) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 5) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 5) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 5) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 5) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 0) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 0) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 0) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 0) <;> grind

theorem gatekeeperOffset_known : gatekeeperOffsetX = 50 ∧ gatekeeperOffsetY = 0 := by
  decide

theorem gatekeeperDestination_spec (x y z : Int) :
    gatekeeperDestination x y z = (x + 50, y, z) := by
  simp [gatekeeperDestination, gatekeeperOffsetX, gatekeeperOffsetY]

theorem gatekeeperDestination_known :
    gatekeeperDestination (-84108) 244604 (-3728) = (-84058, 244604, -3728) := by
  decide


/-! ### Revive state and nearest-town selection -/

theorem respawnHp_ge_one (maxHp : Nat) : 1 ≤ respawnHp maxHp := by
  unfold respawnHp
  exact Nat.le_max_left 1 _

theorem respawnHp_le_self (maxHp : Nat) (h : 1 ≤ maxHp) : respawnHp maxHp ≤ maxHp := by
  unfold respawnHp
  apply Nat.max_le.mpr
  constructor
  · exact h
  · apply Nat.div_le_of_le_mul
    omega

theorem respawnHp_mono {a b : Nat} (h : a ≤ b) : respawnHp a ≤ respawnHp b := by
  unfold respawnHp
  apply Nat.max_le.mpr
  constructor
  · exact Nat.le_max_left 1 _
  · have hdiv : (a * 7 + 5) / 10 ≤ (b * 7 + 5) / 10 :=
      Nat.div_le_div_right (by omega)
    exact Nat.le_trans hdiv (Nat.le_max_right 1 _)

theorem respawnHp_known :
    respawnHp 1 = 1 ∧ respawnHp 5 = 4 ∧ respawnHp 10 = 7 ∧ respawnHp 15 = 11 ∧
      respawnHp 100 = 70 ∧ respawnHp 101 = 71 ∧ respawnHp 1000 = 700 := by
  decide

theorem reviveSocialActionId_eq : reviveSocialActionId = 9 := rfl

theorem townRecoveryReason_eq : townRecoveryReason = "restart_to_town" := rfl

theorem townRestoreExpPercent_eq : townRestoreExpPercent = none := rfl

theorem townReviveState_spec (maxHp : Nat) :
    (townReviveState maxHp).hp = max 1 ((maxHp * 7 + 5) / 10) ∧
      (townReviveState maxHp).socialAction = 9 ∧
      (townReviveState maxHp).recoveryReason = "restart_to_town" ∧
      (townReviveState maxHp).restoreExpPercent = none := by
  simp [townReviveState, respawnHp, reviveSocialActionId, townRecoveryReason,
    townRestoreExpPercent]

theorem townReviveState_known :
    townReviveState 1 = { hp := 1, socialAction := 9, recoveryReason := "restart_to_town", restoreExpPercent := none } ∧
      townReviveState 5 = { hp := 4, socialAction := 9, recoveryReason := "restart_to_town", restoreExpPercent := none } ∧
      townReviveState 10 = { hp := 7, socialAction := 9, recoveryReason := "restart_to_town", restoreExpPercent := none } ∧
      townReviveState 15 = { hp := 11, socialAction := 9, recoveryReason := "restart_to_town", restoreExpPercent := none } ∧
      townReviveState 100 = { hp := 70, socialAction := 9, recoveryReason := "restart_to_town", restoreExpPercent := none } ∧
      townReviveState 101 = { hp := 71, socialAction := 9, recoveryReason := "restart_to_town", restoreExpPercent := none } ∧
      townReviveState 1000 = { hp := 700, socialAction := 9, recoveryReason := "restart_to_town", restoreExpPercent := none } := by
  decide

theorem nearestTownFrom_none_iff (x y : Int) (towns : List (Nat × Int × Int)) :
    nearestTownFrom x y towns = none ↔ towns = [] := by
  cases towns with
  | nil => simp [nearestTownFrom]
  | cons head rest =>
    obtain ⟨idx, tx, ty⟩ := head
    unfold nearestTownFrom
    cases hr : nearestTownFrom x y rest with
    | none => simp
    | some r =>
      obtain ⟨j, dj⟩ := r
      by_cases hle : townDistSq tx ty x y ≤ dj <;> simp [hle]

theorem nearestTownFrom_some_props (x y : Int) (towns : List (Nat × Int × Int))
    {idx : Nat} {d : Int} (h : nearestTownFrom x y towns = some (idx, d)) :
    (∃ t ∈ towns, t.1 = idx ∧ d = townDistSq t.2.1 t.2.2 x y) ∧
      (∀ t ∈ towns, d ≤ townDistSq t.2.1 t.2.2 x y) := by
  induction towns with
  | nil => simp [nearestTownFrom] at h
  | cons head rest ih =>
    obtain ⟨hidx, hx, hy⟩ := head
    unfold nearestTownFrom at h
    cases hr : nearestTownFrom x y rest with
    | none =>
      rw [hr] at h
      simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl⟩ := h
      refine ⟨⟨(hidx, hx, hy), List.mem_cons_self, rfl, rfl⟩, ?_⟩
      intro t ht
      cases ht with
      | head => omega
      | tail _ hm =>
        have hrest : rest = [] := (nearestTownFrom_none_iff x y rest).mp hr
        subst hrest
        cases hm
    | some r =>
      obtain ⟨j, dj⟩ := r
      rw [hr] at h
      by_cases hle : townDistSq hx hy x y ≤ dj
      · rw [if_pos hle] at h
        simp only [Option.some.injEq, Prod.mk.injEq] at h
        obtain ⟨rfl, rfl⟩ := h
        have hrest := ih hr
        refine ⟨⟨(hidx, hx, hy), List.mem_cons_self, rfl, rfl⟩, ?_⟩
        intro t ht
        cases ht with
        | head => omega
        | tail _ hm =>
          have := hrest.2 t hm
          omega
      · rw [if_neg hle] at h
        simp only [Option.some.injEq, Prod.mk.injEq] at h
        obtain ⟨rfl, rfl⟩ := h
        have hrest := ih hr
        refine ⟨?_, ?_⟩
        · obtain ⟨t, ht, hidx', hd'⟩ := hrest.1
          exact ⟨t, List.mem_cons_of_mem _ ht, hidx', hd'⟩
        · intro t ht
          cases ht with
          | head => omega
          | tail _ hm => exact hrest.2 t hm

theorem nearestTownFrom_tie_keeps_earlier (x y : Int) (idx : Nat) (tx ty : Int)
    (rest : List (Nat × Int × Int)) {j : Nat} {dj : Int}
    (hr : nearestTownFrom x y rest = some (j, dj))
    (hle : townDistSq tx ty x y ≤ dj) :
    nearestTownFrom x y ((idx, tx, ty) :: rest) = some (idx, townDistSq tx ty x y) := by
  unfold nearestTownFrom
  rw [hr, if_pos hle]

theorem nearestTownFrom_strict_head (x y : Int) (idx : Nat) (tx ty : Int)
    (rest : List (Nat × Int × Int)) {j : Nat} {dj : Int}
    (hr : nearestTownFrom x y rest = some (j, dj))
    (hlt : dj < townDistSq tx ty x y) :
    nearestTownFrom x y ((idx, tx, ty) :: rest) = some (j, dj) := by
  unfold nearestTownFrom
  rw [hr, if_neg (by omega)]

theorem nearestTownFrom_known :
    nearestTownFrom 5 0 [(1, 0, 0), (2, 10, 0)] = some (1, 25) ∧
      nearestTownFrom 6 0 [(1, 0, 0), (2, 10, 0)] = some (2, 16) ∧
      nearestTownFrom 4 0 [(1, 0, 0), (2, 10, 0)] = some (1, 16) ∧
      nearestTownFrom 9 0 [(1, 0, 0), (2, 10, 0), (3, 20, 0)] = some (2, 1) ∧
      nearestTownFrom 0 0 [] = none := by
  decide

end C4Spec.Proofs.Restart
