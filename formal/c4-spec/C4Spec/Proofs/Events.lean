import C4Spec.Events
import C4Spec.Manor
import C4Spec.SevenSigns

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Events

open C4Spec.Events

/-! ## Fishing activity parameterized gates -/

theorem fishingCastAllowed_iff (p : FishingActivityParams) (skillLevel : Nat)
    (inWater rodEquipped chargedShot : Bool) :
    fishingCastAllowed p skillLevel inWater rodEquipped chargedShot = true ↔
      p.minSkillLevel ≤ skillLevel ∧ (p.requiresWater → inWater = true) ∧
      (p.requiresRod → rodEquipped = true) ∧
      (p.requiresNoChargedShot → chargedShot = false) ∧ p.hasCatchTable = true := by
  unfold fishingCastAllowed; simp only [decide_eq_true_eq]
theorem fishingCastAllowed_implies_minSkill {p : FishingActivityParams} {skillLevel : Nat}
    {inWater rodEquipped chargedShot : Bool}
    (h : fishingCastAllowed p skillLevel inWater rodEquipped chargedShot = true) :
    p.minSkillLevel ≤ skillLevel := by
  rcases (fishingCastAllowed_iff p skillLevel inWater rodEquipped chargedShot).mp h with ⟨h1, _⟩
  exact h1
theorem fishingCastAllowed_implies_water {p : FishingActivityParams} {skillLevel : Nat}
    {inWater rodEquipped chargedShot : Bool}
    (h : fishingCastAllowed p skillLevel inWater rodEquipped chargedShot = true)
    (hw : p.requiresWater = true) : inWater = true := by
  rcases (fishingCastAllowed_iff p skillLevel inWater rodEquipped chargedShot).mp h with ⟨_, h2, _⟩
  exact h2 hw
theorem fishingCastAllowed_implies_rod {p : FishingActivityParams} {skillLevel : Nat}
    {inWater rodEquipped chargedShot : Bool}
    (h : fishingCastAllowed p skillLevel inWater rodEquipped chargedShot = true)
    (hr : p.requiresRod = true) : rodEquipped = true := by
  rcases (fishingCastAllowed_iff p skillLevel inWater rodEquipped chargedShot).mp h with ⟨_, _, h3, _⟩
  exact h3 hr
theorem fishingCastAllowed_implies_no_shot {p : FishingActivityParams} {skillLevel : Nat}
    {inWater rodEquipped chargedShot : Bool}
    (h : fishingCastAllowed p skillLevel inWater rodEquipped chargedShot = true)
    (hc : p.requiresNoChargedShot = true) : chargedShot = false := by
  rcases (fishingCastAllowed_iff p skillLevel inWater rodEquipped chargedShot).mp h with
    ⟨_, _, _, h4, _⟩
  exact h4 hc
theorem fishingCastAllowed_no_table (p : FishingActivityParams) (skillLevel : Nat)
    (inWater rodEquipped chargedShot : Bool) (h : p.hasCatchTable = false) :
    fishingCastAllowed p skillLevel inWater rodEquipped chargedShot = false := by
  unfold fishingCastAllowed; simp [h]
theorem fishingCastAllowed_water_reject (p : FishingActivityParams) (skillLevel : Nat)
    (rodEquipped chargedShot : Bool) (h : p.requiresWater = true) :
    fishingCastAllowed p skillLevel false rodEquipped chargedShot = false := by
  unfold fishingCastAllowed; simp [h]
theorem fishingCastAllowed_skill_mono {p : FishingActivityParams} {s1 s2 : Nat}
    {inWater rodEquipped chargedShot : Bool} (h : s1 ≤ s2)
    (h1 : fishingCastAllowed p s1 inWater rodEquipped chargedShot = true) :
    fishingCastAllowed p s2 inWater rodEquipped chargedShot = true := by
  rcases (fishingCastAllowed_iff p s1 inWater rodEquipped chargedShot).mp h1 with
    ⟨hm, h2, h3, h4, h5⟩
  exact (fishingCastAllowed_iff p s2 inWater rodEquipped chargedShot).mpr
    ⟨by omega, h2, h3, h4, h5⟩
theorem fishingCatchAllowed_iff (p : FishingActivityParams) (castActive inWater : Bool) :
    fishingCatchAllowed p castActive inWater = true ↔
      p.hasCatchTable = true ∧ castActive = true ∧ (p.requiresWater → inWater = true) := by
  unfold fishingCatchAllowed; simp only [decide_eq_true_eq]
theorem fishingCatchAllowed_implies_cast {p : FishingActivityParams} {castActive inWater : Bool}
    (h : fishingCatchAllowed p castActive inWater = true) : castActive = true := by
  rcases (fishingCatchAllowed_iff p castActive inWater).mp h with ⟨_, h2, _⟩
  exact h2
theorem fishingCatchAllowed_implies_table {p : FishingActivityParams} {castActive inWater : Bool}
    (h : fishingCatchAllowed p castActive inWater = true) : p.hasCatchTable = true := by
  rcases (fishingCatchAllowed_iff p castActive inWater).mp h with ⟨h1, _⟩
  exact h1
theorem fishingCatchAllowed_no_table (p : FishingActivityParams) (castActive inWater : Bool)
    (h : p.hasCatchTable = false) : fishingCatchAllowed p castActive inWater = false := by
  unfold fishingCatchAllowed; simp [h]
theorem fishingCatchAllowed_no_cast (p : FishingActivityParams) (inWater : Bool) :
    fishingCatchAllowed p false inWater = false := by
  unfold fishingCatchAllowed; simp
theorem fishingCatchAllowed_requires_water {p : FishingActivityParams} {castActive inWater : Bool}
    (h : fishingCatchAllowed p castActive inWater = true) (hw : p.requiresWater = true) :
    inWater = true := by
  rcases (fishingCatchAllowed_iff p castActive inWater).mp h with ⟨_, _, h3⟩
  exact h3 hw

/-! ## Dimensional Rift passage parameterized gates -/

theorem riftPassageAllowed_iff (p : RiftParams) (q635Active : Bool) (level : Nat)
    (partySize roomIndex : Nat) (roomOpen : Bool) :
    riftPassageAllowed p q635Active level partySize roomIndex roomOpen = true ↔
      (p.requiresQ635 → q635Active = true) ∧ p.minLevel ≤ level ∧
      p.partyMin ≤ partySize ∧ partySize ≤ p.partyMax ∧
      roomIndex < p.roomCount ∧ roomOpen = true := by
  unfold riftPassageAllowed; simp only [decide_eq_true_eq]
theorem riftPassageAllowed_implies_q635 {p : RiftParams} {q635Active : Bool} {level : Nat}
    {partySize roomIndex : Nat} {roomOpen : Bool}
    (h : riftPassageAllowed p q635Active level partySize roomIndex roomOpen = true)
    (hq : p.requiresQ635 = true) : q635Active = true := by
  rcases (riftPassageAllowed_iff p q635Active level partySize roomIndex roomOpen).mp h with
    ⟨h1, _⟩
  exact h1 hq
theorem riftPassageAllowed_requires_q635 (p : RiftParams) (level partySize roomIndex : Nat)
    (roomOpen : Bool) (hq : p.requiresQ635 = true) :
    riftPassageAllowed p false level partySize roomIndex roomOpen = false := by
  unfold riftPassageAllowed; simp [hq]
theorem riftPassageAllowed_implies_minLevel {p : RiftParams} {q635Active : Bool} {level : Nat}
    {partySize roomIndex : Nat} {roomOpen : Bool}
    (h : riftPassageAllowed p q635Active level partySize roomIndex roomOpen = true) :
    p.minLevel ≤ level := by
  rcases (riftPassageAllowed_iff p q635Active level partySize roomIndex roomOpen).mp h with
    ⟨_, h2, _⟩
  exact h2
theorem riftPassageAllowed_implies_partyMin {p : RiftParams} {q635Active : Bool} {level : Nat}
    {partySize roomIndex : Nat} {roomOpen : Bool}
    (h : riftPassageAllowed p q635Active level partySize roomIndex roomOpen = true) :
    p.partyMin ≤ partySize := by
  rcases (riftPassageAllowed_iff p q635Active level partySize roomIndex roomOpen).mp h with
    ⟨_, _, h3, _⟩
  exact h3
theorem riftPassageAllowed_implies_partyMax {p : RiftParams} {q635Active : Bool} {level : Nat}
    {partySize roomIndex : Nat} {roomOpen : Bool}
    (h : riftPassageAllowed p q635Active level partySize roomIndex roomOpen = true) :
    partySize ≤ p.partyMax := by
  rcases (riftPassageAllowed_iff p q635Active level partySize roomIndex roomOpen).mp h with
    ⟨_, _, _, h4, _⟩
  exact h4
theorem riftPassageAllowed_implies_roomIndex {p : RiftParams} {q635Active : Bool} {level : Nat}
    {partySize roomIndex : Nat} {roomOpen : Bool}
    (h : riftPassageAllowed p q635Active level partySize roomIndex roomOpen = true) :
    roomIndex < p.roomCount := by
  rcases (riftPassageAllowed_iff p q635Active level partySize roomIndex roomOpen).mp h with
    ⟨_, _, _, _, h5, _⟩
  exact h5
theorem riftPassageAllowed_implies_roomOpen {p : RiftParams} {q635Active : Bool} {level : Nat}
    {partySize roomIndex : Nat} {roomOpen : Bool}
    (h : riftPassageAllowed p q635Active level partySize roomIndex roomOpen = true) :
    roomOpen = true := by
  rcases (riftPassageAllowed_iff p q635Active level partySize roomIndex roomOpen).mp h with
    ⟨_, _, _, _, _, h6⟩
  exact h6
theorem riftPassageAllowed_zero_rooms (p : RiftParams) (q635Active : Bool) (level : Nat)
    (partySize roomIndex : Nat) (roomOpen : Bool) (h : p.roomCount = 0) :
    riftPassageAllowed p q635Active level partySize roomIndex roomOpen = false := by
  unfold riftPassageAllowed; simp [h]
theorem riftPassageAllowed_party_too_small (p : RiftParams) (q635Active : Bool) (level : Nat)
    (partySize roomIndex : Nat) (roomOpen : Bool) (h : partySize < p.partyMin) :
    riftPassageAllowed p q635Active level partySize roomIndex roomOpen = false := by
  unfold riftPassageAllowed; simp; omega
theorem riftPassageAllowed_party_too_large (p : RiftParams) (q635Active : Bool) (level : Nat)
    (partySize roomIndex : Nat) (roomOpen : Bool) (h : p.partyMax < partySize) :
    riftPassageAllowed p q635Active level partySize roomIndex roomOpen = false := by
  unfold riftPassageAllowed; simp; omega
theorem riftPassageAllowed_closed_room (p : RiftParams) (q635Active : Bool) (level : Nat)
    (partySize roomIndex : Nat) :
    riftPassageAllowed p q635Active level partySize roomIndex false = false := by
  unfold riftPassageAllowed; simp
theorem riftPassageAllowed_level_mono {p : RiftParams} {q635Active : Bool} {l1 l2 : Nat}
    {partySize roomIndex : Nat} {roomOpen : Bool} (h : l1 ≤ l2)
    (h1 : riftPassageAllowed p q635Active l1 partySize roomIndex roomOpen = true) :
    riftPassageAllowed p q635Active l2 partySize roomIndex roomOpen = true := by
  rcases (riftPassageAllowed_iff p q635Active l1 partySize roomIndex roomOpen).mp h1 with
    ⟨hq, h2, h3, h4, h5, h6⟩
  exact (riftPassageAllowed_iff p q635Active l2 partySize roomIndex roomOpen).mpr
    ⟨hq, by omega, h3, h4, h5, h6⟩

end C4Spec.Proofs.Events
